#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* 例子用的最小二进制写文件 shim（lxui 库本身保持纯 lx，不依赖本文件）。
   lx 的 str 形参按 (const char *data, int64_t len) 借入，不保证 NUL 结尾。 */
int32_t lxui_write_bytes(const char *path, int64_t path_len, const uint8_t *data, int64_t len) {
    char *p = (char *)malloc((size_t)path_len + 1);
    if (!p) return 1;
    if (path_len > 0) memcpy(p, path, (size_t)path_len);
    p[path_len] = '\0';
    FILE *f = fopen(p, "wb");
    free(p);
    if (!f) return 2;
    size_t n = fwrite(data, 1, (size_t)len, f);
    int ok_close = fclose(f) == 0;
    if (n != (size_t)len || !ok_close) return 3;
    return 0;
}
