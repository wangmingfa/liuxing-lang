//! Rust 版基准套件：与 `examples/bench/bench_*.lx` 的 24 个基准项一一对应，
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

fn fib_rec(n: i64) -> i64 {
    if n < 2 {
        return n;
    }
    fib_rec(n - 1) + fib_rec(n - 2)
}

fn build_bytes() -> Vec<u8> {
    let n = 1 << 20;
    let mut v = vec![0u8; n];
    let mut i: i64 = 0;
    while i < n as i64 {
        v[i as usize] = ((i * 31 + 17) % 251) as u8;
        i += 1;
    }
    v
}

fn checksum(data: &[u8]) -> i64 {
    let mut h: i64 = 5381;
    let mut i = 0usize;
    while i < data.len() {
        h = (h * 33 + data[i] as i64) & 0xFFFF_FFFF;
        i += 1;
    }
    h
}

fn insertion_sort(xs: &mut [i64]) {
    let n = xs.len();
    let mut i = 1usize;
    while i < n {
        let key = xs[i];
        let mut j = i;
        while j > 0 && xs[j - 1] > key {
            xs[j] = xs[j - 1];
            j -= 1;
        }
        xs[j] = key;
        i += 1;
    }
}

fn sift_down(xs: &mut [i64], start: usize, last: usize) {
    let mut root = start;
    while root * 2 + 1 <= last {
        let child = root * 2 + 1;
        let mut swap_idx = root;
        if xs[swap_idx] < xs[child] {
            swap_idx = child;
        }
        if child + 1 <= last && xs[swap_idx] < xs[child + 1] {
            swap_idx = child + 1;
        }
        if swap_idx == root {
            return;
        }
        xs.swap(root, swap_idx);
        root = swap_idx;
    }
}

fn heap_sort(xs: &mut [i64]) {
    let n = xs.len();
    let mut start = n / 2;
    while start > 0 {
        start -= 1;
        sift_down(xs, start, n - 1);
    }
    let mut last = n - 1;
    while last > 0 {
        xs.swap(0, last);
        sift_down(xs, 0, last - 1);
        last -= 1;
    }
}

fn merge_range(xs: &mut [i64], tmp: &mut [i64], lo: usize, hi: usize) {
    let len = hi - lo;
    if len <= 1 {
        return;
    }
    let mid = lo + len / 2;
    merge_range(xs, tmp, lo, mid);
    merge_range(xs, tmp, mid, hi);
    let mut i = lo;
    let mut j = mid;
    let mut k = lo;
    while i < mid && j < hi {
        if xs[i] <= xs[j] {
            tmp[k] = xs[i];
            i += 1;
        } else {
            tmp[k] = xs[j];
            j += 1;
        }
        k += 1;
    }
    while i < mid {
        tmp[k] = xs[i];
        i += 1;
        k += 1;
    }
    while j < hi {
        tmp[k] = xs[j];
        j += 1;
        k += 1;
    }
    let mut p = lo;
    while p < hi {
        xs[p] = tmp[p];
        p += 1;
    }
}

fn quick_range(xs: &mut [i64], lo: usize, hi: usize) {
    if lo >= hi {
        return;
    }
    let pivot = xs[hi];
    let mut i = lo as isize - 1;
    let mut j = lo;
    while j < hi {
        if xs[j] <= pivot {
            i += 1;
            xs.swap(i as usize, j);
        }
        j += 1;
    }
    let p = (i + 1) as usize;
    xs.swap(p, hi);
    if p > lo {
        quick_range(xs, lo, p - 1);
    }
    if p < hi {
        quick_range(xs, p + 1, hi);
    }
}

fn shell_sort(xs: &mut [i64]) {
    let n = xs.len();
    let mut gap = n / 2;
    while gap > 0 {
        let mut i = gap;
        while i < n {
            let key = xs[i];
            let mut j = i;
            while j >= gap && xs[j - gap] > key {
                xs[j] = xs[j - gap];
                j -= gap;
            }
            xs[j] = key;
            i += 1;
        }
        gap /= 2;
    }
}

fn radix_sort(xs: &mut [i64], tmp: &mut [i64], counts: &mut [i64]) {
    let n = xs.len();
    let mut shift = 0u32;
    while shift < 32 {
        let mut i = 0usize;
        while i < 256 {
            counts[i] = 0;
            i += 1;
        }
        i = 0;
        while i < n {
            let d = ((xs[i] >> shift) & 255) as usize;
            counts[d] += 1;
            i += 1;
        }
        i = 1;
        while i < 256 {
            counts[i] += counts[i - 1];
            i += 1;
        }
        let mut j = n;
        while j > 0 {
            j -= 1;
            let d = ((xs[j] >> shift) & 255) as usize;
            counts[d] -= 1;
            let pos = counts[d] as usize;
            tmp[pos] = xs[j];
        }
        i = 0;
        while i < n {
            xs[i] = tmp[i];
            i += 1;
        }
        shift += 8;
    }
}

