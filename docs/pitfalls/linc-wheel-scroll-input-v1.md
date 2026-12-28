# Linc 滚轮速度偏慢、慢滚无反应：沿用了旧的 12px 离散取整口径

- **现象**：快速滚轮一格在 Winc 可翻 50~70 行，Linc 仅 7~8 行；缓慢滚轮在 Linc 编辑区/文件树完全不动。
- **根因**：`app.lx` 非精确滚轮先调 `event_scroll_delta` 把 `NSEvent.scrollingDeltaY` 四舍五入成整数，再经 `discrete_scroll_lines(delta / 12 + 1)` 换算。macOS 传统鼠标滚轮 `scrollingDeltaY` 是系统已按速度放大的 `LineDelta`（快滚可达十几二十格），慢滚则可能小于 0.5，取整后变 0；且每 12 格才折 1 步、每步只走 15.6/24px，速度被双重压低。触控板精确滚动按 12px 折一行再乘 24px，也比手指实际位移慢约 2 倍。
- **对照 Winc 上游**（`DEEIX-AI/Winc` `crates/winc-app/src/app/scroll/wheel.rs`）：`LineDelta` 每格 `WHEEL_LINES=3` 行，距离 `3 * line_height` 逻辑像素，Alt 乘 `FAST_WHEEL=5`，横向每格 3 个字符宽；`PixelDelta`（`hasPreciseScrollingDeltas=true`）按逻辑像素 1:1，不再折行。macOS `NSEvent.scrollingDeltaY` 与 winit 的 `LineDelta`/`PixelDelta` 数值同源，Linc 直接读取 `event_scroll_dy` 即可。
- **修复**：
  1. `packages/linc/scroll.lx` 用 `wheel_scroll_px(dy, precise, line_h, fast)`：精确 `-dy`；非精确 `-dy * WHEEL_LINES * line_h`（Alt 再 ×5），正数向下。
  2. `ScrollAccumulator::push_px` 累积小数逻辑像素，满 1px 输出整数步并保留余量，反向清旧方向余量；慢滚不再被取整吞掉。
  3. `app.lx` 侧栏与编辑区共用同一像素步长（Winc 全区域按同一逻辑像素距离滚动），不再用 `lines * SIDEBAR_ITEM_H`；Shift+滚轮横向每格 3 字符宽，横向触控/横向轮按主方向 1:1；终端仍按行步进并带小数累积。
- **验证**：`interaction_check::check_scroll_and_clipboard_classification` 断言精确 1:1、1 格=46.8px（3 行）、20 格=936px（60 行）、Alt 5 倍、横向 3 字符宽、0.4px×3 累积为 1px 与反向清余量；`interaction_check=ok`、`lx check packages/linc` 43 通过。
- **教训**：滚动输入要保留设备原始浮点单位并区分 `LineDelta`（格）与 `PixelDelta`（像素），不要在中途四舍五入；对传统鼠标滚轮以系统加速后的格数为准，不自行再除以像素阈值。
