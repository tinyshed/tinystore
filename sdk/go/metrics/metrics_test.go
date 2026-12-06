package metrics_test

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/metrics"
)

func is(t *testing.T, err error, kind error) {
	t.Helper()
	if !errors.Is(err, kind) {
		t.Fatalf("got %v, want %v", err, kind)
	}
}

// last is the last value of each series of a name, by its labels.
func last(t *testing.T, store *tinystore.Store, name string) map[string]float64 {
	t.Helper()
	read := ways.Must(metrics.Read(context.Background(), store, metrics.Query{Name: name, Since: time.Hour})).Series
	out := map[string]float64{}
	for _, series := range read {
		if len(series.Samples) > 0 {
			labels, _ := json.Marshal(series.Labels)
			out[string(labels)] = series.Samples[len(series.Samples)-1].Value
		}
	}
	return out
}

func TestASeriesComesBackBitForBit(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		at := time.Now().Add(-time.Minute).Truncate(time.Millisecond).UTC()
		payload := math.Float64frombits(0x7ff8_0000_dead_beef)
		values := []float64{0.42, math.Copysign(0, -1), payload, math.Inf(1)}
		times := []time.Time{at, at.Add(time.Second), at.Add(2 * time.Second), at.Add(3 * time.Second)}
		ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "cpu", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": "web-1"}, Times: times, Values: values}))
		read := ways.Must(metrics.Read(ctx, store, metrics.Query{Name: "cpu", Where: metrics.Where{"host": "web-1"}, Since: time.Hour})).Series
		if len(read) != 1 || read[0].Labels["host"] != "web-1" || len(read[0].Samples) != 4 {
			t.Fatalf("read %+v", read)
		}
		for i, sample := range read[0].Samples {
			if !sample.At.Equal(times[i]) || math.Float64bits(sample.Value) != math.Float64bits(values[i]) {
				t.Fatalf("sample %d: %v %x, want %v %x", i, sample.At, math.Float64bits(sample.Value), times[i], math.Float64bits(values[i]))
			}
		}
		newest := ways.Must(metrics.Latest(ctx, store, metrics.Query{Name: "cpu", Since: time.Hour}))
		if len(newest) != 1 || !newest[0].At.Equal(times[3]) || newest[0].Labels["host"] != "web-1" {
			t.Fatalf("latest %+v", newest)
		}
	})
}

// contract: MET-19
func TestAGaugesStretchIsReplacedWholeAndACountersIsRefused(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		today := time.Now().UTC().Truncate(24 * time.Hour)
		var days []time.Time
		for back := 5; back >= 0; back-- {
			days = append(days, today.AddDate(0, 0, -back))
		}
		labels := metrics.Labels{"shop": "msk"}
		written := metrics.Series{Name: "revenue", Kind: metrics.KindGauge, Labels: labels}
		for _, at := range days {
			written.Samples = append(written.Samples, metrics.Sample{At: at, Value: 1000})
		}
		ways.Must(0, metrics.Ingest(ctx, store, written))
		corrected := metrics.Series{Name: "revenue", Kind: metrics.KindGauge, Labels: labels,
			Samples: []metrics.Sample{{At: days[2], Value: 1000}, {At: days[4], Value: 900}}}
		for range 2 {
			ways.Must(0, metrics.Replace(ctx, store, corrected, days[2], days[5]))
		}
		read := ways.Must(metrics.Read(ctx, store, metrics.Query{Name: "revenue", Since: 7 * 24 * time.Hour})).Series
		want := []metrics.Sample{{At: days[0], Value: 1000}, {At: days[1], Value: 1000}, {At: days[2], Value: 1000},
			{At: days[4], Value: 900}, {At: days[5], Value: 1000}}
		if len(read) != 1 || len(read[0].Samples) != len(want) {
			t.Fatalf("read %+v", read)
		}
		for i, sample := range read[0].Samples {
			if !sample.At.Equal(want[i].At) || sample.Value != want[i].Value {
				t.Fatalf("sample %d: %v %v, want %v %v", i, sample.At, sample.Value, want[i].At, want[i].Value)
			}
		}
		counter := metrics.Series{Name: "orders_total", Kind: metrics.KindCounter}
		is(t, metrics.Replace(ctx, store, counter, days[2], days[5]), tinystore.ErrInvalid)
	})
}

// contract: MET-17, MET-28
func TestAReadAndAnAggregateGivenLimitComeInPagesThatWalkOn(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		at := time.Now().Add(-10 * time.Minute).Truncate(time.Millisecond)
		samples := make([]metrics.Sample, 500)
		for i := range samples {
			samples[i] = metrics.Sample{At: at.Add(time.Duration(i) * time.Second), Value: float64(i)}
		}
		for _, host := range []string{"a", "b"} {
			ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "paged", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": host}, Samples: samples}))
		}
		query := metrics.Query{Name: "paged", Since: time.Hour}
		if whole := ways.Must(metrics.Read(ctx, store, query)); len(whole.Series) != 2 || whole.Next != "" {
			t.Fatalf("whole %d series, next %q", len(whole.Series), whole.Next)
		}
		query.Limit = 300
		first := ways.Must(metrics.Read(ctx, store, query))
		if first.Next == "" || !first.Series[len(first.Series)-1].More {
			t.Fatalf("first page %+v", first.Next)
		}
		read := map[string]int{}
		for part, err := range first.All(ctx) {
			if err != nil || len(part.Samples) > 300 {
				t.Fatalf("part of %d samples: %v", len(part.Samples), err)
			}
			read[part.Labels["host"]] += len(part.Samples)
		}
		if read["a"] != 500 || read["b"] != 500 {
			t.Fatalf("walked %v", read)
		}
		var walked []metrics.Group
		paged := metrics.Query{Name: "paged", Since: time.Hour, Every: time.Minute, Op: metrics.Avg, By: []string{"host"}, Limit: 3}
		page := ways.Must(metrics.Aggregate(ctx, store, paged))
		if !page.Groups[len(page.Groups)-1].More {
			t.Fatal("a page of 3 buckets cuts no group")
		}
		for group, err := range page.All(ctx) {
			if err != nil {
				t.Fatal(err)
			}
			walked = append(walked, group)
		}
		paged.Limit = 0
		// each group once, its parts joined
		if once := ways.Must(metrics.Aggregate(ctx, store, paged)); !reflect.DeepEqual(walked, once.Groups) {
			t.Fatalf("walked %+v, once %+v", walked, once.Groups)
		}
		_, err := metrics.Read(ctx, store, metrics.Query{Name: "paged", Since: time.Hour, Op: metrics.Avg})
		is(t, err, tinystore.ErrInvalid)
	})
}

