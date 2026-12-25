/* Narrow system DNS resolution shim (`getaddrinfo`) for `packages/platform/dns_native`.
 *
 * Design decisions:
 * - Resolves hostnames to raw IPv4 (4 bytes) / IPv6 (16 bytes) records via POSIX `getaddrinfo`
 *   with `AF_UNSPEC` and `SOCK_STREAM` (deduplicated, preserving system ordering).
 * - Never opens sockets, never dials, and never caches state globally; the caller always runs
 *   `network_policy.validate_and_pin` on the returned list before connecting.
 * - Rejects empty/oversized/NUL-containing hostnames and enforces a strict caller output cap.
 */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <arpa/inet.h>
#include <netdb.h>
#include <pthread.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>

#define ZC_DNS_OK             0
#define ZC_DNS_ERR_INVALID    1
#define ZC_DNS_ERR_NOT_FOUND  2
#define ZC_DNS_ERR_FAILED     3

#define ZC_DNS_MAX_HOST       255
/* Binary record layout: [family: 1 byte (4 or 6)][ip bytes: 16 bytes (IPv4 uses first 4, rest 0)] */
#define ZC_DNS_REC_BYTES      17

static void write_err(uint8_t *buf, size_t cap, uint64_t *len_out, const char *msg) {
    if (len_out != NULL) *len_out = 0;
    if (buf == NULL || cap == 0 || msg == NULL) return;
    size_t n = strlen(msg);
    if (n > cap) n = cap;
    memcpy(buf, msg, n);
    if (len_out != NULL) *len_out = (uint64_t)n;
}

static int record_exists(const uint8_t *out, uint64_t count, uint8_t fam, const uint8_t *ip, size_t ip_len) {
    for (uint64_t i = 0; i < count; ++i) {
        const uint8_t *rec = out + (size_t)i * ZC_DNS_REC_BYTES;
        if (rec[0] == fam && memcmp(rec + 1, ip, ip_len) == 0) {
            return 1;
        }
    }
    return 0;
}

static int is_not_found_rc(int rc) {
    if (rc == EAI_NONAME) return 1;
#ifdef EAI_NODATA
    if (rc == EAI_NODATA) return 1;
#endif
    return 0;
}

