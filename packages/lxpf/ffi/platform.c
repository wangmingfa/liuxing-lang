/*
 * lxpf platform FFI shim —— L0 系统绑定（设计稿 §6 / L0 薄层）。
 *
 * macOS 实现：Objective-C runtime（objc_msgSend）+ CoreGraphics + CoreText。
 * 窗口用 NSWindow（titled），呈现优先用双缓冲 IOSurface + CALayer contents（全屏零整帧上传），
 * IOSurface 不可用时回退 CGImage + CALayer contents，
 * 字体用 CTFont，事件中 nextEventMatchingMask 轮询。
 *
 * 踩坑：x86_64 上 objc_msgSend 调用会覆盖寄存器里的参数——
 * 必须在函数开头把参数存到局部变量。
 */

#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif

#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include <stdlib.h>
#include <stdio.h>
#include <stdarg.h>
#include <sys/stat.h>
#ifdef __APPLE__
#include <sys/time.h>
#include <mach-o/dyld.h>
#endif
#ifdef _WIN32
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <windows.h>
#endif
#ifndef _WIN32
#include <unistd.h>
#include <sys/wait.h>
#include <poll.h>
#include <signal.h>
#include <errno.h>
#include <fcntl.h>
#include <termios.h>
#include <sys/ioctl.h>
#if defined(__APPLE__)
#include <util.h>
#else
#include <pty.h>
#endif
#endif

/* 调试日志：写 `$LXPF_DEBUG_LOG`（默认 `/tmp/linc-dock.log`）并同步到 stderr。
 * 用于排查点 Dock 图标激活延迟；每条带毫秒时间戳，逐条 flush。 */
#ifdef __APPLE__
static long long lxpf_dbg_now_ms(void) {
    struct timeval tv;
    gettimeofday(&tv, NULL);
    return (long long)tv.tv_sec * 1000LL + (long long)tv.tv_usec / 1000LL;
}

static void lxpf_dbg(const char* fmt, ...) {
    const char* path = getenv("LXPF_DEBUG_LOG");
    if (!path || !*path) return;
    char msg[1024];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(msg, sizeof(msg), fmt, ap);
    va_end(ap);
    FILE* f = fopen(path, "a");
    if (f) {
        fprintf(f, "%lld %s\n", lxpf_dbg_now_ms(), msg);
        fclose(f);
    }
    fprintf(stderr, "[lxpf-dbg] %s\n", msg);
    fflush(stderr);
}
#else
static long long lxpf_dbg_now_ms(void) { return 0; }
static void lxpf_dbg(const char* fmt, ...) { (void)fmt; }
#endif

/* 文件监视元数据：mtime 纳秒 + 大小，供上层轮询判断外部改动（跨平台 stat）。
 * 路径来自 lx str（data,len，不保证 NUL 结尾），这里复制到栈上补 NUL。
 * 返回 -1 表示不存在/无法 stat。 */
static int lxpf_stat_path(const char* path, int64_t path_len,
                          int64_t* out_mtime_ns, int64_t* out_size) {
    if (!path || path_len < 0 || path_len >= 4096) return -1;
    char buf[4096];
    memcpy(buf, path, (size_t)path_len);
    buf[path_len] = '\0';
#ifdef _WIN32
    struct _stat64 st;
    if (_stat64(buf, &st) != 0) return -1;
    if (out_mtime_ns) *out_mtime_ns = (int64_t)st.st_mtime * 1000000000LL;
    if (out_size) *out_size = (int64_t)st.st_size;
    return 0;
#else
    struct stat st;
    if (stat(buf, &st) != 0) return -1;
#if defined(__APPLE__)
    if (out_mtime_ns) *out_mtime_ns = (int64_t)st.st_mtimespec.tv_sec * 1000000000LL + (int64_t)st.st_mtimespec.tv_nsec;
#else
    if (out_mtime_ns) *out_mtime_ns = (int64_t)st.st_mtim.tv_sec * 1000000000LL + (int64_t)st.st_mtim.tv_nsec;
#endif
    if (out_size) *out_size = (int64_t)st.st_size;
    return 0;
#endif
}

int64_t lxpf_file_mtime_ns(const char* path, int64_t path_len) {
    int64_t mt = 0;
    if (lxpf_stat_path(path, path_len, &mt, NULL) != 0) return -1;
    return mt;
}

int64_t lxpf_file_size(const char* path, int64_t path_len) {
    int64_t sz = 0;
    if (lxpf_stat_path(path, path_len, NULL, &sz) != 0) return -1;
    return sz;
}

/* ========== 子进程双向管道（LSP over stdio 等需要持续通信的场景） ========== */
/* 用 /bin/sh -c 启动命令，stdin/stdout 接管道、stderr 继承；read 以 poll 等待
 * 超时，写循环处理短写；close/kill 回收子进程并关闭管道。v1 仅 POSIX，
 * Windows 返回空句柄/错误（后续可用 CreateProcess 补）。 */
static char g_proc_err[256] = { 0 };
/* lx 的 str 参数 ABI（char* + len）；Vec<str> 按连续数组传入，布局与 lx_str 一致。 */
typedef struct LxpfStrView {
    const char* data;
    int64_t len;
} LxpfStrView;

/* 把 lx 的 Vec<str> 拷成 execvp 需要的 NUL 结尾 argv（含末尾 NULL）。
 * 拒绝空数组、过长/含内嵌 NUL 的参数；失败时写入 err 并返回 NULL。 */
static char** lxpf_argv_copy(const LxpfStrView* views, int64_t argc, char* err, size_t errcap) {
    if (!views || argc <= 0 || argc > 256) {
        if (err) snprintf(err, errcap, "参数为空或过多");
        return NULL;
    }
    char** out = (char**)calloc((size_t)argc + 1, sizeof(char*));
    if (!out) {
        if (err) snprintf(err, errcap, "内存不足");
        return NULL;
    }
    for (int64_t i = 0; i < argc; i++) {
        if ((i == 0 && views[i].len == 0) || !views[i].data || views[i].len < 0 || views[i].len >= 32768) {
            if (err) snprintf(err, errcap, "参数 %lld 非法", (long long)i);
            for (int64_t j = 0; j < i; j++) free(out[j]);
            free(out);
            return NULL;
        }
        if (views[i].len > 0 && memchr(views[i].data, '\0', (size_t)views[i].len) != NULL) {
            if (err) snprintf(err, errcap, "参数含内嵌 NUL");
            for (int64_t j = 0; j < i; j++) free(out[j]);
            free(out);
            return NULL;
        }
        out[i] = (char*)malloc((size_t)views[i].len + 1);
        if (!out[i]) {
            if (err) snprintf(err, errcap, "内存不足");
            for (int64_t j = 0; j < i; j++) free(out[j]);
            free(out);
            return NULL;
        }
        memcpy(out[i], views[i].data, (size_t)views[i].len);
        out[i][views[i].len] = '\0';
    }
    out[argc] = NULL;
    return out;
}

static void lxpf_argv_free(char** argv, int64_t argc) {
    if (!argv) return;
    for (int64_t i = 0; i < argc; i++) free(argv[i]);
    free(argv);
}

#ifndef _WIN32
/* 子进程重置信号与信号掩码，避免继承宿主忽略的 SIGPIPE/SIGINT 等。 */
static void lxpf_child_reset_signals(void) {
    signal(SIGINT, SIG_DFL);
    signal(SIGQUIT, SIG_DFL);
    signal(SIGTERM, SIG_DFL);
    signal(SIGHUP, SIG_DFL);
    signal(SIGPIPE, SIG_DFL);
    signal(SIGCHLD, SIG_DFL);
    signal(SIGTSTP, SIG_DFL);
    signal(SIGTTIN, SIG_DFL);
    signal(SIGTTOU, SIG_DFL);
    signal(SIGWINCH, SIG_DFL);
    sigset_t empty;
    sigemptyset(&empty);
    sigprocmask(SIG_SETMASK, &empty, NULL);
}

static void lxpf_set_nonblock(int fd) {
    int fl = fcntl(fd, F_GETFL, 0);
    if (fl >= 0) fcntl(fd, F_SETFL, fl | O_NONBLOCK);
}
#endif

#ifndef _WIN32
typedef struct LxpfProc {
    pid_t pid;
    int in_fd;
    int out_fd;
    int reaped;
    int exit_code;
} LxpfProc;
#endif

const char* lxpf_proc_last_error(void) {
    return g_proc_err;
}

void* lxpf_proc_spawn(const char* command, int64_t command_len) {
#ifdef _WIN32
    (void)command; (void)command_len;
    snprintf(g_proc_err, sizeof(g_proc_err), "spawn: Windows 暂不支持子进程双向管道");
    return NULL;
#else
    if (!command || command_len <= 0 || command_len >= 65536) {
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn: 命令为空或过长");
        return NULL;
    }
    char cmd[65536];
    if (command_len > 0) memcpy(cmd, command, (size_t)command_len);
    cmd[command_len] = '\0';
    signal(SIGPIPE, SIG_IGN);
    int in_pipe[2] = { -1, -1 };
    int out_pipe[2] = { -1, -1 };
    if (pipe(in_pipe) != 0) {
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn: 无法创建 stdin 管道");
        return NULL;
    }
    if (pipe(out_pipe) != 0) {
        close(in_pipe[0]); close(in_pipe[1]);
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn: 无法创建 stdout 管道");
        return NULL;
    }
    pid_t pid = fork();
    if (pid < 0) {
        close(in_pipe[0]); close(in_pipe[1]);
        close(out_pipe[0]); close(out_pipe[1]);
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn: fork 失败");
        return NULL;
    }
    if (pid == 0) {
        if (dup2(in_pipe[0], STDIN_FILENO) < 0) _exit(127);
        if (dup2(out_pipe[1], STDOUT_FILENO) < 0) _exit(127);
        close(in_pipe[0]); close(in_pipe[1]);
        close(out_pipe[0]); close(out_pipe[1]);
        execl("/bin/sh", "sh", "-c", cmd, (char*)NULL);
        _exit(127);
    }
    close(in_pipe[0]);
    close(out_pipe[1]);
    LxpfProc* p = (LxpfProc*)calloc(1, sizeof(LxpfProc));
    if (!p) {
        close(in_pipe[1]); close(out_pipe[0]);
        kill(pid, SIGKILL);
        int st = 0;
        waitpid(pid, &st, 0);
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn: 句柄分配失败");
        return NULL;
    }
    p->pid = pid;
    p->in_fd = in_pipe[1];
    p->out_fd = out_pipe[0];
    p->reaped = 0;
    p->exit_code = 0;
    g_proc_err[0] = '\0';
    return p;
#endif
}

/* argv 直启子进程（不经 shell）：用于插件/远端通道等需要避免转义注入的场景。 */
void* lxpf_proc_spawn_argv(const LxpfStrView* argv, int64_t argc) {
#ifdef _WIN32
    (void)argv; (void)argc;
    snprintf(g_proc_err, sizeof(g_proc_err), "spawn_argv: Windows 暂不支持子进程");
    return NULL;
#else
    char** args = lxpf_argv_copy(argv, argc, g_proc_err, sizeof(g_proc_err));
    if (!args) return NULL;
    signal(SIGPIPE, SIG_IGN);
    int in_pipe[2] = { -1, -1 };
    int out_pipe[2] = { -1, -1 };
    if (pipe(in_pipe) != 0) {
        lxpf_argv_free(args, argc);
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn_argv: 无法创建 stdin 管道");
        return NULL;
    }
    if (pipe(out_pipe) != 0) {
        close(in_pipe[0]); close(in_pipe[1]);
        lxpf_argv_free(args, argc);
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn_argv: 无法创建 stdout 管道");
        return NULL;
    }
    pid_t pid = fork();
    if (pid < 0) {
        close(in_pipe[0]); close(in_pipe[1]);
        close(out_pipe[0]); close(out_pipe[1]);
        lxpf_argv_free(args, argc);
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn_argv: fork 失败");
        return NULL;
    }
    if (pid == 0) {
        lxpf_child_reset_signals();
        if (dup2(in_pipe[0], STDIN_FILENO) < 0) _exit(127);
        if (dup2(out_pipe[1], STDOUT_FILENO) < 0) _exit(127);
        close(in_pipe[0]); close(in_pipe[1]);
        close(out_pipe[0]); close(out_pipe[1]);
        execvp(args[0], args);
        _exit(127);
    }
    lxpf_argv_free(args, argc);
    close(in_pipe[0]);
    close(out_pipe[1]);
    LxpfProc* p = (LxpfProc*)calloc(1, sizeof(LxpfProc));
    if (!p) {
        close(in_pipe[1]); close(out_pipe[0]);
        kill(pid, SIGKILL);
        int st = 0;
        waitpid(pid, &st, 0);
        snprintf(g_proc_err, sizeof(g_proc_err), "spawn_argv: 句柄分配失败");
        return NULL;
    }
    p->pid = pid;
    p->in_fd = in_pipe[1];
    p->out_fd = out_pipe[0];
    p->reaped = 0;
    p->exit_code = 0;
    g_proc_err[0] = '\0';
    return p;
#endif
}

int64_t lxpf_proc_write(void* handle, const uint8_t* data, int64_t len) {
#ifdef _WIN32
    (void)handle; (void)data; (void)len;
    return -1;
#else
    LxpfProc* p = (LxpfProc*)handle;
    if (!p || p->in_fd < 0 || !data || len < 0) return -1;
    int64_t off = 0;
    while (off < len) {
        ssize_t n = write(p->in_fd, data + off, (size_t)(len - off));
        if (n < 0) {
            if (errno == EINTR) continue;
            return -1;
        }
        if (n == 0) return -1;
        off += (int64_t)n;
    }
    return off;
#endif
}

/* 读 stdout：>0 实际字节数；0 超时无数据；-1 EOF/错误。 */
int64_t lxpf_proc_read(void* handle, uint8_t* out, int64_t out_len, int32_t timeout_ms) {
#ifdef _WIN32
    (void)handle; (void)out; (void)out_len; (void)timeout_ms;
    return -1;
#else
    LxpfProc* p = (LxpfProc*)handle;
    if (!p || p->out_fd < 0 || !out || out_len <= 0) return -1;
    struct pollfd pfd;
    pfd.fd = p->out_fd;
    pfd.events = POLLIN;
    pfd.revents = 0;
    int timeout = timeout_ms < 0 ? -1 : timeout_ms;
    int pr = poll(&pfd, 1, timeout);
    if (pr < 0) {
        if (errno == EINTR) return 0;
        return -1;
    }
    if (pr == 0) return 0;
    if (pfd.revents & (POLLIN | POLLHUP | POLLERR)) {
        ssize_t n = read(p->out_fd, out, (size_t)out_len);
        if (n > 0) return (int64_t)n;
        if (n == 0) return -1;
        if (errno == EINTR || errno == EAGAIN) return 0;
        return -1;
    }
    return 0;
#endif
}

int32_t lxpf_proc_is_alive(void* handle) {
#ifdef _WIN32
    (void)handle;
    return 0;
#else
    LxpfProc* p = (LxpfProc*)handle;
    if (!p || p->reaped) return 0;
    int st = 0;
    pid_t r = waitpid(p->pid, &st, WNOHANG);
    if (r == 0) return 1;
    p->reaped = 1;
    if (WIFEXITED(st)) p->exit_code = WEXITSTATUS(st);
    else if (WIFSIGNALED(st)) p->exit_code = 128 + WTERMSIG(st);
    else p->exit_code = -1;
    return 0;
#endif
}

int32_t lxpf_proc_exit_code(void* handle) {
#ifdef _WIN32
    (void)handle;
    return -1;
#else
    LxpfProc* p = (LxpfProc*)handle;
    if (!p || !p->reaped) return -1;
    return (int32_t)p->exit_code;
#endif
}

int32_t lxpf_proc_kill(void* handle) {
#ifdef _WIN32
    (void)handle;
    return -1;
#else
    LxpfProc* p = (LxpfProc*)handle;
    if (!p) return -1;
    if (!p->reaped) {
        kill(p->pid, SIGKILL);
        int st = 0;
        waitpid(p->pid, &st, 0);
        p->reaped = 1;
        p->exit_code = -1;
    }
    if (p->in_fd >= 0) { close(p->in_fd); p->in_fd = -1; }
    if (p->out_fd >= 0) { close(p->out_fd); p->out_fd = -1; }
    return 0;
#endif
}

int32_t lxpf_proc_close(void* handle) {
#ifdef _WIN32
    (void)handle;
    return 0;
#else
    LxpfProc* p = (LxpfProc*)handle;
    if (!p) return 0;
    if (p->in_fd >= 0) { close(p->in_fd); p->in_fd = -1; }
    if (p->out_fd >= 0) { close(p->out_fd); p->out_fd = -1; }
    if (!p->reaped) {
        kill(p->pid, SIGKILL);
        int st = 0;
        waitpid(p->pid, &st, 0);
        p->reaped = 1;
    }
    free(p);
    return 0;
#endif
}

/* ========== POSIX PTY（内置终端） ========== */
/* openpty + fork 启动 argv，子进程 setsid 并接管控制终端；父进程持有 master fd，
 * read/write 走 poll 超时，resize 用 TIOCSWINSZ 通知内核。Windows 先返回空句柄。 */
static char g_pty_err[256] = { 0 };

const char* lxpf_pty_last_error(void) {
    return g_pty_err;
}

#ifndef _WIN32
typedef struct LxpfPty {
    pid_t pid;
    int fd;
    int reaped;
    int exit_code;
    int cols;
    int rows;
} LxpfPty;
#else
typedef struct LxpfPty {
    HPCON hpc;
    HANDLE hProcess;
    DWORD pid;
    HANDLE hInWrite;
    HANDLE hOutRead;
    int cols;
    int rows;
    int alive;
    DWORD exit_code;
} LxpfPty;

static int lxpf_win_append(char* buf, size_t cap, size_t* pos, const char* arg) {
    if (!arg) arg = "";
    size_t need = strlen(arg) * 2 + 4;
    if (*pos + need >= cap) return 0;
    buf[(*pos)++] = '"';
    size_t bs = 0;
    for (const char* p = arg; *p; p++) {
        if (*p == '\\') {
            bs++;
        } else if (*p == '"') {
            for (size_t k = 0; k < bs * 2 + 1; k++) buf[(*pos)++] = '\\';
            bs = 0;
            buf[(*pos)++] = '"';
        } else {
            for (size_t k = 0; k < bs; k++) buf[(*pos)++] = '\\';
            bs = 0;
            buf[(*pos)++] = *p;
        }
    }
    for (size_t k = 0; k < bs * 2; k++) buf[(*pos)++] = '\\';
    buf[(*pos)++] = '"';
    buf[*pos] = '\0';
    return 1;
}
#endif

void* lxpf_pty_spawn(const LxpfStrView* argv, int64_t argc, const char* cwd, int64_t cwd_len,
                     int32_t cols, int32_t rows) {
#ifdef _WIN32
    char** args = lxpf_argv_copy(argv, argc, g_pty_err, sizeof(g_pty_err));
    if (!args) return NULL;
    if (cwd_len < 0 || cwd_len >= 4096 || (cwd_len > 0 && !cwd)) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 工作目录非法");
        lxpf_argv_free(args, argc);
        return NULL;
    }
    char cwd_buf[4096];
    cwd_buf[0] = '\0';
    if (cwd_len > 0) {
        if (memchr(cwd, '\0', (size_t)cwd_len) != NULL) {
            snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 工作目录含内嵌 NUL");
            lxpf_argv_free(args, argc);
            return NULL;
        }
        memcpy(cwd_buf, cwd, (size_t)cwd_len);
        cwd_buf[cwd_len] = '\0';
    }
    if (cols <= 0) cols = 80;
    if (rows <= 0) rows = 24;
    if (cols > 2000) cols = 2000;
    if (rows > 2000) rows = 2000;
    char cmdline[65536];
    size_t cmd_pos = 0;
    cmdline[0] = '\0';
    for (int64_t i = 0; i < argc; i++) {
        if (i > 0) {
            if (cmd_pos + 2 >= sizeof(cmdline)) break;
            cmdline[cmd_pos++] = ' ';
        }
        if (!lxpf_win_append(cmdline, sizeof(cmdline), &cmd_pos, args[i])) {
            snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 命令行过长");
            lxpf_argv_free(args, argc);
            return NULL;
        }
    }
    lxpf_argv_free(args, argc);
    int wcmd_n = MultiByteToWideChar(CP_UTF8, 0, cmdline, -1, NULL, 0);
    if (wcmd_n <= 0) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 命令行编码失败");
        return NULL;
    }
    wchar_t* wcmd = (wchar_t*)calloc((size_t)wcmd_n, sizeof(wchar_t));
    if (!wcmd) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 内存不足");
        return NULL;
    }
    MultiByteToWideChar(CP_UTF8, 0, cmdline, -1, wcmd, wcmd_n);
    wchar_t* wcwd = NULL;
    if (cwd_buf[0] != '\0') {
        int wcwd_n = MultiByteToWideChar(CP_UTF8, 0, cwd_buf, -1, NULL, 0);
        if (wcwd_n > 0) {
            wcwd = (wchar_t*)calloc((size_t)wcwd_n, sizeof(wchar_t));
            if (wcwd) MultiByteToWideChar(CP_UTF8, 0, cwd_buf, -1, wcwd, wcwd_n);
        }
    }
    HANDLE in_read = NULL, in_write = NULL, out_read = NULL, out_write = NULL;
    if (!CreatePipe(&in_read, &in_write, NULL, 0) || !CreatePipe(&out_read, &out_write, NULL, 0)) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: CreatePipe 失败");
        if (in_read) CloseHandle(in_read);
        if (in_write) CloseHandle(in_write);
        if (out_read) CloseHandle(out_read);
        if (out_write) CloseHandle(out_write);
        free(wcmd); free(wcwd);
        return NULL;
    }
    HPCON hpc = NULL;
    COORD size;
    size.X = (SHORT)cols;
    size.Y = (SHORT)rows;
    HRESULT hr = CreatePseudoConsole(size, in_read, out_write, 0, &hpc);
    if (FAILED(hr)) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: CreatePseudoConsole 失败");
        CloseHandle(in_read); CloseHandle(in_write); CloseHandle(out_read); CloseHandle(out_write);
        free(wcmd); free(wcwd);
        return NULL;
    }
    CloseHandle(in_read);
    CloseHandle(out_write);
    in_read = NULL;
    out_write = NULL;
    STARTUPINFOEXW si;
    memset(&si, 0, sizeof(si));
    si.StartupInfo.cb = sizeof(STARTUPINFOEXW);
    SIZE_T attr_size = 0;
    InitializeProcThreadAttributeList(NULL, 1, 0, &attr_size);
    si.lpAttributeList = (LPPROC_THREAD_ATTRIBUTE_LIST)HeapAlloc(GetProcessHeap(), 0, attr_size);
    if (!si.lpAttributeList || !InitializeProcThreadAttributeList(si.lpAttributeList, 1, 0, &attr_size) ||
        !UpdateProcThreadAttribute(si.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, hpc, sizeof(HPCON), NULL, NULL)) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 进程属性初始化失败");
        if (si.lpAttributeList) HeapFree(GetProcessHeap(), 0, si.lpAttributeList);
        ClosePseudoConsole(hpc);
        CloseHandle(in_write); CloseHandle(out_read);
        free(wcmd); free(wcwd);
        return NULL;
    }
    PROCESS_INFORMATION pi;
    memset(&pi, 0, sizeof(pi));
    BOOL ok = CreateProcessW(NULL, wcmd, NULL, NULL, FALSE,
                             EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                             NULL, wcwd, &si.StartupInfo, &pi);
    DeleteProcThreadAttributeList(si.lpAttributeList);
    HeapFree(GetProcessHeap(), 0, si.lpAttributeList);
    free(wcmd);
    free(wcwd);
    if (!ok) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: CreateProcessW 失败");
        ClosePseudoConsole(hpc);
        CloseHandle(in_write); CloseHandle(out_read);
        return NULL;
    }
    CloseHandle(pi.hThread);
    LxpfPty* p = (LxpfPty*)calloc(1, sizeof(LxpfPty));
    if (!p) {
        TerminateProcess(pi.hProcess, 1);
        CloseHandle(pi.hProcess);
        ClosePseudoConsole(hpc);
        CloseHandle(in_write); CloseHandle(out_read);
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 句柄分配失败");
        return NULL;
    }
    p->hpc = hpc;
    p->hProcess = pi.hProcess;
    p->pid = pi.dwProcessId;
    p->hInWrite = in_write;
    p->hOutRead = out_read;
    p->cols = cols;
    p->rows = rows;
    p->alive = 1;
    p->exit_code = 0;
    g_pty_err[0] = '\0';
    return p;
#else
    char* args_err = g_pty_err;
    char** args = lxpf_argv_copy(argv, argc, args_err, sizeof(g_pty_err));
    if (!args) return NULL;
    if (cwd_len < 0 || cwd_len >= 4096 || (cwd_len > 0 && !cwd)) {
        if (cwd_len >= 4096) snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 工作目录过长");
        else snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 工作目录非法");
        lxpf_argv_free(args, argc);
        return NULL;
    }
    char cwd_buf[4096];
    cwd_buf[0] = '\0';
    if (cwd_len > 0) {
        if (memchr(cwd, '\0', (size_t)cwd_len) != NULL) {
            snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 工作目录含内嵌 NUL");
            lxpf_argv_free(args, argc);
            return NULL;
        }
        memcpy(cwd_buf, cwd, (size_t)cwd_len);
        cwd_buf[cwd_len] = '\0';
    }
    if (cols <= 0) cols = 80;
    if (rows <= 0) rows = 24;
    if (cols > 2000) cols = 2000;
    if (rows > 2000) rows = 2000;
    signal(SIGPIPE, SIG_IGN);
    int master = -1;
    int slave = -1;
    struct winsize ws;
    memset(&ws, 0, sizeof(ws));
    ws.ws_col = (unsigned short)cols;
    ws.ws_row = (unsigned short)rows;
    if (openpty(&master, &slave, NULL, NULL, &ws) != 0) {
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: openpty 失败");
        lxpf_argv_free(args, argc);
        return NULL;
    }
    pid_t pid = fork();
    if (pid < 0) {
        close(master); close(slave);
        lxpf_argv_free(args, argc);
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: fork 失败");
        return NULL;
    }
    if (pid == 0) {
        lxpf_child_reset_signals();
        setsid();
        ioctl(slave, TIOCSCTTY, 0);
        if (dup2(slave, STDIN_FILENO) < 0) _exit(127);
        if (dup2(slave, STDOUT_FILENO) < 0) _exit(127);
        if (dup2(slave, STDERR_FILENO) < 0) _exit(127);
        if (slave > 2) close(slave);
        if (master > 2) close(master);
        if (cwd_buf[0] != '\0' && chdir(cwd_buf) != 0) _exit(126);
        setenv("TERM", "xterm-256color", 1);
        setenv("COLORTERM", "truecolor", 1);
        execvp(args[0], args);
        _exit(127);
    }
    lxpf_argv_free(args, argc);
    close(slave);
    lxpf_set_nonblock(master);
    int fl = fcntl(master, F_GETFD, 0);
    if (fl >= 0) fcntl(master, F_SETFD, fl | FD_CLOEXEC);
    LxpfPty* p = (LxpfPty*)calloc(1, sizeof(LxpfPty));
    if (!p) {
        close(master);
        kill(-pid, SIGKILL);
        int st = 0;
        waitpid(pid, &st, 0);
        snprintf(g_pty_err, sizeof(g_pty_err), "pty_spawn: 句柄分配失败");
        return NULL;
    }
    p->pid = pid;
    p->fd = master;
    p->reaped = 0;
    p->exit_code = 0;
    p->cols = cols;
    p->rows = rows;
    g_pty_err[0] = '\0';
    return p;
#endif
}

int64_t lxpf_pty_write(void* handle, const uint8_t* data, int64_t len) {
#ifdef _WIN32
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || !p->hInWrite || !data || len < 0) return -1;
    int64_t off = 0;
    while (off < len) {
        DWORD chunk = (DWORD)((len - off) > 65536 ? 65536 : (len - off));
        DWORD wrote = 0;
        if (!WriteFile(p->hInWrite, data + off, chunk, &wrote, NULL) || wrote == 0) {
            return off > 0 ? off : -1;
        }
        off += (int64_t)wrote;
    }
    return off;
#else
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || p->fd < 0 || !data || len < 0) return -1;
    int64_t off = 0;
    while (off < len) {
        ssize_t n = write(p->fd, data + off, (size_t)(len - off));
        if (n > 0) {
            off += (int64_t)n;
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            struct pollfd pfd;
            pfd.fd = p->fd;
            pfd.events = POLLOUT;
            pfd.revents = 0;
            int pr = poll(&pfd, 1, 1000);
            if (pr > 0) continue;
            return off > 0 ? off : -1;
        }
        return off > 0 ? off : -1;
    }
    return off;
#endif
}

/* 读 PTY master：>0 字节数；0 超时无数据；-1 EOF/错误（EIO 视为对端关闭）。 */
int64_t lxpf_pty_read(void* handle, uint8_t* out, int64_t out_len, int32_t timeout_ms) {
#ifdef _WIN32
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || !p->hOutRead || !out || out_len <= 0) return -1;
    int elapsed = 0;
    for (;;) {
        DWORD avail = 0;
        if (!PeekNamedPipe(p->hOutRead, NULL, 0, NULL, &avail, NULL)) return -1;
        if (avail > 0) {
            DWORD want = (DWORD)((out_len > 65536) ? 65536 : out_len);
            if (want > avail) want = avail;
            DWORD got = 0;
            if (!ReadFile(p->hOutRead, out, want, &got, NULL)) return -1;
            return got > 0 ? (int64_t)got : 0;
        }
        if (!p->alive) return -1;
        if (timeout_ms == 0) return 0;
        if (timeout_ms > 0 && elapsed >= timeout_ms) return 0;
        Sleep(10);
        elapsed += 10;
    }