// prometheusVectors is testdata/metrics/prometheus.json: texts an exporter
// serves and the series each writes, which every language reads alike.
type prometheusVectors struct {
	At    int64  `json:"at"`
	Keep  string `json:"keep"`
	Cases []struct {
		Name   string            `json:"name"`
		Text   string            `json:"text"`
		Labels map[string]string `json:"labels"`
		Series []struct {
			Name    string            `json:"name"`
			Kind    string            `json:"kind"`
			Labels  map[string]string `json:"labels"`
			Samples [][2]any          `json:"samples"`
		} `json:"series"`
		Error *struct {
			Kind string `json:"kind"`
			Has  string `json:"has"`
		} `json:"error"`
	} `json:"cases"`
}

// seenSeries is a series as a vector compares it: its samples' times and their values' bits.
type seenSeries struct {
	name, kind, labels string
	samples            string
}

func seenOf(name string, kind metrics.Kind, labels map[string]string, samples [][2]int64) seenSeries {
	if labels == nil {
		labels = map[string]string{}
	}
	spelled, _ := json.Marshal(labels)
	written, _ := json.Marshal(samples)
	return seenSeries{name, string(kind), string(spelled), string(written)}
}

// contract: MET-15
func TestEveryTextOfTheVectorsWritesItsSeriesOrIsRefusedWhole(t *testing.T) {
	text, err := os.ReadFile(filepath.Join("..", "..", "..", "testdata", "metrics", "prometheus.json"))
	if err != nil {
		t.Fatal(err)
	}
	var vectors prometheusVectors
	ways.Must(0, json.Unmarshal(text, &vectors))
	if vectors.Keep != "3650d" {
		t.Fatalf("keep %q", vectors.Keep)
	}
	keep, at := 3650*24*time.Hour, time.UnixMilli(vectors.At)
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		for _, each := range vectors.Cases {
			err := metrics.IngestPrometheus(ctx, store, []byte(each.Text), metrics.Labels(each.Labels), metrics.At(at), metrics.Keep(keep))
			if each.Error != nil {
				var refused *tinystore.Error
				if !errors.As(err, &refused) || string(refused.Kind) != each.Error.Kind || !strings.Contains(refused.Message, each.Error.Has) {
					t.Fatalf("%s: %v, want %s %q", each.Name, err, each.Error.Kind, each.Error.Has)
				}
				continue
			}
			if err != nil {
				t.Fatalf("%s: %v", each.Name, err)
			}
			var want, got []seenSeries
			names := map[string]bool{}
			for _, series := range each.Series {
				samples := make([][2]int64, len(series.Samples))
				for i, sample := range series.Samples {
					// Go's NaN carries a payload of 1; the text's NaN is the quiet one every other language parses
					bits := uint64(0x7ff8_0000_0000_0000)
					if sample[1] != "NaN" {
						bits = math.Float64bits(ways.Must(strconv.ParseFloat(sample[1].(string), 64)))
					}
					samples[i] = [2]int64{int64(sample[0].(float64)), int64(bits)}
				}
				want = append(want, seenOf(series.Name, metrics.Kind(series.Kind), series.Labels, samples))
				names[series.Name] = true
			}
			for name := range names {
				for _, series := range ways.Must(metrics.Read(ctx, store, metrics.Query{Name: name, Since: keep})).Series {
					samples := make([][2]int64, len(series.Samples))
					for i, sample := range series.Samples {
						samples[i] = [2]int64{sample.At.UnixMilli(), int64(math.Float64bits(sample.Value))}
					}
					got = append(got, seenOf(series.Name, series.Kind, series.Labels, samples))
				}
			}
			bySeries := func(list []seenSeries) func(i, j int) bool {
				return func(i, j int) bool { return fmt.Sprint(list[i]) < fmt.Sprint(list[j]) }
			}
			sort.Slice(want, bySeries(want))
			sort.Slice(got, bySeries(got))
			if !reflect.DeepEqual(got, want) {
				t.Fatalf("%s:\n got %v\nwant %v", each.Name, got, want)
			}
		}
		is(t, metrics.IngestPrometheus(ctx, store, []byte("up 1\n"), metrics.Help("no")), tinystore.ErrInvalid)
	})
}

// contract: MET-15
func TestATextPastOneMessageGoesInPiecesAndIsWrittenWhole(t *testing.T) {
	long := strings.Repeat("x", 640)
	var text strings.Builder
	for n := range 6000 {
		fmt.Fprintf(&text, "wide_%d{n=\"%d\",long=\"%s\"} %d\n", n%10, n, long, n)
	}
	if text.Len() <= 3<<20 {
		t.Fatalf("a text of %d bytes fits one message", text.Len())
	}
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		if err := metrics.IngestPrometheus(ctx, store, []byte(text.String()), metrics.Labels{"instance": "web-1"}); err != nil {
			t.Fatal(err)
		}
		for name := range 10 {
			read := ways.Must(metrics.Read(ctx, store, metrics.Query{Name: fmt.Sprintf("wide_%d", name), Since: time.Hour})).Series
			var wrong []metrics.Labels
			for _, series := range read {
				n := ways.Must(strconv.ParseFloat(series.Labels["n"], 64))
				if series.Labels["instance"] != "web-1" || series.Labels["long"] != long ||
					len(series.Samples) != 1 || series.Samples[0].Value != n {
					wrong = append(wrong, series.Labels)
				}
			}
			if len(read) != 600 || len(wrong) != 0 {
				t.Fatalf("wide_%d: %d series, %d of them wrong", name, len(read), len(wrong))
			}
		}
		past := []byte(strings.Repeat("#", 32<<20+1))
		is(t, metrics.IngestPrometheus(ctx, store, past), tinystore.ErrLimit)
	})
}

