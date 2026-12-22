package blobs_test

import (
	"bytes"
	"context"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/blobs"
	"tinyshed.org/tinystore/internal/ways"
)

// Places held for files, as docs/guides/blobs/reservations.md has them,
// through each way a store is reached.

// contract: BLOB-29
func TestASlotTakesExactlyItsSizeAndItsCommitMakesTheBytesPutTheFile(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		about := func(at time.Time, term time.Duration) bool {
			return (time.Until(at) - term).Abs() < time.Minute
		}
		spaces := ways.Must(blobs.OpenFiles(store, "slots")).Folder(42)
		data := pattern(70_000, 7)
		slot := ways.Must(spaces.Reserve(ctx, "report.pdf", int64(len(data)), 15*time.Minute,
			blobs.ContentType("application/pdf"), blobs.Meta(map[string]string{"name": "Report.pdf"}), blobs.TTL(24*time.Hour)))
		if slot.Path != "report.pdf" || slot.Size != int64(len(data)) || slot.ContentType != "application/pdf" ||
			slot.Meta["name"] != "Report.pdf" || !about(slot.Expires, 15*time.Minute) {
			t.Fatalf("slot %+v", slot)
		}
		_, err := slot.Commit(ctx)
		is(t, err, tinystore.ErrInvalid)
		_, err = slot.Put(ctx, bytes.NewReader(pattern(10, 7)))
		is(t, err, tinystore.ErrInvalid)
		ways.Must(slot.Put(ctx, bytes.NewReader(pattern(len(data), 3))))
		put := ways.Must(slot.Put(ctx, bytes.NewReader(data)))
		if _, found := ways.Must2(spaces.Head(ctx, "report.pdf")); found {
			t.Fatal("no reader sees a slot's bytes before its commit")
		}

		info := ways.Must(slot.Commit(ctx))
		if info.ETag != put.ETag || !about(info.Expires, 24*time.Hour) {
			t.Fatalf("committed %+v", info)
		}
		file, found := ways.Must2(spaces.Get(ctx, "report.pdf"))
		if !found || file.ContentType != "application/pdf" || file.Meta["name"] != "Report.pdf" || !bytes.Equal(readAll(t, file), data) {
			t.Fatal("the file is the bytes put, with what the reservation said")
		}
		_ = file.Close()
		_, err = slot.Commit(ctx)
		is(t, err, tinystore.ErrLost)
		_, err = slot.Put(ctx, bytes.NewReader(data))
		is(t, err, tinystore.ErrLost)
		ways.Must(0, slot.Cancel(ctx))
		if _, found := ways.Must2(spaces.Head(ctx, "report.pdf")); !found {
			t.Fatal("a cancel after the commit leaves the file")
		}
	})
}

// contract: BLOB-29
func TestASlotIsFoundAgainByItsPathTakesItsBytesInPiecesAndAPathHoldsOne(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		films := ways.Must(blobs.OpenFiles(store, "found-slots"))
		film := pattern(3<<20+17, 13)
		if _, found := ways.Must2(films.Slot(ctx, "film.mp4")); found {
			t.Fatal("no slot is none")
		}
		ways.Must(films.Reserve(ctx, "film.mp4", int64(len(film)), time.Hour))
		_, err := films.Reserve(ctx, "film.mp4", 1, time.Hour)
		is(t, err, tinystore.ErrConflict)

		slot, found := ways.Must2(films.Slot(ctx, "film.mp4"))
		if !found || slot.Size != int64(len(film)) {
			t.Fatalf("found %v %+v", found, slot)
		}
		upload := ways.Must(slot.Upload(ctx))
		ways.Must(upload.Write(film[:2<<20]))
		ways.Must(upload.Write(film[2<<20:]))
		ways.Must(upload.Commit(ctx))
		if _, found := ways.Must2(films.Head(ctx, "film.mp4")); found {
			t.Fatal("an upload's commit lands in the slot and not at the path")
		}
		ways.Must(slot.Commit(ctx))
		file, _ := ways.Must2(films.Get(ctx, "film.mp4"))
		if !bytes.Equal(readAll(t, file), film) {
			t.Fatal("the file is the pieces, whole")
		}
		_ = file.Close()
		if _, found := ways.Must2(films.Slot(ctx, "film.mp4")); found {
			t.Fatal("a committed slot is none")
		}

		left := ways.Must(films.Reserve(ctx, "left.mp4", int64(len(film)), time.Hour))
		// a reader of unknown length: the slot's size is said for it
		if put := ways.Must(left.Put(ctx, &slow{[][]byte{film[:100_000], film[100_000:]}})); put.Size != int64(len(film)) {
			t.Fatalf("put %+v", put)
		}
		ways.Must(0, left.Cancel(ctx))
		ways.Must(0, left.Cancel(ctx))
		if _, found := ways.Must2(films.Head(ctx, "left.mp4")); found {
			t.Fatal("a cancelled slot leaves no file")
		}
	})
}

// contract: BLOB-26, BLOB-27
func TestMaxFolderSizeBoundsEachFolderItsFilesAndItsSlotsTogether(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		spaces := ways.Must(blobs.OpenFiles(store, "folder-bound", blobs.MaxFolderSize(1<<10)))
		space := spaces.Folder(42)
		ways.Must(space.Put(ctx, "a.bin", bytes.NewReader(pattern(400, 1))))
		slot := ways.Must(space.Reserve(ctx, "2026/b.bin", 600, 15*time.Minute))
		if usage := ways.Must(space.Usage(ctx)); usage != (blobs.Usage{Count: 1, Size: 400, Reserved: 600}) {
			t.Fatalf("usage %+v", usage)
		}
		_, err := space.Reserve(ctx, "c.bin", 25, 15*time.Minute)
		is(t, err, tinystore.ErrLimit)
		_, err = space.Put(ctx, "c.bin", bytes.NewReader(pattern(25, 1)))
		is(t, err, tinystore.ErrLimit)
		ways.Must(spaces.Folder(420).Put(ctx, "c.bin", bytes.NewReader(pattern(1<<10, 1))))
		ways.Must(0, slot.Cancel(ctx))
		ways.Must(space.Put(ctx, "c.bin", bytes.NewReader(pattern(25, 1))))
		if usage := ways.Must(space.Usage(ctx)); usage != (blobs.Usage{Count: 2, Size: 425}) {
			t.Fatalf("usage %+v", usage)
		}
	})
}

func TestAReservationRefusesIfMatchAndSizeBeforeItIsSent(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		files := ways.Must(blobs.OpenFiles(store, "refused"))
		_, err := files.Reserve(ctx, "a", 1, time.Hour, blobs.IfMatch(`"x"`))
		is(t, err, tinystore.ErrInvalid)
		_, err = files.Reserve(ctx, "a", 1, time.Hour, blobs.Size(1))
		is(t, err, tinystore.ErrInvalid)
		_, err = files.Reserve(ctx, "a", -1, time.Hour)
		is(t, err, tinystore.ErrInvalid)
		_, err = files.Reserve(ctx, "a", 1, 0)
		is(t, err, tinystore.ErrInvalid)
		if _, found := ways.Must2(files.Slot(ctx, "a")); found {
			t.Fatal("a refused reservation holds nothing")
		}
	})
}
