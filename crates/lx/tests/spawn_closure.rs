//! §17.3：`spawn () => { … }` / `spawn_blocking () => …` 的箭头闭包任务体。
//!
//! parser 的 `task_body_block` 只担 `{ … }` 块和普通表达式，原本会把这层箭头
//! 闭包再包一层块——任务体变成「只把闭包造出来，没人调用它」：任务静默不执行，
//! 结果类型也成了 `fn(): T`。三个用例分别盯三件事：真执行、真值、旧写法不变。
//!
//! 用例本体在 `tests/core/spawn_*.lx`，这里固定走 `lx run`（用户日常路径）。

use std::path::PathBuf;
use std::process::Command;

fn run_case(name: &str) -> (Option<i32>, String, String) {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core")
        .join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    // Windows 的 println 输出 CRLF，比较前统一成 LF
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

/// 内联闭包的任务体真的被执行（不是只构造一个闭包就交上去）
#[test]
fn inline_closure_body_actually_runs() {
    let (code, stdout, stderr) = run_case("spawn_inline_closure.lx");
    assert_eq!(stdout, "inline\ninline-blocking\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
}

/// `h.await` 拿到的是任务的真实结果（i32），不是闭包值本身
#[test]
fn inline_closure_await_yields_value() {
    let (code, stdout, stderr) = run_case("spawn_inline_await_value.lx");
    assert_eq!(stdout, "42\n43\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    // 不应再出现「函数体产生 fn(): …」这类误报
    assert!(!stderr.contains("LX0223"), "stderr:\n{stderr}");
    assert!(!stderr.contains("LX0211"), "stderr:\n{stderr}");
}

/// `async fn main` 直接当入口：真挂起时由生成的驱动循环 poll 到完成
#[test]
fn async_main_runs_as_entry() {
    let (code, stdout, stderr) = run_case("async_main.lx");
    assert_eq!(stdout, "5\n30\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    // 修好之前这里是链接错误 `Undefined symbols: _lx_main`
    assert!(!stderr.contains("Undefined symbols"), "stderr:\n{stderr}");
}

/// `spawn { … }` 与 `spawn f()` 两条旧写法行为不变
#[test]
fn block_and_call_forms_unchanged() {
    let (code, stdout, stderr) = run_case("spawn_baseline_forms.lx");
    assert_eq!(stdout, "block\n7\n15\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
}