// contract: MET-30
func TestAnIngestPastOneMessageIsOneCallWrittenWhole(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		at := time.Now().Add(-20 * time.Hour).Truncate(time.Millisecond)
		samples := make([]metrics.Sample, 14_000)
		for i := range samples {
			samples[i] = metrics.Sample{At: at.Add(time.Duration(i) * 5 * time.Second), Value: float64(i)}
		}
		var hosts []metrics.Series
		for _, host := range []string{"a", "b", "c", "d", "e", "f", "g"} {
			hosts = append(hosts, metrics.Series{Name: "seeded", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": host}, Samples: samples})
		}
		ways.Must(0, metrics.Ingest(ctx, store, hosts...))
		read := 0
		page := ways.Must(metrics.Read(ctx, store, metrics.Query{Name: "seeded", Since: 24 * time.Hour, Limit: 100_000}))
		for series, err := range page.All(ctx) {
			if err != nil {
				t.Fatal(err)
			}
			read += len(series.Samples)
		}
		if read != 98_000 {
			t.Fatalf("read %d samples", read)
		}
		past := append(hosts, metrics.Series{Name: "seeded", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": "h"}, Samples: samples})
		is(t, metrics.Ingest(ctx, store, past...), tinystore.ErrLimit)
		// 600 series of a 4,000-byte label pass one message, and go up in pieces
		wide := strings.Repeat("w", 4000)
		many := make([]metrics.Series, 600)
		for n := range many {
			many[n] = metrics.Series{Name: "seeded_wide", Kind: metrics.KindGauge, Labels: metrics.Labels{"n": strconv.Itoa(n) + wide},
				Samples: []metrics.Sample{{At: time.Now().Add(-time.Minute), Value: 1}}}
		}
		ways.Must(0, metrics.Ingest(ctx, store, many...))
		if read := ways.Must(metrics.Read(ctx, store, metrics.Query{Name: "seeded_wide", Since: time.Hour})).Series; len(read) != 600 {
			t.Fatalf("read %d wide series", len(read))
		}
	})
}

func TestACalendarsBucketsBeginAtTheLocalMidnightOfTheirTimeZone(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		// a Moscow day ten days ago, a sample an hour after its midnight and one an hour before its end
		midnight := time.Now().UTC().Truncate(24 * time.Hour).Add(-10*24*time.Hour - 3*time.Hour)
		samples := []metrics.Sample{{At: midnight.Add(time.Hour), Value: 1}, {At: midnight.Add(23 * time.Hour), Value: 1}}
		ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "orders", Kind: metrics.KindGauge, Samples: samples}))
		query := metrics.Query{Name: "orders", From: midnight, To: midnight.Add(24 * time.Hour), Op: metrics.Sum}
		local := query
		local.Calendar, local.TimeZone = tinystore.Day, "Europe/Moscow"
		days := ways.Must(metrics.Aggregate(ctx, store, local)).Groups
		if buckets := days[0].Buckets; len(buckets) != 1 || !buckets[0].At.Equal(midnight) || *buckets[0].Value != 2 {
			t.Fatalf("a Moscow day: %+v", buckets)
		}
		// contract: MET-27
		if day := midnight.Add(3 * time.Hour).Format(time.DateOnly); days[0].Buckets[0].Date != day {
			t.Fatalf("a Moscow day's date %q, where %q", days[0].Buckets[0].Date, day)
		}
		utc := query
		utc.Every = 24 * time.Hour
		if buckets := ways.Must(metrics.Aggregate(ctx, store, utc)).Groups[0].Buckets; len(buckets) != 2 || buckets[0].Date != "" {
			t.Fatalf("days of UTC: %+v", buckets)
		}
	})
}

// contract: MET-26
func TestAnAggregateGivenFillAnswersEveryBucketOfTheRange(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		hour := time.Now().Truncate(time.Hour)
		samples := []metrics.Sample{{At: hour.Add(-5*time.Hour + time.Minute), Value: 1}, {At: hour.Add(-time.Hour + time.Minute), Value: 2}}
		ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "filled_errors", Kind: metrics.KindCounter, Samples: samples}))
		query := metrics.Query{Name: "filled_errors", Since: 24 * time.Hour, Every: time.Hour, Op: metrics.Increase, Fill: true}
		buckets := ways.Must(metrics.Aggregate(ctx, store, query)).Groups[0].Buckets
		empty := 0
		for _, bucket := range buckets {
			if bucket.Samples == 0 {
				empty++
				if bucket.Value != nil {
					t.Fatalf("an empty bucket of value %v", *bucket.Value)
				}
			}
		}
		if len(buckets) != 25 || empty != 23 {
			t.Fatalf("%d buckets, %d empty", len(buckets), empty)
		}
		query.Since = 0
		_, err := metrics.Aggregate(ctx, store, query)
		is(t, err, tinystore.ErrInvalid)
	})
}

