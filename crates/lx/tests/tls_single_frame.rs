//! ③ §9 阶段 5：函数级单帧 + `switch (_lx_st)` 展开分派。
//!
//! 阶段 5 之前，每个需要帧的块各发一次 `setjmp`，展开先落回最近一层块帧，
//! 再一层层往上弹。阶段 5 把整函数的降落垫收成一个：函数入口压 `_lx_fn`、
//! 只 `setjmp` 一次，块级展开靠函数内的 `_lx_st` 分派到对应块的清理序列。
//!
//! 这里守三件事：
//!
//! 1. 语义完全等价——`tests/core/unwind_single_frame.lx` 覆盖「嵌套块正常退出
//!    后外层继续」「从最内层早退」「panic 越过整条函数单帧」三条路径，
//!    `-O0/-O1/-O2` 三档输出必须逐字节相同；
//! 2. 形态真的变了——每个 C 函数最多一个 `lx_setjmp(`，且有块的函数只剩
//!    入口那一个，块体里不再有降落垫；
//! 3. 分派表真的接上了——`switch (_lx_st)` 的 `case` 数与带帧块数对得上。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// `-O` 只认命令行最后一个：包一层 `cc "$@" -O<n>`，让 `lx` 自己那条
/// `-std=c11 -O1 -pthread` 被后面的旗标盖掉。
#[cfg(unix)]
fn cc_with_opt(opt: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    // 同一个测试二进制里的多个用例会并发跑，pid 相同、opt 也可能相同：
    // 文件名必须逐次唯一，否则一边 `fs::write` 截断、另一边 `exec` 就撞
    // `Text file busy (ETXTBSY)`。
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "lx-cc-singleframe-{opt}-{}-{n}.sh",
        std::process::id()
    ));
    std::fs::write(&path, format!("#!/bin/sh\nexec cc \"$@\" {opt}\n"))
        .expect("写 cc 包装脚本失败");
    let mut perm = std::fs::metadata(&path)
        .expect("stat cc 包装脚本失败")
        .permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&path, perm).expect("chmod cc 包装脚本失败");
    path
}

#[cfg(not(unix))]
fn cc_with_opt(_opt: &str) -> PathBuf {
    PathBuf::from("cc")
}

fn run_once(name: &str, opt: &str) -> (Option<i32>, String, String) {
    let entry = repo_root().join("tests/core").join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .env("CC", cc_with_opt(opt))
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn check(name: &str, want_out: &str, want_code: i32) {
    let mut seen: Vec<(String, Option<i32>)> = Vec::new();
    for opt in ["-O0", "-O1", "-O2"] {
        let (code, stdout, stderr) = run_once(name, opt);
        assert!(
            !stderr.contains("panicked"),
            "{name} {opt}：codegen 断言 panic\nstderr:\n{stderr}"
        );
        assert_eq!(
            code,
            Some(want_code),
            "{name} {opt} rc 不符\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_eq!(
            stdout, want_out,
            "{name} {opt} stdout 不符\nstderr:\n{stderr}"
        );
        seen.push((stdout, code));
    }
    assert!(
        seen.iter().all(|x| *x == seen[0]),
        "{name}：三档不一致 {seen:?}"
    );
}

fn emit_c(name: &str) -> String {
    // 同一个用例文件会被好几个用例共用，路径必须逐次唯一：一边 `fs::write`
    // 一边被另一个用例删掉，另一边 `read_to_string` 就是 NotFound。
    static EMIT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = EMIT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let entry = repo_root().join("tests/core").join(name);
    let out = std::env::temp_dir().join(format!(
        "lx-singleframe-{name}-{}-{n}.c",
        std::process::id()
    ));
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
        "{name} 生成 C 失败：{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let c = std::fs::read_to_string(&out).expect("读生成 C 失败");
    let _ = std::fs::remove_file(&out);
    c
}

/// 抠出 C 里某个函数从签名到配对 `}` 的正文。函数名稳定、块编号不稳定，
/// 所以断言只认函数名与结构，不认 `_lx_u*` 的号码。
fn fn_body<'a>(c: &'a str, sig: &str) -> &'a str {
    let s = c
        .find(sig)
        .unwrap_or_else(|| panic!("生成的 C 里找不到函数：{sig}"));
    let rest = &c[s..];
    let e = rest
        .find("\n}\n")
        .unwrap_or_else(|| panic!("函数 {sig} 没有闭合"));
    &rest[..e]
}

