//! 跨模块同名 trait 消歧端到端回归。
//!
//! 覆盖：
//! - 正向：两个模块各自声明同名 trait（方法签名不同）并分别 impl，方法调用/泛型约束/
//!   `&dyn` 分派互不串台；`use` 绑定、子 trait 继承、关联类型绑定都按模块路径解析；
//! - 负向：同模块重复声明 trait 报 LX0231；跨模块访问私有 trait 报 LX0277；
//!   `impl`/`dyn`/父 trait 引用未定义 trait 分别报 LX0249/LX0263/LX0249。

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
    let path = std::env::temp_dir().join(format!("lx-traitmod-{}-{name}.lx", std::process::id()));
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
fn module_scoped_traits_run() {
    let entry = repo_root().join("tests/core/trait_module.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout, "A\n12\nG\nA\nG\n12\nA\nalpha\n12\nA:alpha\n12\nP!\n8\nP!\n8\n7\nhi\n7\nhi\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn duplicate_trait_in_same_module_rejected() {
    let src =
        "trait Show { fn show(&self): str }\ntrait Show { fn show(&self): i64 }\nfn main() {}\n";
    let stderr = check_diag("dup", src);
    assert!(stderr.contains("LX0231"), "stderr：{stderr}");
    assert!(stderr.contains("trait `Show` 重复定义"), "stderr：{stderr}");
}

#[test]
fn private_trait_cross_module_rejected() {
    let src = "mod a {\n    trait Show { fn show(&self): str }\n    pub struct A { v: i64 }\n    impl Show for A { fn show(&self): str { \"A\" } }\n}\nfn main() {\n    let a = a::A { v: 1 }\n    let d: &dyn a::Show = &a\n    println(d.show())\n}\n";
    let stderr = check_diag("private-dyn", src);
    assert!(stderr.contains("LX0277"), "stderr：{stderr}");
    assert!(stderr.contains("私有 trait"), "stderr：{stderr}");
}

#[test]
fn private_trait_impl_cross_module_rejected() {
    let src = "mod a {\n    trait Show { fn show(&self): str }\n}\nstruct S { v: i64 }\nimpl a::Show for S { fn show(&self): str { \"S\" } }\nfn main() {}\n";
    let stderr = check_diag("private-impl", src);
    assert!(stderr.contains("LX0277"), "stderr：{stderr}");
    assert!(stderr.contains("私有 trait"), "stderr：{stderr}");
}

#[test]
fn unknown_qualified_trait_in_impl_rejected() {
    let src = "struct S { v: i64 }\nimpl a::NoSuch for S { fn show(&self): str { \"S\" } }\nfn main() {}\n";
    let stderr = check_diag("unknown-impl", src);
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("a::NoSuch"), "stderr：{stderr}");
}

#[test]
fn unknown_qualified_trait_in_dyn_rejected() {
    let src = "struct S { v: i64 }\nfn main() {\n    let s = S { v: 1 }\n    let d: &dyn a::NoSuch = &s\n}\n";
    let stderr = check_diag("unknown-dyn", src);
    assert!(stderr.contains("LX0263"), "stderr：{stderr}");
    assert!(stderr.contains("a::NoSuch"), "stderr：{stderr}");
}

#[test]
fn unknown_qualified_parent_trait_rejected() {
    let src = "mod a {\n    pub trait Child: b::Missing {}\n}\nfn main() {}\n";
    let stderr = check_diag("unknown-parent", src);
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("b::Missing"), "stderr：{stderr}");
}

#[test]
fn use_private_trait_rejected() {
    let src = "mod a {\n    trait Show { fn show(&self): str }\n}\nmod b {\n    use a::Show;\n}\nfn main() {}\n";
    let stderr = check_diag("use-private", src);
    assert!(stderr.contains("LX0277"), "stderr：{stderr}");
}
