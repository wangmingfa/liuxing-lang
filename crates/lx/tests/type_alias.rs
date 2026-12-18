//! 函数类型别名 `type Name = fn(...)` 端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/type_alias.lx`：前向引用、参数/返回/字段/let 标注、闭包字面量兼容
//! - 嵌套模块 `pub type` 别名经 `@mod::Alias` 与 `use ... as` 跨模块使用
//! - `type` 是上下文关键字：`let type = …` 仍可当普通标识符
//! - 负向：RHS 非函数类型报 LX0298、循环引用报 LX0299、未使用别名的未知类型也报 LX0207
//! - 负向：`impl` 挂别名报 LX0251、带类型实参报 LX0238、跨模块私有别名报 LX0277、
//!   与 struct 重名报 LX0231、`pub(all) type` 报 LX0297
//! - `lx fmt` 规范 `type` 别名行且幂等
//! - `lx doc` 输出别名签名与文档，`lx doc --strict` 对缺文档的 `pub type` 报 W0120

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
    let path = std::env::temp_dir().join(format!("lx-typealias-{}-{name}.lx", std::process::id()));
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
fn type_alias_core_runs() {
    let entry = repo_root().join("tests/core/type_alias.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout, "true\nfalse\n2\ntrue\nfalse\nfalse\n5\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn alias_works_across_modules_with_use_as_and_qualified_path() {
    let path = write_temp(
        "modules",
        "mod a {\n\
             pub type Cb = fn(i32): bool\n\
         }\n\
         use @a::Cb as MyCb;\n\
         fn apply(cb: @a::Cb, x: i32): bool {\n\
             cb(x)\n\
         }\n\
         fn main() {\n\
             let cb: MyCb = (x: i32): bool => x > 0\n\
             let same: @a::Cb = cb\n\
             println(apply(same, 3))\n\
             println(apply((x: i32): bool => x < 0, 3))\n\
         }\n",
    );
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "true\nfalse\n", "stderr:\n{stderr}");
}

#[test]
fn alias_body_resolves_types_in_defining_module() {
    // 别名体内的 `Ev` 是未限定名：按定义处模块 `ui` 解析，调用点在根模块也成立
    let path = write_temp(
        "defterm",
        "mod ui {\n\
             pub struct Ev { pub code: i32 }\n\
             pub type Handler = fn(Ev): bool\n\
             pub fn dispatch(h: Handler, ev: Ev): bool {\n\
                 h(ev)\n\
             }\n\
         }\n\
         fn accepts(e: @ui::Ev): bool {\n\
             e.code > 0\n\
         }\n\
         fn main() {\n\
             let h: @ui::Handler = (e: @ui::Ev): bool => accepts(e)\n\
             println(@ui::dispatch(h, @ui::Ev { code: 7 }))\n\
             println(@ui::dispatch((e: @ui::Ev): bool => e.code < 0, @ui::Ev { code: 7 }))\n\
         }\n",
    );
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "true\nfalse\n", "stderr:\n{stderr}");
}

#[test]
fn non_fn_alias_target_is_rejected_with_lx0298() {
    // `type N = i32`（非泛型别名到标量路径）已随泛型类型别名放宽为合法；
    // 引用/切片等不成别名目标的形态仍拒（LX0298）。
    let stderr = check_diag("nonfn", "type N = &i32\nfn main() {}\n");
    assert!(
        stderr.contains("LX0298") && stderr.contains("函数类型"),
        "stderr：{stderr}"
    );
}

#[test]
fn recursive_aliases_are_rejected_with_lx0299() {
    // 直接自引用
    let stderr = check_diag("cycle-self", "type A = fn(A): bool\nfn main() {}\n");
    assert!(stderr.contains("LX0299"), "stderr：{stderr}");
    // 间接互引用
    let stderr = check_diag(
        "cycle-mutual",
        "type A = fn(B): bool\ntype B = fn(A): bool\nfn main() {}\n",
    );
    assert!(stderr.contains("LX0299"), "stderr：{stderr}");
}

#[test]
fn alias_body_is_validated_even_if_unused() {
    let stderr = check_diag("unknown", "type Cb = fn(Nope): bool\nfn main() {}\n");
    assert!(
        stderr.contains("LX0207") && stderr.contains("Nope"),
        "stderr：{stderr}"
    );
}

#[test]
fn alias_cannot_be_impl_target_or_take_type_args() {
    let stderr = check_diag(
        "impl",
        "type Cb = fn(i32): bool\nimpl Cb { fn call(self) {} }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0251") && stderr.contains("impl"),
        "stderr：{stderr}"
    );

    let stderr = check_diag(
        "args",
        "type Cb = fn(i32): bool\nfn f(c: Cb<i32>) {}\nfn main() {}\n",
    );
    assert!(stderr.contains("LX0238"), "stderr：{stderr}");
}

#[test]
fn alias_visibility_and_duplicate_rules() {
    // 跨模块访问未标 pub 的别名
    let stderr = check_diag(
        "private",
        "mod a { type Hidden = fn(i32): bool }\nfn f(c: @a::Hidden) {}\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0277") && stderr.contains("Hidden"),
        "stderr：{stderr}"
    );

    // 与 struct 重名
    let stderr = check_diag(
        "dup",
        "struct Cb { x: i32 }\ntype Cb = fn(i32): bool\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0231") && stderr.contains("重复定义"),
        "stderr：{stderr}"
    );

    // `pub(all)` 只能用于 struct / enum
    let stderr = check_diag("puball", "pub(all) type Cb = fn(i32): bool\nfn main() {}\n");
    assert!(stderr.contains("LX0297"), "stderr：{stderr}");
}

#[test]
fn fmt_keeps_type_alias_idempotently() {
    let path = write_temp(
        "fmt",
        "pub   type   Cb  =  fn( i32 ) :  bool\n\
         type Pred = fn(i32)\n\
         fn main() {}\n",
    );
    let first = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(
        first.status.success(),
        "fmt 失败：{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let once = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        once,
        "pub type Cb = fn(i32): bool\n\
         type Pred = fn(i32)\n\
         fn main() {}\n"
    );
    let second = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(second.status.success(), "fmt 应幂等成功");
    let twice = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(once, twice, "fmt 应幂等");
}

#[test]
fn doc_lists_type_alias_and_strict_warns_when_missing_doc() {
    let path = write_temp(
        "doc",
        "/// 事件回调。\n\
         pub type EventCb = fn(i32): bool\n\n\
         pub type Undocumented = fn(i32)\n",
    );
    let out = run_lx(&["doc", path.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("### pub type EventCb = fn(i32): bool"),
        "stdout：{stdout}"
    );
    assert!(stdout.contains("事件回调。"), "stdout：{stdout}");

    let strict = run_lx(&["doc", "--strict", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(strict.status.code(), Some(0), "strict 只告警不阻断");
    let stderr = String::from_utf8_lossy(&strict.stderr);
    assert!(
        stderr.contains("W0120") && stderr.contains("pub type"),
        "stderr：{stderr}"
    );
}
