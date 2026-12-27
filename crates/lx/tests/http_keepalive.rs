// HTTP/1.1 keep-alive 与连接池集成测试：同步 core::http 与异步 core::http_async 共用
// 一个「每连接多请求」的脚本化服务端（本地 std::net，随机端口，不依赖外网）。
#![allow(non_snake_case)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static NEXT_TEST_PORT: AtomicU16 = AtomicU16::new(26000);

fn bind_test_listener() -> TcpListener {
    loop {
        let port = NEXT_TEST_PORT.fetch_add(1, Ordering::SeqCst);
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            return listener;
        }
    }
}

fn lx_env(args: &[&str], envs: &[(&str, &str)]) -> (String, String, i32) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.args(args);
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

fn run_script(
    name: &str,
    src: &str,
    args: &[&str],
    envs: &[(&str, &str)],
) -> (String, String, i32) {
    let p = std::env::temp_dir().join(format!("lx-ka-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    let mut argv = vec!["run", p.to_str().unwrap(), "--"];
    argv.extend_from_slice(args);
    lx_env(&argv, envs)
}

#[derive(Default)]
struct KaStats {
    conns: usize,
    reqs: usize,
    max_per_conn: usize,
}

// 每连接多请求的 HTTP/1.1 服务端：按路径返回固定响应（不显式关闭时一律 keep-alive）。
// 计数：conns = 已 accept 的连接数；reqs = 已处理请求数；max = 单连接最多处理的请求数。
fn keepalive_server(stop: Arc<AtomicBool>) -> (u16, Arc<Mutex<KaStats>>, thread::JoinHandle<()>) {
    let listener = bind_test_listener();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stats = Arc::new(Mutex::new(KaStats::default()));
    let stats_srv = stats.clone();
    let h = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut handles: Vec<thread::JoinHandle<()>> = Vec::new();
        while !stop.load(Ordering::SeqCst) && Instant::now() < deadline {
            match listener.accept() {
                Ok((c, _)) => {
                    c.set_nonblocking(false).unwrap();
                    stats_srv.lock().unwrap().conns += 1;
                    let st = stats_srv.clone();
                    handles.push(thread::spawn(move || serve_conn(c, st)));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(3));
                }
                Err(_) => break,
            }
        }
        for h in handles {
            let _ = h.join();
        }
    });
    (port, stats, h)
}

fn serve_conn(mut c: TcpStream, stats: Arc<Mutex<KaStats>>) {
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut local = 0usize;
    loop {
        let mut data: Vec<u8> = Vec::new();
        let mut tmp = [0u8; 1024];
        while !data.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = match c.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            data.extend_from_slice(&tmp[..n]);
        }
        if !data.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        let head_end = data.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8_lossy(&data[..head_end]).to_string();
        let mut lines = head.lines();
        let first = lines.next().unwrap_or("");
        let parts: Vec<&str> = first.split_whitespace().collect();
        let method = parts.first().copied().unwrap_or("");
        let path = parts.get(1).copied().unwrap_or("/");
        let mut content_length = 0usize;
        let mut conn_close_req = false;
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
                if k.trim().eq_ignore_ascii_case("connection")
                    && v.to_ascii_lowercase().contains("close")
                {
                    conn_close_req = true;
                }
            }
        }
        let mut body = data[head_end..].to_vec();
        while body.len() < content_length {
            let n = match c.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(content_length);
        local += 1;
        {
            let mut s = stats.lock().unwrap();
            s.reqs += 1;
            if local > s.max_per_conn {
                s.max_per_conn = local;
            }
        }
        let mut close_after = conn_close_req;
        let resp: Vec<u8> = match path {
            "/hello" => b"HTTP/1.1 200 OK\r\nX-Test: AbC\r\nContent-Length: 11\r\n\r\nhello world".to_vec(),
            "/chunked" => {
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;ext=1\r\nHello\r\n6\r\n world\r\n0\r\n\r\n".to_vec()
            }
            "/chunked-t" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\nX-Trailer: 1\r\n\r\n".to_vec(),
            "/close" => {
                close_after = true;
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nbye!!".to_vec()
            }
            "/eof" => {
                close_after = true;
                b"HTTP/1.1 200 OK\r\n\r\neof-body".to_vec()
            }
            "/http10" => {
                close_after = true;
                b"HTTP/1.0 200 OK\r\nContent-Length: 3\r\n\r\nold".to_vec()
            }
            "/stale" => {
                // 声称可保持连接，但回完就关：客户端池里的这条连接已陈旧
                close_after = true;
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()
            }
            "/head" => {
                if method == "HEAD" {
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n".to_vec()
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n12345".to_vec()
                }
            }
            "/echo" => {
                let mut payload = format!("{}:", method).into_bytes();
                payload.extend_from_slice(&body);
                let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", payload.len()).into_bytes();
                r.extend_from_slice(&payload);
                r
            }
            "/stat" => {
                let s = stats.lock().unwrap();
                let payload = format!("conns={} reqs={} max={}\n", s.conns, s.reqs, s.max_per_conn);
                let mut r = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", payload.len()).into_bytes();
                r.extend_from_slice(payload.as_bytes());
                r
            }
            _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
        };
        if c.write_all(&resp).is_err() || c.flush().is_err() {
            break;
        }
        if close_after {
            break;
        }
    }
    // 连接结束（对端关闭或服务端主动关闭）
    let _ = c.shutdown(std::net::Shutdown::Both);
}

