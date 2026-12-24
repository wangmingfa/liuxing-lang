// MoonBit 版基准套件：与 examples/bench/bench_*.lx 的 24 个基准项一一对应，
// 使用同一套校准/热身/采样/统计协议；由根目录 bench-compare.sh 调用，
// 结果 JSON 写到标准输出（因此不需要 --json 选项）。
//
// 选项：--samples N、--warmup-ms N、--sample-ms N、--help。

///|
let sink_i64 : @ref.Ref[Int64] = @ref.Ref(0L)

///|
let sink_json : @ref.Ref[@json.Json] = @ref.Ref(@json.Json::null())

///|
let sink_str : @ref.Ref[String] = @ref.Ref("")

///|
let sink_i64_array : @ref.Ref[Array[Int64]] = @ref.Ref([])

///|
let sink_string_array : @ref.Ref[Array[String]] = @ref.Ref([])

///|
let sink_string_view_array : @ref.Ref[Array[StringView]] = @ref.Ref([])

///|
let sink_double_array : @ref.Ref[Array[Double]] = @ref.Ref([])

///|
let sink_map_i64 : @ref.Ref[@hashmap.HashMap[Int64, Int64]] = @ref.Ref(
  @hashmap.HashMap([]),
)

///|
fn keep_i64(v : Int64) -> Unit {
  sink_i64.val = v
}

///|
fn opaque_i64(v : Int64) -> Int64 {
  sink_i64.val = v
  sink_i64.val
}

///|
fn keep_i64_array(v : Array[Int64]) -> Unit {
  sink_i64_array.val = v
}

///|
fn keep_string_array(v : Array[String]) -> Unit {
  sink_string_array.val = v
}

///|
fn keep_string_view_array(v : Array[StringView]) -> Unit {
  sink_string_view_array.val = v
}

///|
fn keep_double_array(v : Array[Double]) -> Unit {
  sink_double_array.val = v
}

///|
fn keep_map_i64(v : @hashmap.HashMap[Int64, Int64]) -> Unit {
  sink_map_i64.val = v
}

///|
fn keep_json(v : @json.Json) -> Unit {
  sink_json.val = v
}

///|
fn keep_str(v : String) -> Unit {
  sink_str.val = v
}

///|
struct Summary {
  name : String
  samples : Int32
  mut iters : Int64
  mean_ns : Double
  stddev_ns : Double
  min_ns : Double
  max_ns : Double
  median_ns : Double
  mad_ns : Double
  q1_ns : Double
  q3_ns : Double
  tp_value : Double?
  tp_unit : String?
}

///|
struct Throughput {
  is_bytes : Bool
  amount : Int64
}

///|
struct Bench {
  rows : Array[Summary]
  samples : Int32
  warmup_ms : Int64
  sample_ms : Int64
  overhead_ns : Double
}

///|
fn percentile(sorted : Array[Double], p : Double) -> Double {
  let n = sorted.length()
  if n == 0 {
    0.0
  } else if n == 1 {
    sorted[0]
  } else {
    let pos = p * (n - 1).to_double()
    let lo = pos.to_int()
    let hi = if pos > lo.to_double() { lo + 1 } else { lo }
    if lo == hi {
      sorted[lo]
    } else {
      let frac = pos - lo.to_double()
      sorted[lo] + (sorted[hi] - sorted[lo]) * frac
    }
  }
}

///|
fn stats_from_samples(xs : Array[Double]) -> Summary {
  let n = xs.length()
  let sorted = xs.copy()
  sorted.sort()
  let mut sum = 0.0
  for i in 0..<n {
    sum = sum + sorted[i]
  }
  let mean = if n > 0 { sum / n.to_double() } else { 0.0 }
  let mut sq = 0.0
  if n > 1 {
    for i in 0..<n {
      let d = sorted[i] - mean
      sq = sq + d * d
    }
  }
  let stddev = if n > 1 { (sq / (n - 1).to_double()).sqrt() } else { 0.0 }
  let median = percentile(sorted, 0.5)
  let devs : Array[Double] = Array::make(n, 0.0)
  for i in 0..<n {
    devs[i] = (sorted[i] - median).abs()
  }
  devs.sort()
  let mad = percentile(devs, 0.5)
  let min_v = if n > 0 { sorted[0] } else { 0.0 }
  let max_v = if n > 0 { sorted[n - 1] } else { 0.0 }
  {
    name: "",
    samples: n,
    iters: 1L,
    mean_ns: mean,
    stddev_ns: stddev,
    min_ns: min_v,
    max_ns: max_v,
    median_ns: median,
    mad_ns: mad,
    q1_ns: percentile(sorted, 0.25),
    q3_ns: percentile(sorted, 0.75),
    tp_value: None,
    tp_unit: None,
  }
}

