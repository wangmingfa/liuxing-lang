//! 依赖主仓 `lx-dev-host` 的热模块联调回归（原 `lxui.rs` 中的 3 例）。
//! lxui 已拆分到独立仓库 `wangmingfa/lxui`，本文件通过 `LXUI_ROOT` 指向其源码树运行；
//! 未设置且 `packages/lxui` 不存在时自动跳过（不算失败）。

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn lxui_root() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("LXUI_ROOT") {
        let p = PathBuf::from(p);
        return if p.join("lx.toml").exists() {
            Some(p)
        } else {
            None
        };
    }
    let p = repo_root().join("packages/lxui");
    if p.join("lx.toml").exists() {
        Some(p)
    } else {
        None
    }
}

macro_rules! lxui_root_or_skip {
    () => {
        match lxui_root() {
            Some(p) => p,
            None => {
                eprintln!("skip: 未找到 lxui 源码树（设置 LXUI_ROOT 指向 wangmingfa/lxui 克隆目录）");
                return;
            }
        }
    };
}

fn _assert_path(_: &Path) {}

#[test]
fn app_runtime_hot_delivers_host_events_and_ticks() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-hot-events-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lxui = lxui_root_or_skip!();
    let _ = root;
    let toml = format!(
        "[package]\nname = \"hot_events\"\nversion = \"0.1.0\"\n\n[deps]\nlxui = {{ path = \"{}\" }}\n",
        lxui.display()
    );
    std::fs::write(dir.join("lx.toml"), toml).unwrap();
    let main_src = r#"use lxui::app_runtime::run_app_window
use lxui::app_runtime::WindowConfig
use lxui::app_runtime::HostEvent
use lxui::app_runtime::EventOutcome
use lxui::app_runtime::TickResult
use lxui::color::Color
use lxui::layout::BuildCtx
use lxui::theme::ThemeRuntime
use lxui::widget::Widget
use lxui::style::Style

#[derive(Hot)]
struct EvState { probe: i32 }

fn view(ctx: &mut BuildCtx, st: &mut EvState, rt: &mut ThemeRuntime): Widget {
    let _ = ctx
    let _ = rt
    let r = (st.probe as f32) / 255.0f32
    return Widget::container(
        Style::default().w_fill().h_fill().bg(Color::rgba(r, 0.0f32, 0.0f32, 1.0f32)),
        Vec::new()
    )
}

fn on_event(st: &mut EvState, ev: &HostEvent): EventOutcome {
    if ev.kind == 3 && ev.mouse_kind == 1 && ev.mouse_button == 1 && ev.mouse_x > 11.0f32 && ev.mouse_x < 13.0f32 {
        st.probe = st.probe + 2
    }
    if ev.kind == 2 && ev.key == 65 && ev.text == "A" {
        st.probe = st.probe + 4
    }
    if ev.kind == 4 && ev.focus {
        st.probe = st.probe + 8
    }
    if ev.kind == 9 && ev.menu_action == -5 {
        st.probe = st.probe + 16
    }
    if ev.kind == 8 && ev.preedit == "ni" && ev.ime_cursor == 2 {
        st.probe = st.probe + 32
    }
    if ev.kind == 8 && ev.commit == "你" {
        st.probe = st.probe + 64
    }
    if ev.kind == 6 && ev.modifiers == 5 {
        st.probe = st.probe + 16
    }
    return EventOutcome { redraw: true, quit: false }
}

fn on_tick(st: &mut EvState, now_ms: i64): TickResult {
    let _ = now_ms
    st.probe = st.probe + 1
    return TickResult { redraw: true, quit: false, wait_ms: 16 }
}

