//! `lx build --dev-module` + `#[export(symbol = ...)]` 热模块端到端回归：
//! 用 lx 写一个导出完整 HotApp ABI v1 夹具，编译成共享库，再由 `lx-dev-host` 加载。
#![cfg(unix)]

use lx_dev_host::{HotModule, LxHotConfig};
use std::path::PathBuf;
use std::process::Command;

fn lx_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lx")
}

fn unique_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-dev-module-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const ABI_FIXTURE: &str = r#"
#[export(symbol = "lx_hot_abi_version")]
pub fn fx_abi_version(): i32 {
    return 1
}

#[export(symbol = "lx_hot_init")]
pub fn fx_hot_init(cfg: Ptr<()>, state: Ptr<()>, state_len: u64, out: Ptr<()>): i32 {
    let _ = cfg
    let _ = state
    let _ = state_len
    let _ = out
    return 0
}

#[export(symbol = "lx_hot_event")]
pub fn fx_hot_event(ev: Ptr<()>) {
    let _ = ev
}

#[export(symbol = "lx_hot_frame")]
pub fn fx_hot_frame(desc: Ptr<()>, rgba: Ptr<()>, bytes: u64, out: Ptr<()>): i32 {
    let _ = desc
    let _ = rgba
    let _ = bytes
    let _ = out
    return 0
}

#[export(symbol = "lx_hot_save_state")]
pub fn fx_hot_save_state(buf: Ptr<()>, len: Ptr<()>): i32 {
    let _ = buf
    let _ = len
    return 1
}

#[export(symbol = "lx_hot_free_snapshot")]
pub fn fx_hot_free_snapshot(buf: Ptr<()>, len: u64) {
    let _ = buf
    let _ = len
}

#[export(symbol = "lx_hot_restore_state")]
pub fn fx_hot_restore_state(buf: Ptr<()>, len: u64): i32 {
    let _ = buf
    let _ = len
    return 0
}

#[export(symbol = "lx_hot_retire")]
pub fn fx_hot_retire(transferred: i32) {
    let _ = transferred
}

#[export(symbol = "lx_fixture_add")]
pub fn add(a: i32, b: i32): i32 {
    return a + b
}

pub fn main() {
}
"#;

#[test]
fn dev_module_builds_shared_lib_and_loads_in_host() {
    let dir = unique_dir("abi");
    let src = dir.join("hot_fixture.lx");
    std::fs::write(&src, ABI_FIXTURE).unwrap();

    for split in [false, true] {
        let ext = std::env::consts::DLL_EXTENSION;
        let out = dir.join(format!(
            "hot_fixture{}.{}",
            if split { "_split" } else { "" },
            ext
        ));
        let mut cmd = Command::new(lx_bin());
        cmd.arg("build")
            .arg(&src)
            .arg("--dev-module")
            .arg("-o")
            .arg(&out);
        if split {
            cmd.arg("--split");
        }
        let st = cmd.output().expect("启动 lx 失败");
        assert!(
            st.status.success(),
            "lx build --dev-module 失败:\n{}",
            String::from_utf8_lossy(&st.stderr)
        );
        assert!(out.exists(), "未生成热模块 {}", out.display());

        let m = HotModule::load(&out).expect("宿主加载热模块失败");
        assert_eq!(m.abi_version(), 1);
        let cfg = LxHotConfig {
            abi_version: 1,
            width: 16,
            height: 16,
            scale: 1.0,
            ..Default::default()
        };
        m.init(&cfg, None).expect("lx 热模块 init 应返回 0");
        m.retire(true);
    }
}

#[test]
fn export_attribute_rejects_generic_and_raising_functions() {
    let dir = unique_dir("err");
    let cases = [
        (
            "generic.lx",
            "#[export(symbol = \"lx_bad_generic\")]\npub fn bad<T>(v: T): i32 { return 0 }\npub fn main() {}\n",
            "不支持泛型参数",
        ),
        (
            "raise.lx",
            "#[export(symbol = \"lx_bad_raise\")]\npub fn bad(): i32 raise str { raise \"x\" }\npub fn main() {}\n",
            "不能声明 `raise` 效应",
        ),
        (
            "same.lx",
            "#[export(symbol = \"lx_bad\")]\npub fn bad(): i32 { return 1 }\npub fn main() {}\n",
            "与 lx 函数 `bad` 生成的 C 符号同名",
        ),
    ];
    for (name, src, want) in cases {
        let p = dir.join(name);
        std::fs::write(&p, src).unwrap();
        let out = Command::new(lx_bin())
            .arg("build")
            .arg(&p)
            .arg("--dev-module")
            .arg("-o")
            .arg(dir.join("bad.out"))
            .output()
            .unwrap();
        assert!(!out.status.success(), "{name} 应编译失败");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains(want),
            "{name} 错误文案应包含 `{want}`，实际：\n{err}"
        );
    }
}
