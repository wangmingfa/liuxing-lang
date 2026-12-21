// UDP 与 Unix domain socket 集成测试：全部走真实 `lx run`，只用回环/临时端口，不依赖外网。
#![allow(non_snake_case)]

use std::process::Command;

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

fn run_script(name: &str, src: &str, envs: &[(&str, &str)]) -> (String, String, i32) {
    let p = std::env::temp_dir().join(format!("lx-netudp-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.arg("run").arg(&p);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("启动 lx");
    (
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

#[test]
fn sync_udp_roundtrip_timeout_truncation_and_errors() {
    let src = r#"use core::net::UdpSocket

fn main(): Result<(), str> {
    match UdpSocket::bind("127.0.0.1", -1) {
        Result::Err(m) => println("bind_err:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match UdpSocket::connect("127.0.0.1", 0) {
        Result::Err(m) => println("connect_err:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    let mut wild = UdpSocket::bind("", 0)?
    let wp = wild.local_port()?
    println("wildcard_port_ok " + to_string(wp > 0))
    let _ = wild.close()
    let _ = wild.close()
    println("wild_closed " + to_string(wild.is_closed()))
    match wild.local_port() {
        Result::Err(m) => println("closed_err:" + m),
        Result::Ok(_) => println("unexpected"),
    }

    let mut server = UdpSocket::bind("127.0.0.1", 0)?
    defer server.close()
    let port = server.local_port()?
    let mut client = UdpSocket::connect("127.0.0.1", port)?
    defer client.close()
    let unconnected = UdpSocket::bind("127.0.0.1", 0)?
    let mut un = unconnected
    defer un.close()
    let msg = "ping".to_bytes()
    match un.send(&msg[..]) {
        Result::Err(m) => println("unconnect_send:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match un.recv(16) {
        Result::Err(m) => println("unconnect_recv:" + m),
        Result::Ok(_) => println("unexpected"),
    }

    client.send(&msg[..])?
    server.set_timeout(3000)?
    let (data, host, from_port) = server.recv_from(64)?
    println("recv " + host + " " + to_string(data.len()) + " " + to_string(from_port > 0))
    let pong = "pong".to_bytes()
    server.send_to(&pong[..], host, from_port)?
    client.set_timeout(3000)?
    let back = client.recv(64)?
    println("back " + to_string(back.len()))

    server.set_timeout(80)?
    match server.recv_from(64) {
        Result::Err(m) => println("timeout:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    let again = "abc".to_bytes()
    client.send(&again[..])?
    server.set_timeout(3000)?
    let (d2, h2, p2) = server.recv_from(64)?
    println("after_timeout " + to_string(d2.len()))
    let _ = h2
    let _ = p2

    let big = "0123456789".to_bytes()
    client.send(&big[..])?
    match server.recv_from(4) {
        Result::Err(m) => println("trunc:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match server.recv_from(0) {
        Result::Err(m) => println("max0:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    let last = "zz".to_bytes()
    client.send(&last[..])?
    let (d3, _, _) = server.recv_from(64)?
    println("after_trunc " + to_string(d3.len()))
    let _ = client.close()?
    let _ = server.close()?
    Result::Ok(())
}
"#;
    let (out, err, rc) = run_script("sync_udp.lx", src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
bind_err:UdpSocket: 端口超出范围
connect_err:UdpSocket: 端口超出范围
wildcard_port_ok true
wild_closed true
closed_err:UdpSocket: 已关闭
unconnect_send:UdpSocket: 未 connect
unconnect_recv:UdpSocket: 未 connect
recv 127.0.0.1 4 true
back 4
timeout:timeout
after_timeout 3
trunc:UdpSocket: 数据报超过 max 字节
max0:UdpSocket: max 必须大于 0
after_trunc 2
";
    assert_eq!(out, want);
}

#[test]
fn sync_udp_hostname_bind_connect_roundtrip() {
    let src = r#"use core::net::UdpSocket

fn main(): Result<(), str> {
    let mut server = UdpSocket::bind("localhost", 0)?
    defer server.close()
    let port = server.local_port()?
    let mut client = UdpSocket::connect("localhost", port)?
    defer client.close()
    let msg = "hi".to_bytes()
    client.send(&msg[..])?
    server.set_timeout(3000)?
    let (data, host, from_port) = server.recv_from(32)?
    println(to_string(data.len()) + " " + to_string(from_port > 0) + " " + to_string(host.len() > 0))
    Result::Ok(())
}
"#;
    let (out, err, rc) = run_script("sync_udp_dns.lx", src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "2 true true\n");
}

#[test]
fn async_udp_roundtrip_cancel_truncation_and_hostname() {
    let src = r#"use core::net::AsyncUdpSocket

async fn main(): Result<(), str> {
    let b = AsyncUdpSocket::bind("127.0.0.1", 0).await
    let mut server = b?
    defer server.close()
    let port = server.local_port()?
    let client = AsyncUdpSocket::bind("127.0.0.1", 0).await
    let c0 = client?
    let mut c = c0
    defer c.close()
    let msg = "ping".to_bytes()
    let sr = c.send_to(&msg[..], "127.0.0.1", port).await
    sr?
    let gr = server.recv_from(64).await
    let (data, host, from_port) = gr?
    println("recv " + host + " " + to_string(data.len()))
    let pong = "pong".to_bytes()
    let rr = server.send_to(&pong[..], host, from_port).await
    rr?
    let br = c.recv_from(64).await
    let (back, bh, bp) = br?
    println("back " + to_string(back.len()) + " " + to_string(bp > 0) + " " + to_string(bh.len() > 0))

    let tr = with_timeout(deadline_in(80), server.recv_from(64)).await
    let timed_out = match tr {
        Result::Err(_) => true,
        Result::Ok(_) => false,
    }
    println(to_string(timed_out))
    // 取消后 server 仍可继续收包
    let msg2 = "again".to_bytes()
    let sr2 = c.send_to(&msg2[..], "127.0.0.1", port).await
    sr2?
    let gr2 = server.recv_from(64).await
    let d2 = gr2?
    println("after_cancel " + to_string(d2.0.len()))

    // 截断：超过 max 整包丢弃并返回固定错误
    let big = "0123456789".to_bytes()
    let sr3 = c.send_to(&big[..], "127.0.0.1", port).await
    sr3?
    let trunc = server.recv_from(4).await
    match trunc {
        Result::Err(te) => println("trunc:" + te),
        Result::Ok(_) => println("unexpected"),
    }
    let sr4 = c.send_to(&msg[..], "127.0.0.1", port).await
    sr4?
    let gr4 = server.recv_from(64).await
    let d4 = gr4?
    println("after_trunc " + to_string(d4.0.len()))

    // 异步 connect 域名解析 + send/recv
    let hb = AsyncUdpSocket::bind("localhost", 0).await
    let mut hserver = hb?
    defer hserver.close()
    let hport = hserver.local_port()?
    let hc = AsyncUdpSocket::connect("localhost", hport).await
    let mut hclient = hc?
    defer hclient.close()
    let hs = hclient.send(&msg[..]).await
    hs?
    let hg = hserver.recv_from(64).await
    let hd = hg?
    println("dns " + to_string(hd.0.len()))

    // 错误路径
    let bad_bind = AsyncUdpSocket::bind("127.0.0.1", -1).await
    match bad_bind {
        Result::Err(_be) => println("bind_err true"),
        Result::Ok(_) => println("unexpected"),
    }
    let uc = AsyncUdpSocket::bind("127.0.0.1", 0).await
    let mut unc = uc?
    let uerr = unc.send(&msg[..]).await
    match uerr {
        Result::Err(ue1) => println("unconnect:" + ue1),
        Result::Ok(_) => println("unexpected"),
    }
    let uerr2 = unc.recv(16).await
    match uerr2 {
        Result::Err(ue2) => println("unconnect_recv:" + ue2),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = unc.close()
    let _ = c.close()?
    let _ = server.close()?
    Result::Ok(())
}
"#;
    let (out, err, rc) = run_script("async_udp.lx", src, &[("LX_DNS_THREADS", "2")]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
recv 127.0.0.1 4
back 4 true true
true
after_cancel 5
trunc:UdpSocket: 数据报超过 max 字节
after_trunc 4
dns 4
bind_err true
unconnect:AsyncUdpSocket: 未 connect
unconnect_recv:AsyncUdpSocket: 未 connect
";
    assert_eq!(out, want);
}

#[test]
fn core_net_udp_unix_offline() {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../tests/core/net_udp_unix.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    let _ = lx(&[]);
}

#[cfg(unix)]
fn unix_sock_path(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("lx-unix-{}-{}.sock", tag, std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

#[cfg(unix)]
#[test]
fn sync_unix_roundtrip_timeout_shutdown_and_paths() {
    let path = unix_sock_path("sync");
    let path2 = unix_sock_path("sync-timeout");
    let ps = path.to_string_lossy().replace('\\', "\\\\");
    let ps2 = path2.to_string_lossy().replace('\\', "\\\\");
    let src = format!(
        r#"use core::net::UnixListener
use core::net::UnixStream

fn clientOnce(path: str): Result<i64, str> {{
    let c = UnixStream::connect(path)
    let mut s = c?
    let msg = "ping".to_bytes()
    let sr = s.send(&msg[..])
    sr?
    let sh = s.shutdown()
    sh?
    let rr = s.recv(64)
    let got = rr?
    let cl = s.close()
    cl?
    Result::Ok(got.len() as i64)
}}

fn startClient(path: str): JoinHandle<Result<i64, str>> {{
    spawn_thread {{ clientOnce(path) }}
}}

fn main(): Result<(), str> {{
    let path = "{ps}"
    match UnixListener::bind("") {{
        Result::Err(m) => println("empty_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match UnixStream::connect("") {{
        Result::Err(m) => println("empty_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    let long = "x0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789"
    match UnixListener::bind(long) {{
        Result::Err(m) => println("long_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match UnixStream::connect(long) {{
        Result::Err(m) => println("long_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }}

    let b = UnixListener::bind(path)
    let mut listener = b?
    defer listener.close()
    let t = startClient(path)
    let a = listener.accept()
    let mut conn = a?
    defer conn.close()
    let rr = conn.recv(64)
    let data = rr?
    println("recv " + to_string(data.len() as i64))
    let pong = "pong".to_bytes()
    let sr = conn.send(&pong[..])
    sr?
    let r2 = conn.recv(64)
    let eof = r2?
    println("after_shutdown " + to_string(eof.len() as i64))
    let sh = conn.shutdown()
    sh?
    let res = t.await
    let n = res?
    println("client_got " + to_string(n))

    // bind 不自动 unlink：同路径被占用时再次 bind 返回 Err
    match UnixListener::bind(path) {{
        Result::Err(e) => println("dup_bind " + to_string(e.len() as i64 > 0)),
        Result::Ok(_) => println("unexpected"),
    }}

    // 监听器超时后仍可继续 accept
    let path2 = "{ps2}"
    let b2 = UnixListener::bind(path2)
    let mut l2 = b2?
    defer l2.close()
    let st = l2.set_timeout(80)
    st?
    match l2.accept() {{
        Result::Err(tm) => println("accept_timeout:" + tm),
        Result::Ok(_) => println("unexpected"),
    }}
    let t2 = startClient(path2)
    let a2 = l2.accept()
    let mut c2 = a2?
    let r3 = c2.recv(64)
    let d3 = r3?
    println("after_timeout " + to_string(d3.len() as i64))
    let pong2 = "pong".to_bytes()
    let s2 = c2.send(&pong2[..])
    s2?
    let res2 = t2.await
    let n2 = res2?
    println("client2_got " + to_string(n2))
    let _ = c2.close()

    // 关闭后的错误与幂等
    let _ = conn.close()?
    let _ = conn.close()?
    println("stream_closed " + to_string(conn.is_closed()))
    match conn.send(&pong[..]) {{
        Result::Err(m) => println("closed_send:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match conn.recv(16) {{
        Result::Err(m) => println("closed_recv:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match conn.shutdown() {{
        Result::Err(m) => println("closed_shutdown:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match conn.set_timeout(10) {{
        Result::Err(m) => println("closed_timeout:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    let _ = listener.close()?
    println("listener_closed " + to_string(listener.is_closed()))
    match listener.accept() {{
        Result::Err(m) => println("closed_accept:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match listener.set_timeout(10) {{
        Result::Err(m) => println("closed_listener_timeout:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    Result::Ok(())
}}
"#
    );
    let (out, err, rc) = run_script("sync_unix.lx", &src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
empty_bind:UnixSocket: 路径不能为空
empty_connect:UnixSocket: 路径不能为空
long_bind:UnixSocket: 路径过长
long_connect:UnixSocket: 路径过长
recv 4
after_shutdown 0
client_got 4
dup_bind true
accept_timeout:timeout
after_timeout 4
client2_got 4
stream_closed true
closed_send:UnixStream: 已关闭
closed_recv:UnixStream: 已关闭
closed_shutdown:UnixStream: 已关闭
closed_timeout:UnixStream: 已关闭
listener_closed true
closed_accept:UnixListener: 已关闭
closed_listener_timeout:UnixListener: 已关闭
";
    assert_eq!(out, want);
    // close/drop 不删除 socket 文件：路径由调用方清理
    assert!(path.exists(), "UnixListener close 不应删除 socket 文件");
    assert!(path2.exists(), "UnixListener close 不应删除 socket 文件");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&path2);
}

#[cfg(unix)]
#[test]
fn async_unix_roundtrip_quiesce_timeout_and_errors() {
    let path = unix_sock_path("async");
    let ps = path.to_string_lossy().replace('\\', "\\\\");
    let src = format!(
        r#"use core::net::AsyncUnixListener
use core::net::AsyncUnixStream
use core::net::UnixListener
use core::net::UnixStream

fn clientOnce(path: str): Result<i64, str> {{
    let c = UnixStream::connect(path)
    let mut s = c?
    let msg = "ping".to_bytes()
    let sr = s.send(&msg[..])
    sr?
    let cl = s.close()
    cl?
    Result::Ok(4)
}}

fn startClient(path: str): JoinHandle<Result<i64, str>> {{
    spawn_thread {{ clientOnce(path) }}
}}

async fn main(): Result<(), str> {{
    let path = "{ps}"
    let eb = AsyncUnixListener::bind("").await
    match eb {{
        Result::Err(ebm) => println("empty_bind:" + ebm),
        Result::Ok(_) => println("unexpected"),
    }}
    let ec = AsyncUnixStream::connect("").await
    match ec {{
        Result::Err(ecm) => println("empty_connect:" + ecm),
        Result::Ok(_) => println("unexpected"),
    }}
    let mc = AsyncUnixStream::connect("/tmp/lx_no_such_unix_socket_zzz.sock").await
    match mc {{
        Result::Err(mce) => println("missing_connect " + to_string(mce.len() as i64 > 0)),
        Result::Ok(_) => println("unexpected"),
    }}

    let b = AsyncUnixListener::bind(path).await
    let mut listener = b?
    defer listener.close()
    let db = AsyncUnixListener::bind(path).await
    match db {{
        Result::Err(dbe) => println("dup_bind " + to_string(dbe.len() as i64 > 0)),
        Result::Ok(_) => println("unexpected"),
    }}

    // accept 超时取消只摘 waiter，不关闭监听 fd，之后可继续 accept
    let tr = with_timeout(deadline_in(80), listener.accept()).await
    let timed_out = match tr {{
        Result::Err(_) => true,
        Result::Ok(_) => false,
    }}
    println("accept_timeout " + to_string(timed_out))

    let t = startClient(path)
    let a = listener.accept().await
    let mut conn = a?
    defer conn.close()
    let rr = conn.recv(64).await
    let data = rr?
    println("recv " + to_string(data.len() as i64))

    // 未 quiesce 不能 close；quiesce 后可 close 且幂等
    let c1 = conn.close()
    match c1 {{
        Result::Err(cbe) => println("close_before_quiesce:" + cbe),
        Result::Ok(_) => println("unexpected"),
    }}
    let q = conn.quiesce().await
    q?
    let q2 = conn.quiesce().await
    q2?
    let c2 = conn.close()
    c2?
    let c3 = conn.close()
    c3?
    println("closed " + to_string(conn.is_closed()))
    let sr = conn.send(&data[..]).await
    match sr {{
        Result::Err(cse) => println("closed_send:" + cse),
        Result::Ok(_) => println("unexpected"),
    }}
    let rr2 = conn.recv(16).await
    match rr2 {{
        Result::Err(cre) => println("closed_recv:" + cre),
        Result::Ok(_) => println("unexpected"),
    }}
    let res = t.await
    let _ = res?

    // 异步 connect 对端（服务端再次 accept）
    let ca = AsyncUnixStream::connect(path).await
    let mut client = ca?
    let aa = listener.accept().await
    let mut server = aa?
    let msg = "pong".to_bytes()
    let sr2 = client.send(&msg[..]).await
    sr2?
    let gr = server.recv(64).await
    let got = gr?
    println("async_connect_recv " + to_string(got.len() as i64))
    let qc = client.quiesce().await
    qc?
    let cc = client.close()
    cc?
    let qs = server.quiesce().await
    qs?
    let cs = server.close()
    cs?

    let lc = listener.close()
    lc?
    println("listener_closed " + to_string(listener.is_closed()))
    let la = listener.accept().await
    match la {{
        Result::Err(cae) => println("closed_accept:" + cae),
        Result::Ok(_) => println("unexpected"),
    }}
    Result::Ok(())
}}
"#
    );
    let (out, err, rc) = run_script("async_unix.lx", &src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
empty_bind:UnixSocket: 路径不能为空
empty_connect:UnixSocket: 路径不能为空
missing_connect true
dup_bind true
accept_timeout true
recv 4
close_before_quiesce:AsyncUnixStream: 未完成 quiesce
closed true
closed_send:AsyncUnixStream: 已关闭
closed_recv:AsyncUnixStream: 已关闭
async_connect_recv 4
listener_closed true
closed_accept:AsyncUnixListener: 已关闭
";
    assert_eq!(out, want);
    assert!(
        path.exists(),
        "AsyncUnixListener close 不应删除 socket 文件"
    );
    let _ = std::fs::remove_file(&path);
}

#[cfg(windows)]
#[test]
fn unix_socket_unsupported_on_windows() {
    let src = r#"use core::net::UnixListener
use core::net::UnixStream
use core::net::AsyncUnixListener
use core::net::AsyncUnixStream
use core::net::UnixDatagram
use core::net::AsyncUnixDatagram

async fn main(): Result<(), str> {
    match UnixListener::bind("x.sock") {
        Result::Err(m) => println("sync_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match UnixStream::connect("x.sock") {
        Result::Err(m) => println("sync_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    let ab = AsyncUnixListener::bind("x.sock").await
    match ab {
        Result::Err(m) => println("async_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    let ac = AsyncUnixStream::connect("x.sock").await
    match ac {
        Result::Err(m) => println("async_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match UnixDatagram::bind("x.sock") {
        Result::Err(m) => println("dgram_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match UnixDatagram::connect("x.sock") {
        Result::Err(m) => println("dgram_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match UnixDatagram::unbound() {
        Result::Err(m) => println("dgram_unbound:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    let adb = AsyncUnixDatagram::bind("x.sock").await
    match adb {
        Result::Err(m) => println("dgram_async_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    let adc = AsyncUnixDatagram::connect("x.sock").await
    match adc {
        Result::Err(m) => println("dgram_async_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    match AsyncUnixDatagram::unbound() {
        Result::Err(m) => println("dgram_async_unbound:" + m),
        Result::Ok(_) => println("unexpected"),
    }
    Result::Ok(())
}
"#;
    let (out, err, rc) = run_script("win_unix.lx", src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
sync_bind:UnixSocket: 当前平台不支持
sync_connect:UnixSocket: 当前平台不支持
async_bind:UnixSocket: 当前平台不支持
async_connect:UnixSocket: 当前平台不支持
dgram_bind:UnixSocket: 当前平台不支持
dgram_connect:UnixSocket: 当前平台不支持
dgram_unbound:UnixSocket: 当前平台不支持
dgram_async_bind:UnixSocket: 当前平台不支持
dgram_async_connect:UnixSocket: 当前平台不支持
dgram_async_unbound:UnixSocket: 当前平台不支持
";
    assert_eq!(out, want);
}

#[cfg(unix)]
#[test]
fn sync_unix_dgram_roundtrip_timeout_truncation_and_errors() {
    let p1 = unix_sock_path("dgram-sync-a");
    let p2 = unix_sock_path("dgram-sync-b");
    let s1 = p1.to_string_lossy().replace('\\', "\\\\");
    let s2 = p2.to_string_lossy().replace('\\', "\\\\");
    let src = format!(
        r#"use core::net::UnixDatagram

fn main(): Result<(), str> {{
    let path1 = "{s1}"
    let path2 = "{s2}"
    match UnixDatagram::bind("") {{
        Result::Err(m) => println("empty_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match UnixDatagram::connect("") {{
        Result::Err(m) => println("empty_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    let long = "x0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789"
    match UnixDatagram::bind(long) {{
        Result::Err(m) => println("long_bind:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match UnixDatagram::connect(long) {{
        Result::Err(m) => println("long_connect:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    let mut server = UnixDatagram::bind(path1)?
    defer server.close()
    let mut unbound = UnixDatagram::unbound()?
    defer unbound.close()
    let msg = "hello".to_bytes()
    match unbound.send(&msg[..]) {{
        Result::Err(m) => println("unconnect_send:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match unbound.recv(16) {{
        Result::Err(m) => println("unconnect_recv:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    unbound.send_to(&msg[..], path1)?
    server.set_timeout(3000)?
    let (d0, peer0) = server.recv_from(64)?
    println("unbound_recv " + to_string(d0.len() as i64) + " " + to_string(peer0 == ""))

    let mut client = UnixDatagram::bind(path2)?
    defer client.close()
    client.send_to(&msg[..], path1)?
    let (d1, peer1) = server.recv_from(64)?
    println("bound_recv " + to_string(d1.len() as i64) + " " + to_string(peer1 == path2))

    client.send_to(&msg[..], path1)?
    match server.recv_from(2) {{
        Result::Err(m) => println("trunc:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    server.set_timeout(80)?
    match server.recv_from(64) {{
        Result::Err(m) => println("timeout:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match UnixDatagram::bind(path1) {{
        Result::Err(e) => println("dup_bind " + to_string(e.len() as i64 > 0)),
        Result::Ok(_) => println("unexpected"),
    }}
    let mut conn = UnixDatagram::connect(path1)?
    let pong = "pong".to_bytes()
    conn.send(&pong[..])?
    server.set_timeout(3000)?
    let (d2, peer2) = server.recv_from(64)?
    println("connected_recv " + to_string(d2.len() as i64) + " " + to_string(peer2 == ""))
    let _ = conn.close()
    let _ = conn.close()
    println("conn_closed " + to_string(conn.is_closed()))
    match conn.send(&pong[..]) {{
        Result::Err(m) => println("closed_send:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    let _ = server.close()
    let _ = server.close()
    println("closed " + to_string(server.is_closed()))
    match server.recv_from(8) {{
        Result::Err(m) => println("closed_recv:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match server.send_to(&msg[..], path2) {{
        Result::Err(m) => println("closed_send_to:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    match server.set_timeout(1) {{
        Result::Err(m) => println("closed_timeout:" + m),
        Result::Ok(_) => println("unexpected"),
    }}
    Result::Ok(())
}}
"#
    );
    let (out, err, rc) = run_script("sync_unix_dgram.lx", &src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
empty_bind:UnixSocket: 路径不能为空
empty_connect:UnixSocket: 路径不能为空
long_bind:UnixSocket: 路径过长
long_connect:UnixSocket: 路径过长
unconnect_send:UnixDatagram: 未 connect
unconnect_recv:UnixDatagram: 未 connect
unbound_recv 5 true
bound_recv 5 true
trunc:UnixDatagram: 数据报超过 max 字节
timeout:timeout
dup_bind true
connected_recv 4 true
conn_closed true
closed_send:UnixDatagram: 已关闭
closed true
closed_recv:UnixDatagram: 已关闭
closed_send_to:UnixDatagram: 已关闭
closed_timeout:UnixDatagram: 已关闭
";
    assert_eq!(out, want);
    assert!(p1.exists(), "UnixDatagram close 不应删除 socket 文件");
    assert!(p2.exists(), "UnixDatagram close 不应删除 socket 文件");
    let _ = std::fs::remove_file(&p1);
    let _ = std::fs::remove_file(&p2);
}

#[cfg(unix)]
#[test]
fn async_unix_dgram_roundtrip_timeout_truncation_and_errors() {
    let p1 = unix_sock_path("dgram-async-a");
    let p2 = unix_sock_path("dgram-async-b");
    let s1 = p1.to_string_lossy().replace('\\', "\\\\");
    let s2 = p2.to_string_lossy().replace('\\', "\\\\");
    let src = format!(
        r#"use core::net::AsyncUnixDatagram

async fn main(): Result<(), str> {{
    let path1 = "{s1}"
    let path2 = "{s2}"
    let eb = AsyncUnixDatagram::bind("").await
    match eb {{
        Result::Err(e1) => println("empty_bind:" + e1),
        Result::Ok(_) => println("unexpected"),
    }}
    let ec = AsyncUnixDatagram::connect("").await
    match ec {{
        Result::Err(e2) => println("empty_connect:" + e2),
        Result::Ok(_) => println("unexpected"),
    }}
    let sr = AsyncUnixDatagram::bind(path1).await
    let mut server = sr?
    defer server.close()
    let cr = AsyncUnixDatagram::bind(path2).await
    let mut client = cr?
    defer client.close()
    let dr = AsyncUnixDatagram::bind(path1).await
    match dr {{
        Result::Err(e) => println("dup_bind " + to_string(e.len() as i64 > 0)),
        Result::Ok(_) => println("unexpected"),
    }}
    let msg = "hello".to_bytes()
    let s1r = client.send_to(&msg[..], path1).await
    s1r?
    let r1 = server.recv_from(64).await
    let (d0, peer0) = r1?
    println("recv " + to_string(d0.len() as i64) + " " + to_string(peer0 == path2))
    let s2r = client.send_to(&msg[..], path1).await
    s2r?
    let r2 = server.recv_from(2).await
    match r2 {{
        Result::Err(e3) => println("trunc:" + e3),
        Result::Ok(_) => println("unexpected"),
    }}
    // with_timeout 取消 recv_from 不关闭 socket，之后仍可继续收包
    let tr = with_timeout(deadline_in(80), server.recv_from(16)).await
    match tr {{
        Result::Err(_) => println("timeout true"),
        Result::Ok(_) => println("unexpected"),
    }}
    let s3r = client.send_to(&msg[..], path1).await
    s3r?
    let r3 = server.recv_from(64).await
    let (d1, _) = r3?
    println("after_timeout " + to_string(d1.len() as i64))

    let uo = AsyncUnixDatagram::unbound()
    let mut unbound = uo?
    defer unbound.close()
    let usr = unbound.send(&msg[..]).await
    match usr {{
        Result::Err(e4) => println("unconnect_send:" + e4),
        Result::Ok(_) => println("unexpected"),
    }}
    let urr = unbound.recv(16).await
    match urr {{
        Result::Err(e5) => println("unconnect_recv:" + e5),
        Result::Ok(_) => println("unexpected"),
    }}
    let s4r = unbound.send_to(&msg[..], path1).await
    s4r?
    let r4 = server.recv_from(64).await
    let (d2, peer2) = r4?
    println("unbound_recv " + to_string(d2.len() as i64) + " " + to_string(peer2 == ""))

    let co = AsyncUnixDatagram::connect(path1).await
    let mut conn = co?
    let pong = "pong".to_bytes()
    let s5r = conn.send(&pong[..]).await
    s5r?
    let r5 = server.recv_from(64).await
    let (d3, peer3) = r5?
    println("connected_recv " + to_string(d3.len() as i64) + " " + to_string(peer3 == ""))
    let _ = conn.close()
    println("conn_closed " + to_string(conn.is_closed()))
    let s6r = conn.send(&pong[..]).await
    match s6r {{
        Result::Err(e6) => println("closed_send:" + e6),
        Result::Ok(_) => println("unexpected"),
    }}
    let _ = server.close()
    println("closed " + to_string(server.is_closed()))
    let r6 = server.recv_from(8).await
    match r6 {{
        Result::Err(e7) => println("closed_recv:" + e7),
        Result::Ok(_) => println("unexpected"),
    }}
    let s7r = server.send_to(&msg[..], path2).await
    match s7r {{
        Result::Err(e8) => println("closed_send_to:" + e8),
        Result::Ok(_) => println("unexpected"),
    }}
    Result::Ok(())
}}
"#
    );
    let (out, err, rc) = run_script("async_unix_dgram.lx", &src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
empty_bind:UnixSocket: 路径不能为空
empty_connect:UnixSocket: 路径不能为空
dup_bind true
recv 5 true
trunc:UnixDatagram: 数据报超过 max 字节
timeout true
after_timeout 5
unconnect_send:AsyncUnixDatagram: 未 connect
unconnect_recv:AsyncUnixDatagram: 未 connect
unbound_recv 5 true
connected_recv 4 true
conn_closed true
closed_send:AsyncUnixDatagram: 已关闭
closed true
closed_recv:AsyncUnixDatagram: 已关闭
closed_send_to:AsyncUnixDatagram: 已关闭
";
    assert_eq!(out, want);
    assert!(p1.exists(), "AsyncUnixDatagram close 不应删除 socket 文件");
    assert!(p2.exists(), "AsyncUnixDatagram close 不应删除 socket 文件");
    let _ = std::fs::remove_file(&p1);
    let _ = std::fs::remove_file(&p2);
}

/// Unix domain datagram 离线自测：`tests/core/net_unix_dgram.lx`。
/// 覆盖参数校验、未 connect、关闭后拒绝的逐行输出；真实回环与超时见上面两个测试。
#[cfg(unix)]
#[test]
fn unix_dgram_offline_paths() {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../tests/core/net_unix_dgram.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    let want = "\
empty_bind UnixSocket: 路径不能为空
empty_connect UnixSocket: 路径不能为空
long_bind UnixSocket: 路径过长
long_connect UnixSocket: 路径过长
send UnixDatagram: 未 connect
recv UnixDatagram: 未 connect
send_to_empty UnixSocket: 路径不能为空
recv_from_zero UnixDatagram: max 必须大于 0
closed_send UnixDatagram: 已关闭
closed_recv UnixDatagram: 已关闭
closed_send_to UnixDatagram: 已关闭
closed_recv_from UnixDatagram: 已关闭
closed_timeout UnixDatagram: 已关闭
a_empty_bind UnixSocket: 路径不能为空
a_empty_connect UnixSocket: 路径不能为空
a_send AsyncUnixDatagram: 未 connect
a_recv AsyncUnixDatagram: 未 connect
a_send_to_empty UnixSocket: 路径不能为空
a_recv_from_zero UnixDatagram: max 必须大于 0
a_closed true
a_closed_send AsyncUnixDatagram: 已关闭
a_closed_recv_from AsyncUnixDatagram: 已关闭
a_closed_send_to AsyncUnixDatagram: 已关闭
";
    assert_eq!(stdout, want);
}

/// Unix socket 抽象命名空间离线回归：`tests/core/net_unix_abstract.lx`。
#[cfg(unix)]
#[test]
fn unix_abstract_offline_validation() {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../tests/core/net_unix_abstract.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    let want = "\
dgram_bind_empty UnixSocket: 抽象名称不能为空
dgram_connect_empty UnixSocket: 抽象名称不能为空
stream_connect_empty UnixSocket: 抽象名称不能为空
listener_bind_empty UnixSocket: 抽象名称不能为空
dgram_bind_long UnixSocket: 路径过长
stream_connect_long UnixSocket: 路径过长
send_to_empty UnixSocket: 抽象名称不能为空
a_dgram_bind_empty UnixSocket: 抽象名称不能为空
a_stream_connect_empty UnixSocket: 抽象名称不能为空
a_listener_bind_empty UnixSocket: 抽象名称不能为空
a_dgram_bind_long UnixSocket: 路径过长
a_send_to_empty UnixSocket: 抽象名称不能为空
";
    assert_eq!(stdout, want);
}

/// 非 Linux POSIX：有效 `@name` 在同步/异步 Unix 接口统一返回明确不支持错误。
#[cfg(all(unix, not(target_os = "linux")))]
#[test]
fn unix_abstract_unsupported_on_non_linux() {
    let src = r#"use core::net::AsyncUnixDatagram
use core::net::AsyncUnixListener
use core::net::AsyncUnixStream
use core::net::UnixDatagram
use core::net::UnixListener
use core::net::UnixStream

async fn main(): Result<(), str> {
    match UnixDatagram::bind("@lx-abs-demo") {
        Result::Err(m1) => println("dgram_bind " + m1),
        Result::Ok(_) => println("unexpected"),
    }
    match UnixDatagram::connect("@lx-abs-demo") {
        Result::Err(m2) => println("dgram_connect " + m2),
        Result::Ok(_) => println("unexpected"),
    }
    match UnixStream::connect("@lx-abs-demo") {
        Result::Err(m3) => println("stream_connect " + m3),
        Result::Ok(_) => println("unexpected"),
    }
    match UnixListener::bind("@lx-abs-demo") {
        Result::Err(m4) => println("listener_bind " + m4),
        Result::Ok(_) => println("unexpected"),
    }
    let ur = UnixDatagram::unbound()
    let mut u = ur?
    let msg = "x".to_bytes()
    match u.send_to(&msg[..], "@lx-abs-demo") {
        Result::Err(m5) => println("send_to " + m5),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = u.close()
    let a1 = AsyncUnixDatagram::bind("@lx-abs-demo").await
    match a1 {
        Result::Err(m6) => println("a_dgram_bind " + m6),
        Result::Ok(_) => println("unexpected"),
    }
    let a2 = AsyncUnixDatagram::connect("@lx-abs-demo").await
    match a2 {
        Result::Err(m7) => println("a_dgram_connect " + m7),
        Result::Ok(_) => println("unexpected"),
    }
    let a3 = AsyncUnixStream::connect("@lx-abs-demo").await
    match a3 {
        Result::Err(m8) => println("a_stream_connect " + m8),
        Result::Ok(_) => println("unexpected"),
    }
    let a4 = AsyncUnixListener::bind("@lx-abs-demo").await
    match a4 {
        Result::Err(m9) => println("a_listener_bind " + m9),
        Result::Ok(_) => println("unexpected"),
    }
    let au = AsyncUnixDatagram::unbound()
    let mut aud = au?
    let a5 = aud.send_to(&msg[..], "@lx-abs-demo").await
    match a5 {
        Result::Err(m10) => println("a_send_to " + m10),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = aud.close()
    Result::Ok(())
}
"#;
    let (out, err, rc) = run_script("unix_abstract_unsupported.lx", src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
dgram_bind UnixSocket: 当前平台不支持抽象命名空间
dgram_connect UnixSocket: 当前平台不支持抽象命名空间
stream_connect UnixSocket: 当前平台不支持抽象命名空间
listener_bind UnixSocket: 当前平台不支持抽象命名空间
send_to UnixSocket: 当前平台不支持抽象命名空间
a_dgram_bind UnixSocket: 当前平台不支持抽象命名空间
a_dgram_connect UnixSocket: 当前平台不支持抽象命名空间
a_stream_connect UnixSocket: 当前平台不支持抽象命名空间
a_listener_bind UnixSocket: 当前平台不支持抽象命名空间
a_send_to UnixSocket: 当前平台不支持抽象命名空间
";
    assert_eq!(out, want);
}

/// Linux 抽象命名空间真实回环：同步/异步 stream、listener 与 datagram。
#[cfg(target_os = "linux")]
#[test]
fn unix_abstract_namespace_roundtrip() {
    let pid = std::process::id().to_string();
    let src = LINUX_ABSTRACT_SRC.replace("__PID__", &pid);
    let (out, err, rc) = run_script("unix_abstract_linux.lx", &src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = "\
dup_bind true true
stream_recv 4
async_connect_recv 5
async_listener_recv 4
dgram_recv 5 true
dgram_connected_recv 5
a_dgram_recv 5 true
a_dgram_connected_recv 5
";
    assert_eq!(out, want);
}

#[cfg(target_os = "linux")]
const LINUX_ABSTRACT_SRC: &str = r#"use core::net::AsyncUnixDatagram
use core::net::AsyncUnixListener
use core::net::AsyncUnixStream
use core::net::UnixDatagram
use core::net::UnixListener
use core::net::UnixStream

fn startClient(path: str): JoinHandle<Result<i64, str>> {
    spawn_thread {
        clientOnce(path)
    }
}

fn clientOnce(path: str): Result<i64, str> {
    let cr = UnixStream::connect(path)
    let mut c = cr?
    let msg = "ping".to_bytes()
    let sr = c.send(&msg[..])
    sr?
    let cl = c.close()
    cl?
    Result::Ok(4)
}

async fn main(): Result<(), str> {
    let spath = "@lx-abs-stream-__PID__"
    let spath2 = "@lx-abs-a-stream-__PID__"
    let spath3 = "@lx-abs-a-listener-__PID__"
    let dsrv = "@lx-abs-dgram-__PID__-srv"
    let dcli = "@lx-abs-dgram-__PID__-cli"

    let lr = UnixListener::bind(spath)
    let mut listener = lr?
    let dup = UnixListener::bind(spath)
    match dup {
        Result::Ok(_) => println("dup_bind false"),
        Result::Err(m1) => println("dup_bind true " + to_string(m1.len() as i64 > 0)),
    }
    let t = startClient(spath)
    let ar = listener.accept()
    let mut conn = ar?
    let rr = conn.recv(64)
    let got = rr?
    println("stream_recv " + to_string(got.len() as i64))
    let cc = conn.close()
    cc?
    let lc = listener.close()
    lc?
    let jr = t.await
    let _ = jr?

    let l2r = UnixListener::bind(spath2)
    let mut l2 = l2r?
    let acr = AsyncUnixStream::connect(spath2).await
    let mut acli = acr?
    let aar = l2.accept()
    let mut srv2 = aar?
    let msg2 = "async".to_bytes()
    let asr = acli.send(&msg2[..]).await
    asr?
    let r2 = srv2.recv(64)
    let got2 = r2?
    println("async_connect_recv " + to_string(got2.len() as i64))
    let q1 = acli.quiesce().await
    q1?
    let c1 = acli.close()
    c1?
    let c2 = srv2.close()
    c2?
    let c3 = l2.close()
    c3?

    let alr = AsyncUnixListener::bind(spath3).await
    let mut alistener = alr?
    let t2 = startClient(spath3)
    let aacc = alistener.accept().await
    let mut aconn = aacc?
    let arr = aconn.recv(64).await
    let got3 = arr?
    println("async_listener_recv " + to_string(got3.len() as i64))
    let q2 = aconn.quiesce().await
    q2?
    let c4 = aconn.close()
    c4?
    let c5 = alistener.close()
    c5?
    let jr2 = t2.await
    let _ = jr2?

    let sbr = UnixDatagram::bind(dsrv)
    let mut server = sbr?
    let cbr = UnixDatagram::bind(dcli)
    let mut client = cbr?
    let msg3 = "hello".to_bytes()
    let s1 = client.send_to(&msg3[..], dsrv)
    s1?
    let r3 = server.recv_from(64)
    let (d3, peer3) = r3?
    println("dgram_recv " + to_string(d3.len() as i64) + " " + to_string(peer3 == dcli))
    let conr = UnixDatagram::connect(dsrv)
    let mut conn_d = conr?
    let s2 = conn_d.send(&msg3[..])
    s2?
    let r4 = server.recv_from(64)
    let (d4, _) = r4?
    println("dgram_connected_recv " + to_string(d4.len() as i64))
    let c6 = client.close()
    c6?
    let c7 = conn_d.close()
    c7?
    let c8 = server.close()
    c8?

    let ad = "@lx-abs-a-dgram-__PID__"
    let ad2 = "@lx-abs-a-dgram-__PID__-cli"
    let abr = AsyncUnixDatagram::bind(ad).await
    let mut aserver = abr?
    let abr2 = AsyncUnixDatagram::bind(ad2).await
    let mut aclient = abr2?
    let msg4 = "world".to_bytes()
    let as1 = aclient.send_to(&msg4[..], ad).await
    as1?
    let ar4 = aserver.recv_from(64).await
    let (d5, peer5) = ar4?
    println("a_dgram_recv " + to_string(d5.len() as i64) + " " + to_string(peer5 == ad2))
    let acon = AsyncUnixDatagram::connect(ad).await
    let mut aconn_d = acon?
    let as2 = aconn_d.send(&msg4[..]).await
    as2?
    let ar5 = aserver.recv_from(64).await
    let (d6, _) = ar5?
    println("a_dgram_connected_recv " + to_string(d6.len() as i64))
    let c9 = aclient.close()
    c9?
    let c10 = aconn_d.close()
    c10?
    let c11 = aserver.close()
    c11?
    Result::Ok(())
}
"#;

/// 示例离线运行：Linux 走真实回环，其余 POSIX 输出明确不支持并正常退出。
#[cfg(unix)]
#[test]
fn unix_abstract_example_runs() {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../examples/std/unix_abstract.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    let want = if cfg!(target_os = "linux") {
        "recv 4 peer true\n"
    } else {
        "abstract unavailable: UnixSocket: 当前平台不支持抽象命名空间\n"
    };
    assert_eq!(stdout, want);
}

/// UDP 广播与组播选项离线回归：`tests/core/net_udp_options.lx`。
/// IPv4 回环加入/退出允许在无组播接口的平台上返回 Err（只断言不崩溃），
/// 其余参数校验、关闭后拒绝与异步包装输出逐行断言。
#[test]
fn udp_broadcast_and_multicast_options_offline() {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../tests/core/net_udp_options.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    for want in [
        "b1 ok",
        "b0 ok",
        "l4 ok",
        "t4 ok",
        "t4hibad err UdpSocket: 组播 TTL 必须在 0..255",
        "t4neg err UdpSocket: 组播 TTL 必须在 0..255",
        "t6hibad err UdpSocket: 组播 TTL 必须在 0..255",
        "j4bad err udp_multicast: 组播地址必须是 IPv4 字面量",
        "j4ifbad err udp_multicast: 接口地址必须是 IPv4 字面量",
        "j6bad err udp_multicast: 组播地址必须是 IPv6 字面量",
        "j6neg err UdpSocket: 组播接口索引不能为负",
        "lv6neg err UdpSocket: 组播接口索引不能为负",
        "closed err UdpSocket: 已关闭",
        "closed_mcast err UdpSocket: 已关闭",
        "ab ok",
        "al4 ok",
        "at4 ok",
        "at4bad err AsyncUdpSocket: 组播 TTL 必须在 0..255",
        "at6bad err AsyncUdpSocket: 组播 TTL 必须在 0..255",
        "ajbad err udp_multicast: 组播地址必须是 IPv4 字面量",
        "ajifbad err udp_multicast: 接口地址必须是 IPv4 字面量",
        "aj6bad err udp_multicast: 组播地址必须是 IPv6 字面量",
        "aj6neg err AsyncUdpSocket: 组播接口索引不能为负",
        "aclosed err AsyncUdpSocket: 已关闭",
        "aclosed_mcast err AsyncUdpSocket: 已关闭",
    ] {
        assert!(
            stdout.lines().any(|l| l == want),
            "缺少输出 `{want}`；stdout:\n{stdout}"
        );
    }
    for name in ["j4", "lv4"] {
        assert!(
            stdout
                .lines()
                .any(|l| l.starts_with(&format!("{name} ok"))
                    || l.starts_with(&format!("{name} err "))),
            "缺少 `{name}` 输出；stdout:\n{stdout}"
        );
    }
}

/// Unix socket 凭据离线回归：`tests/core/net_unix_credentials.lx`。
#[cfg(unix)]
#[test]
fn unix_credentials_offline_paths() {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../tests/core/net_unix_credentials.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    let want = "\
recv_from_zero UnixDatagram: max 必须大于 0
recv_unconnect UnixDatagram: 未 connect
closed_peer UnixDatagram: 已关闭
closed_passcred UnixDatagram: 已关闭
closed_recv UnixDatagram: 已关闭
closed_recv_from UnixDatagram: 已关闭
a_closed_peer AsyncUnixDatagram: 已关闭
a_closed_passcred AsyncUnixDatagram: 已关闭
a_closed_recv AsyncUnixDatagram: 已关闭
a_closed_recv_from AsyncUnixDatagram: 已关闭
a_unconnect AsyncUnixDatagram: 未 connect
a_zero UnixDatagram: max 必须大于 0
";
    assert_eq!(stdout, want);
}

#[cfg(unix)]
fn id_number(flag: &str) -> String {
    let out = Command::new("id").arg(flag).output().expect("执行 id");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// 非 Linux POSIX：peer_credentials 走 getpeereid（pid=0），
/// SCM_CREDENTIALS 消息凭据统一返回明确不支持错误。
#[cfg(all(unix, not(target_os = "linux")))]
#[test]
fn unix_credentials_non_linux_unsupported() {
    let p1 = unix_sock_path("cred-a");
    let p2 = unix_sock_path("cred-b");
    let p3 = unix_sock_path("cred-c");
    let s1 = p1.to_string_lossy().replace('\\', "\\\\");
    let s2 = p2.to_string_lossy().replace('\\', "\\\\");
    let s3 = p3.to_string_lossy().replace('\\', "\\\\");
    let uid = id_number("-u");
    let gid = id_number("-g");
    let src = format!(
        r#"use core::net::AsyncUnixDatagram
use core::net::AsyncUnixStream
use core::net::UnixDatagram
use core::net::UnixListener
use core::net::UnixStream

fn clientOnce(path: str): Result<i64, str> {{
    let c = UnixStream::connect(path)
    let mut s = c?
    let msg = "ping".to_bytes()
    let _ = s.send(&msg[..])
    let _ = s.close()
    Result::Ok(4)
}}

fn startClient(path: str): JoinHandle<Result<i64, str>> {{
    spawn_thread {{ clientOnce(path) }}
}}

async fn main(): Result<(), str> {{
    let path = "{s1}"
    let b = UnixListener::bind(path)
    let mut listener = b?
    let t = startClient(path)
    let a = listener.accept()
    let mut conn = a?
    let pcr = conn.peer_credentials()
    let pc = pcr?
    println("peer pid=" + to_string(pc.pid as i64) + " uid=" + to_string(pc.uid) + " gid=" + to_string(pc.gid))
    match conn.set_passcred(true) {{
        Result::Err(e1) => println("set_passcred " + e1),
        Result::Ok(_) => println("unexpected"),
    }}
    match conn.recv_with_credentials(16) {{
        Result::Err(e2) => println("recv_cred " + e2),
        Result::Ok(_) => println("unexpected"),
    }}
    let _ = conn.close()
    let _ = listener.close()
    let jr = t.await
    let _ = jr?
    match conn.peer_credentials() {{
        Result::Err(e3) => println("closed_peer " + e3),
        Result::Ok(_) => println("unexpected"),
    }}

    // 异步客户端 peer_credentials 同步查询，无需 await
    let path2 = "{s2}"
    let b2 = UnixListener::bind(path2)
    let mut l2 = b2?
    let acr = AsyncUnixStream::connect(path2).await
    let mut acli = acr?
    let ar = l2.accept()
    let mut asrv = ar?
    let apcr = acli.peer_credentials()
    let apc = apcr?
    println("async_peer pid=" + to_string(apc.pid as i64) + " uid=" + to_string(apc.uid) + " gid=" + to_string(apc.gid))
    match acli.set_passcred(true) {{
        Result::Err(e7) => println("async_set_passcred " + e7),
        Result::Ok(_) => println("unexpected"),
    }}
    let acr2 = acli.recv_with_credentials(16).await
    match acr2 {{
        Result::Err(e8) => println("async_recv_cred " + e8),
        Result::Ok(_) => println("unexpected"),
    }}
    let q = acli.quiesce().await
    q?
    let _ = acli.close()
    let _ = asrv.close()
    let _ = l2.close()

    // datagram：连接后 max=0 校验先于平台检查；未连接 recv_with_credentials 先报未 connect
    let path3 = "{s3}"
    let db = UnixDatagram::bind(path3)
    let mut ds = db?
    match ds.recv_with_credentials(16) {{
        Result::Err(e4) => println("dgram_unconnect " + e4),
        Result::Ok(_) => println("unexpected"),
    }}
    match ds.set_passcred(true) {{
        Result::Err(e5) => println("dgram_passcred " + e5),
        Result::Ok(_) => println("unexpected"),
    }}
    match ds.recv_from_with_credentials(16) {{
        Result::Err(e6) => println("dgram_recv_cred " + e6),
        Result::Ok(_) => println("unexpected"),
    }}
    let _ = ds.close()
    let ao = AsyncUnixDatagram::unbound()
    let mut ad = ao?
    match ad.set_passcred(true) {{
        Result::Err(e9) => println("adgram_passcred " + e9),
        Result::Ok(_) => println("unexpected"),
    }}
    let afr = ad.recv_from_with_credentials(16).await
    match afr {{
        Result::Err(e10) => println("adgram_recv_cred " + e10),
        Result::Ok(_) => println("unexpected"),
    }}
    let aur = ad.recv_with_credentials(16).await
    match aur {{
        Result::Err(e11) => println("adgram_unconnect " + e11),
        Result::Ok(_) => println("unexpected"),
    }}
    let aor = ad.recv_from_with_credentials(0).await
    match aor {{
        Result::Err(e12) => println("adgram_zero " + e12),
        Result::Ok(_) => println("unexpected"),
    }}
    let _ = ad.close()
    Result::Ok(())
}}
"#
    );
    let (out, err, rc) = run_script("unix_creds_nonlinux.lx", &src, &[]);
    let _ = std::fs::remove_file(&p1);
    let _ = std::fs::remove_file(&p2);
    let _ = std::fs::remove_file(&p3);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = format!(
        "\
peer pid=0 uid={uid} gid={gid}
set_passcred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
recv_cred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
closed_peer UnixStream: 已关闭
async_peer pid=0 uid={uid} gid={gid}
async_set_passcred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
async_recv_cred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
dgram_unconnect UnixDatagram: 未 connect
dgram_passcred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
dgram_recv_cred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
adgram_passcred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
adgram_recv_cred UnixSocket: 当前平台不支持 SCM_CREDENTIALS
adgram_unconnect AsyncUnixDatagram: 未 connect
adgram_zero UnixDatagram: max 必须大于 0
"
    );
    assert_eq!(out, want);
}

/// Linux 真实凭据回环：SO_PEERCRED 与 SO_PASSCRED/SCM_CREDENTIALS（stream + datagram）。
#[cfg(target_os = "linux")]
#[test]
fn unix_credentials_linux_roundtrip() {
    let pid = std::process::id().to_string();
    let uid = id_number("-u");
    let gid = id_number("-g");
    let src = LINUX_CRED_SRC.replace("__PID__", &pid);
    let (out, err, rc) = run_script("unix_creds_linux.lx", &src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = format!(
        "\
stream_zero UnixSocket: max 必须大于 0
client_peer pid_pos=true uid={uid} gid={gid}
stream_recv len=4 same_uid=true same_gid=true same_pid=true pid_pos=true uid={uid} gid={gid}
dgram_no_cred UnixSocket: 未收到凭据
dgram_recv len=5 peer_ok=true same_uid=true same_gid=true same_pid=true pid_pos=true uid={uid} gid={gid}
dgram_conn_zero UnixDatagram: max 必须大于 0
"
    );
    assert_eq!(out, want);
}

/// Linux 异步 Unix socket 凭据回环：AsyncUnixStream/AsyncUnixDatagram 的
/// set_passcred + recv_with_credentials/recv_from_with_credentials，含 with_timeout
/// 取消不消费数据、stream EOF 零凭据、未启用 SO_PASSCRED 缺凭据错误。
#[cfg(target_os = "linux")]
#[test]
fn unix_async_credentials_linux_roundtrip() {
    let uid = id_number("-u");
    let gid = id_number("-g");
    let src = LINUX_ASYNC_CRED_SRC.replace("__PID__", &std::process::id().to_string());
    let (out, err, rc) = run_script("async_unix_creds_linux.lx", &src, &[]);
    assert_eq!(rc, 0, "stderr: {err}\nstdout: {out}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let want = format!(
        "\
stream_flags pass_ok=true timeout=true
stream_recv len=4 same_uid=true same_gid=true same_pid=true pid_pos=true uid={uid} gid={gid}
stream_eof len=0 zeros=true
dgram_flags pass_ok=true timeout=true
dgram_recv len=5 peer_ok=true same_uid=true same_gid=true same_pid=true pid_pos=true uid={uid} gid={gid}
dgram_conn_zero UnixDatagram: max 必须大于 0
dgram_no_cred UnixSocket: 未收到凭据
"
    );
    assert_eq!(out, want);
}

#[cfg(target_os = "linux")]
const LINUX_ASYNC_CRED_SRC: &str = r#"use core::net::AsyncUnixDatagram
use core::net::AsyncUnixListener
use core::net::AsyncUnixStream
use core::net::UnixStream

fn clientOnce(path: str): Result<i64, str> {
    let mut s = UnixStream::connect(path)?
    let gr = s.recv(8)
    let g = gr?
    let msg = "ping".to_bytes()
    s.send(&msg[..])?
    let _ = s.close()
    Result::Ok(g.len() as i64)
}

fn startClient(path: str): JoinHandle<Result<i64, str>> {
    spawn_thread { clientOnce(path) }
}

async fn main(): Result<(), str> {
    let spath = "@lx-async-cred-stream-__PID__"
    let b = AsyncUnixListener::bind(spath).await
    let mut listener = b?
    let t = startClient(spath)
    let ar = listener.accept().await
    let mut conn = ar?
    let pcr = conn.peer_credentials()
    let pc = pcr?
    let sp = conn.set_passcred(true)
    let pass_ok = match sp {
        Result::Ok(_) => true,
        Result::Err(_) => false,
    }
    let tr = with_timeout(deadline_in(80), conn.recv_with_credentials(64)).await
    let timeout_ok = match tr {
        Result::Err(_) => true,
        Result::Ok(_) => false,
    }
    println("stream_flags pass_ok=" + to_string(pass_ok) + " timeout=" + to_string(timeout_ok))
    let go = "go".to_bytes()
    let sr = conn.send(&go[..]).await
    sr?
    let rr = conn.recv_with_credentials(64).await
    let pair = rr?
    let rc = pair.1
    println("stream_recv len=" + to_string(pair.0.len() as i64) + " same_uid=" + to_string(rc.uid == pc.uid) + " same_gid=" + to_string(rc.gid == pc.gid) + " same_pid=" + to_string(rc.pid == pc.pid) + " pid_pos=" + to_string(rc.pid > 0) + " uid=" + to_string(rc.uid) + " gid=" + to_string(rc.gid))
    let er = conn.recv_with_credentials(64).await
    let ep = er?
    let ec = ep.1
    println("stream_eof len=" + to_string(ep.0.len() as i64) + " zeros=" + to_string(ec.pid == 0 && ec.uid == 0 && ec.gid == 0))
    let q = conn.quiesce().await
    q?
    let _ = conn.close()
    let _ = listener.close()
    let jr = t.await
    let _ = jr?

    let dpath = "@lx-async-cred-dgram-__PID__-srv"
    let cpath = "@lx-async-cred-dgram-__PID__-cli"
    let sb = AsyncUnixDatagram::bind(dpath).await
    let mut server = sb?
    let cb = AsyncUnixDatagram::bind(cpath).await
    let mut client = cb?
    let ssp = server.set_passcred(true)
    let dpass_ok = match ssp {
        Result::Ok(_) => true,
        Result::Err(_) => false,
    }
    let tr2 = with_timeout(deadline_in(80), server.recv_from_with_credentials(64)).await
    let dtimeout_ok = match tr2 {
        Result::Err(_) => true,
        Result::Ok(_) => false,
    }
    println("dgram_flags pass_ok=" + to_string(dpass_ok) + " timeout=" + to_string(dtimeout_ok))
    let msg = "hello".to_bytes()
    let sr2 = client.send_to(&msg[..], dpath).await
    sr2?
    let fr = server.recv_from_with_credentials(64).await
    let dt = fr?
    let dc = dt.2
    println("dgram_recv len=" + to_string(dt.0.len() as i64) + " peer_ok=" + to_string(dt.1 == cpath) + " same_uid=" + to_string(dc.uid == pc.uid) + " same_gid=" + to_string(dc.gid == pc.gid) + " same_pid=" + to_string(dc.pid == pc.pid) + " pid_pos=" + to_string(dc.pid > 0) + " uid=" + to_string(dc.uid) + " gid=" + to_string(dc.gid))
    let co = AsyncUnixDatagram::connect(dpath).await
    let mut conn_d = co?
    let cz = conn_d.recv_with_credentials(0).await
    match cz {
        Result::Err(e1) => println("dgram_conn_zero " + e1),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = conn_d.close()
    let npath = "@lx-async-cred-dgram-__PID__-nopass"
    let nb = AsyncUnixDatagram::bind(npath).await
    let mut nserver = nb?
    let raw = "x".to_bytes()
    let nsr = client.send_to(&raw[..], npath).await
    nsr?
    let nr = nserver.recv_from_with_credentials(64).await
    match nr {
        Result::Err(e2) => println("dgram_no_cred " + e2),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = nserver.close()
    let _ = client.close()
    let _ = server.close()
    Result::Ok(())
}
"#;

#[cfg(target_os = "linux")]
const LINUX_CRED_SRC: &str = r#"use core::net::UnixDatagram
use core::net::UnixListener
use core::net::UnixStream

fn clientOnce(path: str): Result<i64, str> {
    let c = UnixStream::connect(path)
    let mut s = c?
    let gr = s.recv(8)
    let g = gr?
    let msg = "ping".to_bytes()
    s.send(&msg[..])?
    let pr = s.peer_credentials()
    let pc = pr?
    println("client_peer pid_pos=" + to_string(pc.pid > 0) + " uid=" + to_string(pc.uid) + " gid=" + to_string(pc.gid))
    let _ = s.close()
    Result::Ok(g.len() as i64)
}

fn startClient(path: str): JoinHandle<Result<i64, str>> {
    spawn_thread { clientOnce(path) }
}

fn main(): Result<(), str> {
    let spath = "@lx-cred-stream-__PID__"
    let b = UnixListener::bind(spath)
    let mut listener = b?
    let t = startClient(spath)
    let a = listener.accept()
    let mut conn = a?
    let pcr = conn.peer_credentials()
    let pc = pcr?
    let sp = conn.set_passcred(true)
    sp?
    match conn.recv_with_credentials(0) {
        Result::Err(e7) => println("stream_zero " + e7),
        Result::Ok(_) => println("unexpected"),
    }
    let go = "go".to_bytes()
    conn.send(&go[..])?
    let dr = conn.recv_with_credentials(64)
    let pair = dr?
    let rc = pair.1
    println("stream_recv len=" + to_string(pair.0.len() as i64) + " same_uid=" + to_string(rc.uid == pc.uid) + " same_gid=" + to_string(rc.gid == pc.gid) + " same_pid=" + to_string(rc.pid == pc.pid) + " pid_pos=" + to_string(rc.pid > 0) + " uid=" + to_string(rc.uid) + " gid=" + to_string(rc.gid))
    let _ = conn.close()
    let _ = listener.close()
    let res = t.await
    let _ = res?

    let dpath = "@lx-cred-dgram-__PID__-srv"
    let cpath = "@lx-cred-dgram-__PID__-cli"
    let sb = UnixDatagram::bind(dpath)
    let mut server = sb?
    let cb = UnixDatagram::bind(cpath)
    let mut client = cb?
    // 未启用 SO_PASSCRED 时收到普通数据报没有凭据
    let raw = "a".to_bytes()
    client.send_to(&raw[..], dpath)?
    match server.recv_from_with_credentials(64) {
        Result::Err(e8) => println("dgram_no_cred " + e8),
        Result::Ok(_) => println("unexpected"),
    }
    let ssp = server.set_passcred(true)
    ssp?
    let msg = "hello".to_bytes()
    client.send_to(&msg[..], dpath)?
    let rr = server.recv_from_with_credentials(64)
    let dt = rr?
    let dc = dt.2
    println("dgram_recv len=" + to_string(dt.0.len() as i64) + " peer_ok=" + to_string(dt.1 == cpath) + " same_uid=" + to_string(dc.uid == pc.uid) + " same_gid=" + to_string(dc.gid == pc.gid) + " same_pid=" + to_string(dc.pid == pc.pid) + " pid_pos=" + to_string(dc.pid > 0) + " uid=" + to_string(dc.uid) + " gid=" + to_string(dc.gid))
    let conr = UnixDatagram::connect(dpath)
    let mut conn_d = conr?
    match conn_d.recv_with_credentials(0) {
        Result::Err(e9) => println("dgram_conn_zero " + e9),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = conn_d.close()
    let _ = client.close()
    let _ = server.close()
    Result::Ok(())
}
"#;

/// 异步凭据示例离线运行：Linux 走真实异步回环，其余 POSIX 输出 SCM_CREDENTIALS 不支持。
#[cfg(unix)]
#[test]
fn unix_async_credentials_example_runs() {
    let cleanup = || {
        for p in [
            "/tmp/lx_async_unix_cred_demo.sock",
            "/tmp/lx_async_unix_cred_dgram_demo.sock",
            "/tmp/lx_async_unix_cred_dgram_client.sock",
        ] {
            let _ = std::fs::remove_file(p);
        }
    };
    cleanup();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../examples/async/async_unix_credentials.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    cleanup();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = if cfg!(target_os = "linux") {
        "\
client peer pid_positive=true
stream len=4 same_uid=true same_gid=true same_pid=true pid_positive=true
dgram len=5 peer_ok=true cred_matches_stream=true
"
    } else {
        "credentials unavailable: UnixSocket: 当前平台不支持 SCM_CREDENTIALS\n"
    };
    // 非 Linux 路径不应输出诊断；Linux 路径同理。
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    assert_eq!(stdout, want);
}

/// 示例离线运行：Linux 走真实凭据回环，其余 POSIX 输出 SCM_CREDENTIALS 不支持。
#[cfg(unix)]
#[test]
fn unix_credentials_example_runs() {
    let cleanup = || {
        for p in [
            "/tmp/lx_unix_cred_demo.sock",
            "/tmp/lx_unix_cred_dgram_demo.sock",
            "/tmp/lx_unix_cred_dgram_client.sock",
        ] {
            let _ = std::fs::remove_file(p);
        }
    };
    cleanup();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(format!(
            "{}/../../examples/std/unix_credentials.lx",
            env!("CARGO_MANIFEST_DIR")
        ))
        .output()
        .expect("启动 lx");
    cleanup();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
    let want = if cfg!(target_os = "linux") {
        "\
client peer pid_positive=true
stream len=4 same_uid=true same_gid=true same_pid=true pid_positive=true
dgram len=5 peer_ok=true cred_matches_stream=true
"
    } else {
        "credentials unavailable: UnixSocket: 当前平台不支持 SCM_CREDENTIALS\n"
    };
    assert_eq!(stdout, want);
}

/// 同步 Unix socket SCM_RIGHTS 文件描述符传递：datagram + stream 回环与错误路径（POSIX）。
#[test]
#[cfg(unix)]
fn unix_scm_rights_sync_roundtrip_and_errors() {
    let dir = std::env::temp_dir();
    let tag = format!("{:?}", std::process::id());
    let dgram = dir.join(format!("lx-scm-sync-d-{tag}.sock"));
    let listener = dir.join(format!("lx-scm-sync-l-{tag}.sock"));
    let data_file = dir.join(format!("lx-scm-sync-data-{tag}.txt"));
    let _ = std::fs::remove_file(&dgram);
    let _ = std::fs::remove_file(&listener);
    let _ = std::fs::remove_file(&data_file);
    let src = r#"use core::file::File
use core::net::UnixDatagram
use core::net::UnixListener
use core::net::UnixStream

fn sender(path: str, fp: str): Result<i64, str> {
    let c = UnixStream::connect(path)
    let mut s = c?
    let mut f = File::open(fp)?
    let msg = "s".to_bytes()
    s.send_with_fd(&msg[..], &f)?
    let _ = f.close()?
    let _ = s.close()
    Result::Ok(1)
}

fn main(): Result<(), str> {
    let fp = "__DATA__"
    let mut w = File::create(fp)?
    let bytes = "abcdef".to_bytes()
    w.write(&bytes[..])?
    let _ = w.close()?
    let mut srcf = File::open(fp)?
    defer srcf.close()

    let mut closed_file = File::open(fp)?
    let _ = closed_file.close()?
    let mut dcli = UnixDatagram::unbound()?
    let send = "d".to_bytes()
    match dcli.send_to_with_fd(&send[..], "__DGRAM__", &closed_file) {
        Result::Err(e1) => println("closed_err=" + e1),
        Result::Ok(_) => println("unexpected"),
    }
    let empty = "".to_bytes()
    match dcli.send_to_with_fd(&empty[..], "__DGRAM__", &srcf) {
        Result::Err(e2) => println("empty_err=" + e2),
        Result::Ok(_) => println("unexpected"),
    }

    let mut dserv = UnixDatagram::bind("__DGRAM__")?
    defer dserv.close()
    dcli.send_to_with_fd(&send[..], "__DGRAM__", &srcf)?
    let r = dserv.recv_from_with_fd(64)?
    let mut rf = r.2
    let rd = rf.read(64)?
    println("dgram_data=" + to_string(r.0.len() as i64) + " read=" + to_string(rd.len() as i64))
    let _ = rf.close()?

    let pm = "p".to_bytes()
    dcli.send_to(&pm[..], "__DGRAM__")?
    match dserv.recv_from_with_fd(64) {
        Result::Err(e3) => println("nofd_err=" + e3),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = dcli.close()

    let mut listener = UnixListener::bind("__LISTENER__")?
    let t = spawn_thread { sender("__LISTENER__", "__DATA__") }
    let mut conn = listener.accept()?
    let sr = conn.recv_with_fd(8)?
    let mut sf = sr.1
    let sd = sf.read(64)?
    println("stream_data=" + to_string(sr.0.len() as i64) + " read=" + to_string(sd.len() as i64))
    let _ = sf.close()?
    let _ = conn.close()
    let _ = listener.close()
    let jr = t.await
    let _ = jr?
    Result::Ok(())
}
"#
    .replace("__DATA__", data_file.to_str().unwrap())
    .replace("__DGRAM__", dgram.to_str().unwrap())
    .replace("__LISTENER__", listener.to_str().unwrap());
    let (out, err, code) = run_script("scm-sync", &src, &[]);
    let _ = std::fs::remove_file(&dgram);
    let _ = std::fs::remove_file(&listener);
    let _ = std::fs::remove_file(&data_file);
    let want = "\
closed_err=UnixSocket: 文件描述符已关闭
empty_err=UnixSocket: 发送文件描述符时数据不能为空
dgram_data=1 read=6
nofd_err=UnixSocket: 未收到文件描述符
stream_data=1 read=6
";
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, want);
}

/// 异步 Unix socket SCM_RIGHTS：AsyncUnixStream / AsyncUnixDatagram 发送与接收文件描述符（POSIX）。
#[test]
#[cfg(unix)]
fn unix_scm_rights_async_roundtrip_and_errors() {
    let dir = std::env::temp_dir();
    let tag = format!("{:?}", std::process::id());
    let dgram = dir.join(format!("lx-scm-async-d-{tag}.sock"));
    let listener = dir.join(format!("lx-scm-async-l-{tag}.sock"));
    let data_file = dir.join(format!("lx-scm-async-data-{tag}.txt"));
    let _ = std::fs::remove_file(&dgram);
    let _ = std::fs::remove_file(&listener);
    let _ = std::fs::remove_file(&data_file);
    let src = r#"use core::file::File
use core::net::AsyncUnixDatagram
use core::net::AsyncUnixListener
use core::net::UnixStream

fn clientOnce(path: str, fp: str): Result<i64, str> {
    let c = UnixStream::connect(path)
    let mut s = c?
    let rr = s.recv_with_fd(64)
    let pair = rr?
    let mut f = pair.1
    let rd = f.read(64)?
    let mut f2 = File::open(fp)?
    let back = "ok".to_bytes()
    s.send_with_fd(&back[..], &f2)?
    let _ = f.close()?
    let _ = f2.close()?
    let _ = s.close()
    Result::Ok(rd.len() as i64)
}

fn startClient(path: str, fp: str): JoinHandle<Result<i64, str>> {
    spawn_thread { clientOnce(path, fp) }
}

async fn main(): Result<(), str> {
    let fp = "__DATA__"
    let mut w = File::create(fp)?
    let bytes = "abcdef".to_bytes()
    w.write(&bytes[..])?
    let _ = w.close()?

    let mut closed_file = File::open(fp)?
    let _ = closed_file.close()?
    let mut valid_file = File::open(fp)?

    let mut dcli = AsyncUnixDatagram::unbound()?
    let dp = "__DGRAM__"
    let sb = AsyncUnixDatagram::bind(dp).await
    let mut dserv = sb?

    let send = "d".to_bytes()
    let r1 = dcli.send_to_with_fd(&send[..], dp, &closed_file).await
    match r1 {
        Result::Err(e1) => println("closed_err=" + e1),
        Result::Ok(_) => println("unexpected"),
    }
    let empty = "".to_bytes()
    let r2 = dcli.send_to_with_fd(&empty[..], dp, &valid_file).await
    match r2 {
        Result::Err(e2) => println("empty_err=" + e2),
        Result::Ok(_) => println("unexpected"),
    }

    let send1 = dcli.send_to_with_fd(&send[..], dp, &valid_file).await
    send1?
    let dr = dserv.recv_from_with_fd(64).await
    let dpair = dr?
    let mut dfr = dpair.2
    let drd = dfr.read(64)?
    println("dgram_recv len=" + to_string(dpair.0.len() as i64) + " read=" + to_string(drd.len() as i64))
    let _ = dfr.close()?

    let plain = "p".to_bytes()
    let ps = dcli.send_to(&plain[..], dp).await
    ps?
    let er = dserv.recv_from_with_fd(64).await
    match er {
        Result::Err(e3) => println("nofd_err=" + e3),
        Result::Ok(_) => println("unexpected"),
    }

    let co = AsyncUnixDatagram::connect(dp).await
    let mut dconn = co?
    let mut cfile = File::open(fp)?
    let ctag = "c".to_bytes()
    let cs = dconn.send_with_fd(&ctag[..], &cfile).await
    cs?
    let _ = cfile.close()?
    let cr = dserv.recv_from_with_fd(64).await
    let cpair = cr?
    let mut cfr = cpair.2
    let crd = cfr.read(64)?
    println("dgram_conn_send len=" + to_string(cpair.0.len() as i64) + " read=" + to_string(crd.len() as i64))
    let _ = cfr.close()?
    let rz = dconn.recv_with_fd(0).await
    match rz {
        Result::Err(e4) => println("dgram_conn_recv_err=" + e4),
        Result::Ok(_) => println("unexpected"),
    }
    let _ = dconn.close()
    let _ = dcli.close()
    let _ = dserv.close()
    let _ = valid_file.close()?

    let lp = "__LISTENER__"
    let lb = AsyncUnixListener::bind(lp).await
    let mut listener = lb?
    let t = startClient(lp, fp)
    let ar = listener.accept().await
    let mut conn = ar?
    let mut sf = File::open(fp)?
    let stag = "up".to_bytes()
    let s1 = conn.send_with_fd(&stag[..], &sf).await
    s1?
    let _ = sf.close()?
    let rr = conn.recv_with_fd(64).await
    let pair = rr?
    let mut rf = pair.1
    let rd = rf.read(64)?
    println("stream_recv len=" + to_string(pair.0.len() as i64) + " read=" + to_string(rd.len() as i64))
    let _ = rf.close()?
    let q = conn.quiesce().await
    q?
    let _ = conn.close()
    let _ = listener.close()
    let jr = t.await
    let ck = jr?
    println("client_read=" + to_string(ck))
    Result::Ok(())
}
"#
    .replace("__DATA__", data_file.to_str().unwrap())
    .replace("__DGRAM__", dgram.to_str().unwrap())
    .replace("__LISTENER__", listener.to_str().unwrap());
    let (out, err, code) = run_script("scm-async", &src, &[]);
    let _ = std::fs::remove_file(&dgram);
    let _ = std::fs::remove_file(&listener);
    let _ = std::fs::remove_file(&data_file);
    let want = "\
closed_err=UnixSocket: 文件描述符已关闭
empty_err=UnixSocket: 发送文件描述符时数据不能为空
dgram_recv len=1 read=6
nofd_err=UnixSocket: 未收到文件描述符
dgram_conn_send len=1 read=6
dgram_conn_recv_err=UnixDatagram: max 必须大于 0
stream_recv len=2 read=6
client_read=6
";
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, want);
}

/// Windows 首版：Unix socket SCM_RIGHTS 相关内建包装返回平台不支持。
#[test]
#[cfg(windows)]
fn unix_scm_rights_windows_unsupported() {
    let src = r#"use core::file::File
use core::net::UnixDatagram

fn main(): Result<(), str> {
    let mut f = File::open("C:/Windows/win.ini")
    match UnixDatagram::bind("C:/Temp/lx-scm-windows.sock") {
        Result::Err(e) => println("unsupported=" + e),
        Result::Ok(_) => println("unexpected"),
    }
    Result::Ok(())
}
"#;
    let (out, err, code) = run_script("scm-win", src, &[]);
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert!(out.contains("unsupported="), "output:\n{out}");
}