#else
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || p->fd < 0 || !out || out_len <= 0) return -1;
    struct pollfd pfd;
    pfd.fd = p->fd;
    pfd.events = POLLIN;
    pfd.revents = 0;
    int timeout = timeout_ms < 0 ? -1 : timeout_ms;
    int pr = poll(&pfd, 1, timeout);
    if (pr < 0) {
        if (errno == EINTR) return 0;
        return -1;
    }
    if (pr == 0) return 0;
    if (pfd.revents & (POLLIN | POLLHUP | POLLERR)) {
        ssize_t n = read(p->fd, out, (size_t)out_len);
        if (n > 0) return (int64_t)n;
        if (n == 0) return -1;
        if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) return 0;
        return -1;
    }
    return 0;
#endif
}

int32_t lxpf_pty_resize(void* handle, int32_t cols, int32_t rows) {
#ifdef _WIN32
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || !p->hpc || cols <= 0 || rows <= 0) return -1;
    if (cols > 2000) cols = 2000;
    if (rows > 2000) rows = 2000;
    COORD size;
    size.X = (SHORT)cols;
    size.Y = (SHORT)rows;
    if (FAILED(ResizePseudoConsole(p->hpc, size))) return -1;
    p->cols = cols;
    p->rows = rows;
    return 0;
#else
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || p->fd < 0 || cols <= 0 || rows <= 0) return -1;
    if (cols > 2000) cols = 2000;
    if (rows > 2000) rows = 2000;
    struct winsize ws;
    memset(&ws, 0, sizeof(ws));
    ws.ws_col = (unsigned short)cols;
    ws.ws_row = (unsigned short)rows;
    if (ioctl(p->fd, TIOCSWINSZ, &ws) != 0) return -1;
    p->cols = cols;
    p->rows = rows;
    if (!p->reaped) kill(-p->pid, SIGWINCH);
    return 0;
#endif
}

int32_t lxpf_pty_is_alive(void* handle) {
#ifdef _WIN32
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || !p->alive) return 0;
    DWORD code = 0;
    if (!GetExitCodeProcess(p->hProcess, &code)) {
        p->alive = 0;
        p->exit_code = (DWORD)-1;
        return 0;
    }
    if (code == STILL_ACTIVE) return 1;
    p->alive = 0;
    p->exit_code = code;
    return 0;
#else
    LxpfPty* p = (LxpfPty*)handle;
    if (!p || p->reaped) return 0;
    int st = 0;
    pid_t r = waitpid(p->pid, &st, WNOHANG);
    if (r == 0) return 1;
    p->reaped = 1;
    if (r < 0) p->exit_code = -1;
    else if (WIFEXITED(st)) p->exit_code = WEXITSTATUS(st);
    else if (WIFSIGNALED(st)) p->exit_code = 128 + WTERMSIG(st);
    else p->exit_code = -1;
    return 0;
#endif
}

#ifndef _WIN32
static void lxpf_pty_signal(pid_t pid, int sig) {
    if (pid <= 0) return;
    /* 子进程可能在 fork 后尚未完成 setsid：进程组信号会 ESRCH，需同时直接发给 pid。 */
    kill(-pid, sig);
    kill(pid, sig);
}

/* 非阻塞回收，最多等待约 tries*10ms；绝不无限阻塞在 waitpid 上。
 * 返回 1 表示已回收（含进程不存在 ECHILD），0 表示超时仍未回收。 */
static int lxpf_pty_reap_wait(LxpfPty* p, int tries) {
    int st = 0;
    for (int i = 0; i < tries; i++) {
        pid_t r = waitpid(p->pid, &st, WNOHANG);
        if (r != 0) {
            if (r > 0) {
                if (WIFEXITED(st)) p->exit_code = WEXITSTATUS(st);
                else if (WIFSIGNALED(st)) p->exit_code = 128 + WTERMSIG(st);
                else p->exit_code = -1;
            } else {
                p->exit_code = -1;
            }
            p->reaped = 1;
            return 1;
        }
        poll(NULL, 0, 10);
    }
    return 0;
}
#endif

int32_t lxpf_pty_terminate(void* handle) {
#ifdef _WIN32
    LxpfPty* p = (LxpfPty*)handle;
    if (!p) return -1;
    if (p->alive && p->hProcess) {
        TerminateProcess(p->hProcess, 1);
        WaitForSingleObject(p->hProcess, 1000);
        DWORD code = 0;
        if (GetExitCodeProcess(p->hProcess, &code)) p->exit_code = code;
        p->alive = 0;
    }
    return 0;
#else
    LxpfPty* p = (LxpfPty*)handle;
    if (!p) return -1;
    if (!p->reaped) {
        lxpf_pty_signal(p->pid, SIGHUP);
        lxpf_pty_signal(p->pid, SIGTERM);
        if (!lxpf_pty_reap_wait(p, 20)) {
            lxpf_pty_signal(p->pid, SIGKILL);
            if (!lxpf_pty_reap_wait(p, 100)) {
                /* SIGKILL 已发；极端情况下不再阻塞 UI 线程，后续 close 兜底。 */
                p->exit_code = -1;
                p->reaped = 1;
            }
        }
    }
    if (p->fd >= 0) { close(p->fd); p->fd = -1; }
    return 0;
#endif
}

int32_t lxpf_pty_close(void* handle) {
#ifdef _WIN32
    LxpfPty* p = (LxpfPty*)handle;
    if (!p) return 0;
    if (p->alive && p->hProcess) {
        TerminateProcess(p->hProcess, 1);
        WaitForSingleObject(p->hProcess, 1000);
    }
    if (p->hInWrite) { CloseHandle(p->hInWrite); p->hInWrite = NULL; }
    if (p->hOutRead) { CloseHandle(p->hOutRead); p->hOutRead = NULL; }
    if (p->hpc) { ClosePseudoConsole(p->hpc); p->hpc = NULL; }
    if (p->hProcess) { CloseHandle(p->hProcess); p->hProcess = NULL; }
    free(p);
    return 0;
#else
    LxpfPty* p = (LxpfPty*)handle;
    if (!p) return 0;
    if (p->fd >= 0) { close(p->fd); p->fd = -1; }
    if (!p->reaped) {
        lxpf_pty_signal(p->pid, SIGKILL);
        if (!lxpf_pty_reap_wait(p, 100)) {
            p->exit_code = -1;
            p->reaped = 1;
        }
    }
    free(p);
    return 0;
#endif
}

/* 跨平台即时日志：写一行到 stderr 并立刻 flush，避免长耗时任务看起来卡死。 */
int32_t lxpf_log_stderr(const char* msg, int64_t msg_len) {
    if (msg == NULL || msg_len < 0) {
        return -1;
    }
    if (msg_len > 0) {
        fwrite(msg, 1, (size_t)msg_len, stderr);
    }
    fputc('\n', stderr);
    fflush(stderr);
    return 0;
}

#ifdef __APPLE__
#include <objc/objc.h>
#include <objc/message.h>
#include <objc/runtime.h>
#include <CoreGraphics/CoreGraphics.h>
#include <CoreText/CoreText.h>
#include <ImageIO/ImageIO.h>
#include <dlfcn.h>

#define NSTitledWindowMask         1
#define NSFullSizeContentViewWindowMask (1UL << 15)
#define NSClosableWindowMask       2
#define NSMiniaturizableWindowMask 4
#define NSResizableWindowMask      8
#define NSBackingStoreBuffered   2
#define NSAnyEventMask           (~0UL)
#define NSFlagsChanged           12
#define NSKeyDown                10
#define NSLeftMouseDown          1
#define NSLeftMouseUp            2
#define NSRightMouseDown         3
#define NSRightMouseUp           4
#define NSMouseMoved             5
#define NSLeftMouseDragged       6
#define NSRightMouseDragged      7
#define NSScrollWheel           22
#define NSOtherMouseDown        25
#define NSOtherMouseUp          26
#define NSOtherMouseDragged     27
#define NSWindowBecomingKey     16
#define NSApplicationDefined    15

typedef CGPoint NSPoint;
typedef long NSInteger;
typedef unsigned long NSUInteger;
/* x86_64 上 CGRect（32 字节）超出寄存器返回值上限，必须走 objc_msgSend_stret；
 * arm64 的 objc_msgSend 原生支持结构体返回，直接调用即可。 */
typedef void (*lxpf_stret_fn)(void*, id, SEL);
static inline CGRect lxpf_msg_rect(id obj, SEL sel) {
#if defined(__x86_64__)
    CGRect r;
    ((lxpf_stret_fn)(void*)objc_msgSend_stret)(&r, obj, sel);
    return r;
#else
    return ((CGRect(*)(id, SEL))objc_msgSend)(obj, sel);
#endif
}

/* 每窗口呈现缓存：全屏窗口每帧把整张 RGBA 位图包成 CGImage 再 setContents 时，
 * CoreAnimation 会在主线程同步拷贝/上传几十 MB（2× Retina 5120×2880 实测约 43ms），
 * 导致全屏滚动掉到 20fps 以下。IOSurface 作为 layer.contents 时 GPU 直接共享表面，
 * 更新只需一次内存拷贝 + 极轻的 setContents（<0.2ms），因此按窗口尺寸维护双缓冲
 * IOSurface：CPU 写后缓冲、提交给 CoreAnimation 的始终是不再改写的另一张，避免撕裂。 */
#define LXPF_RETIRED_MAX 8
#define LXPF_RETIRED_MS 100.0
typedef struct LxpfPresentCache {
    void* surfaces[2];
    int32_t width;
    int32_t height;
    int32_t stride;
    int32_t front;
    int32_t unavailable;
    /* 窗口拖动缩放时尺寸每帧都变，旧 surface 可能还在被 WindowServer 异步合成；
     * 立即 CFRelease 会让当前/上一帧整窗发空。先按时间暂存到 retired，过约
     * 100ms（多帧提交）再释放；上限 8 张防止极端情况占用过多内存。 */
    void* retired[LXPF_RETIRED_MAX];
    double retired_ms[LXPF_RETIRED_MAX];
    int32_t retired_n;
} LxpfPresentCache;

/* 每个原生窗口一份独立上下文（多窗口支持）。g_cur 指向当前正在处理的窗口，
 * 下面用宏保留旧的单窗口字段名，避免大范围改写现有逻辑；所有跨窗口入口先
 * 调用 lxpf_select_window() 切换到目标窗口。 */
#define LXPF_MAX_WINDOWS 32
typedef struct LxpfWinState {
    void* window;
    void* content_view;
    void* delegate;
    int32_t resize_pending;
    int32_t fullscreen_transition;
    int32_t maximize_saved;
    int32_t maximize_animating;
    int32_t maximize_going_max;
    double maximize_saved_x;
    double maximize_saved_y;
    double maximize_saved_w;
    double maximize_saved_h;
    double maximize_from_x;
    double maximize_from_y;
    double maximize_from_w;
    double maximize_from_h;
    double maximize_to_x;
    double maximize_to_y;
    double maximize_to_w;
    double maximize_to_h;
    double maximize_start_ms;
    double maximize_next_due_ms;
    int32_t maximize_frame_pending;
    int32_t maximize_frame_final;
    int32_t maximize_frame_w;
    int32_t maximize_frame_h;
    double maximize_frame_x;
    double maximize_frame_y;
    double maximize_frame_w_f;
    double maximize_frame_h_f;
    int32_t bg_set;
    double bg_r;
    double bg_g;
    double bg_b;
    int32_t window_w;
    int32_t window_h;
    int32_t window_closed;
    void* deferred_event;
    void* last_event;
    int32_t content_left_dragging;
    int32_t ime_in_interpret;
    int32_t ime_changed;
    char ime_marked[1024];
    int32_t ime_marked_len;
    int32_t ime_marked_utf16;
    int32_t ime_cursor_bytes;
    char ime_commit[1024];
    int32_t ime_commit_len;
    int32_t is_main;
    int32_t is_borderless;
    int32_t is_transparent;
    int32_t always_on_top;
    int32_t focus_policy;
    int32_t ignores_mouse;
    int32_t attached_to_parent;
    int32_t hidden_on_deactivate;
    LxpfPresentCache present;
    /* 动画逐帧位图各自独占一张 IOSurface（尺寸与当帧图层完全一致），动画结束后统一释放。 */
    void* anim_pool[64];
    int32_t anim_pool_n;
} LxpfWinState;
static LxpfWinState g_win_states[LXPF_MAX_WINDOWS];
static int32_t g_win_state_count = 0;
static LxpfWinState* g_cur = &g_win_states[0];
static void* g_event_window = NULL;

static LxpfWinState* lxpf_find_state(void* window) {
    if (!window) return NULL;
    int32_t i = 0;
    while (i < g_win_state_count) {
        if (g_win_states[i].window == window) return &g_win_states[i];
        i++;
    }
    return NULL;
}

static void lxpf_select_window(void* window) {
    if (!window) return;
    LxpfWinState* st = lxpf_find_state(window);
    if (st) g_cur = st;
}

static void lxpf_select_from_view(void* view) {
    if (!view) return;
    void* w = (void*)((id(*)(id, SEL))objc_msgSend)((id)view, sel_registerName("window"));
    if (w) lxpf_select_window(w);
}

static void lxpf_select_from_event(void* event) {
    if (!event) return;
    void* w = (void*)((id(*)(id, SEL))objc_msgSend)((id)event, sel_registerName("window"));
    if (w) lxpf_select_window(w);
}

static void lxpf_select_from_notification(void* notification) {
    if (!notification) return;
    void* w = (void*)((id(*)(id, SEL))objc_msgSend)((id)notification, sel_registerName("object"));
    if (w) lxpf_select_window(w);
}

static LxpfWinState* lxpf_register_window(void* window, int32_t is_main) {
    LxpfWinState* st = lxpf_find_state(window);
    if (!st) {
        if (g_win_state_count >= LXPF_MAX_WINDOWS) return NULL;
        st = &g_win_states[g_win_state_count];
        g_win_state_count++;
        memset(st, 0, sizeof(*st));
        st->window = window;
    }
    st->is_main = is_main;
    g_cur = st;
    return st;
}

/* IOSurface 通过 dlopen/dlsym 动态加载：platform.c 被多个示例/包的 lx.toml 直接编译，
 * 避免要求所有包额外链接 -framework IOSurface（老系统或非 macOS SDK 缺失时自动回退 CGImage）。 */
typedef void* (*lxpf_iosurface_create_fn)(CFDictionaryRef);
typedef int32_t (*lxpf_iosurface_lock_fn)(void*, uint32_t, uint32_t*);
typedef int32_t (*lxpf_iosurface_unlock_fn)(void*, uint32_t, uint32_t*);
typedef void* (*lxpf_iosurface_base_fn)(void*);
typedef size_t (*lxpf_iosurface_bpr_fn)(void*);
static int32_t g_iosurface_loaded = 0;
static int32_t g_iosurface_ok = 0;
static lxpf_iosurface_create_fn g_iosurface_create = NULL;
static lxpf_iosurface_lock_fn g_iosurface_lock = NULL;
static lxpf_iosurface_unlock_fn g_iosurface_unlock = NULL;
static lxpf_iosurface_base_fn g_iosurface_base = NULL;
static lxpf_iosurface_bpr_fn g_iosurface_bpr = NULL;

