//! `lx` 命令行入口：`check`（词法/语法/语义）与 `build`/`run`（生成 C99）。

// M1 阶段 AST 的多数字段只被 dump 使用、部分仅为后续阶段预留。
#![allow(dead_code)]

mod ast;
mod astcodec;
mod buildcfg;
mod cachecodec;
mod cachegc;
mod cachepaths;
mod check_snap;
mod codegen;
mod compile_status;
mod constint;
mod csplit;
mod dce;
mod derive;
mod dev;
mod diagnostics;
mod docgen;
mod docmd;
mod dsl;
mod dslcfg;
mod du;
mod fcache;
mod fmt;
mod gitdep;
mod globals;
mod lexer;
mod lint;
mod lockfile;
mod lower;
mod lsp;
mod lxpkg;
mod manifest;
mod modnames;
mod module;
mod newpkg;
mod parser;
mod paths;
mod pcache;
mod prelude;
mod refgen;
mod regex_literal;
mod sema;
mod semver;

use buildcfg::{BuildSpec, Target};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::Hasher;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// 构建路径的 stderr 输出：编译进度行活动时先清行再打印。
macro_rules! note {
    ($($arg:tt)*) => {
        crate::compile_status::note(format_args!($($arg)*))
    };
}
/// 与 `eprint!` 对应（不加换行）。
macro_rules! note_raw {
    ($($arg:tt)*) => {
        crate::compile_status::note_raw(format_args!($($arg)*))
    };
}

/// 读入口文件同目录的 `lx.toml`，出错时把完整诊断文本作为 `Err` 返回。
fn load_manifest_msg(path: &str) -> Result<manifest::PackageGraph, String> {
    load_manifest_msg_locked(path, false)
}

fn load_manifest_msg_locked(path: &str, locked: bool) -> Result<manifest::PackageGraph, String> {
    manifest::load_graph_with(path, locked)
        .map_err(|e| format!("error[{}]: {}\n  --> {}\n", e.code, e.msg, e.path))
}

/// 读入口文件同目录的 `lx.toml`。出错时打印并返回 `None`。
/// 入口文件所在目录（`lx.dsl.toml` 的作用域起点）。
fn dsl_config_dir(path: &str) -> String {
    paths::parent(path)
}

/// 加载入口文件的 `lx.dsl.toml`（单文件模式从入口目录向上找；包根只看同目录）。
pub(crate) fn load_dsl_config(path: &str) -> dslcfg::LoadedConfig {
    dslcfg::load_for(&dsl_config_dir(path))
}

/// 渲染配置诊断（`LX0366`/`LX0360`）：定位指向 `lx.dsl.toml` 本身。
pub(crate) fn render_config_diags(loaded: &dslcfg::LoadedConfig) -> Vec<String> {
    loaded
        .diags
        .iter()
        .map(|d| diagnostics::render_terminal(&loaded.path, &loaded.source, d))
        .collect()
}

/// 渲染多作用域配置诊断（每条定位到各自的 `lx.dsl.toml`）。
pub(crate) fn render_scopes_diags(scopes: &dslcfg::DslScopes) -> Vec<String> {
    let mut out = Vec::new();
    for loaded in scopes.loaded() {
        out.extend(render_config_diags(loaded));
    }
    out
}

/// 配置缓存键里的稳定文本：所有作用域配置的路径 + 原文（按路径排序；无配置为空串）。
fn dsl_config_key(scopes: &dslcfg::DslScopes) -> String {
    scopes.cache_key()
}

/// 解析命令行收集到的 `-D`/`--define` 原始 `KEY=VALUE` 列表。
fn parse_cli_defines(specs: &[String]) -> Result<Vec<(String, manifest::ConstValue)>, String> {
    specs
        .iter()
        .map(|s| manifest::parse_global_define(s))
        .collect()
}

fn load_manifest(path: &str) -> Option<manifest::PackageGraph> {
    load_manifest_locked(path, false)
}

fn load_manifest_locked(path: &str, locked: bool) -> Option<manifest::PackageGraph> {
    match load_manifest_msg_locked(path, locked) {
        Ok(m) => Some(m),
        Err(msg) => {
            eprint!("{msg}");
            None
        }
    }
}

/// `build`/`run` 不给文件时：按当前目录 `lx.toml` 的 `[[bin]]` 挑入口。
fn pick_entry_bin(want: Option<&str>) -> Result<(String, String), String> {
    pick_entry_bin_in(".", want)
}

/// 从指定包目录的 `lx.toml` 挑 `[[bin]]` 入口。
///
/// 返回 `(入口源文件, [[bin]] 的 name)`；`Bin.path` 已按清单目录拼好，
/// 所以目录参数可以原样交给后续的清单/依赖加载链路。
fn pick_entry_bin_in(dir: &str, want: Option<&str>) -> Result<(String, String), String> {
    let m = match manifest::load_dir(dir) {
        Ok(m) => m,
        Err(e) => return Err(format!("[{}] {}: {}", e.code, e.path, e.msg)),
    };
    if m.bins.is_empty() {
        return Err(if dir == "." {
            "当前没有给源文件，而目录下的 `lx.toml` 里也没有 `[[bin]]`；给一个文件路径，或在清单里写 `[[bin]]`".to_string()
        } else if !std::path::Path::new(&crate::paths::join(dir, "lx.toml")).exists() {
            format!(
                "目录 `{dir}` 下没有 `lx.toml`；给一个源文件路径，或用 `lx new <目录>` 生成包骨架"
            )
        } else {
            format!(
                "目录 `{dir}` 下的 `lx.toml` 里没有 `[[bin]]`；给一个源文件路径，或在清单里写 `[[bin]]`"
            )
        });
    }
    m.select_bin(want).map(|b| (b.path.clone(), b.name.clone()))
}

/// 产物路径：入口源文件同目录，用 `[[bin]]` 的 name 命名。
fn bin_out_path(entry: &str, name: &str) -> String {
    match entry.rfind('/') {
        Some(i) => format!("{}/{}", &entry[..i], name),
        None => name.to_string(),
    }
}

const USAGE: &str = "\
lx — Liuxing 编译器（流星）

用法：
  lx <子命令> [参数...]

子命令：
  check <文件|目录>... [-j N] [-D KEY=VALUE]... [--target <os-arch>] [--verbose] [--dump-ast] [--syntax-only] [--verify-output] [--no-cache] [--stream] [--update]
        只做词法/语法/语义检查，不生成代码。
        文件可以是 .lx，也可以是 .md（抽取其中所有 ```lx 代码块逐块检查）
        给目录时递归查找其中的 .lx / .md / .markdown，跳过以 `.` 开头的隐藏项和符号链接
        .lx 里的 `mod NAME;` 会自动去磁盘加载 NAME.lx / NAME/mod.lx（只给入口文件即可）
        -j N             多文件检查并行度，默认 CPU 核数的 1/3（最小 1）；`-j 1` 串行
                         （.lx 按文件并行、.md 按块并行、多个 .md 依次处理）
        --verbose, -v    打印每个文件/代码块的通过、跳过明细（默认只显示告警、错误和汇总）
        --dump-ast       额外打印 AST
        --syntax-only    只跑词法+语法，跳过语义
        --verify-output  仅对 .md：把每块真正跑一遍，核对行尾的 `// 输出` 注释
                         块跑不通（编不过 / 运行非零退出）算失败；要演示 panic
                         就在围栏写 should-panic，那种块反过来要求非零退出
        --no-cache       关闭检查结果缓存（.lx 源文件与 .md 代码块），本次全部重新检查
        --stream         边检查边输出：每个文件查完立刻打印它的诊断，不等全部完成
                         （输出按完成顺序，不再保证与串行逐字节一致；汇总仍在末尾）
        -D KEY=VALUE     覆盖/补充编译期变量（源码里写 `LX_KEY`；可重复；同 --define）
        --target <os-arch> 检查时按该目标系统求值 `LX_OS`/`LX_ARCH`/`LX_TARGET` 与 `[consts.<os>]`（优先于 LX_TARGET；默认宿主）
        --update         刷新诊断快照：源文件旁带专属标记的 `<文件>.snap` 会把
                         `lx check` 变成快照判定——期望产生诊断且诊断与快照逐字节一致，
                         error 用例退出码 1、warning 用例退出码 0（快照里声明），
                         符合算通过（汇总显示 `Snapshots N matched`）。
                         首次：先 touch `<文件>.lx.snap` 再 `lx check --update <文件>.lx`。
  build [<文件.lx|包目录>] [-D KEY=VALUE]... [-o <可执行>] [--emit-c] [--c <输出.c>] [--split] [--dev-module] [--no-bundle] [--no-hooks] [--locked] [--bin <名字>] [--target <os-arch>] [--sysroot <路径>] [--cc <编译器>]
        生成可执行文件，默认放在源文件同目录、与源文件同名（Windows 上补 .exe）
        给目录（含 lx.toml）或什么都不给时按该目录的 [[bin]] 选入口（只有一个直接用，多个要 --bin）
        -o <名字>          指定可执行文件名或路径（别名 --out）
        --emit-c          只生成 C99 源码（默认 <同名>.c），不编译（别名 --emit）
        --c <路径>        同 --emit-c 并指定输出路径（与 --split 同用时是输出目录）
        --dev-module     产出共享库（.dylib/.so/.dll），只导出 #[export] 符号
        --no-bundle      即使 lx.toml 声明了 [bundle] 也只构建、不打包（--emit-c/--c/--dev-module 自动跳过打包）
        --no-hooks       不执行 lx.toml 的 [hooks] post_build 构建后钩子
        若入口包 lx.toml 有 [bundle]，构建成功后按宿主 OS 自动生成 dmg / NSIS 安装器 exe / AppImage
        到 [bundle] out_dir（默认 <包根>/dist）；只支持宿主本机打包，跨目标请加 --no-bundle
        声明 [bundle] 的包未给 -o 时，默认可执行文件也输出到该 out_dir（dist/<bin>，-o 优先）
        构建成功后可执行 [hooks] post_build 命令（按宿主 OS 选择 macos/windows/linux/default；
        --no-bundle 跳过打包后置钩子；lx run/--emit-c/--dev-module 不执行）
        --split          每个模块单独出一个 .o 再链接（C14）：产物是
                         lx_rt.h/.c + lx_prog.h + 每模块一个 u_<模块>.c
                         与 --emit-c 同用时，--c <目录> 表示输出目录
        --locked         只校验 lx.lock、不自动更新（对不上报 LX0293）
        --bin <名字>      选 [[bin]] 里的哪个入口；产物名用 [[bin]] 的 name
        --target <os-arch> 构建目标（如 macos-aarch64/linux-x86_64）；优先于 LX_TARGET；也决定 `LX_OS`/`LX_ARCH`/`LX_TARGET` 与 `[consts.<os>]`
        --sysroot <路径> 交叉编译的目标 sysroot（GCC/clang 的 --sysroot=<路径>）
        --cc <编译器>     覆盖 CC 环境变量（交叉编译器前缀，如 aarch64-linux-gnu-gcc）
        -D KEY=VALUE     设置编译期变量 `LX_KEY`（也可 --define KEY=VALUE / --define=KEY=VALUE；可重复）
                         值推断：裸 true/false → bool、裸整数 → i64、其余 → str；覆盖 lx.toml [consts] 与 LX_DEFINE_*
                         `-D PKG_VERSION=v1.2.3` / `-D PKG_NAME=...` 可覆盖入口包的 `LX_PKG_VERSION` / `LX_PKG_NAME`
                         及 `{ pkg = \"version\" / \"name\" }`（恒按 str，依赖包仍取各自 lx.toml；OS/ARCH/TARGET 不可覆盖）
  run   [<文件|包目录>...] [-D KEY=VALUE]... [--split] [--bin <名字>] [--target <os-arch>] [--sysroot <路径>] [--cc <编译器>]
        生成 C99 → 调用 cc 编译到临时目录 → 运行 → 清理，透传程序退出码
        --split          按模块分别编译成 .o 再链接
        .md 文件只运行含顶层 fn main 的代码块，其余跳过
        给目录（含 lx.toml）时按该目录的 [[bin]] 选入口，多个入口要 --bin
        --bin <名字>      不给位置时按当前目录 lx.toml 的 [[bin]] 选入口（同 build）
        --target/--sysroot/--cc  同 build（run 也走完整构建）
        -D KEY=VALUE     同 build 的编译期变量
  dev   [<文件|包目录>] [--split] [--locked] [--bin <名字>] [--target <os-arch>] [--sysroot <路径>] [--cc <编译器>] [-- <程序参数...>]
        开发模式：监视目标与本地依赖源码，变化后增量构建，构建成功后重启运行中的程序
        构建失败保留旧进程；Ctrl-C 统一回收子进程组
  target [--target <os-arch>] [--cc <编译器>] [--sysroot <路径>]
        查看生效的 FFI 目标（os/arch/triple）与构建参数（cc/sysroot）；
        交叉编译前先跑一遍确认配置。优先级同 build：--target > LX_TARGET > 宿主探测
  du [<目录>] [--depth N] [--no-tree] [--no-cache]
        统计目录内源码、LX 缓存/产物、Rust 缓存/产物与其他文件的占用，并输出文件树；
        不给目录时统计当前目录。默认同时显示 LX 与 Rust/Cargo 全局缓存摘要
        --depth N        文件树最多展开 N 层（0 只显示根目录）
        --no-tree        不输出文件树，只看汇总
        --no-cache       不输出全局缓存摘要
  new   <目录> [--lib] [--name <包名>]
        生成最小包骨架：lx.toml（含 name/version/kind + [[bin]]）+ main.lx（--lib 则 lib.lx）
  fmt   <文件.lx>... [--check] [--stdout]
        重排缩进与行内空格，不改变换行结构；字面量与跨行注释原样保留
        --check          只检查，不写文件；有差异时退出码为 1
        --stdout         结果写到标准输出，不落盘（只接受单个文件）
        就地格式化（默认）会覆盖源文件；源码有词法错误时跳过该文件并回到退出码 1
  doc   <文件.lx|目录>... [-o <输出.md>] [--strict]
        从 `///` 文档注释生成 Markdown 手册，默认打到标准输出
        目录只看该目录下直接的 *.lx；有 lx.toml 就用它的包名当标题
        `//!` 是文件说明，`//` 不进手册，空行会断开注释块
        --strict         额外检查 pub 项有无 `///` 文档，缺的给 W0120 告警
                         （只告警不阻断，退出码仍 0；空 `///` 算显式占位）
  reference [-o <输出.md>] [--check]
        从 core/*.lx 与 sema.rs 生成完整参考手册（默认 docs/tutorial/22.reference.md）
        API 表自动抽取；--check 只比对不写文件（内容不一致退出码 1）
  bench <文件.lx|目录>... [-j N] [-D KEY=VALUE]... [--filter <子串>] [--list] [--ignored]
        [--samples N] [--warmup-ms N] [--sample-ms N] [--verbose]
        [--json <路径>] [--save-baseline <路径>] [--baseline <路径>] [--threshold <百分比>] [--allocs]
        运行标了 `#[bench]` 的函数；每个 `#[bench]` 单独起进程，默认 `LX_OPT_LEVEL=2`（显式设置优先）
        每个 bench 用 `b.bench(“名字”, ...)` 登记一项或多项，`lx bench` 汇总成一张表
        目录展开/过滤/`--list`/`--ignored`/`-j` 语义同 `lx test`；并行时输出仍按声明顺序重放
        -D KEY=VALUE     同 build 的编译期变量
        --samples N      采样批数，默认 10（对应 `LX_BENCH_SAMPLES`）
        --warmup-ms N    稳定热身毫秒数，默认 100（对应 `LX_BENCH_WARMUP_MS`）
        --sample-ms N    单批采样目标毫秒数，默认 50（对应 `LX_BENCH_SAMPLE_MS`）
        --verbose        表格追加 median / MAD / IQR 列
        --allocs         额外统计每迭代分配次数（需平台支持 `alloc_count`）
        --json <路径>    把本次结果写成 JSON 数组
        --save-baseline <路径>  把本次 JSON 存作基线（格式同 `--json`）
        --baseline <路径>       与基线按 name 对齐比较 median_ns，结果表加 change 列
        --threshold <百分比>    配合 `--baseline`：变慢超过该百分比时退出码非 0（如 `5` 表示 5%）
        `lx bench` 先编译再运行，编译阶段较慢时会先在 stderr 打印进度
  test  <文件.lx|目录>... [-j N] [-D KEY=VALUE]... [--filter <子串>] [--list] [--update]
        运行标了 `#[test]` 的函数；每个测试单独起进程，`assert`/`panic` 失败互不影响
        `///` / `//!` 注释里的 ```lx 块也当测试跑（`no-run` 跳过、`should-fail` 反向判）
        包内 `X_test.lx` 是黑盒（`@X::` 只见 pub），`X_wbtest.lx` 是白盒（拼进 `mod X`）
        目录展开不递归；有 lx.toml 时只收 lib.lx / main.lx 与两类测试文件
        -j N             并行度，默认 CPU 核数的 1/3（最小 1）；`-j 1` 串行（`--update` 默认串行）
                        未显式设置 LX_OPT_LEVEL 时测试驱动/文档示例与测试子进程默认 -O0
        --filter <子串>  只跑名字包含该子串的测试
        --list           只列出测试名，不运行（`#[ignore]` 的补注「忽略」）
        --ignored        只跑 `#[ignore]` 的测试（默认跳过它们）
        --update         生成/刷新 `#[snapshot]` 测试的快照文件
        -D KEY=VALUE     同 build 的编译期变量
        交互终端（stdout 是 TTY）里实时显示测试进度与 `Test Files / Tests / Duration` 汇总；
        管道/CI 下仍按文件与测试声明顺序重放输出（`LX_TEST_LIVE=0` 可强制关闭实时进度）

  --help, -h      显示本帮助
  --version, -V   显示版本


环境变量：
  CC                 指定 C 编译器（默认 cc，macOS 上即 clang）；build/run 的 --cc 可覆盖
  LX_TARGET          目标平台（os / os-arch，别名 darwin→macos、win32→windows）；低于 --target；决定 LX_OS/LX_ARCH/LX_TARGET 与 [consts.<os>]
  LX_DEFINE_<KEY>    全局编译期变量（源码里写 `LX_<KEY>`）；低于命令行 -D，高于 lx.toml [consts]；
                     `LX_DEFINE_PKG_VERSION` / `LX_DEFINE_PKG_NAME` 同样可覆盖入口包元数据（仍按字符串）
  LX_OPT_LEVEL       生成 C 的 cc 优化级别 0/1/2/3/s（默认取 lx.toml [build] opt_level，未配则 1；`lx test` 未设置时默认 0；白名单，乱填回退 1；环境变量优先）
  LX_JOBS            多文件检查/文档块/测试/构建并行度（默认 CPU 核数的 1/3，最小 1；1 = 串行）
  LX_CACHE_ROOT      所有缓存的统一根目录（默认 $XDG_CACHE_HOME/lx 或 ~/.cache/lx；与 cargo target-dir 解耦）
  LX_NO_CHECK_CACHE=1  关闭检查结果缓存（.lx 与 .md，等价于 --no-cache）
  LX_CHECK_CACHE_DIR  改缓存目录（默认 <cache_root>/check/v1）
  LX_CHECK_CACHE_STATS=1  在 stderr 打一行 `check-cache: N hit, M miss`（调试用）
  LX_NO_CODEGEN_CACHE=1 关闭 build/run 的 codegen 产物缓存（增量编译）
  LX_CODEGEN_CACHE_DIR 改 codegen 缓存目录（默认 <cache_root>/codegen/v1）
  LX_CODEGEN_CACHE_STATS=1 在 stderr 打一行 `codegen-cache: N hit, M miss`（调试用）
  LX_NO_DEADCODE_TRIM=1 关闭代码生成的可达性死代码裁剪（非 split 程序段函数裁剪与 split 整单元淘汰，保留完整产物便于对比/调试）
  LX_NO_SECTION_GC=1 关闭编译/链接期 section 死段裁剪（不追加 -ffunction-sections/-fdata-sections 与 -Wl,-dead_strip/--gc-sections）
  LX_NO_FRONTEND_CACHE=1 关闭前端缓存（build/run 的 lex/parse + sema 模块/根声明；check 与文档块的 lex/parse）
  LX_FRONTEND_CACHE_DIR 改前端缓存目录（默认 <cache_root>/frontend/v1）
  LX_FRONTEND_CACHE_STATS=1 在 stderr 打 frontend-cache 与 frontend-parse-cache 命中统计（调试用）
  LX_NO_BUILD_CACHE=1 关闭 build/run 的对象 .o 与链接产物缓存
  LX_BUILD_CACHE_DIR 改编译产物缓存目录（默认 <cache_root>/build/v1）
  LX_BUILD_CACHE_STATS=1 在 stderr 打一行 `build-cache: N hit, M miss`（调试用）
  LX_TEST_LIVE=0     关闭 `lx test` 终端实时进度，强制使用顺序输出（管道下始终关闭）
  LX_RT_CACHE_DIR    运行库 `.o` 缓存目录（默认 <cache_root>/rt/v1；内容寻址去重）
  LX_CACHE_GC=0      关闭缓存容量上限与最旧优先淘汰（默认开启）
  LX_CACHE_MAX_BYTES 覆盖各缓存目录的字节上限（默认 check 64M / codegen 512M / build 256M / frontend 各 192M）
  LX_CACHE_MAX_FILES 覆盖各缓存目录的文件数上限（默认 4000）
  LX_CACHE_GC_MIN_AGE 可淘汰条目的最小年龄（秒，默认 0，并发安全由 .gc.lock 文件锁保证）
  LX_CACHE_UNIT_MAX_BYTES 覆盖 codegen 单元池的字节上限（默认 256M）
  LX_CACHE_CHUNK_MAX_BYTES 覆盖 codegen CDC 分块池的字节上限（默认 128M）
  LX_RT_CACHE_MAX_BYTES 覆盖运行库对象缓存 rt/v1 的字节上限（默认 32M）
  LX_CACHE_GC_STATS=1 在 stderr 打印缓存清理统计（目录、文件数与释放字节）
  CARGO_TARGET_DIR   指定 Rust 构建产物目录（默认由 CARGO_HOME/config.toml 决定）
  LX_BIN             指定现成的 lx 可执行文件（仅 lx.sh 用）
  LX_PROFILE=release 用 release 构建（仅 lx.sh 用）
  LX_GC_THRESHOLD  覆盖 GC 阈值初值（字节，非法值退回 262144；见 DESIGN §19.2）
  LX_GC_NURSERY    覆盖新生代回收阈值（字节，0 为自动 = 主阈值/4 下限 16KiB）
  LX_GC_STATS      非空时程序退出前在 stderr 打一行 GC 统计（runs/live/committed/…）
  LX_ALLOC_STATS=1 开启运行期分配计数（内建 alloc_count() 读取；默认关闭不计数）
  LX_GC_REUSE=0    关闭 GC 空闲链复用（调试用，让 ASan 能抓到悬垂读）；缺省启用
  LX_RUN_TIMEOUT   `lx run` 子程序的墙钟超时秒数（默认 300，0 为不限制，非法值告警并退回默认）
                   stdin 是交互式终端（TTY）时默认不设超时（GUI/TUI/REPL），显式设置仍生效
                   启动时还会清扫 /tmp 里上次异常退出遗留的 lx-* 临时程序
  LX_GIT_CACHE_DIR   git 依赖缓存根目录（默认 <cache_root>/git）
  LX_GIT             指定 git 可执行文件（默认 `git`；git 不在 PATH 时用）
  LX_HDIUTIL / LX_CODESIGN / LX_SIPS / LX_ICONUTIL  覆盖 macOS 打包工具（默认系统自带）
  LX_MAKENSIS       指定 Windows NSIS 的 makensis（默认 PATH 中的 makensis）
  LX_APPIMAGETOOL   指定 Linux AppImage 打包工具（默认 PATH 中的 appimagetool）
  LX_PACKAGE_ROOT   运行期资源根目录（打包应用自动探测 Contents/Resources、resources、usr/share/<bin>；手动设置则优先）

退出码：
  0  成功
  1  编译/语义/代码生成错误
  2  用法错误或子命令未实现
  N  `lx run` 时被运行程序的退出码

示例：
  lx check examples/types/shape.lx --dump-ast
  lx check docs/tutorial/*.md                          # 检查教程里所有 lx 代码块
  lx check docs/tutorial/*.md --verify-output          # 再核对每行 `// 输出` 注释
  lx check examples                                    # 递归检查目录下所有 .lx / .md
  lx build examples/basics/hello.lx                    # → examples/basics/hello
  lx build examples/basics/hello.lx --emit-c --c /tmp/hello.c
  lx build examples/multi_file/main.lx --split --emit-c --c /tmp/split
  lx run   examples/basics/closures.lx
  lx run   examples/basics/hello.lx -- a b        # `--` 之后全部透传给程序（args()）
  lx run   examples/multi_file/main.lx     # 跨文件模块：只跑入口
  lx run   docs/tutorial/03.variables.md        # 只跑含 fn main 的块
  lx fmt   $(find examples -name '*.lx')        # 就地格式化
  lx fmt   examples/basics/hello.lx --check            # 只检查是否需要格式化
  lx lsp                                    # 语言服务器（stdio，供 Zed 等编辑器接入）
";

/// CLI 工作线程统一使用 1MB 栈（与 Windows 主线程默认栈一致），作为 codegen 遍历
/// 深度与单帧栈占用的硬预算；主线程只负责 join。codegen 已压帧/拆分巨型函数，
/// `tests/core/iter_rev.lx` 与全量 core_std 在该上限下通过，不要再靠放大栈掩盖回归。
#[cfg(not(windows))]
const WORK_STACK_SIZE: usize = 1024 * 1024;
/// Windows 上 Rust/LLVM 栈帧更大（且默认主线程栈 1MB），2000 项二元链递归在 1MB 会溢出；
/// 工作线程仍设硬上限 2MB，其余平台维持 1MB 预算不放大。
#[cfg(windows)]
const WORK_STACK_SIZE: usize = 2 * 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `lx dev` 的 lxui 热模式会在进程内创建原生窗口，macOS AppKit 要求在主线程初始化；
    // dev 本身只做监视/拉起构建子进程，不需要编译器的大栈工作线程。
    if matches!(args.first().map(String::as_str), Some("dev")) {
        return ExitCode::from(dev::run(&args[1..]));
    }
    match std::thread::Builder::new()
        .stack_size(WORK_STACK_SIZE)
        .spawn({
            let args = args.clone();
            move || dispatch(&args)
        }) {
        Ok(handle) => handle.join().unwrap_or(ExitCode::FAILURE),
        // 线程起不来时退回主线程执行，保证 CLI 不因包装层报错。
        Err(_) => dispatch(&args),
    }
}

fn dispatch(args: &[String]) -> ExitCode {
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
        Some("build") => ExitCode::from(build(&args[1..], false, &[])),
        Some("run") => ExitCode::from(run_cmd(&args[1..])),
        Some("dev") => ExitCode::from(dev::run(&args[1..])),
        Some("target") => ExitCode::from(target_cmd(&args[1..])),
        Some("du") => ExitCode::from(du::run(&args[1..])),
        Some("fmt") => ExitCode::from(fmt_cmd(&args[1..])),
        Some("bench") => ExitCode::from(bench_cmd(&args[1..])),
        Some("test") => ExitCode::from(test_cmd(&args[1..])),
        Some("new") => ExitCode::from(newpkg::run(&args[1..])),
        Some("pack") => ExitCode::from(lxpkg::pack_cmd(&args[1..])),
        Some("doc") => ExitCode::from(docgen::run(&args[1..])),
        Some("reference") => ExitCode::from(refgen::run(&args[1..])),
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

/// 路径的最后一段（两种分隔符都认）。
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// 同目录下的另一个文件。
fn sibling_file(path: &str, name: &str) -> String {
    crate::paths::join(&crate::paths::parent(path), name)
}

/// `X_wbtest.lx` → `Some("X")`：白盒用例要拼进 `mod X`，其它文件返回 `None`。
fn whitebox_module(path: &str) -> Option<String> {
    let stem = file_name(path).strip_suffix(".lx")?;
    let module = stem.strip_suffix("_wbtest")?;
    if module.is_empty() {
        None
    } else {
        Some(module.to_string())
    }
}

/// 测试文件名约定：`X_test.lx`（黑盒）与 `X_wbtest.lx`（白盒）只能由 `lx test` 跑。
fn is_test_file(path: &str) -> bool {
    let Some(stem) = file_name(path).strip_suffix(".lx") else {
        return false;
    };
    stem.ends_with("_test") || stem.ends_with("_wbtest")
}

/// 单个文件的检查统计，用于末尾汇总（`-j 1` 与并行版都必须一致）。
#[derive(Default, Clone, Copy)]
pub(crate) struct CheckStats {
    pub(crate) is_md: bool,
    /// `.lx` 诊断里的 error 数；Markdown 按失败/输出不符的块数计。
    pub(crate) errors: usize,
    /// `.lx` 诊断里的 warning 数（告警不阻断检查）。
    pub(crate) warnings: usize,
    pub(crate) blocks_pass: usize,
    pub(crate) blocks_skip: usize,
    pub(crate) blocks_fail: usize,
    pub(crate) blocks_mismatch: usize,
    pub(crate) blocks_unsupported: usize,
}

/// 单个文件的检查输出缓冲：按发生顺序记下 stdout/stderr 片段，最后由 `check`
/// 按命令行文件顺序统一回放——并行时不会跨文件交错，`-j 1` 与并行版逐字节一致。
/// `verbose_only` 片段是「检查通过 / 跳过」明细，默认不打印，`--verbose` 才回放。
#[derive(Default)]
pub(crate) struct CheckBuf {
    chunks: Vec<(bool, bool, String)>,
    rc: u8,
    pub(crate) stats: CheckStats,
}

impl CheckBuf {
    fn push(&mut self, is_err: bool, verbose_only: bool, text: String) {
        self.chunks.push((is_err, verbose_only, text));
    }

    pub(crate) fn out(&mut self, s: impl Into<String>) {
        self.push(false, false, s.into());
    }

    pub(crate) fn err(&mut self, s: impl Into<String>) {
        self.push(true, false, s.into());
    }

    pub(crate) fn outln(&mut self, s: impl AsRef<str>) {
        self.out(format!("{}\n", s.as_ref()));
    }

    pub(crate) fn errln(&mut self, s: impl AsRef<str>) {
        self.err(format!("{}\n", s.as_ref()));
    }

    /// 只有 `--verbose` 才打印的成功/跳过行（默认交给汇总统计）。
    pub(crate) fn voutln(&mut self, s: impl AsRef<str>) {
        self.push(false, true, format!("{}\n", s.as_ref()));
    }

    pub(crate) fn set_rc(&mut self, rc: u8) {
        self.rc = rc;
    }

    fn rc(&self) -> u8 {
        self.rc
    }

    /// 该文件写到 stderr 的诊断文本（不含 stdout 汇总、不含 verbose 明细）。
    /// 反例判定用它跟快照比对。
    fn err_text(&self) -> String {
        let mut out = String::new();
        for (is_err, verbose_only, text) in &self.chunks {
            if *is_err && !*verbose_only {
                out.push_str(text);
            }
        }
        out
    }

    fn emit(&self, verbose: bool) {
        for (is_err, verbose_only, text) in &self.chunks {
            if *verbose_only && !verbose {
                continue;
            }
            if *is_err {
                eprint!("{text}");
            } else {
                print!("{text}");
            }
        }
    }

    // ---- 增量缓存的序列化：不带 serde 依赖，固定小格式，损坏即当 miss ----
    fn encode(&self, key: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(CHECK_CACHE_MAGIC);
        put_cache_str(&mut out, key);
        put_cache_u64(&mut out, self.rc as u64);
        let st = &self.stats;
        for v in [
            st.is_md as u64,
            st.errors as u64,
            st.warnings as u64,
            st.blocks_pass as u64,
            st.blocks_skip as u64,
            st.blocks_fail as u64,
            st.blocks_mismatch as u64,
            st.blocks_unsupported as u64,
        ] {
            put_cache_u64(&mut out, v);
        }
        put_cache_u64(&mut out, self.chunks.len() as u64);
        for (is_err, verbose_only, text) in &self.chunks {
            out.push((*is_err as u8) | ((*verbose_only as u8) << 1));
            put_cache_str(&mut out, text);
        }
        out
    }

    fn decode(data: &[u8], key: &str) -> Option<Self> {
        if data.len() < CHECK_CACHE_MAGIC.len() || &data[..8] != CHECK_CACHE_MAGIC {
            return None;
        }
        let mut pos = 8usize;
        if get_cache_str(data, &mut pos)? != key {
            return None;
        }
        let rc = get_cache_u64(data, &mut pos)? as u8;
        let mut nums = [0u64; 8];
        for n in &mut nums {
            *n = get_cache_u64(data, &mut pos)?;
        }
        let chunk_count = get_cache_u64(data, &mut pos)? as usize;
        // 防止损坏文件把长度字段放大到 OOM：每块至少 9 字节，按剩余长度夹一下。
        if chunk_count > (data.len() - pos) / 9 {
            return None;
        }
        let mut chunks = Vec::with_capacity(chunk_count);
        for _ in 0..chunk_count {
            let flags = *data.get(pos)?;
            pos += 1;
            let text = get_cache_str(data, &mut pos)?;
            chunks.push((flags & 1 != 0, flags & 2 != 0, text));
        }
        Some(CheckBuf {
            chunks,
            rc,
            stats: CheckStats {
                is_md: nums[0] != 0,
                errors: nums[1] as usize,
                warnings: nums[2] as usize,
                blocks_pass: nums[3] as usize,
                blocks_skip: nums[4] as usize,
                blocks_fail: nums[5] as usize,
                blocks_mismatch: nums[6] as usize,
                blocks_unsupported: nums[7] as usize,
            },
        })
    }
}

const CHECK_CACHE_MAGIC: &[u8; 8] = b"LXCHK001";

fn put_cache_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn get_cache_u64(data: &[u8], pos: &mut usize) -> Option<u64> {
    let bytes = data.get(*pos..*pos + 8)?;
    *pos += 8;
    let mut buf = [0u8; 8];
    buf.copy_from_slice(bytes);
    Some(u64::from_le_bytes(buf))
}

fn put_cache_str(out: &mut Vec<u8>, s: &str) {
    put_cache_u64(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn get_cache_str(data: &[u8], pos: &mut usize) -> Option<String> {
    let n = get_cache_u64(data, pos)? as usize;
    let bytes = data.get(*pos..(*pos).checked_add(n)?)?;
    *pos += n;
    String::from_utf8(bytes.to_vec()).ok()
}

/// FNV-1a 64：只用于缓存键，非密码学哈希。
struct Fnv64(u64);

impl Fnv64 {
    fn new() -> Self {
        Fnv64(0xcbf2_9ce4_8422_2325)
    }

    fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn feed_str(&mut self, s: &str) {
        self.feed(&(s.len() as u64).to_le_bytes());
        self.feed(s.as_bytes());
    }

    fn finish(self) -> u64 {
        self.0
    }
}

fn cache_env_on(name: &str) -> bool {
    std::env::var(name)
        .map(|v| !matches!(v.trim(), "" | "0" | "false" | "FALSE" | "no"))
        .unwrap_or(false)
}

/// `lx check` 的持久化结果缓存。默认放在 `<cache_root>/check/v1`
/// （与 cargo target-dir 解耦，见 `cachepaths`），可用 `LX_CHECK_CACHE_DIR` 覆盖。
struct CheckCache {
    dir: PathBuf,
    enabled: bool,
    binary_id: String,
    hits: AtomicUsize,
    misses: AtomicUsize,
}

impl CheckCache {
    fn new(enabled: bool) -> Self {
        let dir = cachepaths::dir("LX_CHECK_CACHE_DIR", "check/v1");
        CheckCache {
            dir,
            enabled,
            // 失效判据是「前端规则 + 内嵌 core」而不是整份 exe：改 `main.rs` 重建
            // 二进制不再打穿全部缓存（见 `compiler_fingerprint`）。
            binary_id: compiler_fingerprint(),
            hits: AtomicUsize::new(0),
            misses: AtomicUsize::new(0),
        }
    }

    fn key(
        &self,
        path: &str,
        raw: &str,
        deps: &[(String, String)],
        graph: &str,
        dsl_cfg: &str,
        dump: bool,
        syntax_only: bool,
        verify: bool,
        extra: &str,
    ) -> String {
        let mut h = Fnv64::new();
        h.feed_str("lx-check-cache-v5");
        h.feed_str(&self.binary_id);
        h.feed_str(path); // 诊断里带的路径文本
        h.feed_str(raw);
        h.feed_str(graph); // lx.toml 解析出的依赖图
        h.feed_str(dsl_cfg); // lx.dsl.toml 的路径 + 原文
        h.feed_str(extra); // 各入口自己的补充项（文档块放 CC：--verify-output 会用它编译示例）
        h.feed(&[
            dump as u8,
            syntax_only as u8,
            verify as u8,
            diagnostics::color_enabled() as u8,
        ]);
        let mut deps = deps.to_vec();
        deps.sort_by(|a, b| a.0.cmp(&b.0));
        for (p, src) in deps {
            h.feed_str(&p);
            h.feed_str(&src);
        }
        format!("{:016x}", h.finish())
    }

    fn get(&self, key: &str) -> Option<CheckBuf> {
        if !self.enabled {
            return None;
        }
        let data = std::fs::read(self.dir.join(format!("{key}.bin"))).ok()?;
        match CheckBuf::decode(&data, key) {
            Some(buf) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                Some(buf)
            }
            None => None,
        }
    }

    fn put(&self, key: &str, buf: &CheckBuf) {
        if !self.enabled {
            return;
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let tmp = self.dir.join(format!("{key}.{}.tmp", std::process::id()));
        if std::fs::write(&tmp, buf.encode(key)).is_err() {
            return;
        }
        let dst_name = format!("{key}.bin");
        let dst = self.dir.join(&dst_name);
        let _ = std::fs::remove_file(&dst);
        let _ = std::fs::rename(&tmp, &dst);
        cachegc::maybe_prune(&self.dir, cachegc::DEFAULT_MAX_BYTES_CHECK, Some(&dst_name));
    }

    fn report(&self) {
        if !cache_env_on("LX_CHECK_CACHE_STATS") {
            return;
        }
        eprintln!(
            "check-cache: {} hit, {} miss",
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed)
        );
    }
}

/// `lx build` / `lx run` 的 codegen 产物缓存。默认放在 `<cache_root>/codegen/v1`
/// （与 cargo target-dir 解耦，见 `cachepaths`），可用 `LX_CODEGEN_CACHE_DIR` 覆盖。
/// 缓存 `generate_located` 的 C 代码产物——命中时跳过 lex+parse+sema+codegen，
/// 直接用缓存的 C 代码走 cc+link。key 包含源内容 + deps + DSL 配置 + 二进制指纹 +
/// 构建 flag；任一变化即 miss。`LX_NO_CODEGEN_CACHE=1` 关闭，`LX_CODEGEN_CACHE_STATS=1`
/// 在 stderr 打一行 `codegen-cache: N hit, M miss`。
struct CodegenCache {
    dir: PathBuf,
    enabled: bool,
    binary_id: String,
    hits: AtomicUsize,
    misses: AtomicUsize,
}

impl CodegenCache {
    fn new(enabled: bool) -> Self {
        let dir = cachepaths::dir("LX_CODEGEN_CACHE_DIR", "codegen/v1");
        CodegenCache {
            dir,
            enabled,
            binary_id: compiler_fingerprint(),
            hits: AtomicUsize::new(0),
            misses: AtomicUsize::new(0),
        }
    }

    fn key(
        &self,
        src: &str,
        deps: &[(String, String)],
        dsl_cfg: &str,
        opt: &str,
        split: bool,
        target: &str,
    ) -> String {
        let mut h = Fnv64::new();
        h.feed_str("lx-codegen-cache-v1");
        h.feed_str(&self.binary_id);
        // 路径归一化：展开源码里的 `// # <path>` 注释与依赖绝对路径不进键，
        // 换 worktree / 换 checkout 不再使同一份逻辑源码整体失效；内容本身仍进键。
        h.feed_str(&cachecodec::normalize_expanded_src_for_key(src));
        let mut deps: Vec<(String, &str)> = deps
            .iter()
            .map(|(p, s)| (cachecodec::normalize_cache_key_path(p), s.as_str()))
            .collect();
        deps.sort_by(|a, b| a.0.cmp(&b.0));
        for (p, s) in &deps {
            h.feed_str(p);
            h.feed_str(s);
        }
        h.feed_str(dsl_cfg);
        h.feed_str(opt);
        h.feed(&[split as u8]);
        // B 项 Phase 1/2：非 split 程序段函数裁剪与 split 整单元淘汰都受死代码
        // 裁剪开关影响，开关进键避免裁剪开/关两种产物互相命中。
        h.feed(&[crate::dce::trim_enabled() as u8]);
        h.feed_str(target);
        // 编译期 GC 口径（阈值/新生代/开关/复用）会写进生成的 C，必须进键，
        // 否则同一份源码改环境变量会命中旧产物。
        for k in [
            "LX_GC_THRESHOLD",
            "LX_GC_NURSERY",
            "LX_GC_ON",
            "LX_GC_REUSE",
        ] {
            h.feed_str(k);
            h.feed_str(&std::env::var(k).unwrap_or_default());
        }
        format!("{:016x}", h.finish())
    }

    /// 校验旧版整份 payload：`[c_len u64][c_src]`。
    fn decode_legacy_payload(payload: &[u8]) -> Option<String> {
        if payload.len() < 8 {
            return None;
        }
        let c_len = u64::from_le_bytes(payload[..8].try_into().ok()?) as usize;
        if payload.len() != 8 + c_len {
            return None;
        }
        std::str::from_utf8(&payload[8..]).ok().map(str::to_string)
    }

    fn get(&self, key: &str) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let path = self.dir.join(format!("{key}.bin"));
        let raw = std::fs::read(&path).ok()?;
        if raw.len() < cachecodec::HEADER_LEN || &raw[8..24] != key.as_bytes() {
            return None;
        }
        let c_src = match &raw[..8] {
            m if m == cachecodec::MAGIC_CODEGEN_BIN_CDC_Z => {
                let payload = cachecodec::decompress_zlib(&raw[cachecodec::HEADER_LEN..])?;
                let (raw_len, hashes) = cachecodec::decode_chunk_index(&payload)?;
                let raw_len = usize::try_from(raw_len).ok()?;
                let store = cachecodec::ChunkStore::new(&self.dir);
                let bytes = store.get_all(&hashes, raw_len)?;
                String::from_utf8(bytes).ok()?
            }
            m if m == cachecodec::MAGIC_CODEGEN_BIN_CDC => {
                let (raw_len, hashes) =
                    cachecodec::decode_chunk_index(&raw[cachecodec::HEADER_LEN..])?;
                let raw_len = usize::try_from(raw_len).ok()?;
                let store = cachecodec::ChunkStore::new(&self.dir);
                let bytes = store.get_all(&hashes, raw_len)?;
                String::from_utf8(bytes).ok()?
            }
            m if m == cachecodec::MAGIC_CODEGEN_BIN_Z => {
                let payload = cachecodec::decompress_zlib(&raw[cachecodec::HEADER_LEN..])?;
                Self::decode_legacy_payload(&payload)?
            }
            m if m == cachecodec::MAGIC_CODEGEN_BIN => {
                Self::decode_legacy_payload(&raw[cachecodec::HEADER_LEN..])?
            }
            _ => return None,
        };
        self.hits.fetch_add(1, Ordering::Relaxed);
        Some(c_src)
    }

    /// 首次写入新格式后清理旧版整份 `.bin`（旧格式仍可读，但每条 0.4–0.5MB，
    /// 留着会一直占满 512MB 上限、让新的分块索引被淘汰）。只清旧 `.bin`，
    /// `.split` 等其它格式不动；每个进程只扫一次目录。
    fn purge_legacy_bins(&self) {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if DONE.swap(true, Ordering::Relaxed) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".bin") {
                continue;
            }
            let Ok(mut f) = std::fs::File::open(entry.path()) else {
                continue;
            };
            let mut magic = [0u8; 8];
            if std::io::Read::read_exact(&mut f, &mut magic).is_err() {
                continue;
            }
            if &magic == cachecodec::MAGIC_CODEGEN_BIN || &magic == cachecodec::MAGIC_CODEGEN_BIN_Z
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    fn put(&self, key: &str, c_src: &str) {
        if !self.enabled {
            return;
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let store = cachecodec::ChunkStore::new(&self.dir);
        let Some(hashes) = store.put_all(c_src.as_bytes()) else {
            return;
        };
        let payload = cachecodec::encode_chunk_index(c_src.len() as u64, &hashes);
        let dst_name = format!("{key}.bin");
        let dst = self.dir.join(&dst_name);
        let tmp = self.dir.join(format!("{key}.{}.tmp", std::process::id()));
        if !cachecodec::write_payload(
            &dst,
            &tmp,
            cachecodec::MAGIC_CODEGEN_BIN_CDC_Z,
            key,
            &payload,
        ) {
            return;
        }
        self.purge_legacy_bins();
        cachegc::maybe_prune(
            &self.dir,
            cachegc::DEFAULT_MAX_BYTES_CODEGEN,
            Some(&dst_name),
        );
        store.maybe_prune(&self.dir);
    }

    /// 增量第三批：`--split` 的切分产物缓存。新版存「压缩小索引 + 内容寻址单元池」，
    /// 公共运行时与未改单元跨键复用；同时兼容旧版整份明文 `.split`。
    /// 未改源码时命中它即可跳过 lex/parse/sema/codegen，直接写 C 文件并走对象/链接缓存。
    fn get_split(&self, key: &str) -> Option<codegen::SplitFiles> {
        if !self.enabled {
            return None;
        }
        let data = cachecodec::read_payload(
            &self.dir.join(format!("{key}.split")),
            cachecodec::MAGIC_CODEGEN_SPLIT,
            cachecodec::MAGIC_CODEGEN_SPLIT_Z,
            key,
        )?;
        let files =
            if let Some((rh, rs, ph, unit_hashes)) = cachecodec::UnitStore::decode_index(&data) {
                let store = cachecodec::UnitStore::new(&self.dir);
                let mut units = Vec::with_capacity(unit_hashes.len());
                for (name, hash) in unit_hashes {
                    units.push((name, store.get(&hash)?));
                }
                codegen::SplitFiles {
                    rt_header: store.get(&rh)?,
                    rt_source: store.get(&rs)?,
                    prog_header: store.get(&ph)?,
                    units,
                }
            } else {
                // 旧版 LXCGEN02 整份明文格式
                let mut pos = 0;
                let rt_header = get_cache_str(&data, &mut pos)?;
                let rt_source = get_cache_str(&data, &mut pos)?;
                let prog_header = get_cache_str(&data, &mut pos)?;
                let count = get_cache_u64(&data, &mut pos)? as usize;
                let mut units = Vec::new();
                for _ in 0..count {
                    let name = get_cache_str(&data, &mut pos)?;
                    let src = get_cache_str(&data, &mut pos)?;
                    units.push((name, src));
                }
                if pos != data.len() {
                    return None;
                }
                codegen::SplitFiles {
                    rt_header,
                    rt_source,
                    prog_header,
                    units,
                }
            };
        self.hits.fetch_add(1, Ordering::Relaxed);
        Some(files)
    }

    fn put_split(&self, key: &str, files: &codegen::SplitFiles) {
        if !self.enabled {
            return;
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let store = cachecodec::UnitStore::new(&self.dir);
        let put_text = |text: &str| -> Option<String> {
            let h = cachecodec::content_hash(text);
            store.put(text, &h).then_some(h)
        };
        let Some(rh) = put_text(&files.rt_header) else {
            return;
        };
        let Some(rs) = put_text(&files.rt_source) else {
            return;
        };
        let Some(ph) = put_text(&files.prog_header) else {
            return;
        };
        let mut unit_hashes = Vec::with_capacity(files.units.len());
        for (name, src) in &files.units {
            let Some(h) = put_text(src) else { return };
            unit_hashes.push((name.clone(), h));
        }
        let data = cachecodec::UnitStore::encode_index_hashes(&rh, &rs, &ph, &unit_hashes);
        let dst_name = format!("{key}.split");
        let dst = self.dir.join(&dst_name);
        let tmp = self
            .dir
            .join(format!("{key}.{}.split.tmp", std::process::id()));
        if !cachecodec::write_payload(&dst, &tmp, cachecodec::MAGIC_CODEGEN_SPLIT_Z, key, &data) {
            return;
        }
        cachegc::maybe_prune(
            &self.dir,
            cachegc::DEFAULT_MAX_BYTES_CODEGEN,
            Some(&dst_name),
        );
        store.maybe_prune(&self.dir);
    }

    fn report(&self) {
        if !cache_env_on("LX_CODEGEN_CACHE_STATS") {
            return;
        }
        crate::compile_status::note(format_args!(
            "codegen-cache: {} hit, {} miss",
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed)
        ));
    }
}

/// `lx build` / `lx run` 的编译产物缓存（增量编译第一批）。
///
/// 两层：
/// - **对象缓存**：按「生成的 C 源 + 影响其编译的头文件 + cc/flag/target/编译器指纹」
///   缓存 `.o`。`lx build` 未改源码时直接复用 `lx_prog.o`，`--split` 时按模块单元
///   各自复用，改 A 模块只重编 A 的单元 `.o`。
/// - **链接产物缓存**：按对象键列表 + FFI 源内容摘要 + cc/ldflags/target 缓存最终
///   可执行文件；键不变时 `lx build`/`lx run` 连链接都不重跑（不调用 cc）。
///
/// 默认目录：`<cache_root>/build/v1`（与 cargo target-dir 解耦，见 `cachepaths`）。
/// `LX_BUILD_CACHE_DIR` 覆盖目录，`LX_NO_BUILD_CACHE=1` 关闭，
/// `LX_BUILD_CACHE_STATS=1` 在 stderr 打一行 `build-cache: N hit, M miss`。
/// 编译/链接失败或缓存目录不可写时自动退回现编现链，不改变原有行为。
struct BuildCache {
    dir: PathBuf,
    enabled: bool,
    hits: AtomicUsize,
    misses: AtomicUsize,
    tmp_seq: AtomicUsize,
}

enum BuildStepError {
    CompilerFailed(Option<i32>),
    SpawnFailed(String),
}

impl BuildCache {
    fn new() -> Self {
        let enabled = !cache_env_on("LX_NO_BUILD_CACHE");
        let dir = cachegc::build_cache_dir();
        BuildCache {
            dir,
            enabled,
            hits: AtomicUsize::new(0),
            misses: AtomicUsize::new(0),
            tmp_seq: AtomicUsize::new(0),
        }
    }

    fn tmp_name(&self, prefix: &str, key: &str, ext: &str) -> PathBuf {
        let seq = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
        self.dir
            .join(format!("{prefix}-{key}-{}-{seq}{ext}", std::process::id()))
    }

    fn obj_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("obj-{key}.o"))
    }

    fn exe_path(&self, key: &str) -> PathBuf {
        if cfg!(windows) {
            self.dir.join(format!("bin-{key}.exe"))
        } else {
            self.dir.join(format!("bin-{key}"))
        }
    }

    /// 查对象缓存；命中返回缓存 `.o` 路径并记 hit，未命中只记 miss。
    fn get_object(&self, key: &str) -> Option<PathBuf> {
        if !self.enabled {
            return None;
        }
        let p = self.obj_path(key);
        if p.is_file() {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(p)
        } else {
            None
        }
    }

    /// 编译一个 C 单元到对象缓存（未命中）或返回缓存对象。`extra` 只放编译参数，
    /// 也进对象键（例如切分单元的 `-Wno-unused-*`）。缓存不可用时退回 `fallback_obj`。
    fn compile_object(
        &self,
        key: &str,
        src: &std::path::Path,
        extra: &[&str],
        spec: &BuildSpec,
        fallback_obj: &std::path::Path,
    ) -> Result<PathBuf, BuildStepError> {
        if let Some(p) = self.get_object(key) {
            return Ok(p);
        }
        let use_cache = self.enabled && std::fs::create_dir_all(&self.dir).is_ok();
        let out = if use_cache {
            self.tmp_name("obj", key, ".o")
        } else {
            fallback_obj.to_path_buf()
        };
        let st = std::process::Command::new(&spec.cc)
            .args(&spec.cflags)
            .args(extra)
            .arg("-c")
            .arg(src)
            .arg("-o")
            .arg(&out)
            .status();
        match st {
            Ok(s) if s.success() => {}
            Ok(s) => {
                if use_cache {
                    let _ = std::fs::remove_file(&out);
                }
                return Err(BuildStepError::CompilerFailed(s.code()));
            }
            Err(e) => {
                if use_cache {
                    let _ = std::fs::remove_file(&out);
                }
                return Err(BuildStepError::SpawnFailed(e.to_string()));
            }
        }
        if !use_cache {
            if self.enabled {
                self.misses.fetch_add(1, Ordering::Relaxed);
            }
            return Ok(out);
        }
        let dst = self.obj_path(key);
        let cached = match std::fs::rename(&out, &dst) {
            Ok(_) => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                true
            }
            Err(_) => {
                if dst.is_file() {
                    let _ = std::fs::remove_file(&out);
                    self.misses.fetch_add(1, Ordering::Relaxed);
                    true
                } else {
                    // rename 失败但临时对象可用：不阻塞当前构建
                    false
                }
            }
        };
        if cached {
            cachegc::maybe_prune(
                &self.dir,
                cachegc::DEFAULT_MAX_BYTES_BUILD,
                Some(&format!("obj-{key}.o")),
            );
        }
        Ok(if cached { dst } else { out })
    }

    fn get_exe(&self, key: &str) -> Option<PathBuf> {
        if !self.enabled {
            return None;
        }
        let p = self.exe_path(key);
        if p.is_file() { Some(p) } else { None }
    }

    fn store_exe(&self, key: &str, exe: &std::path::Path) {
        if !self.enabled || std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let dst = self.exe_path(key);
        let tmp = self.tmp_name("bin", key, if cfg!(windows) { ".exe" } else { "" });
        if copy_executable(exe, &tmp).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        if std::fs::rename(&tmp, &dst).is_err() && !dst.is_file() {
            let _ = std::fs::remove_file(&tmp);
        }
        let protect = dst.file_name().map(|s| s.to_string_lossy().to_string());
        cachegc::maybe_prune(
            &self.dir,
            cachegc::DEFAULT_MAX_BYTES_BUILD,
            protect.as_deref(),
        );
    }
}

impl Drop for BuildCache {
    fn drop(&mut self) {
        if cache_env_on("LX_BUILD_CACHE_STATS") {
            crate::compile_status::note(format_args!(
                "build-cache: {} hit, {} miss",
                self.hits.load(Ordering::Relaxed),
                self.misses.load(Ordering::Relaxed)
            ));
        }
    }
}

/// 复制可执行文件并保证目标可执行（Unix 补 0o111 位）。
fn copy_executable(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::copy(src, dst)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(md) = std::fs::metadata(src) {
            let mut perm = md.permissions();
            let mode = perm.mode() | 0o111;
            perm.set_mode(mode);
            let _ = std::fs::set_permissions(dst, perm);
        }
    }
    Ok(())
}

fn build_object_key(c_src: &str, headers: &[&str], spec: &BuildSpec, extra: &[&str]) -> String {
    let mut h = Fnv64::new();
    h.feed_str("lx-build-object-v1");
    h.feed_str(&compiler_fingerprint());
    h.feed_str(c_src);
    for x in headers {
        h.feed_str(x);
    }
    h.feed_str(&spec.cc);
    for f in &spec.cflags {
        h.feed_str(f);
    }
    for f in extra {
        h.feed_str(f);
    }
    h.feed_str(&spec.target.triple());
    format!("{:016x}", h.finish())
}

fn build_exe_key(obj_keys: &[String], ffi_keys: &[String], spec: &BuildSpec) -> String {
    let mut h = Fnv64::new();
    h.feed_str("lx-build-exe-v1");
    h.feed_str(&compiler_fingerprint());
    for k in obj_keys {
        h.feed_str(k);
    }
    for k in ffi_keys {
        h.feed_str(k);
    }
    h.feed_str(&spec.cc);
    for f in &spec.ldflags {
        h.feed_str(f);
    }
    h.feed_str(&spec.target.triple());
    format!("{:016x}", h.finish())
}

fn ffi_source_keys(spec: &BuildSpec) -> Vec<String> {
    spec.sources
        .iter()
        .map(|src| {
            let mut h = Fnv64::new();
            h.feed_str("lx-ffi-src-v2");
            h.feed_str(src);
            if let Ok(bytes) = std::fs::read(src) {
                h.feed(&bytes);
            }
            for f in &spec.ffi_cflags {
                h.feed_str(f);
            }
            h.feed_str(&spec.cc);
            format!("ffi-{src}-{:016x}", h.finish())
        })
        .collect()
}

/// 链接（或从链接缓存复制）可执行文件。`obj_keys` 与 `objs` 一一对应。
fn link_executable_cached(
    cache: &BuildCache,
    spec: &BuildSpec,
    objs: &[std::path::PathBuf],
    obj_keys: &[String],
    ffi_keys: &[String],
    exe_path: &std::path::Path,
) -> Result<(), BuildStepError> {
    let exe_key = build_exe_key(obj_keys, ffi_keys, spec);
    if let Some(cached) = cache.get_exe(&exe_key) {
        if copy_executable(&cached, exe_path).is_ok() {
            cache.hits.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
    }
    if cache.enabled {
        cache.misses.fetch_add(1, Ordering::Relaxed);
    }
    let mut link = std::process::Command::new(&spec.cc);
    link.arg("-o").arg(exe_path);
    for o in objs {
        link.arg(o);
    }
    link.args(&spec.ldflags);
    match link.status() {
        Ok(s) if s.success() => {
            cache.store_exe(&exe_key, exe_path);
            Ok(())
        }
        Ok(s) => Err(BuildStepError::CompilerFailed(s.code())),
        Err(e) => Err(BuildStepError::SpawnFailed(e.to_string())),
    }
}

/// 把一段生成的完整 C 程序（`lx test` 的测试驱动 / 文档示例）拆运行库、走对象与链接缓存
/// 编译成 `exe_path`。调用方负责建好 `dir` 并在结束后清理；这里只写中间文件。
///
/// 与 `lx build` 同一套缓存：运行库对象按内容+cc+flags 缓存成 `rt-<hash>.o`，程序对象按
/// 生成 C+头文件+cc/flags 缓存，链接产物按对象键缓存；未改源码的重复 `lx test` 整条 cc 链
/// 都命中缓存。失败时返回可读错误，中间 C 源码留在 `dir` 里供排查。
fn compile_program_cached(
    c_src: &str,
    dir: &std::path::Path,
    c_name: &str,
    exe_path: &std::path::Path,
    spec: &BuildSpec,
    cache: &BuildCache,
) -> Result<(), String> {
    let marker = "/*@runtime-end*/";
    let rt_c = dir.join("lx_rt.c");
    let rt_h = dir.join("lx_rt.h");
    let prog_c = dir.join(c_name);
    let split_at = c_src.find(marker);
    let rt_part = split_at.map(|i| &c_src[..i]);
    let mut rt_header_text = String::new();
    let prog_src;
    if let Some(at) = split_at {
        let split = crate::csplit::externalize_runtime(rt_part.unwrap());
        let mut guard_body = String::from("#ifndef LX_RT_H\n#define LX_RT_H\n\n");
        guard_body.push_str(&split.header);
        guard_body.push_str("\n#endif\n");
        if let Err(e) = std::fs::write(&rt_h, &guard_body) {
            return Err(format!("写入 `{}` 失败: {e}", rt_h.display()));
        }
        rt_header_text = guard_body;
        let (rt_body, sites) = extract_sites_table(&split.body);
        let mut rt_src = String::from("#include \"lx_rt.h\"\n\n");
        rt_src.push_str(&rt_body);
        if let Err(e) = std::fs::write(&rt_c, rt_src) {
            return Err(format!("写入 `{}` 失败: {e}", rt_c.display()));
        }
        let mut ps = String::from("#include \"lx_rt.h\"\n\n");
        ps.push_str(&c_src[at + marker.len()..]);
        ps.push_str("\n");
        ps.push_str(&sites);
        if let Err(e) = std::fs::write(&prog_c, &ps) {
            return Err(format!("写入 `{}` 失败: {e}", prog_c.display()));
        }
        prog_src = ps;
    } else {
        // 兜底：没有切分标记就整文件编译（与 build 路径口径一致）
        if let Err(e) = std::fs::write(&prog_c, c_src) {
            return Err(format!("写入 `{}` 失败: {e}", prog_c.display()));
        }
        prog_src = c_src.to_string();
    }

    let mut objs: Vec<std::path::PathBuf> = Vec::new();
    let mut obj_keys: Vec<String> = Vec::new();
    if rt_part.is_some() {
        let runtime_spec = spec.without_dev_noinline();
        match compile_runtime_cached(&rt_c, &rt_header_text, &runtime_spec) {
            Ok((o, key)) => {
                objs.push(o);
                obj_keys.push(format!("rt-{key:016x}"));
            }
            Err(e) => return Err(e),
        }
    }
    let headers: Vec<&str> = if rt_part.is_some() {
        vec![rt_header_text.as_str()]
    } else {
        Vec::new()
    };
    let prog_key = build_object_key(&prog_src, &headers, spec, &[]);
    let prog_obj = dir.join("lx_prog.o");
    let prog_obj = match cache.compile_object(&prog_key, &prog_c, &[], spec, &prog_obj) {
        Ok(o) => o,
        Err(BuildStepError::CompilerFailed(code)) => {
            return Err(format!("`{}` 编译失败（退出码 {:?}）", spec.cc, code));
        }
        Err(BuildStepError::SpawnFailed(e)) => {
            return Err(format!("无法执行 `{}`: {e}", spec.cc));
        }
    };
    objs.push(prog_obj);
    obj_keys.push(prog_key);
    match link_executable_cached(cache, spec, &objs, &obj_keys, &[], exe_path) {
        Ok(()) => Ok(()),
        Err(BuildStepError::CompilerFailed(code)) => Err(format!("链接失败（退出码 {:?}）", code)),
        Err(BuildStepError::SpawnFailed(e)) => Err(format!("无法执行 `{}`: {e}", spec.cc)),
    }
}

