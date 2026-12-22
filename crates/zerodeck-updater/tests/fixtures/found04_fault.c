/* Fault-injection shim for independent validation of finding 04.
 *
 * Loaded via LD_PRELOAD into a `zerodeckctl` child process; it never modifies production code.
 * Modes (ZERODECK_F04_FAULT):
 *   rename_fail_nth : fail the Nth rename() with EIO
 *   rename_exit_nth : _exit(137) immediately before the Nth rename()
 *   readdir_fail_nth: return NULL with EIO on the Nth readdir()/readdir64() call
 */
#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int rename_calls = 0;
static int readdir_calls = 0;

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

int rename(const char *oldpath, const char *newpath) {
    static int (*real_rename)(const char *, const char *) = NULL;
    if (real_rename == NULL) {
        real_rename = dlsym(RTLD_NEXT, "rename");
    }
    int nth = env_int("ZERODECK_F04_N", 0);
    int trace = env_int("ZERODECK_F04_TRACE", 0);
    if (want("rename_fail_nth") || want("rename_exit_nth")) {
        int call = ++rename_calls;
        if (trace) {
            fprintf(stderr, "F04 rename #%d: %s -> %s\n", call, oldpath, newpath);
        }
        if (nth > 0 && call == nth) {
            if (want("rename_exit_nth")) {
                fprintf(stderr, "F04 crash before rename #%d: %s -> %s\n", call, oldpath, newpath);
                _exit(137);
            }
            fprintf(stderr, "F04 EIO on rename #%d: %s -> %s\n", call, oldpath, newpath);
            errno = EIO;
            return -1;
        }
    }
    return real_rename(oldpath, newpath);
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

int fsync(int fd) {
    static int (*real_fsync)(int) = NULL;
    if (real_fsync == NULL) {
        real_fsync = dlsym(RTLD_NEXT, "fsync");
    }
    if (want("fsync_trace")) {
        fprintf(stderr, "F04 fsync(fd=%d)\n", fd);
    }
    return real_fsync(fd);
}
