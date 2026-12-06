=== plan/api/kv.md
```go
sessions, err := kv.OpenBucket[Session](store, "sessions", kv.Idle(30*24*time.Hour))
codes, err := kv.OpenBucket[int64](store, "login-codes", kv.TTL(15*time.Minute))
seen, err := kv.OpenBucket[struct{}](store, "stripe-events", kv.TTL(7*24*time.Hour))
```

```go
err = sessions.Under(user.ID).Set(ctx, digest(token), Session{User: user.ID, Device: device})
session, found, err := sessions.Under(user.ID).Get(ctx, digest(token))
userID, found, err := codes.Take(ctx, digest(code))
isNew, err := seen.Add(ctx, event.ID)
created, err := sessions.Under(user.ID).Create(ctx, digest(token), session)
err = sessions.Under(user.ID).Expire(ctx, digest(token), time.Hour)
```

```go
entry, found, err := settings.Entry(ctx, "home")  // kv.Entry[T]{Key, Value, Version, ExpiresAt}
if found {
	err = settings.Set(ctx, "home", next, kv.IfVersion(entry.Version)) // tinystore.ErrConflict if it changed
}
```

```go
err = sessions.Under(user.ID).Clear(ctx)
for entry, err := range sessions.Under(user.ID).All(ctx) { … }
more, err := sessions.Under(user.ID).List(ctx, kv.Limit(100), kv.After(page.Next))   // kv.Page[T]{Entries, Next}
```

```go
passwords, err := kv.OpenBucket[string](store, "source-passwords", kv.Encrypted())
err = passwords.Set(ctx, source.ID, "hunter2")
```

```go
passwords, err := kv.OpenBucket[string](db, "source-passwords", kv.Encrypted())
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, `insert into sources (id, url) values (?, ?)`, source.ID, source.URL); err != nil {
		return err
	}
	return passwords.In(tx).Set(ctx, source.ID, password)
})
```

```go
store, err := tinystore.Open(ctx, "data", tinystore.EncryptionKeyFile("/run/secrets/ts.key"))
```

```go
attempts, err := kv.OpenCounters(store, "login-attempts", kv.TTL(15*time.Minute))
n, err := attempts.Add(ctx, clientIP, 1)
hits, err := kv.OpenCounters(store, "page-hits", kv.FlushEvery(time.Second))
```

```go
api, err := kv.OpenRateLimit(store, "api", kv.Rate(100, time.Second), kv.Burst(20))
answer, err := api.Allow(ctx, userID)                   // kv.Allowance{OK, Left, RetryAt}

ai, err := kv.OpenQuota(store, "ai", kv.Window("daily", 100, 24*time.Hour), kv.Window("weekly", 300, 7*24*time.Hour))
used, err := ai.Allow(ctx, userID)                      // used.Windows["weekly"].Left
err = ai.Refund(ctx, userID)
```

```go
charges, err := kv.OpenOnce[Receipt](store, "charges", kv.Keep(24*time.Hour))
receipt, err := charges.Run(ctx, requestID, func(ctx context.Context) (Receipt, error) {
	return pay.Charge(ctx, order, requestID)
})
```

```go
panels, err := kv.OpenOnce[[]Panel](store, "panels", kv.Keep(30*time.Second))
data, err := panels.Run(ctx, "dashboard:"+id, func(ctx context.Context) ([]Panel, error) { return computePanels(ctx, id) })
```

```go
err = store.Tx(ctx, func(tx *tinystore.Tx) error {
	left, _, err := stock.In(tx).Get(ctx, sku)
	if err != nil {
		return err
	}
	if left < 1 {
		return ErrSoldOut // rolls back
	}
	if err := stock.In(tx).Set(ctx, sku, left-1); err != nil {
		return err
	}
	return orders.In(tx).Set(ctx, orderID, order)
})
```

=== plan/api/jobs.md
```go
emails, err := jobs.OpenQueue[Email](store, "emails")
_, err = emails.Add(ctx, Email{To: to, Subject: subject, Body: body})
err = emails.Work(ctx, func(ctx context.Context, email Email, run *jobs.Run) error {
	return smtp.Send(ctx, email)
})
```

```go
reminders, err := jobs.OpenQueue[Reminder](store, "reminders")
emails, err := jobs.OpenQueue[Email](store, "emails", jobs.Attempts(20), jobs.Backoff{Initial: 5 * time.Second, Max: 30 * time.Minute})
refreshes, err := jobs.OpenQueue[Refresh](store, "refreshes", jobs.Concurrency{Total: 8, Group: 2})
telegram, err := jobs.OpenQueue[Message](store, "telegram", jobs.Rate(30, time.Second))
pushes, err := jobs.OpenQueue[Push](store, "pushes", jobs.Dedupe(time.Hour))
```

