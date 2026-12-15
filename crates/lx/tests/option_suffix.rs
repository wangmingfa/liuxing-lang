//! `T?` 后缀糖（`Option<T>` 的等价写法）端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/option_suffix.lx`：各类型位置都归一成 Option 并正常执行
//! - `lx fmt` 保留 `T?` 不展开、`?` 前不留空格、幂等
//! - 连续 `i32??` 报 LX1006，文案引导写 `Option<Option<T>>`
//! - 优先级口径锁：`&i32?` = `&Option<i32>`、`fn(): i32?` = 返回 Option 的函数
//! - `lx doc` 按归一后的类型渲染（显示 `Option<str>`）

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
    let path = std::env::temp_dir().join(format!("lx-optsuffix-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn t_question_sugar_runs_like_option() {
    let entry = repo_root().join("tests/core/option_suffix.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout, "20\ntrue\n1\n0\nhi\n0\n0\n2\n3\n7\n5\n9\n42\ntrue\n10\n12\ntrue\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn ref_builtin_methods_on_option_and_result_run() {
    // sema 目前只放行按值读的这几个内建方法（`unwrap_or_else`/`ok`/`err` 仍被移动检查拒），
    // 这里锁住放行路径在 codegen 侧确实按解引用后的值生成。
    let path = write_temp(
        "refmeth",
        "fn main() {\n\
             let o: Option<i32> = Option::Some(5)\n\
             let ro: &Option<i32> = &o\n\
             println(ro.is_some())\n\
             println(ro.is_none())\n\
             println(ro.unwrap_or(0))\n\
             let n: Option<i32> = Option::None\n\
             let rn: &Option<i32> = &n\n\
             println(rn.is_none())\n\
             println(rn.unwrap_or(9))\n\
             let r: Result<i32, str> = Result::Ok(7)\n\
             let rr: &Result<i32, str> = &r\n\
             println(rr.is_ok())\n\
             println(rr.is_err())\n\
             println(rr.unwrap_or(0))\n\
             let e: Result<i32, str> = Result::Err(\"x\")\n\
             let re: &Result<i32, str> = &e\n\
             println(re.is_err())\n\
             println(re.unwrap_or(9))\n\
         }\n",
    );
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout, "true\nfalse\n5\ntrue\n9\ntrue\nfalse\n7\ntrue\n9\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn array_payload_in_option_constructs_matches_and_rejects_consuming_methods() {
    let ok = write_temp(
        "arr_opt",
        "struct S { a: [i32; 3] }\n\
         fn main() {\n\
             let opt: [i32; 3]? = Option::Some([1, 2, 3])\n\
             let hit = match opt {\n\
                 Option::Some(v) => v[1],\n\
                 Option::None => -1,\n\
             }\n\
             println(hit)\n\
             println(opt.is_none())\n\
             let base: [i32; 3] = [4, 5, 6]\n\
             let other: [i32; 3]? = Option::Some(base)\n\
             match other {\n\
                 Option::Some(v) => println(v[2]),\n\
                 Option::None => println(-1),\n\
             }\n\
             let s = S { a: [7, 8, 9] }\n\
             let b = s.a\n\
             let c = b\n\
             println(c[0])\n\
             match s {\n\
                 S { a } => println(a[2]),\n\
             }\n\
         }\n",
    );
    let out = run_lx(&["run", ok.to_str().unwrap()]);
    let _ = std::fs::remove_file(&ok);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "2\nfalse\n6\n7\n9\n", "stderr:\n{stderr}");

    // 会把载荷复制进临时量的内建方法明确拒绝，而不是产出非法 C
    let bad = write_temp(
        "arr_opt_bad",
        "fn main() {\n    let opt: [i32; 3]? = Option::Some([1, 2, 3])\n    let x = opt.unwrap_or([0, 0, 0])\n    println(x[0])\n}\n",
    );
    let out = run_lx(&["run", bad.to_str().unwrap()]);
    let _ = std::fs::remove_file(&bad);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr：{stderr}");
    assert!(
        stderr.contains("LX0251") && stderr.contains("定长数组作为 `Option` 载荷暂不支持"),
        "stderr：{stderr}"
    );
}

#[test]
fn fmt_keeps_question_suffix() {
    let path = write_temp(
        "fmt",
        "fn head( s : str ) : str? {   Option::Some(s) }\n\
         struct E{name:str?,tags:Vec<str?>}\n\
         fn cb(f:fn():i32?):(fn():i32)?{Option::Some(f)}\n",
    );
    let first = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(
        first.status.success(),
        "fmt 失败：{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let once = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        once,
        "fn head(s: str): str? { Option::Some(s) }\n\
         struct E { name: str?, tags: Vec<str?> }\n\
         fn cb(f: fn(): i32?): (fn(): i32)? { Option::Some(f) }\n"
    );
    assert!(!once.contains("Option<"), "fmt 不能把糖展开：{once}");

    let second = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(second.status.success(), "fmt 应幂等成功");
    let twice = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(once, twice, "fmt 应幂等");
}

#[test]
fn double_question_in_type_is_rejected() {
    let path = write_temp("double", "fn f(): i32?? { Option::None }\nfn main() {}\n");
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(1), "连续 `??` 应报语法错误");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("LX1006"), "stderr：{stderr}");
    assert!(
        stderr.contains("Option<Option<T>>"),
        "文案要引导写两层：{stderr}"
    );
}