static int32_t lxpf_iosurface_load(void) {
    if (g_iosurface_loaded) return g_iosurface_ok;
    g_iosurface_loaded = 1;
    void* lib = dlopen("/System/Library/Frameworks/IOSurface.framework/IOSurface", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return 0;
    g_iosurface_create = (lxpf_iosurface_create_fn)dlsym(lib, "IOSurfaceCreate");
    g_iosurface_lock = (lxpf_iosurface_lock_fn)dlsym(lib, "IOSurfaceLock");
    g_iosurface_unlock = (lxpf_iosurface_unlock_fn)dlsym(lib, "IOSurfaceUnlock");
    g_iosurface_base = (lxpf_iosurface_base_fn)dlsym(lib, "IOSurfaceGetBaseAddress");
    g_iosurface_bpr = (lxpf_iosurface_bpr_fn)dlsym(lib, "IOSurfaceGetBytesPerRow");
    if (!g_iosurface_create || !g_iosurface_lock || !g_iosurface_unlock || !g_iosurface_base || !g_iosurface_bpr) {
        return 0;
    }
    g_iosurface_ok = 1;
    return 1;
}

static void lxpf_present_cache_free(LxpfWinState* st) {
    if (!st) return;
    if (st->window) {
        id contentView = ((id(*)(id, SEL))objc_msgSend)((id)st->window, sel_registerName("contentView"));
        id layer = contentView ? ((id(*)(id, SEL))objc_msgSend)(contentView, sel_registerName("layer")) : NULL;
        if (layer) {
            ((void(*)(id, SEL, id))objc_msgSend)(layer, sel_registerName("setContents:"), NULL);
        }
    }
    int32_t i = 0;
    while (i < 2) {
        if (st->present.surfaces[i]) {
            CFRelease(st->present.surfaces[i]);
            st->present.surfaces[i] = NULL;
        }
        i++;
    }
    i = 0;
    while (i < st->present.retired_n) {
        if (st->present.retired[i]) CFRelease(st->present.retired[i]);
        st->present.retired[i] = NULL;
        st->present.retired_ms[i] = 0.0;
        i++;
    }
    st->present.retired_n = 0;
    st->present.width = 0;
    st->present.height = 0;
    st->present.stride = 0;
    st->present.front = -1;
}

static double lxpf_present_cache_now_ms(void) {
    struct timeval tv;
    gettimeofday(&tv, NULL);
    return (double)tv.tv_sec * 1000.0 + (double)tv.tv_usec / 1000.0;
}

static void lxpf_present_cache_sweep(LxpfWinState* st, double now) {
    if (!st) return;
    int32_t keep = 0;
    int32_t i = 0;
    while (i < st->present.retired_n) {
        void* surf = st->present.retired[i];
        double ts = st->present.retired_ms[i];
        if (surf && now - ts >= LXPF_RETIRED_MS) {
            CFRelease(surf);
        } else if (surf) {
            st->present.retired[keep] = surf;
            st->present.retired_ms[keep] = ts;
            keep++;
        }
        i++;
    }
    st->present.retired_n = keep;
}

static void lxpf_present_cache_retire(LxpfWinState* st, void* surf) {
    if (!st || !surf) return;
    double now = lxpf_present_cache_now_ms();
    lxpf_present_cache_sweep(st, now);
    if (st->present.retired_n >= LXPF_RETIRED_MAX) {
        int32_t i = 1;
        if (st->present.retired[0]) CFRelease(st->present.retired[0]);
        while (i < st->present.retired_n) {
            st->present.retired[i - 1] = st->present.retired[i];
            st->present.retired_ms[i - 1] = st->present.retired_ms[i];
            i++;
        }
        st->present.retired_n--;
    }
    st->present.retired[st->present.retired_n] = surf;
    st->present.retired_ms[st->present.retired_n] = now;
    st->present.retired_n++;
}

static void* lxpf_create_rgba_surface(int32_t width, int32_t height, int32_t stride);

static void lxpf_present_cache_init(LxpfWinState* st, int32_t width, int32_t height, int32_t stride) {
    if (!st || width <= 0 || height <= 0 || stride < width * 4) return;
    if (st->present.unavailable) return;
    if (!lxpf_iosurface_load()) {
        st->present.unavailable = 1;
        return;
    }
    lxpf_present_cache_sweep(st, lxpf_present_cache_now_ms());
    if (st->present.width == width && st->present.height == height && st->present.stride == stride && st->present.surfaces[0]) {
        /* 尺寸稳定的第二帧再补第二张双缓冲 surface；拖动缩放每帧尺寸都变时
         * 每帧只新分配一张，避免一次分配两张和双倍内存压力。 */
        if (!st->present.surfaces[1]) {
            st->present.surfaces[1] = lxpf_create_rgba_surface(width, height, stride);
        }
        return;
    }
    /* 旧尺寸的 surface 不立即释放：WindowServer 可能还在异步合成上一帧。 */
    int32_t i = 0;
    while (i < 2) {
        if (st->present.surfaces[i]) {
            lxpf_present_cache_retire(st, st->present.surfaces[i]);
            st->present.surfaces[i] = NULL;
        }
        i++;
    }
    st->present.surfaces[0] = lxpf_create_rgba_surface(width, height, stride);
    if (!st->present.surfaces[0]) {
        st->present.unavailable = 1;
        lxpf_present_cache_free(st);
        return;
    }
    st->present.width = width;
    st->present.height = height;
    st->present.stride = stride;
    st->present.front = -1;
}

static void lxpf_anim_pool_clear(LxpfWinState* st) {
    if (!st) return;
    int32_t i = 0;
    while (i < st->anim_pool_n) {
        if (st->anim_pool[i]) CFRelease(st->anim_pool[i]);
        st->anim_pool[i] = NULL;
        i++;
    }
    st->anim_pool_n = 0;
}

static void* lxpf_create_rgba_surface(int32_t width, int32_t height, int32_t stride) {
    int32_t bpe = 4;
    int32_t fmt = 0x52474241;
    /* IOSurface 的 RGBA 像素格式要求 BytesPerRow 至少 16 字节对齐（实践上按 64）；
     * 窗口逻辑宽为奇数、2x 位图宽 ≡ 2 (mod 4) 时 stride=w*4 不满足对齐，
     * IOSurface 会创建成功但交给 CALayer 后整层不显示（只剩背景色），
     * 表现为拖到奇数宽度时整窗空白。把行字节数向上对齐，写入仍按实际 bpr 逐行拷贝。 */
    int32_t aligned_stride = ((stride + 63) / 64) * 64;
    if (aligned_stride < width * 4) aligned_stride = width * 4;
    int64_t alloc = (int64_t)aligned_stride * (int64_t)height;
    CFNumberRef wnum = CFNumberCreate(kCFAllocatorDefault, kCFNumberIntType, &width);
    CFNumberRef hnum = CFNumberCreate(kCFAllocatorDefault, kCFNumberIntType, &height);
    CFNumberRef bpenum = CFNumberCreate(kCFAllocatorDefault, kCFNumberIntType, &bpe);
    CFNumberRef fmtnum = CFNumberCreate(kCFAllocatorDefault, kCFNumberIntType, &fmt);
    CFNumberRef stridenum = CFNumberCreate(kCFAllocatorDefault, kCFNumberIntType, &aligned_stride);
    CFNumberRef allocnum = CFNumberCreate(kCFAllocatorDefault, kCFNumberLongLongType, &alloc);
    const void* keys[6] = {
        CFSTR("IOSurfaceWidth"), CFSTR("IOSurfaceHeight"), CFSTR("IOSurfaceBytesPerElement"),
        CFSTR("IOSurfaceBytesPerRow"), CFSTR("IOSurfacePixelFormat"), CFSTR("IOSurfaceAllocSize")
    };
    const void* vals[6] = { wnum, hnum, bpenum, stridenum, fmtnum, allocnum };
    CFDictionaryRef props = CFDictionaryCreate(kCFAllocatorDefault, keys, vals, 6, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    void* surf = props ? g_iosurface_create(props) : NULL;
    if (props) CFRelease(props);
    CFRelease(wnum); CFRelease(hnum); CFRelease(bpenum); CFRelease(stridenum); CFRelease(fmtnum); CFRelease(allocnum);
    return surf;
}

static void lxpf_release_state(void* window) {
    int32_t i = 0;
    while (i < g_win_state_count) {
        if (g_win_states[i].window == window) {
            lxpf_present_cache_free(&g_win_states[i]);
            lxpf_anim_pool_clear(&g_win_states[i]);
            int32_t j = i;
            while (j + 1 < g_win_state_count) {
                g_win_states[j] = g_win_states[j + 1];
                j++;
            }
            g_win_state_count--;
            memset(&g_win_states[g_win_state_count], 0, sizeof(LxpfWinState));
            if (g_cur == &g_win_states[g_win_state_count] || g_cur->window == window) {
                g_cur = g_win_state_count > 0 ? &g_win_states[0] : &g_win_states[0];
            }
            break;
        }
        i++;
    }
    if (g_event_window == window) g_event_window = NULL;
}

/* 自绘边缘缩放会话：AppKit 原生 live-resize 在跟踪循环里阻塞宿主事件循环，
 * 期间只能把旧位图按 contentsGravity="resize" 拉伸；改为自己跟踪鼠标拖动，
 * 每步 setFrame 后向上层投递 EVENT_RESIZE，让宿主按新尺寸重绘，内容不再拉伸。 */
#define LXPF_RESIZE_LEFT   1
#define LXPF_RESIZE_RIGHT  2
#define LXPF_RESIZE_BOTTOM 4
#define LXPF_RESIZE_TOP    8
#define LXPF_RESIZE_BORDER 4.0
/* AppKit 的缩放热区会向窗口外延伸几个点（光标在窗口外缘也显示缩放箭头），
 * 点在外侧时 hitTest 返回 nil，这里允许外扩一段距离，避免漏进 AppKit 跟踪循环。 */
#define LXPF_RESIZE_OUTER 8.0
/* 角热区比边热区大得多（AppKit 约 16pt，右下角 19pt），光标在整个角区都显示斜向双箭头；
 * 回退几何按 16pt 判定，保证光标显示斜箭头的位置都能同时拖宽高。 */
#define LXPF_RESIZE_CORNER 16.0
static int32_t g_resize_edge = 0;
static void* g_resize_window = NULL;
static CGRect g_resize_start_frame;
static CGPoint g_resize_start_mouse;
static id g_main_menu = NULL;
static id g_current_menu = NULL;
static id g_menu_delegate = NULL;
static int32_t g_menu_action = 0;
static int32_t g_app_finished_launching = 0;
/* 主窗口与 NSApplication delegate：点 Dock 图标时把窗口带回前台。 */
static void* g_main_window = NULL;
static void* g_app_delegate = NULL;
/* 沉浸式标题栏交通灯（关闭/最小化/全屏标准窗口按钮）自定义布局：
 * x/y 为关闭按钮外框左上角在内容区坐标（原点左上，y 向下，逻辑点），spacing 为相邻
 * 按钮中心水平距。AppKit 在窗口尺寸变化/退出全屏/再次激活后会按默认标题栏规则重置
 * 按钮位置，所以保存布局并在相关回调里重新应用。仅作用于设置该布局的窗口。 */
static void* g_traffic_window = NULL;
static int32_t g_traffic_custom = 0;
static double g_traffic_x = 7.0;
static double g_traffic_y = 6.0;
static double g_traffic_spacing = 20.0;

static void lxpf_traffic_light_apply(void* window) {
#ifdef __APPLE__
    if (!window || !g_traffic_custom || g_traffic_window != window) return;
    /* NSWindowCloseButton=0、NSWindowMiniaturizeButton=1、NSWindowZoomButton=2 */
    for (int i = 0; i < 3; i++) {
        id btn = ((id(*)(id, SEL, NSUInteger))objc_msgSend)(
            (id)window, sel_registerName("standardWindowButton:"), (NSUInteger)i);
        if (!btn) continue;
        /* NSView 默认坐标原点在左下（未翻转），而本 API 的 y 是相对内容区顶部的
         * 向下距离：先换算成 superview 底坐标（按钮高 16，标题栏高 28，默认 y=6
         * 恰好上下对称，所以默认值看不出差异；y=10 需换算成 28-10-16=2）。 */
        double y_from_bottom = (double)g_traffic_y;
        id sup = ((id(*)(id, SEL))objc_msgSend)(btn, sel_registerName("superview"));
        if (sup) {
            BOOL flipped = ((BOOL(*)(id, SEL))objc_msgSend)(sup, sel_registerName("isFlipped"));
            if (!flipped) {
                CGRect sframe = lxpf_msg_rect(sup, sel_registerName("frame"));
                CGRect bframe = lxpf_msg_rect(btn, sel_registerName("frame"));
                y_from_bottom = (double)sframe.size.height - (double)g_traffic_y - (double)bframe.size.height;
            }
        }
        CGPoint origin;
        origin.x = g_traffic_x + g_traffic_spacing * (double)i;
        origin.y = y_from_bottom;
        ((void(*)(id, SEL, CGPoint))objc_msgSend)(btn, sel_registerName("setFrameOrigin:"), origin);
    }
#else
    lxpf_select_window(window);
#endif
}
/* event_text 的 UTF-8 副本（lx 侧 FFI str 返回会立即深拷贝）。 */
static char g_event_text[1024];

/* IME / NSTextInputClient 状态：marked（预编辑）与 commit（提交）UTF-8 缓冲。 */
typedef struct { unsigned long location; unsigned long length; } LxpfNSRange;
/* 以下字段按窗口隔离，宏映射到当前选中的 LxpfWinState。 */
#define g_content_view (g_cur->content_view)
#define g_content_left_dragging (g_cur->content_left_dragging)
#define g_deferred_event (g_cur->deferred_event)
#define g_ime_in_interpret (g_cur->ime_in_interpret)
#define g_ime_changed (g_cur->ime_changed)
#define g_ime_marked (g_cur->ime_marked)
#define g_ime_marked_len (g_cur->ime_marked_len)
#define g_ime_marked_utf16 (g_cur->ime_marked_utf16)
#define g_ime_cursor_bytes (g_cur->ime_cursor_bytes)
#define g_ime_commit (g_cur->ime_commit)
#define g_ime_commit_len (g_cur->ime_commit_len)
#define g_window_w (g_cur->window_w)
#define g_window_h (g_cur->window_h)
#define g_window_delegate (g_cur->delegate)
#define g_resize_pending (g_cur->resize_pending)
#define g_fullscreen_transition (g_cur->fullscreen_transition)
#define g_window_closed (g_cur->window_closed)
#define g_last_event (g_cur->last_event)

static void lxpf_clear_marked(void) {
    g_ime_marked[0] = '\0';
    g_ime_marked_len = 0;
    g_ime_marked_utf16 = 0;
    g_ime_cursor_bytes = 0;
}

static int lxpf_u8_width(unsigned char c) {
    if (c < 0x80) return 1;
    if (c < 0xE0) return 2;
    if (c < 0xF0) return 3;
    return 4;
}

/* UTF-16 位置（NSTextInputClient 的 selectedRange.location）→ UTF-8 字节偏移。 */
static int32_t lxpf_utf8_bytes_for_utf16(const char* s, int32_t bytes, unsigned long units) {
    int32_t i = 0;
    unsigned long u = 0;
    while (i < bytes && u < units) {
        unsigned char c = (unsigned char)s[i];
        int w = lxpf_u8_width(c);
        if (i + w > bytes) w = 1;
        unsigned long nu = (c >= 0xF0) ? 2UL : 1UL;
        if (u + nu > units) break;
        i += w;
        u += nu;
    }
    return i;
}

/* NSString / NSAttributedString → UTF-8 拷贝；返回字节数并写 UTF-16 长度。 */
static int32_t lxpf_ns_text_copy(void* obj, char* out, size_t cap, int32_t* out_u16) {
    out[0] = '\0';
    if (out_u16) *out_u16 = 0;
    if (!obj) return 0;
    SEL sel_isKind = sel_registerName("isKindOfClass:");
    Class asc = objc_getClass("NSAttributedString");
    if (asc && ((BOOL(*)(id, SEL, Class))objc_msgSend)((id)obj, sel_isKind, asc)) {
        obj = ((id(*)(id, SEL))objc_msgSend)((id)obj, sel_registerName("string"));
        if (!obj) return 0;
    }
    NSUInteger n = ((NSUInteger(*)(id, SEL))objc_msgSend)((id)obj, sel_registerName("length"));
    if (out_u16) *out_u16 = (int32_t)n;
    const char* u = ((const char*(*)(id, SEL))objc_msgSend)((id)obj, sel_registerName("UTF8String"));
    if (!u) return 0;
    size_t len = strlen(u);
    if (len >= cap) len = cap - 1;
    memcpy(out, u, len);
    out[len] = '\0';
    return (int32_t)len;
}

static void lxpf_ime_set_marked(void* self, void* cmd, void* string,
                                LxpfNSRange selected, LxpfNSRange replacement) {
    lxpf_select_from_view(self);
    (void)self; (void)cmd; (void)replacement;
    int32_t u16 = 0;
    int32_t len = lxpf_ns_text_copy(string, g_ime_marked, sizeof(g_ime_marked), &u16);
    if (len <= 0) {
        lxpf_clear_marked();
    } else {
        g_ime_marked_len = len;
        g_ime_marked_utf16 = u16;
        unsigned long loc = selected.location;
        if (loc > (unsigned long)u16) loc = (unsigned long)u16;
        g_ime_cursor_bytes = lxpf_utf8_bytes_for_utf16(g_ime_marked, len, loc);
    }
    g_ime_changed = 1;
}

static void lxpf_ime_insert_text(void* self, void* cmd, void* string, LxpfNSRange replacement) {
    lxpf_select_from_view(self);
    (void)self; (void)cmd; (void)replacement;
    char tmp[1024];
    int32_t len = lxpf_ns_text_copy(string, tmp, sizeof(tmp), NULL);
    if (len > 0) {
        int32_t room = (int32_t)sizeof(g_ime_commit) - 1 - g_ime_commit_len;
        if (room > 0) {
            int32_t take = len < room ? len : room;
            memcpy(g_ime_commit + g_ime_commit_len, tmp, (size_t)take);
            g_ime_commit_len += take;
            g_ime_commit[g_ime_commit_len] = '\0';
        }
    }
    lxpf_clear_marked();
    g_ime_changed = 1;
}

static void lxpf_ime_unmark_text(void* self, void* cmd) {
    lxpf_select_from_view(self);
    (void)self; (void)cmd;
    lxpf_clear_marked();
    g_ime_changed = 1;
}

static int32_t lxpf_ime_has_marked(void* self, void* cmd) {
    lxpf_select_from_view(self);
    (void)self; (void)cmd;
    return g_ime_marked_len > 0 ? 1 : 0;
}

static LxpfNSRange lxpf_ime_marked_range(void* self, void* cmd) {
    lxpf_select_from_view(self);
    (void)self; (void)cmd;
    LxpfNSRange r;
    if (g_ime_marked_len > 0) {
        r.location = 0;
        r.length = (unsigned long)g_ime_marked_utf16;
    } else {
        r.location = 0x7fffffffffffffffUL;
        r.length = 0;
    }
    return r;
}

static LxpfNSRange lxpf_ime_selected_range(void* self, void* cmd) {
    lxpf_select_from_view(self);
    (void)self; (void)cmd;
    LxpfNSRange r;
    r.location = 0;
    r.length = 0;
    return r;
}

static void* lxpf_ime_attributed_substring(void* self, void* cmd, LxpfNSRange range, LxpfNSRange* actual) {
    (void)self; (void)cmd; (void)range;
    if (actual) {
        actual->location = 0;
        actual->length = 0;
    }
    return NULL;
}

static void* lxpf_ime_valid_attributes(void* self, void* cmd) {
    (void)self; (void)cmd;
    Class arr = objc_getClass("NSArray");
    return ((id(*)(Class, SEL))objc_msgSend)(arr, sel_registerName("array"));
}

static CGRect lxpf_ime_first_rect(void* self, void* cmd, LxpfNSRange range, LxpfNSRange* actual) {
    (void)cmd;
    if (actual) *actual = range;
    CGRect r;
    r.origin.x = 24.0;
    r.origin.y = 24.0;
    r.size.width = 2.0;
    r.size.height = 20.0;
    id window = ((id(*)(id, SEL))objc_msgSend)((id)self, sel_registerName("window"));
    if (!window) return r;
    CGRect wf = lxpf_msg_rect(window, sel_registerName("frame"));
    /* 候选窗放在窗口左上附近（屏幕坐标）；内容区原点翻转不影响候选窗大致位置。 */
    r.origin.x = wf.origin.x + 40.0;
    r.origin.y = wf.origin.y + wf.size.height - 64.0;
    return r;
}

static NSUInteger lxpf_ime_char_index(void* self, void* cmd, NSPoint point) {
    (void)self; (void)cmd; (void)point;
    return 0;
}

static double lxpf_ime_fraction(void* self, void* cmd, NSPoint point) {
    (void)self; (void)cmd; (void)point;
    return 0.0;
}

static double lxpf_ime_baseline(void* self, void* cmd, NSUInteger index) {
    (void)self; (void)cmd; (void)index;
    return 0.0;
}

static long lxpf_ime_window_level(void* self, void* cmd) {
    (void)self; (void)cmd;
    return 0;
}

static int32_t lxpf_ime_draws_vertically(void* self, void* cmd, NSUInteger index) {
    (void)self; (void)cmd; (void)index;
    return 0;
}

static void lxpf_ime_do_command(void* self, void* cmd, void* selector) {
    lxpf_select_from_view(self);
    (void)self; (void)cmd;
    if (selector && sel_isEqual((SEL)selector, sel_registerName("cancelOperation:"))) {
        if (g_ime_marked_len > 0) {
            lxpf_clear_marked();
            g_ime_changed = 1;
        }
    }
}

static int32_t lxpf_accepts_first_responder(void* self, void* cmd) {
    (void)self; (void)cmd;
    return 1;
}

static void lxpf_install_content_view(void* window, int32_t w, int32_t h) {
    lxpf_select_window(window);
    Class base = objc_getClass("NSView");
    Class cls = objc_getClass("LxpfContentView");
    if (!cls && base) {
        cls = objc_allocateClassPair(base, "LxpfContentView", 0);
        if (cls) {
            class_addProtocol(cls, objc_getProtocol("NSTextInputClient"));
            class_addMethod(cls, sel_registerName("acceptsFirstResponder"),
                            (IMP)lxpf_accepts_first_responder, "B@:");
            class_addMethod(cls, sel_registerName("insertText:replacementRange:"),
                            (IMP)lxpf_ime_insert_text, "v@:@{_NSRange=QQ}");
            class_addMethod(cls, sel_registerName("setMarkedText:selectedRange:replacementRange:"),
                            (IMP)lxpf_ime_set_marked, "v@:@{_NSRange=QQ}{_NSRange=QQ}");
            class_addMethod(cls, sel_registerName("unmarkText"),
                            (IMP)lxpf_ime_unmark_text, "v@:");
            class_addMethod(cls, sel_registerName("hasMarkedText"),
                            (IMP)lxpf_ime_has_marked, "B@:");
            class_addMethod(cls, sel_registerName("markedRange"),
                            (IMP)lxpf_ime_marked_range, "{_NSRange=QQ}@:");
            class_addMethod(cls, sel_registerName("selectedRange"),
                            (IMP)lxpf_ime_selected_range, "{_NSRange=QQ}@:");
            class_addMethod(cls, sel_registerName("attributedSubstringForProposedRange:actualRange:"),
                            (IMP)lxpf_ime_attributed_substring, "@@:{_NSRange=QQ}^{_NSRange=QQ}");
            class_addMethod(cls, sel_registerName("validAttributesForMarkedText"),
                            (IMP)lxpf_ime_valid_attributes, "@@:");
            class_addMethod(cls, sel_registerName("firstRectForCharacterRange:actualRange:"),
                            (IMP)lxpf_ime_first_rect,
                            "{CGRect={CGPoint=dd}{CGSize=dd}}@:{_NSRange=QQ}^{_NSRange=QQ}");
            class_addMethod(cls, sel_registerName("characterIndexForPoint:"),
                            (IMP)lxpf_ime_char_index, "Q@:{CGPoint=dd}");
            class_addMethod(cls, sel_registerName("fractionOfDistanceThroughGlyphForPoint:"),
                            (IMP)lxpf_ime_fraction, "d@:{CGPoint=dd}");
            class_addMethod(cls, sel_registerName("baselineDeltaForCharacterAtIndex:"),
                            (IMP)lxpf_ime_baseline, "d@:Q");
            class_addMethod(cls, sel_registerName("windowLevel"),
                            (IMP)lxpf_ime_window_level, "q@:");
            class_addMethod(cls, sel_registerName("drawsVerticallyForCharacterAtIndex:"),
                            (IMP)lxpf_ime_draws_vertically, "B@:Q");
            class_addMethod(cls, sel_registerName("doCommandBySelector:"),
                            (IMP)lxpf_ime_do_command, "v@::");
            objc_registerClassPair(cls);
        }
    }
    if (!cls) return;
    SEL sel_alloc = sel_registerName("alloc");
    SEL sel_initFrame = sel_registerName("initWithFrame:");
    SEL sel_setContentView = sel_registerName("setContentView:");
    SEL sel_setMask = sel_registerName("setAutoresizingMask:");
    SEL sel_makeFirst = sel_registerName("makeFirstResponder:");
    SEL sel_release = sel_registerName("release");
    id cv = ((id(*)(Class, SEL))objc_msgSend)(cls, sel_alloc);
    CGRect frame;
    frame.origin.x = 0.0; frame.origin.y = 0.0;
    frame.size.width = (double)w; frame.size.height = (double)h;
    cv = ((id(*)(id, SEL, CGRect))objc_msgSend)(cv, sel_initFrame, frame);
    if (!cv) return;
    /* 内容视图用 layer-hosting 模式：先挂自己的根 CALayer 再 setWantsLayer:YES。
     * layer-backed 视图的 backing layer 由 AppKit 管理，setFrame:/display 会清空
     * layer.contents、重排子层，导致改尺寸瞬间整窗空白/文字闪烁；layer-hosting
     * 视图的图层树完全归 lxpf 维护，窗口改尺寸时 AppKit 只更新视图 bounds（根层
     * bounds 同步），不会动整窗位图子层和区域叠加层。 */
    Class layerClass = objc_getClass("CALayer");
    if (layerClass) {
        id alloced = ((id(*)(id, SEL))objc_msgSend)((id)layerClass, sel_registerName("alloc"));
        id rootLayer = alloced ? ((id(*)(id, SEL))objc_msgSend)(alloced, sel_registerName("init")) : NULL;
        if (rootLayer) {
            ((void(*)(id, SEL, BOOL))objc_msgSend)(rootLayer, sel_registerName("setMasksToBounds:"), 1);
            ((void(*)(id, SEL, id))objc_msgSend)(cv, sel_registerName("setLayer:"), rootLayer);
            ((void(*)(id, SEL, BOOL))objc_msgSend)(cv, sel_registerName("setWantsLayer:"), 1);
            ((void(*)(id, SEL))objc_msgSend)(rootLayer, sel_registerName("release"));
        }
    }
    ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_setContentView, cv);
    /* NSViewWidthSizable(2) | NSViewHeightSizable(16) */
    ((void(*)(id, SEL, NSUInteger))objc_msgSend)(cv, sel_setMask, 18UL);
    ((BOOL(*)(id, SEL, id))objc_msgSend)((id)window, sel_makeFirst, cv);
    g_content_view = cv;
    ((void(*)(id, SEL))objc_msgSend)(cv, sel_release);
}

static void lxpf_ime_interpret_key(void* event) {
    lxpf_select_from_event(event);
    if (!g_content_view || !event) return;
    SEL sel_flags = sel_registerName("modifierFlags");
    unsigned long flags = ((unsigned long(*)(id, SEL))objc_msgSend)((id)event, sel_flags);
    /* Cmd/Ctrl 组合留给快捷键原样走 EVENT_KEY，不交给输入法。 */
    if (flags & ((1UL << 20) | (1UL << 18))) return;
    g_ime_commit[0] = '\0';
    g_ime_commit_len = 0;
    g_ime_changed = 0;
    Class arrCls = objc_getClass("NSArray");
    id arr = ((id(*)(Class, SEL, id))objc_msgSend)(arrCls, sel_registerName("arrayWithObject:"), (id)event);
    g_ime_in_interpret = 1;
    ((void(*)(id, SEL, id))objc_msgSend)((id)g_content_view, sel_registerName("interpretKeyEvents:"), arr);
    g_ime_in_interpret = 0;
}

static void lxpf_layer_set_gravity(void* window, const char* name);

static void lxpf_window_did_resize(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    lxpf_select_from_notification(notification);
    if (g_fullscreen_transition) return;
    /* 尺寸变化会触发 AppKit 重新布局标题栏，把交通灯拉回默认位置；这里重新应用自定义布局。 */
    lxpf_traffic_light_apply(g_main_window);
    /* 窗口外框刚变、宿主还没按新尺寸重绘前，把内容层改为左上角锚定不缩放，
     * 避免系统把上一帧位图整体拉伸；宿主下一次 present 会恢复 resize 与新尺寸对齐。 */
    if (g_cur) lxpf_layer_set_gravity(g_cur->window, "topLeft");
    g_resize_pending = 1;
}

static void lxpf_window_will_fullscreen(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    lxpf_select_from_notification(notification);
    g_fullscreen_transition = 1;
    g_resize_pending = 0;
}

static void lxpf_window_did_fullscreen(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    lxpf_select_from_notification(notification);
    g_fullscreen_transition = 0;
    lxpf_traffic_light_apply(g_main_window);
    g_resize_pending = 1;
}

/* 关闭按钮/系统退出：不直接关窗，只置关闭标志让事件循环返回 EVENT_QUIT，
 * 宿主可拦截（取消退出时窗口保持打开）或确认后自行清理并 window_destroy。 */
static int32_t lxpf_window_should_close(void* self, void* cmd, void* sender) {
    (void)self;
    (void)cmd;
    lxpf_select_window(sender);
    g_window_closed = 1;
    return 0;
}

static void lxpf_window_did_become_key(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    lxpf_select_from_notification(notification);
    lxpf_traffic_light_apply(g_main_window);
    lxpf_dbg("window: didBecomeKey");
}

static void lxpf_window_did_become_main(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    lxpf_select_from_notification(notification);
    lxpf_traffic_light_apply(g_main_window);
    lxpf_dbg("window: didBecomeMain");
}

static void lxpf_window_did_miniaturize(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    lxpf_select_from_notification(notification);
    lxpf_dbg("window: didMiniaturize");
}

static void lxpf_window_did_deminiaturize(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    lxpf_select_from_notification(notification);
    lxpf_traffic_light_apply(g_main_window);
    lxpf_dbg("window: didDeminiaturize");
}

static void lxpf_install_resize_delegate(void* window) {
    lxpf_select_window(window);
    Class base = objc_getClass("NSObject");
    Class cls = objc_getClass("LxpfWindowDelegate");
    if (!cls && base) {
        cls = objc_allocateClassPair(base, "LxpfWindowDelegate", 0);
        if (cls) {
            class_addMethod(cls, sel_registerName("windowDidResize:"),
                            (IMP)lxpf_window_did_resize, "v@:@");
            class_addMethod(cls, sel_registerName("windowShouldClose:"),
                            (IMP)lxpf_window_should_close, "B@:@");
            class_addMethod(cls, sel_registerName("windowDidChangeBackingProperties:"),
                            (IMP)lxpf_window_did_resize, "v@:@");
            class_addMethod(cls, sel_registerName("windowWillEnterFullScreen:"),
                            (IMP)lxpf_window_will_fullscreen, "v@:@");
            class_addMethod(cls, sel_registerName("windowDidEnterFullScreen:"),
                            (IMP)lxpf_window_did_fullscreen, "v@:@");
            class_addMethod(cls, sel_registerName("windowWillExitFullScreen:"),
                            (IMP)lxpf_window_will_fullscreen, "v@:@");
            class_addMethod(cls, sel_registerName("windowDidExitFullScreen:"),
                            (IMP)lxpf_window_did_fullscreen, "v@:@");
            class_addMethod(cls, sel_registerName("windowDidBecomeKey:"),
                            (IMP)lxpf_window_did_become_key, "v@:@");
            class_addMethod(cls, sel_registerName("windowDidBecomeMain:"),
                            (IMP)lxpf_window_did_become_main, "v@:@");
            class_addMethod(cls, sel_registerName("windowDidMiniaturize:"),
                            (IMP)lxpf_window_did_miniaturize, "v@:@");
            class_addMethod(cls, sel_registerName("windowDidDeminiaturize:"),
                            (IMP)lxpf_window_did_deminiaturize, "v@:@");
            objc_registerClassPair(cls);
        }
    }
    if (!cls) return;
    SEL sel_alloc = sel_registerName("alloc");
    SEL sel_init = sel_registerName("init");
    SEL sel_setDelegate = sel_registerName("setDelegate:");
    id delegate = ((id(*)(Class, SEL))objc_msgSend)(cls, sel_alloc);
    delegate = ((id(*)(id, SEL))objc_msgSend)(delegate, sel_init);
    if (!delegate) return;
    if (g_window_delegate) {
        ((void(*)(id, SEL))objc_msgSend)((id)g_window_delegate, sel_registerName("release"));
    }
    g_window_delegate = delegate;
    ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_setDelegate, delegate);
}

static void lxpf_menu_item_clicked(void* self, void* cmd, void* sender) {
    (void)self;
    (void)cmd;
    if (!sender) return;
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    NSInteger tag = ((NSInteger(*)(id, SEL))objc_msgSend)((id)sender, sel_registerName("tag"));
    if (tag == -1) {
        ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("orderFrontStandardAboutPanel:"), NULL);
    } else if (tag == -2) {
        ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("hide:"), NULL);
    } else if (tag == -3) {
        ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("hideOtherApplications:"), NULL);
    } else if (tag == -4) {
        ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("unhideAllApplications:"), NULL);
    } else if (tag == -5) {
        g_window_closed = 1;
    } else {
        g_menu_action = (int32_t)tag;
    }
}

static id lxpf_nsstring_len(const char* s, int64_t len) {
    Class strClass = objc_getClass("NSString");
    if (!s || len <= 0) {
        return ((id(*)(Class, SEL, const char*))objc_msgSend)(
            strClass, sel_registerName("stringWithUTF8String:"), "");
    }
    id str = ((id(*)(Class, SEL))objc_msgSend)(strClass, sel_registerName("alloc"));
    return ((id(*)(id, SEL, const void*, NSUInteger, NSUInteger))objc_msgSend)(
        str, sel_registerName("initWithBytes:length:encoding:"),
        (const void*)s, (NSUInteger)len, (NSUInteger)4);
}

static void lxpf_dbg_state(const char* tag) {
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    id keyWin = ((id(*)(id, SEL))objc_msgSend)(app, sel_registerName("keyWindow"));
    id mainWin = ((id(*)(id, SEL))objc_msgSend)(app, sel_registerName("mainWindow"));
    BOOL active = ((BOOL(*)(id, SEL))objc_msgSend)(app, sel_registerName("isActive"));
    long policy = ((long(*)(id, SEL))objc_msgSend)(app, sel_registerName("activationPolicy"));
    if (g_main_window) {
        id w = (id)g_main_window;
        BOOL vis = ((BOOL(*)(id, SEL))objc_msgSend)(w, sel_registerName("isVisible"));
        BOOL key = ((BOOL(*)(id, SEL))objc_msgSend)(w, sel_registerName("isKeyWindow"));
        BOOL main = ((BOOL(*)(id, SEL))objc_msgSend)(w, sel_registerName("isMainWindow"));
        BOOL mini = ((BOOL(*)(id, SEL))objc_msgSend)(w, sel_registerName("isMiniaturized"));
        long num = ((long(*)(id, SEL))objc_msgSend)(w, sel_registerName("windowNumber"));
        long level = ((long(*)(id, SEL))objc_msgSend)(w, sel_registerName("level"));
        lxpf_dbg("%s: appActive=%d policy=%ld keyWin=%p mainWin=%p win=%p vis=%d key=%d main=%d mini=%d num=%ld level=%ld",
                 tag, (int)active, policy, keyWin, mainWin, g_main_window, (int)vis, (int)key, (int)main, (int)mini, num, level);
    } else {
        lxpf_dbg("%s: appActive=%d policy=%ld keyWin=%p mainWin=%p win=NULL",
                 tag, (int)active, policy, keyWin, mainWin);
    }
}

/* AppKit 的激活/系统事件（type 13/14）必须交回 NSApp 处理，否则 NSApp 的
 * isActive / keyWindow / mainWindow 不会更新，窗口要等约 1 秒后的 reopen
 * AppleEvent 才真正置前。返回 1 表示已转发。 */
static int lxpf_forward_appkit_event(id event, unsigned long type) {
    if (type != 13 && type != 14) return 0;
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    lxpf_dbg("forward_appkit_event: sendEvent type=%lu", type);
    ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("sendEvent:"), event);
    lxpf_dbg_state("forward_appkit_event: after sendEvent");
    return 1;
}

static void lxpf_activate_app(id app) {
    if (!app) return;
    lxpf_dbg("activate_app: begin");
    lxpf_dbg_state("activate_app: before");
    ((void(*)(id, SEL, BOOL))objc_msgSend)(app, sel_registerName("activateIgnoringOtherApps:"), 1);
    lxpf_dbg_state("activate_app: after");
    lxpf_dbg("activate_app: end");
}

static void lxpf_bring_window_front(int activate) {
    lxpf_dbg("bring_front: enter activate=%d window=%p", activate, g_main_window);
    lxpf_dbg_state("bring_front: before");
    if (!g_main_window) return;
    BOOL mini = ((BOOL(*)(id, SEL))objc_msgSend)((id)g_main_window, sel_registerName("isMiniaturized"));
    lxpf_dbg("bring_front: isMiniaturized=%d", (int)mini);
    if (mini) {
        ((void(*)(id, SEL, id))objc_msgSend)((id)g_main_window, sel_registerName("deminiaturize:"), NULL);
        lxpf_dbg("bring_front: deminiaturize sent");
    }
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    ((void(*)(id, SEL, id))objc_msgSend)((id)g_main_window, sel_registerName("makeKeyAndOrderFront:"), app);
    lxpf_dbg("bring_front: makeKeyAndOrderFront sent");
    if (activate) lxpf_activate_app(app);
    lxpf_dbg_state("bring_front: after");
    lxpf_dbg("bring_front: done");
}

static void lxpf_app_did_become_active(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    (void)notification;
    lxpf_dbg("delegate: applicationDidBecomeActive");
    lxpf_dbg_state("delegate: didBecomeActive");
    lxpf_bring_window_front(0);
}

static BOOL lxpf_app_should_handle_reopen(void* self, void* cmd, void* sender, BOOL has_visible) {
    (void)self;
    (void)cmd;
    (void)sender;
    lxpf_dbg("delegate: applicationShouldHandleReopen hasVisible=%d", (int)has_visible);
    lxpf_dbg_state("delegate: reopen");
    lxpf_bring_window_front(1);
    return 1;
}

static void lxpf_app_will_become_active(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    (void)notification;
    lxpf_dbg("delegate: applicationWillBecomeActive");
}

static void lxpf_app_did_resign_active(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    (void)notification;
    lxpf_dbg("delegate: applicationDidResignActive");
}

static void lxpf_app_did_hide(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    (void)notification;
    lxpf_dbg("delegate: applicationDidHide");
}

static void lxpf_app_did_unhide(void* self, void* cmd, void* notification) {
    (void)self;
    (void)cmd;
    (void)notification;
    lxpf_dbg("delegate: applicationDidUnhide");
}

/* 系统退出（Dock 退出、AppleEvent quit、菜单走 NSApp terminate: 等）：
 * 返回 NSTerminateCancel 取消原生退出，改为置关闭标志交给事件循环的 EVENT_QUIT，
 * 让宿主有机会拦截或执行退出前清理。 */
static NSInteger lxpf_app_should_terminate(void* self, void* cmd, void* sender) {
    (void)self;
    (void)cmd;
    (void)sender;
    g_window_closed = 1;
    return 0;
}

static void lxpf_install_app_delegate(id app) {
    if (g_app_delegate || !app) return;
    Class base = objc_getClass("NSObject");
    Class cls = objc_getClass("LxpfAppDelegate");
    if (!cls && base) {
        cls = objc_allocateClassPair(base, "LxpfAppDelegate", 0);
        if (cls) {
            class_addMethod(cls, sel_registerName("applicationDidBecomeActive:"),
                            (IMP)lxpf_app_did_become_active, "v@:@");
            class_addMethod(cls, sel_registerName("applicationWillBecomeActive:"),
                            (IMP)lxpf_app_will_become_active, "v@:@");
            class_addMethod(cls, sel_registerName("applicationDidResignActive:"),
                            (IMP)lxpf_app_did_resign_active, "v@:@");
            class_addMethod(cls, sel_registerName("applicationDidHide:"),
                            (IMP)lxpf_app_did_hide, "v@:@");
            class_addMethod(cls, sel_registerName("applicationDidUnhide:"),
                            (IMP)lxpf_app_did_unhide, "v@:@");
            class_addMethod(cls, sel_registerName("applicationShouldHandleReopen:hasVisibleWindows:"),
                            (IMP)lxpf_app_should_handle_reopen, "B@:@B");
            class_addMethod(cls, sel_registerName("applicationShouldTerminate:"),
                            (IMP)lxpf_app_should_terminate, "q@:@");
            objc_registerClassPair(cls);
        }
    }
    if (!cls) return;
    id obj = ((id(*)(Class, SEL))objc_msgSend)(cls, sel_registerName("alloc"));
    g_app_delegate = ((id(*)(id, SEL))objc_msgSend)(obj, sel_registerName("init"));
    if (!g_app_delegate) return;
    ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("setDelegate:"), g_app_delegate);
}

static void lxpf_set_process_name_len(const char* name, int64_t name_len) {
    if (!name || name_len <= 0) return;
    Class infoClass = objc_getClass("NSProcessInfo");
    id info = ((id(*)(Class, SEL))objc_msgSend)(infoClass, sel_registerName("processInfo"));
    SEL sel_setName = sel_registerName("setProcessName:");
    if (info && ((BOOL(*)(id, SEL, SEL))objc_msgSend)(info, sel_registerName("respondsToSelector:"), sel_setName)) {
        ((void(*)(id, SEL, id))objc_msgSend)(info, sel_setName, lxpf_nsstring_len(name, name_len));
    }
}

static id lxpf_menu_item_new(const char* title, int64_t title_len,
                             const char* key, int64_t key_len, int32_t modifiers) {
    Class itemClass = objc_getClass("NSMenuItem");
    id item = ((id(*)(Class, SEL))objc_msgSend)(itemClass, sel_registerName("alloc"));
    id ns_title = lxpf_nsstring_len(title, title_len);
    id ns_key = lxpf_nsstring_len(key, key_len);
    item = ((id(*)(id, SEL, id, SEL, id))objc_msgSend)(
        item, sel_registerName("initWithTitle:action:keyEquivalent:"),
        ns_title, NULL, ns_key);
    if (!item) return NULL;
    ((void(*)(id, SEL, id))objc_msgSend)(item, sel_registerName("setTarget:"), g_menu_delegate);
    SEL sel_action = sel_registerName("lxpfMenuItemClicked:");
    ((void(*)(id, SEL, SEL))objc_msgSend)(item, sel_registerName("setAction:"), sel_action);
    if (modifiers != 0) {
        ((void(*)(id, SEL, unsigned long))objc_msgSend)(
            item, sel_registerName("setKeyEquivalentModifierMask:"), (unsigned long)modifiers);
    }
    return item;
}

