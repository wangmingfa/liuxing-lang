//! `lx` 命令行入口：`check`（词法/语法/语义）与 `build`/`run`（生成 C99）。

// M1 阶段 AST 的多数字段只被 dump 使用、部分仅为后续阶段预留。
#![allow(dead_code)]

mod ast;
mod codegen;
mod diagnostics;
mod docmd;
mod fmt;
mod lexer;
mod lsp;
mod module;
mod parser;
mod sema;

use std::process::ExitCode;

const USAGE: &str = "\
lx — Liuxing 编译器（流星）

用法：
  lx <子命令> [参数...]

子命令：
  check <文件>... [--dump-ast] [--syntax-only] [--verify-output]
        只做词法/语法/语义检查，不生成代码。
        文件可以是 .lx，也可以是 .md（抽取其中所有 ```lx 代码块逐块检查）
        .lx 里的 `mod NAME;` 会自动去磁盘加载 NAME.lx / NAME/mod.lx（只给入口文件即可）
        --dump-ast       额外打印 AST
        --syntax-only    只跑词法+语法，跳过语义
        --verify-output  仅对 .md：把每块真正跑一遍，核对行尾的 `// 输出` 注释
  build <文件.lx> [-o <可执行>] [--emit-c [<输出.c>]]
        生成可执行文件，默认放在源文件同目录、与源文件同名（Windows 上补 .exe）
        -o <名字>          指定可执行文件名或路径
        --emit-c [<路径>]   只生成 C99 源码（默认 <同名>.c），不编译
  run   <文件>...
        生成 C99 → 调用 cc 编译到临时目录 → 运行 → 清理，透传程序退出码
        .md 文件只运行含顶层 fn main 的代码块，其余跳过
  fmt   <文件.lx>... [--check] [--stdout]
        重排缩进与行内空格，不改变换行结构；字面量与跨行注释原样保留
        --check          只检查，不写文件；有差异时退出码为 1
        --stdout         结果写到标准输出，不落盘（只接受单个文件）
        就地格式化（默认）会覆盖源文件；源码有词法错误时跳过该文件并回到退出码 1

  --help, -h      显示本帮助
  --version, -V   显示版本

尚未实现（会以退出码 2 结束）：
  test  运行测试
  doc   生成文档
  new   新建项目

环境变量：
  CC                 指定 C 编译器（默认 cc，macOS 上即 clang）
  CARGO_TARGET_DIR   指定 Rust 构建产物目录（默认由 CARGO_HOME/config.toml 决定）
  LX_BIN             指定现成的 lx 可执行文件（仅 lx.sh 用）
  LX_PROFILE=release 用 release 构建（仅 lx.sh 用）
  LX_GC_THRESHOLD  覆盖 GC 阈值初值（字节，非法值退回 262144；见 DESIGN §19.2）
  LX_GC_STATS      非空时程序退出前在 stderr 打一行 GC 统计（runs/live/committed/…）
  LX_GC_REUSE=0    关闭 GC 空闲链复用（调试用，让 ASan 能抓到悬垂读）；缺省启用

退出码：
  0  成功
  1  编译/语义/代码生成错误
  2  用法错误或子命令未实现
  N  `lx run` 时被运行程序的退出码

