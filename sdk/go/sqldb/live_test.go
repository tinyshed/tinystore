package sqldb_test

import (
	"context"
	"encoding/json"
	"io"
	"iter"
	"net"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/sqldb"
)

const pagesTable = `create table pages (
    id    integer primary key,
    space integer not null default 1,
    title text not null,
    open  integer not null default 0
)`

// quiet is long enough for a query opened from a tag to have run once, and to say that nothing came.
const quiet = 300 * time.Millisecond

type Page struct {
	ID    int64
	Title string
}

func pagesApp(t *testing.T, store *tinystore.Store) *sqldb.DB {
	t.Helper()
	migrations := sqldb.MigrationFiles(map[string]string{"0001_pages.sql": pagesTable})
	return ways.Must(sqldb.Open(context.Background(), store, "app", migrations))
}

func tree(db *sqldb.DB) *sqldb.LiveQuery[Page] {
	return sqldb.Live[Page](db, `select id, title from pages where space = ? order by id`, 1)
}

func exec(ctx context.Context, db *sqldb.DB, text string, args ...any) {
	ways.Must(db.Exec(ctx, text, args...))
}

// pulled is a loop over changes a test steps through, which gives up once ctx does.
func pulled[T any](t *testing.T, changes iter.Seq2[sqldb.Change[T], error]) func() sqldb.Change[T] {
	t.Helper()
	next, stop := iter.Pull2(changes)
	t.Cleanup(stop)
	return func() sqldb.Change[T] {
		t.Helper()
		change, err, ok := next()
		if err != nil || !ok {
			t.Fatalf("the changes ended: %v", err)
		}
		return change
	}
}

func patient(t *testing.T) context.Context {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	t.Cleanup(cancel)
	return ctx
}

// contract: SQL-33
func TestALiveReadHasATagThatSaysLaterWhetherItsRowsStand(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := pagesApp(t, store)
		exec(ctx, db, `insert into pages (id, title) values (1, 'Intro')`)
		seen := ways.Must(tree(db).Read(ctx))
		if !slices.Equal(seen.Rows, []Page{{1, "Intro"}}) || len(seen.Tag) != 32 {
			t.Fatalf("seen %+v", seen)
		}
		if !ways.Must(tree(db).IsCurrent(ctx, seen.Tag)) {
			t.Fatal("the answer stands")
		}
		exec(ctx, db, `insert into pages (id, title) values (2, 'Limits')`)
		if ways.Must(tree(db).IsCurrent(ctx, seen.Tag)) {
			t.Fatal("the answer is another")
		}
	})
}

// contract: SQL-34
func TestChangesGiveTheWholeAnswerThenWhatMovedThenGoOnFromATag(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := pagesApp(t, store)
		exec(ctx, db, `insert into pages (id, title) values (1, 'Intro')`)
		next := pulled(t, tree(db).Changes(ctx, sqldb.Key("id")))
		if first := next(); !first.Reset || !slices.Equal(first.Added, []Page{{1, "Intro"}}) {
			t.Fatalf("first %+v", first)
		}

		// while the program holds the first, what commits is one change
		exec(ctx, db, `insert into pages (id, title) values (2, 'New')`)
		exec(ctx, db, `update pages set title = 'Start' where id = 1`)
		moved := next()
		if moved.Reset || !slices.Equal(moved.Added, []Page{{2, "New"}}) || !slices.Equal(moved.Changed, []Page{{1, "Start"}}) {
			t.Fatalf("moved %+v", moved)
		}

		from := make(chan sqldb.Change[Page], 1)
		go func() {
			for change, err := range tree(db).Changes(ctx, sqldb.Key("id"), sqldb.Since(moved.Tag)) {
				if err == nil {
					from <- change
				}
				return
			}
		}()
		select {
		case change := <-from:
			t.Fatalf("the answer it holds stands, and nothing comes: %+v", change)
		case <-time.After(quiet):
		}
		exec(ctx, db, `delete from pages where id = 2`)
		if gone := <-from; gone.Reset || len(gone.Added) > 0 || !slices.Equal(gone.Gone, []any{int64(2)}) {
			t.Fatalf("gone %+v", gone)
		}
		if gone := next(); !slices.Equal(gone.Gone, []any{int64(2)}) {
			t.Fatalf("gone %+v", gone)
		}

		exec(ctx, db, `with recursive n(i) as (select 1000 union all select i + 1 from n where i < 3999)
			insert into pages (id, title) select i, hex(zeroblob(1000)) from n`)
		if grown := next(); len(grown.Added) != 3000 {
			t.Fatalf("a change past one message comes whole: %d", len(grown.Added))
		}
	})
}

// contract: SQL-35
func TestATablesLiveQueryKnowsItsKeyAndAStatementsIsRefusedWithoutOne(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := pagesApp(t, store)
		pages := sqldb.OpenTable[Page](db, "pages").Where(sqldb.Eq{"space": 1})
		next := pulled(t, pages.Live().Changes(ctx))
		next()
		exec(ctx, db, `insert into pages (id, title) values (1, 'Intro')`)
		if added := next(); !slices.Equal(added.Added, []Page{{1, "Intro"}}) {
			t.Fatalf("added %+v", added)
		}
		for _, err := range tree(db).Changes(ctx) {
			is(t, err, tinystore.ErrInvalid)
			if !strings.Contains(err.Error(), "key") {
				t.Fatalf("it names what is missing: %v", err)
			}
		}
	})
}

