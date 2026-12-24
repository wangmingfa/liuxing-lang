//! Rust 版基准套件：与 `examples/bench/bench_*.lx` 的 12 个基准项一一对应，
//! 使用同一套校准/热身/采样/统计协议，由根目录 `bench-compare.sh` 与 Lx 对比。
//!
//! 直接运行：
//!   cargo run --release --manifest-path examples/bench/rust/Cargo.toml -- --json /tmp/rust.json
//!
//! 选项：`--samples N`、`--warmup-ms N`、`--sample-ms N`、`--json PATH`、`--help`。

mod harness;

use harness::{Bench, Row, Throughput};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::hint::black_box;
use std::process;

struct Config {
    samples: usize,
    warmup_ms: i64,
    sample_ms: i64,
    json: Option<String>,
}

fn usage() {
    println!(
        "用法: lx-bench-rs [--samples N] [--warmup-ms N] [--sample-ms N] [--json PATH]\n\
         \n\
         默认预算与 lx bench 一致：samples=10、warmup-ms=100、sample-ms=50。"
    );
}

fn need_val(args: &[String], i: &mut usize, opt: &str) -> String {
    *i += 1;
    match args.get(*i) {
        Some(v) => v.clone(),
        None => {
            eprintln!("error: `{opt}` 需要一个参数");
            process::exit(2);
        }
    }
}

fn parse_args() -> Config {
    let mut cfg = Config {
        samples: 10,
        warmup_ms: 100,
        sample_ms: 50,
        json: None,
    };
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let (opt, inline) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (arg, None),
        };
        let mut take = |name: &str| -> String {
            match &inline {
                Some(v) => v.clone(),
                None => need_val(&args, &mut i, name),
            }
        };
        match opt {
            "-h" | "--help" => {
                usage();
                process::exit(0);
            }
            "--samples" => {
                let v = take("--samples");
                match v.parse::<usize>() {
                    Ok(n) if n >= 1 => cfg.samples = n,
                    _ => {
                        eprintln!("error: `--samples` 需要一个正整数");
                        process::exit(2);
                    }
                }
            }
            "--warmup-ms" => {
                let v = take("--warmup-ms");
                match v.parse::<i64>() {
                    Ok(n) if n >= 0 => cfg.warmup_ms = n,
                    _ => {
                        eprintln!("error: `--warmup-ms` 需要一个非负整数");
                        process::exit(2);
                    }
                }
            }
            "--sample-ms" => {
                let v = take("--sample-ms");
                match v.parse::<i64>() {
                    Ok(n) if n >= 0 => cfg.sample_ms = n,
                    _ => {
                        eprintln!("error: `--sample-ms` 需要一个非负整数");
                        process::exit(2);
                    }
                }
            }
            "--json" => {
                cfg.json = Some(take("--json"));
            }
            other => {
                eprintln!("error: 未知选项 `{other}`");
                process::exit(2);
            }
        }
        i += 1;
    }
    cfg
}

// ---------------------------------------------------------------------------
// 基准负载（与 examples/bench/bench_*.lx 对齐）
// ---------------------------------------------------------------------------

fn build_vec(n: i64) -> Vec<i64> {
    let mut v: Vec<i64> = Vec::new();
    let mut i: i64 = 0;
    while i < n {
        v.push((i * 1103515245 + 12345) % 2147483647);
        i += 1;
    }
    v
}

fn build_near_sorted(n: i64) -> Vec<i64> {
    let mut v: Vec<i64> = Vec::new();
    let mut i: i64 = 0;
    while i < n {
        v.push((i / 8) * 8 + (7 - i % 8));
        i += 1;
    }
    v
}

fn build_map(n: i64) -> HashMap<i64, i64> {
    let mut m: HashMap<i64, i64> = HashMap::new();
    let mut i: i64 = 0;
    while i < n {
        m.insert(i, i * 2);
        i += 1;
    }
    m
}

fn build_json_doc(n: i64) -> String {
    let mut s = String::from("[");
    let mut i: i64 = 0;
    while i < n {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"id\":{},\"name\":\"item\",\"tags\":[\"a\",\"b\"],\"score\":0.5,\"ok\":true}}",
            i
        ));
        i += 1;
    }
    s.push(']');
    s
}