// 同步客户端：hello → chunked → POST echo → chunked（带 trailer）→ HEAD 全部复用同一条连接；
// close_all 关闭 1 条；再 /stat 用新连接核对 conns/reqs/max。
#[test]
fn sync_http_keepalive_reuses_connection_and_close_all() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, _stats, server) = keepalive_server(stop.clone());
    let base = format!("http://127.0.0.1:{port}");
    let script = format!(
        r#"use core::http::HttpResponse;
use core::http::get;
use core::http::post;
use core::http::HttpRequest;
use core::http::close_all;

fn show(label: str, r: HttpResponse?) {{
    match r {{
        Some(res) => println(`${{label}} ${{res.status}} ${{res.text()}}`),
        None => {{}},
    }}
}}

fn main() {{
    println("initial " + to_string(close_all()))
    let rr: HttpResponse? = get("{base}/hello") or {{ println("hello ERR " + e); let n: HttpResponse? = None; n }}
    show("hello", rr)
    let rr: HttpResponse? = get("{base}/chunked") or {{ println("chunked ERR " + e); let n: HttpResponse? = None; n }}
    show("chunked", rr)
    let rr: HttpResponse? = post("{base}/echo", "text/plain", "abc") or {{ println("post ERR " + e); let n: HttpResponse? = None; n }}
    show("post", rr)
    let rr: HttpResponse? = get("{base}/chunked-t") or {{ println("chunked_t ERR " + e); let n: HttpResponse? = None; n }}
    show("chunked_t", rr)
    let mut hreq = HttpRequest::new("HEAD", "{base}/head")
    let rr: HttpResponse? = hreq.send() or {{ println("head ERR " + e); let n: HttpResponse? = None; n }}
    show("head", rr)
    println("pooled " + to_string(close_all()))
    println("pooled2 " + to_string(close_all()))
    let rr: HttpResponse? = get("{base}/stat") or {{ println("stat ERR " + e); let n: HttpResponse? = None; n }}
    show("stat", rr)
    println("after_stat " + to_string(close_all()))
}}
"#
    );
    let (out, err, rc) = run_script("sync_keepalive.lx", &script, &[], &[]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "initial 0\n\
         hello 200 hello world\n\
         chunked 200 Hello world\n\
         post 200 POST:abc\n\
         chunked_t 200 ok\n\
         head 200 \n\
         pooled 1\n\
         pooled2 0\n\
         stat 200 conns=2 reqs=6 max=5\n\n\
         after_stat 1\n"
    );
}