///|
fn bench_new(samples : Int32, warmup_ms : Int64, sample_ms : Int64) -> Bench {
  let overhead : Array[Double] = []
  for _ in 0..<21 {
    let t0 = @bench.monotonic_clock_start()
    let dt = @bench.monotonic_clock_end(t0) * 1000.0
    overhead.push(if dt < 0.0 { 0.0 } else { dt })
  }
  let overhead_ns = stats_from_samples(overhead).median_ns
  { rows: [], samples, warmup_ms, sample_ms, overhead_ns, }
}

///|
fn bench_record(
  b : Bench,
  name : String,
  st : Summary,
  tp : Throughput?,
) -> Unit {
  let tp_value = match tp {
    Some(t) =>
      if st.mean_ns > 0.0 {
        let amount = t.amount.to_double()
        let raw = amount * 1000000000.0 / st.mean_ns
        Some(if t.is_bytes { raw / 1048576.0 } else { raw })
      } else {
        Some(0.0)
      }
    None => None
  }
  let tp_unit = match tp {
    Some(t) => Some(if t.is_bytes { "MiB/s" } else { "ops/s" })
    None => None
  }
  b.rows.push({
    name,
    samples: b.samples,
    iters: st.iters,
    mean_ns: st.mean_ns,
    stddev_ns: st.stddev_ns,
    min_ns: st.min_ns,
    max_ns: st.max_ns,
    median_ns: st.median_ns,
    mad_ns: st.mad_ns,
    q1_ns: st.q1_ns,
    q3_ns: st.q3_ns,
    tp_value,
    tp_unit,
  })
}

///|
fn[S] bench_tp_opt(
  b : Bench,
  name : String,
  tp : Throughput?,
  f : () -> S,
  keep : (S) -> Unit,
) -> Unit {
  let target_ns = b.sample_ms.to_double() * 1000000.0
  let mut iters = 1L
  while iters < 1073741824L {
    let t0 = @bench.monotonic_clock_start()
    let mut k = 0L
    while k < iters {
      keep(f())
      k = k + 1L
    }
    let dt_ns = @bench.monotonic_clock_end(t0) * 1000.0
    if dt_ns >= target_ns || dt_ns >= 2000000000.0 {
      break
    }
    iters = iters * 2L
  }
  if b.warmup_ms > 0L {
    let w0 = @bench.monotonic_clock_start()
    let deadline_ns = b.warmup_ms.to_double() * 1000000.0
    while @bench.monotonic_clock_end(w0) * 1000.0 < deadline_ns {
      let mut k = 0L
      while k < iters {
        keep(f())
        k = k + 1L
      }
    }
  }
  let xs : Array[Double] = []
  for _ in 0..<b.samples {
    let t0 = @bench.monotonic_clock_start()
    let mut k = 0L
    while k < iters {
      keep(f())
      k = k + 1L
    }
    let dt_ns = @bench.monotonic_clock_end(t0) * 1000.0
    let dt = dt_ns - b.overhead_ns
    xs.push(if dt < 0.0 { 0.0 } else { dt / iters.to_double() })
  }
  let st = stats_from_samples(xs)
  st.iters = iters
  bench_record(b, name, st, tp)
}

///|
fn[S] bench(b : Bench, name : String, f : () -> S, keep : (S) -> Unit) -> Unit {
  bench_tp_opt(b, name, None, f, keep)
}

///|
fn[S] bench_with_tp(
  b : Bench,
  name : String,
  tp : Throughput,
  f : () -> S,
  keep : (S) -> Unit,
) -> Unit {
  bench_tp_opt(b, name, Some(tp), f, keep)
}

