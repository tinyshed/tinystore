package blobs_test

import (
	"bytes"
	"context"
	"errors"
	"slices"
	"testing"
	"testing/fstest"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/blobs"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/sqldb"
)

// contract: DUR-06
func TestFilesOpenedFromADatabaseCommitWithItsRows(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		app := ways.Must(sqldb.Open(ctx, store, "app", sqldb.Migrations(fstest.MapFS{
			"0001_plugins.sql": {Data: []byte("create table plugins (file text primary key) strict")},
		})))
		packages := ways.Must(blobs.OpenFiles(app, "packages"))
		pkg := bytes.Repeat([]byte{7}, 40<<10)
		declined := errors.New("declined")
		err := app.Tx(ctx, func(tx *sqldb.Tx) error {
			if _, err := tx.Exec(ctx, "insert into plugins (file) values ('stripe.js')"); err != nil {
				return err
			}
			if _, err := packages.In(tx).Put(ctx, "stripe.js", bytes.NewReader(pkg)); err != nil {
				return err
			}
			if _, found, err := packages.In(tx).Head(ctx, "stripe.js"); err != nil || !found {
				t.Fatalf("a head inside sees the transaction's own file: %v %v", found, err)
			}
			return declined
		})
		if !errors.Is(err, declined) {
			t.Fatalf("tx %v", err)
		}
		if _, found := ways.Must2(packages.Head(ctx, "stripe.js")); found {
			t.Fatal("a rolled back file is not there")
		}
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error {
			if _, err := tx.Exec(ctx, "insert into plugins (file) values ('stripe.js')"); err != nil {
				return err
			}
			_, err := packages.In(tx).Put(ctx, "stripe.js", bytes.NewReader(pkg))
			return err
		}))
		info, found := ways.Must2(packages.Head(ctx, "stripe.js"))
		if !found || info.Size != int64(len(pkg)) {
			t.Fatalf("committed with its row: %v %v", info, found)
		}
		err = app.Tx(ctx, func(tx *sqldb.Tx) error {
			_, err := packages.In(tx).Upload(ctx, "big.js")
			return err
		})
		if !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("an upload inside a transaction: %v", err)
		}
	})
}

// contract: BLOB-25
func TestAFolderIsListedAndClearedInsideATransactionAsTheTransactionLeftIt(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		app := ways.Must(sqldb.Open(ctx, store, "app", sqldb.Migrations(fstest.MapFS{
			"0001_plugins.sql": {Data: []byte("create table plugins (file text primary key) strict")},
		})))
		packs := ways.Must(blobs.OpenFiles(app, "packs"))
		paths := func(files *blobs.Files) []string {
			found := []string{}
			for _, file := range ways.Must(files.List(ctx)).Files {
				found = append(found, file.Path)
			}
			return found
		}
		svg := func() *bytes.Reader { return bytes.NewReader([]byte("<svg/>")) }
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error {
			brands := packs.Folder("brands").In(tx)
			if _, err := brands.Put(ctx, "icons/youtube.svg", svg()); err != nil {
				return err
			}
			_, err := brands.Put(ctx, "icons/vimeo.svg", svg())
			return err
		}))
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error {
			brands := packs.Folder("brands").In(tx)
			if err := brands.Clear(ctx); err != nil {
				return err
			}
			if left := paths(brands); len(left) != 0 {
				t.Fatalf("a list inside sees the clear: %v", left)
			}
			_, err := brands.Put(ctx, "icons/youtube.svg", svg())
			return err
		}))
		if left := paths(packs); !slices.Equal(left, []string{"brands/icons/youtube.svg"}) {
			t.Fatalf("the folder replaced whole: %v", left)
		}
		declined := errors.New("declined")
		err := app.Tx(ctx, func(tx *sqldb.Tx) error {
			if err := packs.In(tx).Clear(ctx); err != nil {
				return err
			}
			return declined
		})
		if !errors.Is(err, declined) {
			t.Fatalf("tx %v", err)
		}
		if left := paths(packs); !slices.Equal(left, []string{"brands/icons/youtube.svg"}) {
			t.Fatalf("a clear rolls back: %v", left)
		}
	})
}

// contract: BLOB-30
func TestASlotsCommitAndAReserveInsideATransactionCommitWithItsRowsOrRollBack(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		app := ways.Must(sqldb.Open(ctx, store, "app", sqldb.Migrations(fstest.MapFS{
			"0001_uploads.sql": {Data: []byte("create table uploads (path text primary key) strict")},
		})))
		spaces := ways.Must(blobs.OpenFiles(app, "spaces"))
		space := spaces.Folder(42)
		pdf := bytes.Repeat([]byte{7}, 40<<10)
		slot := ways.Must(space.Reserve(ctx, "report.pdf", int64(len(pdf)), 15*time.Minute))
		ways.Must(slot.Put(ctx, bytes.NewReader(pdf)))
		publish := func(tx *sqldb.Tx) error {
			if _, err := slot.In(tx).Commit(ctx); err != nil {
				return err
			}
			_, err := tx.Exec(ctx, "insert into uploads (path) values (?)", slot.Path)
			return err
		}
		rows := func() int64 { return ways.Must(sqldb.Scalar[int64](ctx, app, "select count(*) from uploads")) }
		declined := errors.New("declined")
		err := app.Tx(ctx, func(tx *sqldb.Tx) error {
			if err := publish(tx); err != nil {
				return err
			}
			if _, err := spaces.In(tx).Reserve(ctx, "next.pdf", int64(len(pdf)), 15*time.Minute); err != nil {
				return err
			}
			return declined
		})
		if !errors.Is(err, declined) {
			t.Fatalf("tx %v", err)
		}
		if _, found := ways.Must2(space.Head(ctx, "report.pdf")); found || rows() != 0 {
			t.Fatal("a rolled back commit leaves no file and no row")
		}
		if _, found := ways.Must2(space.Slot(ctx, "report.pdf")); !found {
			t.Fatal("a rolled back commit leaves the slot")
		}
		if _, found := ways.Must2(spaces.Slot(ctx, "next.pdf")); found {
			t.Fatal("a rolled back reserve leaves no slot")
		}

		ways.Must(0, app.Tx(ctx, publish))
		if info, found := ways.Must2(space.Head(ctx, "report.pdf")); !found || info.Size != int64(len(pdf)) || rows() != 1 {
			t.Fatalf("committed with its row: %v %v", info, found)
		}

		// reserved inside a transaction, a slot takes its bytes after it
		var next *blobs.Slot
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error {
			var err error
			next, err = spaces.In(tx).Reserve(ctx, "next.pdf", int64(len(pdf)), 15*time.Minute)
			return err
		}))
		ways.Must(next.Put(ctx, bytes.NewReader(pdf)))
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error { return next.In(tx).Cancel(ctx) }))
		if _, found := ways.Must2(spaces.Slot(ctx, "next.pdf")); found {
			t.Fatal("a cancel commits with the transaction")
		}

		elsewhere := ways.Must(ways.Must(blobs.OpenFiles(store, "spaces")).Reserve(ctx, "a.pdf", 1, 15*time.Minute))
		err = app.Tx(ctx, func(tx *sqldb.Tx) error {
			_, err := elsewhere.In(tx).Commit(ctx)
			return err
		})
		is(t, err, tinystore.ErrInvalid)
	})
}
