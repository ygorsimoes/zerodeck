/* Fault-injection shim for independent validation of finding 04.
 *
 * Loaded via LD_PRELOAD into a `zerodeckctl` child process; it never modifies production code.
 * Modes (ZERODECK_F04_FAULT):
 *   rename_fail_nth : fail the Nth rename() with EIO
 *   rename_exit_nth : _exit(137) immediately before the Nth rename()
 *   readdir_fail_nth: return NULL with EIO on the Nth readdir()/readdir64() call
 *   fsync_fail_nth  : fail the Nth fsync()
 *   fsync_dir_fail_nth: fail the Nth directory fsync()
 *   fsync_after_rename_fail: fail the first directory fsync after a successful rename matching
 *                            ZERODECK_F04_MATCH_OLD / ZERODECK_F04_MATCH_NEW
 *
 * fsync modes accept ZERODECK_F04_FSYNC_MATCH to filter by the open fd's /proc/self/fd path.
 *
 * Rename faults can also match by path substring instead of positional index:
 * `ZERODECK_F04_MATCH_OLD` must occur in oldpath and `ZERODECK_F04_MATCH_NEW` in
 * newpath (either may be omitted; both unset uses ZERODECK_F04_N).
 */
#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int rename_calls = 0;
static int rename_track_calls = 0;
static int readdir_calls = 0;
static int fsync_calls = 0;
static int dir_fsync_calls = 0;
static int fail_next_dir_fsync = 0;

static int env_int(const char *name, int fallback) {
    const char *value = getenv(name);
    if (value == NULL) {
        return fallback;
    }
    return atoi(value);
}

static int want(const char *mode) {
    const char *fault = getenv("ZERODECK_F04_FAULT");
    return fault != NULL && strcmp(fault, mode) == 0;
}

static int matches_substring(const char *env_name, const char *path) {
    const char *needle = getenv(env_name);
    return needle == NULL || needle[0] == '\0' || strstr(path, needle) != NULL;
}

static int rename_selected(int call, const char *oldpath, const char *newpath) {
    const char *match_old = getenv("ZERODECK_F04_MATCH_OLD");
    const char *match_new = getenv("ZERODECK_F04_MATCH_NEW");
    if ((match_old != NULL && match_old[0] != '\0')
        || (match_new != NULL && match_new[0] != '\0')) {
        return matches_substring("ZERODECK_F04_MATCH_OLD", oldpath)
               && matches_substring("ZERODECK_F04_MATCH_NEW", newpath);
    }
    int nth = env_int("ZERODECK_F04_N", 0);
    return nth > 0 && call == nth;
}

int rename(const char *oldpath, const char *newpath) {
    static int (*real_rename)(const char *, const char *) = NULL;
    if (real_rename == NULL) {
        real_rename = dlsym(RTLD_NEXT, "rename");
    }
    int trace = env_int("ZERODECK_F04_TRACE", 0);
    if (want("rename_fail_nth") || want("rename_exit_nth")) {
        int call = ++rename_calls;
        if (trace) {
            fprintf(stderr, "F04 rename #%d: %s -> %s\n", call, oldpath, newpath);
        }
        if (rename_selected(call, oldpath, newpath)) {
            if (want("rename_exit_nth")) {
                fprintf(stderr, "F04 crash before rename #%d: %s -> %s\n", call, oldpath, newpath);
                _exit(137);
            }
            fprintf(stderr, "F04 EIO on rename #%d: %s -> %s\n", call, oldpath, newpath);
            errno = EIO;
            return -1;
        }
    }
    int result = real_rename(oldpath, newpath);
    if (result == 0 && want("fsync_after_rename_fail")) {
        int call = ++rename_track_calls;
        if (rename_selected(call, oldpath, newpath)) {
            fail_next_dir_fsync = 1;
            if (trace) {
                fprintf(stderr, "F04 armed dir fsync failure after rename #%d: %s -> %s\n",
                        call, oldpath, newpath);
            }
        }
    }
    return result;
}

static struct dirent *fault_readdir(const char *symbol, void *dirp,
                                    struct dirent *(*real_fn)(void *)) {
    int nth = env_int("ZERODECK_F04_N", 0);
    int trace = env_int("ZERODECK_F04_TRACE", 0);
    int call = ++readdir_calls;
    if (trace) {
        fprintf(stderr, "F04 %s #%d\n", symbol, call);
    }
    if (want("readdir_fail_nth") && nth > 0 && call == nth) {
        fprintf(stderr, "F04 EIO on %s #%d\n", symbol, call);
        errno = EIO;
        return NULL;
    }
    return real_fn(dirp);
}

struct dirent *readdir(DIR *dirp) {
    static struct dirent *(*real_readdir)(DIR *) = NULL;
    if (real_readdir == NULL) {
        real_readdir = dlsym(RTLD_NEXT, "readdir");
    }
    return fault_readdir("readdir", dirp, (struct dirent *(*)(void *))real_readdir);
}

struct dirent64 *readdir64(DIR *dirp) {
    static struct dirent64 *(*real_readdir64)(DIR *) = NULL;
    if (real_readdir64 == NULL) {
        real_readdir64 = dlsym(RTLD_NEXT, "readdir64");
    }
    return (struct dirent64 *)fault_readdir("readdir64", dirp,
                                            (struct dirent *(*)(void *))real_readdir64);
}

static int fd_is_dir(int fd) {
    struct stat st;
    if (fstat(fd, &st) != 0) {
        return 0;
    }
    return S_ISDIR(st.st_mode);
}

static int fd_matches_path(int fd) {
    const char *needle = getenv("ZERODECK_F04_FSYNC_MATCH");
    if (needle == NULL || needle[0] == '\0') {
        return 1;
    }
    char link[64];
    char target[4096];
    snprintf(link, sizeof(link), "/proc/self/fd/%d", fd);
    ssize_t length = readlink(link, target, sizeof(target) - 1);
    if (length < 0) {
        return 0;
    }
    target[length] = '\0';
    return strstr(target, needle) != NULL;
}

int fsync(int fd) {
    static int (*real_fsync)(int) = NULL;
    if (real_fsync == NULL) {
        real_fsync = dlsym(RTLD_NEXT, "fsync");
    }
    int trace = env_int("ZERODECK_F04_TRACE", 0);
    int is_dir = fd_is_dir(fd);
    if (trace || want("fsync_trace")) {
        fprintf(stderr, "F04 fsync(fd=%d, dir=%d)\n", fd, is_dir);
    }
    if (want("fsync_after_rename_fail") && fail_next_dir_fsync && is_dir
        && fd_matches_path(fd)) {
        fail_next_dir_fsync = 0;
        fprintf(stderr, "F04 EIO on directory fsync(fd=%d) after rename\n", fd);
        errno = EIO;
        return -1;
    }
    if (want("fsync_fail_nth")) {
        int call = ++fsync_calls;
        int nth = env_int("ZERODECK_F04_N", 0);
        if (nth > 0 && call == nth && fd_matches_path(fd)) {
            fprintf(stderr, "F04 EIO on fsync #%d(fd=%d)\n", call, fd);
            errno = EIO;
            return -1;
        }
    } else if (want("fsync_dir_fail_nth") && is_dir && fd_matches_path(fd)) {
        int call = ++dir_fsync_calls;
        int nth = env_int("ZERODECK_F04_N", 0);
        if (nth > 0 && call == nth) {
            fprintf(stderr, "F04 EIO on directory fsync #%d(fd=%d)\n", call, fd);
            errno = EIO;
            return -1;
        }
    }
    return real_fsync(fd);
}
