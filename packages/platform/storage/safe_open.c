/* Minimal libc shim for `packages/platform/storage`.
 *
 * Why this file exists: the descriptor-relative opens (`open`/`openat`), `lstat` and
 * `st_uid`/`st_gid` decoding live in Blood (`safe_open.blood` over explicit `ffi.symbols`
 * entries), but `std.sys.Fs` has no `statvfs(2)` or `umask(2)` binding. Only those two calls
 * remain here; policy and path validation stay in Blood (`safe_open.blood`, `safe_path.blood`,
 * `storage_pure`).
 */
#include <errno.h>
#include <stdint.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/types.h>
#include <unistd.h>

static int32_t copy_cstr(const uint8_t *name, size_t name_len, char *out) {
    if (name == NULL || name_len == 0 || name_len >= 4096) return -EINVAL;
    for (size_t i = 0; i < name_len; ++i) {
        if (name[i] == 0) return -EINVAL;
        out[i] = (char)name[i];
    }
    out[name_len] = '\0';
    return 0;
}

int32_t zc_storage_statvfs(const uint8_t *path, size_t path_len, uint64_t *free_bytes_out) {
    if (free_bytes_out == NULL) return -EINVAL;
    *free_bytes_out = 0;
    char cpath[4096];
    int32_t check = copy_cstr(path, path_len, cpath);
    if (check != 0) return check;
    struct statvfs stv;
    int rc;
    do {
        rc = statvfs(cpath, &stv);
    } while (rc != 0 && errno == EINTR);
    if (rc != 0) return errno > 0 ? -errno : -EIO;
    uint64_t avail = (uint64_t)stv.f_bavail;
    uint64_t bsize = stv.f_frsize > 0 ? (uint64_t)stv.f_frsize : (uint64_t)stv.f_bsize;
    if (avail == 0 || bsize == 0) {
        *free_bytes_out = 0;
    } else if (avail > UINT64_MAX / bsize) {
        *free_bytes_out = UINT64_MAX;
    } else {
        *free_bytes_out = avail * bsize;
    }
    return 0;
}

/* Process-global and NOT thread-safe: strictly for sequential unit tests only. */
uint32_t zc_storage_umask(uint32_t mask) {
    return (uint32_t)umask((mode_t)mask);
}
