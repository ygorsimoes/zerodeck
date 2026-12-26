/* Narrow OpenSSL 3 client TLS shim for `packages/platform/tls_native`.
 *
 * Design decisions:
 * - The caller opens and connects the TCP socket via `std.sys.Net.connect` (preserving
 *   `network_policy` IP pinning and Blood's socket ownership) and passes the OS descriptor here.
 * - A per-connection `BIO_METHOD` wraps `recv`/`send(..., MSG_NOSIGNAL)` with `BIO_NOCLOSE`
 *   semantics: `SSL_free` never closes the caller's `fd`, and writes to a reset peer fail with
 *   `EPIPE` instead of terminating the daemon with `SIGPIPE`.
 * - Zero global mutable OpenSSL state: each connection allocates its own `SSL_CTX` with TLS 1.2+
 *   minimum, mandatory `SSL_VERIFY_PEER`, system default CA paths (or an explicit caller CA PEM
 *   file with no fallback), strict hostname/IP checking via `X509_VERIFY_PARAM_set1_host` /
 *   `X509_VERIFY_PARAM_set1_ip_asc`, and SNI omitted for IP literals (RFC 6066 section 3).
 * - Non-blocking handshake and I/O loops use `poll(2)` against a `CLOCK_MONOTONIC` deadline.
 * - No `dlsym`, no DNS lookups, and no option to disable certificate verification.
 */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

#include <openssl/bio.h>
#include <openssl/err.h>
#include <openssl/evp.h>
#include <openssl/ssl.h>
#include <openssl/x509.h>
#include <openssl/x509v3.h>

#ifndef MSG_NOSIGNAL
#define MSG_NOSIGNAL 0
#endif

#define ZC_TLS_OK            0
#define ZC_TLS_EOF           1
#define ZC_TLS_ERR_INVALID   2
#define ZC_TLS_ERR_CONNECT   3
#define ZC_TLS_ERR_VERIFY    4
#define ZC_TLS_ERR_HANDSHAKE 5
#define ZC_TLS_ERR_TIMEOUT   6
#define ZC_TLS_ERR_IO        7
#define ZC_TLS_ERR_CLOSED    8

#define ZC_TLS_MAX_HOST      255
#define ZC_TLS_MAX_PATH      4095
#define ZC_TLS_FP_LEN        32
#define ZC_TLS_MAX_ALPN      255

typedef struct {
    SSL_CTX *ctx;
    SSL *ssl;
    BIO_METHOD *bio_meth;
    int fd;
    int orig_flags;
    int has_orig_flags;
    int has_fingerprint;
    uint8_t fingerprint[ZC_TLS_FP_LEN];
} zc_tls_conn;

static void write_err(uint8_t *buf, size_t cap, uint64_t *len_out, const char *msg) {
    if (len_out != NULL) *len_out = 0;
    if (buf == NULL || cap == 0 || msg == NULL) return;
    size_t n = strlen(msg);
    if (n > cap) n = cap;
    memcpy(buf, msg, n);
    if (len_out != NULL) *len_out = (uint64_t)n;
}

static void write_ossl_err(
    uint8_t *buf,
    size_t cap,
    uint64_t *len_out,
    const char *prefix
) {
    unsigned long code = ERR_get_error();
    if (code == 0) {
        write_err(buf, cap, len_out, prefix);
        return;
    }
    char detail[256];
    ERR_error_string_n(code, detail, sizeof(detail));
    char combined[384];
    size_t plen = prefix != NULL ? strlen(prefix) : 0;
    if (plen > 120) plen = 120;
    size_t pos = 0;
    if (plen > 0) {
        memcpy(combined, prefix, plen);
        pos = plen;
        combined[pos++] = ':';
        combined[pos++] = ' ';
    }
    size_t dlen = strlen(detail);
    if (dlen > sizeof(combined) - 1 - pos) dlen = sizeof(combined) - 1 - pos;
    memcpy(combined + pos, detail, dlen);
    combined[pos + dlen] = '\0';
    write_err(buf, cap, len_out, combined);
}

static int copy_bounded_cstr(const uint8_t *src, size_t len, char *out, size_t out_size) {
    if (out_size == 0 || len >= out_size) return -1;
    if (len > 0 && src == NULL) return -1;
    for (size_t i = 0; i < len; ++i) {
        if (src[i] == 0) return -1;
        out[i] = (char)src[i];
    }
    out[len] = '\0';
    return 0;
}

