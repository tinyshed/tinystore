---
name: tinystore
description: Use when writing, changing or fixing Go code that imports tinyshed.org/tinystore - SQL databases, key-value, jobs, files, search, logs and metrics in one directory - or when a TinyStore error or a slow or lost write needs an explanation. Says which call does what, and the mistakes to avoid.
---

# TinyStore in Go

One directory holds everything a program keeps. The API changes between minor
releases until `1.0`, so trust the installed module over memory: `go doc
tinyshed.org/tinystore/sqldb` lists an engine's calls, `go doc
tinyshed.org/tinystore/sqldb.DB.Tx` explains one. An engine is a package:
`sqldb`, `kv`, `jobs`, `blobs`, `search`, `channels`, `locks`, `records`,
`metrics`.

## A whole program

```go
package main

import (
	"context"
	"fmt"
	"log"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/sqldb"
)

type Order struct {
	ID   int64
	Item string
}

type Email struct {
	Order int64 `json:"order"`
}

func main() {
	if err := run(context.Background()); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context) error {
	store, err := tinystore.Open(ctx, "data") // once a process; several processes may open one directory
	if err != nil {
		return err
	}
	defer store.Close()
	db, err := sqldb.Open(ctx, store, "app", sqldb.MigrationFiles(map[string]string{
		"0001_orders.sql": "create table orders (id integer primary key, item text not null)",
	}))
	if err != nil {
		return err
	}
	emails, err := jobs.OpenQueue[Email](db, "emails") // on db, so that it commits with db's rows
	if err != nil {
		return err
	}

	err = db.Tx(ctx, func(tx *sqldb.Tx) error {
		order, _, err := sqldb.One[Order](ctx, tx, "insert into orders (item) values (?) returning *", "book")
		if err != nil {
			return err
		}
		_, err = emails.In(tx).Add(ctx, Email{Order: order.ID}) // both are saved, or neither
		return err
	})
	if err != nil {
		return err
	}

	send := func(ctx context.Context, email Email, run *jobs.Run) error {
		order, _, err := sqldb.One[Order](ctx, db, "select * from orders where id = ?", email.Order)
		if err != nil {
			return err
		}
		fmt.Println("sent", order.Item)
		return nil
	}
	return emails.RunDue(ctx, send) // a script or a test: runs what is due, then returns
	// a server: go emails.Work(ctx, send), which runs until ctx ends
}
```

## Three rules

1. **Inside `db.Tx`, every call goes through `tx`, and every error is
   returned**, since returning it is what rolls back: `tx.Exec`,
   `sqldb.One[T](ctx, tx, "…")`, and `handle.In(tx)` for a table, a bucket, a
   queue, files or a log. Nothing slow belongs there: fetch first, then open
   the transaction.
2. **What must commit together is opened on the same place.** A queue, a
   bucket, files or a once opened on `db` live in the database's file and join
   `db.Tx`. Those opened on `store` have files of their own and join
   `store.Tx`.
3. **Open handles once**, where the program starts, and share them. Names are
   fixed words; what varies, such as a user's id, is a key or a branch:
   `drafts.Under(userID)`.

## Which call

| To                                               | Write                                                                                                                                                                                                                           |
|--------------------------------------------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| read rows, one row, one value                    | `sqldb.All[T](ctx, db, "…", args...)`, `sqldb.One[T](ctx, db, "…", args...)`, `sqldb.Scalar[int64](ctx, db, "…")`                                                                                                               |
| write, or several writes in one commit           | `db.Exec(ctx, "…", args...)`, `db.Batch(ctx, sqldb.SQL("…", value), queue.Adding(job))`                                                                                                                                         |
| a page of any list                               | `page, err := bucket.List(ctx, kv.Limit(50), kv.After(after))`, then `page.Items` and `page.Next`                                                                                                                               |
| follow a query's answer                          | `sqldb.Live[T](db, "…").Changes(ctx, sqldb.Key("id"))`, a loop that waits for the next change                                                                                                                                   |
| write only if what was read still holds          | `tx.ExpectSame(ctx, live, tag)`, the tag from `live.Read(ctx)`                                                                                                                                                                  |
| take an action back later                        | `undo, err := tx.Undoable(ctx, time.Hour)` first in the transaction, then `db.Undo(ctx, undo)`                                                                                                                                  |
| an append-only list a key, numbered              | `log := sqldb.OpenLog[T](db, "edits", sqldb.LogOptions{})`: `log.Append(ctx, key, v)`, `log.AppendIfSeq(ctx, key, v, seq)`, `log.List(ctx, key, sqldb.PageAfter{})`, `log.Tail(ctx, key, after)`                                |
| a copy of another system's list                  | `mirror := sqldb.OpenMirror[T](db, table, sqldb.MirrorOptions{Key: []string{"id"}, Gone: "gone_at"})`: `mirror.Diff(ctx, scope, rows)`, `mirror.Replace(ctx, scope, rows)`                                                      |
| rows that only some may see                      | `sqldb.Visible(table, rule)`, then `.For(viewer)`                                                                                                                                                                               |
| do a thing once for a key                        | `kv.OpenOnce[T](store, name)`, `once.Run(ctx, key, fn, kv.Input(given))`; another input is a `tinystore.ErrConflict`                                                                                                            |
| make a file once, and again when its source does | `files.GetOrCreate(ctx, path, fill, blobs.Input(given))`, where `fill` returns a `blobs.Fill{Data: data}`                                                                                                                       |
| claim a key that must be first                   | `bucket.Create(ctx, key, value)`, `false` when it is taken                                                                                                                                                                      |
| count, limit, spend a budget                     | `kv.OpenCounters(store, name)`, `kv.OpenRateLimit(store, name, kv.Rate(10, time.Minute))`, `kv.OpenQuota(store, name, kv.Window("daily", 100, 24*time.Hour))`                                                                   |
| a job's answer                                   | `return run.Done(result)`, then `queue.Get(ctx, id)` and its `Result`, kept `jobs.KeepDone(d)`, an hour by default                                                                                                              |
| hear of a job that failed for good               | `jobs.OpenQueue[T](store, name, jobs.Attempts(5), jobs.FailedTo(failed))`                                                                                                                                                       |
| wait for a person's answer inside a job          | `jobs.WaitFor[T](ctx, run, "approval", jobs.Timeout(7*24*time.Hour))`, its error returned as it is, answered by `queue.Answer(ctx, id, "approval", value)`                                                                      |
| find by words, or by a vector                    | `search.OpenIndex[T](store, name, search.Fields{"title": 2, "body": 1})`, `index.Set(ctx, id, doc)`, `index.Search(ctx, "red pears")`; a word found nowhere as written is read in its other English forms: `pear` finds `pears` |
| a test's store, with a clock that moves          | `tinystoretest.Open(t, tinystore.Clock(start))`, `tinystoretest.RecordCalls(store, work)`                                                                                                                                       |

## Mistakes

| Wrong                                          | Right                                                                                                              |
|------------------------------------------------|--------------------------------------------------------------------------------------------------------------------|
| editing a migration that ran                   | the next one, `"0002_what_it_does.sql"`; an applied one is never edited                                            |
| `db.Exec(ctx, "…")` inside `db.Tx`             | `tx.Exec(ctx, "…")`                                                                                                |
| an error dropped inside `db.Tx`                | return it; the transaction commits when the function returns nil                                                   |
| reading, then `bucket.Set`                     | `bucket.Update(ctx, key, change)`, or `Set` with `kv.IfVersion(entry.Version)`                                     |
| counting or sending inside `Update`'s function | it runs again when another write came first: compute and return there, act on what `Update` answers                |
| `time.AfterFunc` or cron for later work        | `queue.Add(ctx, job, jobs.Delay(10*time.Minute))`, `jobs.OpenSchedule(store, name, jobs.Cron("0 3 * * *", "UTC"))` |
| a loop of `bucket.Set`, 10,000 keys            | the loop inside `store.Tx`, one commit                                                                             |
| a context without an end for a request         | the request's own: its end stops the read or the wait                                                              |
| `fmt.Sprintf` of a value into SQL              | `?` and the value after the text; `sqldb.List(ids)` for `in ?`                                                     |

## When it fails

An error is a `*tinystore.Error`, its kind asked with `errors.Is(err,
tinystore.ErrConflict)`, `ErrLimit`, `ErrNotFound` or `ErrInvalid`. Its text
names what failed, and for a mistake in the code it has a `Reason` and a `Fix`.
Do what `Fix` says; do not drop the error and go on. `ErrConflict` means that
somebody was first: read again and decide again. Turn off neither durability
nor a table's visible rule to make an error go away.

To see what a store holds: `go run tinyshed.org/tinystore/cmd/tinystore status
./data`, and the same with `sql ./data app "select …"`.

The guides, for what this page leaves out: <https://tinyshed.org/tinystore/docs>.
What each release renamed: <https://tinyshed.org/tinystore/docs/releases>.
