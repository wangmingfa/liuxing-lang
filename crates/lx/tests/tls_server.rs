// TLS 服务端与 mTLS 集成测试：同步/异步监听器、双向证书、配置错误、超时取消。
// 复用系统 OpenSSL 动态加载运行时；无 OpenSSL 环境按现有 TLS 测试口径跳过。
#![allow(non_snake_case)]

use std::process::Command;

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

const ROGUE_CERT_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIICqjCCAZICCQD6p2JTWSVZ5jANBgkqhkiG9w0BAQsFADAXMRUwEwYDVQQDDAxy
b2d1ZS1jbGllbnQwHhcNMjYxMjIxMDQwNTU4WhcNMzYxMjE4MDQwNTU4WjAXMRUw
EwYDVQQDDAxyb2d1ZS1jbGllbnQwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAwggEK
AoIBAQC2PesT0+BsCoO9UD7UolwVCZINTXjnMsYVrHKm1gLJXj9Nk/jS9pMwMN0K
fwjqFZz6o5WGdIDnSie6/+4fDXlxLbYC61oBmA/rOOaB5OoztXBY19fbvObYFE9h
g5fibekS7L/u8XLcrPXUCK4aHkpsvlm8yFtGC59dMWDc4VHxjre8BrGscs5GL2Im
0bSBXzrrqipBrjvcipyqAEveVlWp2IpUUnCGSuBuJ5Oc8C6anzBadGU5uWHNj/sX
FNYWCmOE9c+hgm/ixBqG2BKJz3vcgh6l2vLrng4itDTYXiK4gD4dBUSPd3+tN+DV
gB+5UkAip8yAr+2TJa9cvVTwaAA9AgMBAAEwDQYJKoZIhvcNAQELBQADggEBAHr1
rFbdSK0fLQbEcfZpleOLeVg8lhI7K3fWga5e44yHvHdCwNoUo+mQg9FYLKU39U3e
co9dHt3BEHbo9h0RJpeWINgeVabvZDLuGXC0nqWRbI5agaI0vbSlZeIznyQLRsA6
aK23ak7fd7FrfjFE/zyl0T8EdlXN0o/NPMP2ia9JEUmEmecBjB8ALIE1QFBUaAdE
4wbSU58+H6gZrsyH1AQfWazsvODiWDUVrR00+r+7B8vaYmqUYzgByOvh/n4RzkCB
erXbPW6IhKb8Xz5wvoxsPKjOFbbjRG7aRIQkzYU5y8u/2kKMf0tyukwkjkWsjg+d
bN+pkbBH3i54MC+V5vQ=
-----END CERTIFICATE-----
"#;
const ROGUE_KEY_PEM: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQC2PesT0+BsCoO9
UD7UolwVCZINTXjnMsYVrHKm1gLJXj9Nk/jS9pMwMN0KfwjqFZz6o5WGdIDnSie6
/+4fDXlxLbYC61oBmA/rOOaB5OoztXBY19fbvObYFE9hg5fibekS7L/u8XLcrPXU
CK4aHkpsvlm8yFtGC59dMWDc4VHxjre8BrGscs5GL2Im0bSBXzrrqipBrjvcipyq
AEveVlWp2IpUUnCGSuBuJ5Oc8C6anzBadGU5uWHNj/sXFNYWCmOE9c+hgm/ixBqG
2BKJz3vcgh6l2vLrng4itDTYXiK4gD4dBUSPd3+tN+DVgB+5UkAip8yAr+2TJa9c
vVTwaAA9AgMBAAECggEAJwOOZcpACyEdHtQk/0Razi4kVDC3p1cZTN6EFO9P3WgN
yT/aTt92lyR+zZZwhBxoZMfMZOJgDiOz6baMdZ1e2Dne8zULKbgyADtILZqiALvg
90QN8/62tJ90dv3C8DhzYxfH5xFNc6ybW+8XxoOhjzIY5+9EivRGA59kiyS5dCqq
5n/YmtvnslF3utZEi3YjvhB62jz749L353WQPu0e56JHL5+acv/rDL7gt5LV8++1
qOIONq0B5bpAov7Id4TdBW03J3PonSBV8XkoUKD1KfHEjerHnVBVnHv77c0FJvCY
svcmWL0H2o+50dV56TLFI3Lnc32M0Lu8dkLgB6H4gQKBgQDfV7JHHoIBz8YRcd6l
IsKmWksFzFaLrW194s3HoxKnmtSEy+tmfqZWH4n8v2XLIqvEkwOnwIdXHHg/ueqv
QeUQTf8W4xjB5Irw4BPb+LhbupMAjISQjtpX72DHvfTHOZYidCpXhF3eNnCw0gUJ
VaH3uYAjx3Z8IuM5dFaUtY2BLQKBgQDQ47bIJY+Iuh8fp4UeAiAUeRAngr0QZuVv
v7B/HQ8+Art+noDD/QQ5f7yeTUEnwGVlkHyd7g+eQckea5cOqieBOjUT9vU6gnUZ
/9OLTtT3knZQ3ebxRKS2S4c9MQUhLijYs9enc+uHak4Yl81ZDNvZgPv105c5opw2
TNfD3rVFUQKBgBsIBi/NZXbKqvJZkdTyzBROQV5GSQNGzkW6OaW7+voGJ0qbU7Zo
BcHOt2i70ZowbBGyqXKYPskwTO2Jlvn3Q74hcopWmhx9iMN2m3C4Pbf8cOZUG4dT
guG5u0DxoLqsIZux654EC0hl1mXQRYPHtX7CGNw7u/9ySYYeqov9HU9RAoGBAMju
QaPEfYzHe6i3OxTidnk6+o8G81YTpB8aBGxBR6geeLwTO0lK2AV3GbgsF8BlESPh
F/3SQLO6E/tvAp7YjaeAlg3eP4VId9vKeXJHIhQCjky7JqptnQK9JBl4Tbbc7+2D
EK3Ck4xudTCy1JQUCmXt7G9KWOzXvet9fw6p6zQBAoGBAK6A2AgP6VrrqfHMwcwa
bvt+dt1dfaYt1RLecEKvHmahbfhGsKNZ3co5HfxC6a66lJ+I/UdSyODROwLkRjuA
TydQo8o7HfacIh8m/yeuFX5+i6ie1Y9wrs9G2rE2aOuJqHaeJdmcfACV64uANqGC
6TxKc9kUmDOe2A9dOJsaLYHt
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