#[test]
fn precedence_binds_to_nearest_type() {
    let ok = write_temp(
        "prio_ok",
        "fn main() {\n\
             let opt: Option<i32> = Option::Some(5)\n\
             let r: &i32? = &opt\n\
             let n = 6\n\
             // `or` 12-15 起是关键字（`expr or { }`），不能再当绑定名
             let alt: (&i32)? = Option::Some(&n)\n\
             let f: fn(): i32? = () => Option::Some(1)\n\
             let g: (fn(): i32)? = Option::Some(() => 2)\n\
             println(r.is_some())\n\
             println(alt.is_some())\n\
             println(f().unwrap_or(0))\n\
             match g {\n\
                 Option::Some(h) => println(h()),\n\
                 Option::None => println(-1),\n\
             }\n\
         }\n",
    );
    let out = run_lx(&["check", ok.to_str().unwrap()]);
    let _ = std::fs::remove_file(&ok);
    assert!(
        out.status.success(),
        "`&i32?` 应是 `&Option<i32>`、`fn(): i32?` 应是返回 Option：{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // `&i32?` 不是 `&i32`
    let bad_ref = write_temp(
        "prio_ref",
        "fn main() {\n    let n = 5\n    let bad: &i32? = &n\n}\n",
    );
    let out = run_lx(&["check", bad_ref.to_str().unwrap()]);
    let _ = std::fs::remove_file(&bad_ref);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr：{stderr}");
    assert!(
        stderr.contains("&Option<i32>"),
        "反例应说明期望是 &Option<i32>：{stderr}"
    );

    // `fn(): i32?` 的 `?` 在返回类型上，不是 Option<fn>
    let bad_fn = write_temp(
        "prio_fn",
        "fn main() {\n    let bad: fn(): i32? = () => 1\n}\n",
    );
    let out = run_lx(&["check", bad_fn.to_str().unwrap()]);
    let _ = std::fs::remove_file(&bad_fn);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr：{stderr}");
    assert!(
        stderr.contains("Option<i32>"),
        "反例应说明返回类型是 Option<i32>：{stderr}"
    );
}

#[test]
fn doc_renders_expanded_option() {
    let path = write_temp(
        "doc",
        "/// 取第一个。\npub fn head(s: str): str? {\n    Option::Some(s)\n}\n",
    );
    let out = run_lx(&["doc", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("### pub fn head(s: str): Option<str>"),
        "手册按归一后的类型渲染：{stdout}"
    );
}
