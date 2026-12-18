//! `lx new`：生成一个最小可跑的包骨架（C17.3）。
//!
//! 一个 lx 包 = 一个目录 + `lx.toml`（`[package] name/version`）+ 源码：
//!
//! - 默认生成**可执行程序**：`main.lx`，`lx run main.lx` 直接能跑；
//! - `--lib` 生成**库包**：`lib.lx`，别的包用 `[deps] alias = "../dir"` 引用它，
//!   从 `lib.lx` 开始读模块。
//!
//! 顺手把 `version` 写上：被依赖时别人可以写 `{ path, version }`，不会一上来就
//! 因为「依赖没写版本」报 LX0292。

use crate::manifest;

/// 返回进程退出码（0 成功，2 用法/IO 错误）。
pub fn run(args: &[String]) -> u8 {
    let mut lib = false;
    let mut name: Option<String> = None;
    let mut dir: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--lib" => lib = true,
            "--bin" => lib = false,
            "--name" => {
                i += 1;
                match args.get(i) {
                    Some(v) => name = Some(v.clone()),
                    None => {
                        eprintln!("error: `--name` 需要一个包名");
                        return 2;
                    }
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`");
                return 2;
            }
            other => {
                if dir.is_some() {
                    eprintln!("error: `lx new` 只接受一个目录");
                    return 2;
                }
                dir = Some(other.to_string());
            }
        }
        i += 1;
    }
    let Some(dir) = dir else {
        eprintln!("error: 用法：lx new <目录> [--lib] [--name <包名>]");
        return 2;
    };

    let pkg = match name {
        Some(n) => n,
        None => match dir.rsplit('/').next() {
            Some(base) if !base.is_empty() => base.to_string(),
            _ => {
                eprintln!("error: 无法从目录名推断包名，请用 `--name` 指定");
                return 2;
            }
        },
    };
    // 包名要能被 `use` 里的路径段、C 符号 mangle 用，所以必须是合法标识符。
    // 目录常带 `-`（`my-tool`），直接换成 `_` 而不是报错。
    let pkg = pkg.replace('-', "_");
    if !manifest::is_valid_package_name(&pkg) {
        eprintln!(
            "error: 包名 `{pkg}` 不是合法标识符（字母或 `_` 开头，只含字母/数字/`_`，且不含 `__`）；用 `--name` 换一个"
        );
        return 2;
    }

    // 已有内容就不动：宁可让用户自己删，也不覆盖别人的东西
    if let Ok(mut rd) = std::fs::read_dir(&dir) {
        if rd.next().is_some() {
            eprintln!("error: 目录 `{dir}` 已存在且非空，换个名字或先清空");
            return 2;
        }
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("error: 无法创建目录 `{dir}`：{e}");
        return 2;
    }

    let toml = if lib {
        format!(
            "[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\nkind = \"lib\"\n\n[deps]\n# 依赖写在这里：别名 = \"相对路径\"\n# 要求版本时写：别名 = {{ path = \"../其他包\", version = \"^0.1\" }}\n# git 仓库依赖：别名 = {{ git = \"https://…\", branch = \"main\" }}\n"
        )
    } else {
        format!(
            "[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\nkind = \"bin\"\n\n[[bin]]\nname = \"{pkg}\"\npath = \"main.lx\"\n\n[deps]\n# 依赖写在这里：别名 = \"相对路径\"\n# 要求版本时写：别名 = {{ path = \"../其他包\", version = \"^0.1\" }}\n# git 仓库依赖：别名 = {{ git = \"https://…\", branch = \"main\" }}\n"
        )
    };
    let src = if lib {
        format!(
            "//! `{pkg}` 的根模块：别的包写 `{pkg}::greet(...)` 时，符号都从这里开始找。\n//!\n//! 需要子模块就加 `{pkg}/xxx.lx`（模块键 `{pkg}::xxx`），用 `@xxx::…` 引用；\n//! `lx doc .` 会把 `///` 注释整理成手册。\n\n/// 打招呼。\npub fn greet(who: str): str {{\n    \"hello, \" + who\n}}\n"
        )
    } else {
        format!(
            "//! `{pkg}` 的可执行入口；`lx doc .` 会把这个文件也收进手册。\n\nfn main() {{\n    println(\"hello from {pkg}\")\n}}\n"
        )
    };
    let (file, src) = if lib {
        ("lib.lx", src)
    } else {
        ("main.lx", src)
    };

    for (name, body) in [("lx.toml", toml.as_str()), (file, src.as_str())] {
        let path = crate::paths::join(&dir, name);
        if let Err(e) = std::fs::write(&path, body) {
            eprintln!("error: 无法写入 `{path}`：{e}");
            return 2;
        }
    }

    println!("已创建{} `{pkg}`：", if lib { "库包" } else { "可执行包" });
    println!("  {dir}/lx.toml");
    println!("  {dir}/{file}");
    if lib {
        println!("下一步：在别的包的 lx.toml 里写 `{pkg} = \"../{dir}\"`，再用 `{pkg}::greet`。");
    } else {
        println!("下一步：cd {dir} && lx run（lx.toml 里已登记入口 {file}）");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lx-new-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.to_string_lossy().to_string()
    }

    #[test]
    fn creates_bin_package() {
        let root = scratch("bin");
        let dir = format!("{root}/hello");
        assert_eq!(run(&[dir.clone()]), 0);
        let toml = std::fs::read_to_string(format!("{dir}/lx.toml")).unwrap();
        assert!(toml.contains("name = \"hello\""), "{toml}");
        assert!(toml.contains("version = \"0.1.0\""), "{toml}");
        assert!(toml.contains("kind = \"bin\""), "{toml}");
        assert!(toml.contains("[[bin]]"), "{toml}");
        assert!(toml.contains("path = \"main.lx\""), "{toml}");
        let main = std::fs::read_to_string(format!("{dir}/main.lx")).unwrap();
        assert!(main.contains("fn main"), "{main}");
    }

    #[test]
    fn creates_lib_package_and_sanitizes_dash() {
        let root = scratch("lib");
        let dir = format!("{root}/my-lib");
        assert_eq!(run(&[dir.clone(), "--lib".into()]), 0);
        let toml = std::fs::read_to_string(format!("{dir}/lx.toml")).unwrap();
        assert!(toml.contains("name = \"my_lib\""), "{toml}");
        assert!(toml.contains("kind = \"lib\""), "{toml}");
        assert!(!toml.contains("[[bin]]"), "{toml}");
        let lib = std::fs::read_to_string(format!("{dir}/lib.lx")).unwrap();
        assert!(lib.contains("pub fn greet"), "{lib}");
        assert!(!std::path::Path::new(&format!("{dir}/main.lx")).exists());
    }

    #[test]
    fn refuses_non_empty_dir() {
        let root = scratch("busy");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(format!("{root}/keep.txt"), "x").unwrap();
        assert_eq!(run(&[root.clone()]), 2);
        assert!(std::path::Path::new(&format!("{root}/keep.txt")).exists());
    }

    #[test]
    fn rejects_bad_name() {
        let root = scratch("bad");
        assert_eq!(run(&[format!("{root}/1bad")]), 2);
    }
}