fn sieve_count(n: i64) -> i64 {
    let mut flags = vec![1u8; n as usize + 1];
    flags[0] = 0;
    flags[1] = 0;
    let mut p = 2i64;
    while p * p <= n {
        if flags[p as usize] != 0 {
            let mut j = p * p;
            while j <= n {
                flags[j as usize] = 0;
                j += p;
            }
        }
        p += 1;
    }
    let mut count = 0i64;
    let mut i = 0i64;
    while i <= n {
        if flags[i as usize] != 0 {
            count += 1;
        }
        i += 1;
    }
    count
}

fn build_matrices() -> Vec<f64> {
    let mut v = vec![0.0f64; 8192];
    let mut i = 0i64;
    while i < 4096 {
        v[i as usize] = (((i * 37 + 11) % 17) as f64) * 0.25;
        v[4096 + i as usize] = (((i * 53 + 7) % 13) as f64) * 0.25;
        i += 1;
    }
    v
}

fn matrix_mul(mats: &[f64]) -> i64 {
    let n = 64usize;
    let mut c = vec![0.0f64; 4096];
    let mut i = 0usize;
    while i < n {
        let mut j = 0usize;
        while j < n {
            let mut sum = 0.0f64;
            let mut k = 0usize;
            while k < n {
                sum += mats[i * n + k] * mats[4096 + k * n + j];
                k += 1;
            }
            c[i * n + j] = sum;
            j += 1;
        }
        i += 1;
    }
    black_box(&c);
    (c[0] + c[4095]) as i64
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
    // bench_fib.lx
    {
        let _ = b.bench("fib/recursive 30", || fib_rec(black_box(30i64)));
        let _ = b.bench("fib/iter 1M", || {
            let n = black_box(1_000_000i64);
            let mut a: i64 = 0;
            let mut cur: i64 = 1;
            let mut i: i64 = 0;
            while i < n {
                let t = (a + cur) % 1_000_000_007;
                a = cur;
                cur = t;
                i += 1;
            }
            a
        });
    }

    // bench_sort.lx 手写排序
    {
        let _ = b.bench_batched(
            "sort/insertion 256 i64",
            || build_vec(256),
            |mut xs: Vec<i64>| {
                insertion_sort(&mut xs);
                black_box(&xs);
                xs[0] + xs[xs.len() - 1]
            },
        );
        let _ = b.bench_batched(
            "sort/heap 1k i64",
            || build_vec(1000),
            |mut xs: Vec<i64>| {
                heap_sort(&mut xs);
                black_box(&xs);
                xs[0] + xs[xs.len() - 1]
            },
        );
        let _ = b.bench_batched(
            "sort/merge 1k i64",
            || build_vec(1000),
            |mut xs: Vec<i64>| {
                let n = xs.len();
                let mut tmp = vec![0i64; n];
                merge_range(&mut xs, &mut tmp, 0, n);
                black_box(&xs);
                black_box(&tmp);
                xs[0] + xs[xs.len() - 1]
            },
        );
    }

    // bench_bytes.lx
    {
        let _ = b.bench_batched("bytes/checksum 1MB", build_bytes, |data: Vec<u8>| {
            let h = checksum(&data);
            black_box(&data);
            h
        });
    }

    // bench_sort.lx 第二批手写排序
    {
        let _ = b.bench_batched(
            "sort/quick 1k i64",
            || build_vec(1000),
            |mut xs: Vec<i64>| {
                let n = xs.len();
                quick_range(&mut xs, 0, n - 1);
                black_box(&xs);
                xs[0] + xs[n - 1]
            },
        );
        let _ = b.bench_batched(
            "sort/shell 1k i64",
            || build_vec(1000),
            |mut xs: Vec<i64>| {
                shell_sort(&mut xs);
                black_box(&xs);
                xs[0] + xs[xs.len() - 1]
            },
        );
        let _ = b.bench_batched(
            "sort/radix 1k i64",
            || build_vec(1000),
            |mut xs: Vec<i64>| {
                let n = xs.len();
                let mut tmp = vec![0i64; n];
                let mut counts = vec![0i64; 256];
                radix_sort(&mut xs, &mut tmp, &mut counts);
                black_box(&xs);
                black_box(&tmp);
                black_box(&counts);
                xs[0] + xs[n - 1]
            },
        );
    }

    // bench_primes.lx
    {
        let _ = b.bench("primes/sieve 100k", || {
            let n = black_box(100_000i64);
            sieve_count(n)
        });
    }

    // bench_matrix.lx
    {
        let _ = b.bench_batched("matrix/mul 64 f64", build_matrices, |mats: Vec<f64>| {
            let r = matrix_mul(&mats);
            black_box(&mats);
            r
        });
    }

    // bench_str.lx join
    {
        let _ = b.bench_batched(
            "str/join 1k",
            || {
                let mut v: Vec<String> = Vec::new();
                let mut i = 0i64;
                while i < 1000 {
                    v.push(format!("item-{}", (i * 7919) % 1000));
                    i += 1;
                }
                v
            },
            |xs: Vec<String>| {
                let s = xs.join(",");
                black_box(&s);
                s.len() as i64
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
