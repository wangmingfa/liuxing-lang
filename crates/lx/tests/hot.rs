//! `lx::hot` 标准模块回归：TLV 编解码、兼容跳过、格式校验、ResourceId 注册表、#[derive(Hot)]。
//! 夹具 `tests/core/hot_core.lx` 同时覆盖 prelude 复用与整段 core 拼接两条检查路径。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_hot_fixture(full_prelude: bool) -> String {
    let entry = repo_root().join("tests/core/hot_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.arg("run").arg(&entry);
    if full_prelude {
        c.env("LX_FULL_PRELUDE", "1");
    } else {
        c.env("LX_PRELUDE_REUSE", "1");
    }
    let out = c.output().expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    stdout
}

const WANT: &str = "\
flag=true
neg=-42
max=18446744073709551615
f32=-0.25
f64=0.1
utf8=流星😀
raw=3:255
none_some=false
some=7
seq=3:two
set0=b
map1=-2:v2
unit=Empty
tuple=Pair:2
ref=99
keep=5
missing=false
bad_magic=hot: 快照 magic 不匹配
bad_short=hot: 快照数据过短
bad_frame=hot: 值帧长度越界
rids=1,2
resource=pty:term-1
rid_eq=true
hot_name=流星
hot_count=-42
hot_id=7
hot_flag=true,0.5
hot_opt=9
hot_child=main:9,one:3
hot_map=2
hot_set=true,false
hot_mode=named:3:hi
hot_none=-7:none:0
hot_move=-1,5
hot_compat=5:none:0
hot_bad_type=hot: 期望 i64，实际 kind=6
hot_bad_variant=hot: 未知枚举变体 Unknown
";

#[test]
fn lx_hot_tlv_roundtrip_and_compat_reuse_path() {
    assert_eq!(run_hot_fixture(false), WANT);
}

#[test]
fn lx_hot_tlv_roundtrip_and_compat_full_prelude_path() {
    assert_eq!(run_hot_fixture(true), WANT);
}

#[test]
fn derived_hot_state_works_through_generic_trait_bound() {
    let path = std::env::temp_dir().join(format!("lx-hot-state-{}.lx", std::process::id()));
    let src = r#"use lx::hot::HotState

#[derive(Hot)]
struct S { x: i32, name: str, off: (f32, f32) }

fn snap<T: HotState>(v: &T): Vec<u8> {
    return v.hot_to_snapshot()
}

fn restore<T: HotState>(v: &mut T, b: &[u8]): bool {
    return v.hot_restore(b)
}

fn main() {
    let a = S { x: 7, name: "hi", off: (1.5f32, 2.5f32) }
    let b = snap(&a)
    let mut c = S { x: 0, name: "", off: (0.0f32, 0.0f32) }
    let ok = restore(&mut c, &b[..])
    let mut offok = "n"
    if c.off.0 == 1.5f32 && c.off.1 == 2.5f32 {
        offok = "y"
    }
    println(to_string(ok) + ":" + to_string(c.x) + ":" + c.name + ":" + offok)
}
"#;
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&path)
        .output()
        .expect("启动 lx 失败");
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "true:7:hi:y\n", "stderr:\n{stderr}");
}
