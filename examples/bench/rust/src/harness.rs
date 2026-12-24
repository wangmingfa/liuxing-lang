//! 与 `core/bench.lx` 同口径的最小 Rust benchmark 运行时：
//! 时钟开销标定 → 自动校准（兼预热）→ 稳定热身 → 采样 → 统计。
//! 默认预算与 `lx bench` 一致：samples=10、warmup_ms=100、sample_ms=50。

use std::hint::black_box;
use std::sync::OnceLock;
use std::time::Instant;

#[derive(Clone)]
pub struct Stats {
    pub name: String,
    pub samples: usize,
    pub iters: usize,
    pub mean_ns: f64,
    pub stddev_ns: f64,
    pub min_ns: f64,
    pub max_ns: f64,
    pub median_ns: f64,
    pub mad_ns: f64,
    pub q1_ns: f64,
    pub q3_ns: f64,
}

#[derive(Clone, Copy)]
#[allow(dead_code)] // 与 core::bench::Throughput 对齐，本套件只用到 Bytes
pub enum Throughput {
    Bytes(i64),
    Elements(i64),
}

pub struct Row {
    pub stats: Stats,
    pub throughput: Option<Throughput>,
}

pub struct Bench {
    rows: Vec<Row>,
    samples: usize,
    warmup_ms: i64,
    sample_ms: i64,
    overhead_ns: f64,
}

pub fn monotonic_ns() -> i64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as i64
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 {
        return sorted[0];
    }
    let pos = p * ((n - 1) as f64);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        return sorted[lo];
    }
    let frac = pos - (lo as f64);
    sorted[lo] + (sorted[hi] - sorted[lo]) * frac
}

pub fn stats_from_samples(xs: &[f64]) -> Stats {
    let n = xs.len();
    if n == 0 {
        return Stats {
            name: String::new(),
            samples: 0,
            iters: 1,
            mean_ns: 0.0,
            stddev_ns: 0.0,
            min_ns: 0.0,
            max_ns: 0.0,
            median_ns: 0.0,
            mad_ns: 0.0,
            q1_ns: 0.0,
            q3_ns: 0.0,
        };
    }
    let mut sorted = xs.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mean = sorted.iter().sum::<f64>() / (n as f64);
    let mut sq = 0.0;
    for v in &sorted {
        let d = *v - mean;
        sq += d * d;
    }
    let stddev = if n > 1 {
        (sq / ((n - 1) as f64)).sqrt()
    } else {
        0.0
    };
    let median = percentile(&sorted, 0.5);
    let mut devs: Vec<f64> = sorted.iter().map(|v| (v - median).abs()).collect();
    devs.sort_by(|a, b| a.total_cmp(b));
    let mad = percentile(&devs, 0.5);
    Stats {
        name: String::new(),
        samples: n,
        iters: 1,
        mean_ns: mean,
        stddev_ns: stddev,
        min_ns: sorted[0],
        max_ns: sorted[n - 1],
        median_ns: median,
        mad_ns: mad,
        q1_ns: percentile(&sorted, 0.25),
        q3_ns: percentile(&sorted, 0.75),
    }
}

