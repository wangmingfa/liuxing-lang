#include <stdint.h>
#include <stdio.h>
#include <string.h>

// Linc 插件 JSON-RPC 帧的原始 stdin/stdout I/O（不经过 lx 的 println 缓冲）。
int64_t lxplug_stdin_read(uint8_t *buf, int64_t len) {
    if (len <= 0) {
        return 0;
    }
    return (int64_t)fread(buf, 1, (size_t)len, stdin);
}

int64_t lxplug_stdin_readline(uint8_t *buf, int64_t cap) {
    if (cap <= 1) {
        return 0;
    }
    if (fgets((char *)buf, (int)cap, stdin) == NULL) {
        return -1;
    }
    return (int64_t)strlen((char *)buf);
}

int64_t lxplug_stdout_write(const uint8_t *buf, int64_t len) {
    if (len > 0) {
        (void)fwrite(buf, 1, (size_t)len, stdout);
    }
    (void)fflush(stdout);
    return len;
}