int32_t zc_dns_resolve(
    const uint8_t *host,
    size_t host_len,
    uint8_t *out_recs,
    size_t out_cap,
    uint64_t *out_count,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (out_count != NULL) *out_count = 0;
    if (err_len_out != NULL) *err_len_out = 0;

    if (host == NULL || host_len == 0 || host_len > ZC_DNS_MAX_HOST || out_recs == NULL || out_count == NULL) {
        write_err(err_buf, err_cap, err_len_out, "invalid DNS lookup arguments");
        return ZC_DNS_ERR_INVALID;
    }

    char host_cstr[ZC_DNS_MAX_HOST + 1];
    for (size_t i = 0; i < host_len; ++i) {
        if (host[i] == 0) {
            write_err(err_buf, err_cap, err_len_out, "hostname contains NUL byte");
            return ZC_DNS_ERR_INVALID;
        }
        host_cstr[i] = (char)host[i];
    }
    host_cstr[host_len] = '\0';

    uint64_t max_recs = (uint64_t)(out_cap / ZC_DNS_REC_BYTES);
    if (max_recs == 0) {
        write_err(err_buf, err_cap, err_len_out, "output buffer too small");
        return ZC_DNS_ERR_INVALID;
    }

    struct addrinfo hints;
    memset(&hints, 0, sizeof(hints));
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_ADDRCONFIG;

    struct addrinfo *res = NULL;
    int rc = getaddrinfo(host_cstr, NULL, &hints, &res);
    if (rc != 0 || res == NULL) {
        if (is_not_found_rc(rc)) {
            write_err(err_buf, err_cap, err_len_out, gai_strerror(rc));
            return ZC_DNS_ERR_NOT_FOUND;
        }
        /* Retry once without AI_ADDRCONFIG for loopback-only environments (e.g., containers). */
        hints.ai_flags = 0;
        rc = getaddrinfo(host_cstr, NULL, &hints, &res);
        if (rc != 0 || res == NULL) {
            write_err(err_buf, err_cap, err_len_out, rc != 0 ? gai_strerror(rc) : "no addresses returned");
            return is_not_found_rc(rc) ? ZC_DNS_ERR_NOT_FOUND : ZC_DNS_ERR_FAILED;
        }
    }

    uint64_t count = 0;
    for (struct addrinfo *cur = res; cur != NULL && count < max_recs; cur = cur->ai_next) {
        if (cur->ai_family == AF_INET && cur->ai_addrlen >= sizeof(struct sockaddr_in)) {
            const struct sockaddr_in *sa = (const struct sockaddr_in *)cur->ai_addr;
            const uint8_t *ip = (const uint8_t *)&sa->sin_addr;
            if (!record_exists(out_recs, count, 4, ip, 4)) {
                uint8_t *dst = out_recs + (size_t)count * ZC_DNS_REC_BYTES;
                memset(dst, 0, ZC_DNS_REC_BYTES);
                dst[0] = 4;
                memcpy(dst + 1, ip, 4);
                count += 1;
            }
        } else if (cur->ai_family == AF_INET6 && cur->ai_addrlen >= sizeof(struct sockaddr_in6)) {
            const struct sockaddr_in6 *sa6 = (const struct sockaddr_in6 *)cur->ai_addr;
            const uint8_t *ip6 = (const uint8_t *)&sa6->sin6_addr;
            if (!record_exists(out_recs, count, 6, ip6, 16)) {
                uint8_t *dst = out_recs + (size_t)count * ZC_DNS_REC_BYTES;
                dst[0] = 6;
                memcpy(dst + 1, ip6, 16);
                count += 1;
            }
        }
    }

    freeaddrinfo(res);
    if (count == 0) {
        write_err(err_buf, err_cap, err_len_out, "no supported IPv4/IPv6 addresses returned");
        return ZC_DNS_ERR_NOT_FOUND;
    }
    *out_count = count;
    return ZC_DNS_OK;
}

#define ZC_DNS_PENDING 4

typedef struct {
    pthread_mutex_t lock;
    int refs;
    int done;
    int32_t rc;
    uint64_t count;
    uint64_t err_len;
    uint8_t recs[64u * ZC_DNS_REC_BYTES];
    uint8_t err[256];
    char host[ZC_DNS_MAX_HOST + 1];
} zc_dns_job;

static void dns_job_release_locked(zc_dns_job *job) {
    job->refs -= 1;
}

static void *dns_job_thread(void *arg) {
    zc_dns_job *job = (zc_dns_job *)arg;
    int32_t rc = zc_dns_resolve(
        (const uint8_t *)job->host,
        strlen(job->host),
        job->recs,
        sizeof(job->recs),
        &job->count,
        job->err,
        sizeof(job->err),
        &job->err_len
    );
    int free_it = 0;
    pthread_mutex_lock(&job->lock);
    job->done = 1;
    job->rc = rc;
    dns_job_release_locked(job);
    if (job->refs == 0) free_it = 1;
    pthread_mutex_unlock(&job->lock);
    if (free_it) {
        pthread_mutex_destroy(&job->lock);
        free(job);
    }
    return NULL;
}

