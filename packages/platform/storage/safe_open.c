/* Narrow descriptor-relative open helper for `packages/platform/storage`.
 *
 * Why this file exists: `std.sys.Fs` has no `openat(dirfd, ...)` operation, while
 * `SafePath.open` must pin each directory component with `O_NOFOLLOW | O_DIRECTORY`
 * so a writable parent cannot swap a component for a symlink between validation and use.
 * The helpers only open the already-canonicalized root or one single path component relative
 * to a directory descriptor; policy and path validation stay in Blood (`safe_path.blood`,
 * `storage_pure`).
 */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <string.h>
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

static int32_t open_flags_at(int dirfd, const char *path, int flags) {
    int fd;
    do {
        fd = openat(dirfd, path, flags);
    } while (fd < 0 && errno == EINTR);
    if (fd < 0) return errno > 0 ? -errno : -EIO;
    return (int32_t)fd;
}

int32_t zc_storage_open_root(const uint8_t *path, size_t path_len) {
    char cpath[4096];
    int32_t check = copy_cstr(path, path_len, cpath);
    if (check != 0) return check;
    if (cpath[0] != '/') return -EINVAL;
    return open_flags_at(AT_FDCWD, cpath, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_DIRECTORY);
}

int32_t zc_storage_open_component(int32_t dirfd, const uint8_t *name, size_t name_len, int32_t is_last) {
    char path[4096];
    int32_t check = copy_cstr(name, name_len, path);
    if (check != 0) return check;
    /* Exactly one ordinary path component: never a traversal, nested path, or slash. */
    if (strcmp(path, ".") == 0 || strcmp(path, "..") == 0) return -EINVAL;
    for (size_t i = 0; i < name_len; ++i) {
        if (path[i] == '/') return -EINVAL;
    }
    int flags = O_RDONLY | O_NOFOLLOW | O_CLOEXEC;
    if (is_last != 0) {
        flags |= O_NONBLOCK;
    } else {
        flags |= O_DIRECTORY;
    }
    return open_flags_at((int)dirfd, path, flags);
}

int32_t zc_storage_lstat_owner(const uint8_t *path, size_t path_len, uint32_t *uid_out, uint32_t *gid_out) {
    if (uid_out == NULL || gid_out == NULL) return -EINVAL;
    char cpath[4096];
    int32_t check = copy_cstr(path, path_len, cpath);
    if (check != 0) return check;
    struct stat st;
    if (lstat(cpath, &st) != 0) return errno > 0 ? -errno : -EIO;
    *uid_out = (uint32_t)st.st_uid;
    *gid_out = (uint32_t)st.st_gid;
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