///|
fn[S, R] bench_batched_tp(
  b : Bench,
  name : String,
  tp : Throughput?,
  setup : () -> S,
  f : (S) -> R,
  keep : (R) -> Unit,
) -> Unit {
  let target_ns = b.sample_ms.to_double() * 1000000.0
  let mut iters = 1L
  while iters < 1073741824L {
    let w0 = @bench.monotonic_clock_start()
    let mut total = 0.0
    let mut k = 0L
    while k < iters {
      let s = setup()
      let t0 = @bench.monotonic_clock_start()
      keep(f(s))
      let dt_ns = @bench.monotonic_clock_end(t0) * 1000.0
      let dt = dt_ns - b.overhead_ns
      if dt > 0.0 {
        total = total + dt
      }
      k = k + 1L
    }
    let wall_ns = @bench.monotonic_clock_end(w0) * 1000.0
    if total >= target_ns || wall_ns >= 2000000000.0 {
      break
    }
    iters = iters * 2L
  }
  if b.warmup_ms > 0L {
    let w0 = @bench.monotonic_clock_start()
    let deadline_ns = b.warmup_ms.to_double() * 1000000.0
    while @bench.monotonic_clock_end(w0) * 1000.0 < deadline_ns {
      let mut k = 0L
      while k < iters {
        let s = setup()
        keep(f(s))
        k = k + 1L
      }
    }
  }
  let xs : Array[Double] = []
  for _ in 0..<b.samples {
    let mut total = 0.0
    let mut k = 0L
    while k < iters {
      let s = setup()
      let t0 = @bench.monotonic_clock_start()
      keep(f(s))
      let dt_ns = @bench.monotonic_clock_end(t0) * 1000.0
      let dt = dt_ns - b.overhead_ns
      if dt > 0.0 {
        total = total + dt
      }
      k = k + 1L
    }
    xs.push(total / iters.to_double())
  }
  let st = stats_from_samples(xs)
  st.iters = iters
  bench_record(b, name, st, tp)
}

///|
fn[S, R] bench_batched(
  b : Bench,
  name : String,
  setup : () -> S,
  f : (S) -> R,
  keep : (R) -> Unit,
) -> Unit {
  bench_batched_tp(b, name, None, setup, f, keep)
}

///|
fn[S, R] bench_batched_with_tp(
  b : Bench,
  name : String,
  tp : Throughput,
  setup : () -> S,
  f : (S) -> R,
  keep : (R) -> Unit,
) -> Unit {
  bench_batched_tp(b, name, Some(tp), setup, f, keep)
}

// ---------------------------------------------------------------------------
// 基准负载（与 examples/bench/bench_*.lx 对齐）
// ---------------------------------------------------------------------------

///|
fn build_vec(n : Int32) -> Array[Int64] {
  let v : Array[Int64] = []
  let mut i = 0
  while i < n {
    v.push((i.to_int64() * 1103515245L + 12345L) % 2147483647L)
    i = i + 1
  }
  v
}

///|
fn build_near_sorted(n : Int32) -> Array[Int64] {
  let v : Array[Int64] = []
  let mut i = 0
  while i < n {
    v.push((i / 8 * 8 + (7 - i % 8)).to_int64())
    i = i + 1
  }
  v
}

///|
fn build_map(n : Int32) -> @hashmap.HashMap[Int64, Int64] {
  let m : @hashmap.HashMap[Int64, Int64] = @hashmap.HashMap([])
  let mut i = 0
  while i < n {
    m.set(i.to_int64(), i.to_int64() * 2L)
    i = i + 1
  }
  m
}

///|
fn build_json_doc(n : Int32) -> String {
  let sb = StringBuilder()
  sb.write_string("[")
  let mut i = 0
  while i < n {
    if i > 0 {
      sb.write_string(",")
    }
    sb.write_string("{\"id\":")
    sb.write_string(i.to_string())
    sb.write_string(
      ",\"name\":\"item\",\"tags\":[\"a\",\"b\"],\"score\":0.5,\"ok\":true}",
    )
    i = i + 1
  }
  sb.write_string("]")
  sb.to_string()
}

///|
fn fib_rec(n : Int64) -> Int64 {
  if n < 2L {
    return n
  }
  fib_rec(n - 1L) + fib_rec(n - 2L)
}

///|
fn build_bytes() -> Array[Byte] {
  let n = 1048576
  Array::makei(n, i => ((i * 31 + 17) % 251).to_byte())
}