static int is_ip_literal(const char *host) {
    struct in_addr v4;
    struct in6_addr v6;
    if (inet_pton(AF_INET, host, &v4) == 1) return 1;
    if (inet_pton(AF_INET6, host, &v6) == 1) return 1;
    return 0;
}

static int validate_alpn_wire(const uint8_t *wire, size_t len) {
    if (len == 0) return 0;
    if (wire == NULL || len > UINT_MAX) return -1;
    size_t pos = 0;
    while (pos < len) {
        uint8_t plen = wire[pos++];
        if (plen == 0 || plen > len - pos) return -1;
        pos += plen;
    }
    return 0;
}

static int64_t monotonic_ns(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return -1;
    return (int64_t)ts.tv_sec * 1000000000LL + (int64_t)ts.tv_nsec;
}

static int64_t deadline_from_timeout(uint64_t timeout_ms) {
    if (timeout_ms == 0) return -1;
    int64_t now = monotonic_ns();
    if (now < 0) return -1;
    if (timeout_ms > (uint64_t)((INT64_MAX - now) / 1000000LL)) return INT64_MAX;
    return now + (int64_t)timeout_ms * 1000000LL;
}

/* Returns 1 when ready, 0 on timeout, -1 on poll error. */
static int wait_fd(int fd, short events, int64_t deadline_ns) {
    for (;;) {
        int wait_ms = -1;
        if (deadline_ns >= 0) {
            int64_t now = monotonic_ns();
            if (now < 0) return -1;
            int64_t rem_ns = deadline_ns - now;
            if (rem_ns <= 0) return 0;
            int64_t rem_ms = (rem_ns + 999999LL) / 1000000LL;
            wait_ms = rem_ms > INT_MAX ? INT_MAX : (int)rem_ms;
        }
        struct pollfd pfd;
        pfd.fd = fd;
        pfd.events = events;
        pfd.revents = 0;
        int rc = poll(&pfd, 1, wait_ms);
        if (rc > 0) return 1;
        if (rc == 0) return 0;
        if (errno == EINTR) continue;
        return -1;
    }
}

static int set_nonblocking_flag(int fd, int on, int *saved_flags) {
    int flags;
    do {
        flags = fcntl(fd, F_GETFL, 0);
    } while (flags < 0 && errno == EINTR);
    if (flags < 0) return -1;
    if (saved_flags != NULL) *saved_flags = flags;
    int next = on ? (flags | O_NONBLOCK) : (flags & ~O_NONBLOCK);
    if (next == flags) return 0;
    int rc;
    do {
        rc = fcntl(fd, F_SETFL, next);
    } while (rc < 0 && errno == EINTR);
    return rc;
}

static void restore_flags(int fd, int orig_flags) {
    int rc;
    do {
        rc = fcntl(fd, F_SETFL, orig_flags);
    } while (rc < 0 && errno == EINTR);
}

static int zc_bio_write(BIO *b, const char *buf, int len) {
    if (b == NULL || buf == NULL || len < 0) return -1;
    int fd = (int)(intptr_t)BIO_get_data(b);
    BIO_clear_retry_flags(b);
    if (len == 0) return 0;
    ssize_t n = send(fd, buf, (size_t)len, MSG_NOSIGNAL);
    if (n < 0) {
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) {
            BIO_set_retry_write(b);
        }
        return -1;
    }
    return (int)n;
}

static int zc_bio_read(BIO *b, char *buf, int len) {
    if (b == NULL || buf == NULL || len < 0) return -1;
    int fd = (int)(intptr_t)BIO_get_data(b);
    BIO_clear_retry_flags(b);
    if (len == 0) return 0;
    ssize_t n = recv(fd, buf, (size_t)len, 0);
    if (n < 0) {
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) {
            BIO_set_retry_read(b);
        }
        return -1;
    }
    return (int)n;
}

static long zc_bio_ctrl(BIO *b, int cmd, long num, void *ptr) {
    (void)b;
    (void)num;
    (void)ptr;
    switch (cmd) {
        case BIO_CTRL_FLUSH:
        case BIO_CTRL_DUP:
            return 1;
        default:
            return 0;
    }
}

static int zc_bio_create(BIO *b) {
    BIO_set_init(b, 0);
    BIO_set_data(b, NULL);
    return 1;
}