```go
_, err = reminders.Add(ctx, Reminder{UserID: 42, Text: "Call mom"})          // now
_, err = reminders.Add(ctx, reminder, jobs.At(evening))
_, err = reminders.Add(ctx, reminder, jobs.Delay(time.Hour))
added, err := later.Add(ctx, draft, jobs.ID(fmt.Sprintf("chat:%d:%s", chatID, draft.ID)), jobs.At(nineAM))
_, err = refreshes.Add(ctx, Refresh{Dataset: 3}, jobs.ID("refresh:3"), jobs.Group("db:42"))
```

```go
added, err := later.Add(ctx, draft, jobs.ID(id), jobs.At(nineAM))
err = checks.Set(ctx, "check:"+check.ID, check, jobs.Delay(25*time.Hour))
edited, err := later.Update(ctx, id, draft, jobs.At(tenAM))
cancelled, err := later.Cancel(ctx, id)
```

```go
func remind(ctx context.Context, r Reminder, run *jobs.Run) error {
	return push(ctx, r.UserID, r.Text)
}

func send(ctx context.Context, p Push, run *jobs.Run) error {
	answer, err := provider.Send(ctx, p)
	switch {
	case err != nil:
		return err
	case answer.UnknownToken:
		return run.Fail("the provider no longer knows this token")
	case !answer.RetryAt.IsZero():
		return run.SnoozeUntil(answer.RetryAt)
	}
	return nil
}

workers, ctx := errgroup.WithContext(ctx)
workers.Go(func() error { return reminders.Work(ctx, remind) })   // each returns once ctx ends
workers.Go(func() error { return pushes.Work(ctx, send) })        // and its handlers under way are done
err = workers.Wait()
```

```go
err = probes.Set(ctx, "probe:"+site.ID, Probe{URL: site.URL}, jobs.Every(30*time.Second))
err = digests.Set(ctx, fmt.Sprintf("user:%d", user.ID), Digest{UserID: user.ID}, jobs.Cron("0 20 * * *", user.TimeZone))
_, err = digests.Cancel(ctx, fmt.Sprintf("user:%d", user.ID))

cleanup, err := jobs.OpenSchedule(store, "cleanup", jobs.Cron("10 3 * * *", "Europe/Berlin"))
err = cleanup.Work(ctx, func(ctx context.Context, run *jobs.Run) error {
	return purgeDeletedBefore(ctx, run.At.AddDate(0, 0, -30))
})
last, err := cleanup.Get(ctx)       // last.At, last.LastRun, last.Error
```

```go
job, found, err := videos.Get(ctx, id) // jobs.Job[Video]{ID, Value, State, At, Attempt, Ahead, Progress, …}

for job, err := range videos.Watch(ctx, id) {
	send(job.State, job.Ahead, job.Progress)
}

err = videos.Work(ctx, func(ctx context.Context, v Video, run *jobs.Run) error {
	return transcode(ctx, v, func(done float64) { run.SetProgress(done) })
})

page, err := later.List(ctx, jobs.Prefix(fmt.Sprintf("chat:%d:", chatID)), jobs.Limit(100))   // jobs.Page[T]{Jobs, Next}
failed, err := emails.List(ctx, jobs.Failed)
```

```go
err = agents.Work(ctx, func(ctx context.Context, q Question, run *jobs.Run) error {
	found, err := jobs.Step(ctx, run, "search", func(ctx context.Context) ([]Doc, error) { return search(ctx, q.Text) })
	if err != nil {
		return err
	}
	answer, err := jobs.Step(ctx, run, "answer", func(ctx context.Context) (string, error) { return model.Answer(ctx, q.Text, found) })
	if err != nil {
		return err
	}
	return reply(ctx, q.Chat, answer)
})
```

```go
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, `update notes set body = ? where id = ?`, body, id); err != nil {
		return err
	}
	_, err := indexing.In(tx).Add(ctx, Index{NoteID: id})
	return err
})

err = store.Tx(ctx, func(tx *tinystore.Tx) error {
	for _, member := range members {
		if _, err := pushes.In(tx).Add(ctx, Push{Member: member, Message: message}, jobs.ID(message+":"+member)); err != nil {
			return err
		}
	}
	return nil
})
```

```go
store, err := tinystore.Open(ctx, dir, tinystore.Private(), tinystore.Clock(time.Date(2026, 10, 9, 9, 0, 0, 0, time.UTC)))
reminders, err := jobs.OpenQueue[Reminder](store, "reminders")
_, err = reminders.Add(ctx, reminder, jobs.Delay(time.Hour))
err = reminders.RunDue(ctx, remind)     // nothing is due yet
err = store.Clock().Advance(ctx, time.Hour)
err = reminders.RunDue(ctx, remind)     // runs it
```

```go
err = reminders.Work(ctx, func(ctx context.Context, r Reminder, run *jobs.Run) error {
	if busy {
		return run.Snooze(time.Minute)
	}
	return push(ctx, r.UserID, r.Text)
}, jobs.Concurrency{Total: 4})
```

=== plan/api/sqldb.md
```go
//go:embed migrations/*.sql
var migrations embed.FS

db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(migrations))   // *sqldb.DB
```

