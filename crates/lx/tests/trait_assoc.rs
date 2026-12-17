//! trait 关联类型（associated type）端到端回归。
//!
//! 覆盖：
//! - `type Item;` 声明，`impl` 写 `type Item = T;` 绑定
//! - 方法签名与体内标注里的 `Self::Item` 回落成本 impl 的具体类型
//! - 同一 trait 多个 impl 绑定不同类型（i32 / f64 / str），互不串台
//! - 负向：impl 缺关联类型报 LX0253；绑定了 trait 上不存在的关联类型报 LX0254
//! - 收尾：默认方法体内部 `Self::Item`（含 `Vec<Self::Item>`）回落；泛型 impl 绑 `Item = T`
//! - 关联类型默认绑定：trait `type Item = T` 给默认，impl 省略回落、显式覆盖
//! - 关联类型界限：`type Item: Copy`，impl 绑定时校验具体类型满足 Copy；不满足报 LX0255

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
    let path = std::env::temp_dir().join(format!("lx-traitassoc-{}-{name}.lx", std::process::id()));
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
fn associated_type_resolves_per_impl() {
    let entry = repo_root().join("tests/core/trait_assoc.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "7\n2.5\nhi\n", "stderr:\n{stderr}");
}

#[test]
fn missing_assoc_binding_rejected() {
    let src = "trait BoxLike {\n    type Item\n    fn get(&self): Self::Item\n}\n\nstruct IntBox { v: i32 }\n\nimpl BoxLike for IntBox {\n    fn get(&self): Self::Item { self.v }\n}\n\nfn main() {}\n";
    let stderr = check_diag("missing", src);
    assert!(stderr.contains("LX0253"), "stderr：{stderr}");
    assert!(stderr.contains("Item"), "stderr：{stderr}");
}

#[test]
fn unknown_assoc_binding_rejected() {
    let src = "trait BoxLike {\n    type Item\n}\n\nstruct IntBox { v: i32 }\n\nimpl BoxLike for IntBox {\n    type Other = i32\n}\n\nfn main() {}\n";
    let stderr = check_diag("unknown", src);
    assert!(stderr.contains("LX0254"), "stderr：{stderr}");
    assert!(stderr.contains("Other"), "stderr：{stderr}");
}

#[test]
fn default_body_assoc_fallback_and_generic_impl() {
    let entry = repo_root().join("tests/core/trait_assoc_polish.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    // 两个具体 impl 的默认体互不串台（7 / 2.5）；泛型 impl `Item = T` 单态化成 9 / hi。
    assert_eq!(stdout, "7\n2.5\n9\nhi\n", "stderr:\n{stderr}");
}

#[test]
fn assoc_default_binding_fallback_and_override() {
    let entry = repo_root().join("tests/core/trait_assoc_default.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    // IntBox 省略绑定回落默认 i32（7）；FltBox 显式覆盖为 f64（2.5）。
    assert_eq!(stdout, "7\n2.5\n", "stderr:\n{stderr}");
}

#[test]
fn assoc_bound_copy_checked() {
    let entry = repo_root().join("tests/core/trait_assoc_bound.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "5\n", "stderr:\n{stderr}");
}

#[test]
fn assoc_bound_copy_rejected_for_non_copy() {
    let src = "trait Holder {\n    type Item: Copy\n    fn get(&self): Self::Item\n}\n\nstruct Num { v: i32 }\n\nimpl Holder for Num {\n    type Item = Vec<i32>\n    fn get(&self): Self::Item { Vec::new() }\n}\n\nfn main() {}\n";
    let stderr = check_diag("bound", src);
    assert!(stderr.contains("LX0255"), "stderr：{stderr}");
    assert!(stderr.contains("Item"), "stderr：{stderr}");
}

#[test]
fn assoc_bounds_full_scenarios_run() {
    let entry = repo_root().join("tests/core/trait_assoc_bounds.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "P(3)\n9\n7\n", "stderr:\n{stderr}");
}

fn assert_assoc_bound_rejected(name: &str, bound: &str, trait_decl: &str, impl_body: &str) {
    let src = format!(
        "trait Marker {{}}\n{trait_decl}\n\nstruct P {{ v: i32 }}\n\nimpl P {{}}\n\n{impl_body}\n\nfn main() {{}}\n"
    );
    let stderr = check_diag(name, &src);
    assert!(stderr.contains("LX0255"), "stderr：{stderr}");
    assert!(stderr.contains(bound), "stderr：{stderr}");
}

#[test]
fn assoc_bound_display_rejected() {
    assert_assoc_bound_rejected(
        "bound-display",
        "Display",
        "trait Holder {\n    type Item: Display\n}",
        "impl Holder for P {\n    type Item = P\n}",
    );
}

#[test]
fn assoc_bound_eq_rejected() {
    assert_assoc_bound_rejected(
        "bound-eq",
        "Eq",
        "trait Holder {\n    type Item: Eq\n}",
        "impl Holder for P {\n    type Item = P\n}",
    );
}

#[test]
fn assoc_bound_hash_rejected() {
    assert_assoc_bound_rejected(
        "bound-hash",
        "Hash",
        "trait Holder {\n    type Item: Hash\n}",
        "impl Holder for P {\n    type Item = P\n}",
    );
}

#[test]
fn assoc_bound_ord_rejected() {
    assert_assoc_bound_rejected(
        "bound-ord",
        "Ord",
        "trait Holder {\n    type Item: Ord\n}",
        "impl Holder for P {\n    type Item = P\n}",
    );
}

#[test]
fn assoc_bound_float_not_eq() {
    assert_assoc_bound_rejected(
        "bound-float-eq",
        "Eq",
        "trait Holder {\n    type Item: Eq\n}",
        "impl Holder for P {\n    type Item = f64\n}",
    );
}

#[test]
fn assoc_bound_user_trait_rejected() {
    assert_assoc_bound_rejected(
        "bound-user",
        "Marker",
        "trait Holder {\n    type Item: Marker\n}",
        "impl Holder for P {\n    type Item = P\n}",
    );
}

#[test]
fn assoc_bound_default_fallback_checked() {
    let stderr = check_diag(
        "bound-default",
        "trait Holder {\n    type Item: Copy = Vec<i32>\n}\n\nstruct P {}\n\nimpl Holder for P {}\n\nfn main() {}\n",
    );
    assert!(stderr.contains("LX0255"), "stderr：{stderr}");
    assert!(stderr.contains("Copy"), "stderr：{stderr}");
}

#[test]
fn assoc_bound_generic_impl_requires_param_bound() {
    let stderr = check_diag(
        "bound-generic",
        "trait Boxed {\n    type Out: Display\n}\n\nstruct W<T> { v: T }\n\nimpl<T> Boxed for W<T> {\n    type Out = T\n}\n\nfn main() {}\n",
    );
    assert!(stderr.contains("LX0255"), "stderr：{stderr}");
    assert!(stderr.contains("Display"), "stderr：{stderr}");
}

#[test]
fn assoc_bound_unknown_trait_rejected() {
    let stderr = check_diag(
        "bound-unknown",
        "trait Holder {\n    type Item: Nope\n}\n\nfn main() {}\n",
    );
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("Nope"), "stderr：{stderr}");
}

#[test]
fn assoc_bound_multi_bound_checks_each() {
    let stderr = check_diag(
        "bound-multi",
        "trait Holder {\n    type Item: Copy + Hash\n}\n\nstruct P { v: i32 }\n\nimpl Holder for P {\n    type Item = P\n}\n\nfn main() {}\n",
    );
    assert!(stderr.contains("LX0255"), "stderr：{stderr}");
    assert!(stderr.contains("Hash"), "stderr：{stderr}");
}