static int zc_bio_destroy(BIO *b) {
    if (b == NULL) return 0;
    /* BIO_NOCLOSE: caller retains ownership of fd. */
    BIO_set_data(b, NULL);
    BIO_set_init(b, 0);
    return 1;
}

static BIO_METHOD *create_socket_bio_method(void) {
    int idx = BIO_get_new_index();
    if (idx < 0) return NULL;
    BIO_METHOD *meth = BIO_meth_new(idx | BIO_TYPE_SOURCE_SINK, "zc_tls_sock");
    if (meth == NULL) return NULL;
    if (BIO_meth_set_write(meth, zc_bio_write) != 1 ||
        BIO_meth_set_read(meth, zc_bio_read) != 1 ||
        BIO_meth_set_ctrl(meth, zc_bio_ctrl) != 1 ||
        BIO_meth_set_create(meth, zc_bio_create) != 1 ||
        BIO_meth_set_destroy(meth, zc_bio_destroy) != 1) {
        BIO_meth_free(meth);
        return NULL;
    }
    return meth;
}

static void free_conn(zc_tls_conn *conn) {
    if (conn == NULL) return;
    if (conn->has_orig_flags && conn->fd >= 0) {
        restore_flags(conn->fd, conn->orig_flags);
        conn->has_orig_flags = 0;
    }
    if (conn->ssl != NULL) SSL_free(conn->ssl);
    if (conn->ctx != NULL) SSL_CTX_free(conn->ctx);
    if (conn->bio_meth != NULL) BIO_meth_free(conn->bio_meth);
    free(conn);
}