```go
mine, err := sqldb.All[Note](ctx, db, `select * from notes where author_id = ? order by created_at desc limit 50`, userID)
note, found, err := sqldb.One[Note](ctx, db, `select * from notes where id = ?`, id)
open, err := sqldb.Scalar[int64](ctx, db, `select count(*) from notes where done = 0`)
done, found, err := sqldb.One[Note](ctx, db, `update notes set done = 1 where id = ? returning *`, id)
for note, err := range sqldb.Each[Note](ctx, db, `select * from notes order by created_at`) {
	…
}
```

```go
type Samples struct {
	TS  []int64
	CPU []*float64 // nil for a NULL
}

cols, err := sqldb.Columns[Samples](ctx, db, `select ts, cpu from samples where host = ? order by ts`, host)
```

```go
result, err := db.Exec(ctx, `update notes set done = 1 where id = ? and author_id = ?`, id, userID)
result, err = db.Exec(ctx, `insert into events (kind, at) values (?, ?)`, kind, store.Now())
// result.Changes, result.LastInsertRowid

statements := []sqldb.Statement{sqldb.SQL(`insert into orders (id, user_id, total) values (?, ?, ?)`, order.ID, userID, order.Total)}
for _, line := range order.Lines {
	statements = append(statements, sqldb.SQL(`insert into order_lines (order_id, sku, qty) values (?, ?, ?)`, order.ID, line.SKU, line.Qty))
}
err = db.Batch(ctx, statements...)
```

  ```go
  _, err := users.Insert(ctx, User{ID: id, Org: org, Email: email})
  var e *tinystore.Error
  if errors.As(err, &e) && e.Kind == tinystore.Conflict && e.Constraint != nil && slices.Contains(e.Constraint.Columns, "email") {
  	return "that email is taken", nil
  }
  ```

```go
notes := sqldb.OpenTable[Note](db, "notes")
note, err := notes.Insert(ctx, Note{ID: uuid.NewV7(), AuthorID: userID, Title: "Buy milk", Tags: []string{"home"}, CreatedAt: store.Now()})
_, err = notes.InsertMany(ctx, drafts)
result, err := notes.Upsert(ctx, note, sqldb.Conflict("id"), sqldb.Update("title", "done"), sqldb.Where(sqldb.Eq{"author_id": userID}))
```

```go
orders := sqldb.OpenTable[Order](db, "orders")

urgent, err := orders.
	Where(sqldb.Eq{"status": "pending", "deleted": false}).
	Where(sqldb.Or(sqldb.SQL("amount >= ?", 1000), sqldb.Eq{"priority": "high"})).
	OrderBy("created_at", sqldb.Desc).
	Limit(50).
	All(ctx)
```

```go
query := orders.Where(sqldb.Eq{"tenant_id": tenantID})
if onlyPaid {
	query = query.Where(sqldb.Eq{"status": "paid"})
}
if minTotal != nil {
	query = query.Where(sqldb.SQL("total >= ?", *minTotal))
}
page, err := query.OrderBy("created_at", sqldb.Desc).Limit(50).All(ctx)
total, err := query.Count(ctx)
```

```go
visible := sqldb.Or(sqldb.Eq{"owner_id": user.ID}, sqldb.Eq{"is_public": true})
shown := sqldb.And(visible, sqldb.SQL("deleted_at is null"))
docs, err := sqldb.OpenTable[Doc](db, "documents").Where(shown).All(ctx)
```

```go
_, err = orders.Where(sqldb.Eq{"status": []string{"pending", "paid"}}).All(ctx)
_, err = orders.Where(sqldb.SQL("total between ? and ?", 100, 5000)).Count(ctx)

_, err = users.Where(sqldb.SQL("meta ->> 'plan' = ?", "pro")).All(ctx)
_, err = notes.Where(sqldb.Has("tags", "urgent")).All(ctx)
_, err = users.Where(sqldb.Eq{"id": id}).Update(ctx, sqldb.Set{"meta": sqldb.SQL("json_set(meta, '$.plan', ?)", plan)})
_, err = posts.Where(sqldb.Eq{"id": id}).Update(ctx, sqldb.Set{"views": sqldb.SQL("views + 1")})

mine, err := sqldb.OpenTable[Order](db, "orders as o").Join("users as u", "u.id = o.user_id").Where(sqldb.Eq{"u.email": email}).All(ctx)
rows, err := sqldb.Select[OrderEmail](
	sqldb.OpenTable[Order](db, "orders as o").LeftJoin("users as u", sqldb.SQL("u.id = o.user_id and u.active = ?", true)),
	"o.id, o.total, u.email",
).All(ctx)
totals, err := sqldb.Select[Total](orders, "user_id, sum(total) as total").GroupBy("user_id").All(ctx)

latest := sqldb.Select[PostTitle](sqldb.OpenTable[Post](db, "posts as p"), "p.id, p.title").
	Where(sqldb.SQL("p.author_id = u.id")).OrderBy("p.id", sqldb.Desc).Limit(3)
authors, err := sqldb.OpenTable[User](db, "users as u").Include("posts", latest).Where(sqldb.Eq{"u.active": true}).All(ctx)

paid := sqldb.Select[struct{}](sqldb.OpenTable[Order](db, "orders as o"), "1").
	Where(sqldb.SQL("o.user_id = u.id")).Where(sqldb.Eq{"o.status": "paid"})
buyers, err := sqldb.OpenTable[User](db, "users as u").Where(sqldb.SQL("exists ?", paid)).All(ctx)

sort, ok := sorts[request.Sort] // map[string]sqldb.Order{"newest": {"created_at", sqldb.Desc}, …}
if !ok {
	sort = sorts["newest"]
}
ordered, err := orders.OrderBy(sort.Column, sort.Direction).Limit(50).All(ctx)

result, err := notes.Where(sqldb.Eq{"id": id, "author_id": userID}).Update(ctx, sqldb.Set{"done": true})   // result.Changes
_, err = notes.Where(sqldb.SQL("created_at < ?", cutoff)).Delete(ctx)
```