fn lx_path(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn setup_certs(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("ca.pem"), CA_PEM).unwrap();
    std::fs::write(dir.join("srv.pem"), SRV_CERT_PEM).unwrap();
    std::fs::write(dir.join("srv.key"), SRV_KEY_PEM).unwrap();
    std::fs::write(dir.join("bad.pem"), BAD_CERT_PEM).unwrap();
    std::fs::write(dir.join("bad.key"), BAD_KEY_PEM).unwrap();
    std::fs::write(dir.join("rogue.pem"), ROGUE_CERT_PEM).unwrap();
    std::fs::write(dir.join("rogue.key"), ROGUE_KEY_PEM).unwrap();
}

fn run_script(
    dir: &std::path::Path,
    name: &str,
    src: &str,
    envs: &[(&str, &str)],
) -> Option<(String, String, i32)> {
    let p = dir.join(name);
    std::fs::write(&p, src).unwrap();
    let args = vec!["run", p.to_str().unwrap()];
    let (out, err, rc) = lx_env(&args, envs);
    if rc != 0 && err.contains("TLS 依赖缺失") {
        eprintln!(
            "跳过：本机无 OpenSSL 运行时（{}）",
            err.lines().next().unwrap_or("")
        );
        return None;
    }
    Some((out, err, rc))
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

#[test]
fn tls_server_sync_roundtrip_and_listener_close() {
    let dir = std::env::temp_dir().join(format!("lx-tls-srv-sync-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let script = format!(
        r#"use core::net::TcpStream
use core::net::TlsListener
use core::net::TlsServerConfig

fn clientFn(port: i32): i64 raise str {{
    let r = TcpStream::connect_tls("localhost", port)
    let mut c = r
    defer c.close()
    let msg = "ping".to_bytes()
    c.send(&msg[..])
    let rr = c.recv(64)
    let got = rr
    got.len() as i64
}}

fn main(): () raise str {{
    let cfg = TlsServerConfig::new("{cert}", "{key}")
    let mut listener = TlsListener::bind(&cfg, "127.0.0.1", 0)
    defer listener.close()
    let pr = listener.local_port()
    let port = pr
    let t = spawn_thread {{ clientFn(port) or {{ let _ = e; -1i64 }} }}
    let ar = listener.accept()
    let mut conn = ar
    defer conn.close()
    let cl = listener.close()
    cl
    let cr = conn.recv(64)
    let req = cr
    println("server " + to_string(req.len() as i64))
    let pong = "pong".to_bytes()
    let sr = conn.send(&pong[..])
    sr
    let tr = t.await
    let n = tr
    println("client " + to_string(n))

}}
"#
    );
    let Some((out, err, rc)) = run_script(&dir, "sync.lx", &script, &[("LX_TLS_CA_FILE", &ca)])
    else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "server 4\nclient 4\n");
}

#[test]
fn tls_server_config_errors_and_closed_listener() {
    let dir = std::env::temp_dir().join(format!("lx-tls-srv-cfg-{}", std::process::id()));
    setup_certs(&dir);
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let bad_key = lx_path(&dir.join("bad.key"));
    let missing_cert = lx_path(&dir.join("nope.pem"));
    let missing_key = lx_path(&dir.join("nope.key"));
    let missing_ca = lx_path(&dir.join("nope-ca.pem"));
    let script = format!(
        r#"use core::net::TlsClientAuth
use core::net::TlsListener
use core::net::TlsServerConfig

fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}

fn main(): () raise str {{
    let c0 = TlsServerConfig::new("{missing_cert}", "{key}")
    report("ok", TlsListener::bind(&c0, "127.0.0.1", 0) or {{ println("cert " + to_string(e.starts_with("TLS 服务端证书加载失败"))); None }})
    let c1 = TlsServerConfig::new("{cert}", "{missing_key}")
    report("ok", TlsListener::bind(&c1, "127.0.0.1", 0) or {{ println("key " + to_string(e.starts_with("TLS 服务端私钥加载失败"))); None }})
    let c2 = TlsServerConfig::new("{cert}", "{bad_key}")
    report("ok", TlsListener::bind(&c2, "127.0.0.1", 0) or {{ println(e); None }})
    let mut c3 = TlsServerConfig::new("{cert}", "{key}")
    let _ = c3.set_client_auth(TlsClientAuth::Required, "{missing_ca}")
    report("ok", TlsListener::bind(&c3, "127.0.0.1", 0) or {{ println("ca " + to_string(e.starts_with("TLS 服务端 CA 加载失败"))); None }})
    let cfg = TlsServerConfig::new("{cert}", "{key}")
    let mut l = TlsListener::bind(&cfg, "127.0.0.1", 0)
    let pr = l.local_port()
    let port = pr
    println("port_ok " + to_string(port > 0))
    l.close()
    l.close()
    println("closed " + to_string(l.is_closed()))
    report("ok", l.accept() or {{ println(e); None }})
    report("ok", l.local_port() or {{ println(e); None }})
    report("ok", l.set_timeout(10) or {{ println(e); None }})

}}
"#
    );
    let Some((out, err, rc)) = run_script(&dir, "cfg.lx", &script, &[]) else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "cert true\n\
         key true\n\
         TLS 服务端私钥与证书不匹配\n\
         ca true\n\
         port_ok true\n\
         closed true\n\
         TlsListener: 已关闭\n\
         TlsListener: 已关闭\n\
         TlsListener: 已关闭\n"
    );
}