static void lxpf_menu_install_delegate(void) {
    if (g_menu_delegate) return;
    Class base = objc_getClass("NSObject");
    Class cls = objc_getClass("LxpfMenuDelegate");
    if (!cls && base) {
        cls = objc_allocateClassPair(base, "LxpfMenuDelegate", 0);
        if (cls) {
            class_addMethod(cls, sel_registerName("lxpfMenuItemClicked:"),
                            (IMP)lxpf_menu_item_clicked, "v@:@");
            objc_registerClassPair(cls);
        }
    }
    if (!cls) return;
    id obj = ((id(*)(Class, SEL))objc_msgSend)(cls, sel_registerName("alloc"));
    g_menu_delegate = ((id(*)(id, SEL))objc_msgSend)(obj, sel_registerName("init"));
}

void lxpf_menu_begin(const char* app_name, int64_t app_name_len) {
#ifdef __APPLE__
    if (!app_name || app_name_len <= 0) {
        app_name = "Linc";
        app_name_len = 4;
    }
    if (g_main_menu) {
        ((void(*)(id, SEL))objc_msgSend)(g_main_menu, sel_registerName("release"));
        g_main_menu = NULL;
    }
    g_menu_action = 0;
    lxpf_menu_install_delegate();
    id ns_app = lxpf_nsstring_len(app_name, app_name_len);
    lxpf_set_process_name_len(app_name, app_name_len);
    Class menuClass = objc_getClass("NSMenu");
    id menu = ((id(*)(Class, SEL))objc_msgSend)(menuClass, sel_registerName("alloc"));
    g_main_menu = ((id(*)(id, SEL, id))objc_msgSend)(menu, sel_registerName("initWithTitle:"), ns_app);
    /* 应用菜单：主菜单第一项标题就是系统顶栏左侧的粗体应用名。 */
    id appItem = lxpf_menu_item_new(app_name, app_name_len, "", 0, 0);
    ((void(*)(id, SEL, NSInteger))objc_msgSend)(appItem, sel_registerName("setTag:"), -1);
    id appMenu = ((id(*)(Class, SEL))objc_msgSend)(menuClass, sel_registerName("alloc"));
    appMenu = ((id(*)(id, SEL, id))objc_msgSend)(appMenu, sel_registerName("initWithTitle:"), ns_app);
    ((void(*)(id, SEL, id))objc_msgSend)(appItem, sel_registerName("setSubmenu:"), appMenu);
    ((void(*)(id, SEL, id))objc_msgSend)(g_main_menu, sel_registerName("addItem:"), appItem);
    g_current_menu = appMenu;
#else
    (void)app_name;
    (void)app_name_len;
#endif
}

void lxpf_menu_add_submenu(const char* title, int64_t title_len) {
#ifdef __APPLE__
    if (!g_main_menu) return;
    Class menuClass = objc_getClass("NSMenu");
    id item = lxpf_menu_item_new(title ? title : "", title_len, "", 0, 0);
    id submenu = ((id(*)(Class, SEL))objc_msgSend)(menuClass, sel_registerName("alloc"));
    submenu = ((id(*)(id, SEL, id))objc_msgSend)(submenu, sel_registerName("initWithTitle:"),
                                                lxpf_nsstring_len(title, title_len));
    ((void(*)(id, SEL, id))objc_msgSend)(item, sel_registerName("setSubmenu:"), submenu);
    ((void(*)(id, SEL, id))objc_msgSend)(g_main_menu, sel_registerName("addItem:"), item);
    g_current_menu = submenu;
#else
    (void)title;
    (void)title_len;
#endif
}

void lxpf_menu_add_item(const char* title, int64_t title_len,
                        const char* key, int64_t key_len,
                        int32_t modifiers, int32_t action_id) {
#ifdef __APPLE__
    if (!g_current_menu) return;
    id item = lxpf_menu_item_new(title, title_len, key, key_len, modifiers);
    if (!item) return;
    ((void(*)(id, SEL, NSInteger))objc_msgSend)(item, sel_registerName("setTag:"), (NSInteger)action_id);
    ((void(*)(id, SEL, id))objc_msgSend)(g_current_menu, sel_registerName("addItem:"), item);
#else
    (void)title; (void)title_len; (void)key; (void)key_len; (void)modifiers; (void)action_id;
#endif
}

void lxpf_menu_add_separator(void) {
#ifdef __APPLE__
    if (!g_current_menu) return;
    Class itemClass = objc_getClass("NSMenuItem");
    id sep = ((id(*)(Class, SEL))objc_msgSend)(itemClass, sel_registerName("separatorItem"));
    if (sep) {
        ((void(*)(id, SEL, id))objc_msgSend)(g_current_menu, sel_registerName("addItem:"), sep);
    }
#endif
}

void lxpf_menu_end(void) {
#ifdef __APPLE__
    if (!g_main_menu) return;
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    ((BOOL(*)(id, SEL, long))objc_msgSend)(app, sel_registerName("setActivationPolicy:"), 0L);
    ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("setMainMenu:"), g_main_menu);
    lxpf_activate_app(app);
#endif
}

int32_t lxpf_event_menu_action(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    int32_t a = g_menu_action;
    g_menu_action = 0;
    return a;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

#else /* !__APPLE__：macOS 菜单 API 在 Linux/Windows 提供空实现，供 lxpf 跨平台链接 */
void lxpf_menu_begin(const char* app_name, int64_t app_name_len) {
    (void)app_name; (void)app_name_len;
}
void lxpf_menu_add_submenu(const char* title, int64_t title_len) {
    (void)title; (void)title_len;
}
void lxpf_menu_add_item(const char* title, int64_t title_len,
                        const char* key, int64_t key_len,
                        int32_t modifiers, int32_t action_id) {
    (void)title; (void)title_len; (void)key; (void)key_len; (void)modifiers; (void)action_id;
}
void lxpf_menu_add_separator(void) {}
void lxpf_menu_end(void) {}
int32_t lxpf_event_menu_action(void* window) {
    lxpf_select_window(window);
    return 0;
}

#endif /* __APPLE__ */

/* 系统图像解码（macOS ImageIO）：把常见图片格式（含有损 WebP）解成预乘 RGBA8。
 * 返回 {data,len} 视图；缓冲由静态区复用，lx 侧按 FFI 阶段 10 立即深拷贝。 */
typedef struct { const void* data; int64_t len; } lxpf_u8_view;
static uint8_t* g_img_decode_buf = NULL;
static int64_t g_img_decode_cap = 0;

lxpf_u8_view lxpf_decode_image_rgba(const uint8_t* data, int64_t len,
                                    int32_t width, int32_t height) {
    lxpf_u8_view view = { NULL, 0 };
    if (!data || len <= 0 || width <= 0 || height <= 0) return view;
    if ((int64_t)width * (int64_t)height > 16777216LL) return view;
    int64_t need = (int64_t)width * (int64_t)height * 4LL;
#ifdef __APPLE__
    CFDataRef cfdata = CFDataCreate(kCFAllocatorDefault, data, (CFIndex)len);
    if (!cfdata) return view;
    CGImageSourceRef src = CGImageSourceCreateWithData(cfdata, NULL);
    CFRelease(cfdata);
    if (!src) return view;
    CGImageRef img = CGImageSourceCreateImageAtIndex(src, 0, NULL);
    CFRelease(src);
    if (!img) return view;
    if (g_img_decode_cap < need) {
        uint8_t* nb = (uint8_t*)realloc(g_img_decode_buf, (size_t)need);
        if (!nb) { CGImageRelease(img); return view; }
        g_img_decode_buf = nb;
        g_img_decode_cap = need;
    }
    memset(g_img_decode_buf, 0, (size_t)need);
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(g_img_decode_buf, (size_t)width, (size_t)height, 8,
                                             (size_t)width * 4, cs,
                                             kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!ctx) { CGImageRelease(img); return view; }
    CGContextClearRect(ctx, CGRectMake(0, 0, width, height));
    CGContextDrawImage(ctx, CGRectMake(0, 0, width, height), img);
    CGContextRelease(ctx);
    CGImageRelease(img);
    view.data = g_img_decode_buf;
    view.len = need;
#endif
    return view;
}



/* PDF/图像 OCR（macOS Vision，运行时 dlopen，避免各消费方额外链接 Vision）：
 * 输入预乘 RGBA8，返回按识别顺序拼接、换行分隔的 UTF-8 文本；非 Apple 平台返回空串。 */
static char g_ocr_text[16384];
const char* lxpf_ocr_rgba(const unsigned char* data, int64_t data_len, int32_t width, int32_t height) {
    g_ocr_text[0] = '\0';
#ifdef __APPLE__
    if (!data || data_len <= 0 || width <= 0 || height <= 0) return g_ocr_text;
    int64_t need_bytes = (int64_t)width * (int64_t)height * 4LL;
    if (need_bytes <= 0 || need_bytes > data_len || need_bytes > 67108864LL) return g_ocr_text;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate((void*)data, (size_t)width, (size_t)height, 8,
                                             (size_t)width * 4, cs,
                                             kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    CGColorSpaceRelease(cs);
    if (!ctx) return g_ocr_text;
    CGImageRef img = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!img) return g_ocr_text;
    void* vh = dlopen("/System/Library/Frameworks/Vision.framework/Vision", RTLD_LAZY);
    if (!vh) { CGImageRelease(img); return g_ocr_text; }
    Class reqCls = objc_getClass("VNRecognizeTextRequest");
    Class hCls = objc_getClass("VNImageRequestHandler");
    Class arrCls = objc_getClass("NSArray");
    Class dictCls = objc_getClass("NSDictionary");
    Class poolCls = objc_getClass("NSAutoreleasePool");
    id pool = NULL;
    if (poolCls) {
        pool = ((id(*)(Class, SEL))objc_msgSend)(poolCls, sel_registerName("alloc"));
        pool = ((id(*)(id, SEL))objc_msgSend)(pool, sel_registerName("init"));
    }
    if (reqCls && hCls && arrCls && dictCls) {
        id req = ((id(*)(Class, SEL))objc_msgSend)(reqCls, sel_registerName("alloc"));
        req = ((id(*)(id, SEL))objc_msgSend)(req, sel_registerName("init"));
        ((void(*)(id, SEL, long))objc_msgSend)(req, sel_registerName("setRecognitionLevel:"), 0L);
        ((void(*)(id, SEL, BOOL))objc_msgSend)(req, sel_registerName("setUsesLanguageCorrection:"), 1);
        id opts = ((id(*)(Class, SEL))objc_msgSend)(dictCls, sel_registerName("dictionary"));
        id handler = ((id(*)(Class, SEL))objc_msgSend)(hCls, sel_registerName("alloc"));
        handler = ((id(*)(id, SEL, CGImageRef, id))objc_msgSend)(handler, sel_registerName("initWithCGImage:options:"), img, opts);
        id reqs = ((id(*)(Class, SEL, id))objc_msgSend)(arrCls, sel_registerName("arrayWithObject:"), req);
        id err_ref = NULL;
        BOOL performed = ((BOOL(*)(id, SEL, id, void*))objc_msgSend)(handler, sel_registerName("performRequests:error:"), reqs, &err_ref);
        id results = performed ? ((id(*)(id, SEL))objc_msgSend)(req, sel_registerName("results")) : NULL;
        if (results) {
            NSUInteger count = ((NSUInteger(*)(id, SEL))objc_msgSend)(results, sel_registerName("count"));
            size_t used = 0;
            NSUInteger i = 0;
            for (i = 0; i < count; i++) {
                id obs = ((id(*)(id, SEL, NSUInteger))objc_msgSend)(results, sel_registerName("objectAtIndex:"), i);
                id cands = ((id(*)(id, SEL, NSUInteger))objc_msgSend)(obs, sel_registerName("topCandidates:"), 1UL);
                id top = ((id(*)(id, SEL))objc_msgSend)(cands, sel_registerName("firstObject"));
                if (!top) continue;
                id ns = ((id(*)(id, SEL))objc_msgSend)(top, sel_registerName("string"));
                if (!ns) continue;
                const char* u = ((const char*(*)(id, SEL))objc_msgSend)(ns, sel_registerName("UTF8String"));
                if (!u) continue;
                size_t ul = strlen(u);
                if (used + ul + 2 >= sizeof(g_ocr_text)) break;
                memcpy(g_ocr_text + used, u, ul);
                used += ul;
                g_ocr_text[used++] = '\n';
                g_ocr_text[used] = '\0';
            }
        }
        if (handler) ((void(*)(id, SEL))objc_msgSend)(handler, sel_registerName("release"));
        if (req) ((void(*)(id, SEL))objc_msgSend)(req, sel_registerName("release"));
    }
    if (pool) {
        ((void(*)(id, SEL))objc_msgSend)(pool, sel_registerName("drain"));
    }
    CGImageRelease(img);
    dlclose(vh);
#else
    (void)data; (void)data_len; (void)width; (void)height;
#endif
    return g_ocr_text;
}

typedef struct PlatformWindow PlatformWindow;
struct PlatformWindow { int unused; };
typedef struct PlatformFont PlatformFont;
struct PlatformFont { int unused; };

typedef struct PlatformGlyphInfo {
    uint32_t codepoint;
    int32_t  x_advance;
    int32_t  y_advance;
    int32_t  x_offset;
    int32_t  y_offset;
    uint32_t cluster;
} PlatformGlyphInfo;

#define PLATFORM_EVENT_NONE      0
#define PLATFORM_EVENT_QUIT     1
#define PLATFORM_EVENT_KEY     2
#define PLATFORM_EVENT_MOUSE   3
#define PLATFORM_EVENT_FOCUS   4
#define PLATFORM_EVENT_SCROLL  5
#define PLATFORM_EVENT_MODIFIER 6
#define PLATFORM_EVENT_RESIZE   7
#define PLATFORM_EVENT_IME      8
#define PLATFORM_EVENT_MENU     9

/* 修饰键位：与 `packages/lxpf/input.lx` 的 MOD_* 常量保持一致。 */
#define PLATFORM_MOD_SHIFT   1
#define PLATFORM_MOD_CTRL    2
#define PLATFORM_MOD_ALT     4
#define PLATFORM_MOD_CMD     8
#define PLATFORM_MOD_CAPS   16
#define PLATFORM_MOD_FN     32

/* ========== 窗口 ========== */

#ifdef __APPLE__
static void lxpf_layer_set_gravity(void* window, const char* name);
/* 把窗口放到屏幕可用区域（visibleFrame，避开菜单栏与 Dock）的正中央。
 * 不设置位置时 NSWindow 会落在左下角；窗口比可用区域大时贴左上角。 */
static void lxpf_center_window(id window) {
    if (!window) return;
    id scr = ((id(*)(id, SEL))objc_msgSend)(window, sel_registerName("screen"));
    if (!scr) {
        Class screenClass = objc_getClass("NSScreen");
        scr = ((id(*)(Class, SEL))objc_msgSend)(screenClass, sel_registerName("mainScreen"));
    }
    if (!scr) return;
    CGRect vf = lxpf_msg_rect(scr, sel_registerName("visibleFrame"));
    CGRect fr = lxpf_msg_rect(window, sel_registerName("frame"));
    double x = vf.origin.x + (vf.size.width - fr.size.width) / 2.0;
    double y = vf.origin.y + (vf.size.height - fr.size.height) / 2.0;
    if (fr.size.width >= vf.size.width) x = vf.origin.x;
    if (fr.size.height >= vf.size.height) y = vf.origin.y;
    fr.origin.x = x;
    fr.origin.y = y;
    ((void(*)(id, SEL, CGRect, BOOL))objc_msgSend)(window, sel_registerName("setFrame:display:"), fr, 0);
    lxpf_traffic_light_apply((void*)window);
}

/* 主屏高度：lx 侧窗口坐标以主屏左上角为原点（y 向下），Cocoa frame 以左下角为原点，
 * 两者换算需要主屏高度。 */
static double lxpf_primary_screen_height(void) {
    Class screenClass = objc_getClass("NSScreen");
    id primary = NULL;
    id screens = ((id(*)(Class, SEL))objc_msgSend)(screenClass, sel_registerName("screens"));
    if (screens) {
        primary = ((id(*)(id, SEL))objc_msgSend)(screens, sel_registerName("firstObject"));
    }
    if (!primary) {
        primary = ((id(*)(Class, SEL))objc_msgSend)(screenClass, sel_registerName("mainScreen"));
    }
    if (!primary) return 0.0;
    CGRect fr = lxpf_msg_rect(primary, sel_registerName("frame"));
    return fr.size.height;
}

static int32_t lxpf_round_i32(double v) {
    return (int32_t)(v >= 0.0 ? v + 0.5 : v - 0.5);
}

/* 按 lx 侧坐标（主屏左上角原点，y 向下）设置窗口外框左上角位置。 */
static void lxpf_set_window_position_raw(id window, double x, double y) {
    if (!window) return;
    double screen_h = lxpf_primary_screen_height();
    CGRect fr = lxpf_msg_rect(window, sel_registerName("frame"));
    fr.origin.x = x;
    fr.origin.y = screen_h - y - fr.size.height;
    ((void(*)(id, SEL, CGRect, BOOL))objc_msgSend)(window, sel_registerName("setFrame:display:"), fr, 1);
    lxpf_traffic_light_apply(window);
}
#endif

void* lxpf_window_create(const char* title, int64_t title_len, int32_t width, int32_t height,
                         int32_t x, int32_t y, int32_t has_position) {
#ifdef __APPLE__
    int32_t w = width;
    int32_t h = height;
    /* 进程名要在 sharedApplication 之前设，顶栏应用名才不会是临时可执行文件名。 */
    if (title && title_len > 0) lxpf_set_process_name_len(title, title_len);
    Class appClass = objc_getClass("NSApplication");
    SEL sel_sharedApp = sel_registerName("sharedApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_sharedApp);

    Class winClass = objc_getClass("NSWindow");
    SEL sel_alloc = sel_registerName("alloc");
    id window = ((id(*)(Class, SEL))objc_msgSend)(winClass, sel_alloc);

    CGRect rect;
    rect.origin.x = 0;
    rect.origin.y = 0;
    rect.size.width = (double)w;
    rect.size.height = (double)h;
    SEL sel_init = sel_registerName("initWithContentRect:styleMask:backing:defer:");
    /* 沉浸式标题栏：NSFullSizeContentView 让内容视图铺满整个窗口（延伸到标题栏下方），
     * 标题栏透明且隐藏标题文字，交通灯由系统直接浮在宿主自绘的深色顶栏上；
     * 标题栏分隔线去掉，避免内容区顶部出现系统白线。 */
    id windowInit = ((id(*)(id, SEL, CGRect, NSUInteger, NSUInteger, BOOL))objc_msgSend)(
        window, sel_init, rect,
        NSTitledWindowMask | NSClosableWindowMask | NSMiniaturizableWindowMask | NSResizableWindowMask | NSFullSizeContentViewWindowMask,
        NSBackingStoreBuffered, 0);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setTitlebarAppearsTransparent:"), 1);
    ((void(*)(id, SEL, long))objc_msgSend)(windowInit, sel_registerName("setTitleVisibility:"), 1);
    {
        SEL sel_sep = sel_registerName("setTitlebarSeparatorStyle:");
        if (((BOOL(*)(id, SEL, SEL))objc_msgSend)(windowInit, sel_registerName("respondsToSelector:"), sel_sep)) {
            ((void(*)(id, SEL, long))objc_msgSend)(windowInit, sel_sep, 0);
        }
    }

    if (title) {
        Class strClass = objc_getClass("NSString");
        SEL sel_strUTF8 = sel_registerName("stringWithUTF8String:");
        id titleStr = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_strUTF8, title);
        SEL sel_setTitle = sel_registerName("setTitle:");
        ((void(*)(id, SEL, id))objc_msgSend)(windowInit, sel_setTitle, titleStr);
    }

    SEL sel_released = sel_registerName("setReleasedWhenClosed:");
    ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_released, 0);

    SEL sel_accepts = sel_registerName("setAcceptsMouseMovedEvents:");
    ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_accepts, 1);

    LxpfWinState* main_st = lxpf_register_window(windowInit, 1);
    if (!main_st) {
        ((void(*)(id, SEL))objc_msgSend)(windowInit, sel_registerName("release"));
        return NULL;
    }
    main_st->window_w = w;
    main_st->window_h = h;
    lxpf_install_content_view(windowInit, w, h);
    if (has_position) {
        lxpf_set_window_position_raw(windowInit, (double)x, (double)y);
    } else {
        lxpf_center_window(windowInit);
    }
    lxpf_dbg("window_create: setActivationPolicy Regular");
    ((BOOL(*)(id, SEL, long))objc_msgSend)(app, sel_registerName("setActivationPolicy:"), 0L);
    lxpf_install_app_delegate(app);
    if (!g_app_finished_launching) {
        g_app_finished_launching = 1;
        lxpf_dbg("window_create: finishLaunching begin");
        ((void(*)(id, SEL))objc_msgSend)(app, sel_registerName("finishLaunching"));
        lxpf_dbg("window_create: finishLaunching end");
    }
    g_main_window = windowInit;
    g_traffic_window = NULL;
    g_traffic_custom = 0;
    lxpf_activate_app(app);
    SEL sel_makeKey = sel_registerName("makeKeyAndOrderFront:");
    lxpf_dbg("window_create: makeKeyAndOrderFront");
    ((void(*)(id, SEL, id))objc_msgSend)(windowInit, sel_makeKey, app);
    lxpf_install_resize_delegate(windowInit);
    g_resize_pending = 0;
    g_window_w = w;
    g_window_h = h;
    return windowInit;
#else
    (void)title; (void)width; (void)height; (void)x; (void)y; (void)has_position;
    return NULL;
#endif
}

/* 多窗口扩展：flags 位定义与 packages/lxpf/window.lx 的 WIN_FLAG_* 常量一致。 */
#define LXPF_WIN_FLAG_BORDERLESS          1
#define LXPF_WIN_FLAG_RESIZABLE           2
#define LXPF_WIN_FLAG_MOVABLE             4
#define LXPF_WIN_FLAG_ALWAYS_ON_TOP       8
#define LXPF_WIN_FLAG_NON_ACTIVATING      16
#define LXPF_WIN_FLAG_TRANSPARENT         32
#define LXPF_WIN_FLAG_IGNORES_MOUSE       64
#define LXPF_WIN_FLAG_ATTACHED_PARENT     128
#define LXPF_WIN_FLAG_HIDDEN_ON_DEACTIVATE 256
#define LXPF_WIN_FLAG_FOCUS_ON_OPEN       512
#define LXPF_WIN_FLAG_TITLED              1024
#define LXPF_WIN_FLAG_SECONDARY           2048

static int32_t lxpf_panel_can_become_key(void* self, void* cmd) {
    (void)self; (void)cmd;
    return 1;
}
static int32_t lxpf_panel_can_become_main(void* self, void* cmd) {
    (void)self; (void)cmd;
    return 0;
}

static Class lxpf_floating_panel_class(void) {
    Class base = objc_getClass("NSPanel");
    if (!base) return objc_getClass("NSWindow");
    Class cls = objc_getClass("LxpfPanel");
    if (!cls) {
        cls = objc_allocateClassPair(base, "LxpfPanel", 0);
        if (cls) {
            class_addMethod(cls, sel_registerName("canBecomeKeyWindow"),
                            (IMP)lxpf_panel_can_become_key, "B@:");
            class_addMethod(cls, sel_registerName("canBecomeMainWindow"),
                            (IMP)lxpf_panel_can_become_main, "B@:");
            objc_registerClassPair(cls);
        }
    }
    return cls ? cls : base;
}

static void lxpf_window_ensure_app(id app) {
    if (!app) return;
    ((BOOL(*)(id, SEL, long))objc_msgSend)(app, sel_registerName("setActivationPolicy:"), 0L);
    lxpf_install_app_delegate(app);
    if (!g_app_finished_launching) {
        g_app_finished_launching = 1;
        ((void(*)(id, SEL))objc_msgSend)(app, sel_registerName("finishLaunching"));
    }
}

void* lxpf_window_create_ex(const char* title, int64_t title_len,
                            int32_t width, int32_t height,
                            int32_t x, int32_t y, int32_t has_position,
                            int32_t flags,
                            int32_t min_width, int32_t min_height) {
#ifdef __APPLE__
    int32_t w = width > 0 ? width : 320;
    int32_t h = height > 0 ? height : 200;
    if (title && title_len > 0 && !g_main_window) lxpf_set_process_name_len(title, title_len);
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    lxpf_window_ensure_app(app);

    int borderless = (flags & LXPF_WIN_FLAG_BORDERLESS) != 0;
    int resizable = (flags & LXPF_WIN_FLAG_RESIZABLE) != 0;
    int always_on_top = (flags & LXPF_WIN_FLAG_ALWAYS_ON_TOP) != 0;
    int non_activating = (flags & LXPF_WIN_FLAG_NON_ACTIVATING) != 0;
    int transparent = (flags & LXPF_WIN_FLAG_TRANSPARENT) != 0;
    int ignores_mouse = (flags & LXPF_WIN_FLAG_IGNORES_MOUSE) != 0;
    int attached = (flags & LXPF_WIN_FLAG_ATTACHED_PARENT) != 0;
    int hidden_on_deactivate = (flags & LXPF_WIN_FLAG_HIDDEN_ON_DEACTIVATE) != 0;
    int focus_on_open = (flags & LXPF_WIN_FLAG_FOCUS_ON_OPEN) != 0;
    int movable = (flags & LXPF_WIN_FLAG_MOVABLE) != 0;
    int titled = (flags & LXPF_WIN_FLAG_TITLED) != 0;

    Class winClass = (borderless || non_activating || always_on_top)
        ? lxpf_floating_panel_class() : objc_getClass("NSWindow");
    id window = ((id(*)(Class, SEL))objc_msgSend)(winClass, sel_registerName("alloc"));
    CGRect rect;
    rect.origin.x = 0.0;
    rect.origin.y = 0.0;
    rect.size.width = (double)w;
    rect.size.height = (double)h;
    NSUInteger style = 0;
    if (borderless) {
        style = 0;
        if (resizable) style |= NSResizableWindowMask;
        if (non_activating) style |= (1UL << 7); /* NSWindowStyleMaskNonactivatingPanel */
    } else {
        style = NSTitledWindowMask | NSClosableWindowMask;
        if (resizable) style |= NSResizableWindowMask | NSMiniaturizableWindowMask;
        if (!titled) style |= NSFullSizeContentViewWindowMask;
    }
    id windowInit = ((id(*)(id, SEL, CGRect, NSUInteger, NSUInteger, BOOL))objc_msgSend)(
        window, sel_registerName("initWithContentRect:styleMask:backing:defer:"),
        rect, style, NSBackingStoreBuffered, 0);
    if (!windowInit) return NULL;
    ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setReleasedWhenClosed:"), 0);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setAcceptsMouseMovedEvents:"), 1);
    if (!borderless && !titled) {
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setTitlebarAppearsTransparent:"), 1);
        ((void(*)(id, SEL, long))objc_msgSend)(windowInit, sel_registerName("setTitleVisibility:"), 1);
        SEL sel_sep = sel_registerName("setTitlebarSeparatorStyle:");
        if (((BOOL(*)(id, SEL, SEL))objc_msgSend)(windowInit, sel_registerName("respondsToSelector:"), sel_sep)) {
            ((void(*)(id, SEL, long))objc_msgSend)(windowInit, sel_sep, 0);
        }
    }
    if (title) {
        Class strClass = objc_getClass("NSString");
        id titleStr = ((id(*)(Class, SEL, const char*))objc_msgSend)(
            strClass, sel_registerName("stringWithUTF8String:"), title);
        ((void(*)(id, SEL, id))objc_msgSend)(windowInit, sel_registerName("setTitle:"), titleStr);
    }
    if (min_width > 0 || min_height > 0) {
        CGSize ms;
        ms.width = (double)(min_width > 0 ? min_width : 80);
        ms.height = (double)(min_height > 0 ? min_height : 60);
        ((void(*)(id, SEL, CGSize))objc_msgSend)(windowInit, sel_registerName("setMinSize:"), ms);
    }
    LxpfWinState* st = lxpf_register_window(windowInit, 0);
    if (!st) {
        ((void(*)(id, SEL))objc_msgSend)(windowInit, sel_registerName("release"));
        return NULL;
    }
    st->is_borderless = borderless;
    st->is_transparent = transparent;
    st->always_on_top = always_on_top;
    st->focus_policy = non_activating ? 1 : (ignores_mouse ? 2 : 0);
    st->ignores_mouse = ignores_mouse;
    st->attached_to_parent = attached;
    st->hidden_on_deactivate = hidden_on_deactivate;
    st->window_w = w;
    st->window_h = h;
    lxpf_install_content_view(windowInit, w, h);
    if (transparent) {
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setOpaque:"), 0);
        Class colorClass = objc_getClass("NSColor");
        id clear = ((id(*)(Class, SEL))objc_msgSend)(colorClass, sel_registerName("clearColor"));
        ((void(*)(id, SEL, id))objc_msgSend)(windowInit, sel_registerName("setBackgroundColor:"), clear);
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setHasShadow:"), 0);
    }
    if (always_on_top) {
        ((void(*)(id, SEL, long))objc_msgSend)(windowInit, sel_registerName("setLevel:"), 3L);
    }
    if (ignores_mouse) {
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setIgnoresMouseEvents:"), 1);
    }
    if (hidden_on_deactivate) {
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setHidesOnDeactivate:"), 1);
    }
    if (movable) {
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setMovable:"), 1);
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setMovableByWindowBackground:"), borderless ? 1 : 0);
    } else {
        ((void(*)(id, SEL, BOOL))objc_msgSend)(windowInit, sel_registerName("setMovable:"), 0);
    }
    lxpf_select_window(windowInit);
    if (has_position) {
        lxpf_set_window_position_raw(windowInit, (double)x, (double)y);
    } else {
        lxpf_center_window(windowInit);
    }
    lxpf_install_resize_delegate(windowInit);
    lxpf_select_window(windowInit);
    if (focus_on_open) {
        if (non_activating) {
            ((void(*)(id, SEL, id))objc_msgSend)((id)windowInit, sel_registerName("orderFront:"), app);
        } else {
            lxpf_activate_app(app);
            ((void(*)(id, SEL, id))objc_msgSend)((id)windowInit, sel_registerName("makeKeyAndOrderFront:"), app);
        }
    } else {
        ((void(*)(id, SEL, id))objc_msgSend)((id)windowInit, sel_registerName("orderFront:"), app);
    }
    return windowInit;