```go
newest := orders.Where(sqldb.Eq{"tenant_id": tenantID}).OrderBy("created_at", sqldb.Desc).OrderBy("id", sqldb.Desc)
first, err := newest.List(ctx, sqldb.Limit(50))
second, err := newest.List(ctx, sqldb.Limit(50), sqldb.After(first.Next))   // sqldb.Page[T]{Rows, Next}
```

```go
placed := false
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	left, err := sqldb.Scalar[int64](ctx, tx, `select stock from items where sku = ?`, sku)
	if err != nil || left < 1 {
		return err
	}
	if _, err := tx.Exec(ctx, `update items set stock = stock - 1 where sku = ?`, sku); err != nil {
		return err
	}
	if _, err := sqldb.OpenTable[Order](tx, "orders").Insert(ctx, order); err != nil {
		return err
	}
	if _, err := emails.In(tx).Add(ctx, Email{Order: order.ID, To: user.Email}); err != nil {
		return err
	}
	placed = true
	return nil
})
```

```go
sessions, err := kv.OpenBucket[Session](db, "sessions", kv.Idle(30*24*time.Hour))
emails, err := jobs.OpenQueue[Email](db, "emails", jobs.Attempts(5))
err = emails.Work(ctx, send)
```

```go
hits, err := sqldb.All[Message](ctx, db, `select m.* from messages_fts f join messages m on m.id = f.rowid
	where messages_fts match ? and m.chat_id = ? order by bm25(messages_fts) limit 50`, query, chatID)
```

=== plan/api/blobs.md
```go
avatars, err := blobs.OpenFiles(store, "avatars")   // *blobs.Files
reports, err := blobs.OpenFiles(store, "reports", blobs.TTL(24*time.Hour), blobs.MaxFileSize(2<<30))
```

```go
info, err := avatars.Put(ctx, id+".png", bytes.NewReader(png), blobs.ContentType("image/png"))
avatar, found, err := avatars.Get(ctx, id+".png") // *blobs.StoredFile: io.ReadSeekCloser, io.ReaderAt
defer avatar.Close()
info, found, err = avatars.Head(ctx, id+".png")
err = avatars.Delete(ctx, id+".png")
```

```go
media, err := blobs.OpenFiles(store, "media")

_, err = media.Folder("users", 42).Put(ctx, "photos/1.jpg", photo)
page, err := media.Folder("users", 42).List(ctx, blobs.Prefix("photos/"))   // blobs.Page{Files, Next}
for file, err := range media.Folder("users", 42).All(ctx) { … }
usage, err := media.Folder("users", 42).Usage(ctx)                         // blobs.Usage{Count, Size}
err = media.Folder("users", 42).Clear(ctx)
```

```go
upload, err := reports.Upload(ctx, "2026-10/report.csv", blobs.ContentType("text/csv"))
defer upload.Abort() // does nothing after Commit
_, err = io.Copy(upload, rows)
info, err := upload.Commit(ctx)
```

```go
doc, found, err := docs.Head(ctx, "notes.md")
if found {
	_, err = docs.Put(ctx, "notes.md", strings.NewReader(text), blobs.IfMatch(doc.ETag))   // tinystore.ErrConflict if it changed
}
created, err := docs.Create(ctx, "notes.md", strings.NewReader(text))
```

```go
_, err = docs.Copy(ctx, "notes.md", "notes (copy).md")
_, err = docs.Rename(ctx, "draft.md", "final.md")
_, err = docs.Rename(ctx, "draft.md", "final.md", blobs.IfMatch(final.ETag))
```

```go
_, err = reports.Put(ctx, "report.csv", csv)
_, err = reports.Put(ctx, "report.csv", csv, blobs.TTL(7*24*time.Hour))
err = reports.Expire(ctx, "report.csv", time.Hour)         // ExpireAt(ctx, path, t) for a time
```

```go
file, found, err := avatars.Get(ctx, fmt.Sprintf("%d.png", user.ID))
if !found {
	http.NotFound(w, r)
	return
}
defer file.Close()
w.Header().Set("Content-Type", file.ContentType)
w.Header().Set("ETag", file.ETag)
http.ServeContent(w, r, "", file.LastModified, file) // Range, If-None-Match and If-Modified-Since
```

