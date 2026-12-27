// HTTP/2 多路复用客户端集成测试：同一 TLS ALPN h2 连接上并发复用、响应帧交错、
// HPACK/Huffman 解码、顺序请求连接复用、POST 大 body 流控、h2c 明文、ALPN 不匹配错误。
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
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

fn run_script(name: &str, src: &str, envs: &[(&str, &str)]) -> (String, String, i32) {
    let p = std::env::temp_dir().join(format!("lx-h2-{}-{name}", std::process::id()));
    std::fs::write(&p, src).unwrap();
    let args = vec!["run", p.to_str().unwrap()];
    lx_env(&args, envs)
}

struct H2Server {
    port: u16,
    child: Child,
}

impl Drop for H2Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const H2_SERVER_PY: &str = r#"import socket, ssl, sys, struct, threading, time
cert = sys.argv[1]; key = sys.argv[2]; mode = sys.argv[3]; ready = sys.argv[4]
sock_path = sys.argv[5] if len(sys.argv) > 5 else ''
stat_path = ready + '.stat'
send_lock = threading.Lock()
stat_lock = threading.Lock()
stat = {'open': 0, 'max': 0, 'refused': 0}

def write_stat():
    with stat_lock:
        try:
            open(stat_path, 'w').write('open=%d max=%d refused=%d\n' % (stat['open'], stat['max'], stat['refused']))
        except Exception:
            pass

def enc_int(v, prefix, first):
    maxv = (1 << prefix) - 1
    if v < maxv:
        return bytes([first | v])
    out = bytearray([first | maxv]); v -= maxv
    while v >= 128:
        out.append((v & 127) | 128); v >>= 7
    out.append(v); return bytes(out)

def enc_str(b):
    return enc_int(len(b), 7, 0) + b

def hdr_block(status, hs):
    out = bytearray()
    if status == 200:
        out.append(0x88)
    else:
        out += b'\x00' + enc_str(b':status') + enc_str(str(status).encode())
    for k, v in hs:
        out += b'\x00' + enc_str(k.encode()) + enc_str(v.encode())
    return bytes(out)

def recv_exact(s, n):
    buf = b''
    while len(buf) < n:
        d = s.recv(n - len(buf))
        if not d:
            return None
        buf += d
    return buf

def send_frame(s, typ, flags, sid, payload):
    l = len(payload)
    hdr = bytes([(l >> 16) & 255, (l >> 8) & 255, l & 255, typ, flags,
                 (sid >> 24) & 127, (sid >> 16) & 255, (sid >> 8) & 255, sid & 255])
    with send_lock:
        s.sendall(hdr + payload)

def read_req_block(b):
    pos = 0; out = []
    while pos < len(b):
        first = b[pos]; pos += 1
        if first != 0:
            raise Exception('unexpected hpack byte %d' % first)
        def rd():
            nonlocal pos
            h = b[pos]; pos += 1
            ln = h & 127
            if ln >= 127:
                raise Exception('too long')
            if h & 128:
                raise Exception('huff request')
            v = b[pos:pos+ln].decode(); pos += ln
            return v
        n = rd(); v = rd(); out.append((n, v))
    return out

def send_resp(s, sid, status, headers, body):
    hb = hdr_block(status, headers + [('content-length', str(len(body)))])
    if len(body) == 0:
        send_frame(s, 1, 0x4 | 0x1, sid, hb)
        return
    send_frame(s, 1, 0x4, sid, hb)
    off = 0
    while off < len(body):
        chunk = body[off:off+16384]
        off += len(chunk)
        send_frame(s, 0, 0x1 if off >= len(body) else 0, sid, chunk)