// contract: MET-23
func TestAnAggregateThatSkipsNaNSaysHowManyEachBucketPassedOver(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		minute := time.Now().UTC().Truncate(time.Minute).Add(-3 * time.Minute)
		nan := math.NaN()
		quantile := func(q string, values []float64) metrics.Series {
			samples := make([]metrics.Sample, len(values))
			for i, value := range values {
				samples[i] = metrics.Sample{At: minute.Add(time.Duration(i) * 15 * time.Second), Value: value}
			}
			return metrics.Series{Name: "scraped_seconds", Kind: metrics.KindGauge, Labels: metrics.Labels{"quantile": q}, Samples: samples}
		}
		// an idle summary's quantiles: NaN in the second minute, and 0.99 never computed
		idle := []float64{nan, nan, nan, nan, nan, nan, nan, nan, nan, nan, nan, nan}
		half := quantile("0.5", []float64{1, 2, nan, 3, nan, nan, nan, nan, 4, nan, 4, 4})
		ways.Must(0, metrics.Ingest(ctx, store, half, quantile("0.99", idle)))
		query := metrics.Query{Name: "scraped_seconds", From: minute, To: minute.Add(3 * time.Minute), Op: metrics.Avg}
		skipping := query
		skipping.Every, skipping.By, skipping.SkipNaN = time.Minute, []string{"quantile"}, true
		groups := ways.Must(metrics.Aggregate(ctx, store, skipping)).Groups
		var told []string
		for _, group := range groups {
			for _, bucket := range group.Buckets {
				told = append(told, fmt.Sprintf("%s %v %d %d", group.Labels["quantile"], *bucket.Value, bucket.Samples, bucket.Skipped))
			}
		}
		if want := []string{"0.5 2 3 1", "0.5 4 3 1"}; !reflect.DeepEqual(told, want) {
			t.Fatalf("got %v, want %v", told, want)
		}
		_, err := metrics.Aggregate(ctx, store, query)
		is(t, err, tinystore.ErrInvalid)
		level := metrics.Series{Name: "scraped_level", Kind: metrics.KindGauge, Samples: []metrics.Sample{{At: minute, Value: math.Inf(1)}}}
		ways.Must(0, metrics.Ingest(ctx, store, level))
		infinite := skipping
		infinite.Name, infinite.Op = "scraped_level", metrics.Max
		_, err = metrics.Aggregate(ctx, store, infinite)
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestAnAggregatesBucketsAreExactByGroupAndATimersPercentileIsItsBounds(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		at := time.Now().Add(-time.Minute)
		route := func(name string, values ...float64) metrics.Series {
			samples := make([]metrics.Sample, len(values))
			for i, value := range values {
				samples[i] = metrics.Sample{At: at.Add(time.Duration(i) * time.Second), Value: value}
			}
			return metrics.Series{Name: "requests_total", Kind: metrics.KindCounter, Labels: metrics.Labels{"route": name}, Samples: samples}
		}
		ways.Must(0, metrics.Ingest(ctx, store, route("/a", 0, 10, 25), route("/b", 0, 3, 1)))
		traffic := ways.Must(metrics.Aggregate(ctx, store, metrics.Query{Name: "requests_total", Since: time.Hour, Op: metrics.Increase, By: []string{"route"}})).Groups
		byRoute := map[string]metrics.Bucket{}
		for _, group := range traffic {
			byRoute[group.Labels["route"]] = group.Buckets[0]
		}
		if a := byRoute["/a"]; *a.Value != 25 || a.Resets != 0 {
			t.Fatalf("/a %v %d", *a.Value, a.Resets)
		}
		if b := byRoute["/b"]; *b.Value != 4 || b.Resets != 1 {
			t.Fatalf("/b %v %d", *b.Value, b.Resets)
		}
		routes := func(where metrics.Where) []string {
			read := ways.Must(metrics.Read(ctx, store, metrics.Query{Name: "requests_total", Where: where, Since: time.Hour})).Series
			var out []string
			for _, series := range read {
				out = append(out, series.Labels["route"])
			}
			return out
		}
		if got := routes(metrics.Where{"route": metrics.Not("/a")}); !reflect.DeepEqual(got, []string{"/b"}) {
			t.Fatalf("not /a %v", got)
		}
		if got := routes(metrics.Where{"route": metrics.OneOf("/a", "/b")}); len(got) != 2 {
			t.Fatalf("one of %v", got)
		}
		if got := routes(metrics.Where{"route": metrics.Prefix("/")}); len(got) != 2 {
			t.Fatalf("prefix %v", got)
		}
		latency := ways.Must(metrics.OpenTimer(store, "db_ms", metrics.Buckets(5, 10, 25)))
		for _, took := range []time.Duration{3, 7, 20, 100} {
			latency.Record(took * time.Millisecond)
		}
		ways.Must(0, metrics.Flush(ctx, store))
		p50 := ways.Must(metrics.Aggregate(ctx, store, metrics.Query{Name: "db_ms", Since: time.Hour, Op: metrics.Percentile(50)})).Groups
		if b := p50[0].Buckets[0]; *b.Lower != 5 || *b.Upper != 10 || b.Samples != 4 {
			t.Fatalf("p50 %v %v %d", *b.Lower, *b.Upper, b.Samples)
		}
		p999 := ways.Must(metrics.Aggregate(ctx, store, metrics.Query{Name: "db_ms", Since: time.Hour, Op: metrics.Percentile(99.9), Estimate: true})).Groups
		if b := p999[0].Buckets[0]; *b.Lower != 25 || !math.IsInf(*b.Upper, 1) || *b.Estimate != 25 {
			t.Fatalf("p99.9 %v %v %v", *b.Lower, *b.Upper, *b.Estimate)
		}
		mean := ways.Must(metrics.Aggregate(ctx, store, metrics.Query{Name: "db_ms", Since: time.Hour, Op: metrics.Avg})).Groups
		if *mean[0].Buckets[0].Value != 32.5 {
			t.Fatalf("avg %v", *mean[0].Buckets[0].Value)
		}
		_, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "db_ms", Since: time.Hour, Op: "p"})
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestInstrumentsCountIntoTheStoresTotalsASetOfLabelsASeriesEach(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		requests := ways.Must(metrics.OpenCounter(store, "http_requests_total", metrics.Help("Requests served.")))
		requests.With("route", "/notes", "status", 200).Inc()
		requests.With("status", "200", "route", "/notes").Add(2)
		requests.With("route", "/users", "status", 200).Add(0)
		depth := ways.Must(metrics.OpenGauge(store, "queue_depth", metrics.Unit("jobs")))
		depth.Set(12)
		depth.Inc()
		ways.Must(0, metrics.OpenGaugeFunc(store, "open_tickets", func(context.Context) (float64, error) { return 7, nil }))
		sizes := ways.Must(metrics.OpenHistogram(store, "response_bytes", metrics.Unit("bytes"), metrics.Buckets(100, 1000)))
		sizes.Record(50)
		sizes.Record(5000)
		ways.Must(0, metrics.Flush(ctx, store))
		want := map[string]float64{`{"route":"/notes","status":"200"}`: 3, `{"route":"/users","status":"200"}`: 0}
		if got := last(t, store, "http_requests_total"); !reflect.DeepEqual(got, want) {
			t.Fatalf("requests %v", got)
		}
		for name, want := range map[string]float64{"queue_depth": 13, "open_tickets": 7, "response_bytes_count": 2, "response_bytes_sum": 5050} {
			if got := last(t, store, name); got["null"]+got["{}"] != want {
				t.Fatalf("%s %v", name, got)
			}
		}
		if described := ways.Must(metrics.DescriptionOf(ctx, store, "http_requests_total")); described != (metrics.Description{Help: "Requests served."}) {
			t.Fatalf("description %+v", described)
		}
	})
}

