# lxui FFI 切片参数 ABI 不匹配导致位图裁剪崩溃

## 现象

点击 Linc 侧栏折叠按钮后应用立即闪退；崩溃报告栈顶为
`lxui_crop_rgba` → `_platform_memmove` / `memmove`，由
`linc_render_custom_into` 的侧栏开合快速帧路径调用 `bitmap_crop_rgba` 触发。

## 原因

lx 的 `extern fn` 中使用 `#[ffi(..., borrow = ["dst", "src"])]` 且形参为
`&mut [u8]` / `&[u8]` 时，C ABI 会为每个切片展开成 `(data, int64_t len)` 两个参数：

```c
void lxui_crop_rgba(uint8_t *dst, int64_t dst_len,
                    int32_t dw, int32_t dh,
                    const uint8_t *src, int64_t src_len,
                    int32_t src_stride, int32_t sx, int32_t sy);
```

但 `packages/lxui/ffi/hot_abi.c` 里的实现仍是旧版 7 参数签名
（`dst, dw, dh, src, src_stride, sx, sy`），少了两个长度参数。调用时寄存器/栈实参
整体错位：`dw` 实际收到 `dst_len`（整张位图字节数），`dh` 收到真实 `dw`，`src`
指针收到 `dh` 整数等，最终 `memcpy` 按巨大长度从无效地址读取而 SIGSEGV。

同文件里 `lxui_copy_bytes` 已经是匹配切片 ABI 的 4 参数签名，所以 `bitmap_clone`
一直正常；只有 `lxui_crop_rgba` 漏改，并且只在侧栏动画快速帧路径触发，之前未被测试覆盖。

## 教训

1. 给 `extern fn` 加/改 `&[u8]` 参数时，必须对照生成的 C 声明（可用
   `lx build ... --c /tmp/out.c` 后 grep 函数原型）确认 C 实现参数列表完全一致，
   切片参数要带 `int64_t` 长度。
2. C 实现不要假设传入指针/长度一定合法，至少校验 `dst_len`/`src_len`/stride/偏移，
   避免 ABI 或调用方出错时直接越界。
3. 新增 FFI 快路径后要有覆盖测试；`stage8_render_baseline` 用真实 `lxui_crop_rgba`
   调用同时验证像素对齐与越界保护。