#else
    (void)title; (void)title_len; (void)width; (void)height; (void)x; (void)y;
    (void)has_position; (void)flags; (void)min_width; (void)min_height;
    return NULL;
#endif
}

/* 返回当前主窗口句柄（无主窗口返回 NULL）。 */
void* lxpf_window_main(void) {
#ifdef __APPLE__
    return g_main_window;
#else
    return NULL;
#endif
}

int32_t lxpf_window_attach_parent(void* child, void* parent) {
#ifdef __APPLE__
    if (!child || !parent) return -1;
    LxpfWinState* st = lxpf_find_state(child);
    if (!st) return -1;
    st->attached_to_parent = 1;
    ((void(*)(id, SEL, id, long))objc_msgSend)((id)parent, sel_registerName("addChildWindow:ordered:"),
                                               (id)child, 1L);
    return 0;
#else
    (void)child; (void)parent; return -1;
#endif
}

int32_t lxpf_window_show(void* window) {
#ifdef __APPLE__
    if (!window) return -1;
    id app = ((id(*)(Class, SEL))objc_msgSend)(objc_getClass("NSApplication"), sel_registerName("sharedApplication"));
    ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_registerName("orderFront:"), app);
    return 0;
#else
    (void)window; return -1;
#endif
}

int32_t lxpf_window_hide(void* window) {
#ifdef __APPLE__
    if (!window) return -1;
    ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_registerName("orderOut:"), NULL);
    return 0;
#else
    (void)window; return -1;
#endif
}

int32_t lxpf_window_focus(void* window) {
#ifdef __APPLE__
    if (!window) return -1;
    lxpf_select_window(window);
    id app = ((id(*)(Class, SEL))objc_msgSend)(objc_getClass("NSApplication"), sel_registerName("sharedApplication"));
    lxpf_activate_app(app);
    ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_registerName("makeKeyAndOrderFront:"), app);
    return 0;
#else
    (void)window; return -1;
#endif
}

