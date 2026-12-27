//! B 项 Phase 1/2：代码生成可达性死代码裁剪回归。
//!
//! - Phase 1（非 split）：默认裁剪后 `--c` 产物明显变小、未用 core 模块被删，运行输出不变；
//! - `LX_NO_DEADCODE_TRIM=1` 恢复完整 C（且与默认产物分开进 codegen 缓存键）；
//! - `lx test` / `lx bench` 驱动仍保留全部测试与基准；
//! - Vec/闭包/迭代器等实际用到的 helper 保留；
//! - Phase 2（split）：整单元淘汰只留可达模块单元、保留的单元文本与完整版逐字节一致，
//!   split 构建运行输出与整段一致，开关进 split 的 codegen 缓存键。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-dce-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    dir
}

fn lx_cmd(cache_root: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lx"));
    c.env("LX_CACHE_ROOT", cache_root)
        .env_remove("LX_CODEGEN_CACHE_DIR")
        .env_remove("LX_NO_DEADCODE_TRIM")
        .env_remove("LX_RT_CACHE_DIR")
        .env_remove("LX_BUILD_CACHE_DIR")
        .env_remove("LX_FRONTEND_CACHE_DIR")
        .env_remove("LX_CHECK_CACHE_DIR")
        .env_remove("LX_NO_CODEGEN_CACHE")
        .env_remove("LX_NO_BUILD_CACHE")
        .env_remove("LX_NO_FRONTEND_CACHE");
    c
}