///|
fn checksum(data : Array[Byte]) -> Int64 {
  let n = data.length()
  let mut h = 5381L
  let mut i = 0
  while i < n {
    h = (h * 33L + data[i].to_int64()) & 4294967295L
    i = i + 1
  }
  h
}

///|
fn insertion_sort(xs : Array[Int64]) -> Unit {
  let n = xs.length()
  let mut i = 1
  while i < n {
    let key = xs[i]
    let mut j = i
    while j > 0 {
      if xs[j - 1] <= key {
        break
      }
      xs[j] = xs[j - 1]
      j = j - 1
    }
    xs[j] = key
    i = i + 1
  }
}

///|
fn sift_down(xs : Array[Int64], start : Int32, last : Int32) -> Unit {
  let mut root = start
  while root * 2 + 1 <= last {
    let child = root * 2 + 1
    let mut swap_idx = root
    if xs[swap_idx] < xs[child] {
      swap_idx = child
    }
    if child + 1 <= last {
      if xs[swap_idx] < xs[child + 1] {
        swap_idx = child + 1
      }
    }
    if swap_idx == root {
      return
    }
    let tmp = xs[root]
    xs[root] = xs[swap_idx]
    xs[swap_idx] = tmp
    root = swap_idx
  }
}

///|
fn heap_sort(xs : Array[Int64]) -> Unit {
  let n = xs.length()
  let mut start = n / 2 - 1
  while start >= 0 {
    sift_down(xs, start, n - 1)
    start = start - 1
  }
  let mut last = n - 1
  while last > 0 {
    let tmp = xs[0]
    xs[0] = xs[last]
    xs[last] = tmp
    sift_down(xs, 0, last - 1)
    last = last - 1
  }
}

///|
fn merge_range(
  xs : Array[Int64],
  tmp : Array[Int64],
  lo : Int32,
  hi : Int32,
) -> Unit {
  let len = hi - lo
  if len <= 1 {
    return
  }
  let mid = lo + len / 2
  merge_range(xs, tmp, lo, mid)
  merge_range(xs, tmp, mid, hi)
  let mut i = lo
  let mut j = mid
  let mut k = lo
  while i < mid && j < hi {
    if xs[i] <= xs[j] {
      tmp[k] = xs[i]
      i = i + 1
    } else {
      tmp[k] = xs[j]
      j = j + 1
    }
    k = k + 1
  }
  while i < mid {
    tmp[k] = xs[i]
    i = i + 1
    k = k + 1
  }
  while j < hi {
    tmp[k] = xs[j]
    j = j + 1
    k = k + 1
  }
  let mut p = lo
  while p < hi {
    xs[p] = tmp[p]
    p = p + 1
  }
}

///|
fn quick_range(xs : Array[Int64], lo : Int32, hi : Int32) -> Unit {
  if lo >= hi {
    return
  }
  let pivot = xs[hi]
  let mut i = lo - 1
  let mut j = lo
  while j < hi {
    if xs[j] <= pivot {
      i = i + 1
      let tmp = xs[i]
      xs[i] = xs[j]
      xs[j] = tmp
    }
    j = j + 1
  }
  let p = i + 1
  let tmp = xs[p]
  xs[p] = xs[hi]
  xs[hi] = tmp
  if p > lo {
    quick_range(xs, lo, p - 1)
  }
  if p < hi {
    quick_range(xs, p + 1, hi)
  }
}

///|
fn shell_sort(xs : Array[Int64]) -> Unit {
  let n = xs.length()
  let mut gap = n / 2
  while gap > 0 {
    let mut i = gap
    while i < n {
      let key = xs[i]
      let mut j = i
      while j >= gap {
        if xs[j - gap] <= key {
          break
        }
        xs[j] = xs[j - gap]
        j = j - gap
      }
      xs[j] = key
      i = i + 1
    }
    gap = gap / 2
  }
}