// 同步客户端：Connection: close、读到 EOF 定界、HTTP/1.0 响应都不入池；
// 紧接的请求各开新连接；close_all 返回 0。
#[test]
fn sync_http_non_reusable_responses_are_not_pooled() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, _stats, server) = keepalive_server(stop.clone());
    let base = format!("http://127.0.0.1:{port}");
    let script = format!(
        r#"use core::http::HttpResponse;
use core::http::get;
use core::http::close_all;

fn show(label: str, r: HttpResponse?) {{
    match r {{
        Some(res) => println(`${{label}} ${{res.status}} ${{res.text()}}`),
        None => {{}},
    }}
}}

fn main() {{
    let rr: HttpResponse? = get("{base}/close") or {{ println("close ERR " + e); let n: HttpResponse? = None; n }}
    show("close", rr)
    let rr: HttpResponse? = get("{base}/hello") or {{ println("after_close ERR " + e); let n: HttpResponse? = None; n }}
    show("after_close", rr)
    println("mid " + to_string(close_all()))
    let rr: HttpResponse? = get("{base}/eof") or {{ println("eof ERR " + e); let n: HttpResponse? = None; n }}
    show("eof", rr)
    println("eof_pool " + to_string(close_all()))
    let rr: HttpResponse? = get("{base}/http10") or {{ println("http10 ERR " + e); let n: HttpResponse? = None; n }}
    show("http10", rr)
    println("http10_pool " + to_string(close_all()))
    let rr: HttpResponse? = get("{base}/stat") or {{ println("stat ERR " + e); let n: HttpResponse? = None; n }}
    show("stat", rr)
    println("after_stat " + to_string(close_all()))
}}
"#
    );
    let (out, err, rc) = run_script("sync_keepalive_noreuse.lx", &script, &[], &[]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "close 200 bye!!\n\
         after_close 200 hello world\n\
         mid 1\n\
         eof 200 eof-body\n\
         eof_pool 0\n\
         http10 200 old\n\
         http10_pool 0\n\
         stat 200 conns=5 reqs=5 max=1\n\n\
         after_stat 1\n"
    );
}

// 同步客户端：复用池里已被对端关掉的陈旧连接时，幂等方法（GET）自动换新连接重放一次。
#[test]
fn sync_http_retries_stale_pooled_connection() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, _stats, server) = keepalive_server(stop.clone());
    let base = format!("http://127.0.0.1:{port}");
    let script = format!(
        r#"use core::http::HttpResponse;
use core::http::get;
use core::http::close_all;

fn show(label: str, r: HttpResponse?) {{
    match r {{
        Some(res) => println(`${{label}} ${{res.status}} ${{res.text()}}`),
        None => {{}},
    }}
}}

fn main() {{
    let rr: HttpResponse? = get("{base}/stale") or {{ println("stale ERR " + e); let n: HttpResponse? = None; n }}
    show("stale", rr)
    let rr: HttpResponse? = get("{base}/hello") or {{ println("after ERR " + e); let n: HttpResponse? = None; n }}
    show("after", rr)
    println("pooled " + to_string(close_all()))
    let rr: HttpResponse? = get("{base}/stat") or {{ println("stat ERR " + e); let n: HttpResponse? = None; n }}
    show("stat", rr)
}}
"#
    );
    let (out, err, rc) = run_script("sync_keepalive_stale.lx", &script, &[], &[]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    // stale 的连接立刻被服务端关闭：GET /hello 要么 peek 发现已关直接新建，
    // 要么复用后失败再重放新建 —— 两种路径都只多出 1 条连接。
    assert_eq!(
        out,
        "stale 200 ok\n\
         after 200 hello world\n\
         pooled 1\n\
         stat 200 conns=3 reqs=3 max=1\n\n"
    );
}

// 同步客户端：LX_HTTP_IDLE_MS=0 关闭池复用（每请求新建连接、close_all 恒 0）。
#[test]
fn sync_http_pool_disabled_by_idle_ms_zero() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, _stats, server) = keepalive_server(stop.clone());
    let base = format!("http://127.0.0.1:{port}");
    let script = format!(
        r#"use core::http::HttpResponse;
use core::http::get;
use core::http::close_all;

fn get_show(label: str, url: str) {{
    let rr: HttpResponse? = get(url) or {{ println("label ERR " + e); let n: HttpResponse? = None; n }}
    match rr {{
        Some(res) => println(`${{label}} ${{res.status}} ${{res.text()}}`),
        None => {{}},
    }}
}}

fn main() {{
    get_show("a", "{base}/hello")
    println("p1 " + to_string(close_all()))
    get_show("b", "{base}/hello")
    get_show("stat", "{base}/stat")
}}
"#
    );
    let (out, err, rc) = run_script(
        "sync_keepalive_off.lx",
        &script,
        &[],
        &[("LX_HTTP_IDLE_MS", "0")],
    );
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "a 200 hello world\n\
         p1 0\n\
         b 200 hello world\n\
         stat 200 conns=3 reqs=3 max=1\n\n"
    );
}