// contract: MET-24
func TestAReadSeesWhatTheProgramsInstrumentsCountedWithNoFlush(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		calls := ways.Must(metrics.OpenCounter(store, "read_back_total"))
		calls.With("op", "a").Inc()
		query := metrics.Query{Name: "read_back_total", Since: time.Hour, Op: metrics.Increase}
		groups := ways.Must(metrics.Aggregate(ctx, store, query)).Groups
		if len(groups) != 1 || *groups[0].Buckets[0].Value != 1 {
			t.Fatalf("an aggregate after an Inc: %+v", groups)
		}
		calls.With("op", "a").Inc()
		calls.With("op", "a").Inc()
		newest := ways.Must(metrics.Latest(ctx, store, metrics.Query{Name: "read_back_total", Since: time.Hour}))
		if len(newest) != 1 || newest[0].Value != 3 {
			t.Fatalf("the newest after three: %+v", newest)
		}
		ways.Must(metrics.OpenTimer(store, "read_back_ms")).Record(5 * time.Millisecond)
		if got := last(t, store, "read_back_ms_count"); got["null"]+got["{}"] != 1 {
			t.Fatalf("a timer's count %v", got)
		}
	})
}

// contract: MET-29
func TestMaxSeriesCountsPastItsSetsIntoTheOverflowAndSaysSoOnce(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		people := ways.Must(metrics.OpenCounter(store, "op_people", metrics.MaxSeries(2)))
		read, write := ways.Must2(os.Pipe())
		stderr := os.Stderr
		os.Stderr = write
		for user := 1; user <= 5; user++ {
			people.With("user", user).Inc()
		}
		os.Stderr = stderr
		_ = write.Close()
		said := ways.Must(io.ReadAll(read))
		if lines := strings.Count(string(said), "counting into __overflow"); lines != 1 || !strings.Contains(string(said), "op_people") {
			t.Fatalf("said %d times: %s", lines, said)
		}
		query := metrics.Query{Name: "op_people", Since: time.Hour, Op: metrics.Last, By: []string{"user"}}
		groups := ways.Must(metrics.Aggregate(ctx, store, query)).Groups
		overflowed := 0.0
		for _, group := range groups {
			if _, ok := group.Labels["__overflow"]; ok {
				overflowed = *group.Buckets[0].Value
			}
		}
		if len(groups) != 3 || overflowed != 3 {
			t.Fatalf("%d groups, %v past the bound: %+v", len(groups), overflowed, groups)
		}
		_, err := metrics.OpenCounter(store, "op_people", metrics.MaxSeries(3))
		is(t, err, tinystore.ErrInvalid)
		for _, sets := range []int{0, 2001} {
			_, err := metrics.OpenCounter(store, "op_bounded", metrics.MaxSeries(sets))
			is(t, err, tinystore.ErrInvalid)
		}
	})
}

func TestATimersTimingRecordsOnceWhenItStops(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		took := ways.Must(metrics.OpenTimer(store, "measured_ms"))
		func() { defer took.Start().Stop() }()
		timing := took.Start()
		if timing.Stop() < 0 {
			t.Fatal("a timing took less than nothing")
		}
		timing.Stop()
		took.Record(250 * time.Millisecond)
		ways.Must(0, metrics.Flush(ctx, store))
		if got := last(t, store, "measured_ms_count"); got["null"]+got["{}"] != 3 {
			t.Fatalf("count %v", got)
		}
	})
}

func TestAnInstrumentTheStoreRefusesFailsTheNextFlushAndKeepsNoOtherOut(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "taken", Kind: metrics.KindGauge, Samples: []metrics.Sample{{At: time.Now().Add(-time.Second), Value: 1}}}))
		ways.Must(metrics.OpenCounter(store, "taken")).Inc()
		ways.Must(metrics.OpenCounter(store, "others_total")).Inc()
		is(t, metrics.Flush(ctx, store), tinystore.ErrInvalid)
		ways.Must(0, metrics.Flush(ctx, store))
		if got := last(t, store, "others_total"); got["null"]+got["{}"] != 1 {
			t.Fatalf("others %v", got)
		}
		if got := last(t, store, "taken"); got["null"]+got["{}"] != 1 {
			t.Fatalf("taken %v", got)
		}
	})
}

func TestACallThatWouldTakeASumPastTheLargestNumberChangesNothing(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		huge := ways.Must(metrics.OpenHistogram(store, "huge_bytes"))
		huge.Record(1e308)
		huge.Record(1e308)
		added := ways.Must(metrics.OpenCounter(store, "huge_total"))
		added.Add(1e308)
		added.Add(1e308)
		ways.Must(0, metrics.Flush(ctx, store))
		if got := last(t, store, "huge_bytes_count"); got["null"]+got["{}"] != 1 {
			t.Fatalf("count %v", got)
		}
		if got := last(t, store, "huge_total"); got["null"]+got["{}"] != 1e308 {
			t.Fatalf("total %v", got)
		}
	})
}