fn run_ok(cmd: &mut Command, what: &str) -> Output {
    let out = cmd.output().expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "{what} 失败：\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// 生成 `--c` 产物，返回 (C 文本, stderr)。
fn emit_c(cache_root: &Path, src: &Path, out_c: &Path, trim: bool) -> (String, String) {
    let mut c = lx_cmd(cache_root);
    c.arg("build").arg(src).arg("--c").arg(out_c);
    if !trim {
        c.env("LX_NO_DEADCODE_TRIM", "1");
    }
    let out = run_ok(&mut c, "build --c");
    let text = std::fs::read_to_string(out_c).expect("读回 --c 产物失败");
    (text, String::from_utf8_lossy(&out.stderr).to_string())
}

fn run_program(cache_root: &Path, src: &Path, trim: bool) -> String {
    let mut c = lx_cmd(cache_root);
    c.arg("run").arg(src);
    if !trim {
        c.env("LX_NO_DEADCODE_TRIM", "1");
    }
    let out = run_ok(&mut c, "lx run");
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn run_program_split(cache_root: &Path, src: &Path, trim: bool) -> String {
    let mut c = lx_cmd(cache_root);
    c.arg("run").arg("--split").arg(src);
    if !trim {
        c.env("LX_NO_DEADCODE_TRIM", "1");
    }
    let out = run_ok(&mut c, "lx run --split");
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

/// 生成 `--split --emit-c` 目录：返回所有 `.c` 文件（含 `lx_rt.c`）与 stderr。
fn emit_split_c(
    cache_root: &Path,
    src: &Path,
    out_dir: &Path,
    trim: bool,
) -> (BTreeMap<String, String>, String) {
    let _ = std::fs::remove_dir_all(out_dir);
    let mut c = lx_cmd(cache_root);
    c.arg("build")
        .arg("--split")
        .arg("--c")
        .arg(out_dir)
        .arg(src)
        .env("LX_CODEGEN_CACHE_STATS", "1");
    if !trim {
        c.env("LX_NO_DEADCODE_TRIM", "1");
    }
    let out = run_ok(&mut c, "build --split --c");
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(out_dir).expect("读 split 输出目录失败") {
        let p = entry.expect("遍历 split 输出目录失败").path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.ends_with(".c") {
            let text = std::fs::read_to_string(&p).expect("读 split 单元失败");
            files.insert(name, text);
        }
    }
    (files, String::from_utf8_lossy(&out.stderr).to_string())
}

fn unit_c_names(files: &BTreeMap<String, String>) -> Vec<&str> {
    files
        .keys()
        .filter(|n| n.starts_with("u_"))
        .map(|n| n.as_str())
        .collect()
}

fn unit_c_bytes(files: &BTreeMap<String, String>) -> usize {
    files
        .iter()
        .filter(|(n, _)| n.starts_with("u_"))
        .map(|(_, t)| t.len())
        .sum()
}

#[test]
fn deadcode_trim_shrinks_hello_and_preserves_run_output() {
    let root = temp_root("hello");
    let src = root.join("hello.lx");
    std::fs::write(&src, "fn main() {\n    println(\"dce-hello\")\n}\n").unwrap();

    let (c_trim, _) = emit_c(
        &root.join("cache-trim"),
        &src,
        &root.join("hello_trim.c"),
        true,
    );
    let (c_full, _) = emit_c(
        &root.join("cache-full"),
        &src,
        &root.join("hello_full.c"),
        false,
    );

    assert!(
        c_full.contains("lx_core__net__"),
        "完整 C 应含未用 core 模块网"
    );
    assert!(
        c_full.contains("lx_core__json__"),
        "完整 C 应含未用 core 模块 json"
    );
    assert!(
        !c_trim.contains("lx_core__net__"),
        "裁剪后不应再生 core::net"
    );
    assert!(
        !c_trim.contains("lx_core__json__"),
        "裁剪后不应再生 core::json"
    );
    assert!(
        c_trim.contains("int main(int argc, char **argv)"),
        "入口 main 必须保留"
    );
    assert!(
        c_trim.contains("static void lx_main(void)"),
        "用户 main（lx_main）必须保留"
    );
    assert!(!c_trim.contains("/*@runtime-end*/"), "--c 仍应剥掉切分标记");
    assert!(
        c_trim.len() * 100 < c_full.len() * 60,
        "裁剪后 C 应明显变小：trim={} full={}",
        c_trim.len(),
        c_full.len()
    );

    let out_trim = run_program(&root.join("cache-run-trim"), &src, true);
    let out_full = run_program(&root.join("cache-run-full"), &src, false);
    assert_eq!(out_trim, "dce-hello\n");
    assert_eq!(out_trim, out_full);
}

#[test]
fn deadcode_trim_env_switch_is_part_of_codegen_cache_key() {
    let root = temp_root("cachekey");
    let src = root.join("hello.lx");
    std::fs::write(&src, "fn main() {\n    println(42)\n}\n").unwrap();
    let cache = root.join("cache");

    let (c1, _) = emit_c(&cache, &src, &root.join("a.c"), true);
    let mut c = lx_cmd(&cache);
    c.arg("build").arg(&src).arg("--c").arg(root.join("a2.c"));
    c.env("LX_CODEGEN_CACHE_STATS", "1");
    let o2 = run_ok(&mut c, "同一开关热构建");
    assert!(
        String::from_utf8_lossy(&o2.stderr).contains("codegen-cache: 1 hit, 0 miss"),
        "同源码同开关应命中缓存：{}",
        String::from_utf8_lossy(&o2.stderr)
    );
    assert_eq!(std::fs::read_to_string(root.join("a2.c")).unwrap(), c1);

    // 同一个缓存根切到关闭开关：必须 miss 并产出完整 C，不能命中裁剪版
    let (c_full, _) = emit_c(&cache, &src, &root.join("b.c"), false);
    assert!(c_full.contains("lx_core__net__"), "关闭开关应得到完整 C");
    assert!(c_full.len() > c1.len(), "完整 C 应比裁剪版大");
    assert!(!c1.contains("lx_core__net__"));
}

#[test]
fn deadcode_trim_keeps_used_helpers_and_runs_feature_program() {
    let root = temp_root("features");
    let src = root.join("features.lx");
    std::fs::write(
        &src,
        "fn create_counter(start: i32): fn mut(): i32 {\n\
             let mut count = start\n\
             return () => {\n\
                 count = count + 1\n\
                 count\n\
             }\n\
         }\n\
         fn main() {\n\
             let mut v: Vec<i32> = Vec::new()\n\
             let mut i = 0\n\
             while i < 4 {\n\
                 v.push(i * i)\n\
                 i = i + 1\n\
             }\n\
             let mut counter = create_counter(10)\n\
             println(v.len())\n\
             println(v[3])\n\
             println(counter())\n\
             println(counter())\n\
         }\n",
    )
    .unwrap();

    let (c_trim, _) = emit_c(&root.join("cache-c"), &src, &root.join("features.c"), true);
    assert!(c_trim.contains("lx_vec_"), "用到的 Vec helper 应保留");
    assert!(!c_trim.contains("lx_core__http__"), "未用 HTTP 模块应裁掉");
    let out_trim = run_program(&root.join("cache-rt"), &src, true);
    let out_full = run_program(&root.join("cache-rf"), &src, false);
    assert_eq!(out_trim, "4\n9\n11\n12\n");
    assert_eq!(out_trim, out_full);
}

#[test]
fn deadcode_trim_keeps_test_and_bench_drivers() {
    let root = temp_root("drivers");
    let tests = root.join("tests.lx");
    std::fs::write(
        &tests,
        "fn add(a: i32, b: i32): i32 {\n    a + b\n}\n\
         #[test]\nfn adds() {\n    assert_eq(add(2, 3), 5)\n}\n\
         #[test]\nfn strings() {\n    assert(\"流星\".len() == 6)\n}\n",
    )
    .unwrap();
    let run_tests = |trim: bool, tag: &str| -> String {
        let mut c = lx_cmd(&root.join(format!("cache-test-{tag}")));
        c.args(["test", tests.to_str().unwrap(), "-j", "1"]);
        if !trim {
            c.env("LX_NO_DEADCODE_TRIM", "1");
        }
        let out = run_ok(&mut c, "lx test");
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
    };
    let out_trim = run_tests(true, "trim");
    let out_full = run_tests(false, "full");
    assert!(
        out_trim.contains("adds ... ok"),
        "测试驱动缺用例：{out_trim}"
    );
    assert!(
        out_trim.contains("strings ... ok"),
        "测试驱动缺用例：{out_trim}"
    );
    assert_eq!(out_trim, out_full);

    let bench = root.join("bench.lx");
    std::fs::write(
        &bench,
        "use core::bench::Bench\n\n\
         #[bench]\nfn bench_one(b: &mut Bench) {\n\
             let _ = b.bench(\"one\", () => {\n\
                 let x = black_box(1_i64)\n\
                 x\n\
             })\n\
         }\n",
    )
    .unwrap();
    let list_benches = |trim: bool, tag: &str| -> String {
        let mut c = lx_cmd(&root.join(format!("cache-bench-{tag}")));
        c.args(["bench", bench.to_str().unwrap(), "--list"]);
        if !trim {
            c.env("LX_NO_DEADCODE_TRIM", "1");
        }
        let out = run_ok(&mut c, "lx bench --list");
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
    };
    let list_trim = list_benches(true, "trim");
    let list_full = list_benches(false, "full");
    assert_eq!(list_trim, list_full);
    assert!(
        list_trim.contains("bench_one"),
        "bench 驱动缺基准：{list_trim}"
    );
}

#[test]
fn split_trim_drops_unused_core_units_and_preserves_output() {
    let root = temp_root("split-hello");
    let src = root.join("hello.lx");
    std::fs::write(
        &src,
        "fn main() {\n\
             println(\"dce-split\")\n\
             let mut v: Vec<i32> = Vec::new()\n\
             v.push(7)\n\
             println(v[0])\n\
         }\n",
    )
    .unwrap();
    let (trim_files, _) = emit_split_c(&root.join("cache-t"), &src, &root.join("c-t"), true);
    let (full_files, _) = emit_split_c(&root.join("cache-f"), &src, &root.join("c-f"), false);

    let trim_units = unit_c_names(&trim_files);
    let full_units = unit_c_names(&full_files);
    assert!(
        full_files.contains_key("u_core__net.c") && full_files.contains_key("u_core__json.c"),
        "完整 split 产物应含未用 core 单元：{full_units:?}"
    );
    assert!(trim_files.contains_key("lx_rt.c"));
    assert!(trim_files.contains_key("u_entry.c"));
    assert!(trim_files.contains_key("u_root.c"));
    assert!(
        !trim_files.contains_key("u_core__net.c"),
        "未用 core::net 整单元应被淘汰：{trim_units:?}"
    );
    assert!(
        !trim_files.contains_key("u_core__json.c"),
        "未用 core::json 整单元应被淘汰：{trim_units:?}"
    );
    assert!(
        trim_units.len() * 3 < full_units.len(),
        "应淘汰大部分未用单元：trim={trim_units:?} full={full_units:?}"
    );
    // 保留的单元文本一字不改（跨程序 .o 缓存键不变）
    for name in &trim_units {
        assert_eq!(
            trim_files.get(*name),
            full_files.get(*name),
            "保留单元 `{name}` 文本应与完整版一致"
        );
    }
    let trim_bytes = unit_c_bytes(&trim_files);
    let full_bytes = unit_c_bytes(&full_files);
    assert!(
        trim_bytes * 10 < full_bytes * 3,
        "裁剪后单元 C 总量应明显变小：trim={trim_bytes} full={full_bytes}"
    );

    let plain = run_program(&root.join("cache-run-plain"), &src, true);
    let split_trim = run_program_split(&root.join("cache-run-ts"), &src, true);
    let split_full = run_program_split(&root.join("cache-run-fs"), &src, false);
    assert_eq!(plain, "dce-split\n7\n");
    assert_eq!(split_trim, plain);
    assert_eq!(split_full, plain);
}

#[test]
fn split_trim_env_switch_is_part_of_codegen_cache_key() {
    let root = temp_root("split-cachekey");
    let src = root.join("hello.lx");
    std::fs::write(&src, "fn main() {\n    println(42)\n}\n").unwrap();
    let cache = root.join("cache");

    let (files_a, err_a) = emit_split_c(&cache, &src, &root.join("a"), true);
    assert!(
        err_a.contains("codegen-cache: 0 hit, 1 miss"),
        "首次应 miss：{err_a}"
    );
    let (files_b, err_b) = emit_split_c(&cache, &src, &root.join("b"), true);
    assert!(
        err_b.contains("codegen-cache: 1 hit, 0 miss"),
        "同源码同开关应命中 split 缓存：{err_b}"
    );
    assert_eq!(files_a, files_b);

    // 同一个缓存根切到关闭开关：必须 miss 并产出完整单元集合，不能命中裁剪版
    let (files_full, err_full) = emit_split_c(&cache, &src, &root.join("full"), false);
    assert!(
        err_full.contains("codegen-cache: 0 hit, 1 miss"),
        "切开关应 miss：{err_full}"
    );
    assert!(files_full.contains_key("u_core__net.c"));
    assert!(!files_a.contains_key("u_core__net.c"));
    assert_ne!(files_a, files_full);

    let (files_c, err_c) = emit_split_c(&cache, &src, &root.join("c"), true);
    assert!(
        err_c.contains("codegen-cache: 1 hit, 0 miss"),
        "切回默认应命中裁剪版：{err_c}"
    );
    assert_eq!(files_a, files_c);
}

#[test]
fn split_trim_keeps_used_modules_globals_and_closures() {
    let root = temp_root("split-multi");
    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("sub")).expect("建工程目录失败");
    std::fs::write(
        proj.join("main.lx"),
        "use @util::shout\nuse @util::bump\nuse @sub::calc::add\n\n\
         fn main() {\n\
             println(shout(\"  hi  \"))\n\
             println(bump())\n\
             println(bump())\n\
             println(add(2, 3))\n\
             let g = (x: i32) => x + 1\n\
             println(g(4))\n\
         }\n",
    )
    .expect("写 main.lx 失败");
    std::fs::write(
        proj.join("util.lx"),
        "pub let mut count: i32 = 10\n\n\
         pub fn shout(s: str): str {\n\
             return s.trim().to_upper()\n\
         }\n\n\
         pub fn bump(): i32 {\n\
             count = count + 1\n\
             count\n\
         }\n",
    )
    .expect("写 util.lx 失败");
    std::fs::write(
        proj.join("sub").join("calc.lx"),
        "pub fn add(a: i64, b: i64): i64 {\n    return a + b\n}\n",
    )
    .expect("写 calc.lx 失败");
    let main = proj.join("main.lx");

    let (files, _) = emit_split_c(&root.join("cache-c"), &main, &root.join("c"), true);
    let names = unit_c_names(&files);
    assert!(
        names.iter().any(|n| n.starts_with("u_util")),
        "用到 util 模块单元应保留：{names:?}"
    );
    assert!(
        names.iter().any(|n| n.starts_with("u_sub")),
        "用到子模块单元应保留：{names:?}"
    );
    assert!(!files.contains_key("u_core__net.c"));
    assert!(!files.contains_key("u_core__http.c"));

    let plain = run_program(&root.join("cache-plain"), &main, true);
    let split_trim = run_program_split(&root.join("cache-split"), &main, true);
    assert_eq!(plain, "HI\n11\n12\n5\n5\n");
    assert_eq!(split_trim, plain);
}
