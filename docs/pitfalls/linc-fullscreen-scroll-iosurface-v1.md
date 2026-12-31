# Linc 全屏编辑区滚动卡顿：整帧 CGImage 上传改为双缓冲 IOSurface

## 现象

Linc 窗口较小时滚动正常，进入全屏（Studio Display 2560×1440@2x，物理 5120×2880）后编辑区滚动特别卡、不跟手。

## 根因

`render_frame_cached` 的 damage 绘制在全屏滚动时只重绘编辑器脏矩形（实测 5–7ms），但 `lxpf_present_frame` 每帧把整张 5120×2880 RGBA 位图包成 `CGImage` 再 `setContents:`。Retina 全屏下 CoreAnimation 在主线程同步拷贝/上传约 59MB，实测 `setContents` 单次约 43ms，加渲染后帧耗时超过 50ms（约 18 FPS），窗口小则按面积线性下降。

## 修复

`packages/lxpf/ffi/platform.c` 的 `lxpf_present_frame` 增加 macOS 快路径：

- 按窗口尺寸为每个 `LxpfWinState` 缓存两张 `IOSurface`（`'RGBA'`，与 lxui 位图字节序一致），通过 `dlopen/dlsym` 动态加载 IOSurface，避免所有直接编译 `platform.c` 的包增加链接参数。
- 每帧锁后缓冲，整帧 `memcpy` 到位图表面（全屏约 1–3ms 总耗时），解锁后作为 `CALayer.contents` 提交；前后缓冲交替，避免 CPU 改写正在显示的表面导致撕裂。
- 窗口尺寸变化时重建缓存；I/O 失败或系统没有 IOSurface 时回退原 CGImage 路径；`lxpf_release_state` 中释放表面并清空 layer contents。
- 修复前按实测单帧 present 43ms 推算约 18 FPS；修复后 2560×1327@2x 大窗口持续注入 60Hz 滚轮时 HUD 实测 61 FPS。

## 注意

- `present_region_rgba` 局部覆盖子层仍保留原逻辑；下一次整帧 present 会清理覆盖层并切到新的 IOSurface。
- 全屏双缓冲 IOSurface 额外占用约 2×59MB 显存/共享内存（加上 lx 位图共约 177MB）。