func TestAGaugesFunctionsReadASetOfLabelsEachAndASetIsReadByOne(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		returning := func(value float64) func(context.Context) (float64, error) {
			return func(context.Context) (float64, error) { return value, nil }
		}
		ways.Must(0, metrics.OpenGaugeFunc(store, "queue_depth_jobs", returning(3), metrics.Labels{"queue": "emails"}))
		ways.Must(0, metrics.OpenGaugeFunc(store, "queue_depth_jobs", returning(5), metrics.Labels{"queue": "sms"}))
		is(t, metrics.OpenGaugeFunc(store, "queue_depth_jobs", returning(7), metrics.Labels{"queue": "sms"}), tinystore.ErrInvalid)
		_, err := metrics.OpenGauge(store, "queue_depth_jobs")
		is(t, err, tinystore.ErrInvalid)
		ways.Must(0, metrics.OpenGaugeFunc(store, "failing_depth", func(context.Context) (float64, error) { return 0, errors.New("down") }))
		ways.Must(0, metrics.Flush(ctx, store))
		want := map[string]float64{`{"queue":"emails"}`: 3, `{"queue":"sms"}`: 5}
		if got := last(t, store, "queue_depth_jobs"); !reflect.DeepEqual(got, want) {
			t.Fatalf("depth %v", got)
		}
		if got := last(t, store, "failing_depth"); len(got) != 0 {
			t.Fatalf("a failing function wrote %v", got)
		}
	})
}

func TestACallAnInstrumentRefusesChangesNothingAndAnOpenItRefusesFails(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		counter := ways.Must(metrics.OpenCounter(store, "refusals_total"))
		counter.Add(-1)
		counter.Add(math.NaN())
		counter.With("__store", "a").Inc()
		counter.With("odd").Inc()
		ways.Must(metrics.OpenGauge(store, "refused_depth")).Set(math.Inf(1))
		timer := ways.Must(metrics.OpenTimer(store, "refused_ms"))
		timer.Record(-5 * time.Millisecond)
		timer.With("le", "5").Record(time.Millisecond)
		ways.Must(0, metrics.Flush(ctx, store))
		for _, name := range []string{"refusals_total", "refused_depth", "refused_ms_count"} {
			if got := last(t, store, name); len(got) != 0 {
				t.Fatalf("%s: a refused call wrote %v", name, got)
			}
		}
		_, err := metrics.OpenTimer(store, "unordered_ms", metrics.Buckets(10, 5))
		is(t, err, tinystore.ErrInvalid)
		_, err = metrics.OpenGauge(store, "refusals_total")
		is(t, err, tinystore.ErrInvalid)
		_, err = metrics.OpenCounter(store, "refusals_total", metrics.Help("another"))
		is(t, err, tinystore.ErrInvalid)
		_, err = metrics.OpenCounter(store, "bucketed_total", metrics.Buckets(1))
		is(t, err, tinystore.ErrInvalid)
		one := func(context.Context) (float64, error) { return 1, nil }
		ways.Must(0, metrics.OpenGaugeFunc(store, "read_once", one))
		is(t, metrics.OpenGaugeFunc(store, "read_once", one), tinystore.ErrInvalid)
	})
}

func TestACallMadeWhileABatchIsOnItsWayCountsInTheNext(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		jobs := ways.Must(metrics.OpenCounter(store, "jobs_total"))
		for range 20 {
			jobs.Inc()
			var flushing sync.WaitGroup
			flushing.Go(func() { ways.Must(0, metrics.Flush(ctx, store)) })
			jobs.Inc()
			flushing.Wait()
		}
		ways.Must(0, metrics.Flush(ctx, store))
		if got := last(t, store, "jobs_total"); got["null"]+got["{}"] != 40 {
			t.Fatalf("jobs %v", got)
		}
	})
}

func TestWhatAStoreHoldsAPageAtATimeAndItsRemoval(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		requests := ways.Must(metrics.OpenCounter(store, "http_requests_total", metrics.Help("Requests served.")))
		requests.With("route", "/notes", "status", 200).Inc()
		requests.With("route", "/users", "status", 200).Inc()
		ways.Must(0, metrics.Flush(ctx, store))
		ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "cpu", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": "web-1"},
			Samples: []metrics.Sample{{At: time.Now().Add(-time.Second), Value: 0.5}}}))
		page := ways.Must(metrics.Names(ctx, store, metrics.Prefix("http_")))
		if len(page.Names) != 1 || page.Next != "" {
			t.Fatalf("page %+v", page)
		}
		held := page.Names[0]
		if held.Name != "http_requests_total" || held.Kind != metrics.KindCounter || held.SeriesCount != 2 || held.Help != "Requests served." ||
			held.Keep != 30*24*time.Hour || held.RetainedFrom.After(held.Newest) {
			t.Fatalf("held %+v", held)
		}
		first := ways.Must(metrics.Names(ctx, store, metrics.PageLimit(1)))
		rest := ways.Must(metrics.Names(ctx, store, metrics.After(first.Next)))
		if len(first.Names) != 1 || len(rest.Names) != 1 || rest.Names[0].Name == first.Names[0].Name {
			t.Fatalf("first %+v rest %+v", first, rest)
		}
		if labels := ways.Must(metrics.LabelNames(ctx, store, "http_requests_total")); !reflect.DeepEqual(labels.Texts, []string{"route", "status"}) {
			t.Fatalf("labels %+v", labels)
		}
		if values := ways.Must(metrics.LabelValues(ctx, store, "http_requests_total", "route", metrics.Prefix("/n"))); !reflect.DeepEqual(values.Texts, []string{"/notes"}) {
			t.Fatalf("values %+v", values)
		}
		ways.Must(0, metrics.Describe(ctx, store, "cpu", metrics.Description{Unit: "%", Help: "Busy."}))
		if described := ways.Must(metrics.DescriptionOf(ctx, store, "cpu")); described != (metrics.Description{Unit: "%", Help: "Busy."}) {
			t.Fatalf("description %+v", described)
		}
		ways.Must(0, metrics.Describe(ctx, store, "cpu", metrics.Description{}))
		if described := ways.Must(metrics.DescriptionOf(ctx, store, "cpu")); described != (metrics.Description{}) {
			t.Fatalf("description %+v", described)
		}
		if !ways.Must(metrics.Delete(ctx, store, "cpu", metrics.Labels{"host": "web-1"})) || ways.Must(metrics.Delete(ctx, store, "cpu", metrics.Labels{"host": "web-1"})) {
			t.Fatal("delete says whether the store held the series")
		}
		if damaged := ways.Must(metrics.Damaged(ctx, store)); len(damaged) != 0 {
			t.Fatalf("damaged %+v", damaged)
		}
		plan := ways.Must(metrics.Explain(ctx, store, metrics.Query{Name: "http_requests_total", Since: time.Hour, Every: time.Minute, Op: metrics.Rate}))
		if plan.Series != 2 || plan.Exceeds != nil {
			t.Fatalf("plan %+v", plan)
		}
	})
}