/// 顶格切出全部 C 函数正文。生成器的排版约定是「函数签名顶格、收尾 `}` 顶格独占
/// 一行」，内层块的 `}` 都带缩进；`#define` 续行的花括号也不顶格独占一行，
/// 所以不会被当成函数尾。只认「`static ` 开头且带 `(` 且以 `{` 结尾」的签名行，
/// 顺带避开顶格的静态数组初始化。
fn top_level_fns(c: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut open: Option<usize> = None;
    while pos < c.len() {
        let end = c[pos..].find('\n').map(|i| pos + i).unwrap_or(c.len());
        let line = &c[pos..end];
        match open {
            Some(s) => {
                if line == "}" {
                    out.push(&c[s..pos]);
                    open = None;
                }
            }
            None => {
                let is_sig = (line.starts_with("static ") || line.starts_with("int main("))
                    && line.contains('(')
                    && line.ends_with('{');
                if is_sig {
                    open = Some(pos);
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

fn setjmps(c: &str) -> usize {
    c.matches("lx_setjmp(").count()
}

/// 三条路径都能跑：嵌套块退出后继续、早退、panic 越过单帧；三档逐字节一致
#[test]
fn single_frame_paths_agree_across_opt_levels() {
    check(
        "unwind_single_frame.lx",
        "4\n2\n7\n3\n2\n50\n2\n1\n1103\n1\n2\n3\n1\n2\n12\n15\n22\n22\n42\n21\n11\n",
        101,
    );
}

/// 每个 C 函数最多一个降落垫；带帧的函数恰好一个，且块体里不再有 `setjmp`
#[test]
fn every_c_function_has_at_most_one_setjmp() {
    let c = emit_c("unwind_single_frame.lx");
    let fns = top_level_fns(&c);
    assert!(
        fns.len() > 20,
        "只切出 {} 个顶层函数，切分逻辑坏了",
        fns.len()
    );
    let mut with_pad = 0usize;
    for f in &fns {
        let sig = f.lines().next().unwrap_or("<空>");
        let n = setjmps(f);
        assert!(
            n <= 1,
            "{sig} 里有 {n} 个 lx_setjmp(，函数级单帧被破了：\n{f}"
        );
        if n == 1 {
            with_pad += 1;
            // 语言层函数（每个都带清理报告）的入口那次必须是函数级帧；
            // 运行时自己的降落垫（任务体 `lx_rt_run` / `LX_GUARD`）本轮不动。
            if !f.contains("lx_cleanup_report _lx_rep = {0};") {
                continue;
            }
            // `drop()` 体按 §7.3 保持逐块压栈（语句级 `LX_GUARD` 禁止 goto 跳入，
            // 见 gen_method 的 drop 分支）；这里只保留「最多一个 setjmp」的约束。
            if sig.contains("_drop(") {
                continue;
            }
            // async 状态机 poll 使用任务运行时专用的函数级 `_lx_usm` 帧（入口唯一
            // 一次 setjmp），展开分派由 `e->_state` 状态机管理，不套普通函数的
            // `_lx_fn`/`_lx_st` 分派表；上面的 n <= 1 已保证它没有多余降落垫。
            if sig.contains("_poll(")
                && f.contains("lx_setjmp(_lx_usm.jb)")
                && f.contains("switch (e->_state)")
            {
                continue;
            }
            assert!(
                f.matches("lx_setjmp(_lx_fn.jb)").count() == 1,
                "{sig} 的降落垫不是函数级帧：\n{f}"
            );
            // 有了函数级帧就必须有对应的展开分派表
            assert!(
                f.contains("switch (_lx_st) {"),
                "{sig} 压了函数级帧却没有分派表：\n{f}"
            );
        } else {
            assert!(
                !f.contains("_lx_st") && !f.contains("lx_unwind_frame _lx_fn;"),
                "{sig} 没压帧却留了单帧装置：\n{f}"
            );
        }
    }
    assert!(with_pad >= 6, "带帧函数只有 {with_pad} 个，用例没覆盖到");
}

/// match 臂带块（块内还有 while/if 与局部 defer）不能退回块级 setjmp：
/// 整条函数只保留入口函数级帧，臂块通过 `_lx_st` 分派接入。
#[test]
fn match_arm_blocks_stay_single_frame() {
    let c = emit_c("unwind_single_frame.lx");
    let m = fn_body(&c, "static int64_t lx_match_blocks(int64_t a0) {");
    assert_eq!(setjmps(m), 1, "match 臂带块产生了多个 lx_setjmp：\n{m}");
    assert!(
        m.contains("lx_setjmp(_lx_fn.jb)"),
        "只应保留入口函数级帧：\n{m}"
    );
    assert!(
        m.contains("switch (_lx_st) {"),
        "臂块应接入函数级展开分派表：\n{m}"
    );
}

/// async 状态机 poll 与普通函数同为函数级单帧：poll 内分支块（if/match）
/// 不发块级 `lx_setjmp`，每个 poll 恰好入口一个 `_lx_usm` 垫。
/// AsyncTcpStream 的 `quiesce`（if/match 分支）曾在落地时生成 3 个 setjmp，
/// 现已收口；本断言把「poll 单帧」从 `every_c_function_has_at_most_one_setjmp`
/// 的豁免变成正向锁。
#[test]
fn poll_functions_are_single_frame() {
    let c = emit_c("async_tcp_stream.lx");
    let mut polls = 0usize;
    for f in top_level_fns(&c) {
        let sig = f.lines().next().unwrap_or("<空>");
        if !sig.contains("_poll(void") {
            continue;
        }
        polls += 1;
        assert!(setjmps(f) <= 1, "poll 函数 {sig} 的降落垫不止一个：\n{f}");
        // 带清理报告的是编译器生成的状态机 poll（任务体/async 方法）：必须
        // 恰好入口一个 `_lx_usm` 垫 + 状态机 switch；运行时的简单 future
        // poll（yieldnow/sleep/net）无帧需求，setjmp 为 0。
        if f.contains("lx_cleanup_report _lx_rep = {0};") {
            assert_eq!(setjmps(f), 1, "状态机 poll {sig} 的降落垫数量不对：\n{f}");
            assert!(
                f.contains("lx_setjmp(_lx_usm.jb)") && f.contains("switch (e->_state)"),
                "状态机 poll {sig} 不是入口单帧 + 状态机 switch 形态：\n{f}"
            );
        }
        // 块级帧（旧形态 `lx_frame_enter` 压链）不得出现在任何 poll 里
        assert!(
            !f.contains("lx_frame_enter("),
            "poll 函数 {sig} 里有块级帧：\n{f}"
        );
    }
    assert!(
        polls >= 4,
        "async_tcp_stream.lx 只切出 {polls} 个 poll 函数，用例没覆盖到"
    );
}

/// 分派表接得上：每个 `case N:` 都对得上一个 `_lx_clean_N` 标签
#[test]
fn dispatch_table_cases_match_clean_labels() {
    let c = emit_c("unwind_single_frame.lx");
    let crossed = fn_body(&c, "static int64_t lx_crossed(int64_t a0) {");
    let mut n_case = 0usize;
    let mut rest = crossed;
    while let Some(i) = rest.find("        case ") {
        let tail = &rest[i + "        case ".len()..];
        let semi = tail.find(';').expect("分派表的 case 没有分号");
        let stmt = &tail[..semi];
        let (num, target) = stmt
            .split_once(": goto ")
            .unwrap_or_else(|| panic!("case 不是 goto 形态：{stmt:?}"));
        assert!(
            num.chars().all(|ch| ch.is_ascii_digit()),
            "分派号不是数字：{num:?}"
        );
        let fid = target
            .strip_prefix("_lx_clean_")
            .unwrap_or_else(|| panic!("case {num} 没跳去清理序列：{stmt:?}"));
        // 标签必须也在同一个函数里（`goto` 不能跳进别的函数）
        let label = format!("    _lx_clean_{fid}:;");
        assert!(
            crossed.contains(&label),
            "case {num} 的标签 `{label}` 不在本函数里：\n{crossed}"
        );
        n_case += 1;
        rest = &tail[semi..];
    }
    // `panic("boom")` 在 `while` 体里（一层块帧），加上函数体自己那层
    assert!(n_case >= 1, "`lx_crossed` 没有展开分派表：\n{crossed}");
    // 展开落在函数里唯一那一个降落垫上
    assert_eq!(
        setjmps(crossed),
        1,
        "`lx_crossed` 的降落垫不止一个：\n{crossed}"
    );
    // 正常路径不退化成「停在 0」：块尾一定要把 `_lx_st` 退回外层号
    assert!(
        crossed.matches("_lx_st = ").count() >= 3,
        "`lx_crossed` 的 `_lx_st` 赋值太少，展开后回不到外层：\n{crossed}"
    );
}

/// 分派号越界必须当场中止，不能静默 `goto _lx_clean_fn` 把该跑的清理跳过。
///
/// `_lx_st` 的合法值只有两种：`0`（panic 打在函数体顶层，不在任何带帧块里）
/// 和某个 `case N` 的号。落到别的号说明记录与分派表脱节，是编译器自己的 bug，
/// 所以要留一条 release 也有效的兜底（用 `fprintf`+`abort`，不是 `assert`）。
#[test]
fn bad_dispatch_state_aborts_instead_of_skipping_cleanup() {
    let c = emit_c("unwind_single_frame.lx");
    let crossed = fn_body(&c, "static int64_t lx_crossed(int64_t a0) {");
    assert!(
        crossed.contains("            if (_lx_st == 0) goto _lx_clean_fn;"),
        "退出到 0 是合法路径，不能被兜底拦住：\n{crossed}"
    );
    assert!(
        crossed.contains("            goto _lx_bad_st;"),
        "越界号没有跳去兜底块：\n{crossed}"
    );
    let bad = crossed
        .find("_lx_bad_st:;")
        .expect("没有兜底标签 `_lx_bad_st`");
    let clean = crossed
        .find("_lx_clean_fn:;")
        .expect("没有 `_lx_clean_fn` 标签");
    assert!(
        bad < clean,
        "兜底块必须在 `_lx_clean_fn` 之前（先判越界再收尾）：\n{crossed}"
    );
    let guard = &crossed[bad..clean];
    assert!(guard.contains("abort();"), "兜底块没有中止：{guard}");
    // 报错信息要能定位：函数名 + 分派号，否则等于静默
    assert!(
        guard.contains("__func__") && guard.contains("(int)_lx_st"),
        "兜底信息里没带函数名/分派号：{guard}"
    );
    // 正常路径：函数体跑完直接落到 `_lx_clean_fn`，不进入兜底块
    assert!(
        crossed.contains("    goto _lx_clean_fn;\n_lx_bad_st:;"),
        "函数体尾部没有绕过兜底块：\n{crossed}"
    );
}

/// 兜底只发给单帧函数：旧形态（没有 `_lx_st`）的 C 函数一个字节都不能多。
#[test]
fn guard_only_emitted_for_single_frame_functions() {
    let c = emit_c("unwind_single_frame.lx");
    let mut framed = 0usize;
    let mut plain = 0usize;
    for body in top_level_fns(&c) {
        if body.contains("_lx_bad_st") {
            framed += 1;
            assert!(
                body.contains("volatile int _lx_st"),
                "没有 `_lx_st` 的函数不该带兜底：\n{body}"
            );
        } else {
            plain += 1;
        }
    }
    assert!(framed > 0, "一个单帧函数都没带兜底");
    assert!(plain > 0, "这个用例里应该还有旧形态函数");
}