/// 删一个临时产物：目录递归删、文件直接删。
fn remove_temp_artifact(p: &std::path::Path) {
    if p.is_dir() {
        let _ = std::fs::remove_dir_all(p);
    } else {
        let _ = std::fs::remove_file(p);
    }
}

/// 结果缓存口径版本：**改 `main.rs` 里影响缓存内容的逻辑（诊断文案/过滤/汇总）时 +1**。
///
/// 为什么需要手工版本：指纹故意不含 `main.rs`（见 [`compiler_fingerprint`]），
/// CLI 管道变了但前端没变时缓存不该整体失效；反过来只改 `main.rs` 的文案/口径
/// 指纹看不出来，只能靠这个常量。
const CACHE_RULES_VERSION: &str = "1";

/// `lx check` / `lx build` 结果缓存的失效判据（两处缓存共用）。
///
/// 组成：包版本 + [`CACHE_RULES_VERSION`] + `build.rs` 算的前端源码哈希
/// （`src/` 下除 `main.rs`）+ 内嵌 core 源码内容哈希（跟着 `include_str!` 走）。
///
/// 刻意**不含** exe 路径与整份 exe 字节：检查结论只取决于前端与 core，改 `main.rs`、
/// 换 worktree 重建二进制都不该让 508 条缓存整体失效（debug 冷检查 55 s 白跑）。
/// 保险阀：`LX_CHECK_CACHE_STRICT=1` 退回「整份 exe 字节」口径（怀疑缓存串味时用）。
fn compiler_fingerprint() -> String {
    // 常规口径只取决于二进制内嵌内容，进程内结果恒定；`lx check docs` 每个文档块
    // 都要建一次 parse Session，缓存后不再重复哈希整份 core prelude。
    static PLAIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let strict = cache_env_on("LX_CHECK_CACHE_STRICT");
    if !strict {
        return PLAIN
            .get_or_init(|| {
                let mut h = Fnv64::new();
                h.feed_str(env!("CARGO_PKG_VERSION"));
                h.feed_str(CACHE_RULES_VERSION);
                h.feed_str(env!("LX_FRONTEND_HASH"));
                h.feed_str(&module::core_prelude());
                format!("{:016x}", h.finish())
            })
            .clone();
    }
    let mut h = Fnv64::new();
    h.feed_str(env!("CARGO_PKG_VERSION"));
    h.feed_str(CACHE_RULES_VERSION);
    h.feed_str(env!("LX_FRONTEND_HASH"));
    // core 是 include_str! 进二进制的：内容变了二进制必然重建，这里按内容哈希
    // 让缓存跟着失效（CRLF 归一由 core_prelude 负责，跨平台一致）。
    h.feed_str(&module::core_prelude());
    if let Ok(exe) = std::env::current_exe() {
        h.feed_str(&exe.to_string_lossy());
        if let Ok(bytes) = std::fs::read(&exe) {
            h.feed(&bytes);
        }
    }
    format!("{:016x}", h.finish())
}

/// 展开模块时记录实际读到的文件：它们是检查结果的一部分，任一变化都要让缓存失效。
struct RecordingResolver {
    files: RefCell<Vec<(String, String)>>,
}

impl module::Resolver for RecordingResolver {
    fn locate(&self, dir: &str, name: &str) -> Option<String> {
        module::FsResolver.locate(dir, name)
    }

    fn read(&self, path: &str) -> Option<String> {
        let src = module::FsResolver.read(path)?;
        self.files
            .borrow_mut()
            .push((path.to_string(), src.clone()));
        Some(src)
    }
}

