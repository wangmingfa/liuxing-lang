# Git 日志面板开合时上方区域同步压缩动画（2026-12-28）

## 现象与需求

只给底部 Git 日志面板 root 挂 `height/top` transition 时，面板本身高度逐步展开，但上方侧栏/编辑区占位高度 `main_content_height`、`side_island_h`、`content_h` 是按 `git_log_visible` 瞬时计算的，打开瞬间就被整块挤上去，关闭时面板直接消失。

## 做法

- 所有随日志面板占位变化的上方几何节点都包一层 `prop="height" duration="170ms" easing="ease-out"` 的 `<transition>` 并给稳定 key（902 侧栏岛背景、903 主编辑岛背景、904 右列编辑区、905 内容行容器），目标高度仍由现有 `git_log_reserve` 计算，transition 负责从上一显示高度补间到新目标；面板 key=901 同时加 `exit="height=0 top=pb"`，关闭时由 lxui 退场幽灵向下收拢。
- 同帧目标变化、同 duration/easing 的多条 height 轨道保持同一进度；面板 top 与上方区域 bottom 间的间隙随进度从 0→6px（打开）/6→0px（关闭）平滑变化。
- 侧栏文件行不按可视高度切片，由外层 `overflow_hidden` 随内容行高度裁剪；编辑区行由文本滚动容器 `overflow_hidden` 裁剪。但 `app.lx` 每帧会 `set_viewport_lines(viewport_lines_for_ed)`：打开时立即按缩小后高度重算行数会让底部行瞬间消失（容器尚高却留白），因此新增 `viewport_lines_for_ed_expanded`，打开动画进行中保持展开态行数，`view_motion_active` 从 true 变 false 后调用 `set_viewport_lines` 回填最终行数并补一帧；关闭动画期间则直接按最终展开行数渲染，新增行随高度回弹逐步露出。

## 测试注意

旧回归断言「面板打开 30ms 时底部探针从窗口底色变岛底色」依赖上方区域瞬间收缩的旧行为（t=0 时上方已让出空间，底部是窗口底色）。上方也动画后，t=0 上方仍占满、底部是岛底色，旧探针失效；应改测上方底边与面板顶边之间的动态间隙：85ms（ease-out=0.875）取中点应等于窗口底色（x=3 边距处），稳态时该探针被面板标题栏覆盖；关闭 30ms 取动态间隙中点仍为窗口底色，关闭结束恢复岛底色，并覆盖关闭首帧 `view_motion_active==true`。