示例：
  lx check examples/shape.lx --dump-ast
  lx check docs/*.md                            # 检查教程里所有 lx 代码块
  lx check docs/*.md --verify-output            # 再核对每行 `// 输出` 注释
  lx build examples/hello.lx                    # → examples/hello
  lx build examples/hello.lx --emit-c --c /tmp/hello.c
  lx run   examples/closures.lx
  lx run   examples/multi_file/main.lx     # 跨文件模块：只跑入口
  lx run   docs/03.variables.md                 # 只跑含 fn main 的块
  lx fmt   examples/*.lx                        # 就地格式化
  lx fmt   examples/hello.lx --check            # 只检查是否需要格式化
  lx lsp                                    # 语言服务器（stdio，供 Zed 等编辑器接入）
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("--help" | "-h") | None => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("lx {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("check") => ExitCode::from(check(&args[1..])),
        Some("build") => ExitCode::from(build(&args[1..], false)),
        Some("run") => ExitCode::from(run_cmd(&args[1..])),
        Some("fmt") => ExitCode::from(fmt_cmd(&args[1..])),
        Some("lsp") => ExitCode::from(lsp::serve()),
        Some(other) => {
            eprintln!("error: 未知命令 `{other}`\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn is_markdown(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".md") || p.ends_with(".markdown")
}

fn check(args: &[String]) -> u8 {
    let mut dump = false;
    let mut syntax_only = false;
    let mut verify = false;
    let mut files: Vec<&String> = Vec::new();
    for a in args {
        match a.as_str() {
            "--dump-ast" | "--dump" => dump = true,
            "--syntax-only" => syntax_only = true,
            "--verify-output" | "--verify" => verify = true,
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => files.push(a),
        }
    }
    if files.is_empty() {
        eprintln!("error: `check` 需要一个源文件路径");
        return 2;
    }

    let mut rc = 0u8;
    for path in files {
        rc = rc.max(check_file(path, dump, syntax_only, verify));
    }
    rc
}

fn fmt_cmd(args: &[String]) -> u8 {
    let mut check_only = false;
    let mut to_stdout = false;
    let mut files: Vec<&String> = Vec::new();
    for a in args {
        match a.as_str() {
            "--check" => check_only = true,
            "--stdout" | "-" => to_stdout = true,
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => files.push(a),
        }
    }
    if files.is_empty() {
        eprintln!("error: `fmt` 需要一个源文件路径");
        return 2;
    }
    if to_stdout && (check_only || files.len() != 1) {
        eprintln!("error: `--stdout` 只接受单个文件，且不能与 `--check` 同用");
        return 2;
    }

    let mut rc = 0u8;
    for path in files {
        if is_markdown(path) {
            eprintln!("error: `fmt` 暂不支持 Markdown（{path}）；其中的 ```lx 代码块请先用 `lx check` 校验");
            rc = rc.max(2);
            continue;
        }
        let raw = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: 无法读取 `{path}`：{e}");
                rc = rc.max(2);
                continue;
            }
        };
        // 词法错误时不做重排：span 不可信，硬改会毁掉源码。
        let Some(out) = fmt::format(&raw) else {
            eprintln!("error: `{path}` 有词法错误，未格式化（先跑 `lx check {path}`）");
            rc = rc.max(1);
            continue;
        };
        if out == raw {
            continue;
        }
        if check_only {
            println!("需要格式化: {path}");
            rc = rc.max(1);
        } else if to_stdout {
            print!("{out}");
        } else if let Err(e) = std::fs::write(path, &out) {
            eprintln!("error: 无法写入 `{path}`：{e}");
            rc = rc.max(2);
        } else {
            println!("已格式化: {path}");
        }
    }
    rc
}

fn check_file(path: &str, dump: bool, syntax_only: bool, verify: bool) -> u8 {
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: 无法读取 `{path}`: {e}");
            return 2;
        }
    };

    if is_markdown(path) {
        return docmd::check_md(path, &raw, syntax_only, verify);
    }

    // 跨文件模块：先把 `mod NAME;` 展开成 inline 块，后续各阶段无需感知多文件。
    // `sm` 负责把合并坐标的诊断翻译回原文件与行号。
    let (src, sm) = match module::expand_file(&raw, path, &module::FsResolver) {
        Ok(v) => v,
        Err(e) => {
            let d = diagnostics::Diag::new(e.code, e.msg, e.span);
            eprintln!("{}", diagnostics::render(&e.path, &e.src, &d));
            return 1;
        }
    };

    let mut diags = Vec::new();
    let tokens = lexer::lex(&src, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);
    // 语法有错就不再跑语义，避免级联噪声
    if !syntax_only && diags.is_empty() {
        let sema_diags = sema::check(&program);
        diags.extend(sema_diags);
    }

    for d in &diags {
        eprintln!("{}", sm.render(d));
    }

    // §6.7：`W` 前缀告警只提示，不阻断构建
    let errors = diagnostics::error_count(&diags);
    let warnings = diags.len() - errors;
    if errors == 0 {
        let stage = if syntax_only { "词法与语法" } else { "词法、语法与语义" };
        let tail = if warnings > 0 {
            format!("，{warnings} 个警告")
        } else {
            String::new()
        };
        println!(
            "{}: {stage}检查通过（{} 个记号{}）",
            path,
            tokens.len(),
            tail
        );
        if dump {
            print!("{}", ast::dump_program(&program));
        }
        0
    } else {
        eprintln!("\n{errors} 个错误");
        1
    }
}

/// `build` / `run`：前端检查 → 生成 C → （run 时）调用 cc 编译并执行
/// 临时可执行文件文件名：Windows 必须带 `.exe`，否则 CreateProcess 拒绝执行。
fn temp_exe_file_name(stem: &str, pid: u32, windows: bool) -> String {
    let base = format!("lx-{stem}-{pid}");
    if windows {
        format!("{base}.exe")
    } else {
        base
    }
}

fn build(args: &[String], run: bool) -> u8 {
    let mut out: Option<String> = None;      // -o：可执行文件名/路径
    let mut c_out: Option<String> = None;    // --c：C 源码输出路径
    let mut emit_c = false;                  // 只吐 C，不编译
    let mut file: Option<&String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--emit-c" | "--emit" => emit_c = true,
            "--c" => {
                emit_c = true;
                i += 1;
                match args.get(i) {
                    Some(p) => c_out = Some(p.clone()),
                    None => {
                        eprintln!("error: `--c` 需要一个输出路径");
                        return 2;
                    }
                }
            }
            "-o" | "--out" => {
                i += 1;
                match args.get(i) {
                    Some(p) => out = Some(p.clone()),
                    None => {
                        eprintln!("error: `-o` 需要一个可执行文件名");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => file = Some(&args[i]),
        }
        i += 1;
    }
    let Some(path) = file else {
        eprintln!("error: `{}` 需要一个源文件路径", if run { "run" } else { "build" });
        return 2;
    };
    if run && (emit_c || out.is_some()) {
        eprintln!("error: `run` 不接受 `--c`/`--emit-c`/`-o`；要留产物请用 `lx build`");
        return 2;
    }
    if is_markdown(path) {
        eprintln!("error: `build` 不支持 Markdown 文件；`.md` 请用 `lx check` 或 `lx run`");
        return 2;
    }

    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: 无法读取 `{path}`: {e}");
            return 2;
        }
    };
    // 跨文件模块展开（见 `mod module`）：合并源码 + 来源映射
    let (src, sm) = match module::expand_file(&raw, path, &module::FsResolver) {
        Ok(v) => v,
        Err(e) => {
            let d = diagnostics::Diag::new(e.code, e.msg, e.span);
            eprintln!("{}", diagnostics::render(&e.path, &e.src, &d));
            return 1;
        }
    };
    let mut diags = Vec::new();
    let tokens = lexer::lex(&src, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);
    if diagnostics::error_count(&diags) > 0 {
        for d in &diags {
            eprintln!("{}", sm.render(d));
        }
        eprintln!("\n{} 个错误", diagnostics::error_count(&diags));
        return 1;
    }
    diags.extend(sema::check(&program));
    // §6.7：告警照常打印，但不阻断代码生成
    for d in diags.iter().filter(|d| d.is_warning()) {
        eprintln!("{}", sm.render(d));
    }
    if diagnostics::error_count(&diags) > 0 {
        for d in diags.iter().filter(|d| !d.is_warning()) {
            eprintln!("{}", sm.render(d));
        }
        eprintln!(
            "\n{} 个错误，未生成代码",
            diagnostics::error_count(&diags)
        );
        return 1;
    }

    let (c_src, cg_diags) = codegen::generate(&program);
    if !cg_diags.is_empty() {
        for d in &cg_diags {
            eprintln!("{}", sm.render(d));
        }
        eprintln!(
            "\n{} 个代码生成错误（超出 M3.4 覆盖范围，见 README「代码生成覆盖范围」）",
            cg_diags.len()
        );
        return 1;
    }

    // 产物路径
    let src_path = std::path::Path::new(path);
    let stem = src_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out".to_string());
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());

    // 只生成 C：--emit-c / --c
    if emit_c {
        let c_path = c_out
            .clone()
            .unwrap_or_else(|| src_path.with_extension("c").to_string_lossy().to_string());
        if let Err(e) = std::fs::write(&c_path, &c_src) {
            eprintln!("error: 写入 `{c_path}` 失败: {e}");
            return 1;
        }
        println!("{path}: 已生成 C99 → {c_path}");
        return 0;
    }

    // 编译成可执行：中间 C 一律放临时目录，源码树里不留垃圾
    let c_path = std::env::temp_dir().join(format!("lx-{stem}-{}.c", std::process::id()));
    if let Err(e) = std::fs::write(&c_path, &c_src) {
        eprintln!("error: 写入临时文件 `{}` 失败: {e}", c_path.display());
        return 1;
    }

    let exe_path = if run {
        // Windows 下 CreateProcess 拒绝执行无扩展名的文件；build 分支已按
        // cfg!(windows) 补 .exe，run 的临时路径也要对齐，否则 run 必失败。
        std::env::temp_dir().join(temp_exe_file_name(&stem, std::process::id(), cfg!(windows)))
    } else {
        match &out {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                let mut p = src_path.with_extension("");
                if cfg!(windows) {
                    p = p.with_extension("exe");
                }
                p
            }
        }
    };

    let status = std::process::Command::new(&cc)
        .args(["-std=c99", "-O1", "-o"])
        .arg(&exe_path)
        .arg(&c_path)
        .status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => {
            eprintln!("error: `{cc}` 编译失败（退出码 {:?}）", s.code());
            eprintln!("       中间 C 源码保留在 `{}`，可手动检查", c_path.display());
            return 1;
        }
        Err(e) => {
            eprintln!("error: 无法执行 `{cc}`: {e}");
            return 1;
        }
    }

    if run {
        // 运行 → 清理临时产物 → 透传退出码
        let status = std::process::Command::new(&exe_path).status();
        let _ = std::fs::remove_file(&exe_path);
        let _ = std::fs::remove_file(&c_path);
        match status {
            Ok(s) => {
                if s.success() {
                    0
                } else {
                    s.code().unwrap_or(1) as u8
                }
            }
            Err(e) => {
                eprintln!("error: 运行生成的可执行文件失败: {e}");
                1
            }
        }
    } else {
        let _ = std::fs::remove_file(&c_path);
        println!("{path}: 已生成可执行文件 → {}", exe_path.display());
        0
    }
}

/// `run`：支持多个文件；`.md` 走文档代码块分支，`.lx` 走单文件编译运行
fn run_cmd(args: &[String]) -> u8 {
    let mut files: Vec<String> = Vec::new();
    for a in args {
        match a.as_str() {
            "--emit-c" | "--emit" | "--c" | "-o" | "--out" => {
                eprintln!("error: `run` 不接受 `--c`/`--emit-c`/`-o`；要留产物请用 `lx build`");
                return 2;
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => files.push(a.clone()),
        }
    }
    if files.is_empty() {
        eprintln!("error: `run` 需要一个源文件路径");
        return 2;
    }

    let mut rc = 0u8;
    for path in &files {
        if is_markdown(path) {
            match std::fs::read_to_string(path) {
                Ok(src) => rc = rc.max(docmd::run_md(path, &src)),
                Err(e) => {
                    eprintln!("error: 无法读取 `{path}`: {e}");
                    rc = rc.max(2);
                }
            }
        } else {
            rc = rc.max(build(std::slice::from_ref(path), true));
        }
    }
    rc
}

#[cfg(test)]
mod tests {
    use super::temp_exe_file_name;

    #[test]
    fn temp_exe_name_has_no_extension_on_unix() {
        assert_eq!(temp_exe_file_name("hello", 42, false), "lx-hello-42");
    }

    #[test]
    fn temp_exe_name_has_exe_extension_on_windows() {
        assert_eq!(temp_exe_file_name("hello", 42, true), "lx-hello-42.exe");
    }
}
