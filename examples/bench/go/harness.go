// 与 core/bench.lx 同口径的最小 Go benchmark 运行时：
// 时钟开销标定 → 自动校准（兼预热）→ 稳定热身 → 采样 → 统计。
// 默认预算与 lx bench 一致：samples=10、warmup_ms=100、sample_ms=50。
package main

import (
	"math"
	"sort"
	"time"
)

var benchmarkEpoch = time.Now()

// 单调时钟（time.Since 使用单调时钟读数），返回纳秒。
func monotonicNS() int64 {
	return int64(time.Since(benchmarkEpoch).Nanoseconds())
}

type Stats struct {
	Name     string  `json:"name"`
	Samples  int     `json:"samples"`
	Iters    int64   `json:"iters"`
	MeanNS   float64 `json:"mean_ns"`
	StddevNS float64 `json:"stddev_ns"`
	MinNS    float64 `json:"min_ns"`
	MaxNS    float64 `json:"max_ns"`
	MedianNS float64 `json:"median_ns"`
	MadNS    float64 `json:"mad_ns"`
	Q1NS     float64 `json:"q1_ns"`
	Q3NS     float64 `json:"q3_ns"`
}

type ThroughputKind int

const (
	ThroughputNone ThroughputKind = iota
	ThroughputBytes
	ThroughputElements
)

type Throughput struct {
	Kind   ThroughputKind
	Amount int64
}

type Row struct {
	Stats      Stats
	Throughput *Throughput
}

type Bench struct {
	rows       []Row
	samples    int
	warmupMs   int64
	sampleMs   int64
	overheadNs float64
}

func percentile(sorted []float64, p float64) float64 {
	n := len(sorted)
	if n == 0 {
		return 0.0
	}
	if n == 1 {
		return sorted[0]
	}
	pos := p * float64(n-1)
	lo := int(math.Floor(pos))
	hi := int(math.Ceil(pos))
	if lo == hi {
		return sorted[lo]
	}
	frac := pos - float64(lo)
	return sorted[lo] + (sorted[hi]-sorted[lo])*frac
}

func statsFromSamples(xs []float64) Stats {
	n := len(xs)
	if n == 0 {
		return Stats{Iters: 1}
	}
	sorted := append([]float64(nil), xs...)
	sort.Float64s(sorted)
	var sum float64
	for _, v := range sorted {
		sum += v
	}
	mean := sum / float64(n)
	var sq float64
	if n > 1 {
		for _, v := range sorted {
			d := v - mean
			sq += d * d
		}
	}
	stddev := 0.0
	if n > 1 {
		stddev = math.Sqrt(sq / float64(n-1))
	}
	median := percentile(sorted, 0.5)
	devs := make([]float64, n)
	for i, v := range sorted {
		devs[i] = math.Abs(v - median)
	}
	sort.Float64s(devs)
	mad := percentile(devs, 0.5)
	return Stats{
		Samples:  n,
		Iters:    1,
		MeanNS:   mean,
		StddevNS: stddev,
		MinNS:    sorted[0],
		MaxNS:    sorted[n-1],
		MedianNS: median,
		MadNS:    mad,
		Q1NS:     percentile(sorted, 0.25),
		Q3NS:     percentile(sorted, 0.75),
	}
}

func NewBench(samples int, warmupMs, sampleMs int64) *Bench {
	overhead := make([]float64, 0, 21)
	for i := 0; i < 21; i++ {
		a := monotonicNS()
		b := monotonicNS()
		d := b - a
		if d < 0 {
			d = 0
		}
		overhead = append(overhead, float64(d))
	}
	overheadNs := statsFromSamples(overhead).MedianNS
	return &Bench{
		samples:    samples,
		warmupMs:   warmupMs,
		sampleMs:   sampleMs,
		overheadNs: overheadNs,
	}
}

func (b *Bench) rowsSnapshot() []Row {
	out := make([]Row, len(b.rows))
	copy(out, b.rows)
	return out
}

func (b *Bench) record(st Stats, tp *Throughput) {
	b.rows = append(b.rows, Row{Stats: st, Throughput: tp})
}

func (b *Bench) Bench(name string, f func() uint64) {
	b.benchTP(name, nil, f)
}

func (b *Bench) BenchWithThroughput(name string, tp Throughput, f func() uint64) {
	tpc := tp
	b.benchTP(name, &tpc, f)
}

