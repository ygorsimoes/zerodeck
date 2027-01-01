/* Linux process-spawn shim for `packages/platform/processes`.
 *
 * Why this file exists: Blood's `std.sys.Process` spawns through `posix_spawn` with a fixed set of
 * actions and has no way to express the worker supervisor contract (new process group, drop to a
 * target uid/gid with explicit supplementary groups, `PR_SET_PDEATHSIG` armed after the credential
 * change, `getppid` verification, one inherited descriptor, a CLOEXEC error pipe, and `execve`).
 * Everything between `fork` and `execve` here is async-signal-safe syscall code over buffers built
 * before `fork`; every decision and every buffer lives in Blood.
 */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif

#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

typedef struct {
    uint64_t path;
    uint64_t argv;
    uint64_t argv_len;
    uint64_t envp;
    uint64_t envp_len;
    uint64_t cwd;
    uint64_t groups;
    uint64_t groups_len;
    uint32_t uid;
    uint32_t gid;
    int32_t new_pgroup;
    int32_t pdeathsig;
    int32_t inherit_fd;
    int32_t drop_privs;
    int64_t daemon_pid;
} zc_spawn_req;

typedef struct {
    int64_t pid;
    int32_t out_fd;
    int32_t err_fd;
    int32_t status;
} zc_spawn_result;

typedef struct {
    char **items;
    size_t count;
} zc_strvec;

static int32_t set_error(zc_spawn_result *res, int32_t err) {
    res->pid = -1;
    res->out_fd = -1;
    res->err_fd = -1;
    res->status = err > 0 ? err : EIO;
    return res->status;
}

static void close_if_open(int *fd) {
    if (*fd >= 0) {
        int saved = errno;
        close(*fd);
        errno = saved;
        *fd = -1;
    }
}

static void close_spawn_fds(int *out_read, int *out_write, int *err_read, int *err_write) {
    close_if_open(out_read);
    close_if_open(out_write);
    close_if_open(err_read);
    close_if_open(err_write);
}

static int32_t parse_nul_list(uint64_t ptr, uint64_t len, zc_strvec *out) {
    out->items = NULL;
    out->count = 0;
    if (len == 0) {
        /* Room for a caller-supplied argv[0] default plus the NULL sentinel. */
        out->items = (char **)calloc(2, sizeof(char *));
        return out->items == NULL ? ENOMEM : 0;
    }
    if (ptr == 0) return EINVAL;
    const unsigned char *buf = (const unsigned char *)(uintptr_t)ptr;
    if (buf[len - 1] != 0) return EINVAL;
    size_t count = 0;
    for (uint64_t i = 0; i < len; ++i) {
        if (buf[i] == 0) {
            if (count == SIZE_MAX - 1) return ENOMEM;
            ++count;
        }
    }
    char **items = (char **)calloc(count + 2, sizeof(char *));
    if (items == NULL) return ENOMEM;
    size_t at = 0;
    uint64_t start = 0;
    for (uint64_t i = 0; i < len; ++i) {
        if (buf[i] == 0) {
            items[at++] = (char *)(uintptr_t)(buf + start);
            start = i + 1;
        }
    }
    out->items = items;
    out->count = count;
    return 0;
}

static void free_strvec(zc_strvec *v) {
    free(v->items);
    v->items = NULL;
    v->count = 0;
}

/* Writes the four-byte errno to the CLOEXEC error pipe and exits the fork child. */
static void child_fail(int err_fd, int err) {
    int32_t code = err > 0 ? (int32_t)err : EIO;
    const unsigned char *p = (const unsigned char *)&code;
    size_t left = sizeof(code);
    while (left > 0) {
        ssize_t n = write(err_fd, p, left);
        if (n > 0) {
            p += (size_t)n;
            left -= (size_t)n;
        } else if (n < 0 && errno == EINTR) {
            continue;
        } else {
            break;
        }
    }
    _exit(127);
}

static int wait_reap(pid_t pid) {
    int status = 0;
    for (;;) {
        pid_t r = waitpid(pid, &status, 0);
        if (r >= 0) return 0;
        if (errno != EINTR) return errno ? errno : EIO;
    }
}

