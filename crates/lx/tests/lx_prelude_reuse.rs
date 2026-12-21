//! `.lx` 检查的 prelude 复用：基线只 sema 一次，每个文件在基线上 clone 只查自己。
//!
//! 背景（建议 2）：`module::expand_file_with` 对每个 `.lx` 都 `inject_core`，把 6203 行
//! `mod core { … }` 拼进程序再整体 lex/parse/sema，占冷检查九成 CPU。设计稿
//! `docs/design/流星语言检查prelude复用推广到-lx-设计-v1.md` 让 `.lx` 走
//! `expand_file_without_core` + `sema::check_after`。
//!
//! 这里守三件事：
//! 1. 复用路径 == 「整段 core 拼进程序」（`LX_FULL_PRELUDE=1`，优化前行为）逐字节一致，
//!    含用户 `impl str` 覆盖 core 方法、`use core::json`、跨文件模块、错误与警告；
//! 2. 单文件（不到阈值、不建基线）与强制复用结论一致；
//! 3. 例外入口不被改坏：`--dump-ast` 打印整个 program（含 core），`mod core;` 报 LX0295；
//! 4. `core/*.lx` 使用独立 `check_std` 基线，标准库豁免与普通用户文件隔离。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-lxreuse-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (f, src) in files {
        let p = dir.join(f);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, src).unwrap();
    }
    dir
}

/// 跑一次 `lx check`：`mode` 是 `Reuse` / `Full`，其余环境变量一律清干净。
fn check(dir: &Path, args: &[&str], mode: Mode) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.current_dir(dir)
        .args(["check", "--no-cache"])
        .args(args)
        .env_remove("LX_PRELUDE_REUSE")
        .env_remove("LX_DOC_PRELUDE_REUSE")
        .env_remove("LX_FULL_PRELUDE")
        .env_remove("LX_DOC_FULL_PRELUDE")
        .env("LX_CHECK_CACHE_DIR", dir.join(".cache"));
    match mode {
        Mode::Reuse => {
            c.env("LX_PRELUDE_REUSE", "1");
        }
        Mode::Full => {
            c.env("LX_FULL_PRELUDE", "1");
        }
    }
    c.output().expect("启动 lx 失败")
}

#[derive(Clone, Copy)]
enum Mode {
    Reuse,
    Full,
}

fn assert_same(dir: &Path, args: &[&str]) -> Output {
    let reuse = check(dir, args, Mode::Reuse);
    let full = check(dir, args, Mode::Full);
    let rs = String::from_utf8_lossy(&reuse.stdout).to_string();
    let fs = String::from_utf8_lossy(&full.stdout).to_string();
    assert_eq!(
        reuse.status.code(),
        full.status.code(),
        "退出码不一致：reuse={:?} full={:?}",
        reuse.status,
        full.status
    );
    assert_eq!(rs, fs, "复用路径与全量 prelude 的诊断不一致");
    assert_eq!(
        String::from_utf8_lossy(&reuse.stderr),
        String::from_utf8_lossy(&full.stderr),
        "复用路径与全量 prelude 的 stderr 不一致"
    );
    reuse
}

