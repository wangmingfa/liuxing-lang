#![cfg(unix)]

use lx_dev_host::{
    handoff, HotHostError, HotModule, LxHotConfig, LxHotEvent, LxHotFrameDesc, LxHotFrameInfo,
    LX_HOT_EV_KEY, LX_HOT_EV_POINTER, LX_HOT_POINTER_DOWN,
};
use std::path::{Path, PathBuf};
use std::process::Command;

fn build_fixture(name: &str, abi: u32) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("lx-dev-host-test-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ext = std::env::consts::DLL_EXTENSION;
    let out = dir.join(format!("{name}.{ext}"));
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hot_fixture.c");
    let inc = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut cmd = Command::new(cc);
    cmd.arg("-I")
        .arg(&inc)
        .arg("-D")
        .arg(format!("FIXTURE_ABI_VERSION={abi}u"));
    if cfg!(target_os = "macos") {
        cmd.arg("-dynamiclib");
    } else {
        cmd.args(["-shared", "-fPIC"]);
    }
    cmd.arg(&src).arg("-o").arg(&out);
    let st = cmd.status().expect("需要可用的 C 编译器 cc");
    assert!(st.success(), "编译热模块夹具失败");
    out
}

fn cfg() -> LxHotConfig {
    LxHotConfig {
        abi_version: 1,
        width: 2,
        height: 2,
        scale: 1.0,
        ..Default::default()
    }
}

fn frame_value(m: &HotModule) -> u8 {
    let desc = LxHotFrameDesc {
        width: 2,
        height: 2,
        scale: 1.0,
        clear: 0,
        time_ms: 100,
    };
    let mut rgba = vec![0u8; 2 * 2 * 4];
    let info: LxHotFrameInfo = m.frame(&desc, &mut rgba).unwrap();
    assert_eq!(info.width, 2);
    assert_eq!(info.height, 2);
    assert_eq!(info.dirty, 1);
    rgba[0]
}

#[test]
fn load_init_event_frame_and_snapshot() {
    let path = build_fixture("basic", 1);
    let m = HotModule::load(&path).unwrap();
    assert_eq!(m.abi_version(), 1);
    m.init(&cfg(), None).unwrap();
    assert_eq!(frame_value(&m), 0);

    // 指针按下（flags 低 8 位为动作）与按键事件驱动状态变化。
    m.event(&LxHotEvent {
        kind: LX_HOT_EV_POINTER,
        flags: LX_HOT_POINTER_DOWN,
        x: 1.0,
        y: 1.0,
        ..Default::default()
    });
    m.event(&LxHotEvent {
        kind: LX_HOT_EV_POINTER,
        flags: LX_HOT_POINTER_DOWN,
        ..Default::default()
    });
    m.event(&LxHotEvent {
        kind: LX_HOT_EV_KEY,
        key: 65,
        ..Default::default()
    });
    assert_eq!(frame_value(&m), 12);

    let snap = m.save_state().unwrap();
    assert_eq!(snap.len(), std::mem::size_of::<i32>());
    assert_eq!(i32::from_ne_bytes(snap.clone().try_into().unwrap()), 12);

    // restore_state 可独立重放快照。
    m.init(&cfg(), None).unwrap();
    assert_eq!(frame_value(&m), 0);
    m.restore_state(&snap).unwrap();
    assert_eq!(frame_value(&m), 12);
    m.retire(true);
}

#[test]
fn abi_mismatch_and_bad_snapshot_preserve_old_module() {
    let old_path = build_fixture("old", 1);
    let bad_abi_path = build_fixture("badabi", 2);
    let bad_snap_path = build_fixture("badsnap", 1);

    let old = HotModule::load(&old_path).unwrap();
    old.init(&cfg(), None).unwrap();
    for _ in 0..5 {
        old.event(&LxHotEvent {
            kind: LX_HOT_EV_POINTER,
            flags: LX_HOT_POINTER_DOWN,
            ..Default::default()
        });
    }
    assert_eq!(frame_value(&old), 5);

    match HotModule::load(&bad_abi_path) {
        Err(HotHostError::AbiMismatch { got, want, .. }) => {
            assert_eq!(got, 2);
            assert_eq!(want, 1);
        }
        other => panic!("应报 ABI 版本不匹配，实际 {:?}", other.err()),
    }

    // 新模块拒绝这个快照：handoff 返回错误，旧模块仍保持原状态并继续渲染。
    // 用一个包装了坏快照语义的路径：直接让新模块拿到被截断的快照做等价校验。
    let bad = HotModule::load(&bad_snap_path).unwrap();
    let err = bad.init(&cfg(), Some(&[1, 2, 3])).unwrap_err();
    match err {
        HotHostError::Module { code, message } => {
            assert_eq!(code, 3);
            assert!(message.contains("bad snapshot"), "message={message}");
        }
        other => panic!("应报快照错误，实际 {other:?}"),
    }
    assert_eq!(frame_value(&old), 5);
    drop(bad);

    // 正常 handoff：新模块继承计数 5，旧模块收到 retire(1)。
    let new = handoff(&old, &bad_snap_path, &cfg()).unwrap();
    assert_eq!(frame_value(&new), 5);
    new.event(&LxHotEvent {
        kind: LX_HOT_EV_KEY,
        ..Default::default()
    });
    assert_eq!(frame_value(&new), 15);
    drop(old);
    assert_eq!(frame_value(&new), 15);
}