// contract: MET-33
func TestCompareSetsTheNewestWindowAgainstTheMedianOfTheWindowsBefore(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		now := time.Now()
		samples := []metrics.Sample{
			{At: now.Add(-150 * time.Second), Value: 2},
			{At: now.Add(-90 * time.Second), Value: 4},
			{At: now.Add(-30 * time.Second), Value: 12},
		}
		ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "compared_ms", Kind: metrics.KindGauge, Labels: metrics.Labels{"source": "server"}, Samples: samples}))
		asked := metrics.Comparison{Name: "compared_ms", Where: metrics.Where{"source": "server"}, Op: metrics.Max, Window: time.Minute, Against: 10 * time.Minute}
		got := ways.Must(metrics.Compare(ctx, store, asked))
		if got.Value == nil || *got.Value != 12 || got.Usual == nil || *got.Usual != 3 || got.Ratio == nil || *got.Ratio != 4 || got.Samples != 1 || got.Windows != 2 {
			t.Fatalf("compared %+v", got)
		}
		var _ int = got.Samples // a count, an int as every other count is
		none := ways.Must(metrics.Compare(ctx, store, metrics.Comparison{Name: "compared_nothing", Op: metrics.Max, Window: time.Minute, Against: 10 * time.Minute}))
		if none != (metrics.Compared{}) {
			t.Fatalf("absent, not zero: %+v", none)
		}
		asked.Against = 1002 * time.Minute
		_, err := metrics.Compare(ctx, store, asked)
		is(t, err, tinystore.ErrInvalid)
		asked.Against, asked.By = 10*time.Minute, []string{"source"}
		_, err = metrics.Compare(ctx, store, asked)
		is(t, err, tinystore.ErrInvalid)
	})
}

// contract: MET-34
func TestCompareGroupsGivenLimitWalkOnAPageAtATime(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		now := time.Now()
		var hosts []metrics.Series
		for host := range 12 {
			samples := []metrics.Sample{{At: now.Add(-90 * time.Minute), Value: 1}, {At: now.Add(-time.Minute), Value: float64(host + 1)}}
			hosts = append(hosts, metrics.Series{Name: "paged_rtt", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": fmt.Sprintf("%02d", host)}, Samples: samples})
		}
		ways.Must(0, metrics.Ingest(ctx, store, hosts...))
		asked := metrics.Comparison{Name: "paged_rtt", By: []string{"host"}, Op: metrics.Avg, Window: time.Hour, Against: 3 * time.Hour, Limit: 5}
		page := ways.Must(metrics.CompareGroups(ctx, store, asked))
		if len(page.Groups) != 5 || page.Next == "" {
			t.Fatalf("a page of five groups: %+v", page)
		}
		second := page.Groups[1]
		if second.Labels["host"] != "01" || *second.Value != 2 || *second.Usual != 1 || *second.Ratio != 2 || second.Windows != 1 {
			t.Fatalf("host 01: %+v", second)
		}
		var walked []metrics.ComparedGroup
		for group, err := range page.All(ctx) {
			ways.Must(0, err)
			walked = append(walked, group)
		}
		asked.Limit = 0
		whole := ways.Must(metrics.CompareGroups(ctx, store, asked))
		if !reflect.DeepEqual(walked, whole.Groups) || whole.Next != "" {
			t.Fatalf("the pages walked: %+v, one call: %+v", walked, whole)
		}
		asked.By = nil
		one := ways.Must(metrics.CompareGroups(ctx, store, asked)).Groups
		if len(one) != 1 || len(one[0].Labels) != 0 || *one[0].Value != 6.5 {
			t.Fatalf("every series one group: %+v", one)
		}
	})
}

// contract: MET-35
func TestAnAggregateGivenFillAndLimitFillsEachPage(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		hour := time.Now().UTC().Truncate(time.Hour)
		samples := []metrics.Sample{{At: hour.Add(-5*time.Hour + time.Minute), Value: 1}}
		ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{Name: "filled_pages", Kind: metrics.KindGauge, Samples: samples}))
		query := metrics.Query{Name: "filled_pages", Since: 24 * time.Hour, Every: time.Hour, Op: metrics.Max, Fill: true}
		whole := ways.Must(metrics.Aggregate(ctx, store, query))
		query.Limit = 10
		page := ways.Must(metrics.Aggregate(ctx, store, query))
		if len(page.Groups[0].Buckets) != 10 || page.Next == "" {
			t.Fatalf("a page of ten buckets, empty ones too: %+v", page)
		}
		var walked []metrics.Group
		for group, err := range page.All(ctx) {
			ways.Must(0, err)
			walked = append(walked, group)
		}
		if !reflect.DeepEqual(walked, whole.Groups) {
			t.Fatalf("the pages walked: %+v, one call: %+v", walked, whole.Groups)
		}
	})
}