#[test]
fn tls_server_mtls_required_and_optional() {
    let dir = std::env::temp_dir().join(format!("lx-tls-srv-mtls-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let rogue_cert = lx_path(&dir.join("rogue.pem"));
    let rogue_key = lx_path(&dir.join("rogue.key"));
    let script = format!(
        r#"use core::net::TcpStream
use core::net::TlsClientAuth
use core::net::TlsClientConfig
use core::net::TlsListener
use core::net::TlsServerConfig

fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}
fn is_err<T>(r: T?): bool {{ r.is_none() }}

fn clientNoCert(port: i32): i64 raise str {{
    let r = TcpStream::connect_tls("localhost", port)
    let mut c = r
    defer c.close()
    let msg = "hello".to_bytes()
    c.send(&msg[..])
    let rr = c.recv(64)
    let got = rr
    got.len() as i64
}}

fn clientWith(port: i32, cert_file: str, key_file: str): i64 raise str {{
    let ccfg = TlsClientConfig::new(cert_file, key_file)
    let r = TcpStream::connect_tls_with("localhost", port, &ccfg)
    let mut c = r
    defer c.close()
    let msg = "hello".to_bytes()
    c.send(&msg[..])
    let rr = c.recv(64)
    let got = rr
    got.len() as i64
}}

fn startNoCert(port: i32): JoinHandle<i64> {{
    spawn_thread {{ clientNoCert(port) or {{ let _ = e; -1i64 }} }}
}}

fn startWith(port: i32, cert_file: str, key_file: str): JoinHandle<i64> {{
    spawn_thread {{ clientWith(port, cert_file, key_file) or {{ let _ = e; -1i64 }} }}
}}

fn main(): () raise str {{
    let mut scfg = TlsServerConfig::new("{cert}", "{key}")
    let _ = scfg.set_client_auth(TlsClientAuth::Required, "{ca}")
    let mut listener = TlsListener::bind(&scfg, "127.0.0.1", 0)
    defer listener.close()
    let pr = listener.local_port()
    let port = pr

    let t1 = startNoCert(port)
    let a1: TcpStream? = listener.accept() or {{ println("no cert server " + e); let n: TcpStream? = None; n }}
    match a1 {{
        Some(c) => {{
            let mut cc = c
            let _ = cc.close()
            println("no cert server ok")
        }},
        None => {{}},
    }}
    let n1 = t1.await
    if n1 > 0 {{ println("no cert client ok") }} else {{ println("no cert client err") }}

    let t2 = startWith(port, "{rogue_cert}", "{rogue_key}")
    let a2: TcpStream? = listener.accept() or {{ println("bad server " + to_string(e.starts_with("TLS 客户端证书校验失败"))); let n: TcpStream? = None; n }}
    match a2 {{
        Some(c) => {{
            let mut cc = c
            let _ = cc.close()
            println("bad server ok")
        }},
        None => {{}},
    }}
    let r2 = t2.await
    println("bad client " + to_string(r2 < 0))

    let t3 = startWith(port, "{cert}", "{key}")
    let a3 = listener.accept()
    let mut conn = a3
    defer conn.close()
    let cr = conn.recv(64)
    let req = cr
    println("valid server " + to_string(req.len() as i64))
    let pong = "pong".to_bytes()
    let sr = conn.send(&pong[..])
    sr
    let r3 = t3.await
    let n3 = r3
    println("valid client " + to_string(n3))

    let mut ocfg = TlsServerConfig::new("{cert}", "{key}")
    let _ = ocfg.set_client_auth(TlsClientAuth::Optional, "{ca}")
    let mut olistener = TlsListener::bind(&ocfg, "127.0.0.1", 0)
    defer olistener.close()
    let opr = olistener.local_port()
    let oport = opr
    let t4 = startNoCert(oport)
    let oa = olistener.accept()
    let mut oc = oa
    defer oc.close()
    let ocr = oc.recv(64)
    let oreq = ocr
    println("optional server " + to_string(oreq.len() as i64))
    let okbody = "ok".to_bytes()
    let osr = oc.send(&okbody[..])
    osr
    let r4 = t4.await
    let n4 = r4
    println("optional client " + to_string(n4))

}}
"#
    );
    let Some((out, err, rc)) = run_script(&dir, "mtls.lx", &script, &[("LX_TLS_CA_FILE", &ca)])
    else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "no cert server TLS 客户端未提供证书\n\
         no cert client err\n\
         bad server true\n\
         bad client true\n\
         valid server 5\n\
         valid client 4\n\
         optional server 5\n\
         optional client 2\n"
    );
}