// 异步客户端：hello → chunked → POST 复用同一条连接；close_all 关 1 条；
// 之后再请求新建连接；服务端 /stale（回完即关）后的 GET 走陈旧连接重放兜底。
#[test]
fn async_http_keepalive_reuses_connection_and_close_all() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, _stats, server) = keepalive_server(stop.clone());
    let port_s = port.to_string();
    let script = r#"use core::http::HttpResponse;
use core::http_async::get;
use core::http_async::post;
use core::http_async::close_all;

fn show(label: str, r: HttpResponse?) {
    match r {
        Some(res) => println(`${label} ${res.status} ${res.text()}`),
        None => {},
    }
}

async fn main(): () raise str {
    let base = "http://127.0.0.1:" + args()[0]
    println("initial " + to_string(close_all()))
    let r1: HttpResponse? = get(base + "/hello").await or { println(`hello ERR ${e}`); let n: HttpResponse? = None; n }
    show("hello", r1)
    let r2: HttpResponse? = get(base + "/chunked").await or { println(`chunked ERR ${e}`); let n: HttpResponse? = None; n }
    show("chunked", r2)
    let r3: HttpResponse? = post(base + "/echo", "text/plain", "abc").await or { println(`post ERR ${e}`); let n: HttpResponse? = None; n }
    show("post", r3)
    println("pooled " + to_string(close_all()))
    let r4: HttpResponse? = get(base + "/chunked-t").await or { println(`chunked_t ERR ${e}`); let n: HttpResponse? = None; n }
    show("chunked_t", r4)
    let r5: HttpResponse? = get(base + "/stale").await or { println(`stale ERR ${e}`); let n: HttpResponse? = None; n }
    show("stale", r5)
    let r6: HttpResponse? = get(base + "/hello").await or { println(`after ERR ${e}`); let n: HttpResponse? = None; n }
    show("after", r6)
    println("pooled2 " + to_string(close_all()))
    let r7: HttpResponse? = get(base + "/stat").await or { println(`stat ERR ${e}`); let n: HttpResponse? = None; n }
    show("stat", r7)

}
"#;
    let (out, err, rc) = run_script("async_keepalive.lx", script, &[&port_s], &[]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    // 连接数：conn1 = hello/chunked/post；close_all 后 conn2 = chunked-t/stale(关闭)；
    // after 重放新建 conn3；stat 新建 conn4。reqs = 7，单连接上限 3。
    assert_eq!(
        out,
        "initial 0\n\
         hello 200 hello world\n\
         chunked 200 Hello world\n\
         post 200 POST:abc\n\
         pooled 1\n\
         chunked_t 200 ok\n\
         stale 200 ok\n\
         after 200 hello world\n\
         pooled2 1\n\
         stat 200 conns=4 reqs=7 max=3\n\n"
    );
}

// 异步客户端：LX_HTTP_IDLE_MS 控制空闲回收（120ms 后过期 → 下次请求新建连接）；
// LX_HTTP_IDLE_MS=0 完全不复用。
#[test]
fn async_http_pool_idle_timeout() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, _stats, server) = keepalive_server(stop.clone());
    let port_s = port.to_string();
    let script = r#"use core::http::HttpResponse;
use core::http_async::get;
use core::http_async::close_all;

fn show(label: str, r: HttpResponse?) {
    match r {
        Some(res) => println(`${label} ${res.status} ${res.text()}`),
        None => {},
    }
}

