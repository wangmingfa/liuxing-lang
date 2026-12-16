//! 具体实例 impl 键分家（Impl 键设计 v1）端到端回归。
//!
//! 覆盖：
//! - 固有 impl：`impl Pair<i32>` 与 `impl Pair<f64>` 同名方法按接收者分派
//! - trait impl：`impl Tag for Pair<i32/f64>` 同名方法共存
//! - 内建容器：`impl Vec<i32/f64>` 共存，`Vec<str>::join` 仍输出 `a,b`
//! - 混合：具体 + 泛型不同名方法共存，用户 impl 覆盖 core 预置方法
//! - 负向：同一实例重复方法仍报 LX0231，文案带实参指纹

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn run_case(case: &str) -> String {
    let entry = repo_root().join("tests/core").join(case);
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "{case} stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    stdout
}

#[test]
fn inherent_instances_dispatch_by_receiver() {
    assert_eq!(
        run_case("impl_inst_key.lx"),
        "1\n2\n1\n2.5\n",
        "具体实例同名方法应按接收者分派"
    );
}

#[test]
fn trait_instances_dispatch_by_receiver() {
    assert_eq!(
        run_case("impl_inst_trait.lx"),
        "1\n2\n",
        "trait impl 具体实例应分家"
    );
}

#[test]
fn container_instances_and_join_anchor() {
    assert_eq!(
        run_case("impl_inst_container.lx"),
        "1\n2\na,b\n",
        "容器实例分家 + Vec<str>::join 回归锚点"
    );
}

#[test]
fn mixed_generic_and_override_core() {
    assert_eq!(
        run_case("impl_inst_mixed.lx"),
        "1\n2\nx-y\n",
        "具体+泛型共存、用户 join 覆盖 core"
    );
}

#[test]
fn duplicate_same_instance_reports_lx0231_with_args() {
    let src = "struct Pair<T> { a: T, b: T }\n\
               impl Pair<i32> { fn tag(&self): i64 { return 1 } }\n\
               impl Pair<i32> { fn tag(&self): i64 { return 2 } }\n\
               fn main() {\n    let p = Pair { a: 1, b: 2 }\n    println(p.tag())\n}\n";
    let dir = std::env::temp_dir().join(format!("lx-implinst-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("dup.lx");
    std::fs::write(&path, src).unwrap();

    let out = run_lx(&["check", path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "同实例重复方法应报错");
    assert!(stderr.contains("LX0231"), "应报 LX0231：{stderr}");
    assert!(
        stderr.contains("Pair<i32>"),
        "LX0231 文案应带实参：{stderr}"
    );
    let _ = std::fs::remove_file(&path);
}
