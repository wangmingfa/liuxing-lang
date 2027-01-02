# 踩坑与优化记录

这个目录专门记录项目里**真实踩过的坑、做过的性能优化、验证过的失败尝试**，与 `design/` 和 `tutorial/` 分开：

- `design/` 记「设计口径与决策」；
- `tutorial/` 教「语言怎么用」；
- `pitfalls/` 记「为什么慢、为什么坏、怎么改、哪些改法没用」。

## 写法约定

- 文件命名：`<主题>-v1.md`（如 `benchmark性能优化-v1.md`）；同一主题有后续大版本时再开 `-v2.md`，不直接覆盖旧结论。
- 每篇至少写清：
  1. **背景与验收目标**：要解决的问题、目标数字或行为；
  2. **测量/复现口径**：命令、参数、提交号、机器负载等会影响结论的条件；
  3. **现象与证据**：基准数据、生成的 C/汇编、日志或测试失败信息；
  4. **根因**：区分语言语义、代码生成、运行时/GC、基准口径等不同层次；
  5. **改动与效果**：改了哪些函数/模板，前后对比是多少；
  6. **失败尝试与边界**：试过但无效或有害的方案，避免下一个人重复踩；
  7. **后续可复用清单**：下次遇到同类问题的检查顺序。
- 结论必须能由仓库里的代码或可复现命令支撑；不确定的推测要明确标成「待验证」，不要写成事实。
- 这里记录的是实践记录，不是规范示例；代码片段仅用于说明，不纳入 `docs/tutorial/` 与 `docs/design/` 的 `lx check --verify-output` 门禁（该门禁只校验教程与设计稿代码块）。

## 文档索引

