# Linc 滚轮滚动帧率优化 v2（60 FPS）

## 现象
编辑区用滚轮频繁上下滚动时手感不跟手，HUD 只有 20 多 FPS。

## 根因与修复
1. **重复帧**：滚轮事件与紧随其后的 glide tick 各渲染一次，且事件处理后无条件 `redraw`。改为 glide 只在真正推进时渲染，非 precise 滚轮首事件延迟到 tick 出帧，并移除运行时事件后的强制渲染。
2. **整帧位图 clone**：每帧 `render_custom` 返回新 Bitmap 再 clone 整窗。新增 `render_custom_into`，运行时持久持有 `frame_bmp` 原地渲染，送帧直接读取其像素。
3. **macOS 送帧 ICC 转换**：`lxpf_present_frame` 用 `CGColorSpaceCreateDeviceRGB()` 建图，与窗口色彩空间不一致，CoreAnimation 提交时每帧对整张位图做 vImage 色彩转换。改为取窗口 `colorSpace`，并去掉多余的 `setNeedsDisplay:`。
4. **字形缓存线性查找**：每字素两次线性扫描字形/尺寸缓存。改为 `Map<i64, i32>` 复合键索引，缓存增删时重建索引。
5. **富文本逐字素重复计算**：`first_codepoint` 对单 ASCII 字符也走 `chars()`；`squeeze_between` 每字素被调用两次并与 `kern_between` 重复扫描 kern 表；LTR 快路径为背景重复计算右边界。增加 ASCII 首码点快路径、码点口径 `codepoint_advance`/`squeeze_between_cp`/`kern_between_cp`，LTR 下非末字素直接复用推进后的 `pen_x` 作为右边界。
6. **零等待帧调度**：`wait_ms == 0` 时不再调用 `wait_event(window, 0)`，改用 `poll_event(window)` 避免额外 runloop 轮询开销。
7. **C 绘制内核**：纯色/半透明填充与 1:1 字形 alpha 混合下沉到 C（`paint_kernel.c`）。

## 验证
正确完整文本渲染下持续滚轮滚动，HUD 稳定 65–69 FPS（avgslot ≈ 11–12ms）；`@platform linc` 快检全绿。
