/* Narrow descriptor-relative open helper for `packages/platform/storage`.
 *
 * Why this file exists: `std.sys.Fs` has no `openat(dirfd, ...)` operation, while
 * `SafePath.open` must pin each directory component with `O_NOFOLLOW | O_DIRECTORY`
 * so a writable parent cannot swap a component for a symlink between validation and use.
 * The helper only opens one component relative to a directory descriptor; policy and
 * path validation stay in Blood (`safe_path.blood`, `storage_pure`).
 */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

int32_t zc_storage_open_component(int32_t dirfd, const uint8_t *name, size_t name_len, int32_t is_last) {
    if (name == NULL || name_len == 0 || name_len >= 4096) return -EINVAL;
    char path[4096];
    for (size_t i = 0; i < name_len; ++i) {
        if (name[i] == 0) return -EINVAL;
        path[i] = (char)name[i];
    }
    path[name_len] = '\0';
    int flags = O_RDONLY | O_NOFOLLOW | O_CLOEXEC;
    if (is_last != 0) {
        flags |= O_NONBLOCK;
    } else {
        flags |= O_DIRECTORY;
    }
    int fd;
    do {
        fd = openat((int)dirfd, path, flags);
    } while (fd < 0 && errno == EINTR);
    if (fd < 0) return errno > 0 ? -errno : -EIO;
    return (int32_t)fd;
}

uint32_t zc_storage_umask(uint32_t mask) {
    return (uint32_t)umask((mode_t)mask);
}
