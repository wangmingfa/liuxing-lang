//! panic 诊断的源码定位：未捕获 panic 在 stderr 第二行输出 `  at 文件:行号`。
//! 覆盖语言级运行时边界检查（字符串下标 / Vec 下标）与 `panic(msg)` 内建；
//! `catch` 捕获到的载荷文本保持不变（既有 cases 由 catch 套件覆盖）。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn run_case(name: &str, src: &str) -> (Option<i32>, String, String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("lx-panic-loc-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let entry = dir.join(format!("{name}.lx"));
    fs::write(&entry, src).expect("写测试源文件失败");
    let cache = dir.join("cache");
    let _ = fs::remove_dir_all(&cache);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .env("LX_CACHE_ROOT", &cache)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
        entry,
    )
}

fn want_at(entry: &PathBuf, line: usize) -> String {
    format!("  at {}:{}", entry.display(), line)
}

#[test]
fn string_index_out_of_bounds_reports_source_line() {
    let (code, _out, err, entry) = run_case(
        "str_index",
        "fn main() {\n    let s = \"hi\"\n    let i = 5\n    let b: u8 = s[i]\n    println(b)\n}\n",
    );
    assert_eq!(code, Some(1), "stderr:\n{err}");
    assert!(
        err.contains("panic: string index out of bounds"),
        "stderr:\n{err}"
    );
    assert!(err.contains(&want_at(&entry, 4)), "stderr:\n{err}");
}

#[test]
fn vec_index_out_of_bounds_reports_source_line() {
    let (code, _out, err, entry) = run_case(
        "vec_index",
        "fn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    println(v[3])\n}\n",
    );
    assert_eq!(code, Some(1), "stderr:\n{err}");
    assert!(
        err.contains("panic: vec index out of bounds"),
        "stderr:\n{err}"
    );
    assert!(err.contains(&want_at(&entry, 4)), "stderr:\n{err}");
}

#[test]
fn panic_builtin_reports_source_line_and_keeps_message() {
    let (code, _out, err, entry) = run_case(
        "panic_builtin",
        "fn main() {\n    panic(\"自定义爆炸\")\n}\n",
    );
    assert_eq!(code, Some(101), "stderr:\n{err}");
    assert!(err.contains("panic: 自定义爆炸"), "stderr:\n{err}");
    assert!(err.contains(&want_at(&entry, 2)), "stderr:\n{err}");
}

#[test]
fn division_by_zero_reports_source_line() {
    let (code, _out, err, entry) = run_case(
        "div_zero",
        "fn f(a: i32, b: i32): i32 {\n    a / b\n}\nfn main() {\n    println(f(1, 0))\n}\n",
    );
    assert_eq!(code, Some(101), "stderr:\n{err}");
    assert!(err.contains("panic: 整数除法: 除数为零"), "stderr:\n{err}");
    assert!(err.contains(&want_at(&entry, 2)), "stderr:\n{err}");
}