int32_t zc_spawn(
    const uint8_t *path, size_t path_len,
    const uint8_t *argv_blob, size_t argv_blob_len,
    const uint8_t *envp_blob, size_t envp_blob_len,
    const uint8_t *cwd, size_t cwd_len,
    const uint32_t *groups, size_t groups_count,
    uint32_t uid, uint32_t gid,
    int32_t new_pgroup, int32_t pdeathsig, int32_t inherit_fd, int32_t drop_privs,
    int64_t daemon_pid,
    int32_t out_read_fd, int32_t out_write_fd,
    int32_t err_read_fd, int32_t err_write_fd,
    zc_spawn_result *res
) {
    /* The parent creates owned socketpairs in Blood and passes all four descriptors. The child
     * closes the read ends and dup2s the write ends to stdout/stderr; the parent closes the write
     * ends and keeps the read ends. Every path from here on consumes all four descriptors,
     * including validation failures before any pipe is set up. */
    int out_read = out_read_fd;
    int out_write = out_write_fd;
    int err_read = err_read_fd;
    int err_write = err_write_fd;
    if (res == NULL) {
        close_spawn_fds(&out_read, &out_write, &err_read, &err_write);
        return EINVAL;
    }
    res->pid = -1;
    res->out_fd = -1;
    res->err_fd = -1;
    res->status = 0;
    if (path == NULL || path_len == 0) {
        close_spawn_fds(&out_read, &out_write, &err_read, &err_write);
        return set_error(res, EINVAL);
    }
    if (path[path_len - 1] != 0) {
        close_spawn_fds(&out_read, &out_write, &err_read, &err_write);
        return set_error(res, EINVAL);
    }
    if (cwd_len > 0 && (cwd == NULL || cwd[cwd_len - 1] != 0)) {
        close_spawn_fds(&out_read, &out_write, &err_read, &err_write);
        return set_error(res, EINVAL);
    }

    zc_spawn_req req;
    memset(&req, 0, sizeof(req));
    req.path = (uint64_t)(uintptr_t)path;
    req.argv = (uint64_t)(uintptr_t)argv_blob;
    req.argv_len = (uint64_t)argv_blob_len;
    req.envp = (uint64_t)(uintptr_t)envp_blob;
    req.envp_len = (uint64_t)envp_blob_len;
    req.cwd = cwd_len == 0 ? 0u : (uint64_t)(uintptr_t)cwd;
    req.groups = groups_count == 0 ? 0u : (uint64_t)(uintptr_t)groups;
    req.groups_len = (uint64_t)groups_count;
    req.uid = uid;
    req.gid = gid;
    req.new_pgroup = new_pgroup;
    req.pdeathsig = pdeathsig;
    req.inherit_fd = inherit_fd;
    req.drop_privs = drop_privs;
    req.daemon_pid = daemon_pid;

    int err_report[2] = {-1, -1};
    int null_fd = -1;
    zc_strvec argv = {NULL, 0};
    zc_strvec envp = {NULL, 0};

    if (out_read < 3 || out_write < 3 || err_read < 3 || err_write < 3) {
        close_spawn_fds(&out_read, &out_write, &err_read, &err_write);
        return set_error(res, EINVAL);
    }
    int setup_err = 0;
    if (pipe2(err_report, O_CLOEXEC) != 0) {
        setup_err = errno ? errno : EIO;
    }
    if (setup_err == 0) {
        null_fd = open("/dev/null", O_RDONLY | O_CLOEXEC);
        if (null_fd < 0) setup_err = errno ? errno : EIO;
    }
    if (setup_err == 0) {
        int fds[3] = {err_report[0], err_report[1], null_fd};
        for (size_t i = 0; i < 3 && setup_err == 0; ++i) {
            if (fds[i] >= 4) continue;
            int moved = fcntl(fds[i], F_DUPFD_CLOEXEC, 4);
            if (moved < 0) {
                setup_err = errno ? errno : EIO;
            } else {
                close(fds[i]);
                fds[i] = moved;
            }
        }
        if (setup_err == 0) {
            err_report[0] = fds[0];
            err_report[1] = fds[1];
            null_fd = fds[2];
        }
    }
    if (setup_err == 0) setup_err = (int)parse_nul_list(req.argv, req.argv_len, &argv);
    if (setup_err == 0) setup_err = (int)parse_nul_list(req.envp, req.envp_len, &envp);
    if (setup_err != 0) {
        close_spawn_fds(&out_read, &out_write, &err_read, &err_write);
        close_if_open(&err_report[0]);
        close_if_open(&err_report[1]);
        close_if_open(&null_fd);
        free_strvec(&argv);
        free_strvec(&envp);
        return set_error(res, setup_err);
    }
    if (argv.count == 0) {
        argv.items[0] = (char *)(uintptr_t)req.path;
        argv.items[1] = NULL;
    }

    pid_t pid = fork();
    if (pid < 0) {
        int err = errno ? errno : EIO;
        close_spawn_fds(&out_read, &out_write, &err_read, &err_write);
        close_if_open(&err_report[0]);
        close_if_open(&err_report[1]);
        close_if_open(&null_fd);
        free_strvec(&argv);
        free_strvec(&envp);
        return set_error(res, err);
    }

    if (pid == 0) {
        close(err_report[0]);
        close(out_read);
        close(err_read);

        if (req.inherit_fd >= 0) {
            if (req.inherit_fd <= 2) {
                if (dup2(req.inherit_fd, 3) < 0) child_fail(err_report[1], errno);
            } else {
                if (fcntl(req.inherit_fd, F_SETFD, 0) < 0) child_fail(err_report[1], errno);
            }
        }

        if (dup2(null_fd, 0) < 0) child_fail(err_report[1], errno);
        if (dup2(out_write, 1) < 0) child_fail(err_report[1], errno);
        if (dup2(err_write, 2) < 0) child_fail(err_report[1], errno);
        if (null_fd > 2) close(null_fd);
        if (out_write > 2) close(out_write);
        if (err_write > 2) close(err_write);

        if (req.new_pgroup != 0) {
            if (setpgid(0, 0) != 0) child_fail(err_report[1], errno);
        }
        if (req.drop_privs != 0) {
            if (req.groups_len > 0 && req.groups == 0) child_fail(err_report[1], EINVAL);
            const gid_t *glist = (const gid_t *)(uintptr_t)req.groups;
            if (setgroups((size_t)req.groups_len, glist) != 0) child_fail(err_report[1], errno);
            if (setgid((gid_t)req.gid) != 0) child_fail(err_report[1], errno);
            if (setuid((uid_t)req.uid) != 0) child_fail(err_report[1], errno);
        }
        if (req.pdeathsig > 0) {
            if (prctl(PR_SET_PDEATHSIG, (unsigned long)req.pdeathsig) != 0) {
                child_fail(err_report[1], errno);
            }
        }
        if (getppid() != (pid_t)req.daemon_pid) {
            child_fail(err_report[1], ESRCH);
        }
        if (req.cwd != 0) {
            const char *cwd_cstr = (const char *)(uintptr_t)req.cwd;
            if (cwd_cstr[0] != '\0' && chdir(cwd_cstr) != 0) child_fail(err_report[1], errno);
        }
        execve((const char *)(uintptr_t)req.path, argv.items, envp.items);
        child_fail(err_report[1], errno);
    }

    close(out_write);
    close(err_write);
    close(err_report[1]);
    close(null_fd);
    out_write = -1;
    err_write = -1;
    err_report[1] = -1;
    null_fd = -1;

    unsigned char eb[4] = {0, 0, 0, 0};
    int got = 0;
    int read_failed = 0;
    while (got < 4) {
        ssize_t n = read(err_report[0], eb + got, (size_t)(4 - got));
        if (n > 0) {
            got += (int)n;
        } else if (n == 0) {
            break;
        } else if (errno == EINTR) {
            continue;
        } else {
            read_failed = 1;
            break;
        }
    }
    close(err_report[0]);
    err_report[0] = -1;

    int32_t child_err = 0;
    if (read_failed || (got > 0 && got < 4)) {
        child_err = EIO;
    } else if (got == 4) {
        int32_t code = 0;
        memcpy(&code, eb, sizeof(code));
        child_err = code > 0 ? code : EIO;
    }

    if (child_err != 0) {
        (void)kill(pid, SIGKILL);
        (void)wait_reap(pid);
        close_if_open(&out_read);
        close_if_open(&err_read);
        free_strvec(&argv);
        free_strvec(&envp);
        return set_error(res, child_err);
    }

    free_strvec(&argv);
    free_strvec(&envp);
    res->pid = (int64_t)pid;
    res->out_fd = out_read;
    res->err_fd = err_read;
    res->status = 0;
    return 0;
}

