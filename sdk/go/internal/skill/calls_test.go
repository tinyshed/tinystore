package skill_test

import (
	"context"
	"errors"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/blobs"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/search"
	"tinyshed.org/tinystore/sqldb"
	"tinyshed.org/tinystore/tinystoretest"
)

// Each call the skill names outside its program, so that the compiler holds
// it to the types: TestEveryCallTheSkillNamesCompiles fails on one that is
// not written here. Nothing runs these functions.
var _ = []any{statements, transactions, handles, keys, jobCalls, searches, inTests, told}

type T struct {
	ID    int64
	Title string
}

type Viewer struct{ Editor bool }

const (
	name = "some"
	key  = "a"
)

func statements(ctx context.Context, db *sqldb.DB, queue *jobs.Queue[T], job T, args []any, ids []int64) {
	value := 1
	sqldb.All[T](ctx, db, "…", args...)
	sqldb.One[T](ctx, db, "…", args...)
	sqldb.Scalar[int64](ctx, db, "…")
	db.Exec(ctx, "…", args...)
	db.Batch(ctx, sqldb.SQL("…", value), queue.Adding(job))
	sqldb.All[T](ctx, db, "select * from some where id in ?", sqldb.List(ids))
}

func transactions(ctx context.Context, store *tinystore.Store, db *sqldb.DB, handle *jobs.Queue[T], job T) error {
	live := sqldb.Live[T](db, "…")
	seen, err := live.Read(ctx)
	tag := seen.Tag
	if err != nil {
		return err
	}
	return db.Tx(ctx, func(tx *sqldb.Tx) error {
		undo, err := tx.Undoable(ctx, time.Hour)
		tx.ExpectSame(ctx, live, tag)
		tx.Exec(ctx, "…")
		sqldb.One[T](ctx, tx, "…")
		handle.In(tx).Add(ctx, job)
		db.Undo(ctx, undo)
		for range sqldb.Live[T](db, "…").Changes(ctx, sqldb.Key("id")) {
			return err
		}
		return store.Tx(ctx, func(*tinystore.Tx) error { return nil })
	})
}

func handles(ctx context.Context, db *sqldb.DB, drafts *kv.Bucket[T], rows []T, viewer Viewer, userID int64) {
	v := rows[0]
	log := sqldb.OpenLog[T](db, "edits", sqldb.LogOptions{})
	seq, _ := log.Append(ctx, key, v)
	log.AppendIfSeq(ctx, key, v, seq)
	log.List(ctx, key, sqldb.PageAfter{})
	after := seq
	log.Tail(ctx, key, after)

	scope := map[string]any{"space": 1}
	mirrored := func(table string) {
		mirror := sqldb.OpenMirror[T](db, table, sqldb.MirrorOptions{Key: []string{"id"}, Gone: "gone_at"})
		mirror.Diff(ctx, scope, rows)
		mirror.Replace(ctx, scope, rows)
	}
	mirrored(name)

	table := sqldb.OpenTable[T](db, name)
	rule := func(Viewer) sqldb.Condition { return sqldb.SQL("1") }
	sqldb.Visible(table, rule).For(viewer).All(ctx)

	drafts.Under(userID)
}

func keys(ctx context.Context, store *tinystore.Store, files *blobs.Files, given T, after string) {
	once, _ := kv.OpenOnce[T](store, name)
	fn := func(context.Context) (T, error) { return given, nil }
	once.Run(ctx, key, fn, kv.Input(given))

	path, data := "a.pdf", []byte("text")
	fill := func(context.Context) (blobs.Fill, error) { return blobs.Fill{Data: data}, nil }
	files.GetOrCreate(ctx, path, fill, blobs.Input(given))

	value := 1
	bucket, _ := kv.OpenBucket[int](store, name)
	bucket.Create(ctx, key, value)
	bucket.Set(ctx, key, value)
	page, err := bucket.List(ctx, kv.Limit(50), kv.After(after))
	_, _, _ = page.Items, page.Next, err
	change := func(held int, found bool) (int, bool) { return held + 1, true }
	bucket.Update(ctx, key, change)
	entry, _, _ := bucket.Entry(ctx, key)
	bucket.Set(ctx, key, value, kv.IfVersion(entry.Version))

	kv.OpenCounters(store, name)
	kv.OpenRateLimit(store, name, kv.Rate(10, time.Minute))
	kv.OpenQuota(store, name, kv.Window("daily", 100, 24*time.Hour))
}

func jobCalls(ctx context.Context, store *tinystore.Store, queue *jobs.Queue[T], job T, id string, result T) {
	d := 7 * 24 * time.Hour
	failed, _ := jobs.OpenQueue[jobs.Failure[T]](store, "some-failed")
	jobs.OpenQueue[T](store, name, jobs.Attempts(5), jobs.FailedTo(failed))
	jobs.OpenQueue[T](store, name, jobs.KeepDone(d))
	queue.Work(ctx, func(ctx context.Context, _ T, run *jobs.Run) error {
		if _, _, err := jobs.WaitFor[T](ctx, run, "approval", jobs.Timeout(7*24*time.Hour)); err != nil {
			return err
		}
		return run.Done(result)
	})
	value := 1
	queue.Answer(ctx, id, "approval", value)
	queue.Add(ctx, job, jobs.Delay(10*time.Minute))
	jobs.OpenSchedule(store, name, jobs.Cron("0 3 * * *", "UTC"))
	done, _, _ := queue.Get(ctx, id)
	_ = done.Result
}

func searches(ctx context.Context, store *tinystore.Store, id string, doc T) {
	index, _ := search.OpenIndex[T](store, name, search.Fields{"title": 2, "body": 1})
	index.Set(ctx, id, doc)
	index.Search(ctx, "red pears")
}

func inTests(t *testing.T, start time.Time, work func() error) {
	store := tinystoretest.Open(t, tinystore.Clock(start))
	tinystoretest.RecordCalls(store, work)
}

func told(err error) (string, string) {
	if errors.Is(err, tinystore.ErrConflict) || errors.Is(err, tinystore.ErrLimit) ||
		errors.Is(err, tinystore.ErrNotFound) || errors.Is(err, tinystore.ErrInvalid) {
		return "", ""
	}
	var failed *tinystore.Error
	errors.As(err, &failed)
	return failed.Reason, failed.Fix
}
