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

fn check<T>(r: T?) {
    if r.is_some() { println("unexpected") }
}
fn report<T>(ok_msg: str, r: T?) {
    if r.is_some() { println(ok_msg) }
}

fn clientOnce(port: i32): () raise str {
    let c = TcpStream::connect("127.0.0.1", port)
    let mut s = c
    defer s.close()
    let msg = "hi".to_bytes()
    let r = s.send(&msg[..])
    r

}

fn main() {
    let mut l: TcpListener = (TcpListener::bind("127.0.0.1", 0) or { println("bind err " + e)
            return })
    let lp: i32 = (l.local_port() or { println("port err " + e)
            return })
    report("set ok", l.set_timeout(60) or { println("set err " + e); None })
    check(l.accept() or { println("t1 " + e); None })
    check(l.accept() or { println("t2 " + e); None })
    report("zero ok", l.set_timeout(0) or { println("zero err " + e); None })
    let h = spawn_thread { clientOnce(lp) or { let _ = e } }
    let accepted: TcpStream? = l.accept() or { println("acc err " + e); let n: TcpStream? = None; n }
    match accepted {
        Some(cv) => {
            let mut conn: TcpStream = cv
            let clp: i32 = (conn.local_port() or { println("lp err " + e)
                    -1 })
            println("local_matches " + to_string(clp == lp))
            let _ = conn.close() or { let _ = e }
        },
        None => {},
    }
    report("client ok", Some(h.await))
    let _ = l.close() or { let _ = e }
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

fn check<T>(r: T?) {
    if r.is_some() { println("unexpected") }
}
fn report<T>(ok_msg: str, r: T?) {
    if r.is_some() { println(ok_msg) }
}

fn main() {
    let a = args()
    let mut port: i32 = -1
    match a[0].to_i32() {
        Some(v0) => { port = v0 },
        None => {},
    }
    let mut s: TcpStream = (TcpStream::connect("127.0.0.1", port) or { println("conn err " + e)
            return })
    let lp_o: i32? = s.local_port() or { println("lp err " + e); let n: i32? = None; n }
    match lp_o {
        Some(v1) => println("local_n " + to_string(v1)),
        None => {},
    }
    let pp_o: i32? = s.peer_port() or { println("pp err " + e); let n: i32? = None; n }
    match pp_o {
        Some(v2) => println("port_eq " + to_string(v2 == port)),
        None => {},
    }
    let rd_o: Vec<u8>? = s.recv(16) or { println("recv err " + e); let n: Vec<u8>? = None; n }
    match rd_o {
        Some(d) => println("recv_n " + to_string(d.len())),
        None => {},
    }
    report("nodelay on ok", s.set_nodelay(true) or { println("nodelay err " + e); None })
    report("nodelay off ok", s.set_nodelay(false) or { println("nodelay err " + e); None })
    report("keepalive on ok", s.set_keepalive(true) or { println("keepalive err " + e); None })
    report("keepalive off ok", s.set_keepalive(false) or { println("keepalive err " + e); None })
    let _ = s.close() or { let _ = e }
    check(s.set_nodelay(true) or { println("closed " + e); None })
    check(s.set_keepalive(true) or { println("closed " + e); None })
    check(s.peer_port() or { println("closed " + e); None })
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

fn check<T>(r: T?) {
    if r.is_some() { println("unexpected") }
}
fn report<T>(ok_msg: str, r: T?) {
    if r.is_some() { println(ok_msg) }
}

async fn main(): () raise str {
    let b = TcpListener::bind("127.0.0.1", 0)
    let mut listener = b
    defer listener.close()
    let lp = listener.local_port()
    let port = lp
    let c = core::net::AsyncTcpStream::connect("127.0.0.1", port).await
    let mut client = c
    defer client.close()
    let a = listener.accept()
    let mut server = a
    defer server.close()

    report("async nodelay on ok", client.set_nodelay(true) or { println("err " + e); None })
    report("async nodelay off ok", client.set_nodelay(false) or { println("err " + e); None })
    let cpp_o: i32? = client.peer_port() or { println("err " + e); let n: i32? = None; n }
    match cpp_o {
        Some(p) => println("async peer_matches " + to_string(p == port)),
        None => {},
    }
    let spp_o: i32? = server.peer_port() or { println("err " + e); let n: i32? = None; n }
    match spp_o {
        Some(cp) => {
            let clp_o: i32? = client.local_port() or { let _ = e; let n: i32? = None; n }
            let ok: bool = match clp_o {
                Some(x) => x == cp,
                None => false,
            }
            println("pair_matches " + to_string(ok))
        },
        None => {},
    }
    let q = client.quiesce().await
    q
    let cl = client.close()
    cl
    check(client.set_nodelay(true) or { println("closed " + e); None })
    check(client.peer_port() or { println("closed " + e); None })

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