=== plan/api/records.md
```go
handler := records.NewHandler(store, "api")           // a *records.Handler: a slog.Handler, with Event, Flush and Dropped
log := slog.New(handler)
log.Info("signed in", "user", 42)
log.Warn("slow request", "route", "/notes", "ms", 1200)
log.Error("charge failed", "order", 7, "error", err)

request := log.With("request_id", requestID)
request.Debug("cache miss", "key", key)

handler.Event("signup", "plan", "pro")
```

```go
handler := records.NewHandler(store, "api", console.Level(slog.LevelInfo), console.Format(console.JSON),
	console.Redact(console.Secrets...), records.Keep(30*24*time.Hour))
```

```go
log := slog.New(console.NewHandler("app", console.Redact(console.Secrets...)))
```

```go
audit, err := records.OpenEvents(store, "audit", records.Keep(365*24*time.Hour))   // *records.Events

err = audit.Append(ctx, "role.changed", records.Fields{"user": 42, "role": "admin"})
err = audit.Append(ctx, "role.changed", change, records.At(changedAt), records.Context(records.Fields{"actor": admin.ID}))
err = clicks.AppendMany(ctx, events)   // []records.Event{{Name, Fields, At}}, all or none
```

```go
events, err := records.OpenAllEvents(store)
page, err := events.List(ctx, records.Query{Since: time.Hour, MinLevel: slog.LevelWarn})   // records.Page{Events, Next}
more, err := events.List(ctx, records.Query{Since: time.Hour, MinLevel: slog.LevelWarn, After: page.Next})

for event, err := range events.All(ctx, records.Query{Since: 24 * time.Hour, TraceID: traceID}) { … }
resets, err := events.List(ctx, records.Query{Since: time.Hour, Search: "connection reset"})
mine, err := audit.List(ctx, records.Query{Where: records.Where{"user": 42}, Newest: true, Limit: 50})
```

```go
for batch, err := range events.Tail(ctx, records.Query{Streams: []string{"api"}, MinLevel: slog.LevelWarn}) {
	if err != nil {
		return err
	}
	if batch.Missed > 0 {
		send(map[string]int{"skipped": batch.Missed})
	}
	for _, event := range batch.Events {
		send(event)
	}
}
```

```go
cursor, _, err := shipping.Get(ctx, "cursor")
for {
	batch, err := events.Poll(ctx, cursor) // records.Batch{Events, Cursor, Expired}
	if err != nil || len(batch.Events) == 0 {
		return err
	}
	if batch.Expired > 0 {
		log.Warn("events expired before their copy", "count", batch.Expired)
	}
	if err := warehouse.Insert(ctx, batch.Events); err != nil {
		return err
	}
	cursor = batch.Cursor
	if err := shipping.Set(ctx, "cursor", cursor); err != nil {
		return err
	}
}
```

```go
errors, err := events.Count(ctx, records.Query{Since: time.Hour, MinLevel: slog.LevelError})
routes, err := events.Top(ctx, "route", records.Query{Since: time.Hour, MinLevel: slog.LevelError})
hourly, err := events.Aggregate(ctx, records.Query{Since: 24 * time.Hour, Every: time.Hour, By: []string{"level"}})
latency, err := api.Aggregate(ctx, records.Query{Since: 24 * time.Hour, Names: []string{"request"}, Every: 5 * time.Minute, Stats: []string{"duration"}})
```

```go
streams, err := events.Streams(ctx)         // []records.Stream{{Name, Keep, RetainedFrom, Newest}}
names, err := api.FieldNames(ctx, records.Query{Since: time.Hour})
```

```go
out, err := worker.Lines(ctx)                       // an io.WriteCloser
cmd.Stdout = out
err = cmd.Run()
err = out.Close()                                   // hands over what it holds
```

```go
ctx = records.WithTrace(ctx, traceID, spanID)
handle(ctx, request) // log.InfoContext(ctx, …) and Append(ctx, …) take it
```

```go
damaged, err := events.Damaged(ctx)
for _, damage := range damaged {
	err = events.Drop(ctx, damage)
}
```

=== plan/api/metrics.md
```go
requests, err := metrics.OpenCounter(store, "http_requests_total", metrics.Help("Requests served."))
requests.With("route", "/notes", "status", "200").Inc()

depth, err := metrics.OpenGauge(store, "queue_depth", metrics.Unit("jobs"))
depth.Set(12)
err = metrics.OpenGaugeFunc(store, "open_tickets", func(ctx context.Context) (float64, error) {
	return sqldb.Scalar[float64](ctx, db, `select count(*) from tickets where open`)
})

latency, err := metrics.OpenTimer(store, "http_request_ms", metrics.Buckets(5, 10, 25, 50, 100, 250, 500, 1000))
defer latency.With("route", "/users").Start().Stop()   // records when the function returns
latency.With("route", "/sync").Record(time.Since(started))
```

