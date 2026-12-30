// SocketOptions + bind_with_options 集成测试：sync/async TCP/UDP 监听器在 bind 前设置
// SO_REUSEADDR/SO_REUSEPORT；Windows 明确拒绝 reuse_port。
#![allow(non_snake_case)]

use std::process::Command;

fn run_script(name: &str, src: &str) -> (String, String, i32) {
    let p = std::env::temp_dir().join(format!("lx-netopts-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(["run", p.to_str().unwrap()])
        .output()
        .expect("启动 lx");
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn socket_options_bind_with_options_reuse_port_posix() {
    if cfg!(windows) {
        return;
    }
    let src = r#"use core::net::AsyncTcpListener
use core::net::AsyncUdpSocket
use core::net::SocketOptions
use core::net::TcpListener
use core::net::UdpSocket

async fn main(): () raise str {
    let def = SocketOptions::new()
    println("default " + to_string(def.reuse_addr) + " " + to_string(def.reuse_port))

    let opts = SocketOptions { reuse_addr: true, reuse_port: true }
    let mut t1 = TcpListener::bind_with_options("127.0.0.1", 0, opts)
    let tp = t1.local_port()
    let t2 = TcpListener::bind_with_options("127.0.0.1", tp, opts)
    let mut t2m = t2
    println("tcp_reuse_port " + to_string(t2m.local_port() == tp))
    t2m.close()
    t1.close()

    let mut u1 = UdpSocket::bind_with_options("127.0.0.1", 0, opts)
    let up = u1.local_port()
    let u2 = UdpSocket::bind_with_options("127.0.0.1", up, opts)
    let mut u2m = u2
    println("udp_reuse_port " + to_string(u2m.local_port() == up))
    u2m.close()
    u1.close()

    let a1 = AsyncTcpListener::bind_with_options("127.0.0.1", 0, opts).await
    let mut at1 = a1
    let atp = at1.local_port()
    let a2 = AsyncTcpListener::bind_with_options("127.0.0.1", atp, opts).await
    let mut at2 = a2
    println("async_tcp_reuse_port " + to_string(at2.local_port() == atp))
    at2.close()
    at1.close()

    let au1 = AsyncUdpSocket::bind_with_options("127.0.0.1", 0, opts).await
    let mut au1m = au1
    let aup = au1m.local_port()
    let au2 = AsyncUdpSocket::bind_with_options("127.0.0.1", aup, opts).await
    let mut au2m = au2
    println("async_udp_reuse_port " + to_string(au2m.local_port() == aup))
    au2m.close()
    au1m.close()
    ()
}
"#;
    let (out, err, rc) = run_script("posix.lx", src);
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "default true false\ntcp_reuse_port true\nudp_reuse_port true\nasync_tcp_reuse_port true\nasync_udp_reuse_port true\n"
    );
}

#[test]
fn socket_options_bind_with_options_windows_rejects_reuse_port() {
    if !cfg!(windows) {
        return;
    }
    let src = r#"use core::net::AsyncTcpListener
use core::net::AsyncUdpSocket
use core::net::SocketOptions
use core::net::TcpListener
use core::net::UdpSocket

async fn main(): () raise str {
    let bad = SocketOptions { reuse_addr: true, reuse_port: true }
    let r1: TcpListener? = TcpListener::bind_with_options("127.0.0.1", 0, bad) or { println("tcp_err " + to_string(e.contains("reuse_port"))); None }
    if r1.is_some() { println("tcp_unexpected") }
    let r2: UdpSocket? = UdpSocket::bind_with_options("127.0.0.1", 0, bad) or { println("udp_err " + to_string(e.contains("reuse_port"))); None }
    if r2.is_some() { println("udp_unexpected") }
    let r3: AsyncTcpListener? = AsyncTcpListener::bind_with_options("127.0.0.1", 0, bad).await or { println("async_tcp_err " + to_string(e.contains("reuse_port"))); None }
    if r3.is_some() { println("async_tcp_unexpected") }
    let r4: AsyncUdpSocket? = AsyncUdpSocket::bind_with_options("127.0.0.1", 0, bad).await or { println("async_udp_err " + to_string(e.contains("reuse_port"))); None }
    if r4.is_some() { println("async_udp_unexpected") }

    let ok = SocketOptions { reuse_addr: true, reuse_port: false }
    let mut t = TcpListener::bind_with_options("127.0.0.1", 0, ok)
    println("tcp_ok " + to_string(t.local_port() > 0))
    t.close()
    let mut u = UdpSocket::bind_with_options("127.0.0.1", 0, ok)
    println("udp_ok " + to_string(u.local_port() > 0))
    u.close()
    let a = AsyncTcpListener::bind_with_options("127.0.0.1", 0, ok).await
    let mut at = a
    println("async_tcp_ok " + to_string(at.local_port() > 0))
    at.close()
    let au = AsyncUdpSocket::bind_with_options("127.0.0.1", 0, ok).await
    let mut au1 = au
    println("async_udp_ok " + to_string(au1.local_port() > 0))
    au1.close()
    ()
}
"#;
    let (out, err, rc) = run_script("windows.lx", src);
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "tcp_err true\nudp_err true\nasync_tcp_err true\nasync_udp_err true\ntcp_ok true\nudp_ok true\nasync_tcp_ok true\nasync_udp_ok true\n"
    );
}
