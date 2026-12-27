// TLS 客户端集成测试：动态加载系统 OpenSSL 的 https 往返、证书/主机名校验、
// 依赖缺失 panic 提示，以及异步 https 客户端；无 OpenSSL 或 Python 的环境按需跳过。
#![allow(non_snake_case)]

use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const CA_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIIDCzCCAfOgAwIBAgIUM/YV6n0xB/Ds6oX6TwvMK0LpYA0wDQYJKoZIhvcNAQEL
BQAwFTETMBEGA1UEAwwKbHgtdGVzdC1jYTAeFw0yNjEyMTgxMDI5MjBaFw0zNjEy
MTUxMDI5MjBaMBUxEzARBgNVBAMMCmx4LXRlc3QtY2EwggEiMA0GCSqGSIb3DQEB
AQUAA4IBDwAwggEKAoIBAQCoPQTgIzhFBiFMvQwl9mAGJ1ZmoRApI1eowky6M6gS
DRRDwgL279wnZK6q55tMLbATcUktdpAzxZBIiz9DYUWNRl0n0pRXH1BKcmfHq4AK
6wyWXI1VWA/EMTQKxWQShgcIwg8LGo76QA+lZXKbJ0MZuuaxKhgCMbm9b85mhUi5
zpzlT7r9Gn3QI6XiHCSmviUDq1Mf7VsOKm0BE4M4QjujJQO6GRXpLW77YJ8Llyya
OrEEoH1SmLXSjmXldnNBYGYuyhVq/pX/rhzT5iLctDo/kEVbSKNJ+7fLSw9IVPYa
06XIWAyNZm5fn4WECe9Oe2dsWyk5b3Fl2MB5F+QNW7+7AgMBAAGjUzBRMB0GA1Ud
DgQWBBTGcYKuZ4XiO0jO6lEMD4W34lmb+DAfBgNVHSMEGDAWgBTGcYKuZ4XiO0jO
6lEMD4W34lmb+DAPBgNVHRMBAf8EBTADAQH/MA0GCSqGSIb3DQEBCwUAA4IBAQAC
x/H3u0j1gp9aH9iE6WKmRkaVt2HhJHkTMbBIVCV5j/yXCpZA9RkV0iiyJp9Lmost
hmMzhuuN63yHuq8rvhWOIN9BbwnjhS5ugbUhsw8FALOsDSQfHGk9NXXIOxyx3r2x
Bk8GLKlAj6jKG/Fwd4qZDZ4kO0HORa+zVH2WUy6S6eEeXsvzf59ECCj8HRd7pvuo
mL6IROPYXvF/WambjO3J84LGXIRmVi9i3/OIvR37LM5d0U1XVvhWp2KT6OMxWMRp
Jtul0fcRrMuvF01vfbLzM77viOdmx+U8SbSb2sSnTtUDZwyxRWfoSoL6QrUukpN/
MJBXpc4plK9/giEGcC6P
-----END CERTIFICATE-----
"#;
const SRV_CERT_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIIDFTCCAf2gAwIBAgIUDAaXC87tv98NOdGDhRQaeIegQ5IwDQYJKoZIhvcNAQEL
BQAwFTETMBEGA1UEAwwKbHgtdGVzdC1jYTAeFw0yNjEyMTgxMDI5MjBaFw0zNjEy
MTUxMDI5MjBaMBQxEjAQBgNVBAMMCWxvY2FsaG9zdDCCASIwDQYJKoZIhvcNAQEB
BQADggEPADCCAQoCggEBALkksyWhDLG+FA0sgCbMx0io7Jv32RFO/UHAMJ+HVYKb
kq5Xv5s4vu3/nOU43wt/7taD4hemqVOC2m2vbsKJ9SvKrT9sdH6WAvkHXnEEzlNf
ThU3oPkQI0QUew64ihSZ+m8vEHC4ShxG+jwpHoJSHIEgSNv2IuKszm69RofOxT7z
k2V6NzpBrJHEZc+ekJ9eqvppm6P4HLzcOuBGHNqgfOOd83yLJ9O1CpR4AAgq0XqB
zFvkMMk8VFOHzI41oSdCBYQEicIbnLcxoWxmj4dx7ZULwW6lz2kQ8XzUPJxUUFgs
Dro1QlFp9/IOITu8jayrcS5JPCHgKrkNsg9H6l5BVaMCAwEAAaNeMFwwGgYDVR0R
BBMwEYIJbG9jYWxob3N0hwR/AAABMB0GA1UdDgQWBBQ8eip+IaxCr34iQEFjhgTt
QBQ91DAfBgNVHSMEGDAWgBTGcYKuZ4XiO0jO6lEMD4W34lmb+DANBgkqhkiG9w0B
AQsFAAOCAQEAd8nbY/znyuLvxDgLWc5vt01f3ZfJxksAqFoWSI8r9e+yKxvZphQ7
8GVeUVbLokgfNsCpImW9ICBdKZ6US7NT3fZRg0zvQ4Q45j3XQMfv0eqjQUzUHLpR
eHxO7mpHV4rtc/vMXY0APRLxzDgLkAU90foEGCt78tSzsYLVejAAPUPxBC66kmmx
eHdrO9xa9tf8j1JMYfiS2sZ4hnhdIXmqGtwwlvq0lhvRqbGLdWhQ+PcOSp6gLHaf
6Emn4QTrzzLswewdVcinNS7uShkPbY3bUrQilXPWdOys1eXfHu9GFeH7Xii/A8cv
x9ECwJ65KjjGmLgFT6uYSdZ8KRT/Q316wA==
-----END CERTIFICATE-----
"#;
const SRV_KEY_PEM: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQC5JLMloQyxvhQN
LIAmzMdIqOyb99kRTv1BwDCfh1WCm5KuV7+bOL7t/5zlON8Lf+7Wg+IXpqlTgtpt
r27CifUryq0/bHR+lgL5B15xBM5TX04VN6D5ECNEFHsOuIoUmfpvLxBwuEocRvo8
KR6CUhyBIEjb9iLirM5uvUaHzsU+85Nlejc6QayRxGXPnpCfXqr6aZuj+By83Drg
RhzaoHzjnfN8iyfTtQqUeAAIKtF6gcxb5DDJPFRTh8yONaEnQgWEBInCG5y3MaFs
Zo+Hce2VC8Fupc9pEPF81DycVFBYLA66NUJRaffyDiE7vI2sq3EuSTwh4Cq5DbIP
R+peQVWjAgMBAAECggEAG9VhG1SZYHVHdW2NvIeHpCxFGfOKThhWaZaXmLwTRmXW
CODHPPIsfgIyF6HTolpy0QwVpuGWzie7Z8b6e0ObOKCpKAJJhyhNPRv2/j2vOQh4
aCcrS5Y5/wenMmDa3VsCs8lbCt8hwRuIjhfObuAiSeVNHshjmTlKdYp9+nfC3oIk
8rtyFqC8GvQJgQKpXFKzN0Gp3PSc5Y7ym/GyXDIs10VOjeqqp9rAag8gp1kiU94+
PuIiBBSwkrmbAj1p4IGmrfFvrxeFuBYIN5broBiRD5rAG6fSA7Otc/RO6NyokCGe
gxL2fI/Q/HABVRixxZlO8Jo6hyIWlButN3kIhb7KwQKBgQDz2DfUSL1iZgpW7q3G
6qwz2yBlHzzfozhfVANz8ZjRXxq23EwQtV7hFHCwCkpexT8iE6Zwwr2goov9SFOr
FcjccJ2HhwMxi1TrLA3gxGb2Yz8sdcXYuJLidZW61YUibqK9EEbUJo0973SOn4r/
qtY2Vl5e3ROpMmxjuZ2h5PeMwQKBgQDCX2Aq/+Pc8gBUuG2qsfr1JGHAQ/6n86tq
FPNJOs+ze59eRLpJu7uHXpmbC4Ku1U8VC0mj2p3qszn+l64R0gjRKLSktBFrysg+
AryOhCiLIC/5r4n7CoGj71UxoHgf2QhE+pwqcQJWC8WvbERKxJNIifaa+d+FK+PT
4nmT3rSnYwKBgBxjmexfI51nH+ELHLRB8hZ/doAPaPjoedGvaE+BWzdVCTks4LY5
R3iQ9qWoLQxnjngbLY+HPKiNBBtS5lrOyHnRqqVytI56GELg+CSo+QvKdjpo48Xd
h0xSQEJmRX/CvbOhR32/l0YUsM9CB97INvRQjeAhgP573l6l55JHpAKBAoGBAJx5
mXqkS7T34QpS+n47D7O/mS3lzyE4CZu5x+0A+mocMDz8iReImTwuDOyDRK4orKRd
VOgiu5RQunRZeVmBQ3XWFi6tg4TKV4+MNm1ouRbfT5/rD+JYH+twZZ4w9+NznbOi
KIwGNAI/MeK5/vRN8d+oqS0z0RxtK9jMbmF7HOXPAoGBAKL0mc6pe1EZXloNQG4T
RTVGiqXgQUSLGPsluy10c64nujgWS1x6HhLoXerGBuiZ7RroBHHmVlNNzKH6TN72
qog3oLlbFaPz71H7O0jX9vskueV8lkf+u4aL+0J2F40lJa+XhQmI35J07KvuzVMP
7NUL1ut41Vo9SOGI8bwXxfee
-----END PRIVATE KEY-----
"#;
const BAD_CERT_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIIDETCCAfmgAwIBAgIUDAaXC87tv98NOdGDhRQaeIegQ5MwDQYJKoZIhvcNAQEL
BQAwFTETMBEGA1UEAwwKbHgtdGVzdC1jYTAeFw0yNjEyMTgxMDI5MjBaFw0zNjEy
MTUxMDI5MjBaMBUxEzARBgNVBAMMCm90aGVyLnRlc3QwggEiMA0GCSqGSIb3DQEB
AQUAA4IBDwAwggEKAoIBAQCjnyg5tfzwr8PsuDltvODIm7KVULuOPNn79faCfS1z
6BD3nB1Ve3z586h0OceeCGXaL35YI5XZJDWAwaMGBTd5Ij8Fpv8EEO+lk+ru8dpK
JsGrg+yY3kD6QzM8dbhIK6B48mns6c5oVm7RgM9ExHPYumD6fcgqZXcPauSuGV6O
/UsooTqQyh+xUzj7a/ey3RKMT/iJEYH5pwaFpQTIZpsQvX/4gNZvpKKyJulmvSq+
CNLu7/bMg+BDSUPrLaLZNWM8scyRjG1/tZUKh8/Rm774AOwwuluOFJpnnQJ9rgci
kxxc3meDyLPnkeyUS2kshywvpdI79U/EWba+vYYca0HTAgMBAAGjWTBXMBUGA1Ud
EQQOMAyCCm90aGVyLnRlc3QwHQYDVR0OBBYEFOcjp2xvE/0xjXxvR2DRJ0qFWg/6
MB8GA1UdIwQYMBaAFMZxgq5nheI7SM7qUQwPhbfiWZv4MA0GCSqGSIb3DQEBCwUA
A4IBAQAOMaY73Z7vLpQ3Qc7pHaYiWijVol7u1AAx3OlHiSzu/AL4T70Qw1qd2vn0
lj7PurXjMWZ6s1XL6SBkCJ/tKD8i+q/eR5pNQI0IPa4eOHUsEWWRdsdF5hoSQBPI
d3+3jx7O+CMcqtUXg56RRRRWx3CGOZmznD9oq7qgR9SVTdFSicVjz1godK2aNn0O
jqnrra6xUJiyzZ4rlCrSPCHO1iyKO9CxpJE7GpOW0waH8XPPWLuXxHj2C7wB4wB4
lh3ycBuZ+/+pYZ48P0sbSyOQuY6o+VM3AJCt2gPM2/7YlcGgVnWeoxtU/fPumDJy
JelXVluK3C/N6gJGZEgDsSGBau5z
-----END CERTIFICATE-----
"#;
const BAD_KEY_PEM: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQCjnyg5tfzwr8Ps
uDltvODIm7KVULuOPNn79faCfS1z6BD3nB1Ve3z586h0OceeCGXaL35YI5XZJDWA
waMGBTd5Ij8Fpv8EEO+lk+ru8dpKJsGrg+yY3kD6QzM8dbhIK6B48mns6c5oVm7R
gM9ExHPYumD6fcgqZXcPauSuGV6O/UsooTqQyh+xUzj7a/ey3RKMT/iJEYH5pwaF
pQTIZpsQvX/4gNZvpKKyJulmvSq+CNLu7/bMg+BDSUPrLaLZNWM8scyRjG1/tZUK
h8/Rm774AOwwuluOFJpnnQJ9rgcikxxc3meDyLPnkeyUS2kshywvpdI79U/EWba+
vYYca0HTAgMBAAECggEAB+tYIxLv3yZisT5paSpPJuaCSj/SFBxV4KATAlXUsVt2
FsXzlYOYlPB6IsX5J2j4pQrPbqyqQAxEmqrEnTH7cV1692cRyLyZHMaABHioPBaM
ISUNeoinVHWUMUTxWmziI3h4MANQ/jPQwUsevRFVGhRLRVR5L7QhgxmFX/fSX9FG
zJBRtvd0P2CbSiId/ulp3cCamVRnZ2QD/Rq7O9F6zXQsU4ObzPYXg0nCigw6kvCv
mcGVIYECLOHCqpOanrjPO9Ml8jT3dOxTvq3wFurGvJ5pWtHoNXALhs4PTebigjlH
YuEENoMLkj0C4DOo1/KgfdtZWWiRAnhS8hpaNnWbAQKBgQDZpyTl54Yy0cwT+tw3
sH5RXjnWpTjlhRyWNmDk0foliquH/8e3e6LX9wWJzcqytnOCsbV6A13+cJMSwQZ1
7utc5S3b7h19VR4D+uNIP+ZGwrKR5lEuXx30cx6jUKLtuESCuKV7r+73BMNr9Sla
30PC36VfZzm7FviY3xwW44KxYQKBgQDAcwebat2nPMFcTpJSfRdY+ZbpPVlb6Cis
Q79qpvOC2Hkg/tyv2v8ryjNN24xn9Jio0aHhlK1+kDcJG3FUHLIjqu9MNhVhpe20
+Y4H/AJ9vryZdwUt4cmyo1Yr2ZPxnkyIhOA3urrmv+UCn0BRKIEJElrnT0Bjr4gQ
cR6qO9QbswKBgBVNJHFTvXCP09dIv/C7V0GDZUm6ldzwsCGLZORAIKk37x26TMOK
WB+mz2XzPBlNffSWi9pLJhHW1q4JMiasoWBQFbLmlQBFKlDdZw0VI+Zc+7kHv344
VOgttBvrsmZtmFbq11dJmquWTcHtFoUMQMd7t+WkZqQG1YGwpEEhNxNBAoGAI+JO
/M/EXLabZ1bPOcpRXCnN1de2nciALP7E5mIS7cbnbxuWksPG6KdfQZk6aPfWr0PH
Z4SNhRfm6y/OxdxD6xqoXBGJkxeZZzFRJnP7Eu9Jw2PJ93AuZ7zFCJAdYeQeaSY9
mKacywHk9cQz/e4LgWGGybKhUvUb7dTp3twhBLkCgYAyBqGpsO0GqJ/A+dutUb6P
Bh+srUXmzn18ekb4BtD8/er7CfmY27uZ8WQjlUcSZLO67P6WIG9iaM4mPqPiu9OI
nORrbiMAD+JL9x97HYVIKmJ/ytzVjg9GeibBPj3PNFS/04mglsnom3kYdm/SojF7
f3u0e19ECKfl3rl0o3hmwA==
-----END PRIVATE KEY-----
"#;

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