///|
fn radix_sort(
  xs : Array[Int64],
  tmp : Array[Int64],
  counts : Array[Int64],
) -> Unit {
  let n = xs.length()
  let mut shift = 0
  while shift < 32 {
    let mut i = 0
    while i < 256 {
      counts[i] = 0L
      i = i + 1
    }
    i = 0
    while i < n {
      let d = ((xs[i] >> shift) & 255L).to_int()
      counts[d] = counts[d] + 1L
      i = i + 1
    }
    i = 1
    while i < 256 {
      counts[i] = counts[i] + counts[i - 1]
      i = i + 1
    }
    let mut j = n - 1
    while j >= 0 {
      let d = ((xs[j] >> shift) & 255L).to_int()
      counts[d] = counts[d] - 1L
      let pos = counts[d].to_int()
      tmp[pos] = xs[j]
      j = j - 1
    }
    i = 0
    while i < n {
      xs[i] = tmp[i]
      i = i + 1
    }
    shift = shift + 8
  }
}

///|
fn sieve_count(n : Int64) -> Int64 {
  let size = n.to_int() + 1
  let flags : Array[Byte] = Array::make(size, b'\x01')
  flags[0] = b'\x00'
  flags[1] = b'\x00'
  let mut p = 2L
  while p * p <= n {
    if flags[p.to_int()] != b'\x00' {
      let mut j = p * p
      while j <= n {
        flags[j.to_int()] = b'\x00'
        j = j + p
      }
    }
    p = p + 1L
  }
  let mut count = 0L
  let mut i = 0L
  while i <= n {
    if flags[i.to_int()] != b'\x00' {
      count = count + 1L
    }
    i = i + 1L
  }
  count
}

///|
fn build_matrices() -> Array[Double] {
  let v : Array[Double] = Array::make(8192, 0.0)
  let mut i = 0
  while i < 4096 {
    v[i] = ((i * 37 + 11) % 17).to_double() * 0.25
    v[4096 + i] = ((i * 53 + 7) % 13).to_double() * 0.25
    i = i + 1
  }
  v
}

///|
fn matrix_mul(mats : Array[Double]) -> Int64 {
  let n = 64
  let c : Array[Double] = Array::make(4096, 0.0)
  let mut i = 0
  while i < n {
    let mut j = 0
    while j < n {
      let mut sum = 0.0
      let mut k = 0
      while k < n {
        sum = sum + mats[i * n + k] * mats[4096 + k * n + j]
        k = k + 1
      }
      c[i * n + j] = sum
      j = j + 1
    }
    i = i + 1
  }
  keep_double_array(c)
  (c[0] + c[4095]).to_int64()
}