func (b *Bench) benchTP(name string, tp *Throughput, f func() uint64) {
	targetNs := b.sampleMs * 1_000_000
	iters := int64(1)
	for iters < 1_073_741_824 {
		t0 := monotonicNS()
		for k := int64(0); k < iters; k++ {
			blackBoxU64(f())
		}
		t1 := monotonicNS()
		dt := t1 - t0
		if dt >= targetNs || dt >= 2_000_000_000 {
			break
		}
		iters *= 2
	}
	if b.warmupMs > 0 {
		deadline := monotonicNS() + b.warmupMs*1_000_000
		for monotonicNS() < deadline {
			for k := int64(0); k < iters; k++ {
				blackBoxU64(f())
			}
		}
	}
	xs := make([]float64, 0, b.samples)
	for s := 0; s < b.samples; s++ {
		t0 := monotonicNS()
		for k := int64(0); k < iters; k++ {
			blackBoxU64(f())
		}
		t1 := monotonicNS()
		dt := math.Max(float64(t1-t0)-b.overheadNs, 0.0)
		xs = append(xs, dt/float64(iters))
	}
	st := statsFromSamples(xs)
	st.Name = name
	st.Samples = b.samples
	st.Iters = iters
	b.record(st, tp)
}

// Go 的方法不能带类型参数，所以 batched 版本用顶层泛型函数。
func BenchBatched[S any](b *Bench, name string, setup func() S, f func(S) uint64) {
	benchBatchedTP(b, name, nil, setup, f)
}

func BenchBatchedWithThroughput[S any](b *Bench, name string, tp Throughput, setup func() S, f func(S) uint64) {
	tpc := tp
	benchBatchedTP(b, name, &tpc, setup, f)
}

func benchBatchedTP[S any](b *Bench, name string, tp *Throughput, setup func() S, f func(S) uint64) {
	targetNs := b.sampleMs * 1_000_000
	iters := int64(1)
	for iters < 1_073_741_824 {
		wall0 := monotonicNS()
		total := 0.0
		for k := int64(0); k < iters; k++ {
			s := setup()
			t0 := monotonicNS()
			blackBoxU64(f(s))
			t1 := monotonicNS()
			dt := math.Max(float64(t1-t0)-b.overheadNs, 0.0)
			total += dt
		}
		wall := monotonicNS() - wall0
		if total >= float64(targetNs) || wall >= 2_000_000_000 {
			break
		}
		iters *= 2
	}
	if b.warmupMs > 0 {
		deadline := monotonicNS() + b.warmupMs*1_000_000
		for monotonicNS() < deadline {
			for k := int64(0); k < iters; k++ {
				s := setup()
				blackBoxU64(f(s))
			}
		}
	}
	xs := make([]float64, 0, b.samples)
	for s := 0; s < b.samples; s++ {
		total := 0.0
		for k := int64(0); k < iters; k++ {
			st := setup()
			t0 := monotonicNS()
			blackBoxU64(f(st))
			t1 := monotonicNS()
			dt := math.Max(float64(t1-t0)-b.overheadNs, 0.0)
			total += dt
		}
		xs = append(xs, total/float64(iters))
	}
	st := statsFromSamples(xs)
	st.Name = name
	st.Samples = b.samples
	st.Iters = iters
	b.record(st, tp)
}

// 防止编译器把基准闭包的结果/副作用当成死代码消掉。
var (
	sinkU64         uint64
	sinkAny         any
	sinkBytes       []byte
	sinkString      string
	sinkI64Slice    []int64
	sinkStringSlice []string
)

//go:noinline
func blackBoxU64(v uint64) uint64 {
	sinkU64 = v
	return v
}

//go:noinline
func blackBoxAny(v any) {
	sinkAny = v
}

//go:noinline
func blackBoxBytes(v []byte) []byte {
	sinkBytes = v
	return v
}

//go:noinline
func blackBoxString(v string) string {
	sinkString = v
	return v
}

// blackBoxI64Slice 直接保活切片头，避免装箱成 any 时的额外堆分配。
//
//go:noinline
func blackBoxI64Slice(v []int64) {
	sinkI64Slice = v
}

// blackBoxStringSlice 直接保活字符串切片，避免装箱成 any 时的额外堆分配。
//
//go:noinline
func blackBoxStringSlice(v []string) {
	sinkStringSlice = v
}
