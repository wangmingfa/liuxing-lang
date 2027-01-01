# lxui 渲染对拍（阶段 1 验收）

把 lxui 仓库 `examples/png_demo/main.lx` 的 160×120 场景用 cpui-render 原样画一遍
（`scene.rs`），再与 lxui 的输出 PNG 逐像素比较（`check.py`）。

> 本工具是依赖上游 Rust crate `cpui-render` 的开发期参考对拍程序，放在 Rust 主仓库
> `tools/lxui-parity/`；lxui 仓库自身保持纯 lx（仅底层 C FFI 适配层）。

## 运行

```sh
cargo build -p lx
CPUI_REF=/tmp/cpui-ref sh tools/lxui-parity/parity.sh
```

- `LXUI_ROOT` 指向 lxui 仓库（默认 `../lxui`）；
- `LX` 可指定已构建的 `lx` 二进制；`CPUI_REF` 指向 cpui 参考仓库（默认 `/tmp/cpui-ref`）；
- `LXUI_PARITY_TARGET_DIR` 可复用 cpui 侧 cargo target 缓存；
- 结果直接打印统计，PASS 时退出码 0。

## 容差口径

- 尺寸一致；
- 参考帧里 3×3 邻域纯色的非边界像素必须逐字节一致；
- 边界抗锯齿像素允许覆盖差异：差异像素占比 ≤ 2%，最大通道差 ≤ 32。

当前基线（2026-12-18）：19200 像素中 249 个差异（1.30%），最大通道差 22，非边界差异 0。
差异全部落在圆角矩形、圆、圆头线段、三角形路径的抗锯齿边缘；矩形、半透明叠加、
合成块与所有内部像素逐字节一致。