///|
fn run_benches(b : Bench) -> Unit {
  // bench_json.lx
  let doc = build_json_doc(64)
  let doc_bytes = doc.length().to_int64()
  let tp_doc : Throughput = { is_bytes: true, amount: doc_bytes, }
  bench_batched_with_tp(
    b,
    "json/parse 64 objects",
    tp_doc,
    () => build_json_doc(64),
    s => {
      let parsed : @json.Json = @json.parse(s) catch { _ => panic() }
      parsed
    },
    keep_json,
  )
  let parsed_doc : @json.Json = @json.parse(doc) catch { _ => panic() }
  bench_with_tp(
    b,
    "json/stringify 64 objects",
    tp_doc,
    () => parsed_doc.stringify(),
    keep_str,
  )

  // bench_map.lx
  bench(
    b,
    "map/insert 1k",
    () => {
      let m : @hashmap.HashMap[Int64, Int64] = @hashmap.HashMap([])
      let mut i = 0
      while i < 1000 {
        m.set(i.to_int64(), i.to_int64() * 2L)
        i = i + 1
      }
      let r = m.length().to_int64() + m.get_or_default(999L, 0L)
      keep_map_i64(m)
      r
    },
    keep_i64,
  )
  let base = build_map(1000)
  bench(
    b,
    "map/lookup 1k",
    () => {
      let mut sum = 0L
      let mut i = 0
      while i < 1000 {
        sum = sum + base.get_or_default(i.to_int64(), 0L)
        i = i + 1
      }
      sum
    },
    keep_i64,
  )

  // bench_sort.lx
  bench_batched(
    b,
    "sort/256 i64",
    () => build_near_sorted(256),
    xs => {
      xs.sort()
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "sort/1k i64",
    () => build_near_sorted(1000),
    xs => {
      xs.sort()
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "sort/256 str",
    () => {
      let v : Array[String] = []
      let mut i = 0
      while i < 256 {
        v.push("item-" + (i * 7919 % 1000).to_string())
        i = i + 1
      }
      v
    },
    xs => {
      xs.sort()
      let r = xs[0].length().to_int64()
      keep_string_array(xs)
      r
    },
    keep_i64,
  )

  // bench_str.lx
  let text = "lx benchmark ".repeat(256)
  let tp_str : Throughput = {
    is_bytes: true,
    amount: text.length().to_int64(),
  }
  bench_with_tp(
    b,
    "str/replace 3KB",
    tp_str,
    () => text.replace_all(old="benchmark", new="lang"),
    keep_str,
  )
  bench(
    b,
    "str/split 256",
    () => {
      let parts = text.split(" ").collect()
      let r = parts.length().to_int64() + parts[0].length().to_int64()
      keep_string_view_array(parts)
      r
    },
    keep_i64,
  )

  // bench_vec.lx
  bench_batched(
    b,
    "vec/push 1k i64",
    () => Array::make(1000, 0L),
    xs => {
      let mut i = 0L
      while i < 1000L {
        xs.push(i)
        i = i + 1L
      }
      let r = xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "vec/sort 256 i64",
    () => build_vec(256),
    xs => {
      xs.sort()
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "vec/sort 1k i64",
    () => build_vec(1000),
    xs => {
      xs.sort()
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )

  // bench_fib.lx
  bench(b, "fib/recursive 30", () => fib_rec(opaque_i64(30L)), keep_i64)
  bench(
    b,
    "fib/iter 1M",
    () => {
      let n = opaque_i64(1000000L)
      let mut a = 0L
      let mut cur = 1L
      let mut i = 0L
      while i < n {
        let t = (a + cur) % 1000000007L
        a = cur
        cur = t
        i = i + 1L
      }
      a
    },
    keep_i64,
  )

  // bench_sort.lx 手写排序
  bench_batched(
    b,
    "sort/insertion 256 i64",
    () => build_vec(256),
    xs => {
      insertion_sort(xs)
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "sort/heap 1k i64",
    () => build_vec(1000),
    xs => {
      heap_sort(xs)
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "sort/merge 1k i64",
    () => build_vec(1000),
    xs => {
      let tmp = Array::make(xs.length(), 0L)
      merge_range(xs, tmp, 0, xs.length())
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      keep_i64_array(tmp)
      r
    },
    keep_i64,
  )

  // bench_bytes.lx
  bench_batched(
    b,
    "bytes/checksum 1MB",
    () => build_bytes(),
    data => {
      let h = checksum(data)
      h
    },
    keep_i64,
  )

  // bench_sort.lx 第二批手写排序
  bench_batched(
    b,
    "sort/quick 1k i64",
    () => build_vec(1000),
    xs => {
      quick_range(xs, 0, xs.length() - 1)
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "sort/shell 1k i64",
    () => build_vec(1000),
    xs => {
      shell_sort(xs)
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      r
    },
    keep_i64,
  )
  bench_batched(
    b,
    "sort/radix 1k i64",
    () => build_vec(1000),
    xs => {
      let tmp = Array::make(xs.length(), 0L)
      let counts = Array::make(256, 0L)
      radix_sort(xs, tmp, counts)
      let r = xs[0] + xs[xs.length() - 1]
      keep_i64_array(xs)
      keep_i64_array(tmp)
      keep_i64_array(counts)
      r
    },
    keep_i64,
  )

  // bench_primes.lx
  bench(
    b,
    "primes/sieve 100k",
    () => {
      let n = opaque_i64(100000L)
      sieve_count(n)
    },
    keep_i64,
  )

  // bench_matrix.lx
  bench_batched(
    b,
    "matrix/mul 64 f64",
    () => build_matrices(),
    mats => {
      let r = matrix_mul(mats)
      keep_double_array(mats)
      r
    },
    keep_i64,
  )

  // bench_str.lx join
  bench_batched(
    b,
    "str/join 1k",
    () => {
      let v : Array[String] = []
      let mut i = 0
      while i < 1000 {
        v.push("item-" + (i * 7919 % 1000).to_string())
        i = i + 1
      }
      v
    },
    xs => {
      let s = xs.join(",")
      keep_str(s)
      s.length().to_int64()
    },
    keep_i64,
  )
}

///|
fn write_row(sb : StringBuilder, s : Summary) -> Unit {
  sb.write_string("  {\"name\":\"")
  sb.write_string(s.name)
  sb.write_string("\",\"samples\":")
  sb.write_string(s.samples.to_string())
  sb.write_string(",\"iters\":")
  sb.write_string(s.iters.to_string())
  sb.write_string(",\"mean_ns\":")
  sb.write_string(s.mean_ns.to_string())
  sb.write_string(",\"stddev_ns\":")
  sb.write_string(s.stddev_ns.to_string())
  sb.write_string(",\"min_ns\":")
  sb.write_string(s.min_ns.to_string())
  sb.write_string(",\"max_ns\":")
  sb.write_string(s.max_ns.to_string())
  sb.write_string(",\"median_ns\":")
  sb.write_string(s.median_ns.to_string())
  sb.write_string(",\"mad_ns\":")
  sb.write_string(s.mad_ns.to_string())
  sb.write_string(",\"q1_ns\":")
  sb.write_string(s.q1_ns.to_string())
  sb.write_string(",\"q3_ns\":")
  sb.write_string(s.q3_ns.to_string())
  match s.tp_value {
    Some(v) => {
      sb.write_string(",\"throughput_value\":")
      sb.write_string(v.to_string())
    }
    None => ()
  }
  match s.tp_unit {
    Some(u) => {
      sb.write_string(",\"throughput_unit\":\"")
      sb.write_string(u)
      sb.write_string("\"")
    }
    None => ()
  }
  sb.write_string("}")
}

///|
fn usage() -> Unit {
  println(
    "用法: lx-bench-moonbit [--samples N] [--warmup-ms N] [--sample-ms N]\n\n默认预算与 lx bench 一致：samples=10、warmup-ms=100、sample-ms=50。",
  )
  println(
    "结果 JSON 写到标准输出；需要保存文件时重定向 stdout。",
  )
}

///|
fn parse_pos(s : String, name : String) -> Int64 {
  let v = @string.parse_int(s) catch { _ => panic() }
  let n = v.to_int64()
  if n < 1L {
    println("error: `" + name + "` 需要一个正整数")
    panic()
  }
  n
}

///|
fn parse_nonneg(s : String, name : String) -> Int64 {
  let v = @string.parse_int(s) catch { _ => panic() }
  let n = v.to_int64()
  if n < 0L {
    println("error: `" + name + "` 需要一个非负整数")
    panic()
  }
  n
}

///|
fn main {
  let args = @env.args()
  let mut samples = 10
  let mut warmup_ms = 100L
  let mut sample_ms = 50L
  let mut i = 1
  while i < args.length() {
    let arg = args[i]
    if arg == "-h" || arg == "--help" {
      usage()
      return
    } else if arg == "--samples" {
      i = i + 1
      if i >= args.length() {
        println("error: `--samples` 需要一个参数")
        panic()
      }
      samples = parse_pos(args[i], "--samples").to_int()
    } else if arg == "--warmup-ms" {
      i = i + 1
      if i >= args.length() {
        println("error: `--warmup-ms` 需要一个参数")
        panic()
      }
      warmup_ms = parse_nonneg(args[i], "--warmup-ms")
    } else if arg == "--sample-ms" {
      i = i + 1
      if i >= args.length() {
        println("error: `--sample-ms` 需要一个参数")
        panic()
      }
      sample_ms = parse_nonneg(args[i], "--sample-ms")
    } else if arg == "--json" {
      i = i + 1
      if i >= args.length() {
        println("error: `--json` 需要一个参数")
        panic()
      }
      // MoonBit 运行时没有标准库文件 API；由调用方重定向 stdout。
      println(
        "error: MoonBit benchmark 不接受 --json，请重定向 stdout 获取 JSON",
      )
      panic()
    } else {
      println("error: 未知选项 `" + arg + "`")
      panic()
    }
    i = i + 1
  }
  let b = bench_new(samples, warmup_ms, sample_ms)
  run_benches(b)
  let sb = StringBuilder()
  sb.write_string("[\n")
  let mut first = true
  for row in b.rows {
    if first {
      first = false
    } else {
      sb.write_string(",\n")
    }
    write_row(sb, row)
  }
  sb.write_string("\n]")
  println(sb.to_string())
}