int32_t zc_tls_connect_fd(
    int32_t fd,
    const uint8_t *sni,
    size_t sni_len,
    const uint8_t *verify_host,
    size_t verify_host_len,
    const uint8_t *alpn_wire,
    size_t alpn_wire_len,
    const uint8_t *ca_file,
    size_t ca_file_len,
    uint64_t timeout_ms,
    uint64_t *handle_out,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (handle_out == NULL) {
        write_err(err_buf, err_cap, err_len_out, "null handle_out");
        return ZC_TLS_ERR_INVALID;
    }
    *handle_out = 0;
    if (err_len_out != NULL) *err_len_out = 0;
    if (fd < 0) {
        write_err(err_buf, err_cap, err_len_out, "invalid socket descriptor");
        return ZC_TLS_ERR_INVALID;
    }
    if (verify_host_len == 0) {
        write_err(err_buf, err_cap, err_len_out, "verify_host is required");
        return ZC_TLS_ERR_INVALID;
    }

    char verify_buf[ZC_TLS_MAX_HOST + 1];
    char sni_buf[ZC_TLS_MAX_HOST + 1];
    char ca_buf[ZC_TLS_MAX_PATH + 1];
    if (copy_bounded_cstr(verify_host, verify_host_len, verify_buf, sizeof(verify_buf)) != 0) {
        write_err(err_buf, err_cap, err_len_out, "invalid verify_host");
        return ZC_TLS_ERR_INVALID;
    }
    if (copy_bounded_cstr(sni, sni_len, sni_buf, sizeof(sni_buf)) != 0) {
        write_err(err_buf, err_cap, err_len_out, "invalid SNI hostname");
        return ZC_TLS_ERR_INVALID;
    }
    if (copy_bounded_cstr(ca_file, ca_file_len, ca_buf, sizeof(ca_buf)) != 0) {
        write_err(err_buf, err_cap, err_len_out, "invalid CA file path");
        return ZC_TLS_ERR_INVALID;
    }
    if (validate_alpn_wire(alpn_wire, alpn_wire_len) != 0) {
        write_err(err_buf, err_cap, err_len_out, "invalid ALPN protocol list");
        return ZC_TLS_ERR_INVALID;
    }

    zc_tls_conn *conn = (zc_tls_conn *)calloc(1, sizeof(zc_tls_conn));
    if (conn == NULL) {
        write_err(err_buf, err_cap, err_len_out, "out of memory");
        return ZC_TLS_ERR_CONNECT;
    }
    conn->fd = fd;

    int saved_flags = 0;
    if (set_nonblocking_flag(fd, 1, &saved_flags) != 0) {
        write_err(err_buf, err_cap, err_len_out, "failed to set socket non-blocking");
        free_conn(conn);
        return ZC_TLS_ERR_IO;
    }
    conn->orig_flags = saved_flags;
    conn->has_orig_flags = 1;

    ERR_clear_error();
    conn->ctx = SSL_CTX_new(TLS_client_method());
    if (conn->ctx == NULL) {
        write_ossl_err(err_buf, err_cap, err_len_out, "SSL_CTX_new failed");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_CONNECT;
    }

    if (SSL_CTX_set_min_proto_version(conn->ctx, TLS1_2_VERSION) != 1) {
        write_ossl_err(err_buf, err_cap, err_len_out, "failed to set TLS 1.2 minimum");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_CONNECT;
    }

    SSL_CTX_set_options(conn->ctx, SSL_OP_NO_COMPRESSION);
    SSL_CTX_set_verify(conn->ctx, SSL_VERIFY_PEER, NULL);

    if (ca_file_len > 0) {
        if (SSL_CTX_load_verify_locations(conn->ctx, ca_buf, NULL) != 1) {
            write_ossl_err(err_buf, err_cap, err_len_out, "failed to load CA file");
            restore_flags(fd, saved_flags);
            free_conn(conn);
            return ZC_TLS_ERR_VERIFY;
        }
    } else {
        if (SSL_CTX_set_default_verify_paths(conn->ctx) != 1) {
            write_ossl_err(err_buf, err_cap, err_len_out, "failed to load system CA paths");
            restore_flags(fd, saved_flags);
            free_conn(conn);
            return ZC_TLS_ERR_VERIFY;
        }
    }

    conn->ssl = SSL_new(conn->ctx);
    if (conn->ssl == NULL) {
        write_ossl_err(err_buf, err_cap, err_len_out, "SSL_new failed");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_CONNECT;
    }

    X509_VERIFY_PARAM *param = SSL_get0_param(conn->ssl);
    if (param == NULL) {
        write_err(err_buf, err_cap, err_len_out, "SSL_get0_param failed");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_CONNECT;
    }

    if (is_ip_literal(verify_buf)) {
        /* RFC 6066 §3 forbids IP literals in SNI; verify against IP SAN instead. */
        if (X509_VERIFY_PARAM_set1_ip_asc(param, verify_buf) != 1) {
            write_ossl_err(err_buf, err_cap, err_len_out, "invalid IP verification target");
            restore_flags(fd, saved_flags);
            free_conn(conn);
            return ZC_TLS_ERR_INVALID;
        }
    } else {
        X509_VERIFY_PARAM_set_hostflags(param, X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS);
        if (X509_VERIFY_PARAM_set1_host(param, verify_buf, 0) != 1) {
            write_ossl_err(err_buf, err_cap, err_len_out, "failed to set verify hostname");
            restore_flags(fd, saved_flags);
            free_conn(conn);
            return ZC_TLS_ERR_INVALID;
        }
        const char *effective_sni = sni_len > 0 ? sni_buf : verify_buf;
        if (!is_ip_literal(effective_sni)) {
            if (SSL_set_tlsext_host_name(conn->ssl, effective_sni) != 1) {
                write_ossl_err(err_buf, err_cap, err_len_out, "failed to set SNI");
                restore_flags(fd, saved_flags);
                free_conn(conn);
                return ZC_TLS_ERR_CONNECT;
            }
        }
    }

    if (alpn_wire_len > 0) {
        if (SSL_set_alpn_protos(conn->ssl, alpn_wire, (unsigned int)alpn_wire_len) != 0) {
            write_ossl_err(err_buf, err_cap, err_len_out, "failed to set ALPN protocols");
            restore_flags(fd, saved_flags);
            free_conn(conn);
            return ZC_TLS_ERR_INVALID;
        }
    }

    conn->bio_meth = create_socket_bio_method();
    if (conn->bio_meth == NULL) {
        write_err(err_buf, err_cap, err_len_out, "failed to allocate socket BIO method");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_CONNECT;
    }

    BIO *bio = BIO_new(conn->bio_meth);
    if (bio == NULL) {
        write_err(err_buf, err_cap, err_len_out, "BIO_new failed");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_CONNECT;
    }
    BIO_set_data(bio, (void *)(intptr_t)fd);
    BIO_set_init(bio, 1);
    /* SSL_set_bio takes ownership of bio (single ref shared for read/write). */
    SSL_set_bio(conn->ssl, bio, bio);

    /* Non-blocking async handshake setup mode: UINT64_MAX returns the configured connection
     * before any SSL_connect, to be driven one step at a time via zc_tls_handshake_step. */
    if (timeout_ms == UINT64_MAX) {
        *handle_out = (uint64_t)(uintptr_t)conn;
        return ZC_TLS_OK;
    }

    int64_t deadline = deadline_from_timeout(timeout_ms);
    for (;;) {
        ERR_clear_error();
        int ret = SSL_connect(conn->ssl);
        if (ret == 1) break;
        int ssl_err = SSL_get_error(conn->ssl, ret);
        if (ssl_err == SSL_ERROR_WANT_READ) {
            int w = wait_fd(fd, POLLIN, deadline);
            if (w == 0) {
                write_err(err_buf, err_cap, err_len_out, "TLS handshake timed out");
                restore_flags(fd, saved_flags);
                free_conn(conn);
                return ZC_TLS_ERR_TIMEOUT;
            }
            if (w < 0) {
                write_err(err_buf, err_cap, err_len_out, "poll failed during TLS handshake");
                restore_flags(fd, saved_flags);
                free_conn(conn);
                return ZC_TLS_ERR_IO;
            }
            continue;
        }
        if (ssl_err == SSL_ERROR_WANT_WRITE) {
            int w = wait_fd(fd, POLLOUT, deadline);
            if (w == 0) {
                write_err(err_buf, err_cap, err_len_out, "TLS handshake timed out");
                restore_flags(fd, saved_flags);
                free_conn(conn);
                return ZC_TLS_ERR_TIMEOUT;
            }
            if (w < 0) {
                write_err(err_buf, err_cap, err_len_out, "poll failed during TLS handshake");
                restore_flags(fd, saved_flags);
                free_conn(conn);
                return ZC_TLS_ERR_IO;
            }
            continue;
        }
        long vr = SSL_get_verify_result(conn->ssl);
        if (vr != X509_V_OK) {
            write_err(err_buf, err_cap, err_len_out, X509_verify_cert_error_string(vr));
            restore_flags(fd, saved_flags);
            free_conn(conn);
            return ZC_TLS_ERR_VERIFY;
        }
        write_ossl_err(err_buf, err_cap, err_len_out, "TLS handshake failed");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_HANDSHAKE;
    }

    /* Defense in depth: verify peer result and presence of leaf certificate after SSL_connect. */
    long vr = SSL_get_verify_result(conn->ssl);
    if (vr != X509_V_OK) {
        write_err(err_buf, err_cap, err_len_out, X509_verify_cert_error_string(vr));
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_VERIFY;
    }
    X509 *peer = SSL_get1_peer_certificate(conn->ssl);
    if (peer == NULL) {
        write_err(err_buf, err_cap, err_len_out, "peer did not present a certificate");
        restore_flags(fd, saved_flags);
        free_conn(conn);
        return ZC_TLS_ERR_VERIFY;
    }
    unsigned int fp_len = 0;
    if (X509_digest(peer, EVP_sha256(), conn->fingerprint, &fp_len) == 1 && fp_len == ZC_TLS_FP_LEN) {
        conn->has_fingerprint = 1;
    }
    X509_free(peer);

    *handle_out = (uint64_t)(uintptr_t)conn;
    return ZC_TLS_OK;
}

