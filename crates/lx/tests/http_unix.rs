// HTTP over Unix domain socket 集成测试：同步/异步 HTTP/1.1、POST、重定向、连接池复用与按 socket 路径隔离。
#![allow(non_snake_case)]

use std::path::PathBuf;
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

fn write_script(name: &str, src: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("lx-http-unix-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    p
}

#[test]
fn http_unix_offline_validation() {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("tests/core/http_unix.lx");
    let (out, err, rc) = lx(&["run", entry.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr:\n{err}");
    let want = "\
sync get HTTP: Unix socket 路径不能为空
sync post HTTP: Unix socket 路径不能为空
sync post_bytes HTTP: Unix socket 路径不能为空
set empty HTTP: Unix socket 路径不能为空
set ok
cleared
bad url HTTP: 仅支持 http:// 或 https:// URL
async empty HTTP: Unix socket 路径不能为空
async redirects HTTP: 重定向次数必须在 0..10
";
    assert_eq!(out, want, "stderr:\n{err}");
}

#[cfg(unix)]
mod unix_http {
    use super::*;
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    struct TestServer {
        path: PathBuf,
        stop: Arc<AtomicBool>,
        accepts: Arc<AtomicUsize>,
        requests: Arc<Mutex<Vec<String>>>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl TestServer {
        fn start(path: PathBuf, body: &'static str) -> TestServer {
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path).expect("绑定测试 Unix socket 失败");
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let accepts = Arc::new(AtomicUsize::new(0));
            let requests = Arc::new(Mutex::new(Vec::new()));
            let stop2 = stop.clone();
            let accepts2 = accepts.clone();
            let requests2 = requests.clone();
            let handle = thread::spawn(move || {
                while !stop2.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            accepts2.fetch_add(1, Ordering::SeqCst);
                            let reqs = requests2.clone();
                            let st = stop2.clone();
                            thread::spawn(move || handle_conn(stream, body, reqs, st));
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            TestServer {
                path,
                stop,
                accepts,
                requests,
                handle: Some(handle),
            }
        }

        fn finish(mut self) -> (usize, Vec<String>) {
            // 先给处理线程一点时间写回计数/日志，再停 accept 循环并清理 socket 文件。
            thread::sleep(Duration::from_millis(80));
            self.stop.store(true, Ordering::SeqCst);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
            let _ = std::fs::remove_file(&self.path);
            let accepts = self.accepts.load(Ordering::SeqCst);
            let requests = self.requests.lock().unwrap().clone();
            (accepts, requests)
        }
    }

    fn handle_conn(
        mut stream: UnixStream,
        body: &'static str,
        requests: Arc<Mutex<Vec<String>>>,
        stop: Arc<AtomicBool>,
    ) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
        let mut buf: Vec<u8> = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let head_end = loop {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break Some(pos);
                }
                match stream.read(&mut tmp) {
                    Ok(0) => return,
                    Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    Err(e)
                        if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
                    {
                        if stop.load(Ordering::SeqCst) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            };
            let Some(pos) = head_end else { return };
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let first = head.lines().next().unwrap_or("").to_string();
            let mut content_length = 0usize;
            for line in head.lines().skip(1) {
                let lower = line.to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("content-length:") {
                    content_length = rest.trim().parse().unwrap_or(0);
                }
            }
            let total = pos + 4 + content_length;
            while buf.len() < total {
                match stream.read(&mut tmp) {
                    Ok(0) => return,
                    Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    Err(e)
                        if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
                    {
                        if stop.load(Ordering::SeqCst) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
            let req_body = buf[pos + 4..total].to_vec();
            buf.drain(..total);
            let parts: Vec<&str> = first.split_whitespace().collect();
            let method = parts.first().copied().unwrap_or("");
            let target = parts.get(1).copied().unwrap_or("/");
            requests.lock().unwrap().push(format!(
                "{method} {target} {}",
                String::from_utf8_lossy(&req_body)
            ));
            let response = if target == "/redir" {
                "HTTP/1.1 302 Found\r\nLocation: /hello\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n"
                    .to_string()
            } else if target == "/post" {
                let b = String::from_utf8_lossy(&req_body);
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
                    req_body.len(),
                    b
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{}",
                    body.len(),
                    body
                )
            };
            if stream.write_all(response.as_bytes()).is_err() {
                return;
            }
            let _ = stream.flush();
        }
    }

    #[test]
    fn http_unix_sync_pool_redirect_and_isolation() {
        let pid = std::process::id();
        let s1 = format!("/tmp/lx-http-unix-s1-{pid}.sock");
        let s2 = format!("/tmp/lx-http-unix-s2-{pid}.sock");
        let srv1 = TestServer::start(PathBuf::from(&s1), "one");
        let srv2 = TestServer::start(PathBuf::from(&s2), "two");
        let src = format!(
            r#"use core::http::HttpRequest
use core::http::get_unix
use core::http::post_unix

fn main(): Result<(), str> {{
    let r1 = get_unix("{s1}", "http://localhost/hello")?
    println("1:" + r1.text())
    let r2 = post_unix("{s1}", "http://localhost/post", "text/plain", "abc")?
    println("2:" + r2.text())
    let mut req = HttpRequest::get("http://localhost/redir")
    req.set_unix_socket("{s1}")?
    req.set_follow_redirects(2)?
    let r3 = req.send()?
    println("3:" + r3.text())
    let r4 = get_unix("{s2}", "http://localhost/hello")?
    println("4:" + r4.text())
    let r5 = get_unix("{s1}", "http://localhost/hello")?
    println("5:" + r5.text())
    Result::Ok(())
}}
"#
        );
        let p = write_script("sync.lx", &src);
        let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
        assert_eq!(rc, 0, "stderr:\n{err}");
        assert_eq!(out, "1:one\n2:abc\n3:one\n4:two\n5:one\n", "stderr:\n{err}");
        let (a1, r1) = srv1.finish();
        let (a2, r2) = srv2.finish();
        assert_eq!(a1, 1, "sock1 应复用 1 条连接，实际 {a1}");
        assert_eq!(a2, 1, "sock2 应复用 1 条连接，实际 {a2}");
        assert_eq!(
            r1,
            vec![
                "GET /hello ",
                "POST /post abc",
                "GET /redir ",
                "GET /hello ",
                "GET /hello ",
            ]
        );
        assert_eq!(r2, vec!["GET /hello "]);
    }

    #[test]
    fn http_unix_async_pool_redirect_and_isolation() {
        let pid = std::process::id();
        let s1 = format!("/tmp/lx-http-unix-as1-{pid}.sock");
        let s2 = format!("/tmp/lx-http-unix-as2-{pid}.sock");
        let srv1 = TestServer::start(PathBuf::from(&s1), "one");
        let srv2 = TestServer::start(PathBuf::from(&s2), "two");
        let src = format!(
            r#"use core::http::HttpResponse
use core::http_async::get_unix
use core::http_async::post_unix
use core::http_async::request_unix

async fn main(): Result<(), str> {{
    let a1 = get_unix("{s1}", "http://localhost/hello").await
    let r1: HttpResponse = a1?
    println("1:" + r1.text())
    let a2 = post_unix("{s1}", "http://localhost/post", "text/plain", "abc").await
    let r2: HttpResponse = a2?
    println("2:" + r2.text())
    let hs: Vec<(str, str)> = Vec::new()
    let bd: Vec<u8> = Vec::new()
    let a3 = request_unix("{s1}", "GET", "http://localhost/redir", &hs, "", &bd[..], false, 2).await
    let r3: HttpResponse = a3?
    println("3:" + r3.text())
    let a4 = get_unix("{s2}", "http://localhost/hello").await
    let r4: HttpResponse = a4?
    println("4:" + r4.text())
    let a5 = get_unix("{s1}", "http://localhost/hello").await
    let r5: HttpResponse = a5?
    println("5:" + r5.text())
    Result::Ok(())
}}
"#
        );
        let p = write_script("async.lx", &src);
        let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
        assert_eq!(rc, 0, "stderr:\n{err}");
        assert_eq!(out, "1:one\n2:abc\n3:one\n4:two\n5:one\n", "stderr:\n{err}");
        let (a1, r1) = srv1.finish();
        let (a2, r2) = srv2.finish();
        assert_eq!(a1, 1, "sock1 应复用 1 条连接，实际 {a1}");
        assert_eq!(a2, 1, "sock2 应复用 1 条连接，实际 {a2}");
        assert_eq!(
            r1,
            vec![
                "GET /hello ",
                "POST /post abc",
                "GET /redir ",
                "GET /hello ",
                "GET /hello ",
            ]
        );
        assert_eq!(r2, vec!["GET /hello "]);
    }
}