fn check_paint(color: bool, code: &str, s: &str) -> String {
    if color {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

fn check_summary_counts(
    color: bool,
    failed: usize,
    mismatch: usize,
    passed: usize,
    skipped: usize,
    total: usize,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if failed > 0 {
        parts.push(check_paint(color, "31", &format!("{failed} failed")));
    }
    if mismatch > 0 {
        parts.push(check_paint(color, "31", &format!("{mismatch} mismatch")));
    }
    if passed > 0 || (failed == 0 && mismatch == 0 && skipped == 0) {
        parts.push(check_paint(color, "32", &format!("{passed} passed")));
    }
    if skipped > 0 {
        parts.push(check_paint(color, "33", &format!("{skipped} skipped")));
    }
    format!("{} ({total})", parts.join(" | "))
}

/// `lx check` 末尾的汇总（默认输出；`--verbose` 也保留）。
fn print_check_summary(
    files_passed: usize,
    files_failed: usize,
    snaps_matched: usize,
    md_seen: bool,
    blocks_pass: usize,
    blocks_skip: usize,
    blocks_fail: usize,
    blocks_mismatch: usize,
    warnings: usize,
    errors: usize,
    elapsed: Duration,
) {
    let stdout_tty = std::io::stdout().is_terminal();
    let color = diagnostics::ansi_allowed(stdout_tty);
    let files_total = files_passed + files_failed;
    let mut lines = Vec::new();
    lines.push(format!(
        "Check Files  {}",
        check_summary_counts(color, files_failed, 0, files_passed, 0, files_total)
    ));
    if snaps_matched > 0 {
        lines.push(format!(
            "  Snapshots  {}",
            check_paint(color, "32", &format!("{snaps_matched} matched"))
        ));
    }
    if md_seen {
        let total = blocks_pass + blocks_skip + blocks_fail + blocks_mismatch;
        if total > 0 {
            lines.push(format!(
                "     Blocks  {}",
                check_summary_counts(
                    color,
                    blocks_fail,
                    blocks_mismatch,
                    blocks_pass,
                    blocks_skip,
                    total
                )
            ));
        }
    }
    if warnings > 0 {
        lines.push(format!(
            "   Warnings  {}",
            check_paint(color, "33", &warnings.to_string())
        ));
    }
    if errors > 0 {
        lines.push(format!(
            "     Errors  {}",
            check_paint(color, "31", &errors.to_string())
        ));
    }
    // 耗时随调度波动；只在交互终端显示，管道里保持串行/并行输出逐字节一致。
    if stdout_tty {
        lines.push(format!("   Duration  {:.2}s", elapsed.as_secs_f64()));
    }
    println!("{}", lines.join("\n"));
}

/// `lx check` 目录参数可收集的文件：`.lx` 与 Markdown（`.md` / `.markdown`，不区分大小写）。
fn is_checkable_file(path: &std::path::Path) -> bool {
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .map(|x| x.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("lx") | Some("md") | Some("markdown"))
}

/// 递归收集目录下的可检查文件：跳过以 `.` 开头的隐藏项与符号链接（避免扫 `.git` /
/// 循环链接），结果按完整路径字符串排序，保证输出顺序确定。
fn collect_check_dir(dir: &std::path::Path, out: &mut Vec<String>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir)
        .map_err(|e| format!("error: 无法读取目录 `{}`: {e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("error: 无法读取目录 `{}`: {e}", dir.display()))?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let ft = entry
            .file_type()
            .map_err(|e| format!("error: 无法读取 `{}`: {e}", entry.path().display()))?;
        let pb = entry.path();
        if ft.is_dir() {
            collect_check_dir(&pb, out)?;
        } else if ft.is_file() && is_checkable_file(&pb) {
            out.push(pb.to_string_lossy().to_string());
        }
    }
    Ok(())
}

/// 把 `lx check` 的位置参数展开成要检查的文件列表：普通文件按原顺序保留，目录递归
/// 展开（目录内按路径排序）。不存在或不可读的普通路径原样留给 `check_file` 报错。
fn expand_check_paths(inputs: &[&String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for p in inputs {
        let path = std::path::Path::new(p.as_str());
        if path.is_dir() {
            let mut found = Vec::new();
            collect_check_dir(path, &mut found)?;
            found.sort();
            out.extend(found);
        } else {
            out.push((*p).clone());
        }
    }
    Ok(out)
}

/// `check` 多文件时的实时进度条：只在 stderr 是终端时原地刷新（`\r`），
/// 非终端（管道/测试）完全静默，保证输出逐字节一致。
/// 计数与耗时在主线程更新，不与 worker 抢 stdout。
struct CheckProgress {
    enabled: bool,
    done: usize,
    total: usize,
    started: Instant,
    last_draw: Option<Instant>,
    width: usize,
}

impl CheckProgress {
    fn new(total: usize, started: Instant) -> Self {
        let enabled = diagnostics::ansi_allowed(std::io::stderr().is_terminal()) && total > 1;
        CheckProgress {
            enabled,
            done: 0,
            total,
            started,
            last_draw: None,
            width: total.to_string().len(),
        }
    }

    /// 完成一个文件（或等待间隙的 tick）：按 50ms 帧率上限刷新进度行。
    fn advance(&mut self, n: usize) {
        if !self.enabled {
            return;
        }
        self.done += n;
        // 几百个小文件可能在一帧内全部完成；逐文件 flush 会让进度条本身成为瓶颈。
        // 最多 50ms 刷新一次，最后一个文件仍强制画出 100%。
        let now = Instant::now();
        if self.done < self.total
            && self
                .last_draw
                .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(50))
        {
            return;
        }
        self.last_draw = Some(now);
        let pct = if self.total == 0 {
            100
        } else {
            self.done * 100 / self.total
        };
        let line = format!(
            "  \x1b[2K\rchecking {:w$}/{:w$} files ({pct:>3}%)  {}",
            self.done,
            self.total,
            fmt_elapsed_short(self.started.elapsed()),
            w = self.width,
        );
        let mut err = std::io::stderr();
        let _ = err.write_all(line.as_bytes());
        let _ = err.flush();
    }

    /// 完成后清掉进度行，让后续诊断/汇总从干净的一行开始。
    fn finish(&mut self) {
        if !self.enabled {
            return;
        }
        let pad = " ".repeat(self.width * 2 + 32);
        let _ = std::io::stderr().write_all(format!("  \x1b[2K\r{pad}\r").as_bytes());
        let _ = std::io::stderr().flush();
    }
}

fn check(args: &[String]) -> u8 {
    let started = Instant::now();
    let mut verbose = false;
    let mut dump = false;
    let mut syntax_only = false;
    let mut verify = false;
    let mut no_cache = false;
    let mut stream = false;
    let mut define_specs: Vec<String> = Vec::new();
    let mut target_arg: Option<String> = None;
    // `--update`：刷新反例诊断快照（`examples/check_snapshots/*.lx.snap` 之类带标记的快照）
    let mut update_snaps = false;
    let mut jobs: Option<usize> = None;
    let mut inputs: Vec<&String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--verbose" | "-v" => verbose = true,
            "-D" | "--define" => {
                let flag = args[i].clone();
                i += 1;
                match args.get(i) {
                    Some(v) => define_specs.push(v.clone()),
                    None => {
                        eprintln!("error: `{flag}` 需要一个 `KEY=VALUE`");
                        return 2;
                    }
                }
            }
            other if other.starts_with("--define=") => {
                define_specs.push(other["--define=".len()..].to_string());
            }
            other if other.starts_with("-D") && other.len() > 2 => {
                define_specs.push(other[2..].to_string());
            }
            "--target" => {
                i += 1;
                match args.get(i) {
                    Some(v) => target_arg = Some(v.clone()),
                    None => {
                        eprintln!("error: `--target` 需要一个目标（如 macos-aarch64）");
                        return 2;
                    }
                }
            }
            other if other.starts_with("--target=") => {
                target_arg = Some(other["--target=".len()..].to_string());
            }
            "--dump-ast" | "--dump" => dump = true,
            "--syntax-only" => syntax_only = true,
            "--verify-output" | "--verify" => verify = true,
            "--update" => update_snaps = true,
            "--no-cache" => no_cache = true,
            // 流式诊断：每检查完一个文件就立刻回放它的诊断，不等全部完成
            "--stream" => stream = true,
            // 并行度：`-j 4` / `-j4` / `--jobs 4` / `--jobs=4`（与 `lx test` 同形）
            "-j" | "--jobs" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) if n >= 1 => jobs = Some(n),
                    _ => {
                        eprintln!("error: `-j` 需要一个正整数（如 `-j 4`）");
                        return 2;
                    }
                }
            }
            other if other.starts_with("-j") || other.starts_with("--jobs=") => {
                let v = other
                    .strip_prefix("--jobs=")
                    .or_else(|| other.strip_prefix("-j"))
                    .unwrap_or("");
                match v.parse::<usize>() {
                    Ok(n) if n >= 1 => jobs = Some(n),
                    _ => {
                        eprintln!("error: `-j` 需要一个正整数（如 `-j 4`）");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => inputs.push(&args[i]),
        }
        i += 1;
    }
    if inputs.is_empty() {
        eprintln!("error: `check` 需要一个源文件或目录");
        return 2;
    }
    let cli_defs = match parse_cli_defines(&define_specs) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("error: {msg}");
            return 2;
        }
    };
    let check_target = buildcfg::Target::resolve(target_arg.as_deref());
    let files = match expand_check_paths(&inputs) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("{msg}");
            return 2;
        }
    };
    if files.is_empty() {
        eprintln!("error: 没有找到可检查的文件（目录会递归查找 .lx / .md）");
        return 2;
    }

    // 反例快照：带专属标记的 `.snap` 才会触发反例判定。先按文件读一次（并行前的
    // 串行 I/O 只读小文件），结果按下标存好，汇总阶段逐文件比对/刷新。
    // `.md` 不参与反例判定（那是 `--verify-output` 的领域）。
    // `snap_file_for` 供 `--update` 首次初始化：先 touch xxx.lx.snap 再刷新。
    let snap_for: Vec<Option<check_snap::DiagnosticSnapshot>> = files
        .iter()
        .map(|p| {
            if is_markdown(p) {
                None
            } else {
                check_snap::load_snapshot(p)
            }
        })
        .collect();
    let snap_file_for: Vec<bool> = files
        .iter()
        .map(|p| !is_markdown(p) && check_snap::snapshot_file_exists(p))
        .collect();

    // 并行度方案：`-j N` > `LX_JOBS` > CPU 核数的 1/3（最小 1，构建 split 并发同此），统一 clamp 到 1..=MAX_JOBS。
    // `.lx` 与 `.md` 按文件统一并行；多文件时每份 md 内串行查块，单份 md 保留块级并行，
    // 避免出现「文件级 × 块级」两层线程池 N×N 超卖。
    let budget = jobs.unwrap_or_else(default_jobs).clamp(1, MAX_JOBS);
    let is_md: Vec<bool> = files.iter().map(|p| is_markdown(p)).collect();
    let lx_positions: Vec<usize> = is_md
        .iter()
        .enumerate()
        .filter(|(_, md)| !**md)
        .map(|(idx, _)| idx)
        .collect();

    // prelude 复用（设计稿《文档块检查prelude复用设计》与 `.lx` 推广）：基线只建一次
    // （≈140 ms），按本次要查的单元总数（md 块 + `.lx` 文件）决定摊不摊得平——少于
    // 阈值走原来的「整段 core 拼进程序」路径；`--syntax-only` 不做 sema 用不上。
    if !syntax_only {
        let md_blocks: usize = files
            .iter()
            .zip(is_md.iter())
            .filter(|(_, md)| **md)
            .filter_map(|(p, _)| std::fs::read_to_string(p).ok())
            .map(|s| docmd::count_checkable_blocks(&s))
            .sum();
        // `core/*.lx` 使用独立的 check_std 基线，也计入是否值得建基线的单元数。
        let lx_files = lx_positions.len();
        prelude::configure(md_blocks + lx_files);
    }

    // 增量缓存：未变化的 .lx 文件直接回放上次诊断；`.md` 仍需逐块检查。
    let cache = CheckCache::new(!no_cache && !cache_env_on("LX_NO_CHECK_CACHE"));

    // 依赖图按父目录去重预加载：同目录的 N 个文件原本各解析一次 lx.toml，
    // 这里只解析一次再共享。错误信息按目录存，逐文件复制，与逐文件加载一致。
    let lx_dirs: Vec<String> = {
        let mut seen = HashSet::new();
        lx_positions
            .iter()
            .map(|&idx| paths::parent(&files[idx]))
            .filter(|d| seen.insert(d.clone()))
            .collect()
    };
    let dir_dsl: Vec<dslcfg::LoadedConfig> =
        parallel_map(lx_dirs.len(), budget.min(lx_dirs.len()), |i| {
            dslcfg::load_for(&lx_dirs[i])
        });
    let dsl_cache: HashMap<String, dslcfg::LoadedConfig> =
        lx_dirs.iter().cloned().zip(dir_dsl).collect();
    // 依赖图按包根去重：包内子模块（如 `frame/assertions.lx`）的 `@` 指向最近的
    // `lx.toml` 所在目录，清单也从那里读，而不是文件自己的目录。
    let man_dirs: Vec<String> = {
        let mut seen = HashSet::new();
        lx_positions
            .iter()
            .map(|&idx| {
                package_context(&files[idx])
                    .map(|(root, _)| root)
                    .unwrap_or_else(|| paths::parent(&files[idx]))
            })
            .filter(|d| seen.insert(d.clone()))
            .collect()
    };
    let dir_graphs = parallel_map(man_dirs.len(), budget.min(man_dirs.len()), |i| {
        let d = &man_dirs[i];
        let probe = paths::join(d, "lx.toml");
        load_manifest_msg(&probe).map(|mut g| {
            g.set_target(check_target.clone());
            g.apply_global_defines(&cli_defs);
            g
        })
    });
    let man_cache: HashMap<String, Result<manifest::PackageGraph, String>> =
        man_dirs.into_iter().zip(dir_graphs).collect();

    let mut results: Vec<Option<CheckBuf>> = (0..files.len()).map(|_| None).collect();
    // --stream：记录哪些文件的诊断已在完成时即时回放，最后统一回放时跳过它们。
    // 索引与 results 一致（都是 files 的下标）。
    let mut streamed: Vec<bool> = vec![false; files.len()];
    let mut progress = CheckProgress::new(files.len(), started);
    // 全部文件统一调度：旧实现先并行查完 `.lx`，再逐份串行查 `.md`，文档阶段的
    // CPU 大量空转。文件数 > 1 时每份 md 内部串行查块，避免文件级 × 块级两层线程池
    // 超卖；只查一份 md 时仍保留块级并行。
    let workers = budget.min(files.len());
    let outs = parallel_map_live(
        files.len(),
        workers,
        |idx| {
            let md_jobs = if files.len() == 1 { budget } else { 1 };
            check_file(
                &files[idx],
                dump,
                syntax_only,
                verify,
                md_jobs,
                &man_cache,
                &cli_defs,
                &check_target,
                &dsl_cache,
                &cache,
            )
        },
        |ev| match ev {
            Some((idx, buf)) => {
                if stream && snap_for[idx].is_none() {
                    // 流式：先清掉进度行，立刻回放这个文件的诊断并标记，
                    // 最后统一回放时跳过它。回调在主线程执行，不与 worker 抢输出。
                    // 反例文件的诊断要交给汇总阶段做快照判定，不能在这里当普通错误回放。
                    progress.finish();
                    buf.emit(verbose);
                    streamed[idx] = true;
                }
                progress.advance(1);
            }
            None => progress.advance(0),
        },
    );
    for (idx, buf) in outs.into_iter().enumerate() {
        results[idx] = Some(buf);
    }
    progress.finish();

    let mut rc = 0u8;
    let mut files_passed = 0usize;
    let mut files_failed = 0usize;
    let mut snaps_matched = 0usize;
    let mut md_seen = false;
    let (mut blocks_pass, mut blocks_skip, mut blocks_fail, mut blocks_mismatch) = (0, 0, 0, 0);
    let (mut warnings, mut errors) = (0, 0);
    for (idx, buf) in results.into_iter().enumerate() {
        let Some(buf) = buf else { continue };

        // 反例文件：带专属标记的快照，或 `--update` 下旁边已有 .snap（首次初始化）。
        let has_marked_snap = snap_for[idx].is_some();
        let is_negative = has_marked_snap || (update_snaps && snap_file_for[idx]);
        if is_negative {
            let path = &files[idx];
            let frc = buf.rc();
            let diag = check_snap::normalize_diag(&buf.err_text(), path);

            if update_snaps {
                // 刷新快照：反例必须产生诊断（error 或 warning 都算），拒绝把
                // "意外干净"写成空诊断快照。退出码按实际写入，error 为 1、纯 warning 为 0。
                if !diag.is_empty() {
                    let content = check_snap::render_snapshot(path, frc, &diag);
                    let sp = check_snap::snap_path(path);
                    match std::fs::write(&sp, content) {
                        Ok(()) => println!("已更新反例快照: {sp}"),
                        Err(e) => {
                            eprintln!("error: 无法写反例快照 {sp}: {e}");
                            rc = rc.max(2);
                            files_failed += 1;
                            continue;
                        }
                    }
                } else {
                    eprintln!("error: 反例 {path} 没有产生任何诊断，不刷新为空诊断快照");
                    rc = rc.max(1);
                    files_failed += 1;
                    continue;
                }
                files_passed += 1;
                snaps_matched += 1;
                continue;
            }

            // 正常判定：按快照声明的退出码（error=1 / 纯 warning=0）比对，
            // 且诊断非空、逐字节一致。旧快照没有声明时沿用「必须报错」语义。
            let snap = snap_for[idx].as_ref().expect("反例必有快照");
            let exit_matches = match snap.declared_exit {
                Some(expected) => frc == expected,
                None => frc != 0,
            };
            let matched = exit_matches && !diag.is_empty() && diag == snap.expected_diag;
            if matched {
                if verbose {
                    println!("{path}: 反例诊断符合快照");
                }
                files_passed += 1;
                snaps_matched += 1;
            } else {
                eprintln!("反例诊断不符: {path}");
                match snap.declared_exit {
                    Some(expected) if frc != expected => {
                        eprintln!("  退出码不符：期望 {expected}，实际 {frc}");
                    }
                    None if frc == 0 => {
                        eprintln!("  反例意外通过了 check（期望报错）");
                    }
                    _ => {}
                }
                if diag.is_empty() {
                    eprintln!("  没有产生任何诊断（期望有 error 或 warning）");
                }
                eprintln!(
                    "--- 快照（期望） ---\n{}\n--- 实际（check） ---\n{}",
                    snap.expected_diag, diag
                );
                // 不 emit 原始诊断：diff 的「实际」段已含同一份文本，避免重复刷屏
                rc = rc.max(1);
                files_failed += 1;
            }
            // 反例的诊断是预期输出，不计入 errors/warnings 汇总
            continue;
        }

        if !streamed[idx] {
            buf.emit(verbose);
        }
        let frc = buf.rc();
        rc = rc.max(frc);
        if frc == 0 {
            files_passed += 1;
        } else {
            files_failed += 1;
        }
        let st = buf.stats;
        warnings += st.warnings;
        errors += st.errors;
        if st.is_md {
            md_seen = true;
            blocks_pass += st.blocks_pass;
            blocks_skip += st.blocks_skip;
            blocks_fail += st.blocks_fail;
            blocks_mismatch += st.blocks_mismatch;
        }
    }
    print_check_summary(
        files_passed,
        files_failed,
        snaps_matched,
        md_seen,
        blocks_pass,
        blocks_skip,
        blocks_fail,
        blocks_mismatch,
        warnings,
        errors,
        started.elapsed(),
    );
    cache.report();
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
            eprintln!(
                "error: `fmt` 暂不支持 Markdown（{path}）；其中的 ```lx 代码块请先用 `lx check` 校验"
            );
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
        // 自定义 XML 基座 DSL 需要读该文件作用域的 lx.dsl.toml；配置解析失败时保守地
        // 退回只处理内建 ui/xml，避免误改 base = "str" 的字面量空白。
        let scopes = dslcfg::DslScopes::load(&module::FsResolver, &[path.to_string()]);
        let empty_cfg = dslcfg::DslConfig::default();
        let dsl_cfg = if scopes.has_errors() {
            &empty_cfg
        } else {
            scopes.config_at(path)
        };
        let Some(out) = fmt::format_with_dsl(&raw, dsl_cfg) else {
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

/// 包内文件定位：从文件所在目录向上找最近的 `lx.toml`，返回（包根目录, 相对包根的
/// 模块路径）。文件就在包根目录时模块路径为空；不在任何包内返回 `None`。
fn package_context(path: &str) -> Option<(String, Vec<String>)> {
    let fname = std::path::Path::new(path).file_name()?.to_string_lossy();
    let stem = fname.strip_suffix(".lx")?.to_string();
    let mut segs: Vec<String> = vec![stem];
    let mut dir = paths::normalize(&paths::parent(path));
    loop {
        if paths::is_file(&paths::join(&dir, "lx.toml")) {
            return Some((dir, segs));
        }
        let parent = paths::parent(&dir);
        if parent == dir || dir == "." {
            return None;
        }
        let name = std::path::Path::new(&dir)
            .file_name()?
            .to_string_lossy()
            .to_string();
        segs.insert(0, name);
        dir = parent;
    }
}

fn check_file(
    path: &str,
    dump: bool,
    syntax_only: bool,
    verify: bool,
    md_jobs: usize,
    man_cache: &HashMap<String, Result<manifest::PackageGraph, String>>,
    cli_defs: &[(String, manifest::ConstValue)],
    target: &buildcfg::Target,
    dsl_cache: &HashMap<String, dslcfg::LoadedConfig>,
    cache: &CheckCache,
) -> CheckBuf {
    let mut buf = CheckBuf::default();
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            buf.errln(format!("error: 无法读取 `{path}`: {e}"));
            buf.stats.errors = 1;
            buf.set_rc(2);
            return buf;
        }
    };

    if is_markdown(path) {
        let dir = paths::parent(path);
        let loaded_dsl: std::borrow::Cow<dslcfg::LoadedConfig> = match dsl_cache.get(&dir) {
            Some(c) => std::borrow::Cow::Borrowed(c),
            None => std::borrow::Cow::Owned(load_dsl_config(path)),
        };
        // 文档块也走结果缓存：一次 `check docs/*.md` 的 358 个块每个都要把 6.2k 行 core
        // 前端重跑一遍（sema 占九成），没改动时纯属重复劳动。键要覆盖路径（诊断里的文本）、
        // 文档原文、生效的 `lx.dsl.toml`、选项、二进制指纹（`cache.key` 内已含），以及
        // `--verify-output` 编译示例用的 `CC`——换编译器/换 cc 的结果不能互相顶替。
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let key = cache.key(
            path,
            &raw,
            &[],
            "",
            &format!("{}\u{1}{}", loaded_dsl.path, loaded_dsl.source),
            dump,
            syntax_only,
            verify,
            &cc,
        );
        if let Some(hit) = cache.get(&key) {
            return hit;
        }
        let buf = docmd::check_md_jobs(path, &raw, syntax_only, verify, md_jobs, &loaded_dsl);
        cache.put(&key, &buf);
        return buf;
    }

    // 跨文件模块：先把 `mod NAME;` 展开成 inline 块，后续各阶段无需感知多文件。
    // `sm` 负责把合并坐标的诊断翻译回原文件与行号。
    // 依赖图按父目录共享（check() 预加载）：同目录文件不必各解析一次 lx.toml。
    let dir = paths::parent(path);
    let pkg_ctx = package_context(path);
    let man_dir = pkg_ctx
        .as_ref()
        .map(|(root, _)| root.clone())
        .unwrap_or_else(|| dir.clone());
    let man = match man_cache.get(&man_dir) {
        Some(Ok(m)) => std::borrow::Cow::Borrowed(m),
        Some(Err(msg)) => {
            buf.err(msg.clone());
            buf.stats.errors = 1;
            buf.set_rc(2);
            return buf;
        }
        // 缓存未命中只在未来新增调用点时出现；兜底现加载，行为与旧版一致
        None => match load_manifest_msg(path) {
            Ok(mut m) => {
                m.set_target(target.clone());
                m.apply_global_defines(cli_defs);
                std::borrow::Cow::Owned(m)
            }
            Err(msg) => {
                buf.err(msg);
                buf.stats.errors = 1;
                buf.set_rc(2);
                return buf;
            }
        },
    };
    // 先展开一次：既拿到后续检查用的源码，也顺便记录所有依赖文件（含各作用域
    // 的 `lx.dsl.toml`）用于缓存键。展开只读文件，远便宜于语义分析。
    let rec = RecordingResolver {
        files: RefCell::new(Vec::new()),
    };
    // prelude 复用（`.lx` 推广）：基线已冻结时不再把整份 core 拼进本文件——
    // 展开跳过 `inject_core`，sema 在基线上 clone 只查本文件新增项。
    // 例外：`--dump-ast` 打印的是整个 program（含 core），不做拆分。
    // `core/*.lx` 使用独立 `check_std` 基线，保留标准库专用借用检查口径。
    let core_src = module::is_core_source_path(path);
    let hot_src = core_src && path.replace('\\', "/").ends_with("/hot.lx");
    let env = if dump || syntax_only {
        None
    } else if hot_src {
        prelude::std_baseline_for_hot()
    } else if core_src {
        prelude::std_baseline()
    } else {
        prelude::baseline()
    };
    let expanded = match (env, &pkg_ctx) {
        (Some(_), Some((root, rel))) => {
            module::expand_file_without_core_in_package(&raw, path, root, rel, &rec, &man)
        }
        (Some(_), None) => module::expand_file_without_core(&raw, path, &rec, &man),
        (None, Some((root, rel))) => {
            module::expand_file_with_in_package(&raw, path, root, rel, &rec, &man)
        }
        (None, None) => module::expand_file_with(&raw, path, &rec, &man),
    };
    // 多作用域配置：按展开涉及的每个源文件目录各自解析 `lx.dsl.toml`
    // （入口包、同包子模块、依赖包各自生效，互不泄漏）；配置读取也走 rec 进缓存键。
    let scopes = match &expanded {
        Ok((_, sm)) => dslcfg::DslScopes::load(&rec, &sm.file_paths()),
        Err(_) => dslcfg::DslScopes::load(&rec, &[path.to_string()]),
    };
    let cfg_diags = render_scopes_diags(&scopes);
    let deps = rec.files.borrow().clone();
    // 缓存键用展开后的源码（含注入的编译期变量值），环境/git/日期规则变化才能正确失效。
    let cache_src: &str = match &expanded {
        Ok((src, _)) => src.as_str(),
        Err(_) => &raw,
    };
    let key = cache.key(
        path,
        cache_src,
        &deps,
        &format!("{:?}", man.as_ref()),
        &dsl_config_key(&scopes),
        dump,
        syntax_only,
        verify,
        "",
    );
    if let Some(hit) = cache.get(&key) {
        return hit;
    }

    let (src, sm) = match expanded {
        Ok(v) => v,
        Err(e) => {
            let d = diagnostics::Diag::new(e.code, e.msg, e.span);
            buf.errln(diagnostics::render_terminal(&e.path, &e.src, &d));
            buf.stats.errors = 1;
            buf.set_rc(1);
            cache.put(&key, &buf);
            return buf;
        }
    };

    let mut diags = Vec::new();
    if !cfg_diags.is_empty() {
        for block in &cfg_diags {
            buf.errln(block.trim_end());
        }
        // 配置本身有错：仍继续检查源码（前缀未注册会再报 LX0361，便于一次看全），
        // 配置错误的计数在下面汇总时单独合并。
    }
    let fe_enabled = !cache_env_on("LX_NO_FRONTEND_CACHE");
    let mut pc = pcache::Session::new(&sm, &compiler_fingerprint(), fe_enabled);
    let tokens = if fe_enabled {
        Vec::new()
    } else {
        lexer::lex(&src, &mut diags)
    };
    let mut program = if fe_enabled {
        pc.parse(&scopes, man.prefixes.clone(), &mut diags)
    } else {
        parser::parse_program_with_scopes_and_prefixes(
            &tokens,
            &mut diags,
            &scopes,
            &sm,
            man.prefixes.clone(),
        )
    };
    pc.report();
    program.pkg_deps = man.root_aliases();
    program.pkg_prefixes = man.prefixes.clone();
    // 语法有错就不再跑语义，避免级联噪声
    if !syntax_only && diags.is_empty() {
        let sema_diags = if let Some(env) = env {
            // 基线里的 core 全局表就是「整段 core 拼进去再查」的结果，只查本文件新增项；
            // core 源文件进来的是 check_std 基线，force_std 随基线保留。
            sema::check_after(env, &program)
        } else if core_src {
            sema::check_std(&program)
        } else {
            sema::check(&program)
        };
        diags.extend(sema_diags);
    }
    // 丢弃豁免审计（设计稿 §7.3）：行内「ok-to-drop: <原因>」标记抑制 W0121
    lint::audit_expanded(&mut diags, &sm);

    for d in &diags {
        buf.err(sm.render_terminal_block(d));
    }

    // §6.7：`W` 前缀告警只提示，不阻断构建
    let cfg_errors = scopes.error_count();
    let errors = diagnostics::error_count(&diags) + cfg_errors;
    let warnings = diags.len() - diagnostics::error_count(&diags);
    buf.stats.errors = errors;
    buf.stats.warnings = warnings;
    if errors == 0 {
        let stage = if syntax_only {
            "词法与语法"
        } else {
            "词法、语法与语义"
        };
        let tail = if warnings > 0 {
            format!("，{warnings} 个警告")
        } else {
            String::new()
        };
        // 复用路径下 `tokens` / parse 缓存只覆盖展开后的源文件片段：把 core 的
        // 记号数加回来，输出与拼接路径一致。
        let token_count = if fe_enabled {
            pc.last_token_count
        } else {
            tokens.len()
        } + if env.is_some() {
            prelude::core_token_count()
        } else {
            0
        };
        buf.voutln(format!(
            "{}: {stage}检查通过（{} 个记号{}）",
            path, token_count, tail
        ));
        if dump {
            buf.out(ast::dump_program(&program));
        }
        buf.set_rc(0);
    } else {
        buf.errln(format!("\n{errors} 个错误"));
        buf.set_rc(1);
    }
    cache.put(&key, &buf);
    buf
}

/// `build` / `run`：前端检查 → 生成 C → （run 时）调用 cc 编译并执行
/// 临时可执行文件文件名：Windows 必须带 `.exe`，否则 CreateProcess 拒绝执行。
fn temp_exe_file_name(stem: &str, pid: u32, windows: bool) -> String {
    let base = format!("lx-{stem}-{pid}");
    if windows { format!("{base}.exe") } else { base }
}

/// 包入口的 `[[bin]]` 显示名：首字母大写，作为 `lx run` 临时可执行文件名，
/// macOS Dock 标签就会显示应用名（如 `Linc`）而不是 `lx-<stem>-<pid>`。
fn package_bin_display_name(path: &str) -> Option<String> {
    let (root, _) = package_context(path)?;
    let m = manifest::load_dir(&root).ok()?;
    let norm = paths::normalize(path);
    let b = m.bins.iter().find(|b| paths::normalize(&b.path) == norm)?;
    let mut chars = b.name.chars();
    let first = chars.next()?;
    let mut name: String = first.to_uppercase().collect();
    name.push_str(chars.as_str());
    if name.is_empty() { None } else { Some(name) }
}

/// `lx run` 的临时可执行路径：包入口放进 `lx-run-<pid>/<应用名>`，避免同名并发撞车；
/// 普通单文件保持 `lx-<stem>-<pid>`。
fn run_temp_exe_path(path: &str, stem: &str) -> std::path::PathBuf {
    if let Some(name) = package_bin_display_name(path) {
        let dir = std::env::temp_dir().join(format!("lx-run-{}", std::process::id()));
        note_temp_path(&dir);
        let file = if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name
        };
        let p = dir.join(file);
        note_temp_path(&p);
        let _ = std::fs::create_dir_all(&dir);
        return p;
    }
    let p = std::env::temp_dir().join(temp_exe_file_name(stem, std::process::id(), cfg!(windows)));
    note_temp_path(&p);
    p
}

/// 删除临时可执行文件；包入口的 `lx-run-<pid>/` 目录空了也一并删掉。
fn remove_temp_exe(p: &std::path::Path) {
    let _ = std::fs::remove_file(p);
    if let Some(parent) = p.parent() {
        if parent
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("lx-run-"))
        {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

/// 子进程被哪个信号终止（Unix）；正常退出或非 Unix 返回 `None`。
fn exit_status_signal(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// 常见致命信号的短名，给诊断行用；不认识的只打编号。
fn signal_name(sig: i32) -> &'static str {
    match sig {
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => "未知信号",
    }
}

/// 子进程的退出码：正常退出给原码；被信号杀掉按 shell 惯例给 `128 + 信号`。
///
/// 以前这里一律 `code().unwrap_or(1)`，SIGSEGV 会被压成 1——看起来像程序自己
/// `return 1`，调试时会往错方向查。
fn exit_status_code(status: &std::process::ExitStatus) -> u8 {
    if let Some(code) = status.code() {
        return code as u8;
    }
    match exit_status_signal(status) {
        // 128 + 信号号；u8 装得下（信号 ≤ 64）
        Some(sig) => 128u8.saturating_add(sig as u8),
        None => 1,
    }
}

/// 一句话描述结束方式，给 `lx test` 的失败报告用。
fn describe_exit(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("退出码 {code}"),
        None => match exit_status_signal(status) {
            Some(sig) => format!("被信号 {sig}（{}）终止", signal_name(sig)),
            None => "非正常退出".to_string(),
        },
    }
}

/// 运行生成的可执行文件：透传退出码（含信号），失败时写一行诊断到 stderr。
/// `prog_args` 是 `lx run x.lx -- a b` 里 `--` 之后的用户参数，原样交给程序
/// （程序的 `args()` 拿到的就是它，不含程序名）。
///
/// 墙钟超时由 `LX_RUN_TIMEOUT` 指定（秒）：缺省 300，`0` 表示不限制，非法值退回
/// 缺省并告警。到点杀掉子进程并返回 124（沿用 GNU timeout 的惯例），避免像
/// `read_line()` 这类等到 EOF 的用例失控后长期占着磁盘与锁。
/// stdin 是交互式终端（TTY）时默认不设超时——GUI/TUI/REPL 一直运行到用户退出；
/// 显式设置非空 `LX_RUN_TIMEOUT` 时仍按给定秒数看门。
fn run_exe(exe: &std::path::Path, prog_args: &[String], package_root: Option<&str>) -> u8 {
    let timeout = run_timeout_for(std::io::IsTerminal::is_terminal(&std::io::stdin()));
    let mut cmd = std::process::Command::new(exe);
    cmd.args(prog_args);
    if let Some(root) = package_root {
        cmd.env("LX_PACKAGE_ROOT", root);
    }
    // 把当前 lx 编译器路径传给被运行的 LX 程序：Linc 内置 LX 语言服务可直接
    // 以 `<LX_BIN> lsp --stdio` 启动，无需用户再配置 lsp 或保证 lx 在 PATH 中。
    if let Ok(lx_exe) = std::env::current_exe() {
        cmd.env("LX_BIN", lx_exe);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: 无法运行生成的可执行文件: {e}");
            return 1;
        }
    };
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(sig) = exit_status_signal(&status) {
                    eprintln!("error: 程序被信号 {sig}（{}）终止", signal_name(sig));
                }
                return exit_status_code(&status);
            }
            Ok(None) => {
                if let Some(limit) = timeout {
                    if started.elapsed() >= limit {
                        let _ = child.kill();
                        let _ = child.wait(); // 回收，避免僵尸进程
                        eprintln!(
                            "error: 程序运行超过 {} 秒，已终止（用 LX_RUN_TIMEOUT 调整，0 为不限制）",
                            limit.as_secs()
                        );
                        return 124;
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                eprintln!("error: 等待程序退出失败: {e}");
                let _ = child.kill();
                let _ = child.wait();
                return 1;
            }
        }
    }
}

/// 读 `LX_RUN_TIMEOUT`（秒）。`0` 关闭看门狗；非法值告警并退回缺省 300。
fn run_timeout() -> Option<Duration> {
    parse_run_timeout(&std::env::var("LX_RUN_TIMEOUT").unwrap_or_default())
}

/// 按是否交互式终端决定看门狗：交互式（stdin 是 TTY）且未显式设置
/// `LX_RUN_TIMEOUT` 时不限时；非交互（管道/重定向/CI）沿用默认 300 秒。
fn run_timeout_for(interactive: bool) -> Option<Duration> {
    parse_run_timeout_for(
        interactive,
        &std::env::var("LX_RUN_TIMEOUT").unwrap_or_default(),
    )
}

/// `run_timeout_for` 的纯解析：交互式终端默认不看门，显式非空值仍生效。
fn parse_run_timeout_for(interactive: bool, raw: &str) -> Option<Duration> {
    if interactive && raw.trim().is_empty() {
        return None;
    }
    parse_run_timeout(raw)
}

/// `LX_RUN_TIMEOUT` 的纯解析：空/非法都退回缺省，`0` 关看门狗。
fn parse_run_timeout(raw: &str) -> Option<Duration> {
    const DEFAULT_SECS: u64 = 300;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Duration::from_secs(DEFAULT_SECS));
    }
    match trimmed.parse::<u64>() {
        Ok(0) => None,
        Ok(n) => Some(Duration::from_secs(n)),
        Err(_) => {
            eprintln!("warning: LX_RUN_TIMEOUT=`{raw}` 不是非负整数，使用默认 {DEFAULT_SECS} 秒");
            Some(Duration::from_secs(DEFAULT_SECS))
        }
    }
}

/// 临时可执行文件的作用域守卫：无论正常返回还是 panic 都尝试删除。
/// 文件名即 `lx-<stem>-<pid>`，与 `temp_exe_file_name` 一致。
struct TempRunExe(std::path::PathBuf);

impl Drop for TempRunExe {
    fn drop(&mut self) {
        remove_temp_exe(&self.0);
    }
}

/// 运行结束后删掉整个临时产物目录（含临时 exe 与切出的 C 单元文件）。
/// 失败/编译报错路径不在守卫作用域内，中间产物照旧保留给排查用。
struct TempRunDir(std::path::PathBuf);

impl Drop for TempRunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 记一个本次调用产生的临时路径（文件或目录）进清扫清单。`sweep_stale_temp_exes`
/// 只 stat 清单里记过的路径——不盲扫整个 TMPDIR（实测 11 万条目、盲扫是每次
/// run 的固定税）。清单是追加式文本、一行一个绝对路径；写失败静默（清扫是卫生
/// 不是功能）。并发 run 各追加各的，行级追加足够。
fn note_temp_path(path: &std::path::Path) {
    let manifest = std::env::temp_dir().join("lx-temp-manifest");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&manifest)
    {
        use std::io::Write;
        let _ = writeln!(f, "{}", path.display());
    }
}

/// 启动时清扫上次异常退出遗留的 `lx-*` 临时可执行文件。
///
/// 判定只看年龄：超过 24 小时的一律删。正常一次 `lx run` 几秒到几分钟就结束，
/// 退出时守卫也会删掉；能留到隔天的只可能是被 kill / 崩溃 / 死机那次的残留。
/// 不探测 pid：探测要 fork 外部进程（卡、有权限噪音），而 24 小时窗口远大于
/// 任何正常编译+运行的耗时，不会误伤正在跑的程序。全程只用标准库，静默失败。
fn sweep_stale_temp_exes() {
    const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
    // 清扫按小时限频：marker 文件的 mtime 记上次清扫，1 小时内不重扫——
    // 清扫的是 >24h 陈旧残留，按小时足够。marker 读写失败一律照扫。
    const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);
    let now = SystemTime::now();
    let dir = std::env::temp_dir();
    let marker = dir.join("lx-sweep-marker");
    if let Ok(meta) = std::fs::metadata(&marker) {
        if let Ok(modified) = meta.modified() {
            if let Ok(age) = now.duration_since(modified) {
                if age < SWEEP_INTERVAL {
                    return;
                }
            }
        }
    }
    // 清单口径：只清 lx 自己产生的临时文件——每次 run/build 把临时路径记进
    // `$TMPDIR/lx-temp-manifest`，清扫只 stat 清单条目（千级），不再全扫 TMPDIR。
    // 清单不存在（首次部署在这套机制之前攒下的泄漏）：做一次全扫兜底清掉旧残留，
    // 之后建清单、只扫清单。
    let manifest = dir.join("lx-temp-manifest");
    let paths: Vec<String> = match std::fs::read_to_string(&manifest) {
        Ok(s) => s
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect(),
        Err(_) => {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                return;
            };
            let mut boot = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let core = name.strip_suffix(".exe").unwrap_or(&name);
                if !core.starts_with("lx-") {
                    continue;
                }
                // 末段必须是 pid：`lx-<stem>-<pid>[.exe]`
                let Some((_, pid)) = core.rsplit_once('-') else {
                    continue;
                };
                if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                boot.push(entry.path().display().to_string());
            }
            boot
        }
    };
    let mut kept: Vec<String> = Vec::new();
    for p in &paths {
        let Ok(meta) = std::fs::metadata(p) else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            kept.push(p.clone());
            continue;
        };
        if let Ok(age) = now.duration_since(modified) {
            if age >= MAX_AGE {
                if meta.is_dir() {
                    let _ = std::fs::remove_dir_all(p);
                } else {
                    let _ = std::fs::remove_file(p);
                }
                continue;
            }
        }
        kept.push(p.clone());
    }
    let mut out = String::new();
    for p in &kept {
        out.push_str(p);
        out.push('\n');
    }
    let _ = std::fs::write(&manifest, out);
    let _ = std::fs::write(&marker, b"");
}

