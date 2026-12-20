//! 数组是值（§4.1）：返回值、整体赋值、`if`/`match`/块/`loop` 的值、
//! 元组元素、结构体字段、闭包返回、泛型原样返回、`spawn_thread` 结果。
//!
//! 修之前 `CTy::Array.c()` 丢掉维度：函数声明成元素类型却 `return
//! ((T[n]){...})`，调用点 `memcpy(dst, f(), ...)` 把数组当指针；`lx check`
//! 绿而 `lx run` 挂在 cc（`initializing 'int32_t' with 'int32_t[2]'`、
//! `array type ... is not assignable`）。现在数组值经包装 struct 按值返回，
//! 整体拷贝一律 memcpy。
//!
//! 用例本体在 `tests/core/array_value.lx`，走 `lx run`（用户日常路径）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn emit_c(entry: &PathBuf, tag: &str) -> String {
    let c_path = std::env::temp_dir().join(format!("lx-arrayval-{tag}-{}.c", std::process::id()));
    let _ = std::fs::remove_file(&c_path);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&c_path)
        .output()
        .expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("读不到 --emit-c 产物");
    let _ = std::fs::remove_file(&c_path);
    c
}

/// `lx run` 的真实输出：十二种数组值位置逐行断言。
#[test]
fn array_value_matches_expectation() {
    let entry = repo_root().join("tests/core/array_value.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
6
24
2
12
6
7
16
9
4
12
13
18
";
    assert_eq!(stdout, want);
}

/// 生成的 C：数组返回值必须是包装 struct，不能把数组当值发出去。
#[test]
fn array_value_lowers_to_wrapper_struct() {
    let entry = repo_root().join("tests/core/array_value.lx");
    let c = emit_c(&entry, "wrapper");

    // 包装 struct 按值返回，函数原型/定义的返回类型都是它
    assert!(
        c.contains("typedef struct lx_retarr_3_i32 { int32_t a[3]; } lx_retarr_3_i32;"),
        "缺少数组返回包装 struct：{c}"
    );
    assert!(
        c.contains("lx_retarr_3_i32 lx_make("),
        "函数返回类型没有用包装 struct：{c}"
    );
    // 绝不能出现「返回数组字面量的元素类型函数」
    assert!(!c.contains("int32_t lx_make("), "函数仍按元素类型声明：{c}");
    assert!(
        !c.contains("return ((int32_t[3])"),
        "仍把数组当返回值发出：{c}"
    );
    // 整体赋值走 memcpy，不写成 C 数组赋值
    assert!(
        c.contains("memcpy(v_c, ") && !c.contains("v_c = make") && !c.contains("v_c = lx_make"),
        "数组整体赋值没有走 memcpy：{c}"
    );
    // 数组值借包装 struct 右值的 `.a` 交出：GCC 在 `-O1` 起会弄丢「以数组为值」
    // 的 GNU 语句表达式（clang 正常），所以不能退回 `({ W _ar = x; _ar.a; })`
    assert!(
        c.contains("(lx_make(1)).a"),
        "调用点没有走包装 struct 右值 `.a`：{c}"
    );
}

/// `?` 与 `task_group` 交出数组值：同样走包装 struct 右值 `.a`，运行期结果正确。
/// 调了整个 codegen 的数组收尾路径（GCC ubuntu CI 上才会暴露数组值语句表达式问题）。
#[test]
fn array_value_try_and_task_group() {
    let dir = std::env::temp_dir().join(format!("lx-arrayval-tg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("try_tg.lx");
    std::fs::write(
        &path,
        "fn pick(x: Option<[i32; 3]>): Option<[i32; 3]> {\n\
             let v = x?\n\
             Option::Some(v)\n\
         }\n\
         fn main() {\n\
             let a = pick(Option::Some([1, 2, 3]))\n\
             match a {\n\
                 Option::Some(v) => println(v[1]),\n\
                 Option::None => println(0),\n\
             }\n\
             let b = task_group {\n\
                 [4, 5, 6]\n\
             }\n\
             println(b[2])\n\
         }\n",
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&path)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "2\n6\n");
}

/// 数组整体是纯数据：拷贝后改原数组不影响副本（值语义）。
#[test]
fn array_value_copies_on_assign() {
    let dir = std::env::temp_dir().join(format!("lx-arrayval-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("copy.lx");
    std::fs::write(
        &path,
        "fn make(n: i32): [i32; 2] {\n    [n, n]\n}\n\
fn main() {\n    let mut a = make(1)\n    let b = a\n    a[0] = 9\n    println(b[0])\n}\n",
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&path)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "1\n", "数组赋值不是拷贝语义");
}