static int32_t decode_wait_status(int status) {
    if (WIFEXITED(status)) {
        return (int32_t)WEXITSTATUS(status);
    } else if (WIFSIGNALED(status)) {
        return 128 + (int32_t)WTERMSIG(status);
    } else {
        return -1;
    }
}

static uint64_t monotonic_ms(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
    return (uint64_t)ts.tv_sec * 1000u + (uint64_t)(ts.tv_nsec / 1000000L);
}

int32_t zc_wait_kill(int32_t pid, int32_t sig, int32_t *status_out) {
    if (status_out == NULL || pid <= 0 || sig < 0) return EINVAL;
    if (sig > 0) {
        if (kill((pid_t)pid, sig) != 0) {
            int err = errno;
            if (err != ESRCH) return err ? err : EIO;
        }
    }
    int status = 0;
    for (;;) {
        pid_t r = waitpid((pid_t)pid, &status, 0);
        if (r >= 0) break;
        if (errno == EINTR) continue;
        return errno ? errno : EIO;
    }
    *status_out = decode_wait_status(status);
    return 0;
}

static int32_t signal_group_or_pid(int32_t pid, int32_t sig) {
    /* Signal the process group first so grandchildren under new_pgroup are terminated;
     * fall back to the direct pid when the child is not a process group leader. */
    if (kill(-(pid_t)pid, sig) == 0) return 0;
    int err = errno;
    if (err != ESRCH) return err ? err : EIO;
    if (kill((pid_t)pid, sig) == 0) return 0;
    err = errno;
    if (err == ESRCH) return 0;
    return err ? err : EIO;
}