int32_t zc_dns_resolve_start(
    const uint8_t *host,
    size_t host_len,
    uint64_t *handle_out,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (handle_out == NULL) return ZC_DNS_ERR_INVALID;
    *handle_out = 0;
    if (err_len_out != NULL) *err_len_out = 0;
    if (host == NULL || host_len == 0 || host_len > ZC_DNS_MAX_HOST) {
        write_err(err_buf, err_cap, err_len_out, "invalid DNS lookup arguments");
        return ZC_DNS_ERR_INVALID;
    }
    for (size_t i = 0; i < host_len; ++i) {
        if (host[i] == 0) {
            write_err(err_buf, err_cap, err_len_out, "hostname contains NUL byte");
            return ZC_DNS_ERR_INVALID;
        }
    }
    zc_dns_job *job = (zc_dns_job *)calloc(1, sizeof(zc_dns_job));
    if (job == NULL) {
        write_err(err_buf, err_cap, err_len_out, "out of memory");
        return ZC_DNS_ERR_FAILED;
    }
    if (pthread_mutex_init(&job->lock, NULL) != 0) {
        free(job);
        write_err(err_buf, err_cap, err_len_out, "failed to initialize DNS job lock");
        return ZC_DNS_ERR_FAILED;
    }
    memcpy(job->host, host, host_len);
    job->host[host_len] = '\0';
    job->refs = 2;
    pthread_attr_t attr;
    if (pthread_attr_init(&attr) != 0) {
        pthread_mutex_destroy(&job->lock);
        free(job);
        write_err(err_buf, err_cap, err_len_out, "failed to initialize thread attributes");
        return ZC_DNS_ERR_FAILED;
    }
    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
    pthread_t tid;
    int rc = pthread_create(&tid, &attr, dns_job_thread, job);
    pthread_attr_destroy(&attr);
    if (rc != 0) {
        pthread_mutex_destroy(&job->lock);
        free(job);
        write_err(err_buf, err_cap, err_len_out, "failed to start DNS resolver thread");
        return ZC_DNS_ERR_FAILED;
    }
    *handle_out = (uint64_t)(uintptr_t)job;
    return ZC_DNS_OK;
}

int32_t zc_dns_resolve_poll(
    uint64_t handle,
    uint8_t *out_recs,
    size_t out_cap,
    uint64_t *out_count,
    uint8_t *err_buf,
    size_t err_cap,
    uint64_t *err_len_out
) {
    if (out_count != NULL) *out_count = 0;
    if (err_len_out != NULL) *err_len_out = 0;
    if (handle == 0 || out_recs == NULL || out_count == NULL) return ZC_DNS_ERR_INVALID;
    zc_dns_job *job = (zc_dns_job *)(uintptr_t)handle;
    pthread_mutex_lock(&job->lock);
    if (!job->done) {
        pthread_mutex_unlock(&job->lock);
        return ZC_DNS_PENDING;
    }
    int32_t rc = job->rc;
    if (rc == ZC_DNS_OK) {
        uint64_t max_recs = (uint64_t)(out_cap / ZC_DNS_REC_BYTES);
        uint64_t n = job->count < max_recs ? job->count : max_recs;
        memcpy(out_recs, job->recs, (size_t)n * ZC_DNS_REC_BYTES);
        *out_count = n;
    } else {
        if (err_len_out != NULL) *err_len_out = 0;
        if (err_buf != NULL && err_cap > 0 && job->err_len > 0) {
            uint64_t n = job->err_len < err_cap ? job->err_len : err_cap;
            if (n > sizeof(job->err)) n = sizeof(job->err);
            memcpy(err_buf, job->err, (size_t)n);
            if (err_len_out != NULL) *err_len_out = n;
        }
    }
    dns_job_release_locked(job);
    int free_it = job->refs == 0;
    pthread_mutex_unlock(&job->lock);
    if (free_it) {
        pthread_mutex_destroy(&job->lock);
        free(job);
    }
    return rc;
}

void zc_dns_resolve_cancel(uint64_t handle) {
    if (handle == 0) return;
    zc_dns_job *job = (zc_dns_job *)(uintptr_t)handle;
    pthread_mutex_lock(&job->lock);
    dns_job_release_locked(job);
    int free_it = job->refs == 0;
    pthread_mutex_unlock(&job->lock);
    if (free_it) {
        pthread_mutex_destroy(&job->lock);
        free(job);
    }
}
