// Go 版基准套件：与 `examples/bench/bench_*.lx` 的 24 个基准项一一对应，
// 使用同一套校准/热身/采样/统计协议，由根目录 `bench-compare.sh` 与 Lx 对比。
//
// 直接运行：
//
//	go run ./examples/bench/go --json /tmp/go.json
//
// 选项：`--samples N`、`--warmup-ms N`、`--sample-ms N`、`--json PATH`、`--help`。
package main

import (
	stdjson "encoding/json"
	"fmt"
	"os"
	"slices"
	"strconv"
	"strings"
)

type Config struct {
	samples  int
	warmupMs int64
	sampleMs int64
	jsonPath string
}

func usage() {
	fmt.Println("用法: lx-bench-go [--samples N] [--warmup-ms N] [--sample-ms N] [--json PATH]\n\n默认预算与 lx bench 一致：samples=10、warmup-ms=100、sample-ms=50。")
}

func parseUint(arg, name string, min int64) (int64, error) {
	v, err := strconv.ParseInt(arg, 10, 64)
	if err != nil || v < min {
		if min == 1 {
			return 0, fmt.Errorf("error: `%s` 需要一个正整数", name)
		}
		return 0, fmt.Errorf("error: `%s` 需要一个非负整数", name)
	}
	return v, nil
}

func parseArgs() Config {
	cfg := Config{samples: 10, warmupMs: 100, sampleMs: 50}
	args := os.Args[1:]
	for i := 0; i < len(args); i++ {
		arg := args[i]
		opt := arg
		inline := ""
		hasInline := false
		if k, v, ok := strings.Cut(arg, "="); ok {
			opt, inline, hasInline = k, v, true
		}
		take := func(name string) string {
			if hasInline {
				return inline
			}
			i++
			if i >= len(args) {
				fmt.Fprintf(os.Stderr, "error: `%s` 需要一个参数\n", name)
				os.Exit(2)
			}
			return args[i]
		}
		switch opt {
		case "-h", "--help":
			usage()
			os.Exit(0)
		case "--samples":
			n, err := parseUint(take("--samples"), "--samples", 1)
			if err != nil {
				fmt.Fprintln(os.Stderr, err)
				os.Exit(2)
			}
			cfg.samples = int(n)
		case "--warmup-ms":
			n, err := parseUint(take("--warmup-ms"), "--warmup-ms", 0)
			if err != nil {
				fmt.Fprintln(os.Stderr, err)
				os.Exit(2)
			}
			cfg.warmupMs = n
		case "--sample-ms":
			n, err := parseUint(take("--sample-ms"), "--sample-ms", 0)
			if err != nil {
				fmt.Fprintln(os.Stderr, err)
				os.Exit(2)
			}
			cfg.sampleMs = n
		case "--json":
			cfg.jsonPath = take("--json")
		default:
			fmt.Fprintf(os.Stderr, "error: 未知选项 `%s`\n", opt)
			os.Exit(2)
		}
	}
	return cfg
}

// ---------------------------------------------------------------------------
// 基准负载（与 examples/bench/bench_*.lx 对齐）
// ---------------------------------------------------------------------------

func buildVec(n int64) []int64 {
	v := make([]int64, 0, n)
	for i := int64(0); i < n; i++ {
		v = append(v, (i*1103515245+12345)%2147483647)
	}
	return v
}

func buildNearSorted(n int64) []int64 {
	v := make([]int64, 0, n)
	for i := int64(0); i < n; i++ {
		v = append(v, (i/8)*8+(7-i%8))
	}
	return v
}

func buildMap(n int64) map[int64]int64 {
	m := make(map[int64]int64, n)
	for i := int64(0); i < n; i++ {
		m[i] = i * 2
	}
	return m
}

func buildJsonDoc(n int64) string {
	var sb strings.Builder
	sb.WriteByte('[')
	for i := int64(0); i < n; i++ {
		if i > 0 {
			sb.WriteByte(',')
		}
		fmt.Fprintf(&sb, "{\"id\":%d,\"name\":\"item\",\"tags\":[\"a\",\"b\"],\"score\":0.5,\"ok\":true}", i)
	}
	sb.WriteByte(']')
	return sb.String()
}