```go
err = metrics.OpenGaugeFunc(store, "queue_depth", emails.Depth, metrics.Labels{"queue": "emails"})
err = metrics.OpenGaugeFunc(store, "queue_depth", sms.Depth, metrics.Labels{"queue": "sms"})
```

```go
err := metrics.Ingest(ctx, store, metrics.Series{
	Name: "cpu", Kind: metrics.KindGauge, Labels: metrics.Labels{"host": "web-1"},
	Samples: []metrics.Sample{{At: at, Value: 0.42}, {At: later, Value: 0.47}},
})
err = metrics.Ingest(ctx, store, cpu, memory, disk)                                     // all or none
err = metrics.Ingest(ctx, store, metrics.Series{Name: "cpu", Kind: metrics.KindGauge, Labels: labels, Times: times, Values: values})
err = metrics.Ingest(ctx, store, metrics.Series{Name: "signups_total", Kind: metrics.KindCounter, Samples: samples, Keep: 730 * 24 * time.Hour})
```

```go
series, err := metrics.Read(ctx, store, metrics.Query{Name: "cpu", Where: metrics.Where{"host": "web-1"}, Since: time.Hour})
for _, s := range series {
	chart.Line(s.Labels["host"], s.Samples)
}

failing, err := metrics.Read(ctx, store, metrics.Query{Name: "http_requests_total", Since: time.Hour,
	Where: metrics.Where{"status": metrics.OneOf("500", "502"), "env": metrics.Not("dev"), "host": metrics.Prefix("api-")}})
host, err := metrics.Read(ctx, store, metrics.Query{Where: metrics.Where{"host": "web-1"}, Since: 10 * time.Minute})
```

```go
traffic, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "http_requests_total", Since: 24 * time.Hour,
	Every: time.Hour, Op: metrics.Increase, By: []string{"route"}})
total, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "http_requests_total", Since: time.Hour, Every: 5 * time.Minute, Op: metrics.Rate})
p95, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "http_request_ms", Since: time.Hour, Every: 5 * time.Minute, Op: metrics.Percentile(95)})
mean, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "http_request_ms", Since: time.Hour, Op: metrics.Avg, By: []string{"route"}})
```

```go
backlog, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "queue_depth", Since: 24 * time.Hour, Every: time.Hour, Op: metrics.Last})
```

```go
heat, err := metrics.Aggregate(ctx, store, metrics.Query{Name: "http_request_ms_bucket", Since: time.Hour, Every: time.Minute,
	Op: metrics.Increase, By: []string{"le"}})
```

```go
cpu, err := metrics.Latest(ctx, store, metrics.Query{Name: "cpu", Since: 5 * time.Minute})   // []metrics.Point{Name, Labels, At, Value}
```

```go
plan, err := metrics.Explain(ctx, store, metrics.Query{Name: "cpu", Since: 30 * 24 * time.Hour, Every: time.Hour, Op: metrics.Avg})
```

```go
page, err := metrics.Names(ctx, store, metrics.Prefix("http_"))    // metrics.NamePage{Names, Next}
more, err := metrics.Names(ctx, store, metrics.Prefix("http_"), metrics.After(page.Next))
labels, err := metrics.LabelNames(ctx, store, "http_requests_total")
values, err := metrics.LabelValues(ctx, store, "http_requests_total", "route", metrics.Prefix("/api"))

err = metrics.Describe(ctx, store, "cpu", metrics.Description{Unit: "%", Help: "Busy time of a core."})
description, err := metrics.DescriptionOf(ctx, store, "cpu")
```

```go
held, err := metrics.Delete(ctx, store, "cpu", metrics.Labels{"host": "web-1"})

for {
	damaged, err := metrics.Damaged(ctx, store)
	if err != nil || len(damaged) == 0 {
		return err
	}
	for _, series := range damaged {
		if _, err := metrics.Delete(ctx, store, series.Name, series.Labels); err != nil {
			return err
		}
	}
}
```

```go
store, err := tinystore.Open(ctx, dir, tinystore.Private(), tinystore.Background(false),
	tinystore.Clock(time.Date(2026, 10, 11, 9, 0, 0, 0, time.UTC)))
requests.Inc()
err = metrics.Flush(ctx, store)
err = store.Clock().Advance(ctx, 15*time.Second)
```

```go
scraped, err := metrics.IngestPrometheus(ctx, store, response.Body, metrics.Labels{"instance": "db-1"}, metrics.Keep(7*24*time.Hour))
```

=== plan/api/config.md
```go
type Settings struct {
	Port    int      `json:"port"`
	Origins []string `json:"origins"`
	DB      DB       `json:"db"`
	Limits  Limits   `json:"limits"`
	Region  string   `json:"region" config:"required"`
}

type DB struct {
	URL  tinystore.Secret `json:"url" config:"required"`
	Pool int              `json:"pool"`
}

type Limits struct {
	RPS int `json:"rps" config:"live"`
}

config, err := tinystore.OpenConfig(ctx, store, "app",   // *tinystore.Config[Settings]
	Settings{Port: 8080, Origins: []string{"localhost"}, DB: DB{Pool: 10}, Limits: Limits{RPS: 100}},
	tinystore.File("app.yaml"),
	tinystore.File("app.local.yaml", tinystore.Optional()),
	tinystore.Env("APP", tinystore.Var("port", "PORT"), tinystore.Var("db.url", "DATABASE_URL")),
)
```