int32_t zc_tls_write(
    uint64_t handle,
    const uint8_t *data,
    size_t data_len,
    uint64_t timeout_ms,
    uint64_t *written_out,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (written_out != NULL) *written_out = 0;
    if (err_len_out != NULL) *err_len_out = 0;
    if (handle == 0) {
        write_err(err_buf, err_cap, err_len_out, "closed TLS stream");
        return ZC_TLS_ERR_CLOSED;
    }
    if (data_len == 0) return ZC_TLS_OK;
    if (data == NULL) {
        write_err(err_buf, err_cap, err_len_out, "null write buffer");
        return ZC_TLS_ERR_INVALID;
    }

    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    int64_t deadline = deadline_from_timeout(timeout_ms);
    size_t off = 0;
    while (off < data_len) {
        size_t rem = data_len - off;
        int chunk = rem > (size_t)INT_MAX ? INT_MAX : (int)rem;
        ERR_clear_error();
        int ret = SSL_write(conn->ssl, data + off, chunk);
        if (ret > 0) {
            off += (size_t)ret;
            if (written_out != NULL) *written_out = (uint64_t)off;
            continue;
        }
        int ssl_err = SSL_get_error(conn->ssl, ret);
        if (ssl_err == SSL_ERROR_WANT_READ) {
            int w = wait_fd(conn->fd, POLLIN, deadline);
            if (w == 0) {
                write_err(err_buf, err_cap, err_len_out, "TLS write timed out");
                return ZC_TLS_ERR_TIMEOUT;
            }
            if (w < 0) {
                write_err(err_buf, err_cap, err_len_out, "poll failed during TLS write");
                return ZC_TLS_ERR_IO;
            }
            continue;
        }
        if (ssl_err == SSL_ERROR_WANT_WRITE) {
            int w = wait_fd(conn->fd, POLLOUT, deadline);
            if (w == 0) {
                write_err(err_buf, err_cap, err_len_out, "TLS write timed out");
                return ZC_TLS_ERR_TIMEOUT;
            }
            if (w < 0) {
                write_err(err_buf, err_cap, err_len_out, "poll failed during TLS write");
                return ZC_TLS_ERR_IO;
            }
            continue;
        }
        if (ssl_err == SSL_ERROR_ZERO_RETURN) {
            write_err(err_buf, err_cap, err_len_out, "peer closed TLS stream");
            return ZC_TLS_ERR_CLOSED;
        }
        write_ossl_err(err_buf, err_cap, err_len_out, "TLS write failed");
        return ZC_TLS_ERR_IO;
    }
    return ZC_TLS_OK;
}

