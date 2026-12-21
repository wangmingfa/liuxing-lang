//! `match` 子表达式下降锁定：不再发 GNU 语句表达式 `__extension__ ({ … })`。
//!
//! 语义侧跑 `tests/core/match_hoist.lx`（条件/短路/守卫/闭包/defer/嵌套/数组返回值等
//! 位置各算一遍）；形态侧读 `--emit-c`，确认用户函数里 `match` 降级出的块（含
//! `m_scrut`）不落在任何 `__extension__ ({ … })` 里，且纯 match 函数完全不出现
//! `__extension__` 与旧的 `m_end_` goto 标签。

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_source() -> (Option<i32>, String, String) {
    let entry = repo_root().join("tests/core/match_hoist.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn emit_c() -> String {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::SeqCst);
    let entry = repo_root().join("tests/core/match_hoist.lx");
    let out_path =
        std::env::temp_dir().join(format!("lx-match-hoist-{}-{n}.c", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&out_path)
        .output()
        .expect("启动 lx build 失败");
    assert!(
        out.status.success(),
        "生成 C 失败：\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c = std::fs::read_to_string(&out_path).expect("读生成 C 失败");
    let _ = std::fs::remove_file(&out_path);
    c
}

/// 按生成器排版约定切顶层函数：签名顶格且以 `{` 结尾，收尾 `}` 顶格独占一行。
fn top_level_fns(c: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut open: Option<(usize, usize)> = None;
    while pos < c.len() {
        let end = c[pos..].find('\n').map(|i| pos + i).unwrap_or(c.len());
        let line = &c[pos..end];
        match open {
            Some((start, sig_end)) => {
                if line == "}" {
                    out.push((&c[start..sig_end], &c[start..pos]));
                    open = None;
                }
            }
            None => {
                let is_sig = (line.starts_with("static ") || line.starts_with("int main("))
                    && line.contains('(')
                    && line.ends_with('{');
                if is_sig {
                    open = Some((pos, end));
                }
            }
        }
        if end == c.len() {
            break;
        }
        pos = end + 1;
    }
    out
}

/// 逐个扫描 `__extension__ ({ … })` 的作用域正文（按花括号配对，跳过字符串字面量）。
fn extension_bodies<'a>(body: &'a str) -> Vec<&'a str> {
    let bytes = body.as_bytes();
    let mut out = Vec::new();
    let mut idx = 0usize;
    while let Some(k) = body[idx..].find("__extension__") {
        let k = idx + k;
        let Some(rel_brace) = body[k..].find('{') else {
            break;
        };
        let start = k + rel_brace;
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        let mut j = start;
        while j < bytes.len() {
            let ch = bytes[j] as char;
            if in_str {
                if esc {
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == '"' {
                    in_str = false;
                }
            } else if ch == '"' {
                in_str = true;
            } else if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            j += 1;
        }
        if j >= bytes.len() {
            out.push(&body[start..]);
            break;
        }
        out.push(&body[start..=j]);
        idx = j + 1;
    }
    out
}

#[test]
fn match_hoist_runtime_behaves_like_nested_expressions() {
    let (code, stdout, stderr) = run_source();
    assert_eq!(
        code,
        Some(0),
        "match_hoist.lx 运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let want = "\
1
5
8
112
21
3
110
10
20
15
2
1
4
defer:zero
1
5
6
v=100
unit0
1052
v=200
unit1
59
";
    assert_eq!(stdout, want, "match_hoist.lx 输出不符\nstderr:\n{stderr}");
}

#[test]
fn match_lowering_avoids_gnu_statement_expression() {
    let c = emit_c();
    let fns = top_level_fns(&c);
    let mut saw_match_fn = false;
    for (sig, body) in &fns {
        let is_user = sig.contains("lx_mh_") || sig.starts_with("int main(");
        if !is_user {
            continue;
        }
        if body.contains("m_scrut") {
            saw_match_fn = true;
        }
        let exts = extension_bodies(body);
        for ext in exts {
            assert!(
                !ext.contains("m_scrut"),
                "`match` 仍落在 __extension__ 语句表达式里：\n{sig}\n{ext}"
            );
        }
        assert!(
            !body.contains("m_end_"),
            "守卫 match 不应再发 goto 标签（defer 重复内联会撞名）：\n{sig}"
        );
    }
    assert!(
        saw_match_fn,
        "生成 C 里没找到任何降级后的 match 块（m_scrut），断言空转"
    );

    // 这些函数的源文件里只有 match 类降级，没有依赖语句表达式的其它语法：
    // 整个函数体应当一个 `__extension__` 都不出现。
    for name in [
        "lx_mh_sum",
        "lx_mh_eval",
        "lx_mh_while_cond",
        "lx_mh_guard",
        "lx_mh_if",
        "lx_mh_closure",
    ] {
        let sig = fns
            .iter()
            .find(|(sig, _)| sig.contains(name))
            .unwrap_or_else(|| panic!("生成 C 里找不到函数 {name}"));
        assert!(
            !sig.1.contains("__extension__"),
            "{name} 仍生成 GNU 语句表达式：\n{}",
            sig.1
        );
        assert!(
            sig.1.contains("m_scrut"),
            "{name} 应当包含降级后的 match 块"
        );
    }
}