func fibRec(n int64) int64 {
	if n < 2 {
		return n
	}
	return fibRec(n-1) + fibRec(n-2)
}

func buildBytes() []byte {
	v := make([]byte, 1<<20)
	for i := 0; i < len(v); i++ {
		v[i] = byte((i*31 + 17) % 251)
	}
	return v
}

func checksumBytes(data []byte) int64 {
	var h int64 = 5381
	for i := 0; i < len(data); i++ {
		h = (h*33 + int64(data[i])) & 4294967295
	}
	return h
}

func insertionSort(xs []int64) {
	for i := 1; i < len(xs); i++ {
		key := xs[i]
		j := i
		for j > 0 && xs[j-1] > key {
			xs[j] = xs[j-1]
			j--
		}
		xs[j] = key
	}
}

func siftDown(xs []int64, start, last int) {
	root := start
	for root*2+1 <= last {
		child := root*2 + 1
		swapIdx := root
		if xs[swapIdx] < xs[child] {
			swapIdx = child
		}
		if child+1 <= last && xs[swapIdx] < xs[child+1] {
			swapIdx = child + 1
		}
		if swapIdx == root {
			return
		}
		xs[root], xs[swapIdx] = xs[swapIdx], xs[root]
		root = swapIdx
	}
}

func heapSort(xs []int64) {
	n := len(xs)
	for start := n/2 - 1; start >= 0; start-- {
		siftDown(xs, start, n-1)
	}
	for last := n - 1; last > 0; last-- {
		xs[0], xs[last] = xs[last], xs[0]
		siftDown(xs, 0, last-1)
	}
}

func mergeRange(xs, tmp []int64, lo, hi int) {
	if hi-lo <= 1 {
		return
	}
	mid := lo + (hi-lo)/2
	mergeRange(xs, tmp, lo, mid)
	mergeRange(xs, tmp, mid, hi)
	i, j, k := lo, mid, lo
	for i < mid && j < hi {
		if xs[i] <= xs[j] {
			tmp[k] = xs[i]
			i++
		} else {
			tmp[k] = xs[j]
			j++
		}
		k++
	}
	for i < mid {
		tmp[k] = xs[i]
		i++
		k++
	}
	for j < hi {
		tmp[k] = xs[j]
		j++
		k++
	}
	for p := lo; p < hi; p++ {
		xs[p] = tmp[p]
	}
}

func quickRange(xs []int64, lo, hi int) {
	if lo >= hi {
		return
	}
	pivot := xs[hi]
	i := lo - 1
	for j := lo; j < hi; j++ {
		if xs[j] <= pivot {
			i++
			xs[i], xs[j] = xs[j], xs[i]
		}
	}
	p := i + 1
	xs[p], xs[hi] = xs[hi], xs[p]
	if p > lo {
		quickRange(xs, lo, p-1)
	}
	if p < hi {
		quickRange(xs, p+1, hi)
	}
}

func shellSort(xs []int64) {
	n := len(xs)
	for gap := n / 2; gap > 0; gap /= 2 {
		for i := gap; i < n; i++ {
			key := xs[i]
			j := i
			for j >= gap && xs[j-gap] > key {
				xs[j] = xs[j-gap]
				j -= gap
			}
			xs[j] = key
		}
	}
}

func radixSort(xs, tmp, counts []int64) {
	n := len(xs)
	for shift := uint(0); shift < 32; shift += 8 {
		for i := 0; i < 256; i++ {
			counts[i] = 0
		}
		for i := 0; i < n; i++ {
			d := (xs[i] >> shift) & 255
			counts[d]++
		}
		for i := 1; i < 256; i++ {
			counts[i] += counts[i-1]
		}
		for j := n - 1; j >= 0; j-- {
			d := (xs[j] >> shift) & 255
			counts[d]--
			pos := counts[d]
			tmp[pos] = xs[j]
		}
		for i := 0; i < n; i++ {
			xs[i] = tmp[i]
		}
	}
}