async fn main(): () raise str {
    let base = "http://127.0.0.1:" + args()[0]
    let r1: HttpResponse? = get(base + "/hello").await or { println(`a ERR ${e}`); let n: HttpResponse? = None; n }
    show("a", r1)
    sleep(260).await
    let r2: HttpResponse? = get(base + "/hello").await or { println(`b ERR ${e}`); let n: HttpResponse? = None; n }
    show("b", r2)
    println("pooled " + to_string(close_all()))
    let r3: HttpResponse? = get(base + "/stat").await or { println(`stat ERR ${e}`); let n: HttpResponse? = None; n }
    show("stat", r3)

}
"#;
    let (out, err, rc) = run_script(
        "async_keepalive_idle.lx",
        script,
        &[&port_s],
        &[("LX_HTTP_IDLE_MS", "120")],
    );
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "a 200 hello world\n\
         b 200 hello world\n\
         pooled 1\n\
         stat 200 conns=3 reqs=3 max=1\n\n"
    );

    // 同一脚本在 LX_HTTP_IDLE_MS=0 下：不复用，close_all 恒 0
    let stop2 = Arc::new(AtomicBool::new(false));
    let (port2, _s2, server2) = keepalive_server(stop2.clone());
    let port2_s = port2.to_string();
    let script2 = r#"use core::http::HttpResponse;
use core::http_async::get;
use core::http_async::close_all;

fn show(label: str, r: HttpResponse?) {
    match r {
        Some(res) => println(`${label} ${res.status} ${res.text()}`),
        None => {},
    }
}

async fn main(): () raise str {
    let base = "http://127.0.0.1:" + args()[0]
    let r1: HttpResponse? = get(base + "/hello").await or { println(`a ERR ${e}`); let n: HttpResponse? = None; n }
    show("a", r1)
    println("pooled " + to_string(close_all()))
    let r2: HttpResponse? = get(base + "/hello").await or { println(`b ERR ${e}`); let n: HttpResponse? = None; n }
    show("b", r2)
    let r3: HttpResponse? = get(base + "/stat").await or { println(`stat ERR ${e}`); let n: HttpResponse? = None; n }
    show("stat", r3)

}
"#;
    let (out2, err2, rc2) = run_script(
        "async_keepalive_off.lx",
        script2,
        &[&port2_s],
        &[("LX_HTTP_IDLE_MS", "0")],
    );
    stop2.store(true, Ordering::SeqCst);
    let _ = server2.join();
    assert_eq!(rc2, 0, "stderr: {err2}");
    assert!(err2.is_empty(), "不应有诊断：{err2}");
    assert_eq!(
        out2,
        "a 200 hello world\n\
         pooled 0\n\
         b 200 hello world\n\
         stat 200 conns=3 reqs=3 max=1\n\n"
    );
}

// 异步客户端：Connection: close / EOF 定界响应不入异步池（与同步池互不串用）。
#[test]
fn async_http_non_reusable_responses_are_not_pooled() {
    let stop = Arc::new(AtomicBool::new(false));
    let (port, _stats, server) = keepalive_server(stop.clone());
    let port_s = port.to_string();
    let script = r#"use core::http::HttpResponse;
use core::http_async::get;
use core::http_async::close_all;

fn show(label: str, r: HttpResponse?) {
    match r {
        Some(res) => println(`${label} ${res.status} ${res.text()}`),
        None => {},
    }
}

async fn main(): () raise str {
    let base = "http://127.0.0.1:" + args()[0]
    let r1: HttpResponse? = get(base + "/close").await or { println(`close ERR ${e}`); let n: HttpResponse? = None; n }
    show("close", r1)
    println("p1 " + to_string(close_all()))
    let r2: HttpResponse? = get(base + "/eof").await or { println(`eof ERR ${e}`); let n: HttpResponse? = None; n }
    show("eof", r2)
    println("p2 " + to_string(close_all()))
    let r3: HttpResponse? = get(base + "/hello").await or { println(`hello ERR ${e}`); let n: HttpResponse? = None; n }
    show("hello", r3)
    println("p3 " + to_string(close_all()))
    let r4: HttpResponse? = get(base + "/stat").await or { println(`stat ERR ${e}`); let n: HttpResponse? = None; n }
    show("stat", r4)

}
"#;
    let (out, err, rc) = run_script("async_keepalive_noreuse.lx", script, &[&port_s], &[]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "close 200 bye!!\n\
         p1 0\n\
         eof 200 eof-body\n\
         p2 0\n\
         hello 200 hello world\n\
         p3 1\n\
         stat 200 conns=4 reqs=4 max=1\n\n"
    );
}
