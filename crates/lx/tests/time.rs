//! `core::time`（DateTime / Duration / RFC 3339）与示例 `examples/std/time.lx` 的端到端回归。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_rel(rel: &str) -> (bool, String, String) {
    let entry = repo_root().join(rel);
    assert!(entry.exists(), "找不到文件：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn core_time_matches_expectation() {
    let (ok, stdout, stderr) = run_rel("tests/core/time_core.lx");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "\
=== utc_iso 交叉校验 ===
true
true
true
true
true
true
true
true
true
true
true
true
true
true
true
true
true
true
true
true
=== utc_from_millis / to_unix_millis ===
1969-12-31T23:59:59.999Z
1969-12-31T23:59:58.999Z
999000000
-1
-1001
253402300799999
1970
true
=== format_rfc3339 小数与 Display / Eq ===
2024-02-29T12:00:00.500Z
2024-02-29T12:00:00.001Z
2024-02-29T12:00:00.000123Z
2024-02-29T12:00:00.123456789Z
2024-02-29T12:00:00.000000100Z
0000-01-01T00:00:00Z
9999-12-31T23:59:59Z
false
true
true
2024-02-29T12:00:00.500Z
val=2024-02-29T12:00:00.500Z
=== parse_rfc3339 接受样例 ===
2026-12-27T19:53:43Z
2026-12-27T19:53:43.500Z
2026-12-27T11:53:43Z
2026-12-26T23:30:00Z
2026-12-28T00:30:00Z
2026-12-27T06:00:00Z
2026-12-27T00:00:00Z
2026-12-27T00:00:00Z
2026-12-27T00:00:00.123456789Z
2026-12-27T00:00:00.123456780Z
2026-12-27T00:00:00.123456Z
2026-12-27T00:00:00.123400Z
2024-02-29T12:34:56Z
0000-01-01T00:00:00Z
9999-12-31T23:59:59Z
=== parse_rfc3339 拒绝样例 ===
rfc3339: 长度不足
rfc3339: 长度不足
rfc3339: 长度不足
rfc3339: 缺少时区
rfc3339: 数字非法
rfc3339: 分隔符非法
rfc3339: 分隔符非法
rfc3339: 多余字符
rfc3339: 多余字符
rfc3339: 月份越界
rfc3339: 月份越界
rfc3339: 日期越界
rfc3339: 日期越界
rfc3339: 日期越界
rfc3339: 小时越界
rfc3339: 分钟越界
rfc3339: 秒越界
rfc3339: 数字非法
rfc3339: 小数位过多
rfc3339: 时区偏移越界
rfc3339: 时区偏移越界
rfc3339: 分隔符非法
rfc3339: 缺少时区
rfc3339: 缺少时区
rfc3339: 超出 0000-9999 年范围
rfc3339: 超出 0000-9999 年范围
rfc3339: 缺少时区
=== 非法字段与域越界 panic ===
false
true
PANIC:format_rfc3339: 时间字段非法
PANIC:to_unix_sec: 时间字段非法
PANIC:to_unix_millis: 时间字段非法
PANIC:format_rfc3339: 时间字段非法
PANIC:format_rfc3339: 时间字段非法
PANIC:utc_from_sec: 超出 0000-9999 年范围
PANIC:utc_from_sec: 超出 0000-9999 年范围
PANIC:utc_from_millis: 超出 0000-9999 年范围
PANIC:utc_from_millis: 超出 0000-9999 年范围
=== Duration ===
1500000000
1500000
1500
1
-1
-1
1500000
3000000000
9223372036
1750
1250
-1250
-250
250
false
true
false
true
true
OK:1500000000
PANIC:Duration::from_secs: 溢出
PANIC:Duration::from_secs: 溢出
PANIC:Duration::from_millis: 溢出
PANIC:Duration::from_micros: 溢出
PANIC:Duration::neg: 溢出
PANIC:Duration::abs: 溢出
PANIC:Duration::add: 溢出
PANIC:Duration::sub: 溢出
=== DateTime 线性时间轴运算 ===
OK:1970-01-01T00:00:00.100Z
OK:1969-12-31T23:59:59.999999999Z
OK:1970-01-01T00:00:00Z
OK:1969-12-31T23:59:58.999999999Z
OK:1970-01-01T00:00:01Z
OK:1969-12-31T23:59:59.999000001Z
OK:1969-12-31T23:59:59.998Z
OK:2024-02-29T00:00:00Z
OK:2024-03-01T23:59:59Z
OK:2024-02-29T23:59:59Z
OK:1677-09-21T00:12:43.145224192Z
OK:2262-04-11T23:47:16.854775808Z
OK:2262-04-11T23:47:16.854775807Z
OK:1677-09-21T00:12:43.145224193Z
OK:0000-01-01T00:00:00Z
PANIC:DateTime::add: 超出 0000-9999 年范围
PANIC:DateTime::sub: 超出 0000-9999 年范围
PANIC:DateTime::add: 超出 0000-9999 年范围
PANIC:DateTime::sub: 超出 0000-9999 年范围
OK:9999-12-31T23:59:59.999999999Z
PANIC:DateTime::add: 时间字段非法
PANIC:DateTime::sub: 时间字段非法
OK:1500000000
OK:-1500000000
OK:500000000
OK:-500000000
OK:999000000
OK:-999000000
OK:0
PANIC:DateTime::diff: 溢出
PANIC:DateTime::diff: 时间字段非法
true
true
=== now_utc ===
true
true
true
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn std_time_example_runs() {
    let (ok, stdout, stderr) = run_rel("examples/std/time.lx");
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "\
2025-12-06T05:46:40Z
2026-12-27T11:53:43.500Z
33372423500
90250
拒绝: rfc3339: 日期越界
";
    assert_eq!(stdout, want);
}