func sieveCount(n int64) int64 {
	flags := make([]byte, int(n)+1)
	for i := range flags {
		flags[i] = 1
	}
	flags[0] = 0
	flags[1] = 0
	for p := int64(2); p*p <= n; p++ {
		if flags[p] != 0 {
			for j := p * p; j <= n; j += p {
				flags[j] = 0
			}
		}
	}
	var count int64
	for i := int64(0); i <= n; i++ {
		if flags[i] != 0 {
			count++
		}
	}
	return count
}

func buildMatrices() []float64 {
	v := make([]float64, 8192)
	for i := int64(0); i < 4096; i++ {
		v[i] = float64((i*37+11)%17) * 0.25
		v[4096+i] = float64((i*53+7)%13) * 0.25
	}
	return v
}

func matrixMul(mats []float64) uint64 {
	const n = 64
	c := make([]float64, n*n)
	for i := 0; i < n; i++ {
		for j := 0; j < n; j++ {
			var sum float64
			for k := 0; k < n; k++ {
				sum += mats[i*n+k] * mats[4096+k*n+j]
			}
			c[i*n+j] = sum
		}
	}
	blackBoxAny(c)
	return uint64(c[0] + c[4095])
}

func runBenches(b *Bench) {
	// bench_json.lx
	{
		doc := buildJsonDoc(64)
		bytes := int64(len(doc))
		BenchBatchedWithThroughput(b, "json/parse 64 objects", Throughput{Kind: ThroughputBytes, Amount: bytes},
			func() []byte { return []byte(buildJsonDoc(64)) },
			func(data []byte) uint64 {
				var v any
				if err := stdjson.Unmarshal(data, &v); err != nil {
					panic(err)
				}
				blackBoxAny(v)
				return uint64(len(data))
			},
		)
		var parsed any
		if err := stdjson.Unmarshal([]byte(doc), &parsed); err != nil {
			panic(err)
		}
		b.BenchWithThroughput("json/stringify 64 objects", Throughput{Kind: ThroughputBytes, Amount: bytes}, func() uint64 {
			out, err := stdjson.Marshal(parsed)
			if err != nil {
				panic(err)
			}
			blackBoxBytes(out)
			return uint64(len(out))
		})
	}

	// bench_map.lx
	{
		b.Bench("map/insert 1k", func() uint64 {
			m := make(map[int64]int64)
			for i := int64(0); i < 1000; i++ {
				m[i] = i * 2
			}
			blackBoxAny(m)
			return uint64(len(m)) + uint64(m[999])
		})
		base := buildMap(1000)
		b.Bench("map/lookup 1k", func() uint64 {
			var sum int64
			for i := int64(0); i < 1000; i++ {
				sum += base[i]
			}
			return uint64(sum)
		})
	}

	// bench_sort.lx
	{
		BenchBatched(b, "sort/256 i64",
			func() []int64 { return buildNearSorted(256) },
			func(xs []int64) uint64 {
				slices.Sort(xs)
				blackBoxI64Slice(xs)
				return uint64(xs[0]) + uint64(xs[len(xs)-1])
			},
		)
		BenchBatched(b, "sort/1k i64",
			func() []int64 { return buildNearSorted(1000) },
			func(xs []int64) uint64 {
				slices.Sort(xs)
				blackBoxI64Slice(xs)
				return uint64(xs[0]) + uint64(xs[len(xs)-1])
			},
		)
		BenchBatched(b, "sort/256 str",
			func() []string {
				v := make([]string, 0, 256)
				for i := int64(0); i < 256; i++ {
					v = append(v, "item-"+strconv.FormatInt((i*7919)%1000, 10))
				}
				return v
			},
			func(xs []string) uint64 {
				slices.Sort(xs)
				blackBoxStringSlice(xs)
				return uint64(len(xs[0]))
			},
		)
	}

	// bench_str.lx
	{
		text := strings.Repeat("lx benchmark ", 256)
		bytes := int64(len(text))
		b.BenchWithThroughput("str/replace 3KB", Throughput{Kind: ThroughputBytes, Amount: bytes}, func() uint64 {
			out := strings.ReplaceAll(text, "benchmark", "lang")
			blackBoxString(out)
			return uint64(len(out))
		})
		b.Bench("str/split 256", func() uint64 {
			parts := strings.Split(text, " ")
			blackBoxStringSlice(parts)
			return uint64(len(parts)) + uint64(len(parts[0]))
		})
	}

	// bench_vec.lx
	{
		BenchBatched(b, "vec/push 1k i64",
			func() []int64 { return make([]int64, 1000) },
			func(xs []int64) uint64 {
				for i := int64(0); i < 1000; i++ {
					xs = append(xs, i)
				}
				blackBoxI64Slice(xs)
				return uint64(xs[len(xs)-1])
			},
		)
		BenchBatched(b, "vec/sort 256 i64",
			func() []int64 { return buildVec(256) },
			func(xs []int64) uint64 {
				slices.Sort(xs)
				blackBoxI64Slice(xs)
				return uint64(xs[0]) + uint64(xs[len(xs)-1])
			},
		)
		BenchBatched(b, "vec/sort 1k i64",
			func() []int64 { return buildVec(1000) },
			func(xs []int64) uint64 {
				slices.Sort(xs)
				blackBoxI64Slice(xs)
				return uint64(xs[0]) + uint64(xs[len(xs)-1])
			},
		)
	}

	// bench_fib.lx
	{
		b.Bench("fib/recursive 30", func() uint64 {
			n := int64(blackBoxU64(30))
			return uint64(fibRec(n))
		})
		b.Bench("fib/iter 1M", func() uint64 {
			n := int64(blackBoxU64(1_000_000))
			var a, cur int64 = 0, 1
			for i := int64(0); i < n; i++ {
				t := (a + cur) % 1000000007
				a = cur
				cur = t
			}
			return uint64(a)
		})
	}

	// bench_sort.lx 手写排序
	{
		BenchBatched(b, "sort/insertion 256 i64",
			func() []int64 { return buildVec(256) },
			func(xs []int64) uint64 {
				insertionSort(xs)
				blackBoxI64Slice(xs)
				return uint64(xs[0] + xs[len(xs)-1])
			},
		)
		BenchBatched(b, "sort/heap 1k i64",
			func() []int64 { return buildVec(1000) },
			func(xs []int64) uint64 {
				heapSort(xs)
				blackBoxI64Slice(xs)
				return uint64(xs[0] + xs[len(xs)-1])
			},
		)
		BenchBatched(b, "sort/merge 1k i64",
			func() []int64 { return buildVec(1000) },
			func(xs []int64) uint64 {
				tmp := make([]int64, len(xs))
				mergeRange(xs, tmp, 0, len(xs))
				blackBoxI64Slice(xs)
				blackBoxI64Slice(tmp)
				return uint64(xs[0] + xs[len(xs)-1])
			},
		)
	}

	// bench_bytes.lx
	{
		BenchBatched(b, "bytes/checksum 1MB", buildBytes,
			func(data []byte) uint64 {
				h := checksumBytes(data)
				blackBoxBytes(data)
				return uint64(h)
			},
		)
	}

	// bench_sort.lx 第二批手写排序
	{
		BenchBatched(b, "sort/quick 1k i64",
			func() []int64 { return buildVec(1000) },
			func(xs []int64) uint64 {
				quickRange(xs, 0, len(xs)-1)
				blackBoxI64Slice(xs)
				return uint64(xs[0] + xs[len(xs)-1])
			},
		)
		BenchBatched(b, "sort/shell 1k i64",
			func() []int64 { return buildVec(1000) },
			func(xs []int64) uint64 {
				shellSort(xs)
				blackBoxI64Slice(xs)
				return uint64(xs[0] + xs[len(xs)-1])
			},
		)
		BenchBatched(b, "sort/radix 1k i64",
			func() []int64 { return buildVec(1000) },
			func(xs []int64) uint64 {
				tmp := make([]int64, len(xs))
				counts := make([]int64, 256)
				radixSort(xs, tmp, counts)
				blackBoxI64Slice(xs)
				blackBoxI64Slice(tmp)
				blackBoxI64Slice(counts)
				return uint64(xs[0] + xs[len(xs)-1])
			},
		)
	}

	// bench_primes.lx
	{
		b.Bench("primes/sieve 100k", func() uint64 {
			n := int64(blackBoxU64(100000))
			return uint64(sieveCount(n))
		})
	}

	// bench_matrix.lx
	{
		BenchBatched(b, "matrix/mul 64 f64", buildMatrices,
			func(mats []float64) uint64 {
				r := matrixMul(mats)
				blackBoxAny(mats)
				return r
			},
		)
	}

	// bench_str.lx join
	{
		BenchBatched(b, "str/join 1k",
			func() []string {
				v := make([]string, 0, 1000)
				for i := 0; i < 1000; i++ {
					v = append(v, fmt.Sprintf("item-%d", (i*7919)%1000))
				}
				return v
			},
			func(xs []string) uint64 {
				s := strings.Join(xs, ",")
				blackBoxString(s)
				return uint64(len(s))
			},
		)
	}
}

