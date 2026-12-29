//! codegen 发射顺序确定性：同一份源码两次（独立进程）生成的 C 产物必须逐字节一致。
//!
//! 原缺陷：`poll_cache` 是 `HashMap`，`lx_*_poll` 的前置声明与定义按 HashMap
//! 迭代序发射——迭代序随进程随机种子变化，同一份二进制连跑两次拿到不同 md5
//! （差异全在 poll 段）。修法是把 `poll_cache` 换成 `BTreeMap`，poll 段按键
//! 字典序发射；其余声明段本就由 `*_order` 有序 Vec 或发射前排序的键表驱动。
//!
//! 注意：站点表里嵌了源码绝对路径，所以多轮必须写进**同一个**临时源码文件，
//! 只换输出 C 文件，否则路径差异会被误判成顺序漂移。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// 多 poll 源码：三个挂起 async fn，poll_cache 里不止一条记录。
const SOURCE: &str = "\
async fn zetaTask(): i32 {
    yield_now().await
    7
}

async fn alphaTask(): i32 {
    1
}

async fn betaTask(): i32 {
    yield_now().await
    3
}

fn main() {
    task_group {
        let a = spawn zetaTask().await
        println(a.await)
        let b = spawn betaTask().await
        println(b.await)
    }
}
";

/// 共享临时目录：源码只写一份，多轮各自输出 C 文件。
fn shared_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-codegen-det-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let entry = dir.join("probe.lx");
    if !entry.exists() {
        fs::write(&entry, SOURCE).expect("写临时源码失败");
    }
    dir
}

fn emit_c(dir: &PathBuf, tag: &str) -> String {
    let entry = dir.join("probe.lx");
    let out = dir.join(format!("probe-{tag}.c"));
    let st = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&out)
        .output()
        .expect("启动 lx build 失败");
    assert!(
        st.status.success(),
        "生成 C 失败：{}",
        String::from_utf8_lossy(&st.stderr)
    );
    fs::read_to_string(&out).expect("读生成 C 失败")
}

/// 三个独立进程各生成一次，C 产物必须逐字节一致。
#[test]
fn emit_c_is_byte_deterministic() {
    let dir = shared_dir();
    let first = emit_c(&dir, "a");
    let second = emit_c(&dir, "b");
    let third = emit_c(&dir, "c");
    assert_eq!(
        first, second,
        "两次生成的 C 产物不一致（poll 段顺序漂移？）"
    );
    assert_eq!(first, third, "第三次生成的 C 产物不一致");
}

/// poll 前置声明按键字典序排列（BTreeMap 发射口径）。
#[test]
fn poll_prototypes_emit_in_lexical_order() {
    let dir = shared_dir();
    let c = emit_c(&dir, "order");
    let mut names: Vec<&str> = c
        .lines()
        .filter_map(|line| {
            let m = line
                .strip_prefix("static int lx_")?
                .strip_suffix("_poll(void *_envv, void *_ret, void *_w);")?;
            Some(m)
        })
        .collect();
    names.dedup();
    assert!(names.len() >= 2, "应至少有两条 poll 原型：{names:?}");
    let mut sorted: Vec<&str> = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "poll 原型应按键字典序发射：{names:?}");
}

/// 仓库里的 race 例子（多个 async fn + 两个 race 站点）两次生成也必须一致。
#[test]
fn race_example_is_deterministic() {
    let entry = repo_root().join("examples").join("async").join("race.lx");
    let dir = std::env::temp_dir().join(format!("lx-codegen-det-race-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let mut texts = Vec::new();
    for tag in ["a", "b"] {
        let out = dir.join(format!("race-{tag}.c"));
        let st = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("build")
            .arg(&entry)
            .arg("--emit-c")
            .arg("--c")
            .arg(&out)
            .output()
            .expect("启动 lx build 失败");
        assert!(
            st.status.success(),
            "race.lx 生成 C 失败：{}",
            String::from_utf8_lossy(&st.stderr)
        );
        texts.push(fs::read_to_string(&out).expect("读生成 C 失败"));
    }
    assert_eq!(texts[0], texts[1], "race.lx 两次生成的 C 产物不一致");
}

/// LX0250 的类型定位：报错箭头应落在参数类型/返回类型本身，而不是整条 `fn`。
#[test]
fn unsupported_type_diag_points_at_type() {
    let dir = std::env::temp_dir().join(format!("lx-codegen-diag-span-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let cases = [
        (
            "param",
            "pub fn take(x: !): i32 {\n    return 0\n}\n",
            "代码生成暂不支持该参数类型",
        ),
        (
            "ret",
            "pub fn take(): ! {\n}\n",
            "代码生成暂不支持返回类型 `!`",
        ),
    ];
    for (tag, src, msg) in cases {
        let entry = dir.join(format!("{tag}.lx"));
        fs::write(&entry, src).expect("写临时源码失败");
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("build")
            .arg(&entry)
            .arg("--emit-c")
            .arg("--c")
            .arg(dir.join(format!("{tag}.c")))
            .output()
            .expect("启动 lx build 失败");
        assert!(!out.status.success(), "应报 LX0250：{tag}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("LX0250") && err.contains(msg),
            "诊断不符：\n{err}"
        );
        assert!(
            err.contains(":1:16"),
            "箭头应指向第 16 列的 `!` 类型，而不是 `fn`：\n{err}"
        );
        assert!(
            err.contains("  |                ^"),
            "caret 应位于类型下方：\n{err}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}