fn run_benches(b: &mut Bench) {
    // bench_json.lx
    {
        let doc = build_json_doc(64);
        let bytes = doc.len() as i64;
        let _ = b.bench_batched_with_throughput(
            "json/parse 64 objects",
            Throughput::Bytes(bytes),
            || build_json_doc(64),
            |s: String| serde_json::from_str::<Value>(&s).unwrap_or(Value::Null),
        );
        let parsed: Value = serde_json::from_str(&doc).unwrap_or(Value::Null);
        let _ = b.bench_with_throughput(
            "json/stringify 64 objects",
            Throughput::Bytes(bytes),
            || serde_json::to_string(&parsed).unwrap_or_default(),
        );
    }

    // bench_map.lx
    {
        let _ = b.bench("map/insert 1k", || {
            let mut m: HashMap<i64, i64> = HashMap::new();
            let mut i: i64 = 0;
            while i < 1000 {
                m.insert(i, i * 2);
                i += 1;
            }
            black_box(&m);
            m.len() as i64 + m.get(&999).copied().unwrap_or(0)
        });
        let base = build_map(1000);
        let _ = b.bench("map/lookup 1k", || {
            let mut sum: i64 = 0;
            let mut i: i64 = 0;
            while i < 1000 {
                sum += base.get(&i).copied().unwrap_or(0);
                i += 1;
            }
            sum
        });
    }

    // bench_sort.lx
    {
        let _ = b.bench_batched(
            "sort/256 i64",
            || build_near_sorted(256),
            |mut xs: Vec<i64>| {
                xs.sort();
                black_box(&xs);
                xs[0] + xs[xs.len() - 1]
            },
        );
        let _ = b.bench_batched(
            "sort/1k i64",
            || build_near_sorted(1000),
            |mut xs: Vec<i64>| {
                xs.sort();
                black_box(&xs);
                xs[0] + xs[xs.len() - 1]
            },
        );
        let _ = b.bench_batched(
            "sort/256 str",
            || {
                let mut v: Vec<String> = Vec::new();
                let mut i: i64 = 0;
                while i < 256 {
                    v.push(format!("item-{}", (i * 7919) % 1000));
                    i += 1;
                }
                v
            },
            |mut xs: Vec<String>| {
                xs.sort();
                black_box(&xs);
                xs[0].len()
            },
        );
    }

    // bench_str.lx
    {
        let text = "lx benchmark ".repeat(256);
        let bytes = text.len() as i64;
        let _ = b.bench_with_throughput("str/replace 3KB", Throughput::Bytes(bytes), || {
            text.replace("benchmark", "lang")
        });
        let _ = b.bench("str/split 256", || {
            let parts: Vec<&str> = text.split(' ').collect();
            black_box(&parts);
            parts.len() + parts[0].len()
        });
    }

    // bench_vec.lx
    {
        let _ = b.bench_batched(
            "vec/push 1k i64",
            || vec![0i64; 1000],
            |mut xs: Vec<i64>| {
                let mut i: i64 = 0;
                while i < 1000 {
                    xs.push(i);
                    i += 1;
                }
                black_box(&xs);
                xs[xs.len() - 1]
            },
        );
        let _ = b.bench_batched(
            "vec/sort 256 i64",
            || build_vec(256),
            |mut xs: Vec<i64>| {
                xs.sort();
                black_box(&xs);
                xs[0] + xs[xs.len() - 1]
            },
        );
        let _ = b.bench_batched(
            "vec/sort 1k i64",
            || build_vec(1000),
            |mut xs: Vec<i64>| {
                xs.sort();
                black_box(&xs);
                xs[0] + xs[xs.len() - 1]
            },
        );
    }
}

fn row_value(row: &Row) -> Value {
    let s = &row.stats;
    let mut map = serde_json::Map::new();
    map.insert("name".to_string(), Value::String(s.name.clone()));
    map.insert("samples".to_string(), json!(s.samples));
    map.insert("iters".to_string(), json!(s.iters));
    map.insert("mean_ns".to_string(), json!(s.mean_ns));
    map.insert("stddev_ns".to_string(), json!(s.stddev_ns));
    map.insert("min_ns".to_string(), json!(s.min_ns));
    map.insert("max_ns".to_string(), json!(s.max_ns));
    map.insert("median_ns".to_string(), json!(s.median_ns));
    map.insert("mad_ns".to_string(), json!(s.mad_ns));
    map.insert("q1_ns".to_string(), json!(s.q1_ns));
    map.insert("q3_ns".to_string(), json!(s.q3_ns));
    if let Some(tp) = row.throughput {
        let (kind, amount, unit) = match tp {
            Throughput::Bytes(n) => (1, n, "MiB/s"),
            Throughput::Elements(n) => (2, n, "ops/s"),
        };
        let value = if s.mean_ns <= 0.0 {
            0.0
        } else {
            let per_sec = (amount as f64) * 1_000_000_000.0 / s.mean_ns;
            if kind == 1 {
                per_sec / 1_048_576.0
            } else {
                per_sec
            }
        };
        map.insert("throughput_value".to_string(), json!(value));
        map.insert(
            "throughput_unit".to_string(),
            Value::String(unit.to_string()),
        );
    }
    Value::Object(map)
}

fn main() {
    let cfg = parse_args();
    let mut bench = Bench::new(cfg.samples, cfg.warmup_ms, cfg.sample_ms);
    run_benches(&mut bench);

    let values: Vec<Value> = bench.rows().iter().map(row_value).collect();
    let doc = match serde_json::to_string_pretty(&values) {
        Ok(s) => s + "\n",
        Err(e) => {
            eprintln!("error: 无法序列化 benchmark 结果：{e}");
            process::exit(1);
        }
    };
    match cfg.json {
        Some(path) => {
            if let Err(e) = std::fs::write(&path, doc) {
                eprintln!("error: 写入 `{path}` 失败：{e}");
                process::exit(1);
            }
        }
        None => print!("{doc}"),
    }
}