int32_t lxpf_window_is_visible(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    return ((BOOL(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("isVisible")) ? 1 : 0;
#else
    (void)window; return 0;
#endif
}

/* 查询窗口是否处于 macOS 原生全屏（styleMask 含 NSWindowStyleMaskFullScreen）。
 * 原生全屏时系统隐藏交通灯，宿主可据此回收顶栏左侧预留的交通灯空间。
 * 非 macOS 或空窗口返回 0。 */
int32_t lxpf_window_is_fullscreen(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    unsigned long mask = ((unsigned long(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("styleMask"));
    return (mask & (1UL << 14)) ? 1 : 0;
#else
    (void)window; return 0;
#endif
}

int32_t lxpf_window_is_fullscreen_current(void) {
#ifdef __APPLE__
    if (!g_main_window) return 0;
    return lxpf_window_is_fullscreen(g_main_window);
#else
    return 0;
#endif
}

int32_t lxpf_window_set_size(void* window, int32_t width, int32_t height) {
#ifdef __APPLE__
    if (!window || width <= 0 || height <= 0) return -1;
    lxpf_select_window(window);
    CGSize sz;
    sz.width = (double)width;
    sz.height = (double)height;
    ((void(*)(id, SEL, CGSize))objc_msgSend)((id)window, sel_registerName("setContentSize:"), sz);
    g_window_w = width;
    g_window_h = height;
    return 0;
#else
    (void)window; (void)width; (void)height; return -1;
#endif
}

int32_t lxpf_window_set_always_on_top(void* window, int32_t on) {
#ifdef __APPLE__
    if (!window) return -1;
    lxpf_select_window(window);
    ((void(*)(id, SEL, long))objc_msgSend)((id)window, sel_registerName("setLevel:"), on ? 3L : 0L);
    if (g_cur && g_cur->window == window) g_cur->always_on_top = on ? 1 : 0;
    return 0;
#else
    (void)window; (void)on; return -1;
#endif
}

int32_t lxpf_window_set_ignores_mouse(void* window, int32_t ignore) {
#ifdef __APPLE__
    if (!window) return -1;
    lxpf_select_window(window);
    ((void(*)(id, SEL, BOOL))objc_msgSend)((id)window, sel_registerName("setIgnoresMouseEvents:"), ignore ? 1 : 0);
    if (g_cur && g_cur->window == window) g_cur->ignores_mouse = ignore ? 1 : 0;
    return 0;
#else
    (void)window; (void)ignore; return -1;
#endif
}

int32_t lxpf_window_level(void* window) {
#ifdef __APPLE__
    if (!window) return -999;
    return (int32_t)((long(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("level"));
#else
    (void)window; return -999;
#endif
}

int32_t lxpf_window_is_main(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    LxpfWinState* st = lxpf_find_state(window);
    return (st && st->is_main) ? 1 : 0;
#else
    (void)window; return 0;
#endif
}

int32_t lxpf_window_is_borderless(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    LxpfWinState* st = lxpf_find_state(window);
    return (st && st->is_borderless) ? 1 : 0;
#else
    (void)window; return 0;
#endif
}

int32_t lxpf_window_is_transparent(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    LxpfWinState* st = lxpf_find_state(window);
    return (st && st->is_transparent) ? 1 : 0;
#else
    (void)window; return 0;
#endif
}

int32_t lxpf_window_has_focus(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    LxpfWinState* st = lxpf_find_state(window);
    if (!st) return 0;
    return ((BOOL(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("isKeyWindow")) ? 1 : 0;
#else
    (void)window; return 0;
#endif
}

/* 打开/关闭原生标题栏拖动。沉浸式标题栏（NSFullSizeContentView）下，系统仍把内容区
 * 顶部当标题栏：若某个控件/浮层（如 Linc 的 FPS HUD）位于顶部热区，按下拖动会被系统
 * 同时当作拖窗口，即使应用自己已经接收并处理了鼠标事件。宿主自绘顶栏并自行调用
 * `lxpf_window_begin_drag` 时，可关闭原生标题栏拖动，让顶部所有拖拽只由宿主分派
 * （空白顶栏仍可用 `window_begin_drag` 拖动窗口；非 macOS 返回 -1）。 */
int32_t lxpf_window_set_movable(void* window, int32_t movable) {
#ifdef __APPLE__
    if (!window) return -1;
    ((void(*)(id, SEL, BOOL))objc_msgSend)((id)window, sel_registerName("setMovable:"), movable ? 1 : 0);
    ((void(*)(id, SEL, BOOL))objc_msgSend)((id)window, sel_registerName("setMovableByWindowBackground:"), 0);
    return 0;
#else
    lxpf_select_window(window);
    (void)movable;
    return -1;
#endif
}

int32_t lxpf_window_set_movable_current(int32_t movable) {
#ifdef __APPLE__
    if (!g_main_window) return -1;
    return lxpf_window_set_movable(g_main_window, movable);
#else
    (void)movable;
    return -1;
#endif
}

/* 普通最大化/还原：与 Winc 一样做平滑缩放过渡，但由 lxpf 在宿主事件循环里按
 * 约 60fps 逐帧插值窗口外框（目标为当前屏幕 visibleFrame，保留菜单栏/Dock，不进入
 * macOS 原生全屏 Space）。每一帧先改外框并投递 EVENT_RESIZE，宿主立即按该尺寸重排
 * 重绘，内容不会被拉伸。再次双击从当前帧位置反向动画。 */
#define LXPF_MAXIMIZE_ANIM_MS 300.0
#define LXPF_MAXIMIZE_FRAME_MS 12.0

static int32_t lxpf_rect_near(CGRect a, CGRect b) {
    return fabs(a.origin.x - b.origin.x) < 0.5 && fabs(a.origin.y - b.origin.y) < 0.5 &&
        fabs(a.size.width - b.size.width) < 0.5 && fabs(a.size.height - b.size.height) < 0.5;
}

static CGRect lxpf_screen_visible_frame(id window) {
    id scr = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("screen"));
    if (!scr) {
        Class screenClass = objc_getClass("NSScreen");
        scr = ((id(*)(Class, SEL))objc_msgSend)(screenClass, sel_registerName("mainScreen"));
    }
    if (!scr) {
        CGRect z;
        z.origin.x = 0.0; z.origin.y = 0.0; z.size.width = 0.0; z.size.height = 0.0;
        return z;
    }
    return lxpf_msg_rect(scr, sel_registerName("visibleFrame"));
}

/* 把已计算好的目标外框真正落到窗口并刷新显示。正常情况下由 lxpf_present_frame
 * 在提交新一帧内容的同一次 CoreAnimation 事务里调用，保证窗口尺寸与重排画面同时
 * 生效（不会先露出空白或旧内容）；只有宿主未 present 的异常路径才会在动画步进里兜底。 */
static void lxpf_apply_maximize_pending_frame_inner(LxpfWinState* st) {
    if (!st || !st->maximize_frame_pending || !st->window) return;
    CGRect fr;
    fr.origin.x = st->maximize_frame_x;
    fr.origin.y = st->maximize_frame_y;
    fr.size.width = st->maximize_frame_w_f;
    fr.size.height = st->maximize_frame_h_f;
    lxpf_layer_set_gravity(st->window, "resize");
    /* display:NO：不让 AppKit 再触发一次空 drawRect。注意 setFrame 仍可能把
     * layer.contents 清掉，所以调用方必须在 setFrame 之后、flush 之前再写新内容。 */
    ((void(*)(id, SEL, CGRect, BOOL))objc_msgSend)((id)st->window, sel_registerName("setFrame:display:"), fr, 0);
    lxpf_traffic_light_apply(st->window);
    lxpf_layer_set_gravity(st->window, "resize");
    st->maximize_frame_pending = 0;
    st->resize_pending = 0;
    if (st->maximize_frame_final) {
        st->maximize_frame_final = 0;
        st->maximize_animating = 0;
        /* 最后一帧动画按 1x 提交，再请求一次 EVENT_RESIZE 让宿主恢复真实 scale 重绘清晰画面。 */
        st->resize_pending = 1;
    }
}

static void lxpf_catransaction_flush(void) {
    Class txClass = objc_getClass("CATransaction");
    if (txClass) ((void(*)(Class, SEL))objc_msgSend)(txClass, sel_registerName("flush"));
}

/* 独立 CALayer 的 frame/contents 变化默认会走 0.25s 隐式动画（内容交叉淡入、
 * 位置/尺寸缓动），逐帧动画里会表现为旧画面拖影或整窗发空。所有 present 更新都
 * 放进关闭隐式动画的显式事务，结束立即 commit + flush。 */
static void lxpf_catransaction_begin_noanim(void) {
    Class txClass = objc_getClass("CATransaction");
    if (!txClass) return;
    ((void(*)(Class, SEL))objc_msgSend)(txClass, sel_registerName("begin"));
    ((void(*)(Class, SEL, BOOL))objc_msgSend)(txClass, sel_registerName("setDisableActions:"), 1);
}

static void lxpf_catransaction_end(void) {
    Class txClass = objc_getClass("CATransaction");
    if (txClass) ((void(*)(Class, SEL))objc_msgSend)(txClass, sel_registerName("commit"));
    lxpf_catransaction_flush();
}

static void lxpf_apply_maximize_pending_frame(LxpfWinState* st) {
    if (!st || !st->maximize_frame_pending || !st->window) return;
    lxpf_catransaction_begin_noanim();
    lxpf_apply_maximize_pending_frame_inner(st);
    lxpf_catransaction_end();
}

/* 推进最大化/还原动画一帧：到帧时间就算出下一帧外框并挂到 pending，返回 1 让宿主
 * 按新尺寸重排绘制；帧与窗口外框由 present 原子提交。out_wait_ms 输出距下一帧的毫秒数。 */
static int32_t lxpf_maximize_anim_step(void** out_window, int32_t* out_wait_ms) {
    if (out_wait_ms) *out_wait_ms = 0;
    double now = (double)lxpf_dbg_now_ms();
    int32_t i = 0;
    while (i < g_win_state_count) {
        LxpfWinState* st = &g_win_states[i];
        i++;
        if (!st->maximize_animating || !st->window) continue;
        if (st->maximize_frame_pending) {
            lxpf_apply_maximize_pending_frame(st);
            if (!st->maximize_animating) continue;
        }
        if (now < st->maximize_next_due_ms) {
            int32_t w = (int32_t)(st->maximize_next_due_ms - now + 0.999);
            if (w < 1) w = 1;
            if (out_wait_ms && (*out_wait_ms == 0 || w < *out_wait_ms)) *out_wait_ms = w;
            continue;
        }
        double t = (now - st->maximize_start_ms) / LXPF_MAXIMIZE_ANIM_MS;
        if (t < 0.0) t = 0.0;
        if (t > 1.0) t = 1.0;
        int32_t done = t >= 1.0 ? 1 : 0;
        double e = t * t * (3.0 - 2.0 * t);
        double x = st->maximize_to_x;
        double y = st->maximize_to_y;
        double w = st->maximize_to_w;
        double h = st->maximize_to_h;
        if (!done) {
            x = st->maximize_from_x + (st->maximize_to_x - st->maximize_from_x) * e;
            y = st->maximize_from_y + (st->maximize_to_y - st->maximize_from_y) * e;
            w = st->maximize_from_w + (st->maximize_to_w - st->maximize_from_w) * e;
            h = st->maximize_from_h + (st->maximize_to_h - st->maximize_from_h) * e;
        }
        int32_t cw = (int32_t)(w + 0.5);
        int32_t ch = (int32_t)(h + 0.5);
        if (w > 0.0 && h > 0.0) {
            CGRect cr = ((CGRect(*)(id, SEL, CGRect))objc_msgSend)(
                (id)st->window, sel_registerName("contentRectForFrameRect:"), (CGRect){ {x, y}, {w, h} });
            if (cr.size.width > 0.0) cw = (int32_t)(cr.size.width + 0.5);
            if (cr.size.height > 0.0) ch = (int32_t)(cr.size.height + 0.5);
        }
        st->maximize_frame_x = x;
        st->maximize_frame_y = y;
        st->maximize_frame_w_f = w;
        st->maximize_frame_h_f = h;
        st->maximize_frame_w = cw;
        st->maximize_frame_h = ch;
        st->maximize_frame_final = done;
        st->maximize_frame_pending = 1;
        st->maximize_next_due_ms = now + LXPF_MAXIMIZE_FRAME_MS;
        if (out_window) *out_window = st->window;
        return 1;
    }
    return 0;
}

int32_t lxpf_window_toggle_maximize(void* window) {
#ifdef __APPLE__
    if (!window) return -1;
    lxpf_select_window(window);
    LxpfWinState* st = lxpf_find_state(window);
    if (!st) return -1;
    if (st->fullscreen_transition) return -1;
    NSUInteger mask = ((NSUInteger(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("styleMask"));
    if (mask & (1UL << 14)) return -1; /* NSWindowStyleMaskFullScreen：让系统全屏自己处理 */
    CGRect vf = lxpf_screen_visible_frame(window);
    if (vf.size.width <= 0.0 || vf.size.height <= 0.0) return -1;
    CGRect cur = lxpf_msg_rect((id)window, sel_registerName("frame"));
    int32_t going_max = 1;
    if (st->maximize_animating) {
        going_max = st->maximize_going_max ? 0 : 1;
        st->maximize_frame_pending = 0;
        st->maximize_frame_final = 0;
    } else {
        int32_t at_max = st->maximize_saved && lxpf_rect_near(cur, vf);
        going_max = at_max ? 0 : 1;
        if (going_max) {
            st->maximize_saved_x = cur.origin.x;
            st->maximize_saved_y = cur.origin.y;
            st->maximize_saved_w = cur.size.width;
            st->maximize_saved_h = cur.size.height;
            st->maximize_saved = 1;
        }
    }
    CGRect target = vf;
    if (!going_max) {
        if (st->maximize_saved) {
            target.origin.x = st->maximize_saved_x;
            target.origin.y = st->maximize_saved_y;
            target.size.width = st->maximize_saved_w;
            target.size.height = st->maximize_saved_h;
        } else {
            target = cur;
        }
    }
    if (!st->maximize_animating && lxpf_rect_near(cur, target)) return 0;
    double now = (double)lxpf_dbg_now_ms();
    st->maximize_from_x = cur.origin.x;
    st->maximize_from_y = cur.origin.y;
    st->maximize_from_w = cur.size.width;
    st->maximize_from_h = cur.size.height;
    st->maximize_to_x = target.origin.x;
    st->maximize_to_y = target.origin.y;
    st->maximize_to_w = target.size.width;
    st->maximize_to_h = target.size.height;
    st->maximize_going_max = going_max;
    st->maximize_animating = 1;
    st->maximize_start_ms = now;
    st->maximize_next_due_ms = now + LXPF_MAXIMIZE_FRAME_MS;
    return 0;
#else
    lxpf_select_window(window);
    return -1;
#endif
}

int32_t lxpf_window_toggle_maximize_current(void) {
#ifdef __APPLE__
    if (!g_main_window) return -1;
    return lxpf_window_toggle_maximize(g_main_window);
#else
    return -1;
#endif
}

/* 当前主窗口是否正在最大化/还原过渡动画中（1=是，0=否）。宿主可据此临时降低
 * 绘制像素密度，保证逐帧重排仍能跟上动画节奏。 */
int32_t lxpf_window_maximize_animating_current(void) {
#ifdef __APPLE__
    if (!g_main_window) return 0;
    LxpfWinState* st = lxpf_find_state(g_main_window);
    return st && st->maximize_animating ? 1 : 0;
#else
    return 0;
#endif
}

/* 设置原生鼠标指针样式：0=默认箭头，1=手形，2=文本工字，3=左右双向箭头，
 * 4=上下双向箭头（与 `packages/lxpf/window.lx` 的 CURSOR_* 常量一致）。 */
int32_t lxpf_window_set_cursor(void* window, int32_t cursor) {
#ifdef __APPLE__
    void* win = window;
    int32_t kind = cursor;
    if (!win) return -1;
    const char* sel_name = "arrowCursor";
    switch (kind) {
        case 1: sel_name = "pointingHandCursor"; break;
        case 2: sel_name = "IBeamCursor"; break;
        case 3: sel_name = "resizeLeftRightCursor"; break;
        case 4: sel_name = "resizeUpDownCursor"; break;
        default: break;
    }
    Class cursor_class = objc_getClass("NSCursor");
    if (!cursor_class) return -1;
    id cur = ((id(*)(Class, SEL))objc_msgSend)(cursor_class, sel_registerName(sel_name));
    if (!cur) return -1;
    ((void(*)(id, SEL))objc_msgSend)(cur, sel_registerName("set"));
    return 0;
#else
    lxpf_select_window(window);
    (void)cursor;
    return -1;
#endif
}

int32_t lxpf_window_set_cursor_current(int32_t cursor) {
#ifdef __APPLE__
    if (!g_main_window) return -1;
    return lxpf_window_set_cursor(g_main_window, cursor);
#else
    (void)cursor;
    return -1;
#endif
}

/* 让 AppKit 用最近一次鼠标按下事件启动原生窗口拖动（用于自绘的沉浸式顶栏空白处）。
 * 必须在处理 EVENT_MOUSE 的 MOUSE_DOWN 期间调用；非 macOS 或没有按下事件返回 -1。 */
int32_t lxpf_window_begin_drag(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!window || !g_last_event) return -1;
    LxpfWinState* st = lxpf_find_state(window);
    if (st && st->maximize_animating) return -1;
    ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_registerName("performWindowDragWithEvent:"), g_last_event);
    return 0;
#else
    lxpf_select_window(window);
    return -1;
#endif
}

/* 设置 macOS 交通灯（关闭/最小化/全屏按钮）位置：x/y 为关闭按钮外框左上角在内容区
 * 坐标（原点左上，y 向下，逻辑点），spacing 为相邻按钮中心水平距（<=0 回退 20）。
 * 布局会被记住：窗口尺寸变化、退出全屏、再次激活与缩放会话后由 lxpf 自动重新应用。
 * 返回 0 成功，-1 失败（空窗口或非 macOS）。 */
int32_t lxpf_window_set_traffic_lights(void* window, float x, float y, float spacing) {
#ifdef __APPLE__
    if (!window) return -1;
    if (!(spacing > 0.0f)) spacing = 20.0f;
    g_traffic_window = window;
    g_traffic_custom = 1;
    g_traffic_x = (double)x;
    g_traffic_y = (double)y;
    g_traffic_spacing = (double)spacing;
    lxpf_traffic_light_apply(window);
    return 0;
#else
    lxpf_select_window(window); (void)x; (void)y; (void)spacing;
    return -1;
#endif
}

/* 对当前主窗口应用交通灯布局（lxpf 单主窗口；lxui 纯 UI applier 不持有窗口句柄时用）。
 * 返回 0 成功，-1 无主窗口或非 macOS。 */
int32_t lxpf_window_set_traffic_lights_current(float x, float y, float spacing) {
#ifdef __APPLE__
    if (!g_main_window) return -1;
    return lxpf_window_set_traffic_lights(g_main_window, x, y, spacing);
#else
    (void)x; (void)y; (void)spacing;
    return -1;
#endif
}

int32_t lxpf_app_set_icon(const char* path, int64_t path_len) {
#ifdef __APPLE__
    if (!path || path_len <= 0) return -1;
    Class imgClass = objc_getClass("NSImage");
    id img = ((id(*)(Class, SEL))objc_msgSend)(imgClass, sel_registerName("alloc"));
    img = ((id(*)(id, SEL, id))objc_msgSend)(
        img, sel_registerName("initWithContentsOfFile:"), lxpf_nsstring_len(path, path_len));
    if (!img) return -1;
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    if (!app) return -1;
    ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("setApplicationIconImage:"), img);
    return 0;
#else
    (void)path;
    (void)path_len;
    return -1;
#endif
}

int32_t lxpf_window_destroy(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    lxpf_select_window(window);
    LxpfWinState* st = lxpf_find_state(window);
    int32_t was_main = (st && st->is_main) ? 1 : 0;
    if (g_traffic_window == window) {
        g_traffic_window = NULL;
        g_traffic_custom = 0;
    }
    if (g_resize_window == window) {
        g_resize_edge = 0;
        g_resize_window = NULL;
    }
    lxpf_release_state(window);
    if (was_main || g_win_state_count == 0) {
        if (g_last_event) {
            ((void(*)(id, SEL))objc_msgSend)((id)g_last_event, sel_registerName("release"));
            g_last_event = NULL;
        }
        if (g_window_delegate) {
            ((void(*)(id, SEL))objc_msgSend)((id)g_window_delegate, sel_registerName("release"));
            g_window_delegate = NULL;
        }
        if (g_deferred_event) {
            ((void(*)(id, SEL))objc_msgSend)((id)g_deferred_event, sel_registerName("release"));
            g_deferred_event = NULL;
        }
    }
    ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_registerName("orderOut:"), NULL);
    ((void(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("release"));
    if (was_main) {
        g_main_window = NULL;
        g_menu_action = 0;
    }
    return 0;
#else
    (void)window;
    return -1;
#endif
}

#ifdef __APPLE__
/* 读取 NSWindow contentView 的 bounds 尺寸（窗口 resize 后实时生效）。 */
static int32_t lxpf_content_dim(void* window, int want_width) {
    if (!window) return 0;
    SEL sel_contentView = sel_registerName("contentView");
    id cv = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_contentView);
    if (!cv) return 0;
    SEL sel_bounds = sel_registerName("bounds");
    CGRect b = lxpf_msg_rect(cv, sel_bounds);
    if (want_width) return (int32_t)b.size.width;
    return (int32_t)b.size.height;
}
#endif

int32_t lxpf_window_width(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    LxpfWinState* pst = lxpf_find_state(window);
    if (pst && pst->maximize_frame_pending && pst->maximize_frame_w > 0) return pst->maximize_frame_w;
    int32_t w = lxpf_content_dim(window, 1);
    if (w > 0) g_window_w = w;
    return w > 0 ? w : g_window_w;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_window_resize_dragging(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    return g_resize_edge != 0 ? 1 : 0;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_window_height(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    LxpfWinState* pst = lxpf_find_state(window);
    if (pst && pst->maximize_frame_pending && pst->maximize_frame_h > 0) return pst->maximize_frame_h;
    int32_t h = lxpf_content_dim(window, 0);
    if (h > 0) g_window_h = h;
    return h > 0 ? h : g_window_h;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_window_set_position(void* window, int32_t x, int32_t y) {
#ifdef __APPLE__
    if (!window) return -1;
    lxpf_set_window_position_raw((id)window, (double)x, (double)y);
    return 0;
#else
    lxpf_select_window(window); (void)x; (void)y;
    return -1;
#endif
}

int32_t lxpf_window_x(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    CGRect fr = lxpf_msg_rect((id)window, sel_registerName("frame"));
    return lxpf_round_i32(fr.origin.x);
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_window_y(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    double screen_h = lxpf_primary_screen_height();
    CGRect fr = lxpf_msg_rect((id)window, sel_registerName("frame"));
    return lxpf_round_i32(screen_h - (fr.origin.y + fr.size.height));
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_window_center(void* window) {
#ifdef __APPLE__
    if (!window) return -1;
    lxpf_center_window((id)window);
    return 0;
#else
    lxpf_select_window(window);
    return -1;
#endif
}

/* 查询窗口是否处于前台并获得键盘焦点：macOS 需 NSApp isActive 且 window isKeyWindow。
 * 用于宿主在应用失活/窗口失焦时隐藏插入符；空窗口或非 macOS 返回 0，其他平台无激活态概念返回 1。 */
int32_t lxpf_window_is_active(void* window) {
#ifdef __APPLE__
    if (!window) return 0;
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    if (!app) return 0;
    BOOL app_active = ((BOOL(*)(id, SEL))objc_msgSend)(app, sel_registerName("isActive"));
    BOOL key = ((BOOL(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("isKeyWindow"));
    return (app_active && key) ? 1 : 0;
#else
    return window ? 1 : 0;
#endif
}

float lxpf_window_scale(void* window) {
#ifdef __APPLE__
    if (!window) return 1.0f;
    SEL sel_scale = sel_registerName("backingScaleFactor");
    double scale = ((double(*)(id, SEL))objc_msgSend)((id)window, sel_scale);
    if (scale <= 0.0) return 1.0f;
    if (scale > 8.0) scale = 8.0;
    return (float)scale;
#else
    lxpf_select_window(window);
    return 1.0f;
#endif
}

/* ========== 事件 ========== */

/* 标题栏/边框/交通灯等窗口 chrome 事件交给 AppKit 处理（按钮、拖动、缩放）；内容区事件留给宿主。 */
#ifdef __APPLE__
static int lxpf_event_is_mouse_button(unsigned long type) {
    return type == NSLeftMouseDown || type == NSLeftMouseUp ||
           type == NSRightMouseDown || type == NSRightMouseUp ||
           type == NSOtherMouseDown || type == NSOtherMouseUp ||
           type == NSLeftMouseDragged || type == NSRightMouseDragged ||
           type == NSOtherMouseDragged;
}

/* 内容帧承载子层：AppKit 的 NSView backing layer 在窗口改尺寸时会清空
 * layer.contents（AppKit 认为该层由视图自己绘制），导致最大化/缩放动画每一帧都
 * 只剩背景色。把整窗位图放在内容视图 layer 下的独立 CALayer 里，AppKit 不会碰它；
 * 区域叠加层仍加在它上方。 */
static id lxpf_frame_sublayer(id parent) {
    if (!parent) return NULL;
    Class strClass = objc_getClass("NSString");
    if (!strClass) return NULL;
    id want = ((id(*)(Class, SEL, const char*))objc_msgSend)(
        strClass, sel_registerName("stringWithUTF8String:"), "lxpf_frame");
    id subs = ((id(*)(id, SEL))objc_msgSend)(parent, sel_registerName("sublayers"));
    if (subs) {
        NSUInteger n = ((NSUInteger(*)(id, SEL))objc_msgSend)(subs, sel_registerName("count"));
        NSUInteger i = 0;
        while (i < n) {
            id sub = ((id(*)(id, SEL, NSUInteger))objc_msgSend)(
                subs, sel_registerName("objectAtIndex:"), i);
            id nm = ((id(*)(id, SEL))objc_msgSend)(sub, sel_registerName("name"));
            if (nm && ((BOOL(*)(id, SEL, id))objc_msgSend)(nm, sel_registerName("isEqualToString:"), want)) {
                return sub;
            }
            i++;
        }
    }
    Class layerClass = objc_getClass("CALayer");
    if (!layerClass) return NULL;
    id alloced = ((id(*)(id, SEL))objc_msgSend)((id)layerClass, sel_registerName("alloc"));
    id sub = ((id(*)(id, SEL))objc_msgSend)(alloced, sel_registerName("init"));
    if (!sub) return NULL;
    ((void(*)(id, SEL, id))objc_msgSend)(sub, sel_registerName("setName:"), want);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(sub, sel_registerName("setMasksToBounds:"), 0);
    ((void(*)(id, SEL, id, unsigned int))objc_msgSend)(parent, sel_registerName("insertSublayer:atIndex:"), sub, (unsigned int)0);
    ((void(*)(id, SEL))objc_msgSend)(sub, sel_registerName("release"));
    return sub;
}

/* 置顶承载子层到父层完整 bounds，与整窗位图尺寸对齐。 */
static void lxpf_frame_sublayer_fit(id parent, id frameLayer) {
    if (!parent || !frameLayer) return;
    CGRect b = lxpf_msg_rect(parent, sel_registerName("bounds"));
    ((void(*)(id, SEL, CGRect))objc_msgSend)(frameLayer, sel_registerName("setFrame:"), b);
}

/* 设置内容视图 layer 的 contentsGravity（"resize" 拉伸 / "topLeft" 不缩放）。 */
static void lxpf_layer_set_gravity(void* window, const char* name) {
    if (!window) return;
    id contentView = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("contentView"));
    if (!contentView) return;
    ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_registerName("setWantsLayer:"), 1);
    id layer = ((id(*)(id, SEL))objc_msgSend)(contentView, sel_registerName("layer"));
    if (!layer) return;
    Class strClass = objc_getClass("NSString");
    id gravity = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_registerName("stringWithUTF8String:"), name);
    ((void(*)(id, SEL, id))objc_msgSend)(layer, sel_registerName("setContentsGravity:"), gravity);
}

/* 用 AppKit 自己的缩放热区矩形判定方向：NSWindow 的 _getEdgeResizingRects: 返回
 * 8 个窗口坐标矩形（四边 + 四角，含窗口外约 4pt 外扩），与光标变成缩放箭头的
 * 区域完全一致；角矩形 16x16（右下 19x19），避免光标显示斜箭头却只判到单边。
 * 返回 -1 表示该 NSWindow 不提供此方法，由调用方退回几何判定。 */
static int32_t lxpf_resize_edge_from_appkit(void* window, NSPoint p, CGRect fr) {
    SEL sel = sel_registerName("_getEdgeResizingRects:");
    if (!((BOOL(*)(id, SEL, SEL))objc_msgSend)((id)window, sel_registerName("respondsToSelector:"), sel)) return -1;
    CGRect rects[8];
    memset(rects, 0, sizeof(rects));
    ((void(*)(id, SEL, CGRect*))objc_msgSend)((id)window, sel, rects);
    int any = 0;
    for (int i = 0; i < 8; i++) {
        CGRect r = rects[i];
        if (r.size.width <= 0 || r.size.height <= 0) continue;
        any = 1;
        if (p.x < r.origin.x || p.x > r.origin.x + r.size.width ||
            p.y < r.origin.y || p.y > r.origin.y + r.size.height) continue;
        int32_t edge = 0;
        if (r.origin.x + r.size.width >= fr.size.width - 0.5) edge |= LXPF_RESIZE_RIGHT;
        if (r.origin.x <= 0.5) edge |= LXPF_RESIZE_LEFT;
        if (r.origin.y + r.size.height >= fr.size.height - 0.5) edge |= LXPF_RESIZE_TOP;
        if (r.origin.y <= 0.5) edge |= LXPF_RESIZE_BOTTOM;
        if (edge) return edge;
    }
    return any ? 0 : -1;
}

/* 判定窗口边缘缩放热区（优先用 AppKit 热区矩形，回退 4pt 边 / 16pt 角 + 外扩容差）。 */
static int32_t lxpf_resize_edge_at(void* window, NSPoint p) {
    if (!window) return 0;
    NSUInteger mask = ((NSUInteger(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("styleMask"));
    if (!(mask & NSResizableWindowMask)) return 0;
    CGRect fr = lxpf_msg_rect((id)window, sel_registerName("frame"));
    int32_t appkit = lxpf_resize_edge_from_appkit(window, p, fr);
    if (appkit >= 0) return appkit;
    if (p.x < -LXPF_RESIZE_OUTER || p.y < -LXPF_RESIZE_OUTER ||
        p.x > fr.size.width + LXPF_RESIZE_OUTER || p.y > fr.size.height + LXPF_RESIZE_OUTER) return 0;
    int left = p.x < LXPF_RESIZE_CORNER, right = p.x > fr.size.width - LXPF_RESIZE_CORNER;
    int bottom = p.y < LXPF_RESIZE_CORNER, top = p.y > fr.size.height - LXPF_RESIZE_CORNER;
    if ((left || right) && (top || bottom)) {
        int32_t edge = 0;
        edge |= (p.x < fr.size.width / 2) ? LXPF_RESIZE_LEFT : LXPF_RESIZE_RIGHT;
        edge |= (p.y < fr.size.height / 2) ? LXPF_RESIZE_BOTTOM : LXPF_RESIZE_TOP;
        return edge;
    }
    int32_t edge = 0;
    if (p.x < LXPF_RESIZE_BORDER) edge |= LXPF_RESIZE_LEFT;
    else if (p.x > fr.size.width - LXPF_RESIZE_BORDER) edge |= LXPF_RESIZE_RIGHT;
    if (p.y < LXPF_RESIZE_BORDER) edge |= LXPF_RESIZE_BOTTOM;
    else if (p.y > fr.size.height - LXPF_RESIZE_BORDER) edge |= LXPF_RESIZE_TOP;
    return edge;
}

/* 按事件里的鼠标位置更新窗口 frame；返回 1 表示 frame 有变化。 */
static int32_t lxpf_resize_apply(void* window, id event) {
    lxpf_select_window(window);
    if (!window || !event || g_resize_edge == 0) return 0;
    NSPoint p = ((NSPoint(*)(id, SEL))objc_msgSend)(event, sel_registerName("locationInWindow"));
    CGRect now = lxpf_msg_rect((id)window, sel_registerName("frame"));
    NSPoint cur;
    cur.x = now.origin.x + p.x;
    cur.y = now.origin.y + p.y;
    double dx = cur.x - g_resize_start_mouse.x;
    double dy = cur.y - g_resize_start_mouse.y;
    CGRect start = g_resize_start_frame;
    CGRect fr = start;
    if (g_resize_edge & LXPF_RESIZE_RIGHT) fr.size.width += dx;
    if (g_resize_edge & LXPF_RESIZE_LEFT) { fr.origin.x += dx; fr.size.width -= dx; }
    if (g_resize_edge & LXPF_RESIZE_TOP) fr.size.height += dy;
    if (g_resize_edge & LXPF_RESIZE_BOTTOM) { fr.origin.y += dy; fr.size.height -= dy; }
    double min_w = 120.0, min_h = 100.0;
    CGSize min_size = ((CGSize(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("minSize"));
    if (min_size.width > min_w) min_w = min_size.width;
    if (min_size.height > min_h) min_h = min_size.height;
    if (fr.size.width < min_w) {
        if (g_resize_edge & LXPF_RESIZE_LEFT) fr.origin.x = start.origin.x + start.size.width - min_w;
        fr.size.width = min_w;
    }
    if (fr.size.height < min_h) {
        if (g_resize_edge & LXPF_RESIZE_BOTTOM) fr.origin.y = start.origin.y + start.size.height - min_h;
        fr.size.height = min_h;
    }
    LxpfWinState* st = lxpf_find_state(window);
    /* 目标外框不在这里直接 setFrame：拖动每一帧都先改窗口外框、再等宿主下一轮
     * 重绘会出现「旧位图/空白窗口 + 新窗口尺寸」的中间帧（手动拖动时文字闪烁，
     * 甚至拖完永久空白）。把目标外框挂成 pending，由宿主按该尺寸重排后，在
     * lxpf_present_frame 的同一次 CoreAnimation 事务里 setFrame:display:NO +
     * 写入新位图 + flush，与最大化动画一致（对齐 Winc 缩放时窗口尺寸与重绘同
     * 事务提交的做法）。 */
    if (st) {
        if (st->maximize_frame_pending) {
            if (fr.origin.x == st->maximize_frame_x && fr.origin.y == st->maximize_frame_y &&
                fr.size.width == st->maximize_frame_w_f && fr.size.height == st->maximize_frame_h_f) {
                return 0;
            }
        } else {
            CGRect now2 = lxpf_msg_rect((id)window, sel_registerName("frame"));
            if (fr.origin.x == now2.origin.x && fr.origin.y == now2.origin.y &&
                fr.size.width == now2.size.width && fr.size.height == now2.size.height) {
                return 0;
            }
        }
        int32_t cw = (int32_t)(fr.size.width + 0.5);
        int32_t ch = (int32_t)(fr.size.height + 0.5);
        CGRect cr = ((CGRect(*)(id, SEL, CGRect))objc_msgSend)(
            (id)window, sel_registerName("contentRectForFrameRect:"), fr);
        if (cr.size.width > 0.0) cw = (int32_t)(cr.size.width + 0.5);
        if (cr.size.height > 0.0) ch = (int32_t)(cr.size.height + 0.5);
        st->maximize_frame_x = fr.origin.x;
        st->maximize_frame_y = fr.origin.y;
        st->maximize_frame_w_f = fr.size.width;
        st->maximize_frame_h_f = fr.size.height;
        st->maximize_frame_w = cw;
        st->maximize_frame_h = ch;
        st->maximize_frame_final = 0;
        st->maximize_frame_pending = 1;
        g_resize_pending = 1;
        return 1;
    }
    /* 无注册状态（理论上不会出现）：退回旧的直接 setFrame+重绘路径。 */
    lxpf_layer_set_gravity(window, "topLeft");
    ((void(*)(id, SEL, CGRect, BOOL))objc_msgSend)((id)window, sel_registerName("setFrame:display:"), fr, 0);
    lxpf_traffic_light_apply(window);
    g_resize_pending = 1;
    return 1;
}

/* 缩放会话事件处理：1=已处理（应报 EVENT_RESIZE），0=忽略，-1=会话异常结束需按普通事件处理。
 * 除 -1 外本函数负责释放传入的 event 及合并过程中取出的排队事件。 */
static int32_t lxpf_resize_step(void* window, id event) {
    if (!event) return 0;
    SEL sel_release = sel_registerName("release");
    if (!g_resize_window) {
        ((void(*)(id, SEL))objc_msgSend)(event, sel_release);
        return 0;
    }
    SEL sel_type = sel_registerName("type");
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(event, sel_type);
    if (type != NSLeftMouseDragged && type != NSLeftMouseUp) {
        if (type == NSLeftMouseDown || type == NSRightMouseDown) {
            g_resize_edge = 0;
            g_resize_window = NULL;
            return -1;
        }
        ((void(*)(id, SEL))objc_msgSend)(event, sel_release);
        return 0;
    }
    /* 合并队列里连续到达的拖动事件，只按最新位置重绘一帧，慢帧时也不滞后。 */
    if (type == NSLeftMouseDragged) {
        Class appClass = objc_getClass("NSApplication");
        id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
        Class dateClass = objc_getClass("NSDate");
        id past = ((id(*)(Class, SEL))objc_msgSend)(dateClass, sel_registerName("distantPast"));
        Class strClass = objc_getClass("NSString");
        id mode = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_registerName("stringWithUTF8String:"), "kCFRunLoopDefaultMode");
        SEL sel_next = sel_registerName("nextEventMatchingMask:untilDate:inMode:dequeue:");
        SEL sel_post = sel_registerName("postEvent:atStart:");
        for (;;) {
            id next = ((id(*)(id, SEL, NSUInteger, id, id, BOOL))objc_msgSend)(app, sel_next, NSAnyEventMask, past, mode, 1);
            if (!next) break;
            unsigned long nt = ((unsigned long(*)(id, SEL))objc_msgSend)(next, sel_type);
            if (nt == NSLeftMouseDragged) {
                ((void(*)(id, SEL))objc_msgSend)(event, sel_release);
                event = next;
                continue;
            }
            if (nt == NSLeftMouseUp) {
                ((void(*)(id, SEL))objc_msgSend)(event, sel_release);
                event = next;
                type = NSLeftMouseUp;
                break;
            }
            /* 其它事件放回队首，留给后续正常处理。 */
            ((void(*)(id, SEL, id, BOOL))objc_msgSend)(app, sel_post, next, 1);
            ((void(*)(id, SEL))objc_msgSend)(next, sel_release);
            break;
        }
    }
    int32_t changed = lxpf_resize_apply(window, event);
    ((void(*)(id, SEL))objc_msgSend)(event, sel_release);
    if (type == NSLeftMouseUp) {
        g_resize_edge = 0;
        g_resize_window = NULL;
    }
    return changed ? 1 : 0;
}

static int lxpf_route_window_chrome_event(void* window, id event, unsigned long type) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!window || !event || !g_content_view) return 0;
    if (!lxpf_event_is_mouse_button(type)) return 0;
    SEL sel_winNum = sel_registerName("windowNumber");
    NSInteger ev_win = ((NSInteger(*)(id, SEL))objc_msgSend)(event, sel_winNum);
    NSInteger our_win = ((NSInteger(*)(id, SEL))objc_msgSend)((id)window, sel_winNum);
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    if (ev_win != our_win) {
        /* 原生全屏时交通灯位于独立的 NSToolbarFullScreenContentView / NSNextStepFrame
         * 覆盖窗口（windowNumber 与主窗口不同）；这类鼠标事件若被当成内容区事件吞掉，
         * 全屏下绿/黄/红按钮就会全部无响应，因此统一交回 AppKit 处理。 */
        ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("sendEvent:"), event);
        return 1;
    }
    NSPoint p = ((NSPoint(*)(id, SEL))objc_msgSend)(event, sel_registerName("locationInWindow"));
    /* 用 NSThemeFrame 的 hitTest 判定是否落在内容视图上，而不是只看内容视图 frame：
     * 窗口左右/下边缘约 4pt 的缩放热区仍位于内容视图 frame 内，但 hitTest 返回
     * NSThemeFrame（光标会显示缩放箭头）。按 frame 判定会把缩放按下事件吞成内容区
     * 事件，表现为「有缩放光标却拖不动窗口」。 */
    id themeFrame = ((id(*)(id, SEL))objc_msgSend)((id)g_content_view, sel_registerName("superview"));
    BOOL inside = 0;
    if (themeFrame) {
        NSPoint tp = ((NSPoint(*)(id, SEL, NSPoint, id))objc_msgSend)(
            themeFrame, sel_registerName("convertPoint:fromView:"), p, NULL);
        id hit = ((id(*)(id, SEL, NSPoint))objc_msgSend)(themeFrame, sel_registerName("hitTest:"), tp);
        if (hit == (id)g_content_view) {
            inside = 1;
        } else if (hit) {
            inside = ((BOOL(*)(id, SEL, id))objc_msgSend)(
                hit, sel_registerName("isDescendantOf:"), (id)g_content_view);
        }
    } else {
        CGRect f = lxpf_msg_rect((id)g_content_view, sel_registerName("frame"));
        inside = p.x >= f.origin.x && p.y >= f.origin.y &&
                 p.x < f.origin.x + f.size.width && p.y < f.origin.y + f.size.height;
    }
    if (type == NSLeftMouseDown) {
        g_content_left_dragging = 0;
    }
    if (inside) {
        if (type == NSLeftMouseDown) {
            BOOL is_key = ((BOOL(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("isKeyWindow"));
            if (!is_key && !(g_cur && g_cur->focus_policy == 1)) {
                lxpf_activate_app(app);
                ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_registerName("makeKeyAndOrderFront:"), app);
            }
            g_content_left_dragging = 1;
        } else if (type == NSLeftMouseUp) {
            g_content_left_dragging = 0;
        }
        return 0;
    }
    /* 左键在内容区内按下后，AppKit 会把后续 mouseDragged/mouseUp 继续发给本窗口；
     * 一旦指针移出内容区，hitTest 判定为 outside。原生拖拽捕获语义要求这些事件
     * 仍交给已按下的内容区处理，否则拖滚动条/选区/滑块出窗就突然卡住。 */
    if (g_content_left_dragging && (type == NSLeftMouseDragged || type == NSLeftMouseUp)) {
        if (type == NSLeftMouseUp) g_content_left_dragging = 0;
        return 0;
    }
    if (type == NSLeftMouseDown) {
        int32_t edge = lxpf_resize_edge_at(window, p);
        if (edge != 0) {
            BOOL is_key = ((BOOL(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("isKeyWindow"));
            if (!is_key && !(g_cur && g_cur->focus_policy == 1)) {
                lxpf_activate_app(app);
                ((void(*)(id, SEL, id))objc_msgSend)((id)window, sel_registerName("makeKeyAndOrderFront:"), app);
            }
            g_resize_edge = edge;
            g_resize_window = window;
            g_resize_start_frame = lxpf_msg_rect((id)window, sel_registerName("frame"));
            g_resize_start_mouse.x = g_resize_start_frame.origin.x + p.x;
            g_resize_start_mouse.y = g_resize_start_frame.origin.y + p.y;
            return 1;
        }
    }
    ((void(*)(id, SEL, id))objc_msgSend)(app, sel_registerName("sendEvent:"), event);
    return 1;
#else
    lxpf_select_window(window); (void)event; (void)type;
    return 0;
#endif
}

/* 默认退出快捷键 Cmd+Q：事件循环自己 dequeue 键盘事件，不经过 NSApp 的菜单快捷键
 * 分发，所以在这里直接识别并转成 EVENT_QUIT（有/无原生菜单都能退出）。
 * 仅匹配无 Shift/Ctrl/Alt 的 Cmd+Q；NSEventModifierFlagCommand=1<<20，
 * Shift=1<<17、Control=1<<18、Option=1<<19，Q 的 keyCode 为 12。 */
static int lxpf_event_is_cmd_q(id event) {
    if (!event) return 0;
    unsigned long flags = ((unsigned long(*)(id, SEL))objc_msgSend)(
        event, sel_registerName("modifierFlags"));
    if (!(flags & (1UL << 20))) return 0;
    if (flags & ((1UL << 17) | (1UL << 18) | (1UL << 19))) return 0;
    unsigned short keyCode = ((unsigned short(*)(id, SEL))objc_msgSend)(
        event, sel_registerName("keyCode"));
    return keyCode == 12;
}
#endif /* __APPLE__ */

#ifdef __APPLE__
/* 合并队列里连续到达的拖动/移动事件，只保留最新位置。
 * 高刷鼠标拖动时若逐条处理并各自重绘一帧（慢帧可达几十到上百毫秒），
 * 旧事件会在队列里越积越多，表现为滚动条/选区拖拽明显滞后于指针。
 * 这里只合并同类运动事件，其它事件（如 mouseUp、按键）放回队首保持顺序。 */
static id lxpf_coalesce_motion_event(id event, unsigned long type) {
    if (type != NSLeftMouseDragged && type != NSRightMouseDragged &&
        type != NSOtherMouseDragged && type != NSMouseMoved) {
        return event;
    }
    Class appClass = objc_getClass("NSApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
    Class dateClass = objc_getClass("NSDate");
    id past = ((id(*)(Class, SEL))objc_msgSend)(dateClass, sel_registerName("distantPast"));
    Class strClass = objc_getClass("NSString");
    id mode = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_registerName("stringWithUTF8String:"), "kCFRunLoopDefaultMode");
    SEL sel_next = sel_registerName("nextEventMatchingMask:untilDate:inMode:dequeue:");
    SEL sel_post = sel_registerName("postEvent:atStart:");
    SEL sel_type = sel_registerName("type");
    SEL sel_release = sel_registerName("release");
    for (;;) {
        id next = ((id(*)(id, SEL, NSUInteger, id, id, BOOL))objc_msgSend)(app, sel_next, NSAnyEventMask, past, mode, 1);
        if (!next) break;
        unsigned long nt = ((unsigned long(*)(id, SEL))objc_msgSend)(next, sel_type);
        id ev_win = ((id(*)(id, SEL))objc_msgSend)(event, sel_registerName("window"));
        id nx_win = ((id(*)(id, SEL))objc_msgSend)(next, sel_registerName("window"));
        if (nt == type && ev_win == nx_win) {
            ((void(*)(id, SEL))objc_msgSend)(event, sel_release);
            event = next;
            continue;
        }
        ((void(*)(id, SEL, id, BOOL))objc_msgSend)(app, sel_post, next, 1);
        ((void(*)(id, SEL))objc_msgSend)(next, sel_release);
        break;
    }
    return event;
}
#endif

#define PLATFORM_EVENT_WINDOW_CLOSE 10

#ifdef __APPLE__
/* 扫描所有窗口的待处理状态事件（关闭/resize/IME/菜单）；返回 -1 表示无。 */
static int32_t lxpf_take_pending_event(void** out_window) {
    int32_t i = 0;
    while (i < g_win_state_count) {
        LxpfWinState* st = &g_win_states[i];
        g_cur = st;
        if (st->window_closed) {
            st->window_closed = 0;
            if (out_window) *out_window = st->window;
            if (st->is_main) return PLATFORM_EVENT_QUIT;
            return PLATFORM_EVENT_WINDOW_CLOSE;
        }
        if (st->is_main && g_menu_action != 0) {
            if (out_window) *out_window = st->window;
            return PLATFORM_EVENT_MENU;
        }
        if (st->resize_pending) {
            st->resize_pending = 0;
            if (out_window) *out_window = st->window;
            return PLATFORM_EVENT_RESIZE;
        }
        if (st->ime_changed && !st->ime_in_interpret) {
            st->ime_changed = 0;
            if (out_window) *out_window = st->window;
            return PLATFORM_EVENT_IME;
        }
        i++;
    }
    return -1;
}

static id lxpf_take_deferred_event(void** out_window) {
    int32_t i = 0;
    while (i < g_win_state_count) {
        LxpfWinState* st = &g_win_states[i];
        if (st->deferred_event) {
            id ev = (id)st->deferred_event;
            st->deferred_event = NULL;
            if (out_window) *out_window = st->window;
            g_cur = st;
            return ev;
        }
        i++;
    }
    return NULL;
}

static void lxpf_defer_event_for(void* window, id event) {
    if (!event) return;
    LxpfWinState* st = lxpf_find_state(window);
    if (!st) return;
    id copied = ((id(*)(id, SEL))objc_msgSend)(event, sel_registerName("retain"));
    if (st->deferred_event) {
        ((void(*)(id, SEL))objc_msgSend)((id)st->deferred_event, sel_registerName("release"));
    }
    st->deferred_event = copied;
}

static void* lxpf_owner_for_event(id event) {
    if (!event) return g_main_window;
    void* w = (void*)((id(*)(id, SEL))objc_msgSend)(event, sel_registerName("window"));
    if (w && lxpf_find_state(w)) return w;
    return g_main_window;
}
#endif

int32_t lxpf_wait_event_any(int32_t timeout_ms) {
#ifdef __APPLE__
    void* owner = NULL;
    int32_t pending = lxpf_take_pending_event(&owner);
    if (pending >= 0) {
        g_event_window = owner;
        return pending;
    }
    /* 最大化/还原逐帧动画：到帧时间就更新外框并立即让宿主按新尺寸重绘，
     * 未到帧时间则把等待超时夹到下一帧，保证约 60fps 推进。 */
    void* anim_owner = NULL;
    int32_t anim_wait = 0;
    if (lxpf_maximize_anim_step(&anim_owner, &anim_wait)) {
        g_event_window = anim_owner;
        return PLATFORM_EVENT_RESIZE;
    }
    if (anim_wait > 0 && (timeout_ms < 0 || anim_wait < timeout_ms)) timeout_ms = anim_wait;
    int32_t ci = 0;
    while (ci < g_win_state_count) {
        LxpfWinState* st = &g_win_states[ci];
        st->ime_commit[0] = '\0';
        st->ime_commit_len = 0;
        ci++;
    }
    id event = lxpf_take_deferred_event(&owner);
    if (!event) {
        Class appClass = objc_getClass("NSApplication");
        id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_registerName("sharedApplication"));
        SEL sel_nextEvent = sel_registerName("nextEventMatchingMask:untilDate:inMode:dequeue:");
        NSUInteger mask = NSAnyEventMask;
        Class dateClass = objc_getClass("NSDate");
        id untilDate;
        if (timeout_ms < 0) {
            untilDate = ((id(*)(Class, SEL))objc_msgSend)(dateClass, sel_registerName("distantFuture"));
        } else if (timeout_ms == 0) {
            untilDate = ((id(*)(Class, SEL))objc_msgSend)(dateClass, sel_registerName("distantPast"));
        } else {
            untilDate = ((id(*)(Class, SEL, double))objc_msgSend)(
                dateClass, sel_registerName("dateWithTimeIntervalSinceNow:"), (double)timeout_ms / 1000.0);
        }
        Class strClass = objc_getClass("NSString");
        id mode = ((id(*)(Class, SEL, const char*))objc_msgSend)(
            strClass, sel_registerName("stringWithUTF8String:"), "kCFRunLoopDefaultMode");
        event = ((id(*)(id, SEL, NSUInteger, id, id, BOOL))objc_msgSend)(
            app, sel_nextEvent, mask, untilDate, mode, 1);
    }
    if (g_menu_action != 0) {
        if (event) {
            lxpf_defer_event_for(lxpf_owner_for_event(event), event);
        }
        g_event_window = g_main_window;
        return PLATFORM_EVENT_MENU;
    }
    if (!event) {
        anim_owner = NULL;
        anim_wait = 0;
        if (lxpf_maximize_anim_step(&anim_owner, &anim_wait)) {
            g_event_window = anim_owner;
            return PLATFORM_EVENT_RESIZE;
        }
        pending = lxpf_take_pending_event(&owner);
        if (pending >= 0) {
            g_event_window = owner;
            return pending;
        }
        g_event_window = NULL;
        return PLATFORM_EVENT_NONE;
    }
    owner = lxpf_owner_for_event(event);
    lxpf_select_window(owner);
    if (g_resize_edge != 0 && g_resize_window) {
        int32_t r = lxpf_resize_step(g_resize_window, event);
        if (r == 1) {
            lxpf_select_window(g_resize_window);
            g_resize_pending = 0;
            g_event_window = g_resize_window;
            return PLATFORM_EVENT_RESIZE;
        }
        if (r == 0) {
            g_event_window = owner;
            return PLATFORM_EVENT_NONE;
        }
    }
    if (g_ime_changed && !g_ime_in_interpret) {
        lxpf_defer_event_for(owner, event);
        g_ime_changed = 0;
        g_event_window = owner;
        return PLATFORM_EVENT_IME;
    }
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(event, sel_registerName("type"));
    if (lxpf_forward_appkit_event(event, type)) {
        g_event_window = owner;
        return PLATFORM_EVENT_NONE;
    }
    if (lxpf_route_window_chrome_event(owner, event, type)) {
        g_event_window = owner;
        return PLATFORM_EVENT_NONE;
    }
    event = lxpf_coalesce_motion_event(event, type);
    owner = lxpf_owner_for_event(event);
    lxpf_select_window(owner);
    if (g_last_event) {
        ((void(*)(id, SEL))objc_msgSend)((id)g_last_event, sel_registerName("release"));
    }
    g_last_event = event;
    g_event_window = owner;

    if (type == NSKeyDown && lxpf_event_is_cmd_q(event)) return PLATFORM_EVENT_QUIT;
    if (type == NSKeyDown) {
        lxpf_ime_interpret_key(event);
        if (g_ime_commit_len > 0 || g_ime_changed || g_ime_marked_len > 0) {
            g_ime_changed = 0;
            return PLATFORM_EVENT_IME;
        }
        return PLATFORM_EVENT_KEY;
    }
    if (type == NSFlagsChanged) return PLATFORM_EVENT_MODIFIER;
    if (type == NSLeftMouseDown || type == NSLeftMouseUp ||
        type == NSRightMouseDown || type == NSRightMouseUp ||
        type == NSOtherMouseDown || type == NSOtherMouseUp ||
        type == NSMouseMoved || type == NSLeftMouseDragged ||
        type == NSRightMouseDragged || type == NSOtherMouseDragged)
        return PLATFORM_EVENT_MOUSE;
    if (type == NSScrollWheel) return PLATFORM_EVENT_SCROLL;
    if (type == NSWindowBecomingKey) return PLATFORM_EVENT_FOCUS;
    if (type == NSApplicationDefined) return PLATFORM_EVENT_QUIT;
    return PLATFORM_EVENT_NONE;
#else
    (void)timeout_ms;
    g_event_window = NULL;
    return PLATFORM_EVENT_NONE;
#endif
}

int32_t lxpf_poll_event(void* window) {
    lxpf_select_window(window);
    return lxpf_wait_event_any(0);
}

int32_t lxpf_wait_event(void* window, int32_t timeout_ms) {
    lxpf_select_window(window);
    return lxpf_wait_event_any(timeout_ms);
}

void* lxpf_event_window(void) {
    return g_event_window;
}

const char* lxpf_event_ime_preedit(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    return g_ime_marked;
#else
    lxpf_select_window(window);
    return "";
#endif
}

const char* lxpf_event_ime_commit(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    return g_ime_commit;
#else
    lxpf_select_window(window);
    return "";
#endif
}

int32_t lxpf_event_ime_cursor(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    return g_ime_cursor_bytes;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_ime_cancel(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (g_content_view && g_ime_marked_len > 0) {
        ((void(*)(id, SEL))objc_msgSend)((id)g_content_view, sel_registerName("unmarkText"));
    }
    lxpf_clear_marked();
    g_ime_changed = 0;
    return 0;
#else
    lxpf_select_window(window);
    return -1;
#endif
}

int32_t lxpf_event_key(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSKeyDown) return 0;
    return (int32_t)((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("keyCode"));
#else
    lxpf_select_window(window);
    return 0;
#endif
}

/* 上一次事件的修饰键位图（MOD_*，非修饰事件也返回当前 flags）。 */
int32_t lxpf_event_modifiers(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!g_last_event) return 0;
    SEL sel_flags = sel_registerName("modifierFlags");
    unsigned long flags = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_flags);
    int32_t out = 0;
    if (flags & (1UL << 17)) out |= PLATFORM_MOD_SHIFT;
    if (flags & (1UL << 18)) out |= PLATFORM_MOD_CTRL;
    if (flags & (1UL << 19)) out |= PLATFORM_MOD_ALT;
    if (flags & (1UL << 20)) out |= PLATFORM_MOD_CMD;
    if (flags & (1UL << 16)) out |= PLATFORM_MOD_CAPS;
    if (flags & (1UL << 23)) out |= PLATFORM_MOD_FN;
    return out;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

/* 上一次键盘事件的 UTF-8 文本（无文本/控制专用键/功能键返回空串）。 */
const char* lxpf_event_text(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    g_event_text[0] = '\0';
    if (!g_last_event) return g_event_text;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSKeyDown) return g_event_text;
    SEL sel_chars = sel_registerName("characters");
    id chars = ((id(*)(id, SEL))objc_msgSend)(g_last_event, sel_chars);
    if (!chars) return g_event_text;
    NSUInteger n = ((NSUInteger(*)(id, SEL))objc_msgSend)(chars, sel_registerName("length"));
    if (n == 0) return g_event_text;
    /* 方向键/功能键等落在 Unicode 私用区 F700..F8FF，不作为文本插入。 */
    unsigned short first = ((unsigned short(*)(id, SEL, NSUInteger))objc_msgSend)(
        chars, sel_registerName("characterAtIndex:"), (NSUInteger)0);
    if (first >= 0xF700 && first <= 0xF8FF) return g_event_text;
    const char* utf8 = ((const char*(*)(id, SEL))objc_msgSend)(chars, sel_registerName("UTF8String"));
    if (!utf8) return g_event_text;
    size_t len = strlen(utf8);
    if (len >= sizeof(g_event_text)) len = sizeof(g_event_text) - 1;
    memcpy(g_event_text, utf8, len);
    g_event_text[len] = '\0';
    return g_event_text;
#else
    lxpf_select_window(window);
    return "";
#endif
}

#ifdef __APPLE__
static int lxpf_is_mouse_or_scroll(unsigned long type) {
    return type == NSLeftMouseDown || type == NSLeftMouseUp ||
           type == NSRightMouseDown || type == NSRightMouseUp ||
           type == NSOtherMouseDown || type == NSOtherMouseUp ||
           type == NSMouseMoved || type == NSLeftMouseDragged ||
           type == NSRightMouseDragged || type == NSOtherMouseDragged ||
           type == NSScrollWheel;
}
#endif

int32_t lxpf_event_mouse_kind(void* window) {
#ifdef __APPLE__
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type == NSLeftMouseDown || type == NSRightMouseDown || type == NSOtherMouseDown) return 1;
    if (type == NSLeftMouseUp || type == NSRightMouseUp || type == NSOtherMouseUp) return 2;
    if (type == NSLeftMouseDragged || type == NSRightMouseDragged || type == NSOtherMouseDragged) return 3;
    if (type == NSMouseMoved) return 4;
    return 0;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_event_mouse_button(void* window) {
#ifdef __APPLE__
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type == NSRightMouseDown || type == NSRightMouseUp || type == NSRightMouseDragged) return 1;
    if (type == NSOtherMouseDown || type == NSOtherMouseUp || type == NSOtherMouseDragged) return 2;
    return 0;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_event_mouse_x(void* window) {
#ifdef __APPLE__
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (!lxpf_is_mouse_or_scroll(type)) return 0;
    SEL sel_loc = sel_registerName("locationInWindow");
    NSPoint pt = ((NSPoint(*)(id, SEL))objc_msgSend)(g_last_event, sel_loc);
    int32_t w = lxpf_window_width(window);
    int32_t x = (int32_t)pt.x;
    if (x < 0) x = 0;
    if (w > 0 && x > w) x = w;
    return x;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

int32_t lxpf_event_mouse_y(void* window) {
#ifdef __APPLE__
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (!lxpf_is_mouse_or_scroll(type)) return 0;
    SEL sel_loc = sel_registerName("locationInWindow");
    NSPoint pt = ((NSPoint(*)(id, SEL))objc_msgSend)(g_last_event, sel_loc);
    int32_t h = lxpf_window_height(window);
    /* NSWindow 坐标原点在左下；Linc/lxui 位图以左上为原点。 */
    int32_t y = h - (int32_t)pt.y;
    if (y < 0) y = 0;
    if (h > 0 && y > h) y = h;
    return y;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

/* 全局鼠标左键当前是否按下（1=按下）。用于窗口外松开鼠标收不到 mouseUp 时
 * 由运行时轮询补发释放事件；非 macOS 暂按恒按下处理，不主动打断拖拽。 */
int32_t lxpf_mouse_left_pressed(void) {
#ifdef __APPLE__
    Class eventClass = objc_getClass("NSEvent");
    SEL sel = sel_registerName("pressedMouseButtons");
    unsigned long buttons = ((unsigned long(*)(Class, SEL))objc_msgSend)(eventClass, sel);
    return (buttons & 1UL) ? 1 : 0;
#else
    return 1;
#endif
}

int32_t lxpf_event_scroll_delta(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSScrollWheel) return 0;
    SEL sel_delta = sel_registerName("scrollingDeltaY");
    double dy = ((double(*)(id, SEL))objc_msgSend)(g_last_event, sel_delta);
    if (dy > 0.0) return (int32_t)(dy + 0.5);
    if (dy < 0.0) return (int32_t)(dy - 0.5);
    return 0;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

/* 滚轮/触摸板纵向增量（未取整，正数向上、负数向下；单位随设备：像素或行）。 */
float lxpf_event_scroll_dy(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!g_last_event) return 0.0f;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSScrollWheel) return 0.0f;
    SEL sel_delta = sel_registerName("scrollingDeltaY");
    double dy = ((double(*)(id, SEL))objc_msgSend)(g_last_event, sel_delta);
    return (float)dy;
#else
    lxpf_select_window(window);
    return 0.0f;
#endif
}

/* 滚轮/触摸板横向增量（未取整；当前 Linc 仅用纵向，保留给横向滚动/预览）。 */
float lxpf_event_scroll_dx(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!g_last_event) return 0.0f;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSScrollWheel) return 0.0f;
    SEL sel_delta = sel_registerName("scrollingDeltaX");
    double dx = ((double(*)(id, SEL))objc_msgSend)(g_last_event, sel_delta);
    return (float)dx;
#else
    lxpf_select_window(window);
    return 0.0f;
#endif
}

/* 当前滚轮事件是否来自触摸板/精确滚动设备（hasPreciseScrollingDeltas）。 */
int32_t lxpf_event_scroll_precise(void* window) {
#ifdef __APPLE__
    lxpf_select_window(window);
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSScrollWheel) return 0;
    SEL sel_precise = sel_registerName("hasPreciseScrollingDeltas");
    BOOL precise = ((BOOL(*)(id, SEL))objc_msgSend)(g_last_event, sel_precise);
    return precise ? 1 : 0;
#else
    lxpf_select_window(window);
    return 0;
#endif
}

/* ========== 呈现 ========== */

#ifdef __APPLE__
/* 全帧提交时移除上一帧留下的局部动画覆盖层，避免旧局部图压在整帧上面。 */
static void lxpf_clear_region_layers(id layer) {
    if (!layer) return;
    SEL sel_sublayers = sel_registerName("sublayers");
    id sublayers = ((id(*)(id, SEL))objc_msgSend)(layer, sel_sublayers);
    if (!sublayers) return;
    SEL sel_count = sel_registerName("count");
    SEL sel_objectAtIndex = sel_registerName("objectAtIndex:");
    SEL sel_name = sel_registerName("name");
    SEL sel_remove = sel_registerName("removeFromSuperlayer");
    Class strClass = objc_getClass("NSString");
    id overlayName = ((id(*)(Class, SEL, const char*))objc_msgSend)(
        strClass, sel_registerName("stringWithUTF8String:"), "lxpf_region_overlay");
    NSUInteger n = ((NSUInteger(*)(id, SEL))objc_msgSend)(sublayers, sel_count);
    NSUInteger i = 0;
    while (i < n) {
        id sub = ((id(*)(id, SEL, NSUInteger))objc_msgSend)(sublayers, sel_objectAtIndex, i);
        id nm = ((id(*)(id, SEL))objc_msgSend)(sub, sel_name);
        if (nm) {
            SEL sel_eq = sel_registerName("isEqualToString:");
            BOOL eq = ((BOOL(*)(id, SEL, id))objc_msgSend)(nm, sel_eq, overlayName);
            if (eq) {
                ((void(*)(id, SEL))objc_msgSend)(sub, sel_remove);
            }
        }
        i++;
    }
}
/* 用当前帧边缘像素给 contentView.layer 设置背景色：窗口外框已变化、下一帧尚未提交
 * 的极短间隙里露出的是与界面一致的底色，而不是窗口默认的白底。透明窗口交由 transparent
 * 路径保持透明。 */
static void lxpf_layer_set_bg_from_frame(LxpfWinState* st, id layer, const uint8_t* data, int32_t w, int32_t h, int32_t stride) {
    if (!st || !layer || !data || w <= 0 || h <= 0) return;
    int32_t xs[2];
    int32_t ys[2];
    xs[0] = w / 2;
    xs[1] = w / 2;
    ys[0] = 2 < h ? 2 : 0;
    ys[1] = h - 3 > 0 ? h - 3 : h - 1;
    double r = 0.0, g = 0.0, b = 0.0;
    int32_t n = 0;
    int32_t i = 0;
    while (i < 2) {
        size_t off = (size_t)ys[i] * (size_t)stride + (size_t)xs[i] * 4;
        r += (double)data[off] / 255.0;
        g += (double)data[off + 1] / 255.0;
        b += (double)data[off + 2] / 255.0;
        n++;
        i++;
    }
    if (n <= 0) return;
    r /= (double)n;
    g /= (double)n;
    b /= (double)n;
    if (st->bg_set && fabs(st->bg_r - r) < 0.004 && fabs(st->bg_g - g) < 0.004 && fabs(st->bg_b - b) < 0.004) return;
    CGColorRef color = CGColorCreateGenericRGB(r, g, b, 1.0);
    if (!color) return;
    ((void(*)(id, SEL, void*))objc_msgSend)(layer, sel_registerName("setBackgroundColor:"), (void*)color);
    CGColorRelease(color);
    st->bg_r = r;
    st->bg_g = g;
    st->bg_b = b;
    st->bg_set = 1;
}

/* 动画期间宿主以 1x 像素密度绘制重排帧，bitmap 像素数等于逻辑尺寸；按 bitmap 宽度
 * 反推 contentsScale，让 1x 位图按 1:1 逻辑尺寸交给 CALayer（再由 Retina 合成放大），
 * 避免沿用 2x 的 contentsScale 把画面显示成四分之一大小。 */
static double lxpf_present_contents_scale(LxpfWinState* st, void* window, int32_t bitmap_w) {
    double scale = ((double(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("backingScaleFactor"));
    if (scale <= 0.0) scale = 1.0;
    if (st && st->maximize_animating && bitmap_w > 0) {
        int32_t logical_w = st->maximize_frame_pending ? st->maximize_frame_w : lxpf_content_dim(window, 1);
        if (logical_w > 0) {
            double want = (double)bitmap_w / (double)logical_w;
            if (want > 0.1 && want < 8.0) scale = want;
        }
    }
    return scale;
}
#endif

int32_t lxpf_present_frame(void* window, const uint8_t* data,
                          int32_t width, int32_t height, int32_t stride) {
#ifdef __APPLE__
    if (!window || !data || width <= 0 || height <= 0 || stride < width * 4) return -1;
    int32_t w = width, h = height, s = stride;
    SEL sel_contentView = sel_registerName("contentView");
    id contentView = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_contentView);
    id layer = NULL;
    if (contentView) {
        ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_registerName("setWantsLayer:"), 1);
        layer = ((id(*)(id, SEL))objc_msgSend)(contentView, sel_registerName("layer"));
    }
    /* 快路径：整帧 RGBA 拷入按窗口尺寸缓存的双缓冲 IOSurface，作为 layer.contents 交给
     * CoreAnimation 共享，避免每帧重新创建/上传整张 CGImage（全屏 5120×2880 约 43ms）。
     * 仅当窗口有注册状态、IOSurface 可用且尺寸匹配时启用；否则回退原有 CGImage 路径。 */
    LxpfWinState* st = lxpf_find_state(window);
    /* 最大化/还原动画每帧尺寸都不同：为当帧分配独立 IOSurface 并保留到动画结束后
     * 统一释放（图层尺寸与 surface 完全一致）；普通缓存期间不重建。 */
    if (layer && st && st->maximize_animating && st->anim_pool_n < 64 && lxpf_iosurface_load()) {
        void* surface = lxpf_create_rgba_surface(w, h, s);
        if (surface) {
            int32_t lock_rc = g_iosurface_lock(surface, 0, NULL);
            if (lock_rc == 0) {
                void* dst = g_iosurface_base(surface);
                size_t bpr = g_iosurface_bpr(surface);
                if (dst && bpr >= (size_t)w * 4) {
                    int32_t row = 0;
                    while (row < h) {
                        memcpy((uint8_t*)dst + (size_t)row * bpr,
                               data + (size_t)row * (size_t)s, (size_t)w * 4);
                        row++;
                    }
                    g_iosurface_unlock(surface, 0, NULL);
                    st->anim_pool[st->anim_pool_n] = surface;
                    st->anim_pool_n++;
                    double scale = lxpf_present_contents_scale(st, window, w);
                    lxpf_catransaction_begin_noanim();
                    if (st->maximize_frame_pending) lxpf_apply_maximize_pending_frame_inner(st);
                    id cvNow = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("contentView"));
                    id layerNow = cvNow ? ((id(*)(id, SEL))objc_msgSend)(cvNow, sel_registerName("layer")) : NULL;
                    id flayer = lxpf_frame_sublayer(layerNow ? layerNow : layer);
                    if (!flayer) flayer = layerNow ? layerNow : layer;
                    lxpf_clear_region_layers(layerNow ? layerNow : layer);
                    if (flayer != (layerNow ? layerNow : layer)) lxpf_frame_sublayer_fit(layerNow ? layerNow : layer, flayer);
                    ((void(*)(id, SEL, double))objc_msgSend)(flayer, sel_registerName("setContentsScale:"), scale);
                    Class strClass = objc_getClass("NSString");
                    id gravity = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_registerName("stringWithUTF8String:"), "resize");
                    ((void(*)(id, SEL, id))objc_msgSend)(flayer, sel_registerName("setContentsGravity:"), gravity);
                    ((void(*)(id, SEL, void*))objc_msgSend)(flayer, sel_registerName("setContents:"), surface);
                    if (!st->is_transparent) lxpf_layer_set_bg_from_frame(st, layerNow ? layerNow : layer, data, w, h, s);
                    lxpf_catransaction_end();
                    return 0;
                }
                g_iosurface_unlock(surface, 0, NULL);
            }
            CFRelease(surface);
        }
    }
    if (layer && st && !st->maximize_animating) {
        lxpf_present_cache_init(st, w, h, s);
        if (st->present.surfaces[0] &&
            st->present.width == w && st->present.height == h && st->present.stride == s) {
            int32_t next = st->present.front < 0 ? 0 : (st->present.front ^ 1);
            void* surface = st->present.surfaces[next] ? st->present.surfaces[next] : st->present.surfaces[0];
            int32_t lock_rc = g_iosurface_lock(surface, 0, NULL);
            if (lock_rc == 0) {
                void* dst = g_iosurface_base(surface);
                size_t bpr = g_iosurface_bpr(surface);
                if (dst && bpr >= (size_t)w * 4) {
                    if (bpr == (size_t)s) {
                        memcpy(dst, data, (size_t)s * (size_t)h);
                    } else {
                        int32_t row = 0;
                        while (row < h) {
                            memcpy((uint8_t*)dst + (size_t)row * bpr,
                                   data + (size_t)row * (size_t)s, (size_t)w * 4);
                            row++;
                        }
                    }
                    g_iosurface_unlock(surface, 0, NULL);
                    st->present.front = next;
                    /* 先算本帧 scale（依赖 pending 帧的目标尺寸），再落外框，最后写内容：
                     * setFrame 可能清空 layer.contents，必须先落外框再重新 setContents，
                     * 然后统一 flush，保证外框和新画面在同一事务里提交。 */
                    double scale = lxpf_present_contents_scale(st, window, w);
                    lxpf_catransaction_begin_noanim();
                    if (st->maximize_frame_pending) lxpf_apply_maximize_pending_frame_inner(st);
                    id cvNow = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("contentView"));
                    id layerNow = cvNow ? ((id(*)(id, SEL))objc_msgSend)(cvNow, sel_registerName("layer")) : NULL;
                    if (!layerNow) layerNow = layer;
                    id flayer = lxpf_frame_sublayer(layerNow);
                    if (!flayer) flayer = layerNow;
                    lxpf_clear_region_layers(layerNow);
                    if (flayer != layerNow) lxpf_frame_sublayer_fit(layerNow, flayer);
                    ((void(*)(id, SEL, double))objc_msgSend)(flayer, sel_registerName("setContentsScale:"), scale);
                    Class strClass = objc_getClass("NSString");
                    id gravity = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_registerName("stringWithUTF8String:"), "resize");
                    ((void(*)(id, SEL, id))objc_msgSend)(flayer, sel_registerName("setContentsGravity:"), gravity);
                    ((void(*)(id, SEL, void*))objc_msgSend)(flayer, sel_registerName("setContents:"), surface);
                    if (!st->is_transparent) lxpf_layer_set_bg_from_frame(st, layerNow, data, w, h, s);
                    lxpf_catransaction_end();
                    lxpf_anim_pool_clear(st);
                    return 0;
                }
                g_iosurface_unlock(surface, 0, NULL);
            }
        }
    }
    // 用窗口自身的色彩空间创建位图，避免 CoreAnimation 在提交时对整张 9MB 位图做 ICC/vImage 色彩转换。
    CGColorSpaceRef colorSpace = NULL;
    int32_t color_owned = 0;
    id nsSpace = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("colorSpace"));
    if (nsSpace) {
        colorSpace = ((CGColorSpaceRef(*)(id, SEL))objc_msgSend)(nsSpace, sel_registerName("CGColorSpace"));
    }
    if (!colorSpace) {
        colorSpace = CGColorSpaceCreateDeviceRGB();
        color_owned = 1;
    }
    CGContextRef ctx = CGBitmapContextCreate(
        (void*)data, w, h, 8, s, colorSpace,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    if (!ctx) {
        if (color_owned) CGColorSpaceRelease(colorSpace);
        return -1;
    }
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) {
        if (color_owned) CGColorSpaceRelease(colorSpace);
        return -1;
    }

    ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_registerName("setWantsLayer:"), 1);
    LxpfWinState* pst = lxpf_find_state(window);
    if (layer) {
        double scale = pst ? lxpf_present_contents_scale(pst, window, w) : 1.0;
        if (!pst) {
            scale = ((double(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("backingScaleFactor"));
            if (scale <= 0.0) scale = 1.0;
        }
        lxpf_catransaction_begin_noanim();
        if (pst && pst->maximize_frame_pending) lxpf_apply_maximize_pending_frame_inner(pst);
        id flayer = lxpf_frame_sublayer(layer);
        if (!flayer) flayer = layer;
        lxpf_clear_region_layers(layer);
        if (flayer != layer) lxpf_frame_sublayer_fit(layer, flayer);
        ((void(*)(id, SEL, double))objc_msgSend)(flayer, sel_registerName("setContentsScale:"), scale);
        Class strClass = objc_getClass("NSString");
        id gravity = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_registerName("stringWithUTF8String:"), "resize");
        ((void(*)(id, SEL, id))objc_msgSend)(flayer, sel_registerName("setContentsGravity:"), gravity);
        SEL sel_setContents = sel_registerName("setContents:");
        ((void(*)(id, SEL, CGImageRef))objc_msgSend)(flayer, sel_setContents, image);
        if (pst && !pst->is_transparent) lxpf_layer_set_bg_from_frame(pst, layer, data, w, h, s);
        lxpf_catransaction_end();
        /* 本帧已由 CGImage 承载，旧的动画 IOSurface 都已不再显示，可立即回收。 */
        if (pst) lxpf_anim_pool_clear(pst);
    }
    CGImageRelease(image);
    if (color_owned) CGColorSpaceRelease(colorSpace);
    return 0;
#else
    lxpf_select_window(window); (void)data; (void)width; (void)height; (void)stride;
    return -1;
#endif
}

int32_t lxpf_present_frame_rgba(void* window, const uint8_t* data, int64_t data_len,
                                int32_t width, int32_t height, int32_t stride) {
    if (!data || width <= 0 || height <= 0 || stride < width * 4) return -1;
    if (data_len < (int64_t)stride * (int64_t)height) return -1;
    return lxpf_present_frame(window, data, width, height, stride);
}

/* 局部送帧：只复制并上传 (x,y,rw,rh) 像素区域到覆盖子层，避免动画帧整窗 CGImage 拷贝。
 * 之后任意一次全帧 present 会移除覆盖子层；坐标原点为左上角像素。 */
int32_t lxpf_present_region_rgba(void* window, const uint8_t* data, int64_t data_len,
                                 int32_t width, int32_t height, int32_t stride,
                                 int32_t x, int32_t y, int32_t rw, int32_t rh) {
#ifdef __APPLE__
    if (!window || !data || width <= 0 || height <= 0 || stride < width * 4) return -1;
    if (data_len < (int64_t)stride * (int64_t)height) return -1;
    if (x < 0 || y < 0 || rw <= 0 || rh <= 0 || x + rw > width || y + rh > height) return -1;
    const uint8_t* sub = data + (int64_t)y * (int64_t)stride + (int64_t)x * 4;
    CGColorSpaceRef colorSpace = NULL;
    int32_t color_owned = 0;
    id nsSpace = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("colorSpace"));
    if (nsSpace) {
        colorSpace = ((CGColorSpaceRef(*)(id, SEL))objc_msgSend)(nsSpace, sel_registerName("CGColorSpace"));
    }
    if (!colorSpace) {
        colorSpace = CGColorSpaceCreateDeviceRGB();
        color_owned = 1;
    }
    CGContextRef ctx = CGBitmapContextCreate(
        (void*)sub, rw, rh, 8, stride, colorSpace,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    if (!ctx) {
        if (color_owned) CGColorSpaceRelease(colorSpace);
        return -1;
    }
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) {
        if (color_owned) CGColorSpaceRelease(colorSpace);
        return -1;
    }
    SEL sel_contentView = sel_registerName("contentView");
    id contentView = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_contentView);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_registerName("setWantsLayer:"), 1);
    id layer = ((id(*)(id, SEL))objc_msgSend)(contentView, sel_registerName("layer"));
    if (!layer) {
        CGImageRelease(image);
        if (color_owned) CGColorSpaceRelease(colorSpace);
        return -1;
    }
    Class strClass = objc_getClass("NSString");
    id overlayName = ((id(*)(Class, SEL, const char*))objc_msgSend)(
        strClass, sel_registerName("stringWithUTF8String:"), "lxpf_region_overlay");
    id sublayers = ((id(*)(id, SEL))objc_msgSend)(layer, sel_registerName("sublayers"));
    id overlay = NULL;
    if (sublayers) {
        NSUInteger n = ((NSUInteger(*)(id, SEL))objc_msgSend)(sublayers, sel_registerName("count"));
        NSUInteger i = 0;
        while (i < n) {
            id sub = ((id(*)(id, SEL, NSUInteger))objc_msgSend)(
                sublayers, sel_registerName("objectAtIndex:"), i);
            id nm = ((id(*)(id, SEL))objc_msgSend)(sub, sel_registerName("name"));
            if (nm && ((BOOL(*)(id, SEL, id))objc_msgSend)(nm, sel_registerName("isEqualToString:"), overlayName)) {
                overlay = sub;
                break;
            }
            i++;
        }
    }
    if (!overlay) {
        Class layerClass = objc_getClass("CALayer");
        id alloced = ((id(*)(id, SEL))objc_msgSend)((id)layerClass, sel_registerName("alloc"));
        overlay = ((id(*)(id, SEL))objc_msgSend)(alloced, sel_registerName("init"));
        if (!overlay) {
            CGImageRelease(image);
            if (color_owned) CGColorSpaceRelease(colorSpace);
            return -1;
        }
        ((void(*)(id, SEL, id))objc_msgSend)(overlay, sel_registerName("setName:"), overlayName);
        id gravity = ((id(*)(Class, SEL, const char*))objc_msgSend)(
            strClass, sel_registerName("stringWithUTF8String:"), "resize");
        ((void(*)(id, SEL, id))objc_msgSend)(overlay, sel_registerName("setContentsGravity:"), gravity);
        ((void(*)(id, SEL, double))objc_msgSend)(overlay, sel_registerName("setContentsScale:"),
            ((double(*)(id, SEL))objc_msgSend)((id)window, sel_registerName("backingScaleFactor")));
        ((void(*)(id, SEL, id))objc_msgSend)(layer, sel_registerName("addSublayer:"), overlay);
        ((void(*)(id, SEL))objc_msgSend)(overlay, sel_registerName("release"));
    }
    // 坐标换算：CALayer 原点在左下角（未翻转），用比例映射兼容 1x/2x 与任意 bounds 尺寸。
    CGRect bounds = ((CGRect(*)(id, SEL))objc_msgSend)(layer, sel_registerName("bounds"));
    double bw = bounds.size.width > 0.0 ? bounds.size.width : (double)width;
    double bh = bounds.size.height > 0.0 ? bounds.size.height : (double)height;
    CGRect fr;
    fr.origin.x = bw * ((double)x / (double)width);
    fr.origin.y = bh * ((double)(height - y - rh) / (double)height);
    fr.size.width = bw * ((double)rw / (double)width);
    fr.size.height = bh * ((double)rh / (double)height);
    ((void(*)(id, SEL, CGRect))objc_msgSend)(overlay, sel_registerName("setFrame:"), fr);
    ((void(*)(id, SEL, CGImageRef))objc_msgSend)(overlay, sel_registerName("setContents:"), image);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(overlay, sel_registerName("setHidden:"), 0);
    CGImageRelease(image);
    if (color_owned) CGColorSpaceRelease(colorSpace);
    return 0;
#else
    lxpf_select_window(window); (void)data; (void)data_len; (void)width; (void)height; (void)stride;
    (void)x; (void)y; (void)rw; (void)rh;
    return -1;
#endif
}