fn write_script(name: &str, src: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("lx-tls-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    p
}

fn run_script(name: &str, src: &str, envs: &[(&str, &str)]) -> (String, String, i32) {
    let p = write_script(name, src);
    let args = vec!["run", p.to_str().unwrap()];
    lx_env(&args, envs)
    // keep args mutable lint quiet
}

#[test]
fn core_http_tls_parse_case_runs() {
    let entry =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/core/http_tls.lx");
    let (out, err, rc) = lx_env(&["run", entry.to_str().unwrap()], &[]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "ok example.com|example.com|/a?b=1|443|true\n\
         ok example.com|example.com:8443|/x|8443|true\n\
         ok example.com|example.com|/|80|false\n\
         ok 127.0.0.1|127.0.0.1:8080|/|8080|false\n\
         err HTTP: 仅支持 http:// 或 https:// URL\n\
         err HTTP: URL 缺少主机\n"
    );
}

#[test]
fn tls_missing_dependency_panics_with_install_hint() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = stop.clone();
    let server = thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        // 不设墙钟上限：并行跑测试时 `lx run` 里的 cc 编译可能超过 10 秒，
        // 桩服务器提前退出会让客户端拿到 connect refused 而非预期的 TLS 依赖缺失 panic。
        while !stop_srv.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((_c, _)) => return,
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    let script = format!(
        r#"use core::http::get
fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}

fn main() {{
    report("ok", get("https://127.0.0.1:{port}/") or {{ println(e); None }})
}}
"#
    );
    let missing = std::env::temp_dir().join(format!("lx-tls-no-lib-{}", std::process::id()));
    let missing_s = missing.to_str().unwrap();
    let (out, err, rc) = run_script("tls_missing.lx", &script, &[("LX_TLS_LIB_PATH", missing_s)]);
    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    assert_ne!(
        rc, 0,
        "缺失依赖应 panic（非 0 退出），stdout: {out}\nstderr: {err}"
    );
    assert!(err.contains("TLS 依赖缺失"), "stderr: {err}");
    assert!(err.contains("brew install openssl@3"), "stderr: {err}");
    assert!(err.contains("libssl3"), "stderr: {err}");
    assert!(err.contains("openssl-libs"), "stderr: {err}");
    assert!(err.contains("LX_TLS_LIB_PATH"), "stderr: {err}");
}