def handle_h2(s):
    streams = {}
    pending = []
    while True:
        hdr = recv_exact(s, 9)
        if hdr is None:
            return
        flen = (hdr[0] << 16) | (hdr[1] << 8) | hdr[2]
        typ = hdr[3]; flags = hdr[4]
        sid = ((hdr[5] & 127) << 24) | (hdr[6] << 16) | (hdr[7] << 8) | hdr[8]
        payload = recv_exact(s, flen) if flen else b''
        if payload is None:
            return
        if typ == 4:
            if not (flags & 1):
                send_frame(s, 4, 1, 0, b'')
        elif typ == 6:
            if not (flags & 1):
                send_frame(s, 6, 1, 0, payload)
        elif typ == 8:
            pass
        elif typ == 3:
            streams.pop(sid, None)
        elif typ == 1:
            st = {'headers': {}, 'body': b'', 'end': False}
            streams[sid] = st
            for k, v in read_req_block(payload):
                st['headers'][k] = v
            if flags & 1:
                st['end'] = True
                on_done(s, sid, st, streams, pending)
        elif typ == 9:
            pass
        elif typ == 0:
            if flen > 0:
                inc = struct.pack('>I', flen)
                send_frame(s, 8, 0, 0, inc)
                send_frame(s, 8, 0, sid, inc)
            st = streams.get(sid)
            if st is not None:
                pad = 0; off = 0
                if flags & 8:
                    pad = payload[0]; off = 1
                if st.get('raw') is None:
                    st['raw'] = b''
                st['raw'] += payload[off:len(payload)-pad if pad else len(payload)]
                if flags & 1:
                    st['end'] = True
                    on_done(s, sid, st, streams, pending)

def finish_body(st):
    return st.get('raw', b'')

def delayed_resp(s, sid, payload):
    time.sleep(0.08)
    # 先释放并发名额再发响应：客户端收到 END_STREAM 后会立即复用连接发下一流，
    # 若等 send_resp 之后再减 open，新流会被误判超限（Windows 上曾偶发失败）。
    with stat_lock:
        stat['open'] -= 1
    write_stat()
    try:
        send_resp(s, sid, 200, [], payload)
    except Exception:
        pass

def on_done(s, sid, st, streams, pending):
    if mode == 'noalpn':
        return
    method = st['headers'].get(':method', 'GET')
    path = st['headers'].get(':path', '/')
    body = st.get('raw', b'')
    if mode == 'multi':
        send_resp(s, sid, 200, [], b'multi:' + path.encode())
        return
    if mode == 'stale':
        send_resp(s, sid, 200, [], b'stale:' + path.encode())
        time.sleep(0.05)
        try: s.close()
        except Exception: pass
        raise ConnectionAbortedError('stale')
    if mode == 'maxstreams':
        with stat_lock:
            full = stat['open'] >= 1
            if not full:
                stat['open'] += 1
                if stat['open'] > stat['max']:
                    stat['max'] = stat['open']
            else:
                stat['refused'] += 1
        write_stat()
        if full:
            send_frame(s, 3, 0, sid, struct.pack('>I', 7))
            return
        threading.Thread(target=delayed_resp, args=(s, sid, b'max:' + path.encode()), daemon=True).start()
        return
    if mode == 'redirect':
        if path == '/r302':
            send_resp(s, sid, 302, [('location', '/hello')], b'')
        elif path == '/r303':
            send_resp(s, sid, 303, [('location', '/hello')], b'')
        elif path == '/r307':
            send_resp(s, sid, 307, [('location', '/hello')], b'')
        elif path == '/rabs':
            send_resp(s, sid, 302, [('location', 'https://localhost:%d/hello' % port)], b'')
        elif path == '/loop':
            send_resp(s, sid, 302, [('location', '/loop')], b'')
        else:
            resp = method.encode() + b' ' + path.encode()
            if len(body) > 0:
                resp += b' ' + body
            send_resp(s, sid, 200, [], resp)
        return
    if mode == 'echo' or mode == 'h2c':
        if len(body) > 0:
            resp = method.encode() + b' ' + path.encode() + b' ' + body
        else:
            resp = b'echo-ok:' + path.encode()
        send_resp(s, sid, 200, [], resp)
        return
    if mode in ('unixecho', 'unixecho_plain'):
        tag = sock_path.rsplit('/', 1)[-1].encode()
        if len(body) > 0:
            resp = b'unix:' + tag + b':' + method.encode() + b' ' + path.encode() + b' ' + body
        else:
            resp = b'unix:' + tag + b':' + path.encode()
        send_resp(s, sid, 200, [], resp)
        return
    if path in ('/seq1', '/seq2'):
        send_resp(s, sid, 200, [], b'seq:' + path.encode())
        return
    pending.append((sid, path, method, body))
    if len(pending) < 3:
        return
    by_path = {p: (i, m, b) for (i, p, m, b) in pending}
    send_headers_only(s, by_path['/slow'][0], 200, [('content-length', '13')])
    send_frame(s, 0, 0, by_path['/slow'][0], b'slow-part-')
    send_resp(s, by_path['/fast'][0], 200, [], b'fast')
    sid_slow = by_path['/slow'][0]
    send_frame(s, 0, 1, sid_slow, b'end')
    sid_huff = by_path['/huff'][0]
    huff_block = bytes.fromhex('884085f2b4f6cb2f889ed965a4752c7ebf5c816f')
    send_frame(s, 1, 0x4, sid_huff, huff_block)
    send_frame(s, 0, 1, sid_huff, b'hello')
    pending.clear()

