// core::net socket 选项集成测试：TcpStream::set_nodelay / set_keepalive / peer_port、
// TcpListener::set_timeout（accept 超时返回 "timeout" 且监听器可继续 accept，0 恢复阻塞）、
// AsyncTcpStream::set_nodelay / peer_port。全部走真实 `lx run`，只用本地回环。
#![allow(non_snake_case)]

use std::io::Write as _;
use std::net::TcpListener;
use std::process::Command;
use std::sync::atomic::{AtomicU16, Ordering};
use std::thread;
use std::time::Duration;

static NEXT_TEST_PORT: AtomicU16 = AtomicU16::new(28000);

fn bind_test_listener() -> TcpListener {
    loop {
        let port = NEXT_TEST_PORT.fetch_add(1, Ordering::SeqCst);
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            return listener;
        }
    }
}

fn lx(args: &[&str]) -> (String, String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx");
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

fn run_script(name: &str, src: &str, args: &[&str]) -> (String, String, i32) {
    let p = std::env::temp_dir().join(format!("lx-netopt-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    let mut argv = vec!["run", p.to_str().unwrap(), "--"];
    argv.extend_from_slice(args);
    lx(&argv)
}

/// TcpListener::set_timeout：连续两次 accept 超时都返回 "timeout"，监听器仍可继续用；
/// set_timeout(0) 清掉超时后恢复阻塞，能接上后到的连接。
#[test]
fn listener_accept_timeout_keeps_listener_and_zero_resets() {
    let src = r#"use core::net::TcpListener
use core::net::TcpStream

fn clientOnce(port: i32): Result<(), str> {
    let c = TcpStream::connect("127.0.0.1", port)
    let mut s = c?
    defer s.close()
    let msg = "hi".to_bytes()
    let r = s.send(&msg[..])
    r?
    Result::Ok(())
}

fn main() {
    let b = TcpListener::bind("127.0.0.1", 0)
    let mut l: TcpListener = match b {
        Result::Ok(lv) => lv,
        Result::Err(m) => {
            println("bind err " + m)
            return
        },
    }
    let lp: i32 = match l.local_port() {
        Result::Ok(pv) => pv,
        Result::Err(m) => {
            println("port err " + m)
            return
        },
    }
    match l.set_timeout(60) {
        Result::Ok(_) => println("set ok"),
        Result::Err(m) => println("set err " + m),
    }
    match l.accept() {
        Result::Ok(_) => println("unexpected accept"),
        Result::Err(m) => println("t1 " + m),
    }
    match l.accept() {
        Result::Ok(_) => println("unexpected accept"),
        Result::Err(m) => println("t2 " + m),
    }
    match l.set_timeout(0) {
        Result::Ok(_) => println("zero ok"),
        Result::Err(m) => println("zero err " + m),
    }
    let h = spawn_thread { clientOnce(lp) }
    match l.accept() {
        Result::Ok(cv) => {
            let mut conn: TcpStream = cv
            let clp: i32 = match conn.local_port() {
                Result::Ok(x1) => x1,
                Result::Err(m) => {
                    println("lp err " + m)
                    -1
                },
            }
            println("local_matches " + to_string(clp == lp))
            let _ = conn.close()
        },
        Result::Err(m) => println("acc err " + m),
    }
    let jr = h.await
    match jr {
        Result::Ok(_) => println("client ok"),
        Result::Err(m) => println("client err " + m),
    }
    let _ = l.close()
}
"#;
    let (out, err, rc) = run_script("listener_timeout.lx", src, &[]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "set ok\nt1 timeout\nt2 timeout\nzero ok\nlocal_matches true\nclient ok\n"
    );
}

/// TcpStream::set_nodelay / set_keepalive / peer_port：对已连接流返回 Ok 且 peer_port
/// 等于 Rust 侧监听端口、local_port 等于 Rust 侧 accept 到的对端端口；close 后三者都拒绝。
#[test]
fn stream_options_peer_port_and_closed_errors() {
    let listener = bind_test_listener();
    let port = listener.local_addr().unwrap().port();
    let srv = thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        let peer = c.peer_addr().unwrap().port();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let _ = c.write_all(b"x");
        thread::sleep(Duration::from_millis(300));
        peer
    });
    let src = r#"use core::net::TcpStream

fn main() {
    let a = args()
    let mut port: i32 = -1
    match a[0].to_i32() {
        Option::Some(v0) => { port = v0 },
        Option::None => {},
    }
    let c = TcpStream::connect("127.0.0.1", port)
    let mut s: TcpStream = match c {
        Result::Ok(sv) => sv,
        Result::Err(m) => {
            println("conn err " + m)
            return
        },
    }
    let la = s.local_port()
    match la {
        Result::Ok(v1) => println("local_n " + to_string(v1)),
        Result::Err(m) => println("lp err " + m),
    }
    let pb = s.peer_port()
    match pb {
        Result::Ok(v2) => println("port_eq " + to_string(v2 == port)),
        Result::Err(m) => println("pp err " + m),
    }
    let r = s.recv(16)
    match r {
        Result::Ok(d) => println("recv_n " + to_string(d.len())),
        Result::Err(m) => println("recv err " + m),
    }
    match s.set_nodelay(true) {
        Result::Ok(_) => println("nodelay on ok"),
        Result::Err(m) => println("nodelay err " + m),
    }
    match s.set_nodelay(false) {
        Result::Ok(_) => println("nodelay off ok"),
        Result::Err(m) => println("nodelay err " + m),
    }
    match s.set_keepalive(true) {
        Result::Ok(_) => println("keepalive on ok"),
        Result::Err(m) => println("keepalive err " + m),
    }
    match s.set_keepalive(false) {
        Result::Ok(_) => println("keepalive off ok"),
        Result::Err(m) => println("keepalive err " + m),
    }
    let _ = s.close()
    match s.set_nodelay(true) {
        Result::Ok(_) => println("unexpected"),
        Result::Err(m) => println("closed " + m),
    }
    match s.set_keepalive(true) {
        Result::Ok(_) => println("unexpected"),
        Result::Err(m) => println("closed " + m),
    }
    match s.peer_port() {
        Result::Ok(_) => println("unexpected"),
        Result::Err(m) => println("closed " + m),
    }
}
"#;
    let (out, err, rc) = run_script("stream_opts.lx", src, &[&port.to_string()]);
    let peer = srv.join().unwrap();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let local_line = out
        .lines()
        .find_map(|l| l.strip_prefix("local_n "))
        .unwrap_or_else(|| panic!("缺少 local_n 行：{out}"));
    assert_eq!(
        local_line.parse::<u16>().unwrap(),
        peer,
        "lx 看到的本地端口应等于服务端 accept 到的对端端口"
    );
    assert_eq!(
        out,
        format!(
            "local_n {peer}\nport_eq true\nrecv_n 1\nnodelay on ok\nnodelay off ok\nkeepalive on ok\nkeepalive off ok\nclosed TcpStream: 已关闭\nclosed TcpStream: 已关闭\nclosed TcpStream: 已关闭\n"
        )
    );
}

/// AsyncTcpStream::set_nodelay / peer_port（含 close 后拒绝），以及与同步对端 stream 的端口互证。
#[test]
fn async_stream_options_and_peer_port() {
    let src = r#"use core::net::TcpListener

async fn main(): Result<(), str> {
    let b = TcpListener::bind("127.0.0.1", 0)
    let mut listener = b?
    defer listener.close()
    let lp = listener.local_port()
    let port = lp?
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    let mut client = c?
    defer client.close()
    let a = listener.accept()
    let mut server = a?
    defer server.close()

    let r1 = client.set_nodelay(true)
    match r1 {
        Result::Ok(_) => println("async nodelay on ok"),
        Result::Err(e1) => println("err " + e1),
    }
    let r2 = client.set_nodelay(false)
    match r2 {
        Result::Ok(_) => println("async nodelay off ok"),
        Result::Err(e2) => println("err " + e2),
    }
    let r3 = client.peer_port()
    match r3 {
        Result::Ok(p) => println("async peer_matches " + to_string(p == port)),
        Result::Err(e3) => println("err " + e3),
    }
    let r4 = server.peer_port()
    match r4 {
        Result::Ok(cp) => {
            let ok: bool = match client.local_port() {
                Result::Ok(x) => x == cp,
                Result::Err(_) => false,
            }
            println("pair_matches " + to_string(ok))
        },
        Result::Err(e4) => println("err " + e4),
    }
    let q = client.quiesce().await
    q?
    let cl = client.close()
    cl?
    let r5 = client.set_nodelay(true)
    match r5 {
        Result::Ok(_) => println("unexpected"),
        Result::Err(e5) => println("closed " + e5),
    }
    let r6 = client.peer_port()
    match r6 {
        Result::Ok(_) => println("unexpected"),
        Result::Err(e6) => println("closed " + e6),
    }
    Result::Ok(())
}
"#;
    let (out, err, rc) = run_script("async_stream_opts.lx", src, &[]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "async nodelay on ok\nasync nodelay off ok\nasync peer_matches true\npair_matches true\nclosed AsyncTcpStream: 已关闭\nclosed AsyncTcpStream: 已关闭\n"
    );
}
