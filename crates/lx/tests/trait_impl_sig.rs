//! trait impl 完整性与签名校验（P2 trait 能力第 1 步）端到端回归。
//!
//! 覆盖：
//! - 正向：签名一致的 impl（含关联类型 `Self::Item`、泛型 impl、默认方法省略/覆盖）可运行
//! - 缺失必需方法报 LX0256
//! - 签名不一致报 LX0257（返回类型 / 接收者 / 参数个数 / 参数类型 / 默认方法覆盖）
//! - impl 多出 trait 未声明的方法报 LX0258
//! - 关联类型 `Self::Item` 回落成具体类型后按类型等价比较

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

fn write_temp(name: &str, src: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lx-traitsig-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check_diag(name: &str, src: &str) -> String {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(1), "应报错：{src}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn valid_signatures_run_and_default_methods_optional() {
    let entry = repo_root().join("tests/core/trait_impl_check.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "shape 7\nsq 8\n9\n", "stderr:\n{stderr}");
}

#[test]
fn missing_required_method_rejected() {
    let src =
        "trait M {\n    fn m(&self): i64\n}\nstruct A { v: i64 }\nimpl M for A {}\nfn main() {}\n";
    let stderr = check_diag("missing", src);
    assert!(stderr.contains("LX0256"), "stderr：{stderr}");
    assert!(stderr.contains("`m`"), "stderr：{stderr}");
}

#[test]
fn missing_method_with_default_body_allowed() {
    let src = "trait M {\n    fn m(&self): i64 { 1 }\n    fn req(&self): i64\n}\nstruct A { v: i64 }\nimpl M for A {\n    fn req(&self): i64 { self.v }\n}\nfn main() { let a = A { v: 2 }; println(a.m() + a.req()) }\n";
    let path = write_temp("default-ok", src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "3\n", "stderr:\n{stderr}");
}

#[test]
fn wrong_return_type_rejected() {
    let src = "trait M {\n    fn m(&self): i64\n}\nstruct A { v: i64 }\nimpl M for A {\n    fn m(&self): str { \"x\" }\n}\nfn main() {}\n";
    let stderr = check_diag("ret", src);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("返回类型不一致"), "stderr：{stderr}");
}

#[test]
fn wrong_receiver_kind_rejected() {
    let src = "trait M {\n    fn m(&self): i64\n}\nstruct A { v: i64 }\nimpl M for A {\n    fn m(&mut self): i64 { self.v }\n}\nfn main() {}\n";
    let stderr = check_diag("recv", src);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("接收者不一致"), "stderr：{stderr}");
}

#[test]
fn wrong_param_count_and_type_rejected() {
    let src = "trait M {\n    fn m(&self, x: i32): i64\n}\nstruct A { v: i64 }\nimpl M for A {\n    fn m(&self, x: i32, y: i32): i64 { self.v }\n}\nfn main() {}\n";
    let stderr = check_diag("params-count", src);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("参数个数不一致"), "stderr：{stderr}");

    let src = "trait M {\n    fn m(&self, x: i32): i64\n}\nstruct A { v: i64 }\nimpl M for A {\n    fn m(&self, x: str): i64 { self.v }\n}\nfn main() {}\n";
    let stderr = check_diag("params-type", src);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("参数类型不一致"), "stderr：{stderr}");
}

#[test]
fn extra_method_in_impl_rejected() {
    let src = "trait M {\n    fn m(&self): i64\n}\nstruct A { v: i64 }\nimpl M for A {\n    fn m(&self): i64 { self.v }\n    fn extra(&self): i64 { 1 }\n}\nfn main() {}\n";
    let stderr = check_diag("extra", src);
    assert!(stderr.contains("LX0258"), "stderr：{stderr}");
    assert!(stderr.contains("extra"), "stderr：{stderr}");
}

#[test]
fn default_override_must_match_signature() {
    let src = "trait M {\n    fn m(&self): i64 { 1 }\n}\nstruct A { v: i64 }\nimpl M for A {\n    fn m(&self): str { \"x\" }\n}\nfn main() {}\n";
    let stderr = check_diag("default-override", src);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
}

#[test]
fn associated_type_signature_equivalence_and_mismatch() {
    let ok = "trait B {\n    type Item\n    fn get(&self): Self::Item\n}\nstruct A { v: i32 }\nimpl B for A {\n    type Item = i32\n    fn get(&self): i32 { self.v }\n}\nfn main() { let a = A { v: 4 }; println(a.get()) }\n";
    let path = write_temp("assoc-ok", ok);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "4\n", "stderr:\n{stderr}");

    let bad = "trait B {\n    type Item\n    fn get(&self): Self::Item\n}\nstruct A { v: i32 }\nimpl B for A {\n    type Item = i32\n    fn get(&self): i64 { self.v as i64 }\n}\nfn main() {}\n";
    let stderr = check_diag("assoc-bad", bad);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(
        stderr.contains("`i32`") && stderr.contains("`i64`"),
        "stderr：{stderr}"
    );
}
