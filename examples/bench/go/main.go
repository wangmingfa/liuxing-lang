// Go 版基准套件：与 `examples/bench/bench_*.lx` 的 12 个基准项一一对应，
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