#[test]
fn tls_server_async_roundtrip_cancel_and_mtls_client() {
    let dir = std::env::temp_dir().join(format!("lx-tls-srv-async-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let port2 = free_port();
    let port3 = free_port();

    let script = format!(
        r#"use core::net::TcpStream
use core::net::TlsClientAuth
use core::net::TlsClientConfig
use core::net::TlsServerConfig
use core::net::TlsListener
use core::net::AsyncTcpStream
use core::net::AsyncTlsListener

fn is_err<T>(r: T?): bool {{ r.is_none() }}

fn rawClient(port: i32): i64 raise str {{
    let r = TcpStream::connect("127.0.0.1", port)
    let mut c = r
    let rr = c.recv(64)
    let got = rr
    let _ = c.close()
    got.len() as i64
}}

fn tlsClient(port: i32, cert_file: str, key_file: str): i64 raise str {{
    let ccfg = TlsClientConfig::new(cert_file, key_file)
    let r = TcpStream::connect_tls_with("localhost", port, &ccfg)
    let mut c = r
    let msg = "ping".to_bytes()
    let sr = c.send(&msg[..])
    sr
    let rr = c.recv(64)
    let got = rr
    let _ = c.close()
    got.len() as i64
}}

fn syncServer(port: i32, cert_file: str, key_file: str): i64 raise str {{
    let cfg = TlsServerConfig::new(cert_file, key_file)
    let mut listener = TlsListener::bind(&cfg, "127.0.0.1", port)
    defer listener.close()
    let ar = listener.accept()
    let mut conn = ar
    defer conn.close()
    let rr = conn.recv(64)
    let data = rr
    let pong = "pong".to_bytes()
    let sr = conn.send(&pong[..])
    sr
    data.len() as i64
}}

fn startRaw(port: i32): JoinHandle<i64> {{
    spawn_thread {{ rawClient(port) or {{ let _ = e; 0i64 }} }}
}}

fn startTls(port: i32, cert_file: str, key_file: str): JoinHandle<i64> {{
    spawn_thread {{ tlsClient(port, cert_file, key_file) or {{ let _ = e; -1i64 }} }}
}}

fn startServer(port: i32, cert_file: str, key_file: str): JoinHandle<i64> {{
    spawn_thread {{ syncServer(port, cert_file, key_file) or {{ let _ = e; -1i64 }} }}
}}

async fn accept_opt(l: &mut AsyncTlsListener): AsyncTcpStream? {{
    l.accept().await or {{ let _ = e; let n: AsyncTcpStream? = None; n }}
}}

async fn main(): () raise str {{
    let mut cfg = TlsServerConfig::new("{cert}", "{key}")
    let _ = cfg.set_client_auth(TlsClientAuth::Required, "{ca}")
    let br = AsyncTlsListener::bind(&cfg, "127.0.0.1", 0).await
    let mut listener = br
    defer listener.close()
    let pr = listener.local_port()
    let port = pr

    let raw = startRaw(port)
    let tr: AsyncTcpStream? = with_timeout(deadline_in(80), accept_opt(&mut listener)).await or {{ let _ = e; let n: AsyncTcpStream? = None; n }}
    let timed_out = is_err(tr)
    println("timeout " + to_string(timed_out))
    let rawres = raw.await
    let rn = rawres
    println("raw closed " + to_string(rn))

    let t = startTls(port, "{cert}", "{key}")
    let ar = listener.accept().await
    let mut conn = ar
    defer conn.close()
    let rr = conn.recv(64).await
    let req = rr
    println("async server " + to_string(req.len() as i64))
    let pong = "pong".to_bytes()
    let sr = conn.send(&pong[..]).await
    sr
    let tres = t.await
    let n = tres
    println("async client " + to_string(n))

    let ccfg = TlsClientConfig::new("{cert}", "{key}")
    let st2 = startServer({port2}, "{cert}", "{key}")
    sleep(100).await
    let cr2 = AsyncTcpStream::connect_tls_with("localhost", {port2}, &ccfg).await
    let mut ac2 = cr2
    defer ac2.close()
    let msg2 = "ping".to_bytes()
    let asr2 = ac2.send(&msg2[..]).await
    asr2
    let arr2 = ac2.recv(64).await
    let agot2 = arr2
    println("aconnect " + to_string(agot2.len() as i64))
    let q2 = ac2.quiesce().await
    q2
    let cl2 = ac2.close()
    cl2
    let sr2 = st2.await
    let sn2 = sr2
    println("sync server2 " + to_string(sn2))

    let st3 = startServer({port3}, "{cert}", "{key}")
    sleep(100).await
    let cr3 = AsyncTcpStream::connect("127.0.0.1", {port3}).await
    let mut ac3 = cr3
    defer ac3.close()
    let tsr3 = ac3.start_tls_with("localhost", &ccfg).await
    tsr3
    let asr3 = ac3.send(&msg2[..]).await
    asr3
    let arr3 = ac3.recv(64).await
    let agot3 = arr3
    println("astart " + to_string(agot3.len() as i64))
    let q3 = ac3.quiesce().await
    q3
    let cl3 = ac3.close()
    cl3
    let sr3 = st3.await
    let sn3 = sr3
    println("sync server3 " + to_string(sn3))

}}
"#
    );
    let Some((out, err, rc)) = run_script(&dir, "async.lx", &script, &[("LX_TLS_CA_FILE", &ca)])
    else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "timeout true\n\
         raw closed 0\n\
         async server 4\n\
         async client 4\n\
         aconnect 4\n\
         sync server2 4\n\
         astart 4\n\
         sync server3 4\n"
    );
}

#[test]
fn tls_server_alpn_and_peer_subject() {
    let dir = std::env::temp_dir().join(format!("lx-tls-srv-alpn-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let port2 = free_port();
    let port3 = free_port();

    let script = format!(
        r#"use core::net::TcpStream
use core::net::TcpListener
use core::net::TlsClientAuth
use core::net::TlsClientConfig
use core::net::TlsServerConfig
use core::net::TlsListener
use core::net::AsyncTcpStream
use core::net::AsyncTlsListener
use core::http2::get

fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}

async fn get_opt(url: str): core::http::HttpResponse? {{
    get(url).await or {{ let _ = e; let n: core::http::HttpResponse? = None; n }}
}}

fn queryClient(port: i32, cert_file: str, key_file: str): str raise str {{
    let ccfg = TlsClientConfig::new(cert_file, key_file)
    let cr = TcpStream::connect_tls_with("localhost", port, &ccfg)
    let mut c = cr
    defer c.close()
    let sub = c.tls_peer_subject()
    let al = c.tls_alpn_selected()
    let msg = "ping".to_bytes()
    let sr = c.send(&msg[..])
    sr
    let rr = c.recv(64)
    let got = rr
    to_string(got.len() as i64) + "|" + to_string(sub == "/CN=localhost") + "|" + to_string(al == "")
}}

fn queryServer(port: i32, cert_file: str, key_file: str): str raise str {{
    let mut cfg = TlsServerConfig::new(cert_file, key_file)
    let mut ps: Vec<str> = Vec::new()
    ps.push("h2")
    ps.push("http/1.1")
    let ar0 = cfg.set_alpn(ps)
    ar0
    let mut l = TlsListener::bind(&cfg, "127.0.0.1", port)
    defer l.close()
    let ar = l.accept()
    let mut c = ar
    defer c.close()
    let sub = c.tls_peer_subject()
    let al = c.tls_alpn_selected()
    let rr = c.recv(64)
    let req = rr
    let pong = "pong".to_bytes()
    let sr = c.send(&pong[..])
    sr
    to_string(req.len() as i64) + "|" + to_string(sub == "/CN=localhost") + "|" + to_string(al == "")
}}

fn startQueryClient(port: i32, cert_file: str, key_file: str): JoinHandle<str> {{
    spawn_thread {{ queryClient(port, cert_file, key_file) or {{ let _ = e; "" }} }}
}}

fn startQueryServer(port: i32, cert_file: str, key_file: str): JoinHandle<str> {{
    spawn_thread {{ queryServer(port, cert_file, key_file) or {{ let _ = e; "" }} }}
}}

fn h2Server(port: i32, cert_file: str, key_file: str): str raise str {{
    let mut cfg = TlsServerConfig::new(cert_file, key_file)
    let mut ps: Vec<str> = Vec::new()
    ps.push("http/1.1")
    ps.push("h2")
    let ar0 = cfg.set_alpn(ps)
    ar0
    let mut l = TlsListener::bind(&cfg, "127.0.0.1", port)
    defer l.close()
    let ar = l.accept()
    let mut c = ar
    defer c.close()
    let al = c.tls_alpn_selected()
    let mut submsg = "ok"
    let _sv: str = c.tls_peer_subject() or {{ submsg = e; "" }}
    to_string(al == "h2") + "|" + submsg
}}

fn startH2Server(port: i32, cert_file: str, key_file: str): JoinHandle<str> {{
    spawn_thread {{ h2Server(port, cert_file, key_file) or {{ let _ = e; "" }} }}
}}

fn echoServer(port: i32, cert_file: str, key_file: str): i64 raise str {{
    let cfg = TlsServerConfig::new(cert_file, key_file)
    let mut l = TlsListener::bind(&cfg, "127.0.0.1", port)
    defer l.close()
    let ar = l.accept()
    let mut c = ar
    defer c.close()
    let rr = c.recv(64)
    let req = rr
    let pong = "pong".to_bytes()
    let sr = c.send(&pong[..])
    sr
    req.len() as i64
}}

fn startEchoServer(port: i32, cert_file: str, key_file: str): JoinHandle<i64> {{
    spawn_thread {{ echoServer(port, cert_file, key_file) or {{ let _ = e; -1i64 }} }}
}}

fn plainClient(port: i32): i64 raise str {{
    let cr = TcpStream::connect("127.0.0.1", port)
    let mut c = cr
    let _ = c.close()
    1
}}

fn startPlain(port: i32): JoinHandle<i64> {{
    spawn_thread {{ plainClient(port) or {{ let _ = e; -1i64 }} }}
}}

async fn main(): () raise str {{
    let mut cfg = TlsServerConfig::new("{cert}", "{key}")
    let empty: Vec<str> = Vec::new()
    report("empty alpn ok", cfg.set_alpn(empty) or {{ println("empty alpn " + e); None }})
    let mut bad: Vec<str> = Vec::new()
    bad.push("")
    report("bad alpn ok", cfg.set_alpn(bad) or {{ println("bad alpn " + e); None }})
    let mut long = ""
    let mut li: i64 = 0
    while li < 256 {{
        long = long + "a"
        li = li + 1
    }}
    let mut badlong: Vec<str> = Vec::new()
    badlong.push(long)
    report("long alpn ok", cfg.set_alpn(badlong) or {{ println("long alpn " + e); None }})

    // 同步：客户端未提供 ALPN（普通 TLS 客户端），服务端不选 ALPN；双向查询证书主题
    let mut scfg = TlsServerConfig::new("{cert}", "{key}")
    let _ = scfg.set_client_auth(TlsClientAuth::Optional, "{ca}")
    let mut ps: Vec<str> = Vec::new()
    ps.push("h2")
    ps.push("http/1.1")
    let sr0 = scfg.set_alpn(ps)
    sr0
    let mut sl = TlsListener::bind(&scfg, "127.0.0.1", 0)
    defer sl.close()
    let spr = sl.local_port()
    let port = spr
    let tc = startQueryClient(port, "{cert}", "{key}")
    let sa = sl.accept()
    let mut sconn = sa
    defer sconn.close()
    let ssub = sconn.tls_peer_subject()
    let sal = sconn.tls_alpn_selected()
    let srr = sconn.recv(64)
    let sreq = srr
    let spong = "pong".to_bytes()
    let ssr = sconn.send(&spong[..])
    ssr
    println("sync server " + to_string(sreq.len() as i64) + "|" + to_string(ssub == "/CN=localhost") + "|" + to_string(sal == ""))
    let cr = tc.await
    let cs = cr
    println("sync client " + cs)

    // HTTP/2 客户端（TLS ALPN 只提供 h2）：服务端选中 h2，并能查到对端证书主题
    let th = startH2Server({port2}, "{cert}", "{key}")
    sleep(150).await
    let hf: core::http::HttpResponse? = with_timeout(deadline_in(3000), get_opt("https://localhost:{port2}/")).await or {{ let _ = e; let n: core::http::HttpResponse? = None; n }}
    let _ = hf
    let hr = th.await
    let hs = hr
    println("h2 server " + hs)

    // 异步客户端查询对端信息：连接同步服务端
    let te = startEchoServer({port3}, "{cert}", "{key}")
    sleep(100).await
    let accfg = TlsClientConfig::new("{cert}", "{key}")
    let acr = AsyncTcpStream::connect_tls_with("localhost", {port3}, &accfg).await
    let mut ac = acr
    defer ac.close()
    let acsub = ac.tls_peer_subject()
    let acal = ac.tls_alpn_selected()
    let amsg = "ping".to_bytes()
    let asr = ac.send(&amsg[..]).await
    asr
    let arr = ac.recv(64).await
    let agot = arr
    let qa = ac.quiesce().await
    qa
    let ca = ac.close()
    ca
    println("async client " + to_string(agot.len() as i64) + "|" + to_string(acsub == "/CN=localhost") + "|" + to_string(acal == ""))
    let er = te.await
    let en = er
    println("async client sync server " + to_string(en))

    // 异步服务端查询对端信息：mTLS 可选，客户端出示证书
    let mut ascfg = TlsServerConfig::new("{cert}", "{key}")
    let _ = ascfg.set_client_auth(TlsClientAuth::Optional, "{ca}")
    let mut aps: Vec<str> = Vec::new()
    aps.push("h2")
    let asr0 = ascfg.set_alpn(aps)
    asr0
    let abr = AsyncTlsListener::bind(&ascfg, "127.0.0.1", 0).await
    let mut al = abr
    defer al.close()
    let apr = al.local_port()
    let ap = apr
    let tcl = startQueryClient(ap, "{cert}", "{key}")
    let acpt = al.accept().await
    let mut asc = acpt
    defer asc.close()
    let asub = asc.tls_peer_subject()
    let aal = asc.tls_alpn_selected()
    println("async server " + to_string(asub == "/CN=localhost") + "|" + to_string(aal == ""))
    let aq = asc.quiesce().await
    aq
    let acl = asc.close()
    acl
    let qc = tcl.await
    if qc != "" {{ println("async server client done") }}

    // 非 TLS 的 TcpStream：查询报错，ALPN 为空串
    let plr = TcpListener::bind("127.0.0.1", 0)
    let mut pl = plr
    defer pl.close()
    let ppr = pl.local_port()
    let pp = ppr
    let tp = startPlain(pp)
    let pa = pl.accept()
    let mut pc = pa
    defer pc.close()
    report("plain subject ok", pc.tls_peer_subject() or {{ println("plain subject " + e); None }})
    println("plain alpn " + to_string(pc.tls_alpn_selected() == ""))
    let tr = tp.await
    let _ = tr

}}
"#
    );
    let Some((out, err, rc)) = run_script(&dir, "alpn.lx", &script, &[("LX_TLS_CA_FILE", &ca)])
    else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "empty alpn TLS ALPN 协议列表为空\n\
         bad alpn TLS ALPN 协议不能为空\n\
         long alpn TLS ALPN 协议过长\n\
         sync server 4|true|true\n\
         sync client 4|true|true\n\
         h2 server true|TLS 对端未提供证书\n\
         async client 4|true|true\n\
         async client sync server 4\n\
         async server true|true\n\
         async server client done\n\
         plain subject TcpStream: 未启用 TLS\n\
         plain alpn true\n"
    );
}

#[cfg(unix)]
#[test]
fn tls_unix_sync_roundtrip_mtls_and_errors() {
    let dir = std::env::temp_dir().join(format!("lx-tls-unix-sync-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let path = format!("/tmp/lx-tls-unix-sync-{}.sock", std::process::id());
    let path_mtls = format!("/tmp/lx-tls-unix-mtls-{}.sock", std::process::id());
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&path_mtls);
    let script = format!(
        r#"use core::net::TlsClientAuth
use core::net::TlsClientConfig
use core::net::TlsServerConfig
use core::net::UnixStream
use core::net::UnixTlsListener

fn report<T>(ok_msg: str, r: T?) {{
    if r.is_some() {{ println(ok_msg) }}
}}

fn clientFn(path: str): str raise str {{
    let r = UnixStream::connect_tls(path, "localhost")
    let mut c = r
    defer c.close()
    let sr: str? = c.tls_peer_subject() or {{ let _ = e; let n: str? = None; n }}
    let subj = match sr {{
        Some(s) => s.starts_with("/CN=localhost"),
        None => false,
    }}
    let alpn_len = c.tls_alpn_selected().len() as i64
    let mut again_msg = "ok"
    let _again: () = c.start_tls("localhost") or {{ again_msg = e; () }}
    let msg = "ping".to_bytes()
    c.send(&msg[..])
    let got = c.recv(64)
    to_string(got.len() as i64) + " " + to_string(subj) + " " + to_string(alpn_len) + " " + again_msg
}}

fn clientMtls(path: str, cert: str, key: str): i64 raise str {{
    let ccfg = TlsClientConfig::new(cert, key)
    let r = UnixStream::connect_tls_with(path, "localhost", &ccfg)
    let mut c = r
    defer c.close()
    let msg = "ping".to_bytes()
    c.send(&msg[..])
    let got = c.recv(64)
    got.len() as i64
}}

fn startClient(path: str): JoinHandle<str> {{
    spawn_thread {{ clientFn(path) or {{ let _ = e; "" }} }}
}}

fn startMtls(path: str, cert: str, key: str): JoinHandle<i64> {{
    spawn_thread {{ clientMtls(path, cert, key) or {{ let _ = e; -1i64 }} }}
}}

fn main(): () raise str {{
    let cfg = TlsServerConfig::new("{cert}", "{key}")
    report("empty ok", UnixTlsListener::bind(&cfg, "") or {{ println("empty " + e); None }})
    let mut listener = UnixTlsListener::bind(&cfg, "{path}")
    defer listener.close()
    listener.set_timeout(3000)
    let t = startClient("{path}")
    let ar = listener.accept()
    let mut conn = ar
    defer conn.close()
    let req = conn.recv(64)
    println("server " + to_string(req.len() as i64))
    let pong = "pong".to_bytes()
    conn.send(&pong[..])
    let cl = listener.close()
    cl
    println("closed " + to_string(listener.is_closed()))
    report("accept ok", listener.accept() or {{ println("accept " + e); None }})
    let tr = t.await
    let n = tr
    println("client " + to_string(n))

    let mut mcfg = TlsServerConfig::new("{cert}", "{key}")
    let _ = mcfg.set_client_auth(TlsClientAuth::Required, "{ca}")
    let mut mlistener = UnixTlsListener::bind(&mcfg, "{path_mtls}")
    defer mlistener.close()
    let tbad = startClient("{path_mtls}")
    report("nocert ok", mlistener.accept() or {{ let _ = e; println("nocert err"); None }})
    let _ = tbad.await
    let tgood = startMtls("{path_mtls}", "{cert}", "{key}")
    let mconn = mlistener.accept()
    let mut mc = mconn
    defer mc.close()
    let mut perr = ""
    let msub: str? = mc.tls_peer_subject() or {{ perr = e; let n: str? = None; n }}
    match msub {{
        Some(s) => println("mtls subject " + to_string(s.starts_with("/CN=localhost"))),
        None => println("mtls subject err " + perr),
    }}
    let mreq = mc.recv(64)
    println("mtls server " + to_string(mreq.len() as i64))
    let mpong = "pong".to_bytes()
    mc.send(&mpong[..])
    let mt = tgood.await
    let mn = mt
    println("mtls client " + to_string(mn))

}}
"#
    );
    let Some((out, err, rc)) = run_script(&dir, "sync.lx", &script, &[("LX_TLS_CA_FILE", &ca)])
    else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "empty UnixSocket: 路径不能为空\n\
         server 4\n\
         closed true\n\
         accept UnixTlsListener: 已关闭\n\
         client 4 true 0 UnixStream: 已启用 TLS\n\
         nocert err\n\
         mtls subject true\n\
         mtls server 4\n\
         mtls client 4\n"
    );
    assert!(
        std::path::Path::new(&path).exists(),
        "close 不应删除 socket 文件"
    );
    assert!(
        std::path::Path::new(&path_mtls).exists(),
        "close 不应删除 socket 文件"
    );
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&path_mtls);
}

