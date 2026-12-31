//! 把宿主侧平台窗口层（packages/lxpf/ffi/platform.c）静态编译进 lx-dev-host：
//! 热模块以 `-fvisibility=hidden` 编译，平台符号不导出，所以窗口必须由宿主自己拥有；
//! 目前 macOS 实现真实 Cocoa 窗口，其他平台由 Rust stub 返回无窗口。

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../packages/lxpf/ffi/platform.c");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "macos" {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let src = PathBuf::from(manifest_dir).join("../../packages/lxpf/ffi/platform.c");
    let obj = out.join("lxpf_platform.o");
    let lib = out.join("liblxpf_platform.a");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let status = Command::new(&cc)
        .args(["-std=c99", "-O2", "-c"])
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .expect("无法启动 C 编译器编译 platform.c");
    assert!(status.success(), "编译 platform.c 失败");
    let ar = std::env::var("AR").unwrap_or_else(|_| "ar".to_string());
    let status = Command::new(&ar)
        .arg("rcs")
        .arg(&lib)
        .arg(&obj)
        .status()
        .expect("无法启动 ar 打包 platform.o");
    assert!(status.success(), "打包 platform.o 失败");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=lxpf_platform");
    for fw in ["Cocoa", "ApplicationServices", "CoreText"] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
}