/// C14：模块独立编译单元。`lx_rt` + `lx_prog.h` + 每个模块一个 `.c`，
/// 逐个 `-c` 出 `.o` 再链接。
/// `lx build` 的 `[bundle]` 阶段：在编译前读取入口包配置并做预检。
///
/// 返回 `Ok(None)` 表示本次不打包（没写 `[bundle]`、单文件包、`run`/`--emit-c`/
/// `--dev-module`/`--no-bundle`）。预检错误直接带诊断码交给调用方打印。
fn prepare_bundle_for_build(
    path: &str,
    target: Option<&str>,
    skip: bool,
) -> Result<Option<lx_bundle::BundleRequest>, String> {
    if skip {
        return Ok(None);
    }
    let Some((root, _)) = package_context(path) else {
        return Ok(None);
    };
    let manifest_path = paths::join(&root, "lx.toml");
    let m = manifest::load_dir(&root)
        .map_err(|e| format!("error[{}]: {}\n  --> {}\n", e.code, e.msg, e.path))?;
    let Some(cfg) = m.bundle.clone() else {
        return Ok(None);
    };
    let Some(version) = m.version.as_ref() else {
        return Err(format!(
            "error[LX0410]: 启用 `[bundle]` 时 `[package] version` 必填（用于产物名与安装器版本号）\n  --> {manifest_path}\n"
        ));
    };
    let norm_entry = paths::normalize(path);
    let bin_name = m
        .bins
        .iter()
        .find(|b| paths::normalize(&b.path) == norm_entry)
        .map(|b| b.name.clone())
        .unwrap_or_else(|| {
            std::path::Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| m.name.clone())
        });
    let tgt = buildcfg::Target::resolve(target);
    let req = lx_bundle::BundleRequest {
        package_dir: PathBuf::from(&root),
        package_name: m.name.clone(),
        version: version.to_string(),
        bin_name,
        exe_path: PathBuf::new(),
        target_os: tgt.os,
        target_arch: tgt.arch,
        config: cfg,
    };
    lx_bundle::preflight(&req).map_err(|e| lx_bundle::render_error(&e, &manifest_path))?;
    Ok(Some(req))
}

/// 声明了 `[bundle]` 的包，`lx build` 未给 `-o` 时默认可执行产物也放进打包输出目录
/// （`[bundle] out_dir`，默认 `<包根>/dist`），这样可执行文件、staging 与安装包都在同一
/// 可被 `.gitignore` 的目录里；`-o` 显式指定时仍以 `-o` 为准。
fn bundle_default_output(path: &str, target: Option<&str>) -> Option<String> {
    let (root, _) = package_context(path)?;
    let m = manifest::load_dir(&root).ok()?;
    let cfg = m.bundle.as_ref()?;
    let out_dir = if cfg.out_dir.trim().is_empty() {
        paths::join(&root, "dist")
    } else {
        cfg.out_dir.clone()
    };
    let norm_entry = paths::normalize(path);
    let bin_name = m
        .bins
        .iter()
        .find(|b| paths::normalize(&b.path) == norm_entry)
        .map(|b| b.name.clone())
        .unwrap_or_else(|| {
            std::path::Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| m.name.clone())
        });
    let tgt = buildcfg::Target::resolve(target);
    let file_name = if tgt.os == "windows" {
        format!("{bin_name}.exe")
    } else {
        bin_name
    };
    Some(paths::join(&out_dir, &file_name))
}

/// `lx build` 的 `post_build` 钩子计划（清单解析后确定；执行时按宿主 OS 选命令）。
struct PostBuildPlan {
    package_dir: PathBuf,
    hook: manifest::PostBuildHook,
}

fn prepare_post_build(
    path: &str,
    disabled: bool,
    no_bundle: bool,
) -> Result<Option<PostBuildPlan>, String> {
    if disabled {
        return Ok(None);
    }
    let Some((root, _)) = package_context(path) else {
        return Ok(None);
    };
    let m = manifest::load_dir(&root)
        .map_err(|e| format!("error[{}]: {}\n  --> {}\n", e.code, e.msg, e.path))?;
    let Some(hook) = m.post_build else {
        return Ok(None);
    };
    // `--no-bundle` 跳过打包包的后置动作；没有 [bundle] 的普通包不受影响。
    if no_bundle && m.bundle.is_some() {
        return Ok(None);
    }
    Ok(Some(PostBuildPlan {
        package_dir: PathBuf::from(root),
        hook,
    }))
}

fn absolutize_path(path: &std::path::Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn run_post_build_hook(
    plan: &PostBuildPlan,
    bundle_plan: Option<&lx_bundle::BundleRequest>,
    artifact: Option<&lx_bundle::BundleArtifact>,
    exe_path: &std::path::Path,
    main_path: &str,
) -> u8 {
    let host_os = std::env::consts::OS;
    let Some(argv) = plan.hook.command_for(host_os) else {
        return 0;
    };
    let Some((program, args)) = argv.split_first() else {
        note!("error[LX0415]: post_build 命令为空");
        return 1;
    };
    let package_dir = absolutize_path(&plan.package_dir);
    let raw_program = std::path::Path::new(program);
    // 相对路径程序（如 ./scripts/install.sh 或 scripts/install.sh）按包根解析；裸命令名走 PATH。
    let program = if !raw_program.is_absolute()
        && (program.contains('/') || program.contains('\\') || program.starts_with('.'))
    {
        package_dir.join(raw_program)
    } else {
        raw_program.to_path_buf()
    };
    let mut cmd = std::process::Command::new(&program);
    cmd.args(args);
    cmd.current_dir(&package_dir);
    cmd.stdin(std::process::Stdio::inherit());
    cmd.stdout(std::process::Stdio::inherit());
    cmd.stderr(std::process::Stdio::inherit());
    let exe_abs = absolutize_path(exe_path);
    cmd.env("LX_PACKAGE_ROOT", &package_dir);
    cmd.env("LX_BUILD_BIN", &exe_abs);
    if let Some(parent) = exe_abs.parent() {
        cmd.env("LX_BUILD_OUT_DIR", parent);
    } else {
        cmd.env_remove("LX_BUILD_OUT_DIR");
    }
    match (artifact, bundle_plan) {
        (Some(artifact), Some(req)) => {
            cmd.env("LX_BUNDLE_ARTIFACT", absolutize_path(&artifact.path));
            cmd.env(
                "LX_BUNDLE_KIND",
                match artifact.platform {
                    "macos" => "dmg",
                    "windows" => "exe",
                    _ => "AppImage",
                },
            );
            cmd.env("LX_BUNDLE_APP", absolutize_path(&req.staged_app_dir()));
        }
        _ => {
            cmd.env_remove("LX_BUNDLE_ARTIFACT");
            cmd.env_remove("LX_BUNDLE_KIND");
            cmd.env_remove("LX_BUNDLE_APP");
        }
    }
    let shown = argv.join(" ");
    println!("{main_path}: 执行 post_build（{host_os}）→ {shown}");
    match cmd.status() {
        Ok(status) if status.success() => 0,
        Ok(status) => {
            note!("error[LX0415]: post_build 命令失败（{status}）：{shown}");
            1
        }
        Err(e) => {
            note!(
                "error[LX0415]: 无法执行 post_build 命令 `{}`：{e}",
                program.display()
            );
            1
        }
    }
}

/// 构建成功收尾：先按需打包，再执行 post_build 钩子；任一步失败返回非零。
fn finish_build(
    bundle_plan: Option<&lx_bundle::BundleRequest>,
    post_plan: Option<&PostBuildPlan>,
    exe_path: &std::path::Path,
    main_path: &str,
) -> u8 {
    let mut artifact: Option<lx_bundle::BundleArtifact> = None;
    if let Some(plan) = bundle_plan {
        let mut req = plan.clone();
        req.exe_path = exe_path.to_path_buf();
        let manifest_path = paths::join(&req.package_dir.to_string_lossy(), "lx.toml");
        match lx_bundle::bundle(&req) {
            Ok(built) => {
                println!("{main_path}: 已打包 → {}", built.path.display());
                artifact = Some(built);
            }
            Err(e) => {
                note!("{}", lx_bundle::render_error(&e, &manifest_path).trim_end());
                return 1;
            }
        }
    }
    if let Some(plan) = post_plan {
        return run_post_build_hook(plan, bundle_plan, artifact.as_ref(), exe_path, main_path);
    }
    0
}

fn build_split_files(
    files: &codegen::SplitFiles,
    path: &str,
    out: Option<String>,
    emit_c: bool,
    run: bool,
    dev_module: bool,
    prog_args: &[String],
    c_out: Option<String>,
    target: Option<&str>,
    cc_override: Option<&str>,
    sysroot: Option<&str>,
    opt: &str,
    prebuilt_objs: &[std::path::PathBuf],
    bundle_plan: Option<&lx_bundle::BundleRequest>,
    post_build_plan: Option<&PostBuildPlan>,
) -> u8 {
    let src_path = std::path::Path::new(path);
    let stem = src_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out".to_string());
    // 产物名按目标平台判 .exe（交叉编译 windows 目标时不再按宿主误判）。
    let tgt = buildcfg::Target::resolve(target);

    // 只吐 C 时：`--c <目录>` 指定目录，否则源码旁 `<stem>.split/`
    // 直接编译时：一律用临时目录，源码树里不留垃圾
    let dir = if emit_c {
        match c_out {
            Some(d) => std::path::PathBuf::from(d),
            None => src_path.with_extension("split"),
        }
    } else {
        let d = std::env::temp_dir().join(format!("lx-split-{stem}-{}", std::process::id()));
        note_temp_path(&d);
        d
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        note!("error: 无法创建目录 `{}`: {e}", dir.display());
        return 1;
    }
    compile_status::stage("写入 C 代码");

    let guard = |name: &str, body: &str| {
        let tag = name.to_uppercase().replace(['.', '-'], "_");
        format!("#ifndef {tag}\n#define {tag}\n\n{body}\n#endif\n")
    };
    // 单元文件名会丢掉 `::` / `-` 的区别；保留 文件名 -> 模块 key 映射，供
    // 开发构建按 `[dev] opt_o0` 给冷模块选 `-O0`。
    let mut unit_key_by_file: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut writes: Vec<(String, String)> = vec![
        ("lx_rt.h".into(), guard("LX_RT_H", &files.rt_header)),
        (
            "lx_rt.c".into(),
            format!(
                "#include \"lx_rt.h\"\n\n{}{}",
                extract_sites_table(&files.rt_source).0,
                if dev_module {
                    "\nextern void lx_init_globals(void);\n__attribute__((constructor)) static void lx_hot_module_ctor(void) {\n    lx_runtime_init();\n    lx_init_globals();\n    lx_gc_tls_init();\n}\n"
                } else {
                    ""
                }
            ),
        ),
        (
            "lx_prog.h".into(),
            guard(
                "LX_PROG_H",
                &format!("#include \"lx_rt.h\"\n\n{}", files.prog_header),
            ),
        ),
    ];
    let (_, sites_table) = extract_sites_table(&files.rt_source);
    for (key, src) in &files.units {
        let mut src = src.clone();
        if key.is_empty() {
            // 站点表落根单元：一个定义、跨单元 extern 引用（头文件已有声明）
            src.push_str("\n");
            src.push_str(&sites_table);
        }
        let fname = format!("{}.c", unit_file_name(key));
        unit_key_by_file.insert(fname.clone(), key.clone());
        writes.push((fname, src));
    }
    for (name, text) in &writes {
        let p = dir.join(name);
        if let Err(e) = std::fs::write(&p, text) {
            note!("error: 写入 `{}` 失败: {e}", p.display());
            return 1;
        }
    }
    if !run {
        println!(
            "{path}: 已切出 {} 个编译单元 → {}",
            files.units.len() + 1,
            dir.display()
        );
    }
    if emit_c {
        return 0;
    }

    // 逐单元编译，再链接。运行库 lx_rt.c 走缓存编译（与单文件路径同一套键），
    // 其余单元走对象缓存（键 = 生成 C + 两个公共头 + cc/flags/target）：
    // 未改动的模块直接复用 `.o`，改 A 模块只重编 A 的单元；链接产物也按对象键
    // 缓存，未改源码时整个构建不再调用 cc。
    let cache = BuildCache::new();
    let mut spec = build_spec_for(Some(path), target, cc_override, sysroot, opt);
    apply_dev_module_flags(&mut spec, dev_module);
    apply_dev_fast_flags(&mut spec, run || dev_module);
    if let Some(hint) = spec.cross_toolchain_hint() {
        note!("{hint}");
    }
    let rt_header_text = std::fs::read_to_string(dir.join("lx_rt.h")).unwrap_or_default();
    let prog_header_text = std::fs::read_to_string(dir.join("lx_prog.h")).unwrap_or_default();
    let unit_extra = [
        "-Wno-unused-function",
        "-Wno-unused-variable",
        "-Wno-unused-const-variable",
    ];
    // 第四批：各单元 `.c` 互相独立，并行 `cc -c` 压低 split 冷编译开销（运行库
    // 与程序单元同时编译）；并发上限走 `default_jobs()`（默认 CPU 核数的 1/3，
    // 最小 1），避免单个大型包一次拉起几十个 clang 把机器打满。结果按 writes
    // 顺序回收，错误输出与顺序仍确定。
    enum SplitJob<'a> {
        Runtime(&'a str),
        Unit {
            src: std::path::PathBuf,
            key: String,
            spec: BuildSpec,
        },
    }
    enum SplitJobErr {
        Runtime(String),
        Unit {
            src: std::path::PathBuf,
            err: BuildStepError,
        },
    }
    let mut jobs: Vec<SplitJob> = Vec::new();
    // 与 jobs 同下标：C 源文本字节数，作为编译耗时的近似权重。
    let mut job_weights: Vec<usize> = Vec::new();
    for (name, _) in &writes {
        if !name.ends_with(".c") {
            continue;
        }
        if name == "lx_rt.c" {
            let weight = std::fs::metadata(dir.join(name))
                .map(|m| m.len() as usize)
                .unwrap_or(0);
            jobs.push(SplitJob::Runtime(name));
            job_weights.push(weight);
            continue;
        }
        let src = dir.join(name);
        let c_text = std::fs::read_to_string(&src).unwrap_or_default();
        let weight = c_text.len();
        let module_key = unit_key_by_file.get(name).map(String::as_str).unwrap_or("");
        let unit_spec = if run || dev_module {
            spec.for_dev_unit(module_key)
        } else {
            spec.clone()
        };
        let key = build_object_key(
            &c_text,
            &[&prog_header_text, &rt_header_text],
            &unit_spec,
            &unit_extra,
        );
        jobs.push(SplitJob::Unit {
            src,
            key,
            spec: unit_spec,
        });
        job_weights.push(weight);
    }
    let extra: &[&str] = &unit_extra;
    // 运行库保持默认 `-O1`：跨程序缓存且是启动/GC 热路径，不跟随开发单元降级。
    let runtime_spec = spec.without_dev_noinline();
    let total_units = jobs.len();
    compile_status::stage(format!("编译 C 单元 0/{total_units}"));
    let done_units = AtomicUsize::new(0);
    // LPT（最长任务优先）调度：先派发大单元，避免它们排在队尾拖长并行收尾；
    // 结果仍按原 jobs 下标回收，链接参数与错误输出顺序保持确定。
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    order.sort_by(|&a, &b| job_weights[b].cmp(&job_weights[a]).then_with(|| a.cmp(&b)));
    let ordered: Vec<(usize, Result<(std::path::PathBuf, String), SplitJobErr>)> =
        parallel_map(order.len(), default_jobs(), |slot| {
            let i = order[slot];
            let result = match &jobs[i] {
                SplitJob::Runtime(name) => {
                    let rt_src = dir.join(*name);
                    match compile_runtime_cached(&rt_src, &rt_header_text, &runtime_spec) {
                        Ok((o, key)) => Ok((o, format!("rt-{key:016x}"))),
                        Err(e) => Err(SplitJobErr::Runtime(e)),
                    }
                }
                SplitJob::Unit {
                    src,
                    key,
                    spec: unit_spec,
                } => {
                    let fallback = src.with_extension("o");
                    match cache.compile_object(key, src, extra, unit_spec, &fallback) {
                        Ok(obj) => Ok((obj, key.clone())),
                        Err(err) => Err(SplitJobErr::Unit {
                            src: src.clone(),
                            err,
                        }),
                    }
                }
            };
            let done = done_units.fetch_add(1, Ordering::Relaxed) + 1;
            compile_status::stage(format!("编译 C 单元 {done}/{total_units}"));
            (i, result)
        });
    let mut result_slots: Vec<Option<Result<(std::path::PathBuf, String), SplitJobErr>>> =
        (0..jobs.len()).map(|_| None).collect();
    for (i, r) in ordered {
        result_slots[i] = Some(r);
    }
    let results: Vec<Result<(std::path::PathBuf, String), SplitJobErr>> = result_slots
        .into_iter()
        .map(|r| r.expect("并行结果缺失"))
        .collect();
    let mut objs: Vec<std::path::PathBuf> = Vec::new();
    let mut obj_keys: Vec<String> = Vec::new();
    for r in results {
        match r {
            Ok((o, key)) => {
                objs.push(o);
                obj_keys.push(key);
            }
            Err(SplitJobErr::Runtime(e)) => {
                note!("error: {e}");
                note!("       中间产物保留在 `{}`", dir.display());
                return 1;
            }
            Err(SplitJobErr::Unit { src, err }) => match err {
                BuildStepError::CompilerFailed(code) => {
                    note!(
                        "error: `{}` 编译 `{}` 失败（退出码 {:?}）",
                        spec.cc,
                        src.display(),
                        code
                    );
                    note!("       中间产物保留在 `{}`", dir.display());
                    return 1;
                }
                BuildStepError::SpawnFailed(e) => {
                    note!("error: 无法执行 `{}`: {e}", spec.cc);
                    return 1;
                }
            },
        }
    }

    let exe_path = if run {
        // 临时可执行文件在本机执行，后缀按宿主判（交叉目标只影响编译参数）。
        run_temp_exe_path(path, &stem)
    } else {
        match &out {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                let mut p = src_path.with_extension("");
                if dev_module {
                    p = p.with_extension(dev_module_ext(&tgt.os));
                } else if tgt.os == "windows" {
                    p = p.with_extension("exe");
                }
                p
            }
        }
    };
    let mut link_spec = build_spec_for(Some(path), target, cc_override, sysroot, opt);
    apply_dev_module_flags(&mut link_spec, dev_module);
    let ffi_keys = ffi_source_keys(&link_spec);
    compile_status::stage("编译 FFI 源码");
    match compile_ffi_sources(&link_spec) {
        Ok(v) => objs.extend(v),
        Err(e) => {
            note!("error: {e}");
            return 1;
        }
    }
    for o in prebuilt_objs {
        if !o.is_file() {
            note!(
                "error[LX0400]: 预编译对象不存在：`{}`（请检查 .lxpkg 缓存或重新 pack）",
                o.display()
            );
            return 1;
        }
        objs.push(o.clone());
        obj_keys.push(prebuilt_object_key(o));
    }
    compile_status::stage("链接可执行文件");
    match link_executable_cached(&cache, &link_spec, &objs, &obj_keys, &ffi_keys, &exe_path) {
        Ok(()) => {}
        Err(BuildStepError::CompilerFailed(code)) => {
            note!("error: 链接失败（退出码 {:?}）", code);
            note!("       中间产物保留在 `{}`", dir.display());
            return 1;
        }
        Err(BuildStepError::SpawnFailed(e)) => {
            note!("error: 无法执行 `{}`: {e}", link_spec.cc);
            return 1;
        }
    }
    if run {
        compile_status::finish_active();
        // 守卫在作用域退出时删临时 exe 与整个临时目录（含切出的 C 单元文件）；
        // panic / 超时返回也覆盖到。显式删一次是幂等的，留着让正常路径立即清理。
        let _guard = run.then(|| TempRunExe(exe_path.clone()));
        let _dir_guard = TempRunDir(dir.clone());
        let root = package_context(path).map(|(r, _)| r);
        let code = run_exe(&exe_path, prog_args, root.as_deref());
        remove_temp_exe(&exe_path);
        let _ = std::fs::remove_dir_all(&dir);
        return code;
    }
    let _ = std::fs::remove_dir_all(&dir);
    if dev_module {
        println!("{path}: 已生成热模块 → {}", exe_path.display());
        return 0;
    }
    println!("{path}: 已生成可执行 → {}", exe_path.display());
    finish_build(bundle_plan, post_build_plan, &exe_path, path)
}

/// 单元键 → 文件名：`""` = 包根，`*inst`/`*entry` 去掉 `*`
fn unit_file_name(key: &str) -> String {
    let base = if key.is_empty() {
        "root"
    } else {
        key.trim_start_matches('*')
    };
    let mut out = String::from("u_");
    for c in base.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    out
}

/// 收集依赖图里所有 `.lxpkg` 预编译对象路径，并校验目标平台与本次构建一致。
fn collect_prebuilt_objects(
    man: &manifest::PackageGraph,
    target: Option<&str>,
) -> Result<Vec<std::path::PathBuf>, String> {
    let want = buildcfg::Target::resolve(target).triple();
    let mut out = Vec::new();
    for p in &man.pkgs {
        let Some(pb) = &p.prebuilt else { continue };
        if pb.target != want {
            return Err(format!(
                "预编译包 `{}` 的目标平台是 `{}`，当前目标为 `{want}`（MVP 暂不支持跨平台预编译包）",
                pb.archive, pb.target
            ));
        }
        for o in &pb.objects {
            out.push(std::path::PathBuf::from(o));
        }
    }
    Ok(out)
}

/// 预编译对象进链接缓存键：按文件字节内容哈希，避免换路径/更新时间造成假失效。
fn prebuilt_object_key(path: &std::path::Path) -> String {
    let mut h = Fnv64::new();
    h.feed_str("lx-prebuilt-obj-v1");
    match std::fs::read(path) {
        Ok(bytes) => h.feed(&bytes),
        Err(_) => h.feed_str(&path.to_string_lossy()),
    }
    format!("lxpkg-{:016x}", h.finish())
}

/// 构建收尾时补跑一次 build 缓存淘汰；放在 `build()` 入口由 RAII 保证所有返回路径都执行。
struct BuildFinishGuard;
impl Drop for BuildFinishGuard {
    fn drop(&mut self) {
        cachegc::prune_after_build();
    }
}

fn build(args: &[String], run: bool, prog_args: &[String]) -> u8 {
    let started = Instant::now();
    let code = build_impl(args, run, prog_args);
    // `lx run` 的 stdout 属于被运行的程序，不能混入耗时行；只有 `lx build` 打印。
    if !run {
        println!("总耗时 {}", fmt_elapsed_short(started.elapsed()));
    }
    code
}

fn build_impl(args: &[String], run: bool, prog_args: &[String]) -> u8 {
    // 先声明收尾守卫、再声明构建租约：Rust 逆序 drop，保证先释放 shared 锁，
    // 再尝试 exclusive 清理。整个 build 期间持 shared 锁，任何进程的 GC 都
    // 无法在对象缓存命中与链接之间删掉正在使用的 `.o`。
    let _finish = BuildFinishGuard;
    let _build_lease = cachegc::lock_shared_build();
    let mut out: Option<String> = None; // -o：可执行文件名/路径
    let mut explicit_out = false; // 是否由 -o/--out 显式指定
    let mut c_out: Option<String> = None; // --c：C 源码输出路径
    let mut emit_c = false; // 只吐 C，不编译
    let mut dev_module = false; // 热模块：链接为共享库并导出 #[export] 符号
    let mut split = false; // C14：每个模块单独出 .o
    let mut no_bundle = false; // --no-bundle：即使 lx.toml 有 [bundle] 也不打包
    let mut no_hooks = false; // --no-hooks：不执行 [hooks] post_build
    let mut locked = false; // C16：只校验 lx.lock，不自动更新
    let mut bin: Option<String> = None; // 选 [[bin]] 里的哪个入口
    let mut target: Option<String> = None; // --target：FFI 目标三元组（优先于 LX_TARGET）
    let mut sysroot: Option<String> = None; // --sysroot：交叉编译 sysroot
    let mut cc_flag: Option<String> = None; // --cc：覆盖 CC 环境变量（交叉编译器前缀）
    let mut define_specs: Vec<String> = Vec::new(); // -D/--define KEY=VALUE
    let mut file: Option<&String> = None;
    // 目录入口解析出的产物名（[[bin]] 的 name）；解析放到参数循环之后，
    // 这样 `--bin` 写在目录后面也能生效。
    let mut auto_out: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--emit-c" | "--emit" => emit_c = true,
            "--split" => split = true,
            "-D" | "--define" => {
                let flag = args[i].clone();
                i += 1;
                match args.get(i) {
                    Some(v) => define_specs.push(v.clone()),
                    None => {
                        note!("error: `{flag}` 需要一个 `KEY=VALUE`");
                        return 2;
                    }
                }
            }
            other if other.starts_with("--define=") => {
                define_specs.push(other["--define=".len()..].to_string());
            }
            other if other.starts_with("-D") && other.len() > 2 => {
                define_specs.push(other[2..].to_string());
            }
            "--dev-module" => dev_module = true,
            "--no-bundle" => no_bundle = true,
            "--no-hooks" => no_hooks = true,
            "--locked" => locked = true,
            "--c" => {
                emit_c = true;
                i += 1;
                match args.get(i) {
                    Some(p) => c_out = Some(p.clone()),
                    None => {
                        note!("error: `--c` 需要一个输出路径");
                        return 2;
                    }
                }
            }
            "-o" | "--out" => {
                i += 1;
                match args.get(i) {
                    Some(p) => {
                        out = Some(p.clone());
                        explicit_out = true;
                    }
                    None => {
                        note!("error: `-o` 需要一个可执行文件名");
                        return 2;
                    }
                }
            }
            "--bin" => {
                i += 1;
                match args.get(i) {
                    Some(p) => bin = Some(p.clone()),
                    None => {
                        note!("error: `--bin` 需要一个 [[bin]] 的名字");
                        return 2;
                    }
                }
            }
            "--target" => {
                i += 1;
                match args.get(i) {
                    Some(p) => target = Some(p.clone()),
                    None => {
                        note!("error: `--target` 需要一个目标（如 macos-aarch64）");
                        return 2;
                    }
                }
            }
            "--sysroot" | "--cc" => {
                let flag = args[i].as_str();
                i += 1;
                match args.get(i) {
                    Some(p) => {
                        if flag == "--sysroot" {
                            sysroot = Some(p.clone());
                        } else {
                            cc_flag = Some(p.clone());
                        }
                    }
                    None => {
                        note!("error: `{flag}` 需要一个值（如 `--sysroot /opt/cross`）");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                note!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => file = Some(&args[i]),
        }
        i += 1;
    }
    // 位置参数给目录时按该目录的 lx.toml 挑 [[bin]]；不给位置时按当前目录挑。
    // 产物名也跟着 [[bin]] 的 name（显式 -o 优先）。
    let path_owned = match file {
        Some(p) if std::path::Path::new(p).is_dir() => {
            let want = bin.take();
            match pick_entry_bin_in(p, want.as_deref()) {
                Ok((entry, name)) => {
                    auto_out = Some(bin_out_path(&entry, &name));
                    entry
                }
                Err(msg) => {
                    note!("error: {msg}");
                    return 2;
                }
            }
        }
        Some(p) => {
            if bin.is_some() {
                note!("error: `--bin` 只能在不给源文件时用；给了文件就以文件为准");
                return 2;
            }
            p.clone()
        }
        None => match pick_entry_bin(bin.as_deref()) {
            Ok((p, name)) => {
                auto_out = Some(bin_out_path(&p, &name));
                p
            }
            Err(msg) => {
                note!("error: {msg}");
                return 2;
            }
        },
    };
    if out.is_none() {
        out = auto_out;
    }
    let path: &String = &path_owned;
    if run && (emit_c || out.is_some()) {
        note!("error: `run` 不接受 `--c`/`--emit-c`/`-o`；要留产物请用 `lx build`");
        return 2;
    }
    if dev_module && run {
        note!("error: `--dev-module` 只能用于 `lx build`（产出共享库，不直接运行）");
        return 2;
    }
    if dev_module && emit_c {
        note!("error: `--dev-module` 不能与 `--emit-c`/`--c` 同时使用");
        return 2;
    }
    if is_markdown(path) {
        note!("error: `build` 不支持 Markdown 文件；`.md` 请用 `lx check` 或 `lx run`");
        return 2;
    }
    if is_test_file(path) {
        note!("error: `{path}` 是测试文件，只能由 `lx test` 运行");
        return 2;
    }

    // `lx run` 在交互式终端下显示实时编译进度行：从读源码到链接完成，
    // 启动应用前由 finish_active() 清掉，避免和程序日志混在一起。
    let _compile_status = run.then(|| compile_status::start(path));

    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            note!("error: 无法读取 `{path}`: {e}");
            return 2;
        }
    };
    let cli_defs = match parse_cli_defines(&define_specs) {
        Ok(v) => v,
        Err(msg) => {
            note!("error: {msg}");
            return 2;
        }
    };
    // 跨文件模块展开（见 `mod module`）：合并源码 + 来源映射
    let mut man = match load_manifest_locked(path, locked) {
        Some(m) => m,
        None => return 2,
    };
    man.apply_global_defines(&cli_defs);
    man.set_target(buildcfg::Target::resolve(target.as_deref()));
    // `lx build` 可通过 lx.toml `[build] opt_level` 固定优化级别；`lx run`/`--dev-module`
    // 属于开发构建，忽略该配置；`LX_OPT_LEVEL` 环境变量始终优先。
    let manifest_opt = package_context(path)
        .and_then(|(root, _)| manifest::load_dir(&root).ok())
        .and_then(|m| m.build_opt_level);
    let opt = build_opt_level(manifest_opt.as_deref(), run || dev_module);
    let bundle_plan = match prepare_bundle_for_build(
        path,
        target.as_deref(),
        no_bundle || run || emit_c || dev_module,
    ) {
        Ok(v) => v,
        Err(msg) => {
            note!("{}", msg.trim_end());
            return 2;
        }
    };
    let post_build_plan =
        match prepare_post_build(path, no_hooks || run || emit_c || dev_module, no_bundle) {
            Ok(v) => v,
            Err(msg) => {
                note!("{}", msg.trim_end());
                return 2;
            }
        };
    // `[bundle]` 包默认把可执行文件也放进 out_dir（如 dist/linc），与 dmg/AppImage 等
    // 安装包同目录；显式 `-o` 仍然优先。`--no-bundle` 只跳过打包，不改产物目录。
    if !explicit_out && !run && !emit_c && !dev_module {
        if let Some(default_out) = bundle_default_output(path, target.as_deref()) {
            if let Some(parent) = std::path::Path::new(&default_out).parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        note!("error: 无法创建输出目录 `{}`: {e}", parent.display());
                        return 2;
                    }
                }
            }
            out = Some(default_out);
        }
    }
    let prebuilt_objs = match collect_prebuilt_objects(&man, target.as_deref()) {
        Ok(v) => v,
        Err(e) => {
            note!("error[LX0401]: {e}");
            return 2;
        }
    };
    // 预编译对象可能引用消费方没有直接使用的 core 符号；有 lxpkg 依赖时保留完整
    // 生成单元（不影响普通无 lxpkg 项目的 DCE 行为）。
    let _prebuilt_dce_guard = (!prebuilt_objs.is_empty()).then(crate::dce::DisableTrimGuard::new);
    // C16：把依赖解析结果落到包根目录的 `lx.lock`（`--locked` 时只校验）
    if let Err(e) = lockfile::sync(path, &man, locked, !run) {
        note!("error[{}]: {}\n  --> {}", e.code, e.msg, e.path);
        return 2;
    }
    // 增量编译：codegen 产物缓存。展开模块时用 RecordingResolver 记录所有读到的
    // 文件（依赖内容进缓存键），命中时跳过 DSL scopes + lex + parse + sema + codegen。
    let rec = RecordingResolver {
        files: RefCell::new(Vec::new()),
    };
    let (src, sm) = match module::expand_file_with(&raw, path, &rec, &man) {
        Ok(v) => v,
        Err(e) => {
            let d = diagnostics::Diag::new(e.code, e.msg, e.span);
            note!("{}", diagnostics::render_terminal(&e.path, &e.src, &d));
            return 1;
        }
    };
    compile_status::stage("解析并检查源码");
    let deps = rec.files.borrow().clone();
    // 增量第四批：多文件项目（根文件 + 至少一个用户模块/依赖，不含内嵌 @core 分片）
    // 的 `build`/`run` 默认自动切分，让模块级 `.o` 复用开箱可用；`--emit-c` 保持
    // 默认单文件输出（要切分仍显式 `--split`），`LX_NO_AUTO_SPLIT=1` 可强制关闭。
    let user_file_count = sm
        .file_paths()
        .iter()
        .filter(|p| !p.starts_with("@core"))
        .count();
    let auto_split = !split && !emit_c && user_file_count > 1 && !cache_env_on("LX_NO_AUTO_SPLIT");
    if auto_split && !run {
        note!("{path}: 多文件项目，自动启用 --split（设 LX_NO_AUTO_SPLIT=1 可关闭）");
    }
    let split = split || auto_split;
    let dsl_cfg = dsl_config_key(&dslcfg::DslScopes::load(&rec, &sm.file_paths()));
    let cg_cache = CodegenCache::new(!cache_env_on("LX_NO_CODEGEN_CACHE"));
    let target_str = target.as_deref().unwrap_or_default();
    let cg_key = cg_cache.key(&src, &deps, &dsl_cfg, opt, split, target_str);
    // 增量第三批：`--split` 也接入 codegen 产物缓存。命中时整份 SplitFiles 已缓存，
    // 直接进入写 C 文件 + 对象/链接缓存阶段，不再重跑 lex/parse/sema/codegen。
    if split {
        if let Some(files) = cg_cache.get_split(&cg_key) {
            cg_cache.report();
            return build_split_files(
                &files,
                path,
                out.clone(),
                emit_c,
                run,
                dev_module,
                prog_args,
                c_out.clone(),
                target.as_deref(),
                cc_flag.as_deref(),
                sysroot.as_deref(),
                opt,
                &prebuilt_objs,
                bundle_plan.as_ref(),
                post_build_plan.as_ref(),
            );
        }
    }
    let c_src_cached = if !split { cg_cache.get(&cg_key) } else { None };
    let c_src = if let Some(cached) = c_src_cached {
        cached
    } else {
        let scopes = dslcfg::DslScopes::load(&rec, &sm.file_paths());
        if scopes.has_errors() {
            for block in render_scopes_diags(&scopes) {
                note!("{}", block.trim_end());
            }
            note!("{} 个错误", scopes.error_count());
            return 1;
        }
        let mut diags = Vec::new();
        let fe_enabled = !cache_env_on("LX_NO_FRONTEND_CACHE");
        let mut pc = pcache::Session::new(&sm, &compiler_fingerprint(), fe_enabled);
        let mut program = if fe_enabled {
            pc.parse(&scopes, man.prefixes.clone(), &mut diags)
        } else {
            let tokens = lexer::lex(&src, &mut diags);
            parser::parse_program_with_scopes_and_prefixes(
                &tokens,
                &mut diags,
                &scopes,
                &sm,
                man.prefixes.clone(),
            )
        };
        pc.report();
        program.pkg_deps = man.root_aliases();
        program.pkg_prefixes = man.prefixes.clone();
        if diagnostics::error_count(&diags) > 0 {
            for d in &diags {
                note_raw!("{}", sm.render_terminal_block(d));
            }
            note!("{} 个错误", diagnostics::error_count(&diags));
            return 1;
        }
        // 构建路径：检查 + 归一命名实参/默认值（设计稿 P1=B），codegen 只看归一后的程序。
        // 前端按顶层模块缓存（增量第十九批）：未改模块跳过 sema 体检查。
        let mut fc = fcache::Session::new(&program, &sm, &compiler_fingerprint(), fe_enabled);
        let (program, sema_diags) = if fe_enabled {
            sema::check_and_lower_cached(&program, &mut fc)
        } else {
            sema::check_and_lower(&program)
        };
        fc.report();
        diags.extend(sema_diags);
        // 丢弃豁免审计（设计稿 §7.3）
        lint::audit_expanded(&mut diags, &sm);
        // §6.7：告警照常打印，但不阻断代码生成
        for d in diags.iter().filter(|d| d.is_warning()) {
            note_raw!("{}", sm.render_terminal_block(d));
        }
        if diagnostics::error_count(&diags) > 0 {
            for d in diags.iter().filter(|d| !d.is_warning()) {
                note_raw!("{}", sm.render_terminal_block(d));
            }
            note!("{} 个错误，未生成代码", diagnostics::error_count(&diags));
            return 1;
        }

        if split {
            compile_status::stage("生成 C 代码");
            let loc = |off: usize| sm.locate(off);
            let (files, split_diags) = codegen::generate_split(&program, None, &loc);
            if !split_diags.is_empty() {
                for d in &split_diags {
                    note_raw!("{}", sm.render_terminal_block(d));
                }
                note!("{} 个代码生成错误，未生成代码", split_diags.len());
                return 1;
            }
            // 写 split 代码生成缓存（哈希 / 压缩 / 索引落盘）与后面的写 C 文件、
            // 并行编译互不依赖，放到后台线程重叠执行；scope 在主流程返回前汇合。
            return std::thread::scope(|s| {
                s.spawn(|| {
                    cg_cache.put_split(&cg_key, &files);
                    cg_cache.report();
                });
                build_split_files(
                    &files,
                    path,
                    out.clone(),
                    emit_c,
                    run,
                    dev_module,
                    prog_args,
                    c_out.clone(),
                    target.as_deref(),
                    cc_flag.as_deref(),
                    sysroot.as_deref(),
                    opt,
                    &prebuilt_objs,
                    bundle_plan.as_ref(),
                    post_build_plan.as_ref(),
                )
            });
        }

        // §9.3：站点表需要把字节偏移还原成 文件:行
        compile_status::stage("生成 C 代码");
        let (c_src, cg_diags) = codegen::generate_located(&program, &|off| sm.locate(off));
        if !cg_diags.is_empty() {
            for d in &cg_diags {
                note_raw!("{}", sm.render_terminal_block(d));
            }
            note!(
                "{} 个代码生成错误（超出 M3.4 覆盖范围，见 README「代码生成覆盖范围」）",
                cg_diags.len()
            );
            return 1;
        }
        if !split {
            cg_cache.put(&cg_key, &c_src);
        }
        c_src
    };

    cg_cache.report();

    // 产物路径
    let src_path = std::path::Path::new(path);
    let stem = src_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out".to_string());
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    // 产物名按目标平台判 .exe（交叉编译 windows 目标时不再按宿主误判）。
    let tgt = buildcfg::Target::resolve(target.as_deref());

    // 只生成 C：--emit-c / --c（剥掉切分标记，产物与旧版逐字节一致）
    if emit_c {
        let text = c_src.replace("\n/*@runtime-end*/\n", "");
        let c_path = c_out
            .clone()
            .unwrap_or_else(|| src_path.with_extension("c").to_string_lossy().to_string());
        if let Err(e) = std::fs::write(&c_path, &text) {
            note!("error: 写入 `{c_path}` 失败: {e}");
            return 1;
        }
        println!("{path}: 已生成 C99 → {c_path}");
        return 0;
    }

    let exe_path = if run {
        // Windows 下 CreateProcess 拒绝执行无扩展名的文件；临时可执行在本机执行，
        // 后缀按宿主判（交叉目标只影响编译参数）。
        run_temp_exe_path(path, &stem)
    } else {
        match &out {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                let mut p = src_path.with_extension("");
                if dev_module {
                    p = p.with_extension(dev_module_ext(&tgt.os));
                } else if tgt.os == "windows" {
                    p = p.with_extension("exe");
                }
                p
            }
        }
    };

    let mut spec = build_spec_for(
        Some(path),
        target.as_deref(),
        cc_flag.as_deref(),
        sysroot.as_deref(),
        opt,
    );
    apply_dev_module_flags(&mut spec, dev_module);
    apply_dev_fast_flags(&mut spec, run || dev_module);
    if let Some(hint) = spec.cross_toolchain_hint() {
        note!("{hint}");
    }
    compile_status::stage("编译 FFI 源码");
    let ffi_objs = match compile_ffi_sources(&spec) {
        Ok(v) => v,
        Err(e) => {
            note!("error: {e}");
            return 1;
        }
    };

    // 编译成可执行：中间产物放临时目录，源码树里不留垃圾。
    // 运行库（GC/字符串/panic，几千行）按内容+cc+flags 缓存成 .o，只编一次；
    // 程序对象也走对象缓存（键 = 生成 C + 头文件 + cc/flags/target），未改源码
    // 时不再重编；链接产物再按对象键缓存，未改时整条 cc 链都不跑。生成器按
    // /*@runtime-end*/ 标记切分，运行库经 csplit::externalize_runtime 拆成
    // 「头文件原型 + .c 定义」，程序 TU include 头文件即可（切分模式的同一套拆分，保证符号可见）。
    let build_cache = BuildCache::new();
    let dir = std::env::temp_dir().join(format!("lx-build-{stem}-{}", std::process::id()));
    note_temp_path(&dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        note!("error: 无法创建临时目录 `{}`: {e}", dir.display());
        return 1;
    }
    let marker = "/*@runtime-end*/";
    let rt_c = dir.join("lx_rt.c");
    let rt_h = dir.join("lx_rt.h");
    let prog_c = dir.join("lx_prog.c");
    let split_at = c_src.find(marker);
    let rt_part = split_at.map(|i| &c_src[..i]);
    let mut rt_header_text = String::new();
    let prog_src;
    if let Some(at) = split_at {
        let split = crate::csplit::externalize_runtime(rt_part.unwrap());
        let mut guard_body = String::from("#ifndef LX_RT_H\n#define LX_RT_H\n\n");
        guard_body.push_str(&split.header);
        guard_body.push_str("\n#endif\n");
        if let Err(e) = std::fs::write(&rt_h, &guard_body) {
            note!("error: 写入 `{}` 失败: {e}", rt_h.display());
            return 1;
        }
        rt_header_text = guard_body;
        // 站点表是程序相关数据：从运行库搬进程序 TU，运行库文本跨程序稳定，
        // 缓存才能命中（否则每个程序都要重编几千行运行库）。
        let (rt_body, sites) = extract_sites_table(&split.body);
        let mut rt_src = String::from("#include \"lx_rt.h\"\n\n");
        rt_src.push_str(&rt_body);
        if let Err(e) = std::fs::write(&rt_c, rt_src) {
            note!("error: 写入 `{}` 失败: {e}", rt_c.display());
            return 1;
        }
        let mut ps = String::from("#include \"lx_rt.h\"\n\n");
        ps.push_str(&c_src[at + marker.len()..]);
        ps.push_str("\n");
        ps.push_str(&sites);
        if dev_module {
            ps.push_str(DEV_MODULE_CTOR_C);
        }
        if let Err(e) = std::fs::write(&prog_c, &ps) {
            note!("error: 写入 `{}` 失败: {e}", prog_c.display());
            return 1;
        }
        prog_src = ps;
    } else {
        // 兜底：没有切分标记（理论不达）就按旧口径整文件编译
        let mut whole = c_src.clone();
        if dev_module {
            whole.push_str(DEV_MODULE_CTOR_C);
        }
        if let Err(e) = std::fs::write(&prog_c, &whole) {
            note!("error: 写入 `{}` 失败: {e}", prog_c.display());
            return 1;
        }
        prog_src = whole;
    }

    let mut objs: Vec<std::path::PathBuf> = Vec::new();
    let mut obj_keys: Vec<String> = Vec::new();
    if rt_part.is_some() {
        compile_status::stage("编译运行库");
        let runtime_spec = spec.without_dev_noinline();
        match compile_runtime_cached(&rt_c, &rt_header_text, &runtime_spec) {
            Ok((o, key)) => {
                objs.push(o);
                obj_keys.push(format!("rt-{key:016x}"));
            }
            Err(e) => {
                note!("error: {e}");
                note!("       中间产物保留在 `{}`", dir.display());
                return 1;
            }
        }
    }
    let headers: Vec<&str> = if rt_part.is_some() {
        vec![rt_header_text.as_str()]
    } else {
        Vec::new()
    };
    let prog_key = build_object_key(&prog_src, &headers, &spec, &[]);
    let prog_obj = dir.join("lx_prog.o");
    compile_status::stage("编译程序 C 代码");
    let prog_obj = match build_cache.compile_object(&prog_key, &prog_c, &[], &spec, &prog_obj) {
        Ok(o) => o,
        Err(BuildStepError::CompilerFailed(code)) => {
            note!("error: `{cc}` 编译失败（退出码 {:?}）", code);
            note!("       中间 C 源码保留在 `{}`，可手动检查", dir.display());
            return 1;
        }
        Err(BuildStepError::SpawnFailed(e)) => {
            note!("error: 无法执行 `{cc}`: {e}");
            return 1;
        }
    };
    objs.push(prog_obj);
    obj_keys.push(prog_key);
    objs.extend(ffi_objs);
    for o in &prebuilt_objs {
        if !o.is_file() {
            note!(
                "error[LX0400]: 预编译对象不存在：`{}`（请检查 .lxpkg 缓存或重新 pack）",
                o.display()
            );
            return 1;
        }
        objs.push(o.clone());
        obj_keys.push(prebuilt_object_key(o));
    }
    let ffi_keys = ffi_source_keys(&spec);

    compile_status::stage("链接可执行文件");
    match link_executable_cached(&build_cache, &spec, &objs, &obj_keys, &ffi_keys, &exe_path) {
        Ok(()) => {}
        Err(BuildStepError::CompilerFailed(code)) => {
            note!("error: 链接失败（退出码 {:?}）", code);
            note!("       中间产物保留在 `{}`", dir.display());
            return 1;
        }
        Err(BuildStepError::SpawnFailed(e)) => {
            note!("error: 无法执行 `{cc}`: {e}");
            return 1;
        }
    }

    if run {
        // 运行 → 清理临时产物 → 透传退出码（被信号杀掉给 128 + 信号）
        compile_status::finish_active();
        let _guard = TempRunExe(exe_path.clone());
        let root = package_context(path).map(|(r, _)| r);
        let code = run_exe(&exe_path, prog_args, root.as_deref());
        remove_temp_exe(&exe_path);
        let _ = std::fs::remove_dir_all(&dir);
        code
    } else {
        let _ = std::fs::remove_dir_all(&dir);
        if dev_module {
            println!("{path}: 已生成热模块 → {}", exe_path.display());
            return 0;
        }
        println!("{path}: 已生成可执行文件 → {}", exe_path.display());
        finish_build(
            bundle_plan.as_ref(),
            post_build_plan.as_ref(),
            &exe_path,
            path,
        )
    }
}