const FILES: &[(&str, &str)] = &[
    ("hello.lx", "fn main() {\n    println(\"hi\")\n}\n"),
    // 语义要点：用户 `impl str` 的注册顺序必须仍然晚于 core（§6.19 覆盖通道）
    (
        "shout.lx",
        "impl str {\n    fn shout(&self): str {\n        return self.to_upper() + \"!\"\n    }\n}\n\nfn main() {\n    println(\"hi\".shout())\n    println(\"abc\".len())\n}\n",
    ),
    (
        "json.lx",
        "use core::json::Json\n\nfn main() {\n    let v = Json::Null\n    println(core::json::stringify(&v))\n}\n",
    ),
    // 跨文件模块：展开走 `expand_file_without_core` 的按需加载
    (
        "geom.lx",
        "pub fn area(r: i32): i32 {\n    return r * r\n}\n",
    ),
    (
        "mod_main.lx",
        "use @geom::area\n\nfn main() {\n    println(area(3))\n}\n",
    ),
    // 错误：语法层与语义层各一，都要逐字一致
    ("bad_type.lx", "fn main() {\n    let x: i32 = \"a\"\n}\n"),
    ("bad_syntax.lx", "fn main( {\n}\n"),
    // 警告：语句位置裸丢弃 `Option` → W0121
    (
        "warn.lx",
        "fn find(): Option<i32> {\n    return Option::Some(1)\n}\n\nfn main() {\n    find()\n}\n",
    ),
    // 内联 `mod core`（极罕见）：基线里有同名键，靠用户项后注册覆盖
    (
        "inline_core.lx",
        "mod core {\n    pub fn twice(x: i32): i32 {\n        return x + x\n    }\n}\n\nfn main() {\n    println(core::twice(4))\n}\n",
    ),
    // 泛型 + trait 默认方法：后置阶段（assoc bounds / ord impls）不得把基线条目算第二遍
    (
        "generics.lx",
        "trait Shape {\n    fn area(&self): i32\n}\n\nstruct Sq {\n    side: i32,\n}\n\nimpl Shape for Sq {\n    fn area(&self): i32 {\n        return self.side * self.side\n    }\n}\n\nfn total<T: Shape>(x: T): i32 {\n    return x.area()\n}\n\nfn main() {\n    let s = Sq { side: 3 }\n    println(total(s))\n}\n",
    ),
    // 异步：`suspend_analysis` 的种子来自基线，本文件新增的挂起链要照常传染
    (
        "async.lx",
        "async fn work(): i32 {\n    yield_now()\n    return 1\n}\n\nasync fn main() {\n    let v = work().await\n    println(v)\n}\n",
    ),
];

#[test]
fn dir_check_matches_full_prelude_byte_for_byte() {
    let dir = fixture("parity", FILES);
    assert_same(&dir, &["--verbose", "."]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn single_file_matches_full_prelude() {
    let dir = fixture("single", FILES);
    // 单文件不到 8 个单元的阈值：默认不建基线，这里强制复用与全量对照
    assert_same(&dir, &["--verbose", "shout.lx"]);
    assert_same(&dir, &["--verbose", "async.lx"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--dump-ast` 打印整个 program（含 core）：复用路径必须回落到拼接路径，
/// 否则 dump 里会少掉 6203 行标准库。
#[test]
fn dump_ast_matches_full_prelude() {
    let dir = fixture("dump", FILES);
    assert_same(&dir, &["--dump-ast", "hello.lx"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `mod core;` 是保留名 → LX0295：不注入 core 的路径没有键冲突兜底，必须显式查。
#[test]
fn mod_core_module_is_rejected_in_both_paths() {
    let dir = fixture(
        "reserved",
        &[
            ("core.lx", "pub fn f(): i32 {\n    return 1\n}\n"),
            ("usemod.lx", "mod core;\n\nfn main() {\n    println(1)\n}\n"),
        ],
    );
    let reuse = check(&dir, &["usemod.lx"], Mode::Reuse);
    let full = check(&dir, &["usemod.lx"], Mode::Full);
    assert_eq!(reuse.status.code(), Some(1), "保留名必须报错");
    assert_eq!(full.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&reuse.stdout),
        String::from_utf8_lossy(&full.stdout),
        "保留名诊断不一致"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `core/*.lx` 也复用基线，但根文件必须保留 `check_std` 豁免：这个签名若误用普通
/// 基线会报 LX0303（用户代码不允许返回 `Option<&mut T>`）。
#[test]
fn core_source_uses_std_prelude_and_matches_full() {
    let dir = fixture(
        "core-std",
        &[(
            "core/str.lx",
            "pub fn std_borrow(x: &mut i32): Option<&mut i32> {\n    return Option::Some(x)\n}\n",
        )],
    );
    let reuse = assert_same(&dir, &["--verbose", "core"]);
    assert!(
        reuse.status.success(),
        "check_std 基线不应把标准库豁免丢掉：\n{}",
        String::from_utf8_lossy(&reuse.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