fn main() {
    let cfg = WindowConfig { title: "hot events", width: 64, height: 48, x: None, y: None }
    run_app_window(EvState { probe: 0 }, view, on_event, on_tick, cfg)
}
"#;
    std::fs::write(dir.join("main.lx"), main_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(dir.join("main.lx"))
        .arg("--dev-module")
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "热事件夹具构建失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let module_path = dir.join(format!("main.{}", std::env::consts::DLL_EXTENSION));
    #[cfg(unix)]
    {
        use lx_dev_host::{
            HotModule, LX_HOT_EV_FOCUS, LX_HOT_EV_IME_COMMIT, LX_HOT_EV_IME_PREEDIT, LX_HOT_EV_KEY,
            LX_HOT_EV_MENU, LX_HOT_EV_MODIFIER, LX_HOT_EV_POINTER, LX_HOT_POINTER_DOWN,
            LxHotConfig, LxHotEvent, LxHotFrameDesc,
        };
        let hot = HotModule::load(&module_path).expect("加载热模块失败");
        let cfg = LxHotConfig {
            width: 64,
            height: 48,
            scale: 1.0,
            ..LxHotConfig::default()
        };
        hot.init(&cfg, None).expect("初始化热模块失败");
        assert_eq!(hot.window_width_pref(), Some(64), "应导出窗口宽度偏好");
        assert_eq!(hot.window_height_pref(), Some(48), "应导出窗口高度偏好");
        assert_eq!(
            hot.window_title_pref().as_deref(),
            Some("hot events"),
            "应导出窗口标题偏好"
        );
        assert_eq!(hot.window_x_pref(), None);
        assert_eq!(hot.window_y_pref(), None);
        let mut rgba = vec![0u8; 64 * 48 * 4];
        let desc = LxHotFrameDesc {
            width: 64,
            height: 48,
            scale: 1.0,
            clear: 0,
            time_ms: 100,
        };
        hot.frame(&desc, &mut rgba).expect("首帧失败");
        assert!(
            (rgba[0] as i32 - 1).abs() <= 1,
            "首帧 tick 应使状态为 1，实际 r={}",
            rgba[0]
        );
        let s0 = hot.save_state().expect("首帧快照失败");

        // 右键按下：flags 高 8 位携带 lxpf 鼠标按键码（1=右键）；随后发送字键、焦点、菜单、IME 预编辑/提交。
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_POINTER,
            flags: LX_HOT_POINTER_DOWN | (1u32 << 8),
            x: 12.0,
            y: 10.0,
            ..Default::default()
        });
        let text_key = b"A";
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_KEY,
            key: 65,
            text: text_key.as_ptr(),
            text_len: text_key.len(),
            ..Default::default()
        });
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_FOCUS,
            flags: 1,
            ..Default::default()
        });
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_MENU,
            key: (-5i32) as u32,
            ..Default::default()
        });
        let preedit = "ni".as_bytes();
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_IME_PREEDIT,
            key: 2,
            text: preedit.as_ptr(),
            text_len: preedit.len(),
            ..Default::default()
        });
        let commit = "你".as_bytes();
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_IME_COMMIT,
            text: commit.as_ptr(),
            text_len: commit.len(),
            ..Default::default()
        });
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_MODIFIER,
            modifiers: 5,
            ..Default::default()
        });
        let s_events = hot.save_state().expect("事件后快照失败");
        assert_ne!(s_events, s0, "宿主事件应由 on_host_event 处理并进入状态");
        let desc2 = LxHotFrameDesc {
            time_ms: 120,
            ..desc
        };
        hot.frame(&desc2, &mut rgba).expect("事件后帧失败");
        // 1(tick) + 2(右键按下) + 4(A 键文本) + 8(焦点) + 16(菜单 -5) + 32(IME preedit) + 64(IME commit)
        // + 16(独立修饰键) + 1(本帧 tick) = 143
        assert!(
            (rgba[0] as i32 - 143).abs() <= 1,
            "热事件字段或 tick 未完整送达，期望 r≈143 实际 r={}",
            rgba[0]
        );
        let desc3 = LxHotFrameDesc {
            time_ms: 140,
            ..desc
        };
        hot.frame(&desc3, &mut rgba).expect("第二帧失败");
        assert!(
            (rgba[0] as i32 - 144).abs() <= 1,
            "热帧每轮应驱动 on_tick，期望 r≈144 实际 r={}",
            rgba[0]
        );
        hot.retire(true);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn app_runtime_hot_snapshot_preserves_transition_state() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-hot-transition-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lxui = lxui_root_or_skip!();
    let _ = root;
    let toml = format!(
        "[package]\nname = \"hot_trans\"\nversion = \"0.1.0\"\n\n[deps]\nlxui = {{ path = \"{}\" }}\n",
        lxui.display()
    );
    std::fs::write(dir.join("lx.toml"), toml).unwrap();
    let main_src = r#"use lxui::app_runtime::run_app_window