def send_headers_only(s, sid, status, headers):
    hb = hdr_block(status, headers)
    send_frame(s, 1, 0x4, sid, hb)

active = 0
lock = threading.Lock()

def worker(raw):
    global active
    s = raw
    if mode not in ('h2c', 'unixecho_plain'):
        try:
            raw.settimeout(20)
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.load_cert_chain(cert, key)
            if mode == 'noalpn':
                ctx.set_alpn_protocols(['http/1.1'])
            else:
                ctx.set_alpn_protocols(['h2'])
            s = ctx.wrap_socket(raw, server_side=True)
        except Exception:
            try: raw.close()
            except Exception: pass
            return
    try:
        s.settimeout(30)
        if mode == 'noalpn':
            time.sleep(0.5)
            s.close()
            return
        preface = recv_exact(s, 24)
        if preface is None or preface != b'PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n':
            s.close(); return
        with lock:
            if mode not in ('stale', 'multi') and active >= 1:
                s.close(); return
            active += 1
        try:
            if mode == 'maxstreams':
                send_frame(s, 4, 0, 0, bytes([0, 3, 0, 0, 0, 1]))
            else:
                send_frame(s, 4, 0, 0, b'')
            handle_h2(s)
        finally:
            # 连接关闭后释放名额：否则客户端对陈旧/超时连接重试新连接时会被误拒
            with lock:
                active -= 1
    except Exception as e:
        try: s.close()
        except Exception: pass

if sock_path:
    try:
        import os
        os.unlink(sock_path)
    except Exception:
        pass
    lst = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    lst.bind(sock_path)
    lst.listen(16)
    open(ready, 'w').write('unix')
else:
    lst = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    lst.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    lst.bind(('127.0.0.1', 0))
    port = lst.getsockname()[1]
    lst.listen(16)
    open(ready, 'w').write(str(port))
while True:
    c, _ = lst.accept()
    threading.Thread(target=worker, args=(c,), daemon=True).start()
"#;

static SERIAL: Mutex<()> = Mutex::new(());

fn setup_certs(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("ca.pem"), CA_PEM).unwrap();
    std::fs::write(dir.join("srv.pem"), SRV_CERT_PEM).unwrap();
    std::fs::write(dir.join("srv.key"), SRV_KEY_PEM).unwrap();
}

