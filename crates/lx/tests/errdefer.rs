//! `errdefer`（错误路径设计稿 §5）端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/errdefer.lx`：`?` 早退触发 `errdefer`（normal 先于
//!   error，同段内部逆序）、正常块尾 / `return` / `break` / `continue` 不触发、
//!   Option 的 `?` 同样触发、嵌套作用域逐层顺序、`errdefer` 引用块内局部量
//! - panic 展开触发 `defer` + `errdefer` 并以非零码退出
//! - `W0122`：返回值不是 Result/Option 且块内没有 `?` 时告警但不阻断
//! - 顶层 `errdefer` 报 `LX0307`（不冒 `LX1003`）
//! - 操作数不是调用 / 返回类型不可接受分别报 `LX0210` / `LX0211`
//! - `lx fmt` 保留 `errdefer` 且幂等
//! - `--split` 与整段构建的 stdout、退出码一致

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
    let path = std::env::temp_dir().join(format!("lx-errdefer-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), err)
}

const CORE_WANT: &str = "\
commit:run_ok
defer:run_ok
1
defer:d2
defer:d1
errdefer:e2
errdefer:e1
-2
defer:option
errdefer:option
-3
defer:return
-4
inner-defer
inner-errdefer
outer-defer
outer-errdefer
-5
清理：文件
-6
for-defer
for-defer
for-defer
for-defer
2
";

#[test]
fn errdefer_core_runs() {
    let entry = repo_root().join("tests/core/errdefer.lx");
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert!(out.status.success(), "stderr:\n{stderr}");
    assert_eq!(stdout, CORE_WANT, "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
}

#[test]
fn errdefer_runs_on_panic_unwind() {
    let src = "\
fn boom(): i32 {
    panic(\"炸了\")
}

fn guard(): Result<i32, str> {
    errdefer println(\"errd\")
    defer println(\"defer\")
    let v = boom()
    Result::Ok(v)
}

fn main() {
    let x = guard() or { -1 }
    println(x)
}
";
    let p = write_temp("panic", src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    assert_eq!(stdout, "defer\nerrd\n", "stderr:\n{stderr}");
    assert_eq!(out.status.code(), Some(101), "stderr:\n{stderr}");
    assert!(stderr.contains("炸了"), "stderr:\n{stderr}");
}

#[test]
fn errdefer_warns_without_error_exit_path() {
    let (ok, err) = check("warn", "fn main() {\n    errdefer println(\"清理\")\n}\n");
    assert!(ok, "W0122 只是告警，不该阻断：\n{err}");
    assert!(err.contains("W0122"), "期望 W0122，实际：\n{err}");
    assert!(err.contains("没有错误退出路径"), "消息应说明原因：\n{err}");

    // 返回类型是 Result 就不告警（即使块内暂时没写 `?`）
    let (ok, err) = check(
        "no-warn-result",
        "fn f(): Result<i32, str> {\n    errdefer println(\"清理\")\n    Result::Ok(1)\n}\n\nfn main() {\n    let _ = f()\n}\n",
    );
    assert!(ok, "应当编译通过：\n{err}");
    assert!(!err.contains("W0122"), "返回 Result 不该告警：\n{err}");
}

#[test]
fn errdefer_outside_block_reports_lx0307() {
    let (ok, err) = check("top", "errdefer println(\"x\")\n\nfn main() {}\n");
    assert!(!ok, "顶层 errdefer 应当报错：\n{err}");
    assert!(err.contains("LX0307"), "期望 LX0307，实际：\n{err}");
    assert!(err.contains("只能用在块内"), "消息应点明位置约束：\n{err}");
    assert!(!err.contains("LX1003"), "不该再冒一个顶层项错误：\n{err}");
}

#[test]
fn errdefer_rejects_non_call_and_bad_return() {
    let (ok, err) = check("noncall", "fn main() {\n    errdefer 1 + 2\n}\n");
    assert!(!ok, "非调用参数应当报错：\n{err}");
    assert!(err.contains("LX0210"), "期望 LX0210，实际：\n{err}");
    assert!(err.contains("errdefer"), "消息应指向 errdefer：\n{err}");

    let (ok, err) = check(
        "badret",
        "fn n(): i32 {\n    1\n}\n\nfn f(): Result<i32, str> {\n    errdefer n()\n    Result::Ok(1)\n}\n\nfn main() {\n    let _ = f()\n}\n",
    );
    assert!(!ok, "返回 i32 的 errdefer 调用应当报错：\n{err}");
    assert!(err.contains("LX0211"), "期望 LX0211，实际：\n{err}");
    assert!(err.contains("errdefer"), "消息应指向 errdefer：\n{err}");
}

#[test]
fn fmt_keeps_errdefer_idempotent() {
    let p = write_temp(
        "fmt",
        "fn f(): Result<i32, str> {\n    errdefer   println(\"清理\")\n    Result::Ok(1)\n}\n\nfn main() {\n    let _ = f()\n}\n",
    );
    let path = p.to_str().unwrap();
    let first = run_lx(&["fmt", path]);
    assert!(
        first.status.success(),
        "fmt 失败：\n{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let once = std::fs::read_to_string(&p).unwrap();
    assert!(
        once.contains("errdefer println(\"清理\")"),
        "fmt 结果：\n{once}"
    );
    let second = run_lx(&["fmt", path]);
    assert!(second.status.success(), "fmt 二次失败");
    let twice = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert_eq!(once, twice, "fmt 不幂等");
}

#[test]
fn split_matches_whole_for_errdefer() {
    let src = repo_root().join("tests/core/errdefer.lx");
    let plain = run_lx(&["run", src.to_str().unwrap()]);
    let plain_out = String::from_utf8_lossy(&plain.stdout).replace("\r\n", "\n");
    assert_eq!(plain_out, CORE_WANT);

    let dir = std::env::temp_dir().join(format!("lx-errdefer-split-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let exe = dir.join(if cfg!(windows) { "app.exe" } else { "app" });
    let split = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&src)
        .arg("--split")
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("启动 lx 失败");
    assert!(
        split.status.success(),
        "切分编译失败：\n{}",
        String::from_utf8_lossy(&split.stderr)
    );
    let run = Command::new(&exe).output().expect("运行切分产物失败");
    let run_out = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    assert_eq!(run.status.code(), plain.status.code());
    assert_eq!(run_out, plain_out, "切分产物与整段构建输出不一致");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errdefer_in_async_state_machine_runs_on_panic() {
    let src = "\
async fn g(ok: bool): i32 {
    errdefer println(\"async-errdefer\")
    defer println(\"async-defer\")
    yield_now().await
    if !ok {
        panic(\"boom-async\")
    }
    7
}

fn main() {
    task_group {
        let h = spawn () => {
            let r = g(false).await
            println(r)
        }
        h.await
    }
}
";
    let p = write_temp("async", src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    assert_eq!(stdout, "async-defer\nasync-errdefer\n", "stderr:\n{stderr}");
    assert_eq!(out.status.code(), Some(101), "stderr:\n{stderr}");
}
