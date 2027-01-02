package tinystore_test

import (
	"context"
	"fmt"
	"strings"
	"testing"
	"testing/fstest"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/blobs"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/metrics"
	"tinyshed.org/tinystore/records"
	"tinyshed.org/tinystore/sqldb"
)

type pagedNote struct {
	ID int64 `db:"id"`
}

// shown is what a program writes once for the page of any list.
func shown[T any](page tinystore.Page[T], err error) string {
	if err != nil {
		return err.Error()
	}
	return fmt.Sprintf("%d, more: %t", len(page.Items), page.Next != "")
}

func TestOneFunctionTakesThePageOfEveryList(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		app := ways.Must(sqldb.Open(ctx, store, "paged", sqldb.Migrations(fstest.MapFS{
			"0001_notes.sql": {Data: []byte("create table notes (id integer primary key) strict")},
		})))
		bucket := ways.Must(kv.OpenBucket[int](store, "paged"))
		files := ways.Must(blobs.OpenFiles(store, "paged"))
		queue := ways.Must(jobs.OpenQueue[int](store, "paged", jobs.KeepRuns(time.Hour)))
		events := ways.Must(records.OpenEvents(store, "paged"))
		for n := range 2 {
			ways.Must(0, bucket.Set(ctx, fmt.Sprint(n), n))
			ways.Must(files.Put(ctx, fmt.Sprintf("%d.txt", n), strings.NewReader("text")))
			ways.Must(queue.Add(ctx, n))
			ways.Must(events.Append(ctx, "paged", nil))
			ways.Must(app.Exec(ctx, "insert into notes (id) values (?)", n))
			ways.Must(0, metrics.Ingest(ctx, store, metrics.Series{
				Name: fmt.Sprintf("paged_%d", n), Kind: metrics.KindGauge, Labels: metrics.Labels{"host": "a", "zone": "b"},
				Samples: []metrics.Sample{{At: time.Now(), Value: 1}},
			}))
		}
		rows := sqldb.OpenTable[pagedNote](app, "notes").OrderBy("id", sqldb.Asc)
		first := metrics.PageLimit(1)
		for list, got := range map[string]string{
			"keys":   shown(bucket.List(ctx, kv.Limit(1))),
			"files":  shown(files.List(ctx, blobs.Limit(1))),
			"jobs":   shown(queue.List(ctx, jobs.Limit(1))),
			"rows":   shown(rows.List(ctx, sqldb.Limit(1))),
			"names":  shown(metrics.Names(ctx, store, metrics.Prefix("paged_"), first)),
			"labels": shown(metrics.LabelNames(ctx, store, "paged_0", first)),
		} {
			if got != "1, more: true" {
				t.Errorf("%s: %s", list, got)
			}
		}
		for list, got := range map[string]string{
			"runs":   shown(queue.Runs(ctx)),
			"events": shown(events.List(ctx, records.Query{Names: []string{"none"}})),
			"values": shown(metrics.LabelValues(ctx, store, "paged_0", "host", metrics.Prefix("z"))),
		} {
			if got != "0, more: false" {
				t.Errorf("%s: %s", list, got)
			}
		}
	})
}