fn start_h2_server_common(
    mode: &str,
    sock: Option<&str>,
) -> Option<(H2Server, std::path::PathBuf)> {
    let dir = std::env::temp_dir().join(format!("lx-h2-srv-{}-{mode}", std::process::id()));
    setup_certs(&dir);
    let script = dir.join("h2_server.py");
    std::fs::write(&script, H2_SERVER_PY).unwrap();
    let ready = dir.join("ready.txt");
    let _ = std::fs::remove_file(&ready);
    let mut cmd = Command::new("python3");
    cmd.arg(&script)
        .arg(dir.join("srv.pem"))
        .arg(dir.join("srv.key"))
        .arg(mode)
        .arg(&ready);
    if let Some(sp) = sock {
        cmd.arg(sp);
    }
    let mut child = match cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(c) => c,
        Err(_) => return None,
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Ok(s) = std::fs::read_to_string(&ready) {
            if sock.is_some() && !s.trim().is_empty() {
                return Some((H2Server { port: 0, child }, dir));
            }
            if let Ok(port) = s.trim().parse::<u16>() {
                return Some((H2Server { port, child }, dir));
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let mut srv = H2Server { port: 0, child };
    let _ = srv.child.kill();
    None
}

fn start_h2_server(mode: &str) -> Option<(H2Server, std::path::PathBuf)> {
    start_h2_server_common(mode, None)
}

fn start_h2_server_unix(mode: &str) -> Option<(H2Server, std::path::PathBuf, String)> {
    let sock = format!("/tmp/lx-h2u-{}-{}.sock", std::process::id(), mode);
    let _ = std::fs::remove_file(&sock);
    let (srv, dir) = start_h2_server_common(mode, Some(&sock))?;
    // Python 在绑定/监听完成后才写 ready，避免客户端早于服务端 connect。
    Some((srv, dir, sock))
}

#[test]
fn http2_multiplex_and_reuse_over_tls() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir) = match start_h2_server("mux") {
        Some(v) => v,
        None => {
            eprintln!("跳过：python3 不可用");
            return;
        }
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let port = srv.port;
    let script = format!(
        r#"use core::http2::get
use core::http::HttpResponse
async fn fetchLine(url: str, label: str): str {{
    let mut emsg = ""
    let r: HttpResponse? = get(url).await or {{ emsg = e; let n: HttpResponse? = None; n }}
    match r {{
        Some(rc) => {{
            if label == "huff" {{
                let mut hv = ""
                let mut i = 0
                while i < rc.headers.len() as i64 {{
                    if rc.headers[i as usize].0.ascii_case_eq("x-huff") {{
                        hv = rc.headers[i as usize].1
                    }}
                    i = i + 1
                }}
                "huff " + to_string(rc.status) + " " + to_string(rc.body.len()) + " " + hv + " " + rc.text()
            }} else {{
                label + " " + to_string(rc.status) + " " + rc.text()
            }}
        }},
        None => label + " ERR " + emsg,
    }}
}}
async fn main(): () {{
    task_group {{
        let h1 = spawn fetchLine("https://localhost:{port}/slow", "slow").await
        let h2 = spawn fetchLine("https://localhost:{port}/fast", "fast").await
        let h3 = spawn fetchLine("https://localhost:{port}/huff", "huff").await
        let l1 = h1.await
        let l2 = h2.await
        let l3 = h3.await
        println(l1)
        println(l2)
        println(l3)
    }}
    let s1: HttpResponse? = get("https://localhost:{port}/seq1").await or {{ println("seq1 ERR " + e); let n: HttpResponse? = None; n }}
    match s1 {{
        Some(rs1) => println("seq1 " + rs1.text()),
        None => {{}},
    }}
    let s2: HttpResponse? = get("https://localhost:{port}/seq2").await or {{ println("seq2 ERR " + e); let n: HttpResponse? = None; n }}
    match s2 {{
        Some(rs2) => println("seq2 " + rs2.text()),
        None => {{}},
    }}

}}
"#
    );
    // 三个 fetch 必须同时在跑才能在一条连接上攒成 3 个并发流；CI 双核 runner
    // 默认工作线程数不足时任务会串行等待、服务端攒不满 3 个流（30s 超时后
    // 三路一起 EOF）。测试显式给足 3+ 工作线程，不依赖 runner 核数。
    let (out, err, rc) = run_script(
        "mux.lx",
        &script,
        &[("LX_TLS_CA_FILE", ca_s), ("LX_THREADS", "4")],
    );
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!("跳过：本机无 OpenSSL 运行时");
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "slow 200 slow-part-end\n\
         fast 200 fast\n\
         huff 200 5 huffman-ok hello\n\
         seq1 seq:/seq1\n\
         seq2 seq:/seq2\n"
    );
}