type jsonRow struct {
	Name            string   `json:"name"`
	Samples         int      `json:"samples"`
	Iters           int64    `json:"iters"`
	MeanNS          float64  `json:"mean_ns"`
	StddevNS        float64  `json:"stddev_ns"`
	MinNS           float64  `json:"min_ns"`
	MaxNS           float64  `json:"max_ns"`
	MedianNS        float64  `json:"median_ns"`
	MadNS           float64  `json:"mad_ns"`
	Q1NS            float64  `json:"q1_ns"`
	Q3NS            float64  `json:"q3_ns"`
	ThroughputValue *float64 `json:"throughput_value,omitempty"`
	ThroughputUnit  string   `json:"throughput_unit,omitempty"`
}

func rowValue(row Row) jsonRow {
	s := row.Stats
	jr := jsonRow{
		Name:     s.Name,
		Samples:  s.Samples,
		Iters:    s.Iters,
		MeanNS:   s.MeanNS,
		StddevNS: s.StddevNS,
		MinNS:    s.MinNS,
		MaxNS:    s.MaxNS,
		MedianNS: s.MedianNS,
		MadNS:    s.MadNS,
		Q1NS:     s.Q1NS,
		Q3NS:     s.Q3NS,
	}
	if row.Throughput != nil {
		tp := row.Throughput
		unit := "ops/s"
		perSec := 0.0
		if s.MeanNS > 0 {
			perSec = float64(tp.Amount) * 1_000_000_000.0 / s.MeanNS
		}
		if tp.Kind == ThroughputBytes {
			unit = "MiB/s"
			perSec = perSec / 1_048_576.0
		}
		jr.ThroughputValue = &perSec
		jr.ThroughputUnit = unit
	}
	return jr
}

func main() {
	cfg := parseArgs()
	b := NewBench(cfg.samples, cfg.warmupMs, cfg.sampleMs)
	runBenches(b)
	rows := b.rowsSnapshot()
	values := make([]jsonRow, 0, len(rows))
	for _, r := range rows {
		values = append(values, rowValue(r))
	}
	doc, err := stdjson.MarshalIndent(values, "", "  ")
	if err != nil {
		fmt.Fprintf(os.Stderr, "error: 无法序列化 benchmark 结果：%v\n", err)
		os.Exit(1)
	}
	doc = append(doc, '\n')
	if cfg.jsonPath != "" {
		if err := os.WriteFile(cfg.jsonPath, doc, 0o644); err != nil {
			fmt.Fprintf(os.Stderr, "error: 写入 `%s` 失败：%v\n", cfg.jsonPath, err)
			os.Exit(1)
		}
	} else {
		os.Stdout.Write(doc)
	}
}