```go
err = config.Update(ctx, func(s *Settings) { s.Limits.RPS = 200 })
err = config.Update(ctx, func(s *Settings) { s.Limits.RPS = 300 }, tinystore.IfVersion(shown))
err = config.Reset(ctx, "limits.rps")
err = config.ResetAll(ctx)
```

```go
type DB struct {
	URL  tinystore.Secret `json:"url" config:"required"`
	Pool int              `json:"pool"`
}

type Sentry struct {
	DSN tinystore.Secret `json:"dsn"` // empty unless a layer gives it
}

Region string `json:"region" config:"required"` // in Settings
```

```go
type Settings struct {
	Port      int           `json:"port" config:"min=1,max=65535"`
	Level     string        `json:"level" config:"oneof=info debug warn error"`
	Timeout   time.Duration `json:"timeout"`
	Origins   []string      `json:"origins"`
	Peers     []string      `json:"peers"`
	Hosts     []string      `json:"hosts" config:"items=1-20"`
	Upstreams []Upstream    `json:"upstreams" config:"required,items=1-"`
	Workers   int           `json:"workers" config:"required,min=1"`
	Limits    Limits        `json:"limits"` // RPS int `config:"live,min=0"`
}
```

```go
settings := config.Get() // a copy
settings.DB.URL.Reveal()
config.Version()
```

```go
for s := range config.Watch(ctx) {      // until ctx ends
	limiter.SetRate(s.Limits.RPS)
}
```

```go
for _, line := range config.Explain() { // tinystore.Line{Path, Value, From, Over}
	fmt.Println(line)
}
```

```go
config, err := tinystore.OpenConfig(ctx, store, "app", defaults, tinystore.Validate(func(s Settings) error {
	if s.Limits.RPS == 0 {
		return errors.New("limits.rps is 0")
	}
	return nil
}))
```

```go
type Log struct {
	Level string `json:"level" config:"live"`
}

handler := records.NewHandler(store, "api", console.Level(slog.LevelInfo))
settings, err := tinystore.OpenConfig(ctx, store, "log", Log{Level: "info"})
err = settings.Update(ctx, func(l *Log) { l.Level = "debug" })
err = settings.Reset(ctx, "level")
```

=== plan/api/locks.md
```go
invoices, err := locks.OpenLock(store, "invoices", locks.TTL(10*time.Second))   // *locks.Lock

err = invoices.Hold(ctx, invoice.ID, func(ctx context.Context, lease *locks.Lease) error {
	return charge(ctx, invoice, lease.Fence) // ctx ends when the lease is lost
})
err = invoices.Hold(ctx, invoice.ID, work, locks.Wait(30*time.Second))

acquired, err := invoices.TryHold(ctx, invoice.ID, work)
if err == nil && !acquired {
	say("someone is charging it already")
}
```

```go
err = invoices.Hold(ctx, invoice.ID, func(ctx context.Context, lease *locks.Lease) error {
	return ledger.Write(ctx, invoice.ID, state, lease.Fence) // a locks.Fence, compared by Less
})
```

```go
uploads, err := locks.OpenSemaphore(store, "uploads", locks.Limit(3), locks.TTL(30*time.Second))
err = uploads.Hold(ctx, user.ID, func(ctx context.Context, _ *locks.Lease) error {
	return upload(ctx, file)
})
```

=== plan/api/channels.md
```go
messages, err := channels.OpenChannel[Chat](store, "messages")   // *channels.Channel[Chat]
typing, err := channels.OpenChannel[Typing](store, "typing")

err = messages.Under(roomID).Publish(ctx, Chat{From: "ann", Text: "hi"})
err = messages.Publish(ctx, notice)
```

```go
sub, err := messages.Under(roomID).Subscribe(ctx, func(ctx context.Context, m channels.Message[Chat]) error {
	show(m.Value)
	return nil // an error goes to OnError
},
	channels.OnMissed(func(missed channels.Missed) { reloadFromDB() }),
	channels.OnError(func(err error, m channels.Message[Chat]) { report(err) }),
)
err = sub.Stop(ctx)

_, err = messages.Under(region).Subscribe(ctx, onMessage, channels.Recursive())
_, err = messages.Subscribe(ctx, onNotice)

for m, err := range messages.Under(roomID).Each(ctx, channels.OnMissed(onMissed)) {
	if err != nil {
		return err
	}
	if err := save(ctx, m.Value); err != nil {
		return err // leaving the loop ends the subscription
	}
}
```