struct TlsServer {
    port: u16,
    child: Child,
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_tls_server(dir: &std::path::Path, cert: &str, key: &str) -> Option<TlsServer> {
    let script = dir.join("tls_server.py");
    if !script.exists() {
        std::fs::write(
            &script,
            r#"import http.server, ssl, sys
cert = sys.argv[1]; key = sys.argv[2]; ready = sys.argv[3]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"hello-tls"
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        data = self.rfile.read(n)
        body = b"echo:" + data
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
port = srv.server_address[1]
srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
# 让内核挑空闲端口再回写，避免 free_port 释放后到 python bind 前被别的测试抢走
open(ready, "w").write(str(port))
srv.serve_forever()
"#,
        )
        .unwrap();
    }
    let stem = std::path::Path::new(cert)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("srv");
    let ready = dir.join(format!("{stem}.ready"));
    let _ = std::fs::remove_file(&ready);
    let mut child = match Command::new("python3")
        .arg(&script)
        .arg(cert)
        .arg(key)
        .arg(&ready)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return None,
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(s) = std::fs::read_to_string(&ready) {
            if let Ok(port) = s.trim().parse::<u16>() {
                return Some(TlsServer { port, child });
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let mut srv = TlsServer { port: 0, child };
    let _ = srv.child.kill();
    None
}

fn setup_certs(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("ca.pem"), CA_PEM).unwrap();
    std::fs::write(dir.join("srv.pem"), SRV_CERT_PEM).unwrap();
    std::fs::write(dir.join("srv.key"), SRV_KEY_PEM).unwrap();
    std::fs::write(dir.join("bad.pem"), BAD_CERT_PEM).unwrap();
    std::fs::write(dir.join("bad.key"), BAD_KEY_PEM).unwrap();
}

fn script_sync(port_ok: u16, port_bad: u16) -> String {
    format!(
        r#"use core::http::get
use core::http::post

fn main() {{
    let g: core::http::HttpResponse? = get("https://localhost:{port_ok}/") or {{ println("get ERR " + e); let n: core::http::HttpResponse? = None; n }}
    match g {{
        Some(r) => println("get " + to_string(r.status) + " " + r.text()),
        None => {{}},
    }}
    let p: core::http::HttpResponse? = post("https://127.0.0.1:{port_ok}/", "text/plain", "abc") or {{ println("post ERR " + e); let n: core::http::HttpResponse? = None; n }}
    match p {{
        Some(r) => println("post " + to_string(r.status) + " " + r.text()),
        None => {{}},
    }}
    let b: core::http::HttpResponse? = get("https://localhost:{port_bad}/") or {{ println("bad ERR " + e); let n: core::http::HttpResponse? = None; n }}
    match b {{
        Some(r) => println("bad " + to_string(r.status)),
        None => {{}},
    }}
}}
"#
    )
}

#[test]
fn https_sync_get_post_and_verification() {
    let dir = std::env::temp_dir().join(format!("lx-tls-sync-{}", std::process::id()));
    setup_certs(&dir);
    let ok = match start_tls_server(
        &dir,
        dir.join("srv.pem").to_str().unwrap(),
        dir.join("srv.key").to_str().unwrap(),
    ) {
        Some(s) => s,
        None => {
            eprintln!("跳过：python3 不可用");
            return;
        }
    };
    let bad = match start_tls_server(
        &dir,
        dir.join("bad.pem").to_str().unwrap(),
        dir.join("bad.key").to_str().unwrap(),
    ) {
        Some(s) => s,
        None => return,
    };
    let script = script_sync(ok.port, bad.port);
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let (out, err, rc) = run_script("tls_sync.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!(
            "跳过：本机无 OpenSSL 运行时（{}）",
            err.lines().next().unwrap_or("")
        );
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines.get(0).copied(),
        Some("get 200 hello-tls"),
        "out: {out}"
    );
    assert_eq!(
        lines.get(1).copied(),
        Some("post 200 echo:abc"),
        "out: {out}"
    );
    let bad_line = lines.get(2).copied().unwrap_or("");
    assert!(
        bad_line.starts_with("bad ERR TLS 证书校验失败"),
        "out: {out}"
    );

    let (out2, _err2, _rc2) = run_script("tls_untrusted.lx", &script_sync(ok.port, ok.port), &[]);
    let lines2: Vec<&str> = out2.lines().collect();
    assert_eq!(
        lines2.get(0).copied(),
        Some("get ERR TLS 证书校验失败: unable to get local issuer certificate"),
        "out: {out2}"
    );
    drop(bad);
    drop(ok);
}

#[test]
fn https_async_get_roundtrip() {
    let dir = std::env::temp_dir().join(format!("lx-tls-async-{}", std::process::id()));
    setup_certs(&dir);
    let ok = match start_tls_server(
        &dir,
        dir.join("srv.pem").to_str().unwrap(),
        dir.join("srv.key").to_str().unwrap(),
    ) {
        Some(s) => s,
        None => {
            eprintln!("跳过：python3 不可用");
            return;
        }
    };
    let script = format!(
        r#"use core::http_async::get

async fn main(): () {{
    let r: core::http::HttpResponse? = get("https://localhost:{}/").await or {{ println("async ERR " + e); let n: core::http::HttpResponse? = None; n }}
    match r {{
        Some(v) => println("async " + to_string(v.status) + " " + v.text()),
        None => {{}},
    }}

}}
"#,
        ok.port
    );
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let (out, err, rc) = run_script("tls_async.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!("跳过：本机无 OpenSSL 运行时");
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "async 200 hello-tls\n");
    drop(ok);
}
