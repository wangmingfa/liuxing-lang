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