#[test]
fn http2_post_large_body_flow_control() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir) = match start_h2_server("echo") {
        Some(v) => v,
        None => return,
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let port = srv.port;
    let script = format!(
        r#"use core::http2::post_bytes
use core::http2::get
async fn main(): () raise str {{
    let g0 = get("https://localhost:{port}/get").await
    let g = g0
    println("get " + to_string(g.status) + " " + g.text())
    let mut big: Vec<u8> = Vec::new()
    let mut i: i64 = 0
    while i < 70000 {{
        big.push(b'a')
        i = i + 1
    }}
    let p0 = post_bytes("https://localhost:{port}/big", "application/octet-stream", &big[..]).await
    let p = p0
    println("big " + to_string(p.status) + " " + to_string(p.body.len()))

}}
"#
    );
    let (out, err, rc) = run_script("echo.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "get 200 echo-ok:/get\nbig 200 70010\n");
}

#[test]
fn http2_h2c_plaintext_prior_knowledge() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, _dir) = match start_h2_server("h2c") {
        Some(v) => v,
        None => return,
    };
    let port = srv.port;
    let script = format!(
        r#"use core::http2::get
async fn main(): () raise str {{
    let r0 = get("http://127.0.0.1:{port}/plain").await
    let r = r0
    println(to_string(r.status) + " " + r.text())

}}
"#
    );
    let (out, err, rc) = run_script("h2c.lx", &script, &[]);
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "200 echo-ok:/plain\n");
}

#[test]
fn http2_alpn_mismatch_reports_error() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir) = match start_h2_server("noalpn") {
        Some(v) => v,
        None => return,
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let port = srv.port;
    let script = format!(
        r#"use core::http2::get
fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}

async fn main() {{
    let r: core::http::HttpResponse? = get("https://localhost:{port}/").await or {{ println("ERR " + e); let n: core::http::HttpResponse? = None; n }}
    report("ok", r)
}}
"#
    );
    let (out, err, rc) = run_script("noalpn.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(out, "ERR HTTP/2: 服务器未通过 ALPN 协商 h2\n");
}