int32_t zc_tls_read(
    uint64_t handle,
    uint8_t *out,
    size_t out_cap,
    uint64_t timeout_ms,
    uint64_t *read_out,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (read_out != NULL) *read_out = 0;
    if (err_len_out != NULL) *err_len_out = 0;
    if (handle == 0) {
        write_err(err_buf, err_cap, err_len_out, "closed TLS stream");
        return ZC_TLS_ERR_CLOSED;
    }
    if (out_cap == 0) return ZC_TLS_OK;
    if (out == NULL) {
        write_err(err_buf, err_cap, err_len_out, "null read buffer");
        return ZC_TLS_ERR_INVALID;
    }

    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    int64_t deadline = deadline_from_timeout(timeout_ms);
    int chunk = out_cap > (size_t)INT_MAX ? INT_MAX : (int)out_cap;

    for (;;) {
        ERR_clear_error();
        int ret = SSL_read(conn->ssl, out, chunk);
        if (ret > 0) {
            if (read_out != NULL) *read_out = (uint64_t)ret;
            return ZC_TLS_OK;
        }
        int ssl_err = SSL_get_error(conn->ssl, ret);
        if (ssl_err == SSL_ERROR_WANT_READ) {
            int w = wait_fd(conn->fd, POLLIN, deadline);
            if (w == 0) {
                write_err(err_buf, err_cap, err_len_out, "TLS read timed out");
                return ZC_TLS_ERR_TIMEOUT;
            }
            if (w < 0) {
                write_err(err_buf, err_cap, err_len_out, "poll failed during TLS read");
                return ZC_TLS_ERR_IO;
            }
            continue;
        }
        if (ssl_err == SSL_ERROR_WANT_WRITE) {
            int w = wait_fd(conn->fd, POLLOUT, deadline);
            if (w == 0) {
                write_err(err_buf, err_cap, err_len_out, "TLS read timed out");
                return ZC_TLS_ERR_TIMEOUT;
            }
            if (w < 0) {
                write_err(err_buf, err_cap, err_len_out, "poll failed during TLS read");
                return ZC_TLS_ERR_IO;
            }
            continue;
        }
        if (ssl_err == SSL_ERROR_ZERO_RETURN) {
            if (read_out != NULL) *read_out = 0;
            return ZC_TLS_EOF;
        }
        if (ssl_err == SSL_ERROR_SYSCALL && ERR_peek_error() == 0 && ret == 0) {
            write_err(err_buf, err_cap, err_len_out, "unexpected EOF before TLS close_notify");
            return ZC_TLS_ERR_IO;
        }
        write_ossl_err(err_buf, err_cap, err_len_out, "TLS read failed");
        return ZC_TLS_ERR_IO;
    }
}