#[cfg(unix)]
#[test]
fn tls_unix_async_listener_and_stream_variants() {
    let dir = std::env::temp_dir().join(format!("lx-tls-unix-async-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let pid = std::process::id();
    let paths: Vec<String> = (1..=5)
        .map(|i| format!("/tmp/lx-tls-unix-async-{pid}-{i}.sock"))
        .collect();
    for p in &paths {
        let _ = std::fs::remove_file(p);
    }
    let script = format!(
        r#"use core::net::AsyncUnixStream
use core::net::AsyncUnixTlsListener
use core::net::TlsClientAuth
use core::net::TlsClientConfig
use core::net::TlsServerConfig
use core::net::UnixStream
use core::net::UnixTlsListener

fn is_err<T>(r: T?): bool {{ r.is_none() }}

fn syncClient(path: str): i64 raise str {{
    let r = UnixStream::connect_tls(path, "localhost")
    let mut c = r
    defer c.close()
    let msg = "ping".to_bytes()
    c.send(&msg[..])
    let got = c.recv(64)
    got.len() as i64
}}

fn syncServer(path: str, cert: str, key: str): i64 raise str {{
    let cfg = TlsServerConfig::new(cert, key)
    let mut listener = UnixTlsListener::bind(&cfg, path)
    defer listener.close()
    let ar = listener.accept()
    let mut conn = ar
    defer conn.close()
    let req = conn.recv(64)
    let pong = "pong".to_bytes()
    conn.send(&pong[..])
    req.len() as i64
}}

fn syncMtlsServer(path: str, cert: str, key: str, ca: str): i64 raise str {{
    let mut cfg = TlsServerConfig::new(cert, key)
    let _ = cfg.set_client_auth(TlsClientAuth::Required, ca)
    let mut listener = UnixTlsListener::bind(&cfg, path)
    defer listener.close()
    let ar = listener.accept()
    let mut conn = ar
    defer conn.close()
    let req = conn.recv(64)
    let pong = "pong".to_bytes()
    conn.send(&pong[..])
    req.len() as i64
}}

fn startSyncClient(path: str): JoinHandle<i64> {{
    spawn_thread {{ syncClient(path) or {{ let _ = e; -1i64 }} }}
}}

fn startSyncServer(path: str, cert: str, key: str): JoinHandle<i64> {{
    spawn_thread {{ syncServer(path, cert, key) or {{ let _ = e; -1i64 }} }}
}}

fn startSyncMtlsServer(path: str, cert: str, key: str, ca: str): JoinHandle<i64> {{
    spawn_thread {{ syncMtlsServer(path, cert, key, ca) or {{ let _ = e; -1i64 }} }}
}}

async fn accept_opt(l: &mut AsyncUnixTlsListener): AsyncUnixStream? {{
    l.accept().await or {{ let _ = e; let n: AsyncUnixStream? = None; n }}
}}

async fn main(): () raise str {{
    let cfg = TlsServerConfig::new("{cert}", "{key}")
    let br = AsyncUnixTlsListener::bind(&cfg, "{p1}").await
    let mut listener = br
    defer listener.close()
    let tr: AsyncUnixStream? = with_timeout(deadline_in(50), accept_opt(&mut listener)).await or {{ let _ = e; let n: AsyncUnixStream? = None; n }}
    println("timeout " + to_string(is_err(tr)))

    let t = startSyncClient("{p1}")
    let ar = listener.accept().await
    let mut conn = ar
    defer conn.close()
    let rr = conn.recv(64).await
    let req = rr
    println("async listener server " + to_string(req.len() as i64))
    let pong = "pong".to_bytes()
    let sr = conn.send(&pong[..]).await
    sr
    let tres = t.await
    let tn = tres
    println("sync client " + to_string(tn))
    let q = conn.quiesce().await
    q
    let cl = conn.close()
    cl
    let lcl = listener.close()
    lcl
    println("listener closed " + to_string(listener.is_closed()))
    let mut lmsg = "ok"
    let ar2: AsyncUnixStream? = listener.accept().await or {{ lmsg = e; let n: AsyncUnixStream? = None; n }}
    println("accept " + lmsg)

    let st2 = startSyncServer("{p2}", "{cert}", "{key}")
    sleep(100).await
    let cr2 = AsyncUnixStream::connect_tls("{p2}", "localhost").await
    let mut ac2 = cr2
    defer ac2.close()
    let m2 = "ping".to_bytes()
    let s2 = ac2.send(&m2[..]).await
    s2
    let r2 = ac2.recv(64).await
    let g2 = r2
    println("connect_tls " + to_string(g2.len() as i64))
    let q2 = ac2.quiesce().await
    q2
    let c2 = ac2.close()
    c2
    let sr2 = st2.await
    let sn2 = sr2
    println("sync server2 " + to_string(sn2))

    let st3 = startSyncServer("{p3}", "{cert}", "{key}")
    sleep(100).await
    let cr3 = AsyncUnixStream::connect("{p3}").await
    let mut ac3 = cr3
    defer ac3.close()
    let tsr3 = ac3.start_tls("localhost").await
    tsr3
    let s3 = ac3.send(&m2[..]).await
    s3
    let r3 = ac3.recv(64).await
    let g3 = r3
    println("start_tls " + to_string(g3.len() as i64))
    let q3 = ac3.quiesce().await
    q3
    let c3 = ac3.close()
    c3
    let sr3 = st3.await
    let sn3 = sr3
    println("sync server3 " + to_string(sn3))

    let ccfg = TlsClientConfig::new("{cert}", "{key}")
    let st4 = startSyncMtlsServer("{p4}", "{cert}", "{key}", "{ca}")
    sleep(100).await
    let cr4 = AsyncUnixStream::connect_tls_with("{p4}", "localhost", &ccfg).await
    let mut ac4 = cr4
    defer ac4.close()
    let s4 = ac4.send(&m2[..]).await
    s4
    let r4 = ac4.recv(64).await
    let g4 = r4
    println("connect_tls_with " + to_string(g4.len() as i64))
    let q4 = ac4.quiesce().await
    q4
    let c4 = ac4.close()
    c4
    let sr4 = st4.await
    let sn4 = sr4
    println("sync server4 " + to_string(sn4))

    let st5 = startSyncMtlsServer("{p5}", "{cert}", "{key}", "{ca}")
    sleep(100).await
    let cr5 = AsyncUnixStream::connect("{p5}").await
    let mut ac5 = cr5
    defer ac5.close()
    let tsr5 = ac5.start_tls_with("localhost", &ccfg).await
    tsr5
    let s5 = ac5.send(&m2[..]).await
    s5
    let r5 = ac5.recv(64).await
    let g5 = r5
    println("start_tls_with " + to_string(g5.len() as i64))
    let q5 = ac5.quiesce().await
    q5
    let c5 = ac5.close()
    c5
    let sr5 = st5.await
    let sn5 = sr5
    println("sync server5 " + to_string(sn5))

}}
"#,
        p1 = paths[0],
        p2 = paths[1],
        p3 = paths[2],
        p4 = paths[3],
        p5 = paths[4]
    );
    let Some((out, err, rc)) = run_script(&dir, "async.lx", &script, &[("LX_TLS_CA_FILE", &ca)])
    else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "timeout true\n\
         async listener server 4\n\
         sync client 4\n\
         listener closed true\n\
         accept AsyncUnixTlsListener: 已关闭\n\
         connect_tls 4\n\
         sync server2 4\n\
         start_tls 4\n\
         sync server3 4\n\
         connect_tls_with 4\n\
         sync server4 4\n\
         start_tls_with 4\n\
         sync server5 4\n"
    );
    for p in &paths {
        assert!(
            std::path::Path::new(p).exists(),
            "close 不应删除 socket 文件: {p}"
        );
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(unix)]
#[test]
fn tls_unix_offline_path_validation() {
    let p = format!(
        "{}/../../tests/core/tls_unix.lx",
        env!("CARGO_MANIFEST_DIR")
    );
    let (out, err, rc) = lx_env(&["run", &p], &[]);
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(
        out,
        "sync tls UnixSocket: 路径不能为空\n\
         sync mtls UnixSocket: 路径不能为空\n\
         async tls UnixSocket: 路径不能为空\n\
         async mtls UnixSocket: 路径不能为空\n"
    );
}

#[cfg(unix)]
#[test]
fn http_client_tls_over_unix_sync_and_async() {
    let dir = std::env::temp_dir().join(format!("lx-tls-http-unix-{}", std::process::id()));
    setup_certs(&dir);
    let ca = lx_path(&dir.join("ca.pem"));
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let ps = format!("/tmp/lx-http-tls-unix-sync-{}.sock", std::process::id());
    let pa = format!("/tmp/lx-http-tls-unix-async-{}.sock", std::process::id());
    let _ = std::fs::remove_file(&ps);
    let _ = std::fs::remove_file(&pa);

    let server = r#"fn serveOne(mut l: UnixTlsListener, resp: str): i64 raise str {
    defer l.close()
    let mut c = l.accept()
    defer c.close()
    let req = c.recv(4096)
    let rb = resp.to_bytes()
    c.send(&rb[..])
    req.len() as i64
}

fn startServer(l: UnixTlsListener, resp: str): JoinHandle<i64> {
    spawn_thread { serveOne(l, resp) or { let _ = e; -1i64 } }
}
"#;

    let script_sync = format!(
        r#"use core::http::get_unix
use core::net::TlsServerConfig
use core::net::UnixTlsListener

{server}
fn main(): () raise str {{
    let cfg = TlsServerConfig::new("{cert}", "{key}")
    let listener = UnixTlsListener::bind(&cfg, "{sock}")
    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nsecure!!"
    let t = startServer(listener, resp)
    let r = get_unix("{sock}", "https://localhost/hello")
    println("status=" + to_string(r.status) + " body=" + r.text())
    let _tr = t.await

}}
"#,
        server = server,
        cert = cert,
        key = key,
        sock = ps
    );
    let Some((out, err, rc)) = run_script(
        &dir,
        "http_tls_sync.lx",
        &script_sync,
        &[("LX_TLS_CA_FILE", &ca)],
    ) else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "status=200 body=secure!!\n");
    let _ = std::fs::remove_file(&ps);

    let script_async = format!(
        r#"use core::http::HttpResponse
use core::http_async::get_unix
use core::net::TlsServerConfig
use core::net::UnixTlsListener

{server}
async fn main(): () raise str {{
    let cfg = TlsServerConfig::new("{cert}", "{key}")
    let listener = UnixTlsListener::bind(&cfg, "{sock}")
    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nsecure!!"
    let t = startServer(listener, resp)
    let ar = get_unix("{sock}", "https://localhost/hello").await
    let r: HttpResponse = ar
    println("status=" + to_string(r.status) + " body=" + r.text())
    let _tr = t.await

}}
"#,
        server = server,
        cert = cert,
        key = key,
        sock = pa
    );
    let Some((out, err, rc)) = run_script(
        &dir,
        "http_tls_async.lx",
        &script_async,
        &[("LX_TLS_CA_FILE", &ca)],
    ) else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "status=200 body=secure!!\n");
    let _ = std::fs::remove_file(&pa);
}