#[test]
fn http2_redirect_following() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir) = match start_h2_server("redirect") {
        Some(v) => v,
        None => {
            eprintln!("跳过：python3 不可用");
            return;
        }
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let port = srv.port;
    let script = format!(
        r#"use core::http2::get
use core::http2::request

fn show(label: str, r: core::http::HttpResponse?) {{
    match r {{
        Some(res) => println(label + " " + to_string(res.status) + " " + res.text()),
        None => {{}},
    }}
}}

async fn main(): () {{
    let hs: Vec<(str, str)> = Vec::new()
    let bytes = "payload".to_bytes()
    let a: core::http::HttpResponse? = request("POST", "https://localhost:{port}/r302", &hs, "text/plain", &bytes[..], true, 3).await or {{ println("r302 ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("r302", a)
    let b: core::http::HttpResponse? = request("POST", "https://localhost:{port}/r303", &hs, "text/plain", &bytes[..], true, 3).await or {{ println("r303 ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("r303", b)
    let c: core::http::HttpResponse? = request("POST", "https://localhost:{port}/r307", &hs, "text/plain", &bytes[..], true, 3).await or {{ println("r307 ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("r307", c)
    let d: core::http::HttpResponse? = request("GET", "https://localhost:{port}/rabs", &hs, "", &bytes[..], false, 3).await or {{ println("rabs ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("rabs", d)
    let e: core::http::HttpResponse? = request("GET", "https://localhost:{port}/loop", &hs, "", &bytes[..], false, 2).await or {{ println("loop ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("loop", e)
    let f: core::http::HttpResponse? = request("GET", "https://localhost:{port}/r302", &hs, "", &bytes[..], false, 0).await or {{ println("nofollow ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("nofollow", f)
    let g: core::http::HttpResponse? = get("https://localhost:{port}/r302").await or {{ println("get ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("get", g)
    let h: core::http::HttpResponse? = request("GET", "https://localhost:{port}/r302", &hs, "", &bytes[..], false, 11).await or {{ println("bad ERR " + e); let n: core::http::HttpResponse? = None; n }}
    show("bad", h)

}}
"#
    );
    let (out, err, rc) = run_script("redirect.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!("跳过：本机无 OpenSSL 运行时");
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "r302 200 GET /hello\n\
         r303 200 GET /hello\n\
         r307 200 POST /hello payload\n\
         rabs 200 GET /hello\n\
         loop ERR HTTP/2: 重定向次数超过上限\n\
         nofollow 302 \n\
         get 302 \n\
         bad ERR HTTP/2: 重定向次数必须在 0..10\n"
    );
}

#[test]
fn http2_respects_peer_max_concurrent_streams() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir) = match start_h2_server("maxstreams") {
        Some(v) => v,
        None => {
            eprintln!("跳过：python3 不可用");
            return;
        }
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let port = srv.port;
    let script = format!(
        r#"use core::http2::get
use core::http::HttpResponse
async fn fetchLine(url: str, label: str): str {{
    let mut emsg = ""
    let r: HttpResponse? = get(url).await or {{ emsg = e; let n: HttpResponse? = None; n }}
    match r {{
        Some(rc) => label + " " + to_string(rc.status) + " " + rc.text(),
        None => label + " ERR " + emsg,
    }}
}}
async fn main(): () {{
    task_group {{
        let h1 = spawn fetchLine("https://localhost:{port}/m1", "m1").await
        let h2 = spawn fetchLine("https://localhost:{port}/m2", "m2").await
        let h3 = spawn fetchLine("https://localhost:{port}/m3", "m3").await
        let h4 = spawn fetchLine("https://localhost:{port}/m4", "m4").await
        let l1 = h1.await
        let l2 = h2.await
        let l3 = h3.await
        let l4 = h4.await
        println(l1)
        println(l2)
        println(l3)
        println(l4)
    }}

}}
"#
    );
    let (out, err, rc) = run_script("maxstreams.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!("跳过：本机无 OpenSSL 运行时");
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "m1 200 max:/m1\nm2 200 max:/m2\nm3 200 max:/m3\nm4 200 max:/m4\n"
    );
    // 服务器把超过 MAX_CONCURRENT_STREAMS=1 的流按 REFUSED_STREAM 拒掉；
    // 客户端一次只开一个流，所以既不应被拒，也不应出现并发超过 1 的时刻。
    let stat = std::fs::read_to_string(dir.join("ready.txt.stat")).unwrap_or_default();
    assert!(
        stat.contains("max=1") && stat.contains("refused=0"),
        "并发上限未被遵守：{stat}"
    );
}

#[test]
fn http2_retries_stale_pooled_connection() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir) = match start_h2_server("stale") {
        Some(v) => v,
        None => return,
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let port = srv.port;
    let script = format!(
        r#"use core::http2::get
use core::http::HttpResponse
async fn main(): () {{
    let r1: HttpResponse? = get("https://localhost:{port}/one").await or {{ println("one ERR " + e); let n: HttpResponse? = None; n }}
    match r1 {{
        Some(ra) => println("one " + ra.text()),
        None => {{}},
    }}
    sleep(300).await
    let r2: HttpResponse? = get("https://localhost:{port}/two").await or {{ println("two ERR " + e); let n: HttpResponse? = None; n }}
    match r2 {{
        Some(rb) => println("two " + rb.text()),
        None => {{}},
    }}

}}
"#
    );
    let (out, err, rc) = run_script("stale.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!("跳过：本机无 OpenSSL 运行时");
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    // 服务器每个连接只处理一个请求就关掉；第二个请求落在池里的陈旧连接上，
    // 必须自动换新连接重试一次（GET 是幂等方法）。
    assert_eq!(out, "one stale:/one\ntwo stale:/two\n");
}

#[test]
fn http2_close_all_and_idle_eviction() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir) = match start_h2_server("multi") {
        Some(v) => v,
        None => return,
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let port = srv.port;
    let script = format!(
        r#"use core::http2::get
use core::http2::close_all
use core::http::HttpResponse
async fn main(): () {{
    let ra: HttpResponse? = get("https://localhost:{port}/a").await or {{ println("a ERR " + e); let n: HttpResponse? = None; n }}
    match ra {{
        Some(ra) => println("a " + ra.text()),
        None => {{}},
    }}
    // 两次 close_all 显式按顺序求值，不依赖 C 函数实参求值顺序（GCC 从右到左）
    let c1 = close_all()
    let c2 = close_all()
    println("closed " + to_string(c1) + " " + to_string(c2))
    let b: HttpResponse? = get("https://localhost:{port}/b").await or {{ println("b ERR " + e); let n: HttpResponse? = None; n }}
    match b {{
        Some(rb) => println("b " + rb.text()),
        None => {{}},
    }}
    // 空闲淘汰：连接空闲超过 LX_H2_IDLE_MS 后在下一次请求时被回收，
    // 所以这里 close_all 只关得掉 b 那条连接。
    sleep(250).await
    let rc: HttpResponse? = get("https://localhost:{port}/c").await or {{ println("c ERR " + e); let n: HttpResponse? = None; n }}
    match rc {{
        Some(rc) => println("c " + rc.text()),
        None => {{}},
    }}
    println("closed2 " + to_string(close_all()))

}}
"#
    );
    let (out, err, rc) = run_script(
        "close_all.lx",
        &script,
        &[("LX_TLS_CA_FILE", ca_s), ("LX_H2_IDLE_MS", "100")],
    );
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!("跳过：本机无 OpenSSL 运行时");
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "a multi:/a\nclosed 1 0\nb multi:/b\nc multi:/c\nclosed2 1\n"
    );
}

fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn core_http2_validation_case_runs() {
    let entry = repo_root().join("tests/core/http2.lx");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout,
        "close_all 0\n\
         scheme err HTTP: 仅支持 http:// 或 https:// URL\n\
         method err HTTP/2: 请求方法非法\n\
         header err HTTP/2: 不允许自定义托管请求头 Host\n\
         redirect err HTTP/2: 重定向次数必须在 0..10\n"
    );
}

#[test]
fn example_http2_offline_runs() {
    let entry = repo_root().join("examples/async/http2.lx");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout,
        "scheme: ERR HTTP: 仅支持 http:// 或 https:// URL\n\
         method: ERR HTTP/2: 请求方法非法\n\
         header: ERR HTTP/2: 不允许自定义托管请求头 Host\n\
         redirect: ERR HTTP/2: 重定向次数必须在 0..10\n"
    );
}

#[test]
fn http2_over_unix_plain_reuse_and_pool_isolation() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_srv_a, _dir_a, sock_a) = match start_h2_server_unix("unixecho_plain") {
        Some(v) => v,
        None => {
            eprintln!("跳过：python3 不可用");
            return;
        }
    };
    let (_srv_b, _dir_b, sock_b) = match start_h2_server_unix("unixecho_plain") {
        Some(v) => v,
        None => return,
    };
    let tag_a = sock_a.rsplit('/').next().unwrap().to_string();
    let tag_b = sock_b.rsplit('/').next().unwrap().to_string();
    let script = format!(
        r#"use core::http2::get_unix
use core::http2::post_unix
use core::http2::post_bytes_unix
use core::http2::request_unix

fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}

async fn main(): () raise str {{
    // 同一 socket 连续两次请求走连接池复用（服务端 echo 模式同一时刻只接受一条连接，若未复用会失败）
    let r10 = get_unix("{sock_a}", "http://localhost/one").await
    let r1 = r10
    println("1:" + r1.text())
    let r20 = post_unix("{sock_a}", "http://localhost/two", "text/plain", "abc").await
    let r2 = r20
    println("2:" + r2.text())
    // 不同 socket 路径必须隔离连接池（同 host/URL 也必须连到各自的 socket）
    let r30 = get_unix("{sock_b}", "http://localhost/one").await
    let r3 = r30
    println("3:" + r3.text())
    let r40 = get_unix("{sock_a}", "http://localhost/one").await
    let r4 = r40
    println("4:" + r4.text())
    let hs: Vec<(str, str)> = Vec::new()
    let body = "xyz".to_bytes()
    let r50 = request_unix("{sock_b}", "POST", "http://localhost/up", &hs, "text/plain", &body[..], true, 0).await
    let r5 = r50
    println("5:" + r5.text())
    // 空路径与非法重定向次数在发起连接前就报错
    let b1: core::http::HttpResponse? = get_unix("", "http://localhost/x").await or {{ println("6:" + e); let n: core::http::HttpResponse? = None; n }}
    report("bad", b1)
    let b2: core::http::HttpResponse? = request_unix("{sock_a}", "GET", "http://localhost/x", &hs, "", &body[..], false, 11).await or {{ println("7:" + e); let n: core::http::HttpResponse? = None; n }}
    report("bad", b2)

}}
"#
    );
    let (out, err, rc) = run_script("h2-unix-plain.lx", &script, &[]);
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        format!(
            "1:unix:{tag_a}:/one\n2:unix:{tag_a}:POST /two abc\n3:unix:{tag_b}:/one\n4:unix:{tag_a}:/one\n5:unix:{tag_b}:POST /up xyz\n6:HTTP/2: Unix socket 路径不能为空\n7:HTTP/2: 重定向次数必须在 0..10\n"
        )
    );
}

#[test]
fn http2_over_unix_tls_alpn_and_redirect() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (srv, dir, sock) = match start_h2_server_unix("unixecho") {
        Some(v) => v,
        None => return,
    };
    let ca = dir.join("ca.pem");
    let ca_s = ca.to_str().unwrap();
    let tag = sock.rsplit('/').next().unwrap().to_string();
    let script = format!(
        r#"use core::http2::get_unix
use core::http2::post_bytes_unix
async fn main(): () raise str {{
    let r0 = get_unix("{sock}", "https://localhost/tls").await
    let r = r0
    println("1:" + to_string(r.status) + " " + r.text())
    let body = "hi".to_bytes()
    let r20 = post_bytes_unix("{sock}", "https://localhost/b", "text/plain", &body[..]).await
    let r2 = r20
    println("2:" + r2.text())

}}
"#
    );
    let (out, err, rc) = run_script("h2-unix-tls.lx", &script, &[("LX_TLS_CA_FILE", ca_s)]);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        return;
    }
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        format!("1:200 unix:{tag}:/tls\n2:unix:{tag}:POST /b hi\n")
    );
    drop(srv);

    let (srv2, dir2, sock2) = match start_h2_server_unix("redirect") {
        Some(v) => v,
        None => return,
    };
    let ca2 = dir2.join("ca.pem");
    let ca2_s = ca2.to_str().unwrap();
    let script2 = format!(
        r#"use core::http2::get_unix
use core::http2::request_unix
async fn main(): () raise str {{
    let hs: Vec<(str, str)> = Vec::new()
    let body: Vec<u8> = Vec::new()
    // max_redirects=0：不跟随，返回首个 302
    let r00 = request_unix("{sock2}", "GET", "https://localhost/r302", &hs, "", &body[..], false, 0).await
    let r0 = r00
    println("0:" + to_string(r0.status))
    // max_redirects>0：继续在同一 socket 上跟随 Location
    let r10 = request_unix("{sock2}", "GET", "https://localhost/r302", &hs, "", &body[..], false, 1).await
    let r1 = r10
    println("1:" + to_string(r1.status) + " " + r1.text())
    let r20 = get_unix("{sock2}", "https://localhost/r302").await
    let r2 = r20
    println("2:" + to_string(r2.status))

}}
"#
    );
    let (out2, err2, rc2) = run_script(
        "h2-unix-redirect.lx",
        &script2,
        &[("LX_TLS_CA_FILE", ca2_s)],
    );
    drop(srv2);
    if rc2 != 0 && err2.contains("TLS 依赖缺失") {
        return;
    }
    assert_eq!(rc2, 0, "stdout: {out2}\nstderr: {err2}");
    assert!(err2.is_empty(), "不应有诊断：{err2}");
    assert_eq!(out2, "0:302\n1:200 GET /hello\n2:302\n");
}

#[test]
fn core_http2_unix_offline_runs() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let entry = repo_root().join("tests/core/http2_unix.lx");
    let (out, err, rc) = lx_env(&["run", entry.to_str().unwrap()], &[]);
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "stderr: {err}");
    assert_eq!(
        out,
        "get HTTP/2: Unix socket 路径不能为空\n\
         post HTTP/2: Unix socket 路径不能为空\n\
         post_bytes HTTP/2: Unix socket 路径不能为空\n\
         redirects HTTP/2: 重定向次数必须在 0..10\n\
         scheme HTTP: 仅支持 http:// 或 https:// URL\n\
         method HTTP/2: 请求方法非法\n\
         header HTTP/2: 不允许自定义托管请求头 Host\n"
    );
}

#[test]
fn example_http2_unix_offline_runs() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = repo_root();
    let example = root.join("examples/async/async_http2_unix.lx");
    let (out, err, rc) = lx_env(&["run", example.to_str().unwrap()], &[]);
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "stderr: {err}");
    assert_eq!(
        out,
        "get path: HTTP/2: Unix socket 路径不能为空\n\
         post path: HTTP/2: Unix socket 路径不能为空\n\
         redirects: HTTP/2: 重定向次数必须在 0..10\n\
         scheme: HTTP: 仅支持 http:// 或 https:// URL\n"
    );
}
