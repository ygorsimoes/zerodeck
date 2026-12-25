/* Narrow audited libsodium Ed25519 shim for `packages/lifecycle/trust_crypto`.
 *
 * Replaces Blood's early pre-alpha unaudited `std.crypto.ed25519_*` backend with
 * audited libsodium (`crypto_sign_seed_keypair`, `crypto_sign_keypair`,
 * `crypto_sign_detached`, `crypto_sign_verify_detached`, and
 * `crypto_core_ed25519_is_valid_point`).
 *
 * Design decisions:
 * - Zero `dlsym`, zero heap allocation, zero global mutable state beyond
 *   libsodium's thread-safe one-time `sodium_init()`.
 * - Fail-closed: if `sodium_init() < 0`, every entry point returns an error.
 * - Strict verification: checks exact lengths, prime-order non-identity canonical
 *   public key via `crypto_core_ed25519_is_valid_point`, and strict detached
 *   verification via `crypto_sign_verify_detached` (canonical scalar `S < L` and
 *   canonical non-small-order `R` in libsodium >= 1.0.18).
 * - Secret key buffers derived on the stack are wiped with `sodium_memzero`
 *   before returning on every path.
 */
#include <stddef.h>
#include <stdint.h>

#include <sodium.h>

#define Z_SODIUM_OK         0
#define Z_SODIUM_ERR_INIT  -1
#define Z_SODIUM_ERR_LEN   -2
#define Z_SODIUM_ERR_BAD   -3

static const uint8_t Z_SODIUM_EMPTY = 0;

static int ensure_sodium(void) {
    if (sodium_init() < 0) {
        return Z_SODIUM_ERR_INIT;
    }
    return Z_SODIUM_OK;
}

int32_t z_sodium_pk_from_seed(
    const uint8_t *seed,
    size_t seed_len,
    uint8_t *pk_out,
    size_t pk_len
) {
    if (ensure_sodium() != Z_SODIUM_OK) {
        return Z_SODIUM_ERR_INIT;
    }
    if (seed == NULL || seed_len != crypto_sign_SEEDBYTES ||
        pk_out == NULL || pk_len != crypto_sign_PUBLICKEYBYTES) {
        return Z_SODIUM_ERR_LEN;
    }
    uint8_t sk[crypto_sign_SECRETKEYBYTES];
    int rc = crypto_sign_seed_keypair(pk_out, sk, seed);
    sodium_memzero(sk, sizeof(sk));
    if (rc != 0) {
        sodium_memzero(pk_out, pk_len);
        return Z_SODIUM_ERR_BAD;
    }
    return Z_SODIUM_OK;
}

int32_t z_sodium_keypair(
    uint8_t *pk_out,
    size_t pk_len,
    uint8_t *sk_out,
    size_t sk_len
) {
    if (ensure_sodium() != Z_SODIUM_OK) {
        return Z_SODIUM_ERR_INIT;
    }
    if (pk_out == NULL || pk_len != crypto_sign_PUBLICKEYBYTES ||
        sk_out == NULL || sk_len != crypto_sign_SECRETKEYBYTES) {
        return Z_SODIUM_ERR_LEN;
    }
    int rc = crypto_sign_keypair(pk_out, sk_out);
    if (rc != 0) {
        sodium_memzero(pk_out, pk_len);
        sodium_memzero(sk_out, sk_len);
        return Z_SODIUM_ERR_BAD;
    }
    return Z_SODIUM_OK;
}

int32_t z_sodium_sign_detached(
    const uint8_t *seed,
    size_t seed_len,
    const uint8_t *msg,
    size_t msg_len,
    uint8_t *sig_out,
    size_t sig_len
) {
    if (ensure_sodium() != Z_SODIUM_OK) {
        return Z_SODIUM_ERR_INIT;
    }
    if (seed == NULL || seed_len != crypto_sign_SEEDBYTES ||
        sig_out == NULL || sig_len != crypto_sign_BYTES) {
        return Z_SODIUM_ERR_LEN;
    }
    if (msg_len > 0 && msg == NULL) {
        return Z_SODIUM_ERR_LEN;
    }
    const uint8_t *msg_ptr = msg_len > 0 ? msg : &Z_SODIUM_EMPTY;
    uint8_t pk[crypto_sign_PUBLICKEYBYTES];
    uint8_t sk[crypto_sign_SECRETKEYBYTES];
    int rc = crypto_sign_seed_keypair(pk, sk, seed);
    if (rc != 0) {
        sodium_memzero(sk, sizeof(sk));
        return Z_SODIUM_ERR_BAD;
    }
    unsigned long long actual_sig_len = 0;
    rc = crypto_sign_detached(
        sig_out,
        &actual_sig_len,
        msg_ptr,
        (unsigned long long)msg_len,
        sk
    );
    sodium_memzero(sk, sizeof(sk));
    if (rc != 0 || actual_sig_len != crypto_sign_BYTES) {
        sodium_memzero(sig_out, sig_len);
        return Z_SODIUM_ERR_BAD;
    }
    return Z_SODIUM_OK;
}

int32_t z_sodium_verify_detached(
    const uint8_t *msg,
    size_t msg_len,
    const uint8_t *sig,
    size_t sig_len,
    const uint8_t *pk,
    size_t pk_len
) {
    if (ensure_sodium() != Z_SODIUM_OK) {
        return Z_SODIUM_ERR_INIT;
    }
    if (pk == NULL || pk_len != crypto_sign_PUBLICKEYBYTES ||
        sig == NULL || sig_len != crypto_sign_BYTES) {
        return Z_SODIUM_ERR_LEN;
    }
    if (msg_len > 0 && msg == NULL) {
        return Z_SODIUM_ERR_LEN;
    }
    if (crypto_core_ed25519_is_valid_point(pk) != 1) {
        return Z_SODIUM_ERR_BAD;
    }
    const uint8_t *msg_ptr = msg_len > 0 ? msg : &Z_SODIUM_EMPTY;
    if (crypto_sign_verify_detached(
            sig,
            msg_ptr,
            (unsigned long long)msg_len,
            pk
        ) != 0) {
        return Z_SODIUM_ERR_BAD;
    }
    return Z_SODIUM_OK;
}