/// `run`：支持多个文件；`.md` 走文档代码块分支，`.lx` 走单文件编译运行
fn run_cmd(args: &[String]) -> u8 {
    sweep_stale_temp_exes();
    let mut files: Vec<String> = Vec::new();
    let mut split = false;
    let mut bin: Option<String> = None;
    let mut target: Option<String> = None; // --target：转发给 build（run 也构建）
    let mut sysroot: Option<String> = None; // --sysroot
    let mut cc: Option<String> = None; // --cc
    let mut define_specs: Vec<String> = Vec::new(); // -D/--define KEY=VALUE
    // `--` 之后的一切都属于被运行的程序（原样透传，含 `-` 开头的），
    // 之前的部分才是 `run` 自己的源文件与选项——`lx run x.lx a b` 里 a/b
    // 会被当成第二个源文件，所以程序参数必须写在 `--` 后面。
    let mut prog_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--" => {
                prog_args.extend(args[i + 1..].iter().cloned());
                break;
            }
            "--split" => split = true,
            "-D" | "--define" => {
                let flag = args[i].clone();
                i += 1;
                match args.get(i) {
                    Some(v) => define_specs.push(v.clone()),
                    None => {
                        eprintln!("error: `{flag}` 需要一个 `KEY=VALUE`");
                        return 2;
                    }
                }
            }
            other if other.starts_with("--define=") => {
                define_specs.push(other["--define=".len()..].to_string());
            }
            other if other.starts_with("-D") && other.len() > 2 => {
                define_specs.push(other[2..].to_string());
            }
            "--target" | "--sysroot" | "--cc" => {
                let flag = args[i].as_str();
                i += 1;
                match args.get(i) {
                    Some(p) => {
                        if flag == "--target" {
                            target = Some(p.clone());
                        } else if flag == "--sysroot" {
                            sysroot = Some(p.clone());
                        } else {
                            cc = Some(p.clone());
                        }
                    }
                    None => {
                        eprintln!("error: `{flag}` 需要一个值");
                        return 2;
                    }
                }
            }
            "--bin" => {
                i += 1;
                match args.get(i) {
                    Some(p) => bin = Some(p.clone()),
                    None => {
                        eprintln!("error: `--bin` 需要一个 [[bin]] 的名字");
                        return 2;
                    }
                }
            }
            "--locked" => {
                eprintln!("error: `run` 不接受 `--locked`；要校验锁文件请用 `lx build --locked`");
                return 2;
            }
            "--emit-c" | "--emit" | "--c" | "-o" | "--out" => {
                eprintln!("error: `run` 不接受 `--c`/`--emit-c`/`-o`；要留产物请用 `lx build`");
                return 2;
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            // 已经给了源文件之后又冒出个既不是 `.lx`/`.md`、也不存在的裸参数：
            // 十有八九是想给程序传参却漏了 `--`，直接点出来，别让人去找「读取失败」
            other
                if !files.is_empty()
                    && !is_markdown(other)
                    && !other.ends_with(".lx")
                    && !std::path::Path::new(other).exists() =>
            {
                eprintln!(
                    "error: `{other}` 既不是源文件也不是选项——要传给程序的参数请写在 `--` 之后（如 `lx run x.lx -- {other}`）"
                );
                return 2;
            }
            _ => files.push(args[i].clone()),
        }
        i += 1;
    }
    // 目录入口按该目录的 lx.toml 挑 [[bin]]，再走下面按文件运行的统一路径。
    // 放到参数循环之后解析，`lx run dir --bin x` 这种选项后置的写法才生效。
    if !files.is_empty() {
        let mut resolved = Vec::with_capacity(files.len());
        for p in &files {
            if std::path::Path::new(p).is_dir() {
                let want = bin.take();
                match pick_entry_bin_in(p, want.as_deref()) {
                    Ok((entry, _)) => resolved.push(entry),
                    Err(msg) => {
                        eprintln!("error: {msg}");
                        return 2;
                    }
                }
            } else {
                resolved.push(p.clone());
            }
        }
        files = resolved;
    }
    if files.is_empty() {
        match pick_entry_bin(bin.as_deref()) {
            Ok((p, _)) => files.push(p),
            Err(msg) => {
                eprintln!("error: {msg}");
                return 2;
            }
        }
    } else if bin.is_some() {
        eprintln!("error: `--bin` 只能在不给源文件时用；给了文件就以文件为准");
        return 2;
    }

    if !prog_args.is_empty() && files.iter().any(|p| is_markdown(p)) {
        eprintln!("error: `lx run` 对 Markdown 代码块不接受程序参数（`--` 之后的内容）");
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
        } else if split {
            let mut bargs: Vec<String> = vec![path.clone(), "--split".to_string()];
            forward_build_flags(&mut bargs, &target, &sysroot, &cc);
            for d in &define_specs {
                bargs.push("--define".to_string());
                bargs.push(d.clone());
            }
            rc = rc.max(build(&bargs, true, &prog_args));
        } else {
            let mut bargs: Vec<String> = vec![path.clone()];
            forward_build_flags(&mut bargs, &target, &sysroot, &cc);
            for d in &define_specs {
                bargs.push("--define".to_string());
                bargs.push(d.clone());
            }
            rc = rc.max(build(&bargs, true, &prog_args));
        }
    }
    rc
}

/// `lx test` 并行度上限：`-j 9999` 在核数少的机器上只会把进程表打爆。
const MAX_JOBS: usize = 32;

/// 默认并行度：CPU 核数的 1/3（最小 1）。
///
/// 每个 `lx` 进程内部还会再起 `cc`/clang，而 `cargo test` 这类外层调度默认也会
/// 按核数并行启动多个 `lx`；如果默认并行度再取满核数，子进程数会按「外层并发 ×
/// 内层并发 × clang 自身子进程」叠乘，很容易把进程表和负载打爆。留 1/3 给全局
/// 并发预算，`-j N` 或 `LX_JOBS=N` 仍可显式覆盖。
fn default_jobs_for_cores(cores: usize) -> usize {
    (cores / 3).max(1)
}

fn default_jobs() -> usize {
    if let Ok(s) = std::env::var("LX_JOBS") {
        if let Ok(n) = s.parse::<usize>() {
            return n.clamp(1, MAX_JOBS);
        }
    }
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    default_jobs_for_cores(cores)
}

/// 优化级别白名单到 `cc` 参数。只接受 `0/1/2/3/s`，乱填一律回退 `-O1`——
/// 它进 `cc` 命令行，不能让任意字符串注入。
fn opt_flag(level: &str) -> &'static str {
    match level {
        "0" => "-O0",
        "2" => "-O2",
        "3" => "-O3",
        "s" => "-Os",
        _ => "-O1",
    }
}

/// C 编译的优化级别。默认 `-O1`（与历史行为一致）；测试等场景可用
/// `LX_OPT_LEVEL=0` 换编译速度（本机实测单个 ~7000 行 C：O1 124ms / O0 85ms）。
fn cc_opt_level() -> &'static str {
    std::env::var("LX_OPT_LEVEL")
        .map(|v| opt_flag(v.as_str()))
        .unwrap_or("-O1")
}

/// 解析 `lx build` 的生成 C 优化级别（纯函数，便于单测）：
/// `LX_OPT_LEVEL` 环境变量优先；非开发构建（`lx build`）再读 `lx.toml [build] opt_level`；
/// 都没有时回退 `-O1`。`lx run` / `--dev-module` 属于开发构建，忽略 `[build] opt_level`。
fn resolve_build_opt_level(
    env_value: Option<&str>,
    manifest_value: Option<&str>,
    dev_build: bool,
) -> &'static str {
    if let Some(v) = env_value {
        return opt_flag(v);
    }
    if !dev_build {
        if let Some(v) = manifest_value {
            return opt_flag(v.trim());
        }
    }
    "-O1"
}

/// `lx build` 实际使用的优化级别，读取环境变量与入口包清单。
fn build_opt_level(manifest_value: Option<&str>, dev_build: bool) -> &'static str {
    let env_value = std::env::var("LX_OPT_LEVEL").ok();
    resolve_build_opt_level(env_value.as_deref(), manifest_value, dev_build)
}

/// 链接期 section 死段裁剪是否启用：`LX_NO_SECTION_GC` 设真值（非空且不是 0/false/no）时关闭。
/// 关闭只影响 cflags/ldflags 及其缓存键，不改变生成 C 文本。
fn section_gc_enabled() -> bool {
    match std::env::var("LX_NO_SECTION_GC") {
        Ok(v) => matches!(v.trim(), "" | "0" | "false" | "FALSE" | "no"),
        Err(_) => true,
    }
}

/// 当前构建参数（阶段 0）：默认 cflags/ldflags（含 opt 级别与 section GC）由
/// [`BuildSpec::default_for_with_section_gc`] 构造，target 走 --target/LX_TARGET/宿主，
/// 供阶段 1 接 extern 时按 [[ffi]] 配置注入 sources/ldflags。
fn current_build_spec(cli_target: Option<&str>) -> BuildSpec {
    BuildSpec::default_for_with_section_gc(
        cc_opt_level(),
        Target::resolve(cli_target),
        section_gc_enabled(),
    )
}

/// `lx test` 生成测试驱动 / 文档示例程序时的优化级别：显式设置了 `LX_OPT_LEVEL`
/// 就照它走；没设置时用 `-O0`——测试驱动和文档块只编译一次、跑几毫秒，开优化
/// 纯属替 cc 加负担（冷缓存下来回差好几秒）。
fn resolve_test_opt_level(env_value: Option<&str>) -> &'static str {
    match env_value {
        Some(v) => opt_flag(v),
        None => "-O0",
    }
}

fn test_opt_level() -> &'static str {
    let env_value = std::env::var("LX_OPT_LEVEL").ok();
    resolve_test_opt_level(env_value.as_deref())
}

fn test_build_spec() -> BuildSpec {
    BuildSpec::default_for_with_section_gc(
        test_opt_level(),
        Target::resolve(None),
        section_gc_enabled(),
    )
}

/// 把 `run` 侧解析出的构建 flag 追加到传给 `build` 的参数列表。
fn forward_build_flags(
    args: &mut Vec<String>,
    target: &Option<String>,
    sysroot: &Option<String>,
    cc: &Option<String>,
) {
    if let Some(t) = target {
        args.push("--target".to_string());
        args.push(t.clone());
    }
    if let Some(s) = sysroot {
        args.push("--sysroot".to_string());
        args.push(s.clone());
    }
    if let Some(c) = cc {
        args.push("--cc".to_string());
        args.push(c.clone());
    }
}

/// `lx target`：查看生效的 FFI 目标与构建参数（交叉编译前先确认配置）。
/// 接受 --target / --cc / --sysroot，与 build/run 同一套优先级（flag > CC > 默认）。
fn target_cmd(args: &[String]) -> u8 {
    let mut target: Option<String> = None;
    let mut cc: Option<String> = None;
    let mut sysroot: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--target" | "--cc" | "--sysroot" => {
                let flag = args[i].as_str();
                i += 1;
                match args.get(i) {
                    Some(p) => {
                        if flag == "--target" {
                            target = Some(p.clone());
                        } else if flag == "--sysroot" {
                            sysroot = Some(p.clone());
                        } else {
                            cc = Some(p.clone());
                        }
                    }
                    None => {
                        eprintln!("error: `{flag}` 需要一个值");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => {}
        }
        i += 1;
    }
    let t = buildcfg::Target::resolve(target.as_deref());
    let eff_cc = cc
        .or_else(|| std::env::var("CC").ok())
        .unwrap_or_else(|| "cc".to_string());
    println!("os: {}", t.os);
    println!("arch: {}", t.arch);
    println!("triple: {}", t.triple());
    println!("cc: {}", eff_cc);
    match &sysroot {
        Some(s) => println!("sysroot: {s}"),
        None => println!("sysroot: (none)"),
    }
    0
}

/// 热模块（`lx build --dev-module`）的共享库扩展名。
fn dev_module_ext(os: &str) -> &'static str {
    match os {
        "macos" => "dylib",
        "windows" => "dll",
        _ => "so",
    }
}

/// 给热模块追加共享库编译/链接参数：隐藏所有默认符号（只留 `#[export]` 的
/// default visibility 包装），并按目标平台改为动态库链接。
/// 热模块（共享库）自动初始化 C 片段：dlopen 不执行 `main`，而 lx 全局变量、
/// GC 主线程槽和运行库初始化原本在 `main` 入口完成；没有构造器时导出函数一访问
/// 全局就会 panic。该构造器只在 `--dev-module` 注入，普通可执行不受影响。
const DEV_MODULE_CTOR_C: &str = r#"
#if (defined(__GNUC__) || defined(__clang__)) && !defined(_WIN32)
__attribute__((constructor)) static void lx_hot_module_ctor(void) {
    lx_runtime_init();
    lx_init_globals();
    lx_gc_tls_init();
}
#endif
"#;

/// 开发构建（`lx run` / `lx dev`）的 C 编译提速开关：包在 `lx.toml` 写了
/// `[dev] opt_o0`（如 linc）时，默认 `-O1` 上追加 `-fno-inline-functions`；
/// 未声明 `[dev]` 的普通包保持 `build`/`run` 同 flags，避免破坏两者的对象缓存复用；
/// 显式 `LX_OPT_LEVEL=0/2/3/s` 时也尊重用户选择、不覆盖。
fn apply_dev_fast_flags(spec: &mut BuildSpec, dev: bool) {
    if !dev || spec.dev_o0_modules.is_empty() {
        return;
    }
    if matches!(
        std::env::var("LX_OPT_LEVEL").as_deref(),
        Ok("0") | Ok("2") | Ok("3") | Ok("s")
    ) {
        return;
    }
    spec.apply_dev_fast_flags();
}

fn apply_dev_module_flags(spec: &mut BuildSpec, dev_module: bool) {
    if !dev_module {
        return;
    }
    spec.cflags.push("-fvisibility=hidden".to_string());
    spec.ffi_cflags.push("-fvisibility=hidden".to_string());
    match spec.target.os.as_str() {
        "macos" => spec.ldflags.push("-dynamiclib".to_string()),
        "windows" => spec.ldflags.push("-shared".to_string()),
        _ => spec.ldflags.push("-shared".to_string()),
    }
}

/// FFI 阶段 1：把入口文件所在包 `lx.toml` 的 `[[ffi]]` 配置（外部 C 源与
/// per-target flags）合并进构建参数；没有清单时等价于 [`current_build_spec`]。
fn build_spec_for(
    entry: Option<&str>,
    cli_target: Option<&str>,
    cc_override: Option<&str>,
    sysroot: Option<&str>,
    opt: &str,
) -> BuildSpec {
    let mut spec = BuildSpec::default_for_with_section_gc(
        opt,
        Target::resolve(cli_target),
        section_gc_enabled(),
    );
    if let Some(cc) = cc_override {
        spec = spec.with_cc(cc.to_string());
    }
    if sysroot.is_some() {
        spec = spec.with_sysroot(sysroot.map(|s| s.to_string()));
    }
    if let Some(entry) = entry {
        let dir = paths::parent(entry);
        // 递归收集入口包及其依赖的 `[[ffi]]`：像 lxpf/lxui 这类库包
        // 自己声明的 C 适配层，使用时不需要每个下游应用重复抄写 source/ldflags。
        // 依赖既可能是本地路径，也可能是 git/lxpkg（独立仓库的包），统一经
        // `resolve_dep_dir` 解析到本地目录再收集。
        // 先收集再合并；按 canonical path 去重，兼容应用显式重复声明同一 C 源
        // （例如 Linc 既依赖 lxpf 又自己写了 `../lxpf/ffi/platform.c`）。
        let mut visited = std::collections::BTreeSet::new();
        let mut entries = Vec::new();
        let mut dev_o0 = Vec::new();
        collect_package_ffi(&dir, &mut visited, &mut entries, &mut dev_o0);
        for e in &entries {
            spec.merge_entry(e);
        }
        spec.dev_o0_modules = dev_o0;
        let mut seen_src = std::collections::BTreeSet::new();
        spec.sources.retain(|src| {
            let key = std::fs::canonicalize(src)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| src.clone());
            seen_src.insert(key)
        });
    }
    spec
}

/// 递归收集包目录及其依赖（路径 / git / lxpkg）的 `[[ffi]]` 条目（防依赖环）。
fn collect_package_ffi(
    dir: &str,
    visited: &mut std::collections::BTreeSet<String>,
    out: &mut Vec<crate::buildcfg::FfiEntry>,
    dev_o0: &mut Vec<String>,
) {
    let key = std::fs::canonicalize(dir)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| dir.to_string());
    if !visited.insert(key) {
        return;
    }
    let Ok(m) = manifest::load_dir(dir) else {
        return;
    };
    out.extend(m.ffi.iter().cloned());
    for pat in m.dev_opt_o0 {
        if !dev_o0.contains(&pat) {
            dev_o0.push(pat);
        }
    }
    for dep in m.deps.values() {
        let dep_dir = match dep.path() {
            Some(p) => Some(p.to_string()),
            None => manifest::resolve_dep_dir(dir, dep).ok(),
        };
        if let Some(p) = dep_dir {
            collect_package_ffi(&p, visited, out, dev_o0);
        }
    }
}

/// 编译 `[[ffi]] source` 列出的外部 C 源为 `.o`（带 stage 0 缓存：
/// 键 = 源 mtime + cc + flags + target，flag 或源码变了键就变）。
fn compile_ffi_sources(spec: &BuildSpec) -> Result<Vec<std::path::PathBuf>, String> {
    let mut objs = Vec::new();
    for src in &spec.sources {
        let spath = std::path::Path::new(src);
        if !spath.exists() {
            return Err(format!("`[[ffi]] source` 指定的 C 源文件不存在：`{src}`"));
        }
        let key = spec.cache_key(spath);
        let cached = std::env::temp_dir().join(format!("lx-ffi-{key:016x}.o"));
        if !cached.exists() {
            let tmp =
                std::env::temp_dir().join(format!("lx-ffi-{key:016x}-{}.o", std::process::id()));
            let st = std::process::Command::new(&spec.cc)
                .args(&spec.ffi_cflags)
                .arg("-c")
                .arg(spath)
                .arg("-o")
                .arg(&tmp)
                .status();
            match st {
                Ok(s) if s.success() => {
                    let _ = std::fs::rename(&tmp, &cached);
                }
                Ok(s) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!(
                        "`cc` 编译外部 C 源 `{src}` 失败（退出码 {:?}）",
                        s.code()
                    ));
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("无法执行 `{}` 编译 `{src}`：{e}", spec.cc));
                }
            }
        }
        objs.push(cached);
    }
    Ok(objs)
}

/// 运行库缓存默认目录：`<cache_root>/rt/v1`（`LX_RT_CACHE_DIR` 可覆盖），
/// 不再放系统临时目录等操作系统清理，并纳入统一缓存根与独立容量上限。
pub(crate) fn rt_cache_default_dir() -> PathBuf {
    cachepaths::dir("LX_RT_CACHE_DIR", "rt/v1")
}

/// 运行库对象缓存默认字节上限（32 MiB）。内容寻址去重后通常只有几 MiB。
const DEFAULT_RT_CACHE_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// 按键找运行库对象：先读 `rt-<key>.ref` 里记录的内容哈希，再取 `blob-<hash>.o`。
fn rt_cache_lookup(root: &std::path::Path, key: u64) -> Option<PathBuf> {
    let ref_path = root.join(format!("rt-{key:016x}.ref"));
    let hash = std::fs::read_to_string(&ref_path).ok()?;
    let hash = hash.trim();
    if !cachecodec::is_hex_hash(hash) {
        return None;
    }
    let blob = root.join(format!("blob-{hash}.o"));
    blob.is_file().then_some(blob)
}

/// 把编好的临时 `.o` 按内容哈希去重落盘，并写 `rt-<key>.ref` 指向该内容。
/// 不同键（例如不同 worktree/CC 字符串）只要对象字节相同就共用一个 blob。
fn rt_cache_install(root: &std::path::Path, key: u64, tmp: &std::path::Path) -> Option<PathBuf> {
    let data = std::fs::read(tmp).ok()?;
    let hash = cachecodec::content_hash_bytes(&data);
    let blob = root.join(format!("blob-{hash}.o"));
    if !blob.is_file() {
        if std::fs::rename(tmp, &blob).is_err() {
            // 并发撞键/权限失败：别的进程已落盘就直接用它；否则回退用临时文件
            if !blob.is_file() {
                return None;
            }
            let _ = std::fs::remove_file(tmp);
        }
    } else {
        let _ = std::fs::remove_file(tmp);
    }
    let ref_dst = root.join(format!("rt-{key:016x}.ref"));
    let ref_tmp = root.join(format!("rt-{key:016x}.{}.ref.tmp", std::process::id()));
    if std::fs::write(&ref_tmp, &hash).is_err() {
        let _ = std::fs::remove_file(&ref_tmp);
        return Some(blob);
    }
    if std::fs::rename(&ref_tmp, &ref_dst).is_err() {
        // Windows 上目标已存在时 rename 可能失败：删掉再试一次
        let _ = std::fs::remove_file(&ref_dst);
        if std::fs::rename(&ref_tmp, &ref_dst).is_err() {
            let _ = std::fs::remove_file(&ref_tmp);
        }
    }
    Some(blob)
}

/// 按引用保护 + 容量上限清理运行库对象缓存：删孤立 blob/失效 ref，
/// 超限时按最旧优先删（blob 连同指向它的 ref），返回（删除文件数，释放字节）。
fn prune_rt_cache_to(
    root: &std::path::Path,
    max_bytes: u64,
    min_orphan_age: Duration,
) -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return (0, 0);
    };
    let mut blobs: HashMap<String, (SystemTime, u64, PathBuf)> = HashMap::new();
    let mut refs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".tmp") {
            continue;
        }
        if let Some(hash) = name
            .strip_prefix("blob-")
            .and_then(|s| s.strip_suffix(".o"))
        {
            if !cachecodec::is_hex_hash(hash) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            blobs.insert(
                hash.to_string(),
                (
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    meta.len(),
                    entry.path(),
                ),
            );
        } else if name.starts_with("rt-") && name.ends_with(".ref") {
            refs.push((name, entry.path()));
        }
    }
    let mut removed = 0usize;
    let mut freed = 0u64;
    let mut referenced: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for (name, path) in refs {
        let key_ok = name.len() == 3 + 16 + 4
            && name[3..19]
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
        let hash = std::fs::read_to_string(&path).unwrap_or_default();
        let hash = hash.trim().to_string();
        if key_ok && cachecodec::is_hex_hash(&hash) && blobs.contains_key(&hash) {
            referenced.entry(hash).or_default().push(path);
        } else if std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    let now = SystemTime::now();
    let mut total = 0u64;
    let mut live: Vec<(SystemTime, String, u64, PathBuf)> = Vec::new();
    for (hash, (mtime, len, path)) in blobs {
        let ref_count = referenced.get(&hash).map(|v| v.len()).unwrap_or(0);
        if ref_count == 0 {
            let age = now.duration_since(mtime).unwrap_or_default();
            if age >= min_orphan_age {
                if std::fs::remove_file(&path).is_ok() {
                    removed += 1;
                    freed += len;
                }
                continue;
            }
        }
        total += len;
        live.push((mtime, hash, len, path));
    }
    if total > max_bytes {
        live.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, hash, len, path) in live {
            if total <= max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                removed += 1;
                freed += len;
            }
            if let Some(rs) = referenced.remove(&hash) {
                for r in rs {
                    if std::fs::remove_file(&r).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
    }
    (removed, freed)
}

fn maybe_prune_rt_cache(root: &std::path::Path) {
    const INTERVAL: Duration = Duration::from_secs(30);
    static LAST: std::sync::Mutex<Option<SystemTime>> = std::sync::Mutex::new(None);
    let now = SystemTime::now();
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last
            && now.duration_since(t).unwrap_or_default() < INTERVAL
        {
            return;
        }
        *last = Some(now);
    }
    let max_bytes = std::env::var("LX_RT_CACHE_MAX_BYTES")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(DEFAULT_RT_CACHE_MAX_BYTES);
    // 刚写入还没写 ref 的 blob 在 60 秒内不当作孤立项删除，避免和并发安装撞车。
    prune_rt_cache_to(root, max_bytes, Duration::from_secs(60));
}

/// 运行库缓存编译：GC/字符串/panic 这几千行 C 每次构建都重编是 `cargo test`
/// 的主要开销（实测 O0 下单文件 ~7000 行也要 85ms，几十套件串行就是秒级）。
/// 运行库内容只随「用到的运行时特性」变化（GC 开不开、有没有 executor…），
/// 与用户代码无关，所以按 (运行库全文, cc, flags, target) 做键缓存 `.o`：
/// 命中直接复用，未命中编一次再原子 rename 进缓存目录。并发进程撞同一个键
/// 时各编各的临时文件、只 rename 一次，失败的一方回退现编，不互相污染。
/// 产物按内容哈希去重（`blob-<sha>.o` + `rt-<key>.ref`），不同键同内容只存一份；
/// 目录默认 `<cache_root>/rt/v1`，可用 `LX_RT_CACHE_DIR` 覆盖。
fn runtime_cache_key(src: &str, header: &str, spec: &BuildSpec) -> u64 {
    let mut key = std::collections::hash_map::DefaultHasher::new();
    key.write(src.as_bytes());
    // 运行库 TU 通过 `lx_rt.h` 拿到编译期配置（GC 阈值/新生代等），头变了对象必须重编。
    key.write(header.as_bytes());
    key.write(spec.cc.as_bytes());
    for f in &spec.cflags {
        key.write(f.as_bytes());
    }
    key.write(spec.target.os.as_bytes());
    key.write(spec.target.arch.as_bytes());
    key.finish()
}

fn compile_runtime_cached(
    rt_c: &std::path::Path,
    header: &str,
    spec: &BuildSpec,
) -> Result<(std::path::PathBuf, u64), String> {
    let src = std::fs::read_to_string(rt_c)
        .map_err(|e| format!("读取运行库 `{}` 失败：{e}", rt_c.display()))?;
    let root = rt_cache_default_dir();
    let _ = std::fs::create_dir_all(&root);
    let key = runtime_cache_key(&src, header, spec);
    if let Some(blob) = rt_cache_lookup(&root, key) {
        return Ok((blob, key));
    }
    let tmp = root.join(format!("rt-{key:016x}-{}.o.tmp", std::process::id()));
    let st = std::process::Command::new(&spec.cc)
        .args(&spec.cflags)
        .arg("-c")
        .arg("-Wno-unused-function")
        .arg("-Wno-unused-variable")
        .arg("-Wno-unused-const-variable")
        .arg(rt_c)
        .arg("-o")
        .arg(&tmp)
        .status();
    let ok = match st {
        Ok(s) if s.success() => true,
        Ok(s) => {
            crate::compile_status::note(format_args!(
                "error: `{}` 编译运行库失败（退出码 {:?}）",
                spec.cc,
                s.code()
            ));
            false
        }
        Err(e) => {
            crate::compile_status::note(format_args!(
                "error: 无法执行 `{}` 编译运行库：{e}",
                spec.cc
            ));
            false
        }
    };
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        // 编译失败也要有明确退出码（旧路径直接 return 1，这里用 Err 传递）
        return Err(format!("`{}` 编译运行库失败", spec.cc));
    }
    let out = match rt_cache_install(&root, key, &tmp) {
        Some(blob) => blob,
        None => {
            // rename 失败（并发撞键/权限）不致命：临时文件还在就用它
            if tmp.exists() {
                return Ok((tmp, key));
            }
            return Err(format!("缓存运行库失败：`{}`", tmp.display()));
        }
    };
    maybe_prune_rt_cache(&root);
    Ok((out, key))
}