- [benchmark性能优化-v1.md](benchmark性能优化-v1.md)：24 项四语 benchmark 相对 Rust 压到 10% 以内的根因、优化、失败尝试与验证记录。
- [linc-dock-activation-v1.md](linc-dock-activation-v1.md)：Linc 点 Dock 图标回到前台延迟约 1 秒——`[NSApp activate]` 协作式激活的延迟与改用 `activateIgnoringOtherApps:` 的验证记录。
- [linc-dock-activation-v2.md](linc-dock-activation-v2.md)：Linc 点 Dock 图标回到前台延迟约 1 秒的真正根因——事件循环丢弃 AppKit 激活事件（type 13/14），需交回 `[NSApp sendEvent:]`；含日志证据与 opt-in 调试日志用法。
- [linc-window-edge-resize-v1.md](linc-window-edge-resize-v1.md)：Linc 窗口边缘有缩放光标却拖不动——chrome 事件分流按内容视图 frame 判定，把 `NSThemeFrame` 的约 4pt 缩放热区吞成内容区事件；改用 `NSThemeFrame hitTest:`。
- [linc-window-resize-live-v1.md](linc-window-resize-live-v1.md)：Linc 拖动窗口尺寸时内容被拉伸/压缩——AppKit live-resize 跟踪循环阻塞宿主事件循环 + layer `contentsGravity="resize"` 拉伸旧帧；改为平台自跟踪边缘拖动、每步投递 `EVENT_RESIZE` 实时重绘，改 frame 前切 `topLeft`。
- [linc-window-resize-live-v2.md](linc-window-resize-live-v2.md)：Find in Files 浮窗打开时拖动窗口缩放不到 20fps——全量重绘 44ms 的分解（面板圆角边框 `fill_path` 100ms+、字体行重绘）与两层修复：等圆角描边改四边矩形+SDF 四角快路径、拖动期间由平台拉伸上一帧并延迟到松手补最终帧；单帧绘制 239ms→22ms。**2026-12-30 回归修正**：拉伸策略导致调整窗口时整个界面变形，已恢复 `topLeft` 不拉伸 + `EVENT_RESIZE` 逐帧实时重排重绘，保留圆角描边快路径。
- [benchmark性能优化-v2.md](benchmark性能优化-v2.md)：四语 24 项 benchmark 相对 Rust/Go/MoonBit 全部压到 +10% 以内——`-std=c11` 循环自动展开、堆排洞式下滤统一、GC 提前摘根的后缀分配门控与验证记录。- [linc-scrollbar-drag-latency-v1.md](linc-scrollbar-drag-latency-v1.md)：Linc 滚动条/选区拖拽滞后——单帧重绘约 82ms 时 AppKit 连续拖动事件逐条处理造成队列积压；在 lxpf 事件源合并同类运动事件只保留最新位置。
- [linc-immersive-titlebar-v1.md](linc-immersive-titlebar-v1.md)：Linc 用 NSFullSizeContentView + 透明标题栏/隐藏标题/去掉分隔线实现沉浸式交通灯；顶栏自绘折叠按钮、标签胶囊与 `+`，窗口拖动走显式 `window_begin_drag`（performWindowDragWithEvent:），记录 main_row 滚动条浮层 y 偏移与不启用 movableByWindowBackground 等坑。
- [linc-paint-partial-repaint-v1.md](linc-paint-partial-repaint-v1.md)：Linc 每帧慢帧（125~164ms、侧栏 368x1086 每帧离屏图层）的根因与修复——damage 只判定不裁剪导致整树重绘、裁剪容器无条件走图层；引入 Bitmap 裁剪、clip 直绘快路径、子树裁剪与脏矩形局部重绘，并补齐 look 哈希与覆盖层 ink。
- [linc-traffic-light-align-v1.md](linc-traffic-light-align-v1.md)：Linc 顶栏交通灯比折叠按钮高 4pt——AppKit 标准按钮在未翻转的 `NSTitlebarView` 坐标系里（y 向上）、窗口缩放/全屏/激活后会被 AppKit 重排回默认位置；改为顶坐标换算 + 保存布局并在回调里重应用，同时在 `lxui::window_chrome` 暴露自定义布局 API。
- [linc-traffic-light-align-v2.md](linc-traffic-light-align-v2.md)：Linc island 布局后顶栏左侧（交通灯/折叠按钮/EXPLORER）仍按窗口顶 `CHROME_H/2=18` 居中、右侧标签胶囊中心为 24，折叠侧栏后错位 6pt；新增 `chrome_center_y()=24` 统一渲染、命中与原生交通灯布局。
- [linc-glyph-scaled-cache-family-v1.md](linc-glyph-scaled-cache-family-v1.md)：Linc 等宽 `i`/`l` 显示成实心高亮条——字形预缩放缓存键只有（码点, 字号桶），UI SF Pro 字形被等宽 SF Mono 复用；补 family/weight/italic 键、覆盖注册/淘汰/清空失效与斜体快路径门控。
- [lxpf-objc-msg-send-stret-v1.md](lxpf-objc-msg-send-stret-v1.md)：lxpf macOS 在 x86_64 上一创建窗口就崩（`unrecognized selector` / SIGSEGV）——15 处 `CGRect`（32 字节）返回值误用 `objc_msgSend` 而非 `objc_msgSend_stret`；统一收进 `lxpf_msg_rect`，附台前调度导致初始窗口 x 偏移的环境说明。
- [lx-cache-cdc-rt-v1.md](lx-cache-cdc-rt-v1.md)：lx 编译缓存减占用——整段 codegen `.bin` 改 CDC 分块共享池（`LXCGEZ03`）、运行库 `.o` 改内容寻址去重并迁入 `<cache_root>/rt/v1`；实测 SHA-256 内容哈希拖慢 debug 冷构建、未优化 `miniz_oxide` 让小流解压拖慢热构建 11%，附 30 例对拍数据与参数取舍。
- [lx-linker-section-gc-v1.md](lx-linker-section-gc-v1.md)：lx 链接期 section 死段裁剪——`-ffunction-sections -fdata-sections` + macOS `-Wl,-dead_strip` / Linux/Windows `-Wl,--gc-sections`；hello 单文件 326,616→45,464 B（-86.1%）、`--split` 378,656→45,488 B（-88.0%），`collections_iter` -81.8%、`dsl` -68.1%，冷构建耗时基本不变；附 `LX_NO_SECTION_GC` 开关与缓存键、构造器保留验证。
- [lx-ci-cross-platform-v1.md](lx-ci-cross-platform-v1.md)：P5/P6 后 CI 跨平台回归修复——Windows msghdr/GC 主线程、Linux linc `platform.c` 仅 Apple 段、parse 缓存键缺 `exp_start` 导致 span 表串位、字符串拼接实参求值顺序、unix abstract peer、http2 并发测试线程数。
- [lx-ci-cross-platform-v2.md](lx-ci-cross-platform-v2.md)：v1 后续收口与校正——linc Option 错类型真因是 DSL 合成调用 span 跨入口漂移导致前端 lowered 缓存串位（后校正为 `Dsl.content_start` 绝对偏移）；补 `platform.c` 四函数 Apple 保护；http2 mux 丢唤醒改持锁注册；并补记 C helper 返回缓冲未 keep 被 GCC 参数求值顺序触发 GC 回收、core bench 硬编码 `/tmp` 与 Linc 路径兼容 Windows 反斜杠。
- [lx-gc-minor-bookkeeping-v1.md](lx-gc-minor-bookkeeping-v1.md)：lx GC 分代 minor 簿记 O(新生代)——年轻/年老对象表拆分、老年代基准+晋升增量表与常驻哈希、按需起点索引、keepbuf 老条目位图跳过；20 万 `Node` + 80MB 新生垃圾场景 minor 模式 `minor_ns` 3.7–4.1s→~0.19s、墙钟 4.3–4.5s→0.57–0.58s，低于 major 模式（~0.53s / ~1.0s），统计与输出逐字节一致。
- [lx-gc-call-arg-temp-v1.md](lx-gc-call-arg-temp-v1.md)：Linc 启动后 SIGSEGV——多实参调用先求值的块表达式 GC 临时未登记根，后续实参分配触发 GC 回收 Widget 子树，布局递归成环栈溢出；codegen 新增实参逐项落临时量并 `lx_gc_push` 保活到调用返回。
- [linc-scroll-frame-fill-v1.md](linc-scroll-frame-fill-v1.md)：Linc 滚轮/拖滚动条卡顿——`fill_rounded_rect` 忽略裁剪框对整块岛背景逐像素算 SDF，加裁剪与不透明内部 `fill_solid_rect` 快路径后单帧 86ms→14ms；配套事件 8ms 合并、脏标记/修订号缓存与编辑区横向滚动。
- [linc-wheel-scroll-input-v1.md](linc-wheel-scroll-input-v1.md)：Linc 滚轮偏慢、慢滚无反应——旧 12px 离散取整口径吞掉慢滚小数并把 `LineDelta` 压低；对照 Winc 改为每格 3 行/Alt 5 倍、触控板 1:1 逻辑像素与小数像素累积，统一侧栏/编辑区像素步长。
- [lx-imported-const-default-param-v1.md](lx-imported-const-default-param-v1.md)：`<hud>` DSL 默认参数引用跨模块常量 `HUD_DEFAULT_RIGHT`/`HUD_DEFAULT_TOP` 时 `lx check` 通过但 `lx run` 生成 C 报 `v_HUD_DEFAULT_RIGHT` 未声明；非根 split 单元跨模块导入常量降级缺声明，改用同值字面量并记录后续回归点。
- [lx-frontend-root-span-cache-v1.md](lx-frontend-root-span-cache-v1.md)：根文件顶部插/删行后根直接项仍命中前端缓存，但缓存 span 按文件内绝对偏移落盘导致 `lowered` 键停在旧位置，命名实参/默认值不归一、C 报 `too few arguments`；改 `Enc`/`Dec` 以项起点为基准相对编解码，并补插行/上移与诊断行号回归。
- [linc-sidebar-anim-60fps-v1.md](linc-sidebar-anim-60fps-v1.md)：Linc 侧栏折叠动画 HUD 只有 30 FPS——整帧重绘 35–38ms + 16ms 等待；改为虚拟加宽底图横向裁切 + 局部叠加/干净条带还原 + 13ms 动画节拍，快速帧 7–9ms、稳态 ~70 FPS，附残影与 lx 借用/Theme 插值等坑。
- [linc-git-log-open-lag-v1.md](linc-git-log-open-lag-v1.md)：Linc 打开 Git 日志面板卡顿——11 个串行 git 子进程/重复 git show/每个 overflow_hidden 建离屏图层；改为按需刷新 + 并发分支与日志 + 单次详情 + 详情缓存 + 去裁剪层，首次打开 1353ms→176ms、首帧 121ms→49ms、滚动 116ms→15ms。
- [linc-fold-gutter-width-v1.md](linc-fold-gutter-width-v1.md)：Linc 折叠箭头遇到四位数行号被 gutter 裁掉；直接加宽 `LINE_TEXT_OFFSET` 会挤压 320 宽测试窗口导致插入符/对齐线采样越界，改为按行号位数动态减一列前导空白，保持 54.6 gutter 等宽不溢出。
- [linc-fold-jitter-ellipsis-v1.md](linc-fold-jitter-ellipsis-v1.md)：Linc 折叠后代码轻微跳动——`toggle_fold_line` 无条件 `ensure_cursor_visible()` 把平滑滚动亚行偏移清零；改为仅光标被隐藏时保证可见，并记录折叠行省略号灰底胶囊样式与点击展开命中实现。
- [pty-terminate-race-v1.md](pty-terminate-race-v1.md)：Linc 多终端“新建标签后立即关闭/无头清理”卡死——lxpf 的 `pty_terminate` 只 `kill(-pid)`，子进程尚未 setsid 时信号落空后 `waitpid(pid,0)` 无限阻塞；改为同时向 pid 与进程组发信号 + 有界 `WNOHANG` 回收。
- [lxui-damage-anim-raster-v1.md](lxui-damage-anim-raster-v1.md)：Git 日志面板开合动画 45–53ms/帧的根因与优化——damage 节点分类与矩形对称差脏区、`Bitmap::fill_over_rect`、圆角矩形三条整数矩形块填充，实测降至 16–21ms/帧（1440×900@2x），附残留记录错位边界。
- [linc-scm-toggle-async-v1.md](linc-scm-toggle-async-v1.md)：Linc 文件切到 Git 侧栏卡顿——`git_source_control_action` 调 `refresh_git()` 在 UI 线程串行同步 6+ 个 git 子进程（status/blame/worktrees/stashes/log）；改为 status/工作树/储藏/最近提交四个并行异步 slot + loading 态，切换立即返回。
- [linc-selection-fps-damage-v1.md](linc-selection-fps-damage-v1.md)：Linc 拖选文本只有十几 FPS——选区背景/当前行节点随选区增删打乱 paint 下标，且 damage 把选区行与底部状态栏两处改动并成整窗包围盒；改每行固定透明占位 + 多脏矩形分别裁剪重绘，拖选帧 37–44ms→8ms 常规/14–23ms 跨行，HUD 17→48 FPS。
- [linc-terminal-scroll-v1.md](linc-terminal-scroll-v1.md)：Linc 终端背景分裂 + 静态假滚动条 + 滚轮反号——统一终端岛 One Dark 底色、移除 `<scroll>` 改接自定义纵向滚动条、`terminal_wheel_lines` 向上为正。
- [linc-terminal-prompt-bg-v1.md](linc-terminal-prompt-bg-v1.md)：Linc 终端底色与编辑区不一致 / 滚动条不显示 / 命令后提示符慢半秒——公共 `panel_background`、`set_scroll_hover` clamp 仍为 6、PTY pump 绑在 500ms 文件监视 tick 上。
- [lx-build-linc-speed-v1.md](lx-build-linc-speed-v1.md)：`lx run packages/linc` 冷构建 38.5s→21.4s 的三轮排查——FFI cflags 泄漏、sema move 快照深拷贝、热编解码/图标分派巨型函数 noopt、split 缓存哈希换 SipHash 并后台写入、LPT 派发；附无效的 moved BTreeSet 与全局禁内联等失败尝试。
- [lx-build-linc-speed-v2.md](lx-build-linc-speed-v2.md)：`lx run packages/linc` 开发构建 clang 参数分级——声明 `[dev] opt_o0` 的包在开发构建给生成单元加 `-fno-inline-functions`、冷模块逐单元降 `-O0`，运行库/FFI/生产构建保持原优化；冷构建 21.4s→17.9s，截图哈希一致。
- [linc-palette-shadow-clip-v1.md](linc-palette-shadow-clip-v1.md)：Linc palette 过滤框按键卡顿——damage 只脏输入框但 `paint_shadow` 无视 `Bitmap` 裁剪框扫整块阴影；与 clip 求交后 1200×800@1x 单键 38ms→4ms（约 9.5 倍），附 headless 探针口径。
- [lx-windows-argv-utf8-v1.md](lx-windows-argv-utf8-v1.md)：Windows 生成程序 `args()` 中文乱码——CRT ANSI `argv` 不是 UTF-8；`lx_args_capture` 改用 `GetCommandLineW`/`CommandLineToArgvW` + `WideCharToMultiByte(CP_UTF8)` 保存 UTF-8 视图，Windows 链接补 `-lshell32`。
- [lxui-animation-frame-perf-v1.md](lxui-animation-frame-perf-v1.md)：gallery 按钮 loading/Spinner 动画卡顿——底图缓存动画字形 + 纯动画帧跳过建树/布局 + macOS 局部 `CGImage` 覆盖层送帧；CPU 从 50%–70% 降到约 5%–8%，记录字形物理像素与底图裁剪坐标换算、覆盖层整帧清除等坑。
- [linc-settings-scroll-perf-v1.md](linc-settings-scroll-perf-v1.md)：Linc 设置弹窗滚动掉帧（HUD 23 FPS）——快捷键页与外观页由大量小控件（463/数百节点）改为视口快照 + 单 canvas 自绘，快捷键滚动约 39ms→11–13ms、外观约 33ms→8–9ms，外观五档截图逐像素一致，并记录 `canvas on_paint` 跳过 `paint_placeholder` 的坑。
- [linc-quick-open-paint-perf-v1.md](linc-quick-open-paint-perf-v1.md)：Linc Go to File 输入/滚动卡顿——固定 14 行槽位/行结构、圆角面板安全直绘免离屏图层、ASCII 单行富文本快路径与裁剪区 fill_path；2x 探针输入约 35–45ms→5–20ms、滚动约 35–38ms→16–17ms，附失败的去 overflow_hidden 尝试。
- [lxui-code-editor-phase4-dsl-borrow-v1.md](lxui-code-editor-phase4-dsl-borrow-v1.md)：代码编辑器 `<code-editor>` DSL 标签全 `?` 可选参数在模板展开生成 C 时只传已给属性导致缺参、`style_attrs` 布尔 `Some(false)` 运行期无匹配分支 panic、lx `&mut self` 调用与读取同一对象冲突需拆句/落局部变量，以及新示例目录必须带 `lx.toml`/`lx.lock`。
- [lxui-code-editor-phase5-gallery-scroll-v1.md](lxui-code-editor-phase5-gallery-scroll-v1.md)：代码编辑器内建滚动条接入 gallery 示例代码块时，如何用全局交互状态避免每帧重建丢滚动/选区、主内容预估高度按封顶代码高度同步、滚轮优先级与回退、独立命中 key，以及替换旧 dispatch 选区断言。
- [lx-test-speed-v1.md](lx-test-speed-v1.md)：`lx test` 默认 `-O0` 并注入测试子进程、测试驱动/源码文档示例接入 `build/v1` 对象/链接缓存；`lxui` 冷缓存 443.14s→205.63s（-j4，-53.6%）、热缓存 47.38s，`linc` 冷缓存 177.40s→127.05s、热缓存 56.18s；附单测微基准冷/热取舍与 CI 缓存/并行配置。
- [macos-dmg-ulfo-v1.md](macos-dmg-ulfo-v1.md)：macOS DMG 默认压缩从 UDZO（zlib）换成 ULFO（LZFSE）——Linc 0.1.0 本地构建 9.04 MB→7.68 MB（-15.1%）、hdiutil 打包耗时 5.05 s→5.04 s 不变；附 ULMO/UDBZ/zlib-level=9、strip、`-Os`、去 hot optnone 的对比与取舍。