// contract: SQL-36
func TestATransactionThatExpectsAnAnswerIsAConflictOnceItIsAnother(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		pages := pagesApp(t, store)
		exec(ctx, pages, `insert into pages (id, title) values (1, 'Intro')`)
		seen := ways.Must(tree(pages).Read(ctx))
		expect := func(db *sqldb.DB) error {
			return db.Tx(ctx, func(tx *sqldb.Tx) error {
				if err := tx.ExpectSame(ctx, tree(pages), seen.Tag); err != nil {
					return err
				}
				_, err := tx.Exec(ctx, `update pages set open = 1`)
				return err
			})
		}
		if err := expect(pages); err != nil {
			t.Fatal(err)
		}
		exec(ctx, pages, `update pages set open = 0, title = 'Start'`)
		is(t, expect(pages), tinystore.ErrConflict)
		if ways.Must(sqldb.Scalar[int64](ctx, pages, `select sum(open) from pages`)) != 0 {
			t.Fatal("the transaction rolled back")
		}
		elsewhere := ways.Must(sqldb.Open(ctx, store, "elsewhere"))
		is(t, expect(elsewhere), tinystore.ErrInvalid)
	})
}

func TestTheChangesEndWithTheStore(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		db := pagesApp(t, store)
		first, ended := make(chan struct{}), make(chan error, 1)
		go func() {
			for change, err := range tree(db).Changes(ctx, sqldb.Key("id")) {
				if err != nil {
					ended <- err
					return
				}
				if change.Reset {
					close(first)
				}
			}
			ended <- nil
		}()
		<-first
		if err := store.Close(); err != nil {
			t.Fatal(err)
		}
		select {
		case err := <-ended:
			if err != nil {
				t.Fatal(err)
			}
		case <-ctx.Done():
			t.Fatal("the loop went on past its store")
		}
	})
}

// proxy is a TCP proxy before a server, whose cut ends every connection
// through it as a network does.
type proxy struct {
	net.Listener
	mu    sync.Mutex
	conns []net.Conn
}

func proxied(t *testing.T, server string) *proxy {
	t.Helper()
	p := &proxy{Listener: ways.Must(net.Listen("tcp", "127.0.0.1:0"))}
	t.Cleanup(func() {
		_ = p.Close()
		p.cut()
	})
	go func() {
		for {
			near, err := p.Accept()
			if err != nil {
				return
			}
			far, err := net.Dial("tcp", server)
			if err != nil {
				_ = near.Close()
				continue
			}
			p.mu.Lock()
			p.conns = append(p.conns, near, far)
			p.mu.Unlock()
			pass := func(into, from net.Conn) {
				_, _ = io.Copy(into, from)
				_ = into.Close()
			}
			go pass(far, near)
			go pass(near, far)
		}
	}()
	return p
}

func (p *proxy) cut() {
	p.mu.Lock()
	defer p.mu.Unlock()
	for _, conn := range p.conns {
		_ = conn.Close()
	}
	p.conns = nil
}

// contract: SQL-34
func TestChangesGoOnOverALostConnectionFromTheLastTag(t *testing.T) {
	ways.EachWay(t, func(t *testing.T, way ways.Way) {
		if !way.Token {
			t.Skip("a connection is cut on its way to a remote server")
		}
		ctx := patient(t)
		dir := t.TempDir()
		keeper := way.Open(t, dir)
		defer keeper.Close()
		db := pagesApp(t, keeper)
		var published struct {
			Endpoints []string `json:"endpoints"`
		}
		serve := ways.Must(os.ReadFile(filepath.Join(way.Home(dir), "server", "SERVE")))
		if err := json.Unmarshal(serve, &published); err != nil {
			t.Fatal(err)
		}
		between := proxied(t, ways.Must(url.Parse(published.Endpoints[1])).Host)
		store := ways.Must(tinystore.Connect(ctx, "tcp://"+between.Addr().String(), ways.Token))
		defer store.Close()

		changes := make(chan sqldb.Change[Page])
		go func() {
			defer close(changes)
			for change, err := range tree(ways.Must(sqldb.Open(ctx, store, "app"))).Changes(ctx, sqldb.Key("id")) {
				if err != nil {
					t.Errorf("the changes ended: %v", err)
					return
				}
				changes <- change
			}
		}()
		if first := <-changes; !first.Reset {
			t.Fatalf("first %+v", first)
		}
		time.Sleep(quiet)
		between.cut()
		select {
		case change := <-changes:
			t.Fatalf("the answer it holds stands, and nothing comes: %+v", change)
		case <-time.After(quiet):
		}
		exec(ctx, db, `insert into pages (id, title) values (1, 'Intro')`)
		if added := <-changes; added.Reset || !slices.Equal(added.Added, []Page{{1, "Intro"}}) {
			t.Fatalf("added %+v", added)
		}
	})
}