/// 从运行库正文里搬出「站点表」（`lx_sites[]`，§9.3）：它是程序相关数据，
/// 留在运行库里会让运行库文本随每个程序变化，缓存永远 miss。搬进程序 TU 后
/// 运行库只剩 GC 开关/阈值等少数变量，跨程序高度稳定。头文件里的
/// `extern` 声明与 `LX_SITE_COUNT`（sizeof 口径）不变，链接照旧。
/// 返回 `(去掉站点表的运行库正文, 站点表定义文本)`。
fn extract_sites_table(body: &str) -> (String, String) {
    let lines: Vec<&str> = body.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim_start();
        if t.starts_with("const lx_site lx_sites[]") || t.starts_with("lx_site lx_sites[]") {
            // 花括号平衡吃掉整个表（含收尾 `};`）
            let mut depth = 0i32;
            let mut end = i;
            for (j, l) in lines.iter().enumerate().skip(i) {
                for ch in l.chars() {
                    if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                if depth == 0 && l.trim_end().ends_with(';') {
                    end = j;
                    break;
                }
            }
            // 紧跟数组的 `const uint32_t lx_site_count = N;` 一起搬走：
            // 计数与站点表同属程序数据，留在运行库会让 `lx_rt.c` 每次变。
            let mut count_line: Option<usize> = None;
            for (j, l) in lines.iter().enumerate().skip(end + 1) {
                if l.trim().is_empty() {
                    continue;
                }
                if l.trim_start().starts_with("const uint32_t lx_site_count") {
                    count_line = Some(j);
                }
                break;
            }
            let skip_end = count_line.unwrap_or(end);
            let mut out = String::new();
            for l in &lines[..i] {
                out.push_str(l);
                out.push('\n');
            }
            for l in &lines[skip_end + 1..] {
                out.push_str(l);
                out.push('\n');
            }
            let mut def = String::new();
            for l in &lines[i..=end] {
                def.push_str(l);
                def.push('\n');
            }
            if let Some(cj) = count_line {
                def.push_str(lines[cj]);
                def.push('\n');
            }
            return (out, def);
        }
    }
    (body.to_string(), String::new())
}

/// 按 `jobs` 个 worker 跑完 `f(0..n)`，结果按索引顺序返回。
///
/// 自己写而不是引 rayon：这里只要「按下标取任务、结果放回原位」这一件事，
/// `thread::scope` 能直接借 `f` 与调用方的数据，省掉 Arc 与克隆。
fn parallel_map<T, F>(n: usize, jobs: usize, f: F) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync,
{
    if n == 0 {
        return Vec::new();
    }
    let jobs = jobs.clamp(1, n);
    if jobs == 1 {
        return (0..n).map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut slots: Vec<Option<T>> = (0..n).map(|_| None).collect();
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(jobs);
        for _ in 0..jobs {
            handles.push(s.spawn(|| {
                // 每个 worker 先攒本地结果，最后一次性回填——共享状态只在取下标时碰一次
                let mut local: Vec<(usize, T)> = Vec::new();
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    local.push((i, f(i)));
                }
                local
            }));
        }
        for h in handles {
            for (i, v) in h.join().expect("lx test 并行 worker panic") {
                slots[i] = Some(v);
            }
        }
    });
    slots
        .into_iter()
        .map(|x| x.expect("并行结果缺失"))
        .collect()
}

/// 与 `parallel_map` 同语义（结果按输入下标回填），但每完成一个任务就立刻在主线程
/// 回调 `on_event(Some((i, &v)))`，等待间隙每 100ms 回调一次 `on_event(None)` 用来刷新
/// 计时页脚。只有主线程碰回调，所以打印不会和 worker 抢 stdout。
fn parallel_map_live<T, F, C>(n: usize, jobs: usize, f: F, mut on_event: C) -> Vec<T>
where
    T: Send,
    F: Fn(usize) -> T + Sync,
    C: FnMut(Option<(usize, &T)>),
{
    if n == 0 {
        return Vec::new();
    }
    let jobs = jobs.clamp(1, n);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<(usize, T)>();
    let mut slots: Vec<Option<T>> = (0..n).map(|_| None).collect();
    std::thread::scope(|s| {
        let f_ref = &f;
        let next_ref = &next;
        for _ in 0..jobs {
            let tx = tx.clone();
            s.spawn(move || {
                loop {
                    let i = next_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let v = f_ref(i);
                    if tx.send((i, v)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok((i, v)) => {
                    on_event(Some((i, &v)));
                    slots[i] = Some(v);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => on_event(None),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    slots
        .into_iter()
        .map(|x| x.expect("并行结果缺失"))
        .collect()
}

fn fmt_elapsed_short(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.2}s", d.as_secs_f64())
    }
}

fn fmt_duration_secs(d: Duration) -> String {
    format!("{:.2}s", d.as_secs_f64())
}

/// `lx test` 在交互终端里走实时进度报告（vitest 风格）；管道/CI/`--list`/Windows
/// 继续走原来的顺序重放输出，保证脚本与回归测试看到的 stdout/stderr 逐字节稳定。
#[cfg(windows)]
fn live_test_enabled(_list: bool) -> bool {
    false
}

#[cfg(not(windows))]
fn live_test_enabled(list: bool) -> bool {
    if cfg!(test) || list {
        return false;
    }
    if std::env::var_os("LX_TEST_LIVE")
        .as_deref()
        .and_then(|v| v.to_str())
        == Some("0")
    {
        return false;
    }
    let term_ok = std::env::var_os("TERM")
        .as_deref()
        .and_then(|t| t.to_str())
        .is_none_or(|t| t != "dumb");
    use std::io::IsTerminal;
    std::io::stdout().is_terminal() && term_ok
}

#[derive(Clone, Copy)]
enum LivePhase {
    Preparing,
    Running,
}

/// `lx test` 的实时报告器：顶部滚动逐条测试结果，底部用 ANSI 光标控制原地刷新
/// 「Test Files / Tests / Duration」三行汇总；结束后把最终汇总留在屏幕上。
struct LiveReporter {
    out: Box<dyn Write>,
    err: Box<dyn Write>,
    started: Instant,
    color: bool,
    footer_lines: usize,
    phase: LivePhase,
    prep_done: usize,
    prep_total: usize,
    /// 以 `Prepared` 的下标为键；`Quiet`/`Failed` 文件没有任务，对应 0。
    file_paths: Vec<String>,
    file_tasks: Vec<usize>,
    file_done: Vec<usize>,
    file_failed: Vec<bool>,
    file_start: Vec<Option<Duration>>,
    file_end: Vec<Option<Duration>>,
    file_total: usize,
    files_passed: usize,
    files_failed: usize,
    files_failed_prep: usize,
    total_tests: usize,
    total_ignored: usize,
    passed: usize,
    failed: usize,
}

impl LiveReporter {
    fn new(
        out: Box<dyn Write>,
        err: Box<dyn Write>,
        color: bool,
        started: Instant,
        prep_total: usize,
    ) -> Self {
        LiveReporter {
            out,
            err,
            started,
            color,
            footer_lines: 0,
            phase: LivePhase::Preparing,
            prep_done: 0,
            prep_total,
            file_paths: Vec::new(),
            file_tasks: Vec::new(),
            file_done: Vec::new(),
            file_failed: Vec::new(),
            file_start: Vec::new(),
            file_end: Vec::new(),
            file_total: 0,
            files_passed: 0,
            files_failed: 0,
            files_failed_prep: 0,
            total_tests: 0,
            total_ignored: 0,
            passed: 0,
            failed: 0,
        }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    fn counts_text(&self, passed: usize, failed: usize, ignored: usize, total: usize) -> String {
        let mut parts = Vec::new();
        if failed > 0 {
            parts.push(self.paint("31", &format!("{failed} failed")));
        }
        // 有失败且无人通过时不再凑一个 `0 passed`；空跑时保留 `0 passed` 让进度可见。
        if passed > 0 || (failed == 0 && ignored == 0) {
            parts.push(self.paint("32", &format!("{passed} passed")));
        }
        if ignored > 0 {
            parts.push(self.paint("33", &format!("{ignored} ignored")));
        }
        format!("{} ({total})", parts.join(" | "))
    }

    fn footer_text(&self) -> Vec<String> {
        let elapsed = fmt_duration_secs(self.started.elapsed());
        match self.phase {
            LivePhase::Preparing => vec![
                format!(
                    " Test Files  {}/{} prepared",
                    self.prep_done, self.prep_total
                ),
                format!("   Duration  {elapsed}"),
            ],
            LivePhase::Running => vec![
                format!(
                    " Test Files  {}",
                    self.counts_text(self.files_passed, self.files_failed, 0, self.file_total)
                ),
                format!(
                    "      Tests  {}",
                    self.counts_text(
                        self.passed,
                        self.failed,
                        self.total_ignored,
                        self.total_tests
                    )
                ),
                format!("   Duration  {elapsed}"),
            ],
        }
    }

    fn clear_footer(&mut self) {
        if self.footer_lines == 0 {
            return;
        }
        let mut s = String::new();
        if self.footer_lines > 1 {
            s.push_str(&format!("\x1b[{}A", self.footer_lines - 1));
        }
        s.push_str("\r\x1b[J");
        let _ = self.out.write_all(s.as_bytes());
        let _ = self.out.flush();
        self.footer_lines = 0;
    }

    fn draw_footer(&mut self) {
        self.clear_footer();
        let lines = self.footer_text();
        let mut s = String::new();
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str("\x1b[2K");
            s.push_str(line);
        }
        let _ = self.out.write_all(s.as_bytes());
        let _ = self.out.flush();
        self.footer_lines = lines.len();
    }

    fn tick(&mut self) {
        self.draw_footer();
    }

    fn log_out_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.clear_footer();
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
        self.draw_footer();
    }

    fn log_err_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.clear_footer();
        let _ = self.err.write_all(text.as_bytes());
        let _ = self.err.flush();
        self.draw_footer();
    }

    fn log_lines(&mut self, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        self.clear_footer();
        let mut s = String::new();
        for line in lines {
            s.push_str(line);
            s.push('\n');
        }
        let _ = self.out.write_all(s.as_bytes());
        let _ = self.out.flush();
        self.draw_footer();
    }

    fn on_prepared(&mut self, p: &Prepared) {
        self.prep_done += 1;
        match p {
            Prepared::Failed { stdout, stderr, .. } => {
                self.files_failed_prep += 1;
                self.log_out_text(stdout);
                self.log_err_text(stderr);
            }
            Prepared::Quiet { stdout, stderr, .. } => {
                self.log_out_text(stdout);
                self.log_err_text(stderr);
            }
            Prepared::Ready { stderr, .. } => {
                self.log_err_text(stderr);
            }
        }
        self.draw_footer();
    }

    fn begin_run(&mut self, prepared: &[Prepared], total_ignored: usize) {
        let n = prepared.len();
        self.file_paths = vec![String::new(); n];
        self.file_tasks = vec![0; n];
        self.file_done = vec![0; n];
        self.file_failed = vec![false; n];
        self.file_start = vec![None; n];
        self.file_end = vec![None; n];
        let mut task_total = 0usize;
        let mut ready_files = 0usize;
        let mut ignored_only_files = 0usize;
        for (i, p) in prepared.iter().enumerate() {
            match p {
                Prepared::Ready {
                    path, tests, docs, ..
                } => {
                    let count = tests.len() + docs.len();
                    self.file_paths[i] = path.clone();
                    self.file_tasks[i] = count;
                    task_total += count;
                    if count > 0 {
                        ready_files += 1;
                    }
                }
                Prepared::Quiet { ignored, .. } if *ignored > 0 => {
                    ignored_only_files += 1;
                }
                _ => {}
            }
        }
        self.total_ignored = total_ignored;
        self.total_tests = task_total + total_ignored;
        self.file_total = ready_files + ignored_only_files + self.files_failed_prep;
        self.files_passed = ignored_only_files;
        self.files_failed = self.files_failed_prep;
        self.phase = LivePhase::Running;
        self.draw_footer();
    }

    fn on_task(&mut self, file: usize, tr: &TimedOut) {
        let res = &tr.res;
        let ok = res.ok;
        if ok {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
        let mut lines: Vec<String> = Vec::new();
        let first = res.lines.first().map(String::as_str).unwrap_or("");
        let dur = fmt_elapsed_short(tr.dur);
        let path = &self.file_paths[file];
        if ok {
            let marker = self.paint("32", "✓");
            let text = if path.is_empty() {
                format!("{marker} {first} ({dur})")
            } else {
                format!("{marker} {path} › {first} ({dur})")
            };
            lines.push(text);
        } else {
            let text = if path.is_empty() {
                format!("× {first} ({dur})")
            } else {
                format!("× {path} › {first} ({dur})")
            };
            lines.push(self.paint("31", &text));
            for l in res.lines.iter().skip(1) {
                lines.push(l.clone());
            }
        }

        self.file_done[file] += 1;
        if !ok {
            self.file_failed[file] = true;
        }
        match self.file_start[file] {
            Some(s) if s <= tr.start_off => {}
            _ => self.file_start[file] = Some(tr.start_off),
        }
        match self.file_end[file] {
            Some(e) if e >= tr.end_off => {}
            _ => self.file_end[file] = Some(tr.end_off),
        }
        if self.file_tasks[file] > 0 && self.file_done[file] == self.file_tasks[file] {
            let bad = self.file_failed[file];
            if bad {
                self.files_failed += 1;
            } else {
                self.files_passed += 1;
            }
            let count = self.file_tasks[file];
            let unit = if count == 1 { "test" } else { "tests" };
            let fdur = match (self.file_start[file], self.file_end[file]) {
                (Some(s), Some(e)) => fmt_elapsed_short(e.saturating_sub(s)),
                _ => "0ms".to_string(),
            };
            let line = if bad {
                self.paint(
                    "31",
                    &format!("× {} ({count} {unit}) {fdur}", self.file_paths[file]),
                )
            } else {
                format!(
                    "{} {} ({count} {unit}) {fdur}",
                    self.paint("32", "✓"),
                    self.file_paths[file]
                )
            };
            lines.push(line);
        }
        self.log_lines(&lines);
    }

    fn finish(&mut self, elapsed: Duration, show_summary: bool) {
        self.clear_footer();
        if !show_summary {
            return;
        }
        let files = self.counts_text(self.files_passed, self.files_failed, 0, self.file_total);
        let tests = self.counts_text(
            self.passed,
            self.failed,
            self.total_ignored,
            self.total_tests,
        );
        // 总结上方留一个空行，和逐文件结果隔开（与 vitest 的观感一致）。
        let text = format!(
            "\n Test Files  {files}\n      Tests  {tests}\n   Duration  {}\n",
            fmt_duration_secs(elapsed)
        );
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }
}

/// 阶段 B 的单测结果 + 计时信息（实时报告用）。
struct TimedOut {
    res: TestResult,
    dur: Duration,
    start_off: Duration,
    end_off: Duration,
}

fn test_cmd_live(
    files: &[String],
    filter: Option<&str>,
    ignored_only: bool,
    jobs: usize,
    update: bool,
    defs: &[(String, manifest::ConstValue)],
) -> u8 {
    let started = Instant::now();
    let color = diagnostics::ansi_allowed(std::io::stdout().is_terminal());
    let mut reporter = LiveReporter::new(
        Box::new(std::io::stdout()),
        Box::new(std::io::stderr()),
        color,
        started,
        files.len(),
    );
    reporter.draw_footer();

    let prepared: Vec<Prepared> = parallel_map_live(
        files.len(),
        jobs,
        |i| prepare_file(&files[i], filter, false, ignored_only, i, defs),
        |ev| match ev {
            Some((_i, p)) => reporter.on_prepared(p),
            None => reporter.tick(),
        },
    );

    let mut tasks: Vec<Task> = Vec::new();
    let mut total_ignored = 0usize;
    for (fi, p) in prepared.iter().enumerate() {
        match p {
            Prepared::Ready {
                tests,
                docs,
                ignored,
                ..
            } => {
                total_ignored += *ignored;
                tasks.extend((0..tests.len()).map(|ti| Task::Unit { file: fi, test: ti }));
                tasks.extend((0..docs.len()).map(|di| Task::Doc { file: fi, doc: di }));
            }
            Prepared::Quiet { ignored, .. } => {
                total_ignored += *ignored;
            }
            Prepared::Failed { .. } => {}
        }
    }
    reporter.begin_run(&prepared, total_ignored);

    let suite_start = Instant::now();
    let timed: Vec<TimedOut> = parallel_map_live(
        tasks.len(),
        jobs,
        |k| {
            let start_off = suite_start.elapsed();
            let t0 = Instant::now();
            let res = match &tasks[k] {
                Task::Unit { file, test } => match &prepared[*file] {
                    Prepared::Ready {
                        path,
                        exe: Some(exe),
                        tests,
                        snaps,
                        ..
                    } => run_one_test(exe, &tests[*test], snaps, path, update),
                    _ => unreachable!("Unit 任务只从有测试驱动的文件里生成"),
                },
                Task::Doc { file, doc } => match &prepared[*file] {
                    Prepared::Ready {
                        path, docs, dsl, ..
                    } => run_doc_test(&docs[*doc], path, k, dsl),
                    _ => unreachable!("Doc 任务只从 Ready 的文件里生成"),
                },
            };
            let dur = t0.elapsed();
            TimedOut {
                res,
                dur,
                start_off,
                end_off: start_off + dur,
            }
        },
        |ev| match ev {
            Some((k, tr)) => {
                let file = match &tasks[k] {
                    Task::Unit { file, .. } | Task::Doc { file, .. } => *file,
                };
                reporter.on_task(file, tr);
            }
            None => reporter.tick(),
        },
    );

    // 收尾：清理临时产物 + `--update` 写快照（与原顺序路径一致）。
    let mut rc = 0u8;
    let mut k = 0usize;
    for p in &prepared {
        match p {
            Prepared::Failed {
                rc: frc, cleanup, ..
            } => {
                rc = rc.max(*frc);
                for f in cleanup {
                    remove_temp_artifact(f);
                }
            }
            Prepared::Quiet { .. } => {}
            Prepared::Ready {
                tests,
                docs,
                snap_path,
                cleanup,
                ..
            } => {
                let mut snap_entries: Vec<(String, String)> = Vec::new();
                for t in tests {
                    let tr = &timed[k];
                    k += 1;
                    if let Some(out) = &tr.res.snapshot_out {
                        snap_entries.push((t.name.clone(), out.clone()));
                    }
                }
                for _ in docs {
                    k += 1;
                }
                for f in cleanup {
                    remove_temp_artifact(f);
                }
                if !snap_entries.is_empty() {
                    match write_snapshots(snap_path, &snap_entries) {
                        Ok(n) => {
                            let line = format!("已更新 {n} 个快照（{snap_path}）");
                            reporter.log_lines(&[line]);
                        }
                        Err(e) => {
                            let msg = format!("error: 写入快照文件 `{snap_path}` 失败: {e}\n");
                            reporter.log_err_text(&msg);
                            rc = rc.max(1);
                        }
                    }
                }
            }
        }
    }

    if reporter.failed > 0 {
        rc = rc.max(1);
    }
    let ran = reporter.passed + reporter.failed;
    let show_summary = reporter.files_failed_prep > 0 || ran > 0 || reporter.total_ignored > 0;
    let elapsed = started.elapsed();
    reporter.finish(elapsed, show_summary);
    if !show_summary && rc == 0 && !ignored_only {
        println!("没有找到任何 `#[test]` 函数");
    }
    rc
}

/// 目录展开成要跑的测试文件（不递归：模块文件由入口自己带进来）。
///
/// 普通目录 = 里面所有 `*.lx`；包目录（有 `lx.toml`）= `lib.lx` / `main.lx` 加
/// `*_test.lx`、`*_wbtest.lx`——`util.lx` 这类只是模块，不该单独当入口再编一遍。
fn expand_test_dir(dir: &str) -> Result<Vec<String>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("error: 无法读取目录 `{dir}`: {e}"))?;
    let is_pkg = std::path::Path::new(&crate::paths::join(dir, "lx.toml")).exists();
    let mut found: Vec<String> = Vec::new();
    for e in rd.flatten() {
        let pb = e.path();
        if !pb.is_file() || pb.extension().and_then(|x| x.to_str()) != Some("lx") {
            continue;
        }
        let p = pb.to_string_lossy().to_string();
        if is_pkg && !is_pkg_entry(&p) {
            continue;
        }
        found.push(p);
    }
    found.sort();
    Ok(found)
}

/// 包目录里哪些文件算测试入口：包根（`lib.lx`/`main.lx`）与两类测试文件。
fn is_pkg_entry(path: &str) -> bool {
    matches!(file_name(path), "lib.lx" | "main.lx") || is_test_file(path)
}

/// `test`：收集 `#[test]` 函数 → 编出测试驱动 → 每个测试各起一个进程。
///
/// 一测一进程的理由见 [`run_one_test`]；这里只负责把「文件 × 测试」摊成任务池，
/// 按 `-j` 并发跑，最后按原顺序打印。
fn test_cmd(args: &[String]) -> u8 {
    let mut filter: Option<String> = None;
    let mut list = false;
    let mut update = false;
    let mut ignored_only = false;
    let mut jobs: Option<usize> = None;
    let mut define_specs: Vec<String> = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-D" | "--define" => {
                let flag = args[i].clone();
                i += 1;
                match args.get(i) {
                    Some(v) => define_specs.push(v.clone()),
                    None => {
                        eprintln!("error: `{flag}` 需要一个 `KEY=VALUE`");
                        return 2;
                    }
                }
            }
            other if other.starts_with("--define=") => {
                define_specs.push(other["--define=".len()..].to_string());
            }
            other if other.starts_with("-D") && other.len() > 2 => {
                define_specs.push(other[2..].to_string());
            }
            "--filter" => {
                i += 1;
                match args.get(i) {
                    Some(p) => filter = Some(p.clone()),
                    None => {
                        eprintln!("error: `--filter` 需要一个子串");
                        return 2;
                    }
                }
            }
            // 并行度：`-j 4` / `-j4` / `--jobs 4` / `--jobs=4`
            "-j" | "--jobs" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) if n >= 1 => jobs = Some(n),
                    _ => {
                        eprintln!("error: `-j` 需要一个正整数（如 `-j 4`）");
                        return 2;
                    }
                }
            }
            "--list" => list = true,
            // `--ignored` 只跑 `#[ignore]` 的测试（对齐 cargo：默认跳过，显式才跑）
            "--ignored" => ignored_only = true,
            // `--update` 生成/刷新 `#[snapshot]` 测试的快照文件
            "--update" => update = true,
            other if other.starts_with("-j") || other.starts_with("--jobs=") => {
                let v = other
                    .strip_prefix("--jobs=")
                    .or_else(|| other.strip_prefix("-j"))
                    .unwrap_or("");
                match v.parse::<usize>() {
                    Ok(n) if n >= 1 => jobs = Some(n),
                    _ => {
                        eprintln!("error: `-j` 需要一个正整数（如 `-j 4`）");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => paths.push(args[i].clone()),
        }
        i += 1;
    }
    if paths.is_empty() {
        eprintln!("error: `test` 需要一个源文件或目录");
        return 2;
    }
    let cli_defs = match parse_cli_defines(&define_specs) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("error: {msg}");
            return 2;
        }
    };

    // 目录展开成其中的测试文件（不递归：`mod` 引到的文件由入口自己带进来）
    let mut files: Vec<String> = Vec::new();
    for p in &paths {
        let path = std::path::Path::new(p);
        if path.is_dir() {
            match expand_test_dir(p) {
                Ok(v) => files.extend(v),
                Err(msg) => {
                    eprintln!("{msg}");
                    return 2;
                }
            }
        } else {
            files.push(p.clone());
        }
    }

    // 并行度：默认 CPU 核数的 1/3（最小 1）；`--update` 是写操作，默认串行（只在显式 `-j` 时才并行）。
    let jobs = jobs
        .unwrap_or_else(|| if update { 1 } else { default_jobs() })
        .clamp(1, MAX_JOBS);

    // 交互终端走 vitest 风格的实时进度 + 汇总；管道/CI/--list 保持原来的顺序重放。
    if live_test_enabled(list) {
        return test_cmd_live(
            &files,
            filter.as_deref(),
            ignored_only,
            jobs,
            update,
            &cli_defs,
        );
    }

    // 阶段 A：每个文件各自「展开 → 检查 → 生成测试驱动 → `cc` 编译」。
    // 一文件一次 `cc`，编译是这一段的主要开销，所以并行从这里开始。
    let prepared: Vec<Prepared> = parallel_map(files.len(), jobs, |i| {
        prepare_file(
            &files[i],
            filter.as_deref(),
            list,
            ignored_only,
            i,
            &cli_defs,
        )
    });

    // 阶段 B：把各文件的测试打平成任务池（仍是一测一进程），共用同一个并行度。
    // 打平而不是「文件内串行」，是为了让某个测试特别多的文件不至于拖成长尾。
    // 文档示例各自要编译一次，同样进任务池，并行度才有意义。
    let mut tasks: Vec<Task> = Vec::new();
    for (fi, p) in prepared.iter().enumerate() {
        if let Prepared::Ready { tests, docs, .. } = p {
            tasks.extend((0..tests.len()).map(|ti| Task::Unit { file: fi, test: ti }));
            tasks.extend((0..docs.len()).map(|di| Task::Doc { file: fi, doc: di }));
        }
    }
    let results: Vec<TestResult> = parallel_map(tasks.len(), jobs, |k| match &tasks[k] {
        Task::Unit { file, test } => match &prepared[*file] {
            Prepared::Ready {
                path,
                exe: Some(exe),
                tests,
                snaps,
                ..
            } => run_one_test(exe, &tests[*test], snaps, path, update),
            _ => unreachable!("Unit 任务只从有测试驱动的文件里生成"),
        },
        Task::Doc { file, doc } => match &prepared[*file] {
            Prepared::Ready {
                path, docs, dsl, ..
            } => run_doc_test(&docs[*doc], path, k, dsl),
            _ => unreachable!("Doc 任务只从 Ready 的文件里生成"),
        },
    });

    // 阶段 C：按「文件顺序 + 测试声明顺序」重放输出——并行只影响快慢，不影响看到的东西。
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut ignored = 0usize;
    let mut rc = 0u8;
    let mut k = 0usize;
    for p in &prepared {
        match p {
            Prepared::Failed {
                stdout,
                stderr,
                rc: frc,
                cleanup,
            } => {
                print!("{stdout}");
                eprint!("{stderr}");
                rc = rc.max(*frc);
                for f in cleanup {
                    remove_temp_artifact(f);
                }
            }
            Prepared::Quiet {
                stdout,
                stderr,
                ignored: n,
            } => {
                print!("{stdout}");
                eprint!("{stderr}");
                ignored += n;
            }
            Prepared::Ready {
                path,
                tests,
                docs,
                snap_path,
                cleanup,
                stderr,
                ignored: n,
                ..
            } => {
                eprint!("{stderr}");
                ignored += n;
                match (tests.len(), docs.len()) {
                    (0, d) => println!("running {d} 个文档示例（{path}）"),
                    (t, 0) => println!("running {t} 个测试（{path}）"),
                    (t, d) => println!("running {t} 个测试 + {d} 个文档示例（{path}）"),
                }
                let mut snap_entries: Vec<(String, String)> = Vec::new();
                for t in tests {
                    let r = &results[k];
                    k += 1;
                    for line in &r.lines {
                        println!("{line}");
                    }
                    if r.ok {
                        passed += 1;
                    } else {
                        failed += 1;
                    }
                    if let Some(out) = &r.snapshot_out {
                        snap_entries.push((t.name.clone(), out.clone()));
                    }
                }
                for _ in docs {
                    let r = &results[k];
                    k += 1;
                    for line in &r.lines {
                        println!("{line}");
                    }
                    if r.ok {
                        passed += 1;
                    } else {
                        failed += 1;
                    }
                }
                for f in cleanup {
                    remove_temp_artifact(f);
                }
                // `--update` 模式：把通过用例的 stdout 写回快照文件（失败的不写）。
                if !snap_entries.is_empty() {
                    match write_snapshots(snap_path, &snap_entries) {
                        Ok(n) => println!("已更新 {n} 个快照（{snap_path}）"),
                        Err(e) => {
                            eprintln!("error: 写入快照文件 `{snap_path}` 失败: {e}");
                            rc = rc.max(1);
                        }
                    }
                }
            }
        }
    }
    if !list {
        // `N ignored` 只在真有跳过时出现，没用 ignore 时的输出与之前逐字一致。
        let ig = if ignored > 0 {
            format!("; {ignored} ignored")
        } else {
            String::new()
        };
        // 一个测试都没有、也没有被跳过的才提示；准备阶段就失败的文件已经报过错了，
        // 别再补一句误导的话（`0 passed; 0 failed` 配 FAILED 会让人以为某个测试挂了）。
        if passed + failed == 0 && ignored == 0 {
            // `--ignored` 下每个文件已经说过「没有标 #[ignore] 的测试」，别再补一句。
            if rc == 0 && !ignored_only {
                println!("没有找到任何 `#[test]` 函数");
            }
        } else if failed == 0 {
            println!("\ntest result: ok. {passed} passed; 0 failed{ig}");
        } else {
            println!("\ntest result: FAILED. {passed} passed; {failed} failed{ig}");
        }
    }
    if failed > 0 {
        rc = rc.max(1);
    }
    rc
}

/// `test` 阶段 A 的产物：一个文件准备到什么程度。
///
/// 拆成三个阶段是为了让两个慢环节都能并行——「一文件一次 `cc`」在准备阶段打平，
/// 「一测一进程」在执行阶段打平；打印阶段再按原顺序重放，并行不改变看到的东西。
enum Prepared {
    /// 编译好了：`exe` 可以按测试名逐个起进程。
    Ready {
        path: String,
        /// `#[test]` 驱动的可执行文件；文件里只有文档示例时是 `None`。
        exe: Option<std::path::PathBuf>,
        tests: Vec<TestInfo>,
        /// `///` 注释里的 ```lx 块，`#[test]` 之外单独起进程跑。
        docs: Vec<docmd::DocBlock>,
        /// 该文件作用域的 `lx.dsl.toml` 配置（文档示例块共用）。
        dsl: dslcfg::DslConfig,
        snaps: std::collections::HashMap<String, String>,
        snap_path: String,
        /// sema 警告。并行下不能直接 `eprintln!`（会和别的文件交错），
        /// 攒着留到打印阶段按文件顺序重放。
        stderr: String,
        /// 该文件的临时产物（C 源与可执行文件），打印阶段收尾时删。
        cleanup: Vec<std::path::PathBuf>,
        /// 匹配了 filter 但被 ignore 策略跳过的测试数（汇总里报 `N ignored`）。
        ignored: usize,
    },
    /// 没什么要跑的：`--list` 的清单、没有 `#[test]`、`--filter` 全滤掉。
    Quiet {
        stdout: String,
        stderr: String,
        ignored: usize,
    },
    /// 准备失败：诊断文本与退出码按文件顺序重放。
    Failed {
        stdout: String,
        stderr: String,
        rc: u8,
        cleanup: Vec<std::path::PathBuf>,
    },
}

/// 阶段 B 的一个任务：一个 `#[test]` 函数，或一个文档示例。
///
/// 两者都是一测一进程，只是后面的活儿不同——`#[test]` 走共享的测试驱动，
/// 文档示例各自编译成独立程序。
enum Task {
    Unit { file: usize, test: usize },
    Doc { file: usize, doc: usize },
}