int32_t lxpf_clear_frame(void* window, int32_t r, int32_t g, int32_t b) {
#ifdef __APPLE__
    if (!window) return -1;
    int32_t cr = r, cg = g, cb = b;
    SEL sel_contentView = sel_registerName("contentView");
    id contentView = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_contentView);
    Class colorClass = objc_getClass("NSColor");
    SEL sel_colorWithSRGB = sel_registerName("colorWithSRGBRed:green:blue:alpha:");
    id color = ((id(*)(Class, SEL, double, double, double, double))objc_msgSend)(
        colorClass, sel_colorWithSRGB,
        (double)cr / 255.0, (double)cg / 255.0, (double)cb / 255.0, 1.0);
    SEL sel_setBg = sel_registerName("setBackgroundColor:");
    ((void(*)(id, SEL, id))objc_msgSend)(contentView, sel_setBg, color);
    SEL sel_setNeedsDisplay = sel_registerName("setNeedsDisplay:");
    ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_setNeedsDisplay, 1);
    return 0;
#else
    lxpf_select_window(window); (void)r; (void)g; (void)b;
    return -1;
#endif
}

/* ========== 字体 ========== */

#ifdef __APPLE__
/* 用 UTF-8 字节 + 长度建 CFString（不依赖 NUL 终止）。 */
static CFStringRef lxpf_cfstr(const char* text, int64_t len) {
    if (!text) return NULL;
    if (len < 0) len = (int64_t)strlen(text);
    return CFStringCreateWithBytes(NULL, (const UInt8*)text, (CFIndex)len,
                                   kCFStringEncodingUTF8, false);
}

/* 用已加载的 CTFont 建一行（attributes 带 kCTFontAttributeName）。
 * outStr 非空时把 CFString 交给调用方释放；否则内部释放。 */