#[test]
fn tls_listener_bind_with_options_sync_and_async() {
    let dir = std::env::temp_dir().join(format!("lx-tls-srv-opts-{}", std::process::id()));
    setup_certs(&dir);
    let cert = lx_path(&dir.join("srv.pem"));
    let key = lx_path(&dir.join("srv.key"));
    let script = format!(
        r#"use core::net::AsyncTlsListener
use core::net::SocketOptions
use core::net::TlsListener
use core::net::TlsServerConfig

async fn main(): () raise str {{
    let opts = SocketOptions::new()
    let cfg = TlsServerConfig::new("{cert}", "{key}")
    let l = TlsListener::bind_with_options(&cfg, "127.0.0.1", 0, opts)
    let mut listener = l
    let p = listener.local_port()
    println("sync_tls " + to_string(p > 0))
    listener.close()
    let a = AsyncTlsListener::bind_with_options(&cfg, "127.0.0.1", 0, opts).await
    let mut alistener = a
    let ap = alistener.local_port()
    println("async_tls " + to_string(ap > 0))
    alistener.close()
    ()
}}
"#
    );
    let Some((out, err, rc)) = run_script(&dir, "tls_options.lx", &script, &[]) else {
        return;
    };
    assert_eq!(rc, 0, "stdout: {out}\nstderr: {err}");
    assert!(err.is_empty(), "不应有诊断：{err}");
    assert_eq!(out, "sync_tls true\nasync_tls true\n");
}
