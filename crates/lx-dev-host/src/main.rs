//! `lx-dev-host`：加载热模块并托管平台窗口；热模块使用 lxui 统一运行时，
//! 宿主拥有窗口/事件循环/帧缓冲，模块切换时窗口与状态保持。

use lx_dev_host::{window_supported, HotModule, HotWindowHost};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn usage() -> &'static str {
    "用法: lx-dev-host <热模块.dylib|.so> [--title <标题>] [--width <宽>] [--height <高>] [--smoke-ms <毫秒>]\n\
     说明：带窗口后端时（当前 macOS）打开窗口运行热模块；--smoke-ms 到点自动退出用于冒烟；\n\
     其他平台仅校验加载并打印 ABI。\n"
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut path: Option<PathBuf> = None;
    let mut title = "lxui".to_string();
    let mut width = 800i32;
    let mut height = 600i32;
    let mut smoke_ms: Option<u64> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{}", usage());
                return;
            }
            "--title" => {
                let Some(v) = args.next() else {
                    eprintln!("error: `--title` 需要参数");
                    std::process::exit(2);
                };
                title = v;
            }
            "--smoke-ms" => {
                let Some(v) = args.next() else {
                    eprintln!("error: `--smoke-ms` 需要参数");
                    std::process::exit(2);
                };
                let Ok(n) = v.parse::<u64>() else {
                    eprintln!("error: `--smoke-ms` 需要正整数");
                    std::process::exit(2);
                };
                smoke_ms = Some(n);
            }
            "--width" | "--height" => {
                let Some(v) = args.next() else {
                    eprintln!("error: `{a}` 需要参数");
                    std::process::exit(2);
                };
                let Ok(n) = v.parse::<i32>() else {
                    eprintln!("error: `{a}` 需要正整数");
                    std::process::exit(2);
                };
                if a == "--width" {
                    width = n.max(1);
                } else {
                    height = n.max(1);
                }
            }
            other if other.starts_with('-') => {
                eprintln!("error: 未知选项 `{other}`\n{}", usage());
                std::process::exit(2);
            }
            other => {
                if path.is_some() {
                    eprintln!("error: 一次只接受一个热模块路径\n{}", usage());
                    std::process::exit(2);
                }
                path = Some(PathBuf::from(other));
            }
        }
    }
    let Some(path) = path else {
        eprint!("{}", usage());
        std::process::exit(2);
    };
    if window_supported() {
        match HotWindowHost::open(&path, &title, width, height) {
            Ok(mut host) => {
                let res = if let Some(ms) = smoke_ms {
                    let start = Instant::now();
                    let limit = Duration::from_millis(ms);
                    let mut out = Ok(());
                    loop {
                        match host.pump_once(16) {
                            Ok(true) => break,
                            Ok(false) => {}
                            Err(e) => {
                                out = Err(e);
                                break;
                            }
                        }
                        if start.elapsed() >= limit {
                            break;
                        }
                    }
                    if out.is_ok() {
                        println!("lx-dev-host: smoke ok");
                    }
                    out
                } else {
                    host.run_loop(16)
                };
                if let Err(e) = res {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    match HotModule::load(&path) {
        Ok(m) => {
            println!(
                "lx-dev-host: 已加载热模块 {} (HotApp ABI v{})",
                m.path().display(),
                m.abi_version()
            );
            m.retire(false);
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