use lxui::app_runtime::WindowConfig
use lxui::app_runtime::HostEvent
use lxui::app_runtime::EventOutcome
use lxui::app_runtime::TickResult
use lxui::dsl::column
use lxui::dsl::container
use lxui::dsl::single
use lxui::dsl::transition
use lxui::layout::BuildCtx
use lxui::theme::ThemeRuntime
use lxui::widget::Widget

#[derive(Hot)]
struct S { target: f32 }

fn view(ctx: &mut BuildCtx, st: &mut S, rt: &mut ThemeRuntime): Widget {
    let _ = ctx
    let _ = rt
    let w = st.target
    return single(ui`<column w="200" h="100"><transition prop="width" duration="200ms" easing="linear"><container w="${w}" h="40"/></transition></column>`)
}

fn on_event(st: &mut S, ev: &HostEvent): EventOutcome {
    if ev.kind == 2 && ev.key == 65 {
        st.target = 80.0f32
        return EventOutcome { redraw: true, quit: false }
    }
    return EventOutcome { redraw: false, quit: false }
}

fn on_tick(st: &mut S, now: i64): TickResult {
    let _ = st
    let _ = now
    return TickResult { redraw: false, quit: false, wait_ms: 16 }
}

fn main() {
    let cfg = WindowConfig { title: "hot trans", width: 64, height: 48, x: None, y: None }
    run_app_window(S { target: 10.0f32 }, view, on_event, on_tick, cfg)
}
"#;
    std::fs::write(dir.join("main.lx"), main_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(dir.join("main.lx"))
        .arg("--dev-module")
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "过渡热模块夹具构建失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let module_path = dir.join(format!("main.{}", std::env::consts::DLL_EXTENSION));
    #[cfg(unix)]
    {
        use lx_dev_host::{HotModule, LX_HOT_EV_KEY, LxHotConfig, LxHotEvent, LxHotFrameDesc};
        let hot = HotModule::load(&module_path).expect("加载热模块失败");
        let cfg = LxHotConfig {
            width: 64,
            height: 48,
            scale: 1.0,
            ..LxHotConfig::default()
        };
        hot.init(&cfg, None).expect("初始化热模块失败");
        let mut rgba = vec![0u8; 64 * 48 * 4];
        let d0 = LxHotFrameDesc {
            width: 64,
            height: 48,
            scale: 1.0,
            clear: 0,
            time_ms: 100,
        };
        hot.frame(&d0, &mut rgba).expect("首帧失败");
        let text_key = b"A";
        hot.event(&LxHotEvent {
            kind: LX_HOT_EV_KEY,
            key: 65,
            text: text_key.as_ptr(),
            text_len: text_key.len(),
            ..Default::default()
        });
        hot.frame(&LxHotFrameDesc { time_ms: 200, ..d0 }, &mut rgba)
            .expect("变更帧失败");
        hot.frame(&LxHotFrameDesc { time_ms: 250, ..d0 }, &mut rgba)
            .expect("过渡中帧失败");
        let saved = hot.save_state().expect("过渡中快照失败");

        // 新模块从过渡中快照恢复：TransitionState（进行中轨道/样式/进度）必须随根快照保留。
        let hot2 = HotModule::load(&module_path).expect("加载第二热模块失败");
        hot2.init(&cfg, Some(&saved[..]))
            .expect("从过渡快照恢复失败");
        let restored = hot2.save_state().expect("恢复后快照失败");
        assert_eq!(saved, restored, "过渡状态应随 lxui 根快照完整恢复");
        hot2.frame(&LxHotFrameDesc { time_ms: 300, ..d0 }, &mut rgba)
            .expect("恢复后推进帧失败");
        let advanced = hot2.save_state().expect("推进后快照失败");
        assert_ne!(saved, advanced, "恢复后的过渡轨道应继续推进进度");
        hot.retire(true);
        hot2.retire(true);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn app_runtime_builds_hot_dev_module_without_app_code() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("lx-lxui-hot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lxui = lxui_root_or_skip!();
    let _ = root;
    let toml = format!(
        "[package]\nname = \"hot_app\"\nversion = \"0.1.0\"\n\n[deps]\nlxui = {{ path = \"{}\" }}\n",
        lxui.display()
    );
    std::fs::write(dir.join("lx.toml"), toml).unwrap();
    let main_src = r#"use lxui::app_runtime::run_app
use lxui::app_runtime::set_hud_enabled
use lxui::layout::BuildCtx
use lxui::theme::ThemeRuntime
use lxui::widget::Widget
use lxui::style::Style

#[derive(Hot)]
struct DemoState { count: i32, name: str, theme_seen: f32 }

fn view(ctx: &mut BuildCtx, st: &mut DemoState, rt: &mut ThemeRuntime): Widget {
    st.count = st.count + 1
    st.theme_seen = rt.system_scale
    rt.system_scale = rt.system_scale + 1.0f32
    let _ = ctx
    return Widget::container(Style::default().w_fill().h_fill(), Vec::new())
}

fn main() {
    run_app(DemoState { count: 42, name: "linc", theme_seen: 0.0f32 }, view)
    set_hud_enabled(true)
}
"#;
    std::fs::write(dir.join("main.lx"), main_src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(dir.join("main.lx"))
        .arg("--dev-module")
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "热模块构建失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let ext = std::env::consts::DLL_EXTENSION;
    let module_path = dir.join(format!("main.{ext}"));
    assert!(
        module_path.exists(),
        "缺少热模块 {}，stdout:\n{stdout}",
        module_path.display()
    );

    #[cfg(unix)]
    {
        use lx_dev_host::{HotModule, LxHotConfig, LxHotFrameDesc};
        let hot = HotModule::load(&module_path).expect("加载 lxui 热模块失败");
        let cfg = LxHotConfig {
            width: 64,
            height: 48,
            scale: 1.0,
            ..LxHotConfig::default()
        };
        hot.init(&cfg, None).expect("初始化 lxui 热运行时失败");
        let mut rgba = vec![0u8; 64 * 48 * 4];
        let desc = LxHotFrameDesc {
            width: 64,
            height: 48,
            scale: 1.0,
            clear: 0,
            time_ms: 0,
        };
        let s0 = hot.save_state().expect("首次快照失败");
        hot.frame(&desc, &mut rgba).expect("首帧失败");
        let first_pixel = [rgba[0], rgba[1], rgba[2], rgba[3]];
        assert!(
            rgba.chunks_exact(4).any(|px| px != first_pixel),
            "开启 HUD 后帧中应出现右上角浮层像素"
        );
        let s1 = hot.save_state().expect("首帧后快照失败");
        assert_ne!(s0, s1, "应用与主题状态应随帧变化进入快照");
        let mut last = s1.clone();
        let mut t = 20u64;
        while t <= 540u64 {
            let d2 = LxHotFrameDesc { time_ms: t, ..desc };
            hot.frame(&d2, &mut rgba).expect("计时帧失败");
            t = t + 20u64;
        }
        let s2 = hot.save_state().expect("计时帧后快照失败");
        assert_ne!(last, s2, "HUD 帧时间与 FPS 统计应随帧变化进入快照");
        last = s2.clone();
        hot.frame(&desc, &mut rgba).expect("末帧失败");
        assert_ne!(
            last,
            hot.save_state().expect("末帧后快照失败"),
            "帧推进应持续进入快照"
        );
        hot.restore_state(&s0).expect("恢复根快照失败");
        let s3 = hot.save_state().expect("恢复后快照失败");
        assert_eq!(s3, s0, "应用根状态 + 主题/尺寸/输入框架状态应完整恢复");
        let ev = lx_dev_host::LxHotEvent {
            kind: lx_dev_host::LX_HOT_EV_POINTER,
            flags: lx_dev_host::LX_HOT_POINTER_DOWN,
            x: 12.0,
            y: 10.0,
            ..Default::default()
        };
        hot.event(&ev);
        hot.frame(&desc, &mut rgba).expect("指针事件帧失败");
        let s_ev = hot.save_state().expect("事件后快照失败");
        assert_ne!(s_ev, s0, "输入稳定状态应随事件进入快照");
        hot.restore_state(&s0).expect("恢复事件前快照失败");
        assert_eq!(
            hot.save_state().expect("恢复事件前快照后保存失败"),
            s0,
            "输入框架状态应随根快照完整恢复"
        );
        let bad = [1u8, 2, 3, 4];
        let err = hot.restore_state(&bad).expect_err("坏快照应拒绝");
        assert!(matches!(
            err,
            lx_dev_host::HotHostError::Module { code: 3, .. }
        ));
        let s4 = hot.save_state().expect("坏快照后快照失败");
        assert_eq!(s4, s0, "坏快照失败后应保留旧状态");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