func TestAQueryIsRefusedBeforeItLeaves(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		_, err := metrics.Read(ctx, store, metrics.Query{Name: "cpu", Since: time.Hour, From: time.Now()})
		is(t, err, tinystore.ErrInvalid)
		_, err = metrics.Read(ctx, store, metrics.Query{Name: "cpu", Where: metrics.Where{"host": nil}})
		is(t, err, tinystore.ErrInvalid)
		err = metrics.Ingest(ctx, store, metrics.Series{Name: "cpu", Kind: metrics.KindGauge, Times: []time.Time{time.Now(), time.Now()}, Values: []float64{1}})
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestAStoreClosedWithItsInstrumentsHandsOverWhatTheyHoldAndLetsGoAtOnce(t *testing.T) {
	ways.EachWay(t, func(t *testing.T, way ways.Way) {
		dir := t.TempDir()
		store := way.Open(t, dir)
		ways.Must(metrics.OpenCounter(store, "closing_total")).Add(5)
		started := time.Now()
		ways.Must(0, store.Close())
		if took := time.Since(started); took > 3*time.Second {
			t.Fatalf("the close took %s", took)
		}
		if !way.Shared {
			return
		}
		again := way.Open(t, dir)
		defer again.Close()
		if got := last(t, again, "closing_total"); got["null"]+got["{}"] != 5 {
			t.Fatalf("the close kept %v", got)
		}
	})
}

func TestAStoreOpenedWithSelfMetricsMeasuresItsCommits(t *testing.T) {
	ctx := context.Background()
	library, binary := os.Getenv("TINYSTORE_LIBRARY"), os.Getenv("TINYSTORE_BIN")
	measured := []struct {
		name  string
		ready bool
		opts  []tinystore.Option
	}{
		{"the core in this process", library != "", []tinystore.Option{tinystore.Library(library)}},
		{"a private child", binary != "" && binary != "unused", []tinystore.Option{tinystore.Private(), tinystore.Binary(binary)}},
	}
	for _, way := range measured {
		t.Run(way.name, func(t *testing.T) {
			if !way.ready {
				t.Skip("not built here")
			}
			defer ways.Recover(t)
			store := ways.Must(tinystore.Open(ctx, t.TempDir(), append(way.opts, tinystore.SelfMetrics())...))
			defer store.Close()
			sessions := ways.Must(kv.OpenBucket[string](store, "sessions"))
			ways.Must(struct{}{}, sessions.Set(ctx, "a", "x"))
			ways.Must(struct{}{}, metrics.Flush(ctx, store))
			query := metrics.Query{Name: "tinystore_commits_total", Where: metrics.Where{"file": "kv"}, Since: time.Hour}
			newest := ways.Must(metrics.Latest(ctx, store, query))
			if len(newest) != 1 || newest[0].Value <= 0 {
				t.Fatalf("tinystore_commits_total{file=kv}: %+v", newest)
			}
		})
	}
}

func TestAStoreHoldsTheMemoryItsOpenSays(t *testing.T) {
	ctx := context.Background()
	library, binary := os.Getenv("TINYSTORE_LIBRARY"), os.Getenv("TINYSTORE_BIN")
	sized := []struct {
		name  string
		ready bool
		opts  []tinystore.Option
	}{
		{"the core in this process", library != "", []tinystore.Option{tinystore.Library(library)}},
		{"a private child", binary != "" && binary != "unused", []tinystore.Option{tinystore.Private(), tinystore.Binary(binary)}},
	}
	// a day of seconds, filled, is 86,401 buckets: more than a megabyte holds
	day := metrics.Query{Name: "cpu", Since: 24 * time.Hour, Every: time.Second, Op: metrics.Max, Fill: true}
	for _, way := range sized {
		t.Run(way.name, func(t *testing.T) {
			if !way.ready {
				t.Skip("not built here")
			}
			defer ways.Recover(t)
			store := ways.Must(tinystore.Open(ctx, t.TempDir(), append(way.opts, tinystore.Memory(1<<20))...))
			defer store.Close()
			_, err := metrics.Aggregate(ctx, store, day)
			is(t, err, tinystore.ErrLimit)
			if !strings.Contains(err.Error(), "the store's memory") {
				t.Fatalf("the refusal names the store's memory: %v", err)
			}
			hours := day
			hours.Every = time.Hour
			if page := ways.Must(metrics.Aggregate(ctx, store, hours)); len(page.Groups) != 0 {
				t.Fatalf("an hour a bucket fits, and no group has a sample: %v", page.Groups)
			}
		})
	}
	_, err := tinystore.Open(ctx, t.TempDir(), tinystore.Memory(0))
	is(t, err, tinystore.ErrInvalid)
}

func TestAStoreHoldsTheSeriesMaxSeriesSays(t *testing.T) {
	ctx := context.Background()
	library, binary := os.Getenv("TINYSTORE_LIBRARY"), os.Getenv("TINYSTORE_BIN")
	bounded := []struct {
		name  string
		ready bool
		opts  []tinystore.Option
	}{
		{"the core in this process", library != "", []tinystore.Option{tinystore.Library(library)}},
		{"a private child", binary != "" && binary != "unused", []tinystore.Option{tinystore.Private(), tinystore.Binary(binary)}},
	}
	host := func(name string) metrics.Series {
		samples := []metrics.Sample{{At: time.Now().Add(-time.Second), Value: 1}}
		return metrics.Series{Name: "cpu", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": name}, Samples: samples}
	}
	for _, way := range bounded {
		t.Run(way.name, func(t *testing.T) {
			if !way.ready {
				t.Skip("not built here")
			}
			defer ways.Recover(t)
			store := ways.Must(tinystore.Open(ctx, t.TempDir(), append(way.opts, tinystore.MaxSeries(2))...))
			defer store.Close()
			ways.Must(0, metrics.Ingest(ctx, store, host("a"), host("b")))
			is(t, metrics.Ingest(ctx, store, host("c")), tinystore.ErrLimit)
		})
	}
	_, err := tinystore.Open(ctx, t.TempDir(), tinystore.MaxSeries(0))
	is(t, err, tinystore.ErrInvalid)
}

func TestSelfMetricsMeasureTheMachineUnlessWithoutSystem(t *testing.T) {
	ctx := context.Background()
	library := os.Getenv("TINYSTORE_LIBRARY")
	if library == "" {
		t.Skip("the core in this process: not built here")
	}
	defer ways.Recover(t)
	for _, way := range []struct {
		opt      tinystore.Option
		measured bool
	}{{tinystore.SelfMetrics(), true}, {tinystore.SelfMetrics(tinystore.WithoutSystem()), false}} {
		store := ways.Must(tinystore.Open(ctx, t.TempDir(), tinystore.Library(library), way.opt))
		ways.Must(struct{}{}, metrics.Flush(ctx, store))
		query := metrics.Query{Name: "tinystore_system_memory_bytes", Since: time.Hour}
		memory := ways.Must(metrics.Latest(ctx, store, query))
		if (len(memory) == 1) != way.measured {
			t.Fatalf("tinystore_system_memory_bytes with the machine %v: %+v", way.measured, memory)
		}
		_ = store.Close()
	}
}