int32_t zc_tls_shutdown(uint64_t handle, uint64_t timeout_ms) {
    if (handle == 0) return ZC_TLS_OK;
    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    int64_t deadline = deadline_from_timeout(timeout_ms);
    for (int attempts = 0; attempts < 4; ++attempts) {
        ERR_clear_error();
        int ret = SSL_shutdown(conn->ssl);
        if (ret == 1) return ZC_TLS_OK;
        if (ret == 0) {
            if (timeout_ms == 0) return ZC_TLS_OK;
            int w = wait_fd(conn->fd, POLLIN, deadline);
            if (w <= 0) return ZC_TLS_OK;
            continue;
        }
        int ssl_err = SSL_get_error(conn->ssl, ret);
        if (ssl_err == SSL_ERROR_WANT_WRITE && timeout_ms > 0) {
            int w = wait_fd(conn->fd, POLLOUT, deadline);
            if (w <= 0) return ZC_TLS_OK;
            continue;
        }
        if (ssl_err == SSL_ERROR_WANT_READ && timeout_ms > 0) {
            int w = wait_fd(conn->fd, POLLIN, deadline);
            if (w <= 0) return ZC_TLS_OK;
            continue;
        }
        break;
    }
    return ZC_TLS_OK;
}

void zc_tls_close(uint64_t handle) {
    if (handle == 0) return;
    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    free_conn(conn);
}

int32_t zc_tls_peer_fingerprint(
    uint64_t handle,
    uint8_t *out,
    size_t out_cap,
    uint64_t *out_len
) {
    if (out_len != NULL) *out_len = 0;
    if (handle == 0) return ZC_TLS_ERR_CLOSED;
    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    if (!conn->has_fingerprint) return ZC_TLS_ERR_VERIFY;
    if (out == NULL || out_cap < ZC_TLS_FP_LEN) return ZC_TLS_ERR_INVALID;
    memcpy(out, conn->fingerprint, ZC_TLS_FP_LEN);
    if (out_len != NULL) *out_len = ZC_TLS_FP_LEN;
    return ZC_TLS_OK;
}

int32_t zc_tls_alpn(
    uint64_t handle,
    uint8_t *out,
    size_t out_cap,
    uint64_t *out_len
) {
    if (out_len != NULL) *out_len = 0;
    if (handle == 0) return ZC_TLS_ERR_CLOSED;
    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    const unsigned char *proto = NULL;
    unsigned int proto_len = 0;
    SSL_get0_alpn_selected(conn->ssl, &proto, &proto_len);
    if (proto == NULL || proto_len == 0) return ZC_TLS_OK;
    if (proto_len > ZC_TLS_MAX_ALPN || out == NULL || out_cap < proto_len) {
        return ZC_TLS_ERR_INVALID;
    }
    memcpy(out, proto, proto_len);
    if (out_len != NULL) *out_len = (uint64_t)proto_len;
    return ZC_TLS_OK;
}

#define ZC_TLS_WANT_READ  9
#define ZC_TLS_WANT_WRITE 10

static int32_t tls_verify_completed_handshake(
    zc_tls_conn *conn,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    long vr = SSL_get_verify_result(conn->ssl);
    if (vr != X509_V_OK) {
        write_err(err_buf, err_cap, err_len_out, X509_verify_cert_error_string(vr));
        return ZC_TLS_ERR_VERIFY;
    }
    X509 *peer = SSL_get1_peer_certificate(conn->ssl);
    if (peer == NULL) {
        write_err(err_buf, err_cap, err_len_out, "peer did not present a certificate");
        return ZC_TLS_ERR_VERIFY;
    }
    unsigned int fp_len = 0;
    if (X509_digest(peer, EVP_sha256(), conn->fingerprint, &fp_len) == 1 && fp_len == ZC_TLS_FP_LEN) {
        conn->has_fingerprint = 1;
    }
    X509_free(peer);
    return ZC_TLS_OK;
}