```go
err = store.Tx(ctx, func(tx *tinystore.Tx) error {
	if err := orders.In(tx).Set(ctx, id, order); err != nil {
		return err
	}
	return events.In(tx).Under(id).Publish(ctx, Created{Kind: "created"})
})
```

=== plan/api/search.md
```go
articles, err := search.OpenIndex[Article](store, "articles", search.Fields{"title": 2, "body": 1})   // *search.Index[Article]
posts, err := search.OpenIndex[Post](store, "posts", search.FieldNames("title", "body"))
notes, err := search.OpenIndex[string](store, "notes")
products, err := search.OpenIndex[Product](store, "products",
	search.Fields{"name": 3, "description": 1},
	search.Filters("category", "owner_id"),
	search.Vectors{Dimensions: 1024},
	search.Hybrid{VectorWeight: 0.5},
)
```

```go
articles, err := search.OpenIndex[Article](store, "articles", search.Fields{"title": 2, "body": 1})                    // before a deploy
articles, err = search.OpenIndex[Article](store, "articles", search.Fields{"title": 5, "body": 1, "description": 1})   // after it
```

```go
articles, err := search.OpenIndex[Article](store, "articles", fields, search.Rebuild(search.Manual))
err = search.Reindex(ctx, store, "articles", search.Fields{"title": 2, "body": 1, "description": 1})

err = articles.Ready(ctx)
status, err := articles.Status(ctx) // search.Status{State: search.Rebuilding, Done: 0.42}
```

```go
dropped, err := search.Drop(ctx, store, "posts")
indexes, err := search.List(ctx, store)   // []search.Listed{{Name, Documents, Vectors, Opened, Status}}
```

```go
err = articles.Set(ctx, "a-17", Article{Title: "Хлеб на закваске", Body: "…"})
err = products.Set(ctx, "p-3", product, search.Vector(embedding))  // []float32
err = products.Set(ctx, "p-4", draft, search.NoVector())
err = articles.Delete(ctx, "a-17")
article, found, err := articles.Get(ctx, "a-17")
err = articles.SetMany(ctx, []search.Doc[Article]{{ID: "a-1", Value: first}, {ID: "a-2", Value: second}})
```

```go
result, err := articles.Search(ctx, "как испечь хлеб")                     // search.Result[Article]{Hits, Corrected}
result, err = products.Search(ctx, "red shoes", search.Vector(q))
result, err = products.SearchVector(ctx, q)
result, err = articles.Search(ctx, "хлеб", search.Limit(20), search.Offset(20))
result, err = products.Search(ctx, "red shoes", search.Where{"owner_id": 42})

for _, hit := range result.Hits {
	show(hit.ID, hit.Value.Title)
}
```

```go
result, err := products.Search(ctx, "red shoes", search.Vector(q))
result, err = products.Search(ctx, "red shoes", search.Vector(q), search.Hybrid{VectorWeight: 0.7})
result, err = products.Search(ctx, "red shoes", search.Vector(q), search.Hybrid{Rerank: true})
```

```go
products, err := search.OpenIndex[Product](store, "products", fields, search.Vectors{Dimensions: 1024})
catalog, err := search.OpenIndex[Product](store, "catalog", fields, search.Vectors{Dimensions: 1024, Recall: 0.95})
```

```go
products, err := search.OpenIndex[Product](store, "products", fields, search.Filters("category", "owner_id", "price", "tags"))

result, err := products.Search(ctx, "red shoes", search.Where{"owner_id": 42})
result, err = products.Search(ctx, "red shoes", search.Where{"category": []string{"shoes", "boots"}, "price": search.Range{Gte: 10, Lt: 100}})
result, err = products.SearchVector(ctx, q, search.Or(search.Where{"category": "boots"}, search.Where{"tags": "sale"}))
result, err = products.Search(ctx, "red shoes", search.Where{"category": nil})
```

```go
db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(migrations))
articles, err := search.OpenIndex[Article](db, "articles_search", search.Table("articles"),
	search.Fields{"title": 2, "body": 1}, search.Filters("category", "done"))
err = articles.Ready(ctx)

_, err = db.Exec(ctx, `update articles set title = ? where id = ?`, "Новый заголовок", 42)
result, err := articles.Search(ctx, "новый заголовок")
err = db.Tx(ctx, func(tx *sqldb.Tx) error {
	if _, err := tx.Exec(ctx, `insert into articles (id, title) values (?, ?)`, 7, "inside"); err != nil {
		return err
	}
	_, err := articles.In(tx).Search(ctx, "inside") // sees the insert
	return err
})

products, err := search.OpenIndex[Product](db, "products_search", search.Table("products"),
	search.Fields{"name": 3, "description": 1}, search.Vectors{Column: "embedding", Dimensions: 1024})
dropped, err := search.Drop(ctx, db, "products_search")
```

=== plan/api/backup.md
```go
backup, err := store.Backup(ctx, "backup-2026-10-13.zip") // tinystore.Backup{Files, Bytes, KeyLeftOut}
_, err = store.Backup(ctx, "full.zip", tinystore.Include("secret.key"), tinystore.IncludeEncryptionKey())
```