/// 阶段 A：读文件 → 展开 `mod` → 词法/语法/sema → 生成测试驱动 → `cc` 编译。
///
/// `idx` 只用来拼临时文件名：并行下同一进程会同时处理多个文件，两个不同目录里
/// 同名的 `a.lx` 若共用一个临时名，就会互相覆盖对方正在编译的产物。
fn prepare_file(
    path: &str,
    filter: Option<&str>,
    list: bool,
    ignored_only: bool,
    idx: usize,
    defs: &[(String, manifest::ConstValue)],
) -> Prepared {
    // 失败出口就这一个，顺手把「stdout 空、诊断进 stderr」的口径固定下来。
    let failed = |stderr: String, rc: u8| Prepared::Failed {
        stdout: String::new(),
        stderr,
        rc,
        cleanup: Vec::new(),
    };
    let quiet = |stdout: String, stderr: String, ignored: usize| Prepared::Quiet {
        stdout,
        stderr,
        ignored,
    };
    if is_markdown(path) {
        return failed(format!("error: `test` 不支持 Markdown 文件（{path}）\n"), 2);
    }
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return failed(format!("error: 无法读取 `{path}`: {e}\n"), 2),
    };
    // 白盒测试：`X_wbtest.lx` 自己不是入口，它的内容要拼进同目录 `X.lx` 的模块体
    // （这样才能看见 `X` 的私有项）。入口换成一行注释，内容作为注入段交给 module。
    let mut extras: Vec<module::ExtraPart> = Vec::new();
    let raw = match whitebox_module(path) {
        None => raw,
        Some(module_name) => {
            let lib = sibling_file(path, &format!("{module_name}.lx"));
            if !crate::paths::is_file(&lib) {
                return failed(
                    format!(
                        "error: 白盒测试 `{path}` 缺少同目录的 `{module_name}.lx`\n       \
                         白盒用例会被拼进 `mod {module_name}`；没有这个模块就无处可拼\n"
                    ),
                    2,
                );
            }
            extras.push(module::ExtraPart {
                module: module_name.clone(),
                path: path.to_string(),
                src: raw,
            });
            format!(
                "// 白盒测试入口：`{}` 的内容拼进 `mod {module_name}`\n",
                file_name(path)
            )
        }
    };
    // 清单错误也是诊断，走缓冲：`load_manifest` 直接 `eprintln!`，并行下会串行打断
    let mut man = match manifest::load_graph(path) {
        Ok(m) => m,
        Err(e) => {
            return failed(
                format!("error[{}]: {}\n  --> {}\n", e.code, e.msg, e.path),
                2,
            );
        }
    };
    man.apply_global_defines(defs);
    let (src, sm) =
        match module::expand_file_with_extra(&raw, path, &module::FsResolver, &man, &extras) {
            Ok(v) => v,
            Err(e) => {
                let d = diagnostics::Diag::new(e.code, e.msg, e.span);
                return failed(
                    format!("{}\n", diagnostics::render_terminal(&e.path, &e.src, &d)),
                    1,
                );
            }
        };
    let scopes = dslcfg::DslScopes::load(&module::FsResolver, &sm.file_paths());
    if scopes.has_errors() {
        let mut s = String::new();
        for block in render_scopes_diags(&scopes) {
            s.push_str(block.trim_end());
            s.push('\n');
        }
        return failed(s, 1);
    }
    // 文档示例块属于宿主 `.lx` 文件本身，用该文件作用域的配置（不跨依赖合并）。
    let entry_dsl = scopes.config_at(path).clone();
    let mut diags = Vec::new();
    let fe_enabled = !cache_env_on("LX_NO_FRONTEND_CACHE");
    let mut pc = pcache::Session::new(&sm, &compiler_fingerprint(), fe_enabled);
    let tokens = if fe_enabled {
        Vec::new()
    } else {
        lexer::lex(&src, &mut diags)
    };
    let mut program = if fe_enabled {
        pc.parse(&scopes, man.prefixes.clone(), &mut diags)
    } else {
        parser::parse_program_with_scopes_and_prefixes(
            &tokens,
            &mut diags,
            &scopes,
            &sm,
            man.prefixes.clone(),
        )
    };
    pc.report();
    program.pkg_deps = man.root_aliases();
    program.pkg_prefixes = man.prefixes.clone();
    if diagnostics::error_count(&diags) > 0 {
        let mut s = String::new();
        for d in &diags {
            s.push_str(&sm.render_terminal(d));
            s.push('\n');
        }
        return failed(s, 1);
    }
    // 构建路径：检查 + 归一命名实参/默认值（设计稿 P1=B）
    let (upper, sema_diags) = sema::check_and_lower(&program);
    diags.extend(sema_diags);
    // 丢弃豁免审计（设计稿 §7.3）
    lint::audit_expanded(&mut diags, &sm);
    // 警告无论后面成不成都得打出来，先攒着
    let mut warn = String::new();
    for d in diags.iter().filter(|d| d.is_warning()) {
        warn.push_str(&sm.render_terminal(d));
        warn.push('\n');
    }
    if diagnostics::error_count(&diags) > 0 {
        for d in diags.iter().filter(|d| !d.is_warning()) {
            warn.push_str(&sm.render_terminal(d));
            warn.push('\n');
        }
        return failed(warn, 1);
    }

    // 从这里往下 codegen 只看归一后的程序（命名实参已排成位置实参）
    let program = upper;
    let tests = collect_tests(&program.items);

    // 文档示例：`///` 里的 ```lx 块，与 `#[test]` 一起跑。围栏标记跟 `lx check`
    // 一个口径——`no-run` 是纯示意（跳过），只有项定义的块没有 `fn main`（归
    // `lx check` 管，这里不碰）。
    let mut docs: Vec<docmd::DocBlock> = Vec::new();
    let mut doc_err = String::new();
    for d in docmd::doc_blocks_of(&raw) {
        if let Some(flag) = d.unknown.first() {
            doc_err.push_str(&format!(
                "error: {path}:{} 的文档示例围栏标记 `{flag}` 不认识（认 no-run / should-fail / warn-ok / should-panic）\n",
                d.line.saturating_sub(1)
            ));
            continue;
        }
        if d.no_run || d.unit.is_none() {
            continue;
        }
        if let Some(f) = filter
            && !doc_name(&d).contains(f)
        {
            continue;
        }
        docs.push(d);
    }
    if !doc_err.is_empty() {
        return failed(doc_err, 1);
    }
    // `--ignored` 只跑 `#[ignore]` 的函数；文档示例没有 ignore 概念，不参与这一轮。
    if ignored_only {
        docs.clear();
    }

    if tests.is_empty() && docs.is_empty() {
        return quiet(String::new(), warn, 0);
    }
    // codegen 要全部测试名（生成按名字分派的 `test_main`）；被忽略的函数仍在驱动里，
    // 只是执行阶段不会被点名，所以分派表用的是全部测试，不受 `--ignored` 影响。
    let names: Vec<String> = tests.iter().map(|t| t.name.clone()).collect();
    let filtered: Vec<TestInfo> = tests
        .into_iter()
        .filter(|t| filter.map_or(true, |f| t.name.contains(f)))
        .collect();
    if list {
        let mut out = String::new();
        for t in &filtered {
            // `--list --ignored` 只列被忽略的；光 `--list` 列全部（含标注）
            if ignored_only && !t.ignored {
                continue;
            }
            out.push_str(&test_list_line(t));
            out.push('\n');
        }
        for d in &docs {
            out.push_str(&format!("{}: test（文档示例）\n", doc_name(d)));
        }
        return quiet(out, warn, 0);
    }
    // 默认跳过 `#[ignore]`；`--ignored` 反过来只跑它们。
    let selected: Vec<TestInfo> = filtered
        .iter()
        .filter(|t| t.ignored == ignored_only)
        .cloned()
        .collect();
    // `N ignored` 只在默认模式统计「因为 #[ignore] 没跑的」。对齐 cargo：
    // `--ignored` 下这些测试反而被跑了，剩余没跑的是被标志过滤，不报 ignored。
    let skipped = if ignored_only {
        0
    } else {
        filtered.iter().filter(|t| t.ignored).count()
    };
    if selected.is_empty() && docs.is_empty() {
        // 全是「匹配但被跳过」时别说「没有匹配」，那会让人以为 filter 写错了。
        let stdout = if skipped > 0 {
            format!("{path}: {skipped} 个测试被 `#[ignore]` 跳过（加 `--ignored` 运行）\n")
        } else if ignored_only {
            format!("{path}: 没有标 `#[ignore]` 的测试\n")
        } else {
            format!("{path}: 没有匹配 `{}` 的测试\n", filter.unwrap_or(""))
        };
        return quiet(stdout, warn, skipped);
    }

    // 只有真的选出了 `#[test]` 才需要测试驱动；纯文档示例的文件不编译这一份。
    let mut exe: Option<std::path::PathBuf> = None;
    let mut cleanup: Vec<std::path::PathBuf> = Vec::new();
    if !selected.is_empty() {
        let (c_src, cg_diags) =
            codegen::generate_tests_located(&program, &names, &|off| sm.locate(off));
        if !cg_diags.is_empty() {
            for d in &cg_diags {
                warn.push_str(&sm.render_terminal(d));
                warn.push('\n');
            }
            return failed(warn, 1);
        }
        let src_path = std::path::Path::new(path);
        let stem = src_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "out".to_string());
        let pid = std::process::id();
        // 每个测试文件一个临时目录：测试驱动 C、拆出的运行库 C/头与 .o 都放里面，
        // 经对象/链接缓存编译（未改源码的重复 `lx test` 不再跑 cc）。
        let dir = std::env::temp_dir().join(format!("lx-test-{idx}-{stem}-{pid}"));
        note_temp_path(&dir);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return failed(
                format!("error: 无法创建临时目录 `{}`: {e}\n", dir.display()),
                1,
            );
        }
        let exe_path = dir.join(temp_exe_file_name(
            &format!("test-{idx}-{stem}"),
            pid,
            cfg!(windows),
        ));
        let spec = test_build_spec();
        let build_cache = BuildCache::new();
        if let Err(msg) =
            compile_program_cached(&c_src, &dir, "lx_test.c", &exe_path, &spec, &build_cache)
        {
            return Prepared::Failed {
                stdout: String::new(),
                stderr: format!(
                    "{warn}error: 编译测试失败：{msg}\n       中间 C 源码保留在 `{}`\n",
                    dir.display()
                ),
                rc: 1,
                // 编译失败：C 源留着给人看，可执行文件可能是半成品，删掉
                cleanup: vec![exe_path],
            };
        }
        exe = Some(exe_path);
        cleanup.push(dir);
    }

    // `#[snapshot]` 的期望值存在源文件旁的 `<path>.snap`；这里一次性读进来。
    let snap_path = snapshot_path(path);
    let snap_names: std::collections::HashSet<String> = selected
        .iter()
        .filter(|t| t.snapshot)
        .map(|t| t.name.clone())
        .collect();
    let snaps = load_snapshots(&snap_path, &snap_names);
    Prepared::Ready {
        path: path.to_string(),
        exe,
        tests: selected,
        docs,
        dsl: entry_dsl,
        snaps,
        snap_path,
        stderr: warn,
        cleanup,
        ignored: skipped,
    }
}

/// `--list` 的一行：测试名 + 属性标注（顺序与串行版本一致）。
fn test_list_line(t: &TestInfo) -> String {
    let mut extras = Vec::new();
    if t.should_panic {
        extras.push("期望 panic");
    }
    if t.snapshot {
        extras.push("快照");
    }
    if t.ignored {
        extras.push("忽略");
    }
    let extra = if extras.is_empty() {
        String::new()
    } else {
        format!("（{}）", extras.join("，"))
    };
    format!("{}: test{extra}", t.name)
}

/// 文档示例的测试名：`doc@<行号>`。`--filter doc@` 就只跑文档示例。
fn doc_name(d: &docmd::DocBlock) -> String {
    format!("doc@{}", d.line)
}

/// 阶段 B 的单测结果：`lines` 已经排好版，打印时逐行 `println!` 即可。
struct TestResult {
    ok: bool,
    lines: Vec<String>,
    /// `--update` 且通过的 `#[snapshot]`：待写回的快照内容。
    snapshot_out: Option<String>,
}

/// 跑一个测试（一测一进程）。
///
/// 一测一进程是刻意的：`assert` / `panic` 在生成代码里是 `exit(1)`，同进程跑会把
/// 后面的测试全带走；进程边界还顺带让每个测试从干净的 GC 状态开始。
fn run_one_test(
    exe: &std::path::Path,
    t: &TestInfo,
    snaps: &std::collections::HashMap<String, String>,
    path: &str,
    update: bool,
) -> TestResult {
    let n = t.name.as_str();
    // `#[should_panic]` 期望退出非零（panic 已触发）；正常返回反而是失败。
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(n);
    // 子进程里再起 `lx run`（e2e 测试常见）时继承 `-O0`：不设的话按 build/run 默认 -O1，
    // 测试里的示例编译会白白多花时间；用户显式设了 LX_OPT_LEVEL 就尊重它。
    if std::env::var_os("LX_OPT_LEVEL").is_none() {
        cmd.env("LX_OPT_LEVEL", "0");
    }
    let output = cmd.output();
    match output {
        Ok(o) if o.status.success() != t.should_panic => {
            if t.snapshot {
                // `#[snapshot]`：还要把 stdout 和快照对齐，不符算失败
                let out = normalize_stdout(&o.stdout);
                if let Some(reason) =
                    check_snapshot(&out, snaps.get(n).map(|x| x.as_str()), update, path)
                {
                    let mut lines = vec![format!("test {n} ... FAILED")];
                    lines.extend(reason.lines().map(|l| format!("    {l}")));
                    return TestResult {
                        ok: false,
                        lines,
                        snapshot_out: None,
                    };
                }
                return TestResult {
                    ok: true,
                    lines: vec![format!("test {n} ... ok（快照）")],
                    snapshot_out: if update { Some(out) } else { None },
                };
            }
            TestResult {
                ok: true,
                lines: vec![format!("test {n} ... ok")],
                snapshot_out: None,
            }
        }
        Ok(o) => {
            let mut lines = vec![format!("test {n} ... FAILED")];
            let out = String::from_utf8_lossy(&o.stdout);
            let err = String::from_utf8_lossy(&o.stderr);
            for line in out.lines().chain(err.lines()) {
                lines.push(format!("    {line}"));
            }
            if t.should_panic {
                lines.push("    （期望 panic，但测试正常返回）".to_string());
            } else if exit_status_signal(&o.status).is_some()
                || (o.stdout.is_empty() && o.stderr.is_empty())
            {
                lines.push(format!("    （{}）", describe_exit(&o.status)));
            }
            TestResult {
                ok: false,
                lines,
                snapshot_out: None,
            }
        }
        Err(e) => TestResult {
            ok: false,
            lines: vec![format!("test {n} ... FAILED（无法启动测试进程: {e}）")],
            snapshot_out: None,
        },
    }
}

/// 跑一个文档示例：合成独立程序 → 检查 → 生成 → `cc` → 运行。
///
/// 只判「能编、能跑完（退出码 0）」——块里输出对不对归 `lx check --verify-output`
/// 管，两边分工写在教程 20.5。`should-fail` 的块反过来判：编不过才算过。
fn run_doc_test(
    b: &docmd::DocBlock,
    path: &str,
    idx: usize,
    dsl: &dslcfg::DslConfig,
) -> TestResult {
    let name = doc_name(b);
    let unit = b.unit.as_deref().unwrap_or("");
    // 与 `lx check` 一致：块是独立编译单元，得把 core 预置拼上
    let src = format!("{}{}", unit, module::core_prelude());
    let mut diags = Vec::new();
    let mut program = pcache::parse_block_cached(&src, dsl, &mut diags);
    if diagnostics::error_count(&diags) == 0 {
        // 构建路径：归一命名实参/默认值（设计稿 P1=B）
        let (lowered, sema_diags) = sema::check_and_lower(&program);
        program = lowered;
        diags.extend(sema_diags);
        // 丢弃豁免审计（设计稿 §7.3）：文档块里的行内标记同样生效
        lint::audit(&mut diags, &src, path);
    }
    let ok_expected_fail = TestResult {
        ok: true,
        lines: vec![format!("test {name} ... ok（期望编不过）")],
        snapshot_out: None,
    };
    if diagnostics::error_count(&diags) > 0 {
        if b.should_fail {
            return ok_expected_fail;
        }
        let mut lines = vec![format!("test {name} ... FAILED")];
        for d in diags.iter().filter(|d| !d.is_warning()) {
            for l in diagnostics::render(path, &src, d).lines() {
                lines.push(format!("    {l}"));
            }
        }
        return TestResult {
            ok: false,
            lines,
            snapshot_out: None,
        };
    }

    let (c_src, cg_diags) = codegen::generate_located(&program, &|off| {
        (path.to_string(), diagnostics::line_col(&src, off).0)
    });
    if !cg_diags.is_empty() {
        if b.should_fail {
            return ok_expected_fail;
        }
        let mut lines = vec![format!("test {name} ... FAILED")];
        for d in &cg_diags {
            for l in diagnostics::render(path, &src, d).lines() {
                lines.push(format!("    {l}"));
            }
        }
        return TestResult {
            ok: false,
            lines,
            snapshot_out: None,
        };
    }
    if b.should_fail {
        return TestResult {
            ok: false,
            lines: vec![
                format!("test {name} ... FAILED"),
                "    （期望编不过，但这段示例能编译通过）".to_string(),
            ],
            snapshot_out: None,
        };
    }

    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("lx-doc-{idx}-{pid}"));
    note_temp_path(&dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return TestResult {
            ok: false,
            lines: vec![
                format!("test {name} ... FAILED"),
                format!("    无法创建临时目录 `{}`: {e}", dir.display()),
            ],
            snapshot_out: None,
        };
    }
    let exe_path = dir.join(temp_exe_file_name(
        &format!("doc-{idx}"),
        pid,
        cfg!(windows),
    ));
    let spec = test_build_spec();
    let build_cache = BuildCache::new();
    if let Err(msg) =
        compile_program_cached(&c_src, &dir, "lx_doc.c", &exe_path, &spec, &build_cache)
    {
        let _ = std::fs::remove_dir_all(&dir);
        return TestResult {
            ok: false,
            lines: vec![
                format!("test {name} ... FAILED"),
                format!("    编译文档示例失败：{msg}"),
            ],
            snapshot_out: None,
        };
    }

    let result = std::process::Command::new(&exe_path).output();
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Ok(o) if o.status.success() => {
            if b.should_panic {
                return TestResult {
                    ok: false,
                    lines: vec![
                        format!("test {name} ... FAILED"),
                        "    （围栏标了 should-panic，但示例正常退出）".to_string(),
                    ],
                    snapshot_out: None,
                };
            }
            TestResult {
                ok: true,
                lines: vec![format!("test {name} ... ok")],
                snapshot_out: None,
            }
        }
        Ok(o) if b.should_panic => TestResult {
            ok: true,
            lines: vec![format!(
                "test {name} ... ok（如期 panic：{}）",
                describe_exit(&o.status)
            )],
            snapshot_out: None,
        },
        Ok(o) => {
            let mut lines = vec![format!("test {name} ... FAILED")];
            let out = String::from_utf8_lossy(&o.stdout);
            let err = String::from_utf8_lossy(&o.stderr);
            for l in out.lines().chain(err.lines()) {
                lines.push(format!("    {l}"));
            }
            lines.push(format!("    （{}）", describe_exit(&o.status)));
            TestResult {
                ok: false,
                lines,
                snapshot_out: None,
            }
        }
        Err(e) => TestResult {
            ok: false,
            lines: vec![format!("test {name} ... FAILED（无法启动示例进程: {e}）")],
            snapshot_out: None,
        },
    }
}

/// 快照文件路径：源文件旁的 `<源文件名>.snap`（不带 `.lx` 后缀，
/// 免得目录展开时把快照当成测试源再跑一遍）。
fn snapshot_path(path: &str) -> String {
    format!("{path}.snap")
}

/// 归一化测试进程的 stdout：Windows 的 `println` 输出 CRLF，统一成 LF 再比对。
fn normalize_stdout(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

/// 读快照文件：按 `<<< 测试名 >>>` 头分段，返回「测试名 → 期望 stdout（LF）」。
/// 只认名字出现在 `expected` 里的头（且第一次出现的），测试输出本身像头行也不会误切。
fn load_snapshots(
    path: &str,
    expected: &std::collections::HashSet<String>,
) -> std::collections::HashMap<String, String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return std::collections::HashMap::new();
    };
    let mut out = std::collections::HashMap::new();
    let mut cur: Option<String> = None;
    let mut buf = String::new();
    for line in raw.split_inclusive('\n') {
        let header = line
            .strip_prefix("<<< ")
            .and_then(|s| s.strip_suffix(" >>>\n"))
            .map(|s| s.to_string());
        if let Some(name) = header.filter(|name| expected.contains(name))
            && out.insert(name.clone(), String::new()).is_none()
        {
            if let Some(prev) = cur.take() {
                out.insert(prev, std::mem::take(&mut buf));
            } else {
                buf.clear();
            }
            cur = Some(name);
        } else {
            buf.push_str(line);
        }
    }
    if let Some(prev) = cur {
        out.insert(prev, buf);
    }
    out
}

/// 比对 `#[snapshot]` 测试的 stdout 与快照；`None` 表示通过。
/// `update` 模式下不比（直接写回），失败原因里带上刷新命令。
/// 尾部换行差一个不算变（`print` 与 `println` 同内容视为一致）。
fn check_snapshot(
    actual: &str,
    expected: Option<&str>,
    update: bool,
    path: &str,
) -> Option<String> {
    if update {
        return None;
    }
    match expected {
        None => Some(format!("缺少快照；用 `lx test --update {path}` 生成")),
        Some(want) if trim_one_nl(want) == trim_one_nl(actual) => None,
        Some(want) => Some(format!(
            "快照不符；用 `lx test --update {path}` 刷新\n--- 快照 ---\n{want}--- 实际 ---\n{actual}"
        )),
    }
}

/// 去掉最多一个尾部换行（`print` 与 `println` 的同内容视为一致）。
fn trim_one_nl(s: &str) -> &str {
    s.strip_suffix('\n').unwrap_or(s)
}

/// 写快照文件：文件头注释 + 每个 `#[snapshot]` 测试一段。返回写入的测试数。
/// 每段内容保证以换行结尾（没有就补一个），这样段与段的 `<<< 名 >>>` 头各占一行。
fn write_snapshots(path: &str, entries: &[(String, String)]) -> std::io::Result<usize> {
    let mut s = String::new();
    s.push_str("# lx test 快照文件：由 `lx test --update` 生成，别手工改。\n");
    s.push_str("# 每个标了 `#[snapshot]` 的测试一段，名字带模块路径。\n\n");
    for (n, out) in entries {
        s.push_str(&format!("<<< {n} >>>\n"));
        s.push_str(out);
        if !out.ends_with('\n') {
            s.push('\n');
        }
    }
    std::fs::write(path, s)?;
    Ok(entries.len())
}

/// 一个 `#[test]` 函数在驱动器里的身份：名字带模块路径，加上两个可选标记。
#[derive(Debug, Clone, PartialEq, Eq)]
struct TestInfo {
    name: String,
    /// `#[should_panic]`：期望 panic，测试进程非零退出才通过。
    should_panic: bool,
    /// `#[snapshot]`：stdout 与快照文件比对（`lx test --update` 生成/刷新）。
    snapshot: bool,
    /// `#[ignore]`：默认跳过；`--ignored` 时只跑这些（对齐 cargo 语义）。
    ignored: bool,
}

/// 递归收集 `#[test]` 函数（`mod { … }` 里的也算），名字带上模块路径
/// （`m::ok`），与 sema 的全路径视图一致。
fn collect_tests(items: &[ast::Item]) -> Vec<TestInfo> {
    let mut out = Vec::new();
    collect_tests_in(items, &mut Vec::new(), &mut out);
    out
}