static CTLineRef lxpf_make_line(void* font, const char* text, int64_t len,
                               CFStringRef* outStr) {
    if (outStr) *outStr = NULL;
    CFStringRef str = lxpf_cfstr(text, len);
    if (!str) return NULL;
    CFMutableDictionaryRef attrs = CFDictionaryCreateMutable(
        NULL, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    if (!attrs) { CFRelease(str); return NULL; }
    if (font) CFDictionarySetValue(attrs, kCTFontAttributeName, (CTFontRef)font);
    CFAttributedStringRef attrStr = CFAttributedStringCreate(NULL, str, attrs);
    CFRelease(attrs);
    if (!attrStr) { CFRelease(str); return NULL; }
    CTLineRef line = CTLineCreateWithAttributedString(attrStr);
    CFRelease(attrStr);
    if (outStr) *outStr = str; else CFRelease(str);
    return line;
}

/* 从 UTF-8 字节偏移解码一个 Unicode 码点（非法序列回退首字节）。 */
static uint32_t lxpf_utf8_decode(const unsigned char* s, int64_t len, int64_t off) {
    if (!s || off < 0 || off >= len) return 0;
    unsigned char c = s[off];
    if (c < 0x80) return (uint32_t)c;
    if ((c & 0xE0) == 0xC0 && off + 1 < len)
        return ((uint32_t)(c & 0x1F) << 6) | (uint32_t)(s[off + 1] & 0x3F);
    if ((c & 0xF0) == 0xE0 && off + 2 < len)
        return ((uint32_t)(c & 0x0F) << 12) | ((uint32_t)(s[off + 1] & 0x3F) << 6) |
               (uint32_t)(s[off + 2] & 0x3F);
    if ((c & 0xF8) == 0xF0 && off + 3 < len)
        return ((uint32_t)(c & 0x07) << 18) | ((uint32_t)(s[off + 1] & 0x3F) << 12) |
               ((uint32_t)(s[off + 2] & 0x3F) << 6) | (uint32_t)(s[off + 3] & 0x3F);
    return (uint32_t)c;
}
#endif /* __APPLE__ */

void* lxpf_font_load(const char* path, int64_t path_len) {
#ifdef __APPLE__
    if (!path || path_len <= 0) return NULL;
    CFStringRef pathStr = lxpf_cfstr(path, path_len);
    if (!pathStr) return NULL;
    CFURLRef url = CFURLCreateWithFileSystemPath(NULL, pathStr, kCFURLPOSIXPathStyle, 0);
    CFRelease(pathStr);
    if (!url) return NULL;
    CFArrayRef descs = CTFontManagerCreateFontDescriptorsFromURL(url);
    CFRelease(url);
    if (!descs) return NULL;
    if (CFArrayGetCount(descs) == 0) { CFRelease(descs); return NULL; }
    CTFontDescriptorRef desc = (CTFontDescriptorRef)CFArrayGetValueAtIndex(descs, 0);
    CTFontRef font = CTFontCreateWithFontDescriptor(desc, 12.0, NULL);
    CFRelease(descs);
    return (void*)font;
#else
    (void)path; (void)path_len;
    return NULL;
#endif
}

/* 加载 macOS 系统界面字体（CTFontCreateUIFontForLanguage 系统字体，12pt 基准）。
 * 直接按文件路径打开 SFNS.ttf 会取到变量字体的默认实例（UltraCompressed Ultralight），
 * 因此界面字体必须走系统 API 拿到 SF Pro Regular。 */
void* lxpf_font_load_system_ui(void) {
#ifdef __APPLE__
    return (void*)CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, 12.0, NULL);
#else
    return NULL;
#endif
}

/* 按系统字体 family / PostScript 名加载（CoreText，12pt 基准）。
 * CTFontCreateWithName 对不存在的名字会静默回退到默认字体，因此校验解析出的
 * family 或 PostScript 名与请求一致，否则返回 NULL 交给调用方走文件回退链。 */
void* lxpf_font_load_system_family(const char* family, int64_t family_len) {
#ifdef __APPLE__
    if (!family || family_len <= 0) return NULL;
    CFStringRef name = lxpf_cfstr(family, family_len);
    if (!name) return NULL;
    CTFontRef font = CTFontCreateWithName(name, 12.0, NULL);
    if (!font) { CFRelease(name); return NULL; }
    CFStringRef fam = CTFontCopyFamilyName(font);
    CFStringRef ps = CTFontCopyPostScriptName(font);
    bool matched = false;
    if (fam && CFStringCompare(name, fam, kCFCompareCaseInsensitive) == kCFCompareEqualTo)
        matched = true;
    if (!matched && ps && CFStringCompare(name, ps, kCFCompareCaseInsensitive) == kCFCompareEqualTo)
        matched = true;
    CFRelease(name);
    if (fam) CFRelease(fam);
    if (ps) CFRelease(ps);
    if (!matched) { CFRelease(font); return NULL; }
    return (void*)font;
#else
    (void)family; (void)family_len;
    return NULL;
#endif
}

/* 按文件路径加载并把 wght 轴固定到指定设计值（如 SFNSMono.ttf 的 400 → Regular）。
 * weight <= 0 时等同 lxpf_font_load。 */
void* lxpf_font_load_weighted(const char* path, int64_t path_len, double weight) {
#ifdef __APPLE__
    if (!path || path_len <= 0) return NULL;
    CFStringRef pathStr = lxpf_cfstr(path, path_len);
    if (!pathStr) return NULL;
    CFURLRef url = CFURLCreateWithFileSystemPath(NULL, pathStr, kCFURLPOSIXPathStyle, 0);
    CFRelease(pathStr);
    if (!url) return NULL;
    CFArrayRef descs = CTFontManagerCreateFontDescriptorsFromURL(url);
    CFRelease(url);
    if (!descs) return NULL;
    if (CFArrayGetCount(descs) == 0) { CFRelease(descs); return NULL; }
    CTFontDescriptorRef desc = (CTFontDescriptorRef)CFArrayGetValueAtIndex(descs, 0);
    CTFontDescriptorRef varied = NULL;
    if (weight > 0.0) {
        uint32_t tag = 0x77676874u; /* 'wght' */
        CFNumberRef axis = CFNumberCreate(NULL, kCFNumberSInt32Type, &tag);
        if (axis) {
            varied = CTFontDescriptorCreateCopyWithVariation(desc, axis, (CGFloat)weight);
            CFRelease(axis);
        }
    }
    CTFontRef font = CTFontCreateWithFontDescriptor(varied ? varied : desc, 12.0, NULL);
    if (varied) CFRelease(varied);
    CFRelease(descs);
    return (void*)font;
#else
    (void)path; (void)path_len; (void)weight;
    return NULL;
#endif
}

int32_t lxpf_font_destroy(void* font) {
#ifdef __APPLE__
    if (font) CFRelease((CTFontRef)font);
    return 0;
#else
    (void)font;
    return -1;
#endif
}

int32_t lxpf_font_text_width(void* font, const char* text, int64_t len) {
#ifdef __APPLE__
    if (!font || !text) return 0;
    CTLineRef line = lxpf_make_line(font, text, len, NULL);
    if (!line) return 0;
    CGFloat ascent, descent, leading;
    CGFloat width = CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
    CFRelease(line);
    if (width < 0) width = 0;
    return (int32_t)(width * 64.0 + 0.5);
#else
    (void)font; (void)text; (void)len;
    return 0;
#endif
}

/* 文本 ascent（26.6 定点像素，与 font_text_height 同一字号/口径）。 */
int32_t lxpf_font_text_ascent(void* font, const char* text, int64_t len) {
#ifdef __APPLE__
    if (!font || !text) return 0;
    CTLineRef line = lxpf_make_line(font, text, len, NULL);
    if (!line) return 0;
    CGFloat ascent, descent, leading;
    CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
    CFRelease(line);
    if (ascent < 0) ascent = 0;
    return (int32_t)(ascent * 64.0 + 0.5);
#else
    (void)font; (void)text; (void)len;
    return 0;
#endif
}

int32_t lxpf_font_text_height(void* font, const char* text, int64_t len) {
#ifdef __APPLE__
    if (!font || !text) return 0;
    CTLineRef line = lxpf_make_line(font, text, len, NULL);
    if (!line) return 0;
    CGFloat ascent, descent, leading;
    CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
    CFRelease(line);
    CGFloat h = ascent + descent;
    if (h < 0) h = 0;
    return (int32_t)(h * 64.0 + 0.5);
#else
    (void)font; (void)text; (void)len;
    return 0;
#endif
}

int64_t lxpf_font_glyph_count(void* font, const char* text, int64_t len) {
#ifdef __APPLE__
    (void)font;
    if (!text) return 0;
    if (len < 0) len = (int64_t)strlen(text);
    int64_t count = 0;
    for (int64_t i = 0; i < len; i++) {
        if ((((unsigned char)text[i]) & 0xC0) != 0x80) count++;
    }
    return count;
#else
    (void)font; (void)text; (void)len;
    return 0;
#endif
}

/* 按值返回第 index 个字形信息（与 lx 生成 C 的 ABI 一致：
 * lxpf__font__GlyphInfo lxpf_font_glyph_info(void*, const char*, int64_t, int64_t)）。
 * codepoint = 该字形起始字符的 Unicode 码点；cluster = 输入 UTF-8 字节偏移；
 * x_advance = 26.6 定点像素推进。 */
PlatformGlyphInfo lxpf_font_glyph_info(void* font, const char* text, int64_t len,
                                       int64_t index) {
    PlatformGlyphInfo out;
    memset(&out, 0, sizeof(out));
#ifdef __APPLE__
    if (!font || !text || index < 0) return out;
    if (len < 0) len = (int64_t)strlen(text);
    CFStringRef str = NULL;
    CTLineRef line = lxpf_make_line(font, text, len, &str);
    if (!line) { if (str) CFRelease(str); return out; }
    CFArrayRef runs = CTLineGetGlyphRuns(line);
    CFIndex runCount = runs ? CFArrayGetCount(runs) : 0;
    int64_t flat = 0;
    for (CFIndex r = 0; r < runCount && flat <= index; r++) {
        CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, r);
        CFIndex gcount = CTRunGetGlyphCount(run);
        if (index < flat + gcount) {
            CFIndex local = (CFIndex)(index - flat);
            CGSize adv = CGSizeMake(0, 0);
            CFIndex utf16idx = 0;
            CTRunGetAdvances(run, CFRangeMake(local, 1), &adv);
            CTRunGetStringIndices(run, CFRangeMake(local, 1), &utf16idx);
            CFIndex utf16len = str ? CFStringGetLength(str) : 0;
            if (utf16idx < 0) utf16idx = 0;
            if (utf16idx > utf16len) utf16idx = utf16len;
            CFIndex used = 0;
            if (str) {
                CFStringGetBytes(str, CFRangeMake(0, utf16idx), kCFStringEncodingUTF8,
                                 0, false, NULL, 0, &used);
            }
            out.codepoint = lxpf_utf8_decode((const unsigned char*)text, len, (int64_t)used);
            out.cluster = (uint32_t)used;
            out.x_advance = (int32_t)(adv.width * 64.0 + (adv.width >= 0 ? 0.5 : -0.5));
            out.y_advance = (int32_t)(adv.height * 64.0);
            out.x_offset = 0;
            out.y_offset = 0;
            break;
        }
        flat += gcount;
    }
    CFRelease(line);
    if (str) CFRelease(str);
#else
    (void)font; (void)text; (void)len; (void)index;
#endif
    return out;
}

/* 把文本光栅化成 8-bit alpha 覆盖位图（行主序、自上而下，每像素 0-255）。
 * size_26_6 <= 0 用字体加载时的字号（12pt），否则按 26.6 定点像素缩放。
 * 基线放在 (0, height - ascent)，超出位图的部分裁剪；out 先清零。
 * out_len 必须 >= width * height，否则返回 -1。 */
int32_t lxpf_font_rasterize(void* font, const char* text, int64_t len,
                            int32_t size_26_6, uint8_t* out, int64_t out_len,
                            int32_t width, int32_t height) {
#ifdef __APPLE__
    if (!font || !text || !out || width <= 0 || height <= 0) return -1;
    if (out_len < (int64_t)width * (int64_t)height) return -1;
    memset(out, 0, (size_t)width * (size_t)height);
    CTFontRef drawFont = (CTFontRef)font;
    CTFontRef temp = NULL;
    if (size_26_6 > 0) {
        CGFloat sz = (CGFloat)size_26_6 / 64.0;
        temp = CTFontCreateCopyWithAttributes((CTFontRef)font, sz, NULL, NULL);
        if (temp) drawFont = temp;
    }
    CTLineRef line = lxpf_make_line((void*)drawFont, text, len, NULL);
    if (temp) CFRelease(temp);
    if (!line) return -1;
    CGFloat ascent, descent, leading;
    CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
    CGColorSpaceRef gray = CGColorSpaceCreateDeviceGray();
    CGContextRef ctx = CGBitmapContextCreate(out, (size_t)width, (size_t)height, 8,
                                             (size_t)width, gray, kCGImageAlphaOnly);
    CGColorSpaceRelease(gray);
    if (!ctx) { CFRelease(line); return -1; }
    CGContextSetShouldAntialias(ctx, true);
    CGContextSetAllowsAntialiasing(ctx, true);
    CGContextSetTextDrawingMode(ctx, kCGTextFill);
    CGContextSetGrayFillColor(ctx, 1.0, 1.0);
    CGContextSetTextPosition(ctx, 0.0, (CGFloat)height - ascent);
    CTLineDraw(line, ctx);
    CGContextRelease(ctx);
    CFRelease(line);
    return 0;
#else
    (void)font; (void)text; (void)len; (void)size_26_6; (void)out; (void)out_len;
    (void)width; (void)height;
    return -1;
#endif
}

/* 把文本光栅化成 RGBA 预乘覆盖位图（行主序、自上而下，每像素 R,G,B,A）。
 * 与 lxpf_font_rasterize 口径一致，但使用 kCGImageAlphaPremultipliedLast 设备 RGB 上下文，
 * 使 CoreText 的彩色 emoji（如 ✅）保留真实颜色；out_len 须 >= width * height * 4。 */
int32_t lxpf_font_rasterize_rgba(void* font, const char* text, int64_t len,
                                 int32_t size_26_6, uint8_t* out, int64_t out_len,
                                 int32_t width, int32_t height) {
#ifdef __APPLE__
    if (!font || !text || !out || width <= 0 || height <= 0) return -1;
    if (out_len < (int64_t)width * (int64_t)height * 4) return -1;
    memset(out, 0, (size_t)width * (size_t)height * 4);
    CTFontRef drawFont = (CTFontRef)font;
    CTFontRef temp = NULL;
    if (size_26_6 > 0) {
        CGFloat sz = (CGFloat)size_26_6 / 64.0;
        temp = CTFontCreateCopyWithAttributes((CTFontRef)font, sz, NULL, NULL);
        if (temp) drawFont = temp;
    }
    CTLineRef line = lxpf_make_line((void*)drawFont, text, len, NULL);
    if (temp) CFRelease(temp);
    if (!line) return -1;
    CGFloat ascent, descent, leading;
    CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
    CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(out, (size_t)width, (size_t)height, 8,
                                             (size_t)width * 4, rgb,
                                             (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    if (!ctx) { CFRelease(line); return -1; }
    CGContextSetShouldAntialias(ctx, true);
    CGContextSetAllowsAntialiasing(ctx, true);
    CGContextSetTextDrawingMode(ctx, kCGTextFill);
    CGContextSetGrayFillColor(ctx, 1.0, 1.0);
    CGContextSetTextPosition(ctx, 0.0, (CGFloat)height - ascent);
    CTLineDraw(line, ctx);
    CGContextRelease(ctx);
    CFRelease(line);
    return 0;
#else
    (void)font; (void)text; (void)len; (void)size_26_6; (void)out; (void)out_len;
    (void)width; (void)height;
    return -1;
#endif
}

/* ========== 剪贴板 ========== */

#ifdef __APPLE__
/* 动态缓冲：lx 侧 lx_ffi_str_cstr 会立刻深拷贝，调用方不 free（下次读覆盖）。 */
static char* g_clip_buf = NULL;
static size_t g_clip_cap = 0;
#define LXPF_CLIP_MAX (16u * 1024u * 1024u)

static const char* lxpf_clip_store(const char* src, size_t len) {
    if (len > LXPF_CLIP_MAX) len = LXPF_CLIP_MAX;
    if (len + 1 > g_clip_cap) {
        size_t cap = 4096;
        while (cap < len + 1) cap *= 2;
        char* next = (char*)realloc(g_clip_buf, cap);
        if (!next) {
            if (!g_clip_buf || g_clip_cap == 0) return NULL;
            len = g_clip_cap - 1;
        } else {
            g_clip_buf = next;
            g_clip_cap = cap;
        }
    }
    if (len > 0) memcpy(g_clip_buf, src, len);
    g_clip_buf[len] = 0;
    return g_clip_buf;
}
#endif

const char* lxpf_clipboard_read(void) {
#ifdef __APPLE__
    Class pbClass = objc_getClass("NSPasteboard");
    SEL sel_general = sel_registerName("generalPasteboard");
    id pasteboard = ((id(*)(Class, SEL))objc_msgSend)(pbClass, sel_general);
    Class strClass = objc_getClass("NSString");
    SEL sel_strUTF8 = sel_registerName("stringWithUTF8String:");
    id typeStr = ((id(*)(Class, SEL, const char*))objc_msgSend)(
        strClass, sel_strUTF8, "public.utf8-plain-text");
    SEL sel_stringForType = sel_registerName("stringForType:");
    id str = ((id(*)(id, SEL, id))objc_msgSend)(pasteboard, sel_stringForType, typeStr);
    if (!str) return NULL;
    SEL sel_utf8 = sel_registerName("UTF8String");
    const char* result = ((const char*(*)(id, SEL))objc_msgSend)(str, sel_utf8);
    if (!result) return NULL;
    return lxpf_clip_store(result, strlen(result));
#else
    return NULL;
#endif
}

int32_t lxpf_clipboard_write(const char* text, int64_t text_len) {
#ifdef __APPLE__
    if (!text || text_len < 0) return -1;
    Class pbClass = objc_getClass("NSPasteboard");
    SEL sel_general = sel_registerName("generalPasteboard");
    id pasteboard = ((id(*)(Class, SEL))objc_msgSend)(pbClass, sel_general);
    SEL sel_clear = sel_registerName("clearContents");
    ((id(*)(id, SEL))objc_msgSend)(pasteboard, sel_clear);
    Class strClass = objc_getClass("NSString");
    SEL sel_alloc = sel_registerName("alloc");
    id str = ((id(*)(Class, SEL))objc_msgSend)(strClass, sel_alloc);
    SEL sel_init = sel_registerName("initWithBytes:length:encoding:");
    str = ((id(*)(id, SEL, const void*, NSUInteger, NSUInteger))objc_msgSend)(
        str, sel_init, (const void*)text, (NSUInteger)text_len, (NSUInteger)4);
    if (!str) return -1;
    SEL sel_strUTF8 = sel_registerName("stringWithUTF8String:");
    id typeStr = ((id(*)(Class, SEL, const char*))objc_msgSend)(
        strClass, sel_strUTF8, "public.utf8-plain-text");
    SEL sel_setForType = sel_registerName("setString:forType:");
    BOOL ok = ((BOOL(*)(id, SEL, id, id))objc_msgSend)(
        pasteboard, sel_setForType, str, typeStr);
    SEL sel_release = sel_registerName("release");
    ((void(*)(id, SEL))objc_msgSend)(str, sel_release);
    return ok ? 0 : -1;
#else
    (void)text; (void)text_len;
    return -1;
#endif
}

/* ========== 文件对话框 ========== */

#ifdef __APPLE__
/* 静态路径缓冲（lx 侧立即深拷贝，调用方不 free）。 */
static char g_dialog_buf[4096];

static const char* lxpf_store_path(const char* path) {
    if (!path) return NULL;
    size_t len = strlen(path);
    if (len >= sizeof(g_dialog_buf)) len = sizeof(g_dialog_buf) - 1;
    memcpy(g_dialog_buf, path, len);
    g_dialog_buf[len] = 0;
    return g_dialog_buf;
}
#endif

const char* lxpf_file_dialog_open(void) {
#ifdef __APPLE__
    Class panelClass = objc_getClass("NSOpenPanel");
    SEL sel_openPanel = sel_registerName("openPanel");
    id panel = ((id(*)(Class, SEL))objc_msgSend)(panelClass, sel_openPanel);
    SEL sel_runModal = sel_registerName("runModal");
    NSInteger result = ((NSInteger(*)(id, SEL))objc_msgSend)(panel, sel_runModal);
    if (result != 1) return NULL;
    SEL sel_URL = sel_registerName("URL");
    id url = ((id(*)(id, SEL))objc_msgSend)(panel, sel_URL);
    if (!url) return NULL;
    SEL sel_fileRep = sel_registerName("fileSystemRepresentation");
    const char* path = ((const char*(*)(id, SEL))objc_msgSend)(url, sel_fileRep);
    if (!path) return NULL;
    return lxpf_store_path(path);
#else
    return NULL;
#endif
}

/* 仅选择文件夹的打开面板（用于项目切换）。 */
const char* lxpf_folder_dialog_open(void) {
#ifdef __APPLE__
    Class panelClass = objc_getClass("NSOpenPanel");
    SEL sel_openPanel = sel_registerName("openPanel");
    id panel = ((id(*)(Class, SEL))objc_msgSend)(panelClass, sel_openPanel);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(panel, sel_registerName("setCanChooseDirectories:"), YES);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(panel, sel_registerName("setCanChooseFiles:"), NO);
    ((void(*)(id, SEL, BOOL))objc_msgSend)(panel, sel_registerName("setAllowsMultipleSelection:"), NO);
    SEL sel_runModal = sel_registerName("runModal");
    NSInteger result = ((NSInteger(*)(id, SEL))objc_msgSend)(panel, sel_runModal);
    if (result != 1) return NULL;
    SEL sel_URL = sel_registerName("URL");
    id url = ((id(*)(id, SEL))objc_msgSend)(panel, sel_URL);
    if (!url) return NULL;
    SEL sel_fileRep = sel_registerName("fileSystemRepresentation");
    const char* path = ((const char*(*)(id, SEL))objc_msgSend)(url, sel_fileRep);
    if (!path) return NULL;
    return lxpf_store_path(path);
#else
    return NULL;
#endif
}

/* 当前进程可执行文件路径（用于以新工作区打开新窗口）。 */
/* 用当前可执行文件重新启动一个新进程：fork 后子进程 setsid + execv，父进程立即返回子进程 pid。
 * 成功返回 pid（>0），失败返回 -1 并把原因写入 g_proc_err。 */
int64_t lxpf_proc_restart_self(const LxpfStrView* argv, int64_t argc) {
    char exe[4096];
    exe[0] = '\0';
#if defined(__APPLE__)
    uint32_t size = sizeof(exe);
    if (_NSGetExecutablePath(exe, &size) != 0) {
        snprintf(g_proc_err, sizeof(g_proc_err), "restart: 无法定位当前可执行文件");
        return -1;
    }
    char resolved[4096];
    if (realpath(exe, resolved)) {
        memcpy(exe, resolved, sizeof(exe));
    }
#elif defined(__linux__)
    ssize_t n = readlink("/proc/self/exe", exe, sizeof(exe) - 1);
    if (n <= 0) {
        snprintf(g_proc_err, sizeof(g_proc_err), "restart: 无法定位当前可执行文件");
        return -1;
    }
    exe[n] = '\0';
#else
    (void)argv; (void)argc;
    snprintf(g_proc_err, sizeof(g_proc_err), "restart: 当前平台不支持");
    return -1;
#endif
    if (!argv || argc < 0 || argc > 250) {
        snprintf(g_proc_err, sizeof(g_proc_err), "restart: 参数非法");
        return -1;
    }
    char** args = (char**)calloc((size_t)argc + 2, sizeof(char*));
    if (!args) {
        snprintf(g_proc_err, sizeof(g_proc_err), "restart: 内存不足");
        return -1;
    }
    args[0] = strdup(exe);
    if (!args[0]) {
        free(args);
        snprintf(g_proc_err, sizeof(g_proc_err), "restart: 内存不足");
        return -1;
    }
    for (int64_t i = 0; i < argc; i++) {
        if (!argv[i].data || argv[i].len < 0) {
            snprintf(g_proc_err, sizeof(g_proc_err), "restart: 参数 %lld 非法", (long long)i);
            for (int64_t j = 0; j <= i; j++) free(args[j]);
            free(args);
            return -1;
        }
        args[i + 1] = (char*)malloc((size_t)argv[i].len + 1);
        if (!args[i + 1]) {
            snprintf(g_proc_err, sizeof(g_proc_err), "restart: 内存不足");
            for (int64_t j = 0; j <= i; j++) free(args[j]);
            free(args);
            return -1;
        }
        if (argv[i].len > 0) memcpy(args[i + 1], argv[i].data, (size_t)argv[i].len);
        args[i + 1][argv[i].len] = '\0';
    }
    args[argc + 1] = NULL;
    fflush(NULL);
    pid_t pid = fork();
    if (pid < 0) {
        snprintf(g_proc_err, sizeof(g_proc_err), "restart: fork 失败");
        for (int64_t i = 0; i <= argc; i++) free(args[i]);
        free(args);
        return -1;
    }
    if (pid == 0) {
#ifndef _WIN32
        setsid();
        lxpf_child_reset_signals();
#endif
        execv(exe, args);
        _exit(127);
    }
    for (int64_t i = 0; i <= argc; i++) free(args[i]);
    free(args);
    g_proc_err[0] = '\0';
    return (int64_t)pid;
}

const char* lxpf_proc_current_exe(void) {
#if defined(__APPLE__)
    uint32_t size = 0;
    _NSGetExecutablePath(NULL, &size);
    if (size == 0 || size > 4096) return NULL;
    char buf[4096];
    if (_NSGetExecutablePath(buf, &size) != 0) return NULL;
    buf[sizeof(buf) - 1] = 0;
    return lxpf_store_path(buf);
#elif defined(__linux__)
    char buf[4096];
    ssize_t n = readlink("/proc/self/exe", buf, sizeof(buf) - 1);
    if (n <= 0) return NULL;
    buf[n] = 0;
    static char g_exe_buf[4096];
    size_t len = (size_t)n;
    if (len >= sizeof(g_exe_buf)) len = sizeof(g_exe_buf) - 1;
    memcpy(g_exe_buf, buf, len);
    g_exe_buf[len] = 0;
    return g_exe_buf;
#else
    return NULL;
#endif
}

const char* lxpf_file_dialog_save(void) {
#ifdef __APPLE__
    Class panelClass = objc_getClass("NSSavePanel");
    SEL sel_savePanel = sel_registerName("savePanel");
    id panel = ((id(*)(Class, SEL))objc_msgSend)(panelClass, sel_savePanel);
    SEL sel_runModal = sel_registerName("runModal");
    NSInteger result = ((NSInteger(*)(id, SEL))objc_msgSend)(panel, sel_runModal);
    if (result != 1) return NULL;
    SEL sel_URL = sel_registerName("URL");
    id url = ((id(*)(id, SEL))objc_msgSend)(panel, sel_URL);
    if (!url) return NULL;
    SEL sel_fileRep = sel_registerName("fileSystemRepresentation");
    const char* path = ((const char*(*)(id, SEL))objc_msgSend)(url, sel_fileRep);
    if (!path) return NULL;
    return lxpf_store_path(path);
#else
    return NULL;
#endif
}

/* ========== 无障碍 ========== */

typedef struct PlatformA11yNode {
    uint32_t role;
    uint32_t states;
} PlatformA11yNode;

#define LXPF_A11Y_MAX 256
#ifdef __APPLE__
static PlatformA11yNode g_a11y_nodes[LXPF_A11Y_MAX];
static int64_t g_a11y_count = 0;
#endif

/* 与 lx 生成 C 的 ABI 一致：(nodes.data, nodes.len, count)。 */
int32_t lxpf_a11y_register(const PlatformA11yNode* nodes, int64_t len, int64_t count) {
#ifdef __APPLE__
    if (count < 0 || count > len || count > LXPF_A11Y_MAX) return -1;
    if (count > 0 && !nodes) return -1;
    for (int64_t i = 0; i < count; i++) g_a11y_nodes[i] = nodes[i];
    g_a11y_count = count;
    return 0;
#else
    (void)nodes; (void)len; (void)count;
    return -1;
#endif
}

int32_t lxpf_a11y_focus(int32_t index) {
#ifdef __APPLE__
    if (index < 0 || (int64_t)index >= g_a11y_count) return -1;
    return 0;
#else
    (void)index;
    return -1;
#endif
}

/* OS 级沙箱类型：1 = macOS sandbox-exec 可用，0 = 无（Linux/Windows 后续可接对应机制）。
 * 仅检查二进制存在不够：macOS 26 起 sandbox-exec 对未授权调用直接
 * `sandbox_apply: Operation not permitted`（退出码 71）。首次调用时用最小策略实跑一次
 * `true` 探活并缓存结果，不可用时让插件走无沙箱路径，而不是全部启动即崩溃。 */
int lxpf_proc_sandbox_kind(void) {
#ifdef __APPLE__
    static int cached = -1;
    if (cached >= 0) {
        return cached;
    }
    cached = 0;
    if (access("/usr/bin/sandbox-exec", X_OK) != 0) {
        return cached;
    }
    pid_t pid = fork();
    if (pid == 0) {
        int devnull = open("/dev/null", O_RDWR);
        if (devnull >= 0) {
            dup2(devnull, 0);
            dup2(devnull, 1);
            dup2(devnull, 2);
            if (devnull > 2) {
                close(devnull);
            }
        }
        char* const argv_child[] = {
            (char*)"/usr/bin/sandbox-exec",
            (char*)"-p",
            (char*)"(version 1)(allow default)",
            (char*)"/usr/bin/true",
            NULL
        };
        execv("/usr/bin/sandbox-exec", argv_child);
        _exit(127);
    }
    if (pid > 0) {
        int st = 0;
        while (waitpid(pid, &st, 0) < 0 && errno == EINTR) {
        }
        if (WIFEXITED(st) && WEXITSTATUS(st) == 0) {
            cached = 1;
        }
    }
    return cached;
#else
    return 0;
#endif
}

/* 返回路径的绝对规范形式（写入静态缓冲；失败时原样返回）。 */
const char* lxpf_proc_abs_path(const char* path) {
    static char g_abs_buf[4096];
#ifndef _WIN32
    if (path && realpath(path, g_abs_buf)) {
        return g_abs_buf;
    }
#endif
    return path ? path : "";
}