impl Bench {
    pub fn new(samples: usize, warmup_ms: i64, sample_ms: i64) -> Self {
        let mut overhead = Vec::with_capacity(21);
        for _ in 0..21 {
            let a = monotonic_ns();
            let b = monotonic_ns();
            overhead.push((b - a).max(0) as f64);
        }
        let overhead_ns = stats_from_samples(&overhead).median_ns;
        Bench {
            rows: Vec::new(),
            samples,
            warmup_ms,
            sample_ms,
            overhead_ns,
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    fn record(&mut self, stats: Stats, throughput: Option<Throughput>) {
        self.rows.push(Row { stats, throughput });
    }

    pub fn bench<R, F>(&mut self, name: &str, f: F) -> Stats
    where
        F: FnMut() -> R,
    {
        self.bench_tp(name, None, f)
    }

    pub fn bench_with_throughput<R, F>(&mut self, name: &str, tp: Throughput, f: F) -> Stats
    where
        F: FnMut() -> R,
    {
        self.bench_tp(name, Some(tp), f)
    }

    fn bench_tp<R, F>(&mut self, name: &str, tp: Option<Throughput>, mut f: F) -> Stats
    where
        F: FnMut() -> R,
    {
        let target_ns = self.sample_ms * 1_000_000;
        let mut iters: i64 = 1;
        while iters < 1_073_741_824 {
            let t0 = monotonic_ns();
            for _ in 0..iters {
                black_box(f());
            }
            let t1 = monotonic_ns();
            let dt = t1 - t0;
            if dt >= target_ns || dt >= 2_000_000_000 {
                break;
            }
            iters *= 2;
        }
        if self.warmup_ms > 0 {
            let deadline = monotonic_ns() + self.warmup_ms * 1_000_000;
            while monotonic_ns() < deadline {
                for _ in 0..iters {
                    black_box(f());
                }
            }
        }
        let mut xs = Vec::with_capacity(self.samples);
        for _ in 0..self.samples {
            let t0 = monotonic_ns();
            for _ in 0..iters {
                black_box(f());
            }
            let t1 = monotonic_ns();
            let dt = ((t1 - t0) as f64 - self.overhead_ns).max(0.0);
            xs.push(dt / (iters as f64));
        }
        let mut st = stats_from_samples(&xs);
        st.name = name.to_string();
        st.samples = self.samples;
        st.iters = iters as usize;
        self.record(st.clone(), tp);
        st
    }

    pub fn bench_batched<S, R, FS, FF>(&mut self, name: &str, setup: FS, f: FF) -> Stats
    where
        FS: FnMut() -> S,
        FF: FnMut(S) -> R,
    {
        self.bench_batched_tp(name, None, setup, f)
    }

    pub fn bench_batched_with_throughput<S, R, FS, FF>(
        &mut self,
        name: &str,
        tp: Throughput,
        setup: FS,
        f: FF,
    ) -> Stats
    where
        FS: FnMut() -> S,
        FF: FnMut(S) -> R,
    {
        self.bench_batched_tp(name, Some(tp), setup, f)
    }

    fn bench_batched_tp<S, R, FS, FF>(
        &mut self,
        name: &str,
        tp: Option<Throughput>,
        mut setup: FS,
        mut f: FF,
    ) -> Stats
    where
        FS: FnMut() -> S,
        FF: FnMut(S) -> R,
    {
        let target_ns = self.sample_ms * 1_000_000;
        let mut iters: i64 = 1;
        while iters < 1_073_741_824 {
            let wall0 = monotonic_ns();
            let mut total: f64 = 0.0;
            for _ in 0..iters {
                let s = setup();
                let t0 = monotonic_ns();
                black_box(f(s));
                let t1 = monotonic_ns();
                let dt = ((t1 - t0) as f64 - self.overhead_ns).max(0.0);
                total += dt;
            }
            let wall = monotonic_ns() - wall0;
            if total >= (target_ns as f64) || wall >= 2_000_000_000 {
                break;
            }
            iters *= 2;
        }
        if self.warmup_ms > 0 {
            let deadline = monotonic_ns() + self.warmup_ms * 1_000_000;
            while monotonic_ns() < deadline {
                for _ in 0..iters {
                    let s = setup();
                    black_box(f(s));
                }
            }
        }
        let mut xs = Vec::with_capacity(self.samples);
        for _ in 0..self.samples {
            let mut total: f64 = 0.0;
            for _ in 0..iters {
                let s = setup();
                let t0 = monotonic_ns();
                black_box(f(s));
                let t1 = monotonic_ns();
                let dt = ((t1 - t0) as f64 - self.overhead_ns).max(0.0);
                total += dt;
            }
            xs.push(total / (iters as f64));
        }
        let mut st = stats_from_samples(&xs);
        st.name = name.to_string();
        st.samples = self.samples;
        st.iters = iters as usize;
        self.record(st.clone(), tp);
        st
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_match_linear_percentiles() {
        let xs = [1.0, 2.0, 3.0, 4.0, 5.0];
        let st = stats_from_samples(&xs);
        assert_eq!(st.median_ns, 3.0);
        assert_eq!(st.q1_ns, 2.0);
        assert_eq!(st.q3_ns, 4.0);
        assert_eq!(st.min_ns, 1.0);
        assert_eq!(st.max_ns, 5.0);
        assert_eq!(st.mean_ns, 3.0);
    }
}