fn collect_tests_in(items: &[ast::Item], path: &mut Vec<String>, out: &mut Vec<TestInfo>) {
    for it in items {
        match it {
            ast::Item::Fn(f) if f.attrs.iter().any(|a| a.name == "test") => {
                let mut segs = path.clone();
                segs.push(f.name.clone());
                out.push(TestInfo {
                    name: segs.join("::"),
                    should_panic: f.attrs.iter().any(|a| a.name == "should_panic"),
                    snapshot: f.attrs.iter().any(|a| a.name == "snapshot"),
                    ignored: f.attrs.iter().any(|a| a.name == "ignore"),
                });
            }
            ast::Item::Mod(m) => {
                if let Some(inner) = &m.items {
                    path.push(m.name.clone());
                    collect_tests_in(inner, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

// ===========================================================================
// `lx bench`：收集 #[bench] → 驱动编译 → 一 bench 一进程 → 汇总表格 / JSON
// ===========================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
struct BenchInfo {
    name: String,
    ignored: bool,
}

/// 递归收集 `#[bench]` 自由函数，名字带模块路径（与 `collect_tests` 同口径）。
fn collect_benches(items: &[ast::Item]) -> Vec<BenchInfo> {
    fn walk(items: &[ast::Item], path: &mut Vec<String>, out: &mut Vec<BenchInfo>) {
        for it in items {
            match it {
                ast::Item::Fn(f) if f.attrs.iter().any(|a| a.name == "bench") => {
                    let mut segs = path.clone();
                    segs.push(f.name.clone());
                    out.push(BenchInfo {
                        name: segs.join("::"),
                        ignored: f.attrs.iter().any(|a| a.name == "ignore"),
                    });
                }
                ast::Item::Mod(m) => {
                    if let Some(inner) = &m.items {
                        path.push(m.name.clone());
                        walk(inner, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(items, &mut Vec::new(), &mut out);
    out
}

fn bench_list_line(b: &BenchInfo) -> String {
    let extra = if b.ignored { "（忽略）" } else { "" };
    format!("{}: bench{extra}", b.name)
}

enum BenchPrepared {
    Ready {
        path: String,
        exe: std::path::PathBuf,
        benches: Vec<BenchInfo>,
        stderr: String,
        cleanup: Vec<std::path::PathBuf>,
    },
    Quiet {
        stdout: String,
        stderr: String,
        ignored: usize,
    },
    Failed {
        stdout: String,
        stderr: String,
        rc: u8,
        cleanup: Vec<std::path::PathBuf>,
    },
}

#[derive(Default)]
struct BenchOpts {
    samples: Option<u64>,
    warmup_ms: Option<u64>,
    sample_ms: Option<u64>,
    verbose: bool,
    allocs: bool,
}

struct BenchRow {
    name: String,
    samples: i64,
    iters: i64,
    mean_ns: f64,
    stddev_ns: f64,
    min_ns: f64,
    max_ns: f64,
    median_ns: f64,
    mad_ns: f64,
    q1_ns: f64,
    q3_ns: f64,
    throughput: Option<(f64, String)>,
    allocs_per_iter: Option<f64>,
    /// 子进程写出的原始 JSON 对象行（`--json` / `--save-baseline` 原样复用）
    raw: String,
}

struct BenchOutcome {
    ok: bool,
    rows: Vec<BenchRow>,
    stderr: String,
    stdout: String,
}

fn bench_json_f64(j: &lsp::Json) -> Option<f64> {
    match j {
        lsp::Json::Num(s) => s.parse::<f64>().ok(),
        _ => None,
    }
}

fn parse_bench_row(line: &str) -> Option<BenchRow> {
    let j = lsp::json_parse(line).ok()?;
    let name = j.get("name")?.as_str()?.to_string();
    let num = |k: &str| j.get(k).and_then(bench_json_f64);
    let throughput = match (
        j.get("throughput_value").and_then(bench_json_f64),
        j.get("throughput_unit").and_then(|x| x.as_str()),
    ) {
        (Some(v), Some(u)) => Some((v, u.to_string())),
        _ => None,
    };
    Some(BenchRow {
        name,
        samples: j.get("samples")?.as_i64()?,
        iters: j.get("iters")?.as_i64()?,
        mean_ns: num("mean_ns")?,
        stddev_ns: num("stddev_ns")?,
        min_ns: num("min_ns")?,
        max_ns: num("max_ns")?,
        median_ns: num("median_ns")?,
        mad_ns: num("mad_ns")?,
        q1_ns: num("q1_ns")?,
        q3_ns: num("q3_ns")?,
        throughput,
        allocs_per_iter: j.get("allocs_per_iter").and_then(bench_json_f64),
        raw: line.trim().to_string(),
    })
}

/// 显示宽度：CJK 全角字符按 2 列算，其余按 1 列（与终端近似对齐）。
fn bench_disp_width(s: &str) -> usize {
    s.chars()
        .map(|c| {
            let u = c as u32;
            if (0x1100..=0x115F).contains(&u)
                || (0x2E80..=0xA4CF).contains(&u)
                || (0xAC00..=0xD7A3).contains(&u)
                || (0xF900..=0xFAFF).contains(&u)
                || (0xFE30..=0xFE4F).contains(&u)
                || (0xFF00..=0xFF60).contains(&u)
                || (0xFFE0..=0xFFE6).contains(&u)
            {
                2
            } else {
                1
            }
        })
        .sum()
}

fn bench_pad(s: &str, width: usize) -> String {
    let w = bench_disp_width(s);
    if w >= width {
        s.to_string()
    } else {
        format!("{}{}", s, " ".repeat(width - w))
    }
}

fn bench_fmt_ns(v: f64) -> String {
    if v >= 1_000_000_000.0 {
        format!("{:.2} s", v / 1_000_000_000.0)
    } else if v >= 1_000_000.0 {
        format!("{:.2} ms", v / 1_000_000.0)
    } else if v >= 1000.0 {
        format!("{:.2} µs", v / 1000.0)
    } else {
        format!("{:.2} ns", v)
    }
}

fn bench_fmt_rate(v: f64, unit: &str) -> String {
    if unit == "MiB/s" {
        return format!("{:.2} MiB/s", v);
    }
    if v >= 1_000_000_000.0 {
        format!("{:.2} Gops/s", v / 1_000_000_000.0)
    } else if v >= 1_000_000.0 {
        format!("{:.2} Mops/s", v / 1_000_000.0)
    } else if v >= 1000.0 {
        format!("{:.2} kops/s", v / 1000.0)
    } else {
        format!("{:.2} ops/s", v)
    }
}

fn bench_fmt_change(pct: f64) -> String {
    if pct > 0.0 {
        format!("+{:.2}%", pct)
    } else {
        format!("{:.2}%", pct)
    }
}

/// 基准子进程的优化级别：未设置 `LX_OPT_LEVEL` 时补默认 O2（与 `lx build` 默认 O1 不同）。
fn bench_opt_level() -> (&'static str, &'static str) {
    match std::env::var("LX_OPT_LEVEL").as_deref() {
        Ok("0") => ("0", "-O0"),
        Ok("2") => ("2", "-O2"),
        Ok("3") => ("3", "-O3"),
        Ok("s") => ("s", "-Os"),
        Ok(_) => ("1", "-O1"),
        Err(_) => ("2", "-O2"),
    }
}

fn bench_build_spec() -> BuildSpec {
    let (_, flag) = bench_opt_level();
    let mut spec =
        BuildSpec::default_for_with_section_gc(flag, Target::resolve(None), section_gc_enabled());
    // 与 Rust LLVM 默认的严格浮点契约对齐：不把 `sum + a*b` 收缩成 FMA，
    // 否则串行依赖链变长、矩阵乘法等数值基准会平白慢 20%~30%。
    spec.cflags.push("-ffp-contract=off".to_string());
    // 内层数值循环对齐 16 字节，避免循环跨取指/解码边界造成的稳定额外开销。
    spec.cflags.push("-falign-loops=16".to_string());
    spec
}

fn prepare_bench_file(
    path: &str,
    filter: Option<&str>,
    list: bool,
    ignored_only: bool,
    idx: usize,
    defs: &[(String, manifest::ConstValue)],
) -> BenchPrepared {
    let failed = |stderr: String, rc: u8| BenchPrepared::Failed {
        stdout: String::new(),
        stderr,
        rc,
        cleanup: Vec::new(),
    };
    let quiet = |stdout: String, stderr: String, ignored: usize| BenchPrepared::Quiet {
        stdout,
        stderr,
        ignored,
    };
    if is_markdown(path) {
        return failed(
            format!("error: `bench` 不支持 Markdown 文件（{path}）\n"),
            2,
        );
    }
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return failed(format!("error: 无法读取 `{path}`: {e}\n"), 2),
    };
    // 白盒文件（`X_wbtest.lx`）拼进 `mod X`，与 `lx test` 同口径
    let mut extras: Vec<module::ExtraPart> = Vec::new();
    let raw = match whitebox_module(path) {
        None => raw,
        Some(module_name) => {
            let lib = sibling_file(path, &format!("{module_name}.lx"));
            if !crate::paths::is_file(&lib) {
                return failed(
                    format!(
                        "error: 白盒文件 `{path}` 缺少同目录的 `{module_name}.lx`\n       \
                         它会被拼进 `mod {module_name}`；没有这个模块就无处可拼\n"
                    ),
                    2,
                );
            }
            extras.push(module::ExtraPart {
                module: module_name.clone(),
                path: path.to_string(),
                src: raw,
            });
            format!(
                "// 白盒基准入口：`{}` 的内容拼进 `mod {module_name}`\n",
                file_name(path)
            )
        }
    };
    let mut man = match manifest::load_graph(path) {
        Ok(m) => m,
        Err(e) => {
            return failed(
                format!("error[{}]: {}\n  --> {}\n", e.code, e.msg, e.path),
                2,
            );
        }
    };
    man.apply_global_defines(defs);
    let (src, sm) =
        match module::expand_file_with_extra(&raw, path, &module::FsResolver, &man, &extras) {
            Ok(v) => v,
            Err(e) => {
                let d = diagnostics::Diag::new(e.code, e.msg, e.span);
                return failed(
                    format!("{}\n", diagnostics::render_terminal(&e.path, &e.src, &d)),
                    1,
                );
            }
        };
    let scopes = dslcfg::DslScopes::load(&module::FsResolver, &sm.file_paths());
    if scopes.has_errors() {
        let mut s = String::new();
        for block in render_scopes_diags(&scopes) {
            s.push_str(block.trim_end());
            s.push('\n');
        }
        return failed(s, 1);
    }
    let mut diags = Vec::new();
    let fe_enabled = !cache_env_on("LX_NO_FRONTEND_CACHE");
    let mut pc = pcache::Session::new(&sm, &compiler_fingerprint(), fe_enabled);
    let tokens = if fe_enabled {
        Vec::new()
    } else {
        lexer::lex(&src, &mut diags)
    };
    let mut program = if fe_enabled {
        pc.parse(&scopes, man.prefixes.clone(), &mut diags)
    } else {
        parser::parse_program_with_scopes_and_prefixes(
            &tokens,
            &mut diags,
            &scopes,
            &sm,
            man.prefixes.clone(),
        )
    };
    pc.report();
    program.pkg_deps = man.root_aliases();
    program.pkg_prefixes = man.prefixes.clone();
    if diagnostics::error_count(&diags) > 0 {
        let mut s = String::new();
        for d in &diags {
            s.push_str(&sm.render_terminal(d));
            s.push('\n');
        }
        return failed(s, 1);
    }
    let (upper, sema_diags) = sema::check_and_lower(&program);
    diags.extend(sema_diags);
    lint::audit_expanded(&mut diags, &sm);
    let mut warn = String::new();
    for d in diags.iter().filter(|d| d.is_warning()) {
        warn.push_str(&sm.render_terminal(d));
        warn.push('\n');
    }
    if diagnostics::error_count(&diags) > 0 {
        for d in diags.iter().filter(|d| !d.is_warning()) {
            warn.push_str(&sm.render_terminal(d));
            warn.push('\n');
        }
        return failed(warn, 1);
    }
    let program = upper;
    let all = collect_benches(&program.items);
    if all.is_empty() {
        return quiet(String::new(), warn, 0);
    }
    let filtered: Vec<BenchInfo> = all
        .into_iter()
        .filter(|b| filter.map_or(true, |f| b.name.contains(f)))
        .collect();
    if list {
        let mut out = String::new();
        for b in &filtered {
            if ignored_only && !b.ignored {
                continue;
            }
            out.push_str(&bench_list_line(b));
            out.push('\n');
        }
        return quiet(out, warn, 0);
    }
    let selected: Vec<BenchInfo> = filtered
        .iter()
        .filter(|b| b.ignored == ignored_only)
        .cloned()
        .collect();
    let skipped = if ignored_only {
        0
    } else {
        filtered.iter().filter(|b| b.ignored).count()
    };
    if selected.is_empty() {
        let stdout = if skipped > 0 {
            format!("{path}: {skipped} 个基准被 `#[ignore]` 跳过（加 `--ignored` 运行）\n")
        } else if ignored_only {
            format!("{path}: 没有标 `#[ignore]` 的基准\n")
        } else {
            format!("{path}: 没有匹配 `{}` 的基准\n", filter.unwrap_or(""))
        };
        return quiet(stdout, warn, skipped);
    }
    // 驱动里要全部 `#[bench]` 名（与 `lx test` 用 all names 一致），执行时由父进程挑选。
    let names: Vec<String> = filtered.iter().map(|b| b.name.clone()).collect();
    let (c_src, cg_diags) =
        codegen::generate_benches_located(&program, &names, &|off| sm.locate(off));
    if !cg_diags.is_empty() {
        for d in &cg_diags {
            warn.push_str(&sm.render_terminal(d));
            warn.push('\n');
        }
        return failed(warn, 1);
    }
    let src_path = std::path::Path::new(path);
    let stem = src_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "out".to_string());
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let pid = std::process::id();
    let c_path = std::env::temp_dir().join(format!("lx-bench-{idx}-{stem}-{pid}.c"));
    note_temp_path(&c_path);
    if let Err(e) = std::fs::write(&c_path, &c_src) {
        return failed(
            format!("error: 写入临时文件 `{}` 失败: {e}\n", c_path.display()),
            1,
        );
    }
    let exe_path = std::env::temp_dir().join(temp_exe_file_name(
        &format!("bench-{idx}-{stem}"),
        pid,
        cfg!(windows),
    ));
    note_temp_path(&exe_path);
    let spec = bench_build_spec();
    let status = std::process::Command::new(&spec.cc)
        .args(&spec.cflags)
        .arg("-o")
        .arg(&exe_path)
        .arg(&c_path)
        .args(&spec.ldflags)
        .status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => {
            return BenchPrepared::Failed {
                stdout: String::new(),
                stderr: format!(
                    "{warn}error: `{cc}` 编译基准失败（退出码 {:?}）\n       中间 C 源码保留在 `{}`\n",
                    s.code(),
                    c_path.display()
                ),
                rc: 1,
                cleanup: vec![exe_path],
            };
        }
        Err(e) => {
            return failed(format!("{warn}error: 无法执行 `{cc}`: {e}\n"), 1);
        }
    }
    BenchPrepared::Ready {
        path: path.to_string(),
        exe: exe_path.clone(),
        benches: selected,
        stderr: warn,
        cleanup: vec![c_path, exe_path],
    }
}

fn run_one_bench(
    exe: &std::path::Path,
    name: &str,
    task_idx: usize,
    opts: &BenchOpts,
) -> BenchOutcome {
    let pid = std::process::id();
    let report = std::env::temp_dir().join(format!("lx-bench-row-{task_idx}-{pid}.jsonl"));
    let _ = std::fs::remove_file(&report);
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(name);
    cmd.env("LX_BENCH_REPORT", &report);
    if let Some(n) = opts.samples {
        cmd.env("LX_BENCH_SAMPLES", n.to_string());
    }
    if let Some(n) = opts.warmup_ms {
        cmd.env("LX_BENCH_WARMUP_MS", n.to_string());
    }
    if let Some(n) = opts.sample_ms {
        cmd.env("LX_BENCH_SAMPLE_MS", n.to_string());
    }
    if opts.verbose {
        cmd.env("LX_BENCH_VERBOSE", "1");
    }
    if opts.allocs {
        cmd.env("LX_ALLOC_STATS", "1");
        cmd.env("LX_BENCH_ALLOCS", "1");
    }
    let out = cmd.output();
    let mut rows = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&report) {
        for line in text.lines() {
            if let Some(r) = parse_bench_row(line) {
                rows.push(r);
            }
        }
    }
    let _ = std::fs::remove_file(&report);
    match out {
        Ok(o) => BenchOutcome {
            ok: o.status.success(),
            rows,
            stderr: String::from_utf8_lossy(&o.stderr).to_string(),
            stdout: String::from_utf8_lossy(&o.stdout).to_string(),
        },
        Err(e) => BenchOutcome {
            ok: false,
            rows,
            stderr: format!("error: 无法启动基准进程: {e}\n"),
            stdout: String::new(),
        },
    }
}

fn load_bench_baseline(path: &str) -> Result<HashMap<String, f64>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("error: 无法读取基线文件 `{path}`: {e}"))?;
    let j = lsp::json_parse(&text)
        .map_err(|e| format!("error: 基线文件 `{path}` 不是合法 JSON: {e}"))?;
    let arr = match j {
        lsp::Json::Arr(a) => a,
        _ => return Err(format!("error: 基线文件 `{path}` 应为 JSON 数组")),
    };
    let mut map = HashMap::new();
    for item in arr {
        let name = item
            .get("name")
            .and_then(|x| x.as_str())
            .ok_or_else(|| format!("error: 基线文件 `{path}` 有缺少 name 的项"))?;
        let med = item
            .get("median_ns")
            .and_then(bench_json_f64)
            .ok_or_else(|| format!("error: 基线文件 `{path}` 的 `{name}` 缺少 median_ns"))?;
        map.insert(name.to_string(), med);
    }
    Ok(map)
}

fn bench_rows_json(rows: &[BenchRow]) -> String {
    let mut out = String::from("[\n");
    for (i, r) in rows.iter().enumerate() {
        out.push_str("  ");
        out.push_str(&r.raw);
        if i + 1 < rows.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("]\n");
    out
}

/// `bench`：收集 `#[bench]` 函数 → 编出按名分发的驱动 → 一 bench 一进程 → 汇总表格。
fn bench_cmd(args: &[String]) -> u8 {
    let mut filter: Option<String> = None;
    let mut list = false;
    let mut ignored_only = false;
    let mut jobs: Option<usize> = None;
    let mut define_specs: Vec<String> = Vec::new();
    let mut opts = BenchOpts::default();
    let mut json_path: Option<String> = None;
    let mut save_baseline: Option<String> = None;
    let mut baseline_path: Option<String> = None;
    let mut threshold: Option<f64> = None;
    let mut paths: Vec<String> = Vec::new();
    let need_val = |args: &[String], i: &mut usize, opt: &str| -> Result<String, ()> {
        *i += 1;
        match args.get(*i) {
            Some(v) => Ok(v.clone()),
            None => {
                eprintln!("error: `{opt}` 需要一个参数");
                Err(())
            }
        }
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-D" | "--define" => match need_val(args, &mut i, "-D") {
                Ok(v) => define_specs.push(v),
                Err(_) => return 2,
            },
            other if other.starts_with("--define=") => {
                define_specs.push(other["--define=".len()..].to_string());
            }
            other if other.starts_with("-D") && other.len() > 2 => {
                define_specs.push(other[2..].to_string());
            }
            "--filter" => match need_val(args, &mut i, "--filter") {
                Ok(v) => filter = Some(v),
                Err(_) => return 2,
            },
            "-j" | "--jobs" => match need_val(args, &mut i, "-j") {
                Ok(v) => match v.parse::<usize>() {
                    Ok(n) if n >= 1 => jobs = Some(n),
                    _ => {
                        eprintln!("error: `-j` 需要一个正整数（如 `-j 4`）");
                        return 2;
                    }
                },
                Err(_) => return 2,
            },
            "--list" => list = true,
            "--ignored" => ignored_only = true,
            "--verbose" => opts.verbose = true,
            "--allocs" => opts.allocs = true,
            "--samples" => match need_val(args, &mut i, "--samples") {
                Ok(v) => match v.parse::<u64>() {
                    Ok(n) if n >= 1 => opts.samples = Some(n),
                    _ => {
                        eprintln!("error: `--samples` 需要一个正整数");
                        return 2;
                    }
                },
                Err(_) => return 2,
            },
            "--warmup-ms" => match need_val(args, &mut i, "--warmup-ms") {
                Ok(v) => match v.parse::<u64>() {
                    Ok(n) => opts.warmup_ms = Some(n),
                    _ => {
                        eprintln!("error: `--warmup-ms` 需要一个非负整数");
                        return 2;
                    }
                },
                Err(_) => return 2,
            },
            "--sample-ms" => match need_val(args, &mut i, "--sample-ms") {
                Ok(v) => match v.parse::<u64>() {
                    Ok(n) => opts.sample_ms = Some(n),
                    _ => {
                        eprintln!("error: `--sample-ms` 需要一个非负整数");
                        return 2;
                    }
                },
                Err(_) => return 2,
            },
            "--json" => match need_val(args, &mut i, "--json") {
                Ok(v) => json_path = Some(v),
                Err(_) => return 2,
            },
            "--save-baseline" => match need_val(args, &mut i, "--save-baseline") {
                Ok(v) => save_baseline = Some(v),
                Err(_) => return 2,
            },
            "--baseline" => match need_val(args, &mut i, "--baseline") {
                Ok(v) => baseline_path = Some(v),
                Err(_) => return 2,
            },
            "--threshold" => match need_val(args, &mut i, "--threshold") {
                Ok(v) => match v.parse::<f64>() {
                    Ok(n) if n.is_finite() && n >= 0.0 => threshold = Some(n),
                    _ => {
                        eprintln!("error: `--threshold` 需要一个非负百分比（如 `5`）");
                        return 2;
                    }
                },
                Err(_) => return 2,
            },
            other if other.starts_with("-j") || other.starts_with("--jobs=") => {
                let v = other
                    .strip_prefix("--jobs=")
                    .or_else(|| other.strip_prefix("-j"))
                    .unwrap_or("");
                match v.parse::<usize>() {
                    Ok(n) if n >= 1 => jobs = Some(n),
                    _ => {
                        eprintln!("error: `-j` 需要一个正整数（如 `-j 4`）");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            _ => paths.push(args[i].clone()),
        }
        i += 1;
    }
    if paths.is_empty() {
        eprintln!("error: `bench` 需要一个源文件或目录");
        return 2;
    }
    let cli_defs = match parse_cli_defines(&define_specs) {
        Ok(v) => v,
        Err(msg) => {
            eprintln!("error: {msg}");
            return 2;
        }
    };
    if threshold.is_some() && baseline_path.is_none() {
        eprintln!("error: `--threshold` 需要同时指定 `--baseline <路径>`");
        return 2;
    }
    let baseline = match &baseline_path {
        Some(p) => match load_bench_baseline(p) {
            Ok(m) => Some(m),
            Err(msg) => {
                eprintln!("{msg}");
                return 2;
            }
        },
        None => None,
    };

    let mut files: Vec<String> = Vec::new();
    for p in &paths {
        let path = std::path::Path::new(p);
        if path.is_dir() {
            match expand_test_dir(p) {
                Ok(v) => files.extend(v),
                Err(msg) => {
                    eprintln!("{msg}");
                    return 2;
                }
            }
        } else {
            files.push(p.clone());
        }
    }
    let jobs = jobs.unwrap_or_else(default_jobs).clamp(1, MAX_JOBS);
    let (opt_label, _) = bench_opt_level();

    if !list {
        eprintln!(
            "lx bench: 正在检查并编译 {} 个文件（-O{}）…",
            files.len(),
            opt_label
        );
    }
    let prepared: Vec<BenchPrepared> = parallel_map(files.len(), jobs, |i| {
        prepare_bench_file(
            &files[i],
            filter.as_deref(),
            list,
            ignored_only,
            i,
            &cli_defs,
        )
    });

    let mut tasks: Vec<(usize, usize)> = Vec::new();
    for (fi, p) in prepared.iter().enumerate() {
        if let BenchPrepared::Ready { benches, .. } = p {
            for bi in 0..benches.len() {
                tasks.push((fi, bi));
            }
        }
    }
    if !list && !tasks.is_empty() {
        eprintln!("lx bench: 运行 {} 个基准（-j {}）…", tasks.len(), jobs);
    }
    let results: Vec<BenchOutcome> = parallel_map(tasks.len(), jobs, |k| {
        let (fi, bi) = tasks[k];
        match &prepared[fi] {
            BenchPrepared::Ready { exe, benches, .. } => {
                run_one_bench(exe, &benches[bi].name, k, &opts)
            }
            _ => unreachable!("bench 任务只从 Ready 文件生成"),
        }
    });

    let mut rc = 0u8;
    let mut skipped = 0usize;
    let mut entries: Vec<Option<BenchRow>> = Vec::new(); // None = FAILED 占位（见 failed_names）
    let mut failed_names: Vec<String> = Vec::new();
    let mut all_rows: Vec<BenchRow> = Vec::new();
    let mut failure_details: Vec<(String, String)> = Vec::new();
    let mut failed_tasks = 0usize;
    let mut detail_lines: Vec<String> = Vec::new();
    let mut k = 0usize;
    for p in &prepared {
        match p {
            BenchPrepared::Failed {
                stdout,
                stderr,
                rc: frc,
                cleanup,
            } => {
                detail_lines.push(stdout.clone());
                eprint!("{stderr}");
                rc = rc.max(*frc);
                for f in cleanup {
                    remove_temp_artifact(f);
                }
            }
            BenchPrepared::Quiet {
                stdout,
                stderr,
                ignored,
            } => {
                detail_lines.push(stdout.clone());
                eprint!("{stderr}");
                skipped += *ignored;
            }
            BenchPrepared::Ready {
                benches,
                stderr,
                cleanup,
                ..
            } => {
                eprint!("{stderr}");
                for b in benches {
                    let o = &results[k];
                    k += 1;
                    for r in &o.rows {
                        all_rows.push(BenchRow {
                            name: r.name.clone(),
                            samples: r.samples,
                            iters: r.iters,
                            mean_ns: r.mean_ns,
                            stddev_ns: r.stddev_ns,
                            min_ns: r.min_ns,
                            max_ns: r.max_ns,
                            median_ns: r.median_ns,
                            mad_ns: r.mad_ns,
                            q1_ns: r.q1_ns,
                            q3_ns: r.q3_ns,
                            throughput: r.throughput.clone(),
                            allocs_per_iter: r.allocs_per_iter,
                            raw: r.raw.clone(),
                        });
                        entries.push(Some(BenchRow {
                            name: r.name.clone(),
                            samples: r.samples,
                            iters: r.iters,
                            mean_ns: r.mean_ns,
                            stddev_ns: r.stddev_ns,
                            min_ns: r.min_ns,
                            max_ns: r.max_ns,
                            median_ns: r.median_ns,
                            mad_ns: r.mad_ns,
                            q1_ns: r.q1_ns,
                            q3_ns: r.q3_ns,
                            throughput: r.throughput.clone(),
                            allocs_per_iter: r.allocs_per_iter,
                            raw: r.raw.clone(),
                        }));
                    }
                    if !o.ok {
                        failed_tasks += 1;
                        entries.push(None);
                        failed_names.push(b.name.clone());
                        let mut d = String::new();
                        if !o.stderr.trim().is_empty() {
                            d.push_str(o.stderr.trim_end());
                            d.push('\n');
                        }
                        if !o.stdout.trim().is_empty() {
                            d.push_str(o.stdout.trim_end());
                            d.push('\n');
                        }
                        failure_details.push((b.name.clone(), d));
                    }
                }
                for f in cleanup {
                    remove_temp_artifact(f);
                }
            }
        }
    }
    // 按文件顺序重放 Quiet 输出（如过滤掉全部基准的提示）
    for line in &detail_lines {
        print!("{line}");
    }
    let task_count = tasks.len();
    if list {
        // `--list` 的输出来自 Quiet，上面已打印；不编译不运行。
    } else if task_count > 0 {
        println!("lx bench · -O{} · {} benches", opt_label, task_count);
        println!();
        // 计算基线变化
        let change_of = |r: &BenchRow| -> Option<f64> {
            let base = baseline.as_ref()?;
            let b = *base.get(&r.name)?;
            if b <= 0.0 {
                return None;
            }
            Some((r.median_ns - b) / b * 100.0)
        };
        let any_tp = entries.iter().flatten().any(|r| r.throughput.is_some());
        let any_allocs = entries
            .iter()
            .flatten()
            .any(|r| r.allocs_per_iter.is_some());
        let mut headers: Vec<String> = vec![
            "name".into(),
            "mean ± σ".into(),
            "min … max".into(),
            "samples".into(),
        ];
        if opts.verbose {
            headers.push("median / MAD / IQR".into());
        }
        if any_tp {
            headers.push("throughput".into());
        }
        if any_allocs {
            headers.push("allocs".into());
        }
        if baseline.is_some() {
            headers.push("change".into());
        }
        let mut table: Vec<Vec<String>> = Vec::new();
        let mut fail_at = 0usize;
        for e in &entries {
            match e {
                Some(r) => {
                    let mut cells = vec![
                        r.name.clone(),
                        format!(
                            "{} ± {}",
                            bench_fmt_ns(r.mean_ns),
                            bench_fmt_ns(r.stddev_ns)
                        ),
                        format!("{} … {}", bench_fmt_ns(r.min_ns), bench_fmt_ns(r.max_ns)),
                        format!("{} × {} iters", r.samples, r.iters),
                    ];
                    if opts.verbose {
                        cells.push(format!(
                            "{} / {} / {}",
                            bench_fmt_ns(r.median_ns),
                            bench_fmt_ns(r.mad_ns),
                            bench_fmt_ns(r.q3_ns - r.q1_ns)
                        ));
                    }
                    if any_tp {
                        cells.push(match &r.throughput {
                            Some((v, u)) => bench_fmt_rate(*v, u),
                            None => "-".into(),
                        });
                    }
                    if any_allocs {
                        cells.push(match r.allocs_per_iter {
                            Some(a) => format!("{:.2}", a),
                            None => "-".into(),
                        });
                    }
                    if baseline.is_some() {
                        cells.push(match change_of(r) {
                            Some(pct) => bench_fmt_change(pct),
                            None => "-".into(),
                        });
                    }
                    table.push(cells);
                }
                None => {
                    let mut cells = vec![failed_names[fail_at].clone(), "FAILED".into()];
                    fail_at += 1;
                    while cells.len() < headers.len() {
                        cells.push(String::new());
                    }
                    table.push(cells);
                }
            }
        }
        let name_w = table
            .iter()
            .map(|c| bench_disp_width(&c[0]))
            .max()
            .unwrap_or(0)
            .max(20)
            + 2;
        let mut widths: Vec<usize> = vec![name_w];
        for col in 1..headers.len() {
            let w = table
                .iter()
                .map(|c| bench_disp_width(&c[col]))
                .max()
                .unwrap_or(0)
                .max(bench_disp_width(&headers[col]))
                + 2;
            widths.push(w);
        }
        let print_row = |cells: &[String]| {
            let mut line = String::new();
            for (ci, c) in cells.iter().enumerate() {
                line.push_str(&bench_pad(c, widths[ci]));
            }
            println!("{}", line.trim_end());
        };
        print_row(&headers);
        for row in &table {
            print_row(row);
        }
        // 阈值检查（仅对成功产出、能与基线对齐的行）
        let mut regressions: Vec<(String, f64)> = Vec::new();
        if let Some(th) = threshold {
            for r in &all_rows {
                if let Some(pct) = change_of(r) {
                    if pct > th + 1e-9 {
                        regressions.push((r.name.clone(), pct));
                    }
                }
            }
        }
        if failed_tasks == 0 && regressions.is_empty() && rc == 0 {
            println!("\nbench result: ok. {} benches", task_count);
        } else if failed_tasks > 0 || !regressions.is_empty() {
            println!(
                "\nbench result: FAILED. {} benches, {} failed, {} over threshold",
                task_count,
                failed_tasks,
                regressions.len()
            );
        } else {
            println!("\nbench result: FAILED. {} benches", task_count);
        }
        if !failure_details.is_empty() {
            for (name, d) in &failure_details {
                eprintln!("--- 基准 `{name}` 失败输出 ---");
                eprint!("{d}");
            }
        }
        if !regressions.is_empty() {
            let th = threshold.unwrap_or(0.0);
            eprintln!("error: {} 项基准变慢超过阈值 {}%：", regressions.len(), th);
            for (n, pct) in &regressions {
                eprintln!("  {n}: {}（阈值 {}%）", bench_fmt_change(*pct), th);
            }
            rc = rc.max(1);
        }
        if failed_tasks > 0 {
            rc = rc.max(1);
        }
    } else if rc == 0 && !list && skipped == 0 && !ignored_only {
        println!("没有找到任何 `#[bench]` 函数");
    }

    // 机器可读输出：`--json` 与 `--save-baseline` 用同一份 JSON 数组（按声明顺序）
    let json_text = bench_rows_json(&all_rows);
    if let Some(p) = &json_path {
        if let Err(e) = std::fs::write(p, &json_text) {
            eprintln!("error: 写入 `{p}` 失败: {e}");
            rc = rc.max(1);
        }
    }
    if let Some(p) = &save_baseline {
        if let Err(e) = std::fs::write(p, &json_text) {
            eprintln!("error: 写入基线 `{p}` 失败: {e}");
            rc = rc.max(1);
        }
    }
    rc
}

#[cfg(test)]
mod tests {
    use super::{
        Duration, Instant, LivePhase, LiveReporter, Prepared, TestInfo, TestResult, TimedOut,
        collect_tests, default_jobs_for_cores, live_test_enabled, temp_exe_file_name,
    };

    #[test]
    fn default_jobs_is_one_third_of_cores_with_floor_one() {
        assert_eq!(default_jobs_for_cores(1), 1);
        assert_eq!(default_jobs_for_cores(2), 1);
        assert_eq!(default_jobs_for_cores(3), 1);
        assert_eq!(default_jobs_for_cores(4), 1);
        assert_eq!(default_jobs_for_cores(6), 2);
        assert_eq!(default_jobs_for_cores(12), 4);
        assert_eq!(default_jobs_for_cores(14), 4);
    }

    #[test]
    fn work_stack_stays_within_1mb_budget() {
        // codegen 已按 1MB 预算拆分巨型函数帧；回归试金石由 core_std 的 CLI 子进程
        // 自动覆盖（WORK_STACK_SIZE 即子进程工作线程栈），这里锁住预算本身不被放大。
        let max = if cfg!(windows) {
            2 * 1024 * 1024
        } else {
            1024 * 1024
        };
        assert!(
            super::WORK_STACK_SIZE <= max,
            "codegen 工作线程栈预算不应超过平台上限（非 Windows 1MB / Windows 2MB）"
        );
    }

    #[test]
    fn package_bin_display_name_capitalizes_bin_name() {
        let dir = std::env::temp_dir().join(format!("lx-bin-display-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lx.toml"),
            "[package]\nname = \"demo\"\n\n[[bin]]\nname = \"demo\"\npath = \"main.lx\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("main.lx"), "fn main() {}\n").unwrap();
        std::fs::write(dir.join("other.lx"), "fn main() {}\n").unwrap();
        let main = dir.join("main.lx").to_string_lossy().to_string();
        assert_eq!(
            super::package_bin_display_name(&main).as_deref(),
            Some("Demo")
        );
        let other = dir.join("other.lx").to_string_lossy().to_string();
        assert_eq!(super::package_bin_display_name(&other), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normal_exit_keeps_its_code() {
        let st = std::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" })
            .args(if cfg!(windows) {
                ["/C", "exit 7"]
            } else {
                ["-c", "exit 7"]
            })
            .status()
            .unwrap();
        assert_eq!(super::exit_status_code(&st), 7);
        assert_eq!(super::exit_status_signal(&st), None);
        assert_eq!(super::describe_exit(&st), "退出码 7");
    }

    #[cfg(unix)]
    #[test]
    fn signal_exit_is_128_plus_signal() {
        use std::os::unix::process::ExitStatusExt;
        // wait(2) 原始状态：低 7 位 = 终止信号，11 = SIGSEGV
        let st = std::process::ExitStatus::from_raw(11);
        assert_eq!(super::exit_status_code(&st), 139);
        assert_eq!(super::exit_status_signal(&st), Some(11));
        assert_eq!(super::describe_exit(&st), "被信号 11（SIGSEGV）终止");
    }

    #[cfg(unix)]
    #[test]
    fn detects_signalled_real_child() {
        let st = std::process::Command::new("sh")
            .args(["-c", "kill -SEGV $$"])
            .status()
            .unwrap();
        assert_eq!(super::exit_status_code(&st), 139);
        assert_eq!(super::exit_status_signal(&st), Some(11));
        assert!(super::describe_exit(&st).contains("SIGSEGV"));
    }

    #[test]
    fn temp_exe_name_has_no_extension_on_unix() {
        assert_eq!(temp_exe_file_name("hello", 42, false), "lx-hello-42");
    }

    #[test]
    fn run_timeout_parses_seconds() {
        use std::time::Duration;
        assert_eq!(super::parse_run_timeout(""), Some(Duration::from_secs(300)));
        assert_eq!(
            super::parse_run_timeout(" 42 "),
            Some(Duration::from_secs(42))
        );
        assert_eq!(super::parse_run_timeout("0"), None); // 0 = 不限制
        // 非法值退回缺省；stderr 会有一行 warning，不影响断言
        assert_eq!(
            super::parse_run_timeout("abc"),
            Some(Duration::from_secs(300))
        );
    }

    #[test]
    fn run_timeout_for_interactive_skips_default_only() {
        use std::time::Duration;
        // 交互式终端默认不看门（空环境变量），显式设置仍生效
        assert_eq!(super::parse_run_timeout_for(true, ""), None);
        assert_eq!(super::parse_run_timeout_for(true, "  "), None);
        assert_eq!(super::parse_run_timeout_for(true, "0"), None);
        assert_eq!(
            super::parse_run_timeout_for(true, "30"),
            Some(Duration::from_secs(30))
        );
        // 非交互（管道/重定向/CI）沿用默认 300 秒
        assert_eq!(
            super::parse_run_timeout_for(false, ""),
            Some(Duration::from_secs(300))
        );
    }

    #[test]
    fn temp_run_exe_guard_deletes_file_on_drop() {
        let dir = std::env::temp_dir().join(format!("lx-guard-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("lx-guard-probe");
        std::fs::write(&path, b"probe").unwrap();
        {
            let _guard = Some(super::TempRunExe(path.clone()));
            assert!(path.exists(), "作用域内文件应还在");
        }
        assert!(!path.exists(), "作用域退出后文件应被删除");
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn stale_sweep_skips_non_pid_names() {
        // 命名筛选：无 '-' 末段 / 非数字 pid 不认，普通文件不该被误判为临时 exe。
        let name_ok = |s: &str| {
            let core = s.strip_suffix(".exe").unwrap_or(s);
            core.strip_prefix("lx-").is_some()
                && core
                    .rsplit_once('-')
                    .map(|(_, pid)| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
                    .unwrap_or(false)
        };
        assert!(name_ok("lx-hello-123"));
        assert!(name_ok("lx-hello-123.exe"));
        assert!(!name_ok("lx-keep-not-a-pid"));
        assert!(!name_ok("notes.txt"));
    }

    #[test]
    fn collects_tests_across_inline_mods() {
        let src = "#[test]\nfn a() {}\nmod m {\n    #[test]\n    fn b() {}\n}\n";
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(src, &mut diags);
        let prog = crate::parser::parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "{diags:?}");
        // 测试名带模块路径，与 sema 的全路径键一致
        assert_eq!(
            collect_tests(&prog.items),
            vec![
                TestInfo {
                    name: "a".into(),
                    should_panic: false,
                    snapshot: false,
                    ignored: false,
                },
                TestInfo {
                    name: "m::b".into(),
                    should_panic: false,
                    snapshot: false,
                    ignored: false,
                },
            ]
        );
    }

    #[test]
    fn collects_should_panic_and_snapshot_flags() {
        let src = "#[test]\n#[should_panic]\nfn boom() {}\n#[test]\n#[snapshot]\nfn snap() {}\n#[test]\nfn ok() {}\n";
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(src, &mut diags);
        let prog = crate::parser::parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(
            collect_tests(&prog.items),
            vec![
                TestInfo {
                    name: "boom".into(),
                    should_panic: true,
                    snapshot: false,
                    ignored: false,
                },
                TestInfo {
                    name: "snap".into(),
                    should_panic: false,
                    snapshot: true,
                    ignored: false,
                },
                TestInfo {
                    name: "ok".into(),
                    should_panic: false,
                    snapshot: false,
                    ignored: false,
                },
            ]
        );
    }

    #[test]
    fn collects_ignore_flag() {
        let src =
            "#[test]\n#[ignore]\nfn slow() {}\n#[test]\n#[ignore]\n#[should_panic]\nfn both() {}\n";
        let mut diags = Vec::new();
        let toks = crate::lexer::lex(src, &mut diags);
        let prog = crate::parser::parse_program(&toks, &mut diags);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(
            collect_tests(&prog.items),
            vec![
                TestInfo {
                    name: "slow".into(),
                    should_panic: false,
                    snapshot: false,
                    ignored: true,
                },
                TestInfo {
                    name: "both".into(),
                    should_panic: true,
                    snapshot: false,
                    ignored: true,
                },
            ]
        );
    }

    #[test]
    fn temp_exe_name_has_exe_extension_on_windows() {
        assert_eq!(temp_exe_file_name("hello", 42, true), "lx-hello-42.exe");
    }

    struct VecSink(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);
    impl std::io::Write for VecSink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn live_sink() -> (
        std::rc::Rc<std::cell::RefCell<Vec<u8>>>,
        std::rc::Rc<std::cell::RefCell<Vec<u8>>>,
    ) {
        (
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
        )
    }

    fn timed(ok: bool, lines: &[&str], ms: u64) -> TimedOut {
        TimedOut {
            res: TestResult {
                ok,
                lines: lines.iter().map(|s| s.to_string()).collect(),
                snapshot_out: None,
            },
            dur: Duration::from_millis(ms),
            start_off: Duration::ZERO,
            end_off: Duration::from_millis(ms),
        }
    }

    #[test]
    fn live_reporter_streams_results_and_final_summary() {
        let (out, err) = live_sink();
        {
            let mut r = LiveReporter::new(
                Box::new(VecSink(out.clone())),
                Box::new(VecSink(err.clone())),
                false,
                Instant::now(),
                1,
            );
            let prepared = vec![Prepared::Ready {
                path: "a.lx".into(),
                tests: Vec::new(),
                docs: Vec::new(),
                dsl: crate::dslcfg::DslConfig::default(),
                exe: None,
                snaps: std::collections::HashMap::new(),
                snap_path: String::new(),
                stderr: String::new(),
                cleanup: Vec::new(),
                ignored: 0,
            }];
            r.begin_run(&prepared, 0);
            // begin_run 里按 tests/docs 统计任务数，这里手工改成 2 以驱动文件汇总。
            r.file_tasks = vec![2];
            r.file_total = 1;
            r.total_tests = 2;
            r.on_task(0, &timed(true, &["test t_one ... ok"], 12));
            let first = String::from_utf8_lossy(&out.borrow()).to_string();
            assert!(
                first.contains("\x1b[J✓ a.lx › test t_one ... ok (12ms)\n"),
                "{first}"
            );
            assert!(first.contains("Test Files  0 passed (1)"), "{first}");
            assert!(first.contains("Tests  1 passed (2)"), "{first}");

            r.on_task(0, &timed(true, &["test t_two ... ok"], 5));
            let second = String::from_utf8_lossy(&out.borrow()).to_string();
            assert!(
                second.contains("✓ a.lx › test t_two ... ok (5ms)"),
                "{second}"
            );
            assert!(second.contains("✓ a.lx (2 tests) 12ms"), "{second}");
            assert!(second.contains("Test Files  1 passed (1)"), "{second}");
            assert!(second.contains("Tests  2 passed (2)"), "{second}");

            r.finish(Duration::from_millis(30), true);
        }
        let text = String::from_utf8_lossy(&out.borrow()).to_string();
        // 清掉页脚后先补一个换行，再打最终汇总——总结上方留出空行。
        assert!(
            text.ends_with(
                "\x1b[J\n Test Files  1 passed (1)\n      Tests  2 passed (2)\n   Duration  0.03s\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn live_reporter_failure_details_and_colors() {
        let (out, err) = live_sink();
        let mut r = LiveReporter::new(
            Box::new(VecSink(out.clone())),
            Box::new(VecSink(err.clone())),
            true,
            Instant::now(),
            1,
        );
        r.phase = LivePhase::Running;
        r.file_paths = vec!["bad.lx".into()];
        r.file_tasks = vec![1];
        r.file_done = vec![0];
        r.file_failed = vec![false];
        r.file_start = vec![None];
        r.file_end = vec![None];
        r.file_total = 1;
        r.total_tests = 1;
        r.on_task(
            0,
            &timed(
                false,
                &["test bad ... FAILED", "    left: 1", "   right: 2"],
                7,
            ),
        );
        r.finish(Duration::from_millis(9), true);
        let text = String::from_utf8_lossy(&out.borrow()).to_string();
        assert!(
            text.contains("\x1b[31m× bad.lx › test bad ... FAILED (7ms)\x1b[0m"),
            "{text}"
        );
        assert!(text.contains("    left: 1"), "{text}");
        assert!(
            text.contains("\x1b[31m× bad.lx (1 test) 7ms\x1b[0m"),
            "{text}"
        );
        assert!(
            text.contains("Test Files  \x1b[31m1 failed\x1b[0m (1)"),
            "{text}"
        );
        assert!(
            text.contains("Tests  \x1b[31m1 failed\x1b[0m (1)"),
            "{text}"
        );
        assert!(!text.contains("0 passed"), "{text}");
    }

    #[test]
    fn live_test_disabled_for_list() {
        assert!(!live_test_enabled(true));
    }

    #[test]
    fn codegen_cdc_cache_roundtrip_legacy_read_and_purge() {
        use std::sync::atomic::AtomicUsize;
        let dir = std::env::temp_dir().join(format!("lx-cg-cdc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cache = super::CodegenCache {
            dir: dir.clone(),
            enabled: true,
            binary_id: String::new(),
            hits: AtomicUsize::new(0),
            misses: AtomicUsize::new(0),
        };
        // 旧版整份压缩格式兼容读取
        let legacy_key = "1111111111111111";
        let mut old = Vec::new();
        old.extend_from_slice(&(5u64).to_le_bytes());
        old.extend_from_slice(b"int a");
        let legacy_path = dir.join(format!("{legacy_key}.bin"));
        assert!(crate::cachecodec::write_payload(
            &legacy_path,
            &dir.join("legacy.tmp"),
            crate::cachecodec::MAGIC_CODEGEN_BIN_Z,
            legacy_key,
            &old,
        ));
        assert_eq!(cache.get(legacy_key).as_deref(), Some("int a"));

        let count_chunks = |dir: &std::path::Path| -> usize {
            let mut n = 0;
            if let Ok(shards) = std::fs::read_dir(dir.join("chunks")) {
                for shard in shards.flatten() {
                    if let Ok(files) = std::fs::read_dir(shard.path()) {
                        n += files
                            .flatten()
                            .filter(|f| f.path().extension().and_then(|e| e.to_str()) == Some("c"))
                            .count();
                    }
                }
            }
            n
        };

        // 新格式：分块索引 + 分块池；首次写入顺带清理旧整份 .bin
        let c1 = format!("fn main() {{}}\n{}", "int x = 1;\n".repeat(40000));
        let key1 = "2222222222222222";
        cache.put(key1, &c1);
        let bin = std::fs::read(dir.join(format!("{key1}.bin"))).unwrap();
        assert_eq!(&bin[..8], crate::cachecodec::MAGIC_CODEGEN_BIN_CDC_Z);
        let n1 = count_chunks(&dir);
        assert!(n1 > 1, "应写入多块，实际 {n1}");
        assert_eq!(cache.get(key1).as_deref(), Some(c1.as_str()));
        assert!(!legacy_path.exists(), "旧整份 .bin 应被清掉");

        // 第二份只改尾部：复用绝大多数块，块数只小幅增加
        let c2 = format!("{c1}\n// tail change\n");
        let key2 = "3333333333333333";
        cache.put(key2, &c2);
        let n2 = count_chunks(&dir);
        assert!(n2 <= n1 + 2, "改尾部不应重存全部块：{n1} -> {n2}");
        assert_eq!(cache.get(key2).as_deref(), Some(c2.as_str()));

        // 删掉 key1 引用的第一个块：key1 必须 miss（不能返回残缺 C）
        let payload = crate::cachecodec::decompress_zlib(&bin[24..]).unwrap();
        let (_, hashes) = crate::cachecodec::decode_chunk_index(&payload).unwrap();
        let h0 = &hashes[0];
        let chunk_path = dir.join("chunks").join(&h0[..2]).join(format!("{h0}.c"));
        std::fs::remove_file(&chunk_path).unwrap();
        assert!(
            cache.get(key1).is_none(),
            "缺块时缓存必须视为 miss 而不是拼出残缺内容"
        );
        // 重新 put 补回块后可再命中
        cache.put(key1, &c1);
        assert_eq!(cache.get(key1).as_deref(), Some(c1.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_opt_level_precedence() {
        use super::resolve_build_opt_level;
        // 环境变量优先于清单
        assert_eq!(resolve_build_opt_level(Some("3"), Some("2"), false), "-O3");
        // 非开发构建读取 [build] opt_level
        assert_eq!(resolve_build_opt_level(None, Some("2"), false), "-O2");
        assert_eq!(resolve_build_opt_level(None, Some("s"), false), "-Os");
        // lx run / dev 忽略 [build]，仍用默认 O1
        assert_eq!(resolve_build_opt_level(None, Some("3"), true), "-O1");
        // 都没配置或乱填回退 O1
        assert_eq!(resolve_build_opt_level(None, None, false), "-O1");
        assert_eq!(
            resolve_build_opt_level(Some("bad"), Some("3"), false),
            "-O1"
        );
    }

    #[test]
    fn test_opt_level_defaults_to_o0_and_respects_env() {
        use super::resolve_test_opt_level;
        // 未设置 LX_OPT_LEVEL 时 lx test 默认 -O0（测试驱动/文档示例只跑几毫秒）
        assert_eq!(resolve_test_opt_level(None), "-O0");
        // 显式设置就照它走；乱填回退 -O1（与 opt_flag 一致）
        assert_eq!(resolve_test_opt_level(Some("1")), "-O1");
        assert_eq!(resolve_test_opt_level(Some("2")), "-O2");
        assert_eq!(resolve_test_opt_level(Some("bad")), "-O1");
    }

    #[test]
    fn rt_cache_content_dedup_and_prune() {
        let dir = std::env::temp_dir().join(format!("lx-rt-cdc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let obj = b"identical object bytes".repeat(1000);
        let tmp1 = dir.join("tmp1.o.tmp");
        let tmp2 = dir.join("tmp2.o.tmp");
        std::fs::write(&tmp1, &obj).unwrap();
        std::fs::write(&tmp2, &obj).unwrap();
        let b1 = super::rt_cache_install(&dir, 0x11, &tmp1).unwrap();
        let b2 = super::rt_cache_install(&dir, 0x22, &tmp2).unwrap();
        assert_eq!(b1, b2, "不同键同内容应共用一个 blob");
        assert_eq!(super::rt_cache_lookup(&dir, 0x11).unwrap(), b1);
        assert_eq!(super::rt_cache_lookup(&dir, 0x22).unwrap(), b1);
        let count = |prefix: &str, suffix: &str| -> usize {
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    n.starts_with(prefix) && n.ends_with(suffix)
                })
                .count()
        };
        assert_eq!(count("blob-", ".o"), 1, "同内容只应落一份 .o");
        assert_eq!(count("rt-", ".ref"), 2);
        // 超上限：最旧 blob 连同引用它的 ref 一并删除
        let (removed, freed) = super::prune_rt_cache_to(&dir, 10, Duration::ZERO);
        assert!(removed >= 3 && freed > 0, "removed={removed} freed={freed}");
        assert!(super::rt_cache_lookup(&dir, 0x11).is_none());
        assert_eq!(count("blob-", ".o"), 0);
        assert_eq!(count("rt-", ".ref"), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