int32_t zc_wait_kill_timeout(int32_t pid, int32_t sig, uint64_t timeout_ms, int32_t *status_out) {
    if (status_out == NULL || pid <= 0 || sig < 0) return EINVAL;
    if (sig > 0) {
        int32_t ser = signal_group_or_pid(pid, sig);
        if (ser != 0) return ser;
    }
    int status = 0;
    uint64_t start = monotonic_ms();
    struct timespec pause = {0, 10000000L}; /* 10 ms */
    for (;;) {
        pid_t r = waitpid((pid_t)pid, &status, WNOHANG);
        if (r == (pid_t)pid) {
            *status_out = decode_wait_status(status);
            return 0;
        }
        if (r < 0) {
            if (errno == EINTR) continue;
            return errno ? errno : EIO;
        }
        if ((monotonic_ms() - start) >= timeout_ms) {
            int32_t ker = signal_group_or_pid(pid, SIGKILL);
            if (ker != 0) return ker;
            for (;;) {
                pid_t kr = waitpid((pid_t)pid, &status, 0);
                if (kr >= 0) {
                    *status_out = decode_wait_status(status);
                    return 0;
                }
                if (errno == EINTR) continue;
                return errno ? errno : EIO;
            }
        }
        nanosleep(&pause, NULL);
    }
}

int32_t zc_signal_group(int32_t pid, int32_t sig) {
    if (pid <= 0 || sig <= 0) return EINVAL;
    return signal_group_or_pid(pid, sig);
}

int32_t zc_wait_try(int32_t pid, int32_t *status_out) {
    if (status_out == NULL || pid <= 0) return EINVAL;
    *status_out = -1;
    int status = 0;
    for (;;) {
        pid_t r = waitpid((pid_t)pid, &status, WNOHANG);
        if (r == 0) return 0;
        if (r == (pid_t)pid) {
            *status_out = decode_wait_status(status);
            return 0;
        }
        if (r < 0 && errno == EINTR) continue;
        if (r < 0) return errno ? errno : EIO;
        return 0;
    }
}

int32_t zc_exec(
    const uint8_t *path, size_t path_len,
    const uint8_t *argv_blob, size_t argv_blob_len,
    const uint8_t *envp_blob, size_t envp_blob_len
) {
    if (path == NULL || path_len == 0) return EINVAL;
    if (path[path_len - 1] != 0) return EINVAL;
    zc_strvec argv = {NULL, 0};
    zc_strvec envp = {NULL, 0};
    int32_t err = parse_nul_list((uint64_t)(uintptr_t)argv_blob, (uint64_t)argv_blob_len, &argv);
    if (err == 0) {
        err = parse_nul_list((uint64_t)(uintptr_t)envp_blob, (uint64_t)envp_blob_len, &envp);
    }
    if (err != 0) {
        free_strvec(&argv);
        free_strvec(&envp);
        return err > 0 ? err : EIO;
    }
    if (argv.count == 0) {
        argv.items[0] = (char *)(uintptr_t)path;
        argv.items[1] = NULL;
    }
    execve((const char *)(uintptr_t)path, argv.items, envp.items);
    int32_t saved = errno ? errno : EIO;
    free_strvec(&argv);
    free_strvec(&envp);
    return saved;
}
