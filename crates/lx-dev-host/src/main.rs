//! `lx-dev-host` 初始宿主入口：加载热模块并校验 ABI / 打印快照信息。
//! 窗口、事件循环与送显将在 lxui 统一运行时接入后补齐。

use lx_dev_host::HotModule;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("用法: lx-dev-host <热模块.dylib|.so>");
        std::process::exit(2);
    };
    let path = PathBuf::from(path);
    match HotModule::load(&path) {
        Ok(m) => {
            println!(
                "lx-dev-host: 已加载热模块 {} (HotApp ABI v{})",
                m.path().display(),
                m.abi_version()
            );
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