int32_t zc_tls_handshake_step(
    uint64_t handle,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (err_len_out != NULL) *err_len_out = 0;
    if (handle == 0) {
        write_err(err_buf, err_cap, err_len_out, "closed TLS stream");
        return ZC_TLS_ERR_CLOSED;
    }
    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    ERR_clear_error();
    int ret = SSL_connect(conn->ssl);
    if (ret == 1) {
        int32_t vr = tls_verify_completed_handshake(conn, err_buf, err_cap, err_len_out);
        if (vr != ZC_TLS_OK) return vr;
        return ZC_TLS_OK;
    }
    int ssl_err = SSL_get_error(conn->ssl, ret);
    if (ssl_err == SSL_ERROR_WANT_READ) return ZC_TLS_WANT_READ;
    if (ssl_err == SSL_ERROR_WANT_WRITE) return ZC_TLS_WANT_WRITE;
    long vr = SSL_get_verify_result(conn->ssl);
    if (vr != X509_V_OK) {
        write_err(err_buf, err_cap, err_len_out, X509_verify_cert_error_string(vr));
        return ZC_TLS_ERR_VERIFY;
    }
    write_ossl_err(err_buf, err_cap, err_len_out, "TLS handshake failed");
    return ZC_TLS_ERR_HANDSHAKE;
}

int32_t zc_tls_read_step(
    uint64_t handle,
    uint8_t *out,
    size_t out_cap,
    uint64_t *read_out,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (read_out != NULL) *read_out = 0;
    if (err_len_out != NULL) *err_len_out = 0;
    if (handle == 0) {
        write_err(err_buf, err_cap, err_len_out, "closed TLS stream");
        return ZC_TLS_ERR_CLOSED;
    }
    if (out_cap == 0) return ZC_TLS_OK;
    if (out == NULL) {
        write_err(err_buf, err_cap, err_len_out, "null read buffer");
        return ZC_TLS_ERR_INVALID;
    }
    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    int chunk = out_cap > (size_t)INT_MAX ? INT_MAX : (int)out_cap;
    ERR_clear_error();
    int ret = SSL_read(conn->ssl, out, chunk);
    if (ret > 0) {
        if (read_out != NULL) *read_out = (uint64_t)ret;
        return ZC_TLS_OK;
    }
    int ssl_err = SSL_get_error(conn->ssl, ret);
    if (ssl_err == SSL_ERROR_WANT_READ) return ZC_TLS_WANT_READ;
    if (ssl_err == SSL_ERROR_WANT_WRITE) return ZC_TLS_WANT_WRITE;
    if (ssl_err == SSL_ERROR_ZERO_RETURN) return ZC_TLS_EOF;
    if (ssl_err == SSL_ERROR_SYSCALL && ERR_peek_error() == 0 && ret == 0) {
        write_err(err_buf, err_cap, err_len_out, "unexpected EOF before TLS close_notify");
        return ZC_TLS_ERR_IO;
    }
    write_ossl_err(err_buf, err_cap, err_len_out, "TLS read failed");
    return ZC_TLS_ERR_IO;
}

int32_t zc_tls_write_step(
    uint64_t handle,
    const uint8_t *data,
    size_t data_len,
    uint64_t *written_out,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (written_out != NULL) *written_out = 0;
    if (err_len_out != NULL) *err_len_out = 0;
    if (handle == 0) {
        write_err(err_buf, err_cap, err_len_out, "closed TLS stream");
        return ZC_TLS_ERR_CLOSED;
    }
    if (data_len == 0) return ZC_TLS_OK;
    if (data == NULL) {
        write_err(err_buf, err_cap, err_len_out, "null write buffer");
        return ZC_TLS_ERR_INVALID;
    }
    zc_tls_conn *conn = (zc_tls_conn *)(uintptr_t)handle;
    int chunk = data_len > (size_t)INT_MAX ? INT_MAX : (int)data_len;
    ERR_clear_error();
    int ret = SSL_write(conn->ssl, data, chunk);
    if (ret > 0) {
        if (written_out != NULL) *written_out = (uint64_t)ret;
        return ZC_TLS_OK;
    }
    int ssl_err = SSL_get_error(conn->ssl, ret);
    if (ssl_err == SSL_ERROR_WANT_READ) return ZC_TLS_WANT_READ;
    if (ssl_err == SSL_ERROR_WANT_WRITE) return ZC_TLS_WANT_WRITE;
    if (ssl_err == SSL_ERROR_ZERO_RETURN) {
        write_err(err_buf, err_cap, err_len_out, "peer closed TLS stream");
        return ZC_TLS_ERR_CLOSED;
    }
    write_ossl_err(err_buf, err_cap, err_len_out, "TLS write failed");
    return ZC_TLS_ERR_IO;
}
