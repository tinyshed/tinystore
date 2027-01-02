package blobs

import (
	"context"
	"io"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Slot is a place held for a file, as Reserve takes it and Files.Slot finds
// it again: its bytes go in with Put or Upload, and Commit makes them the
// file. Once its hold ran out its place is anyone's, and its Put and Commit
// are tinystore.ErrLost.
type Slot struct {
	// Path is the file's path within the folder it was reserved in.
	Path string
	// Size is what its body is exactly.
	Size        int64
	ContentType string
	Meta        map[string]string
	// Expires is when its hold runs out.
	Expires time.Time
	TxSlot
	// files are those it was reserved from, outside any transaction
	files *Files
}

// TxSlot is what a slot can do inside a transaction of its database too, from
// In. Every Slot has its Commit and its Cancel.
type TxSlot struct {
	// from are the files as the slot ends in them: the transaction's, or those
	// it was reserved from
	from *TxFiles
	held landing
}

// landing is a write whose bytes land in a slot rather than at its path: it
// says the slot's id and size and nothing more, since Reserve took the rest.
type landing struct {
	path     string
	id, size uint64
}

func (l landing) write(w *wire.BlobsWrite) { w.Slot, w.Size = &l.id, &l.size }

// Reserve holds the place of a file of size bytes, for as long as hold,
// before a byte of it comes: its size counts toward MaxSize and MaxFolderSize
// at once, its bytes land in the slot, and the slot's Commit makes them the
// file, with the ContentType, the Meta and the TTL given here, the TTL
// counted from the commit. One past a ceiling is tinystore.ErrLimit, and a
// path that holds a slot already tinystore.ErrConflict.
//
//	slot, err := files.Reserve(ctx, "report.pdf", size, 15*time.Minute, blobs.ContentType("application/pdf"))
//	_, err = slot.Put(ctx, r.Body) // no reader sees it yet
//	info, err := slot.Commit(ctx)
func (f *TxFiles) Reserve(ctx context.Context, path string, size int64, hold time.Duration, opts ...WriteOption) (*Slot, error) {
	var given wire.BlobsWrite
	for _, opt := range opts {
		opt.write(&given)
	}
	if given.IfMatch != nil {
		return nil, core.Errorf(core.Invalid, "files %s: a reservation with IfMatch: its commit replaces what the path holds", f.name)
	}
	if given.Size != nil {
		return nil, core.Errorf(core.Invalid, "files %s: a reservation with Size: its size is its own argument", f.name)
	}
	if size < 0 {
		return nil, core.Errorf(core.Invalid, "files %s: a reservation of %d bytes", f.name, size)
	}
	held, err := core.Millis(hold, "files "+f.name+": a reservation's hold")
	if err != nil {
		return nil, err
	}
	answer, err := f.call(ctx, wire.MethodBlobsReserve, func(handle uint64) []byte {
		return wire.Encode(&wire.BlobsReserve{
			Handle: handle, Folder: f.folder, Path: path, Size: uint64(size), Hold: held,
			ContentType: given.ContentType, Meta: given.Meta, Ttl: given.Ttl,
		})
	}, core.Writing)
	if err != nil {
		return nil, err
	}
	var slot wire.BlobsSlot
	if err := core.Decode(answer, &slot); err != nil {
		return nil, err
	}
	return f.slotOf(slot), nil
}

// Slot is the slot that holds the path, found again after a restart too, and
// whether there is one: a slot whose hold ran out is none.
func (f *Files) Slot(ctx context.Context, path string) (*Slot, bool, error) {
	answer, err := f.call(ctx, wire.MethodBlobsSlot, func(handle uint64) []byte {
		return wire.Encode(&wire.BlobsAt{Handle: handle, Folder: f.folder, Path: path})
	}, core.Reading)
	if err != nil {
		return nil, false, err
	}
	var found wire.BlobsSlotFound
	if err := core.Decode(answer, &found); err != nil || found.Slot == nil {
		return nil, false, err
	}
	return f.slotOf(*found.Slot), true, nil
}

func (f *TxFiles) slotOf(slot wire.BlobsSlot) *Slot {
	files := f.around()
	out := &Slot{
		Path: slot.Path, Size: int64(slot.Size), ContentType: slot.ContentType, Expires: core.Moment(slot.Expires),
		TxSlot: TxSlot{from: &files.TxFiles, held: landing{path: slot.Path, id: slot.Id, size: slot.Size}}, files: files,
	}
	if slot.Meta != nil {
		out.Meta = *slot.Meta
	}
	return out
}

// around is the same files outside a transaction: a slot reserved inside one
// takes its bytes after it.
func (f *TxFiles) around() *Files {
	out := *f
	if f.inside {
		out.via, out.inside = f.home.Via(), false
	}
	return &Files{out}
}

// Put lands the file's bytes in the place held, over any put before, and
// says what the commit publishes; no reader sees them until then. A body
// that is not the slot's size is tinystore.ErrInvalid and leaves the slot as
// it was.
func (s *Slot) Put(ctx context.Context, body io.Reader) (FileInfo, error) {
	return s.files.Put(ctx, s.held.path, body, s.held)
}

// Upload begins the file's bytes a piece at a time: they land in the slot at
// the upload's Commit, and the slot's own Commit makes them the file.
func (s *Slot) Upload(ctx context.Context) (*Upload, error) {
	return s.files.Upload(ctx, s.held.path, s.held)
}

// Commit makes the bytes put the file, replacing what the path held. It
// never fails for room, which was held; without bytes it is
// tinystore.ErrInvalid and the slot stays. Inside a transaction the file is
// there once it commits.
func (s *TxSlot) Commit(ctx context.Context) (FileInfo, error) {
	answer, err := s.from.askSlot(ctx, wire.MethodBlobsCommit, s.held)
	if err != nil {
		return FileInfo{}, err
	}
	var info wire.BlobsInfo
	err = core.Decode(answer, &info)
	return infoOf(info), err
}

// Cancel gives the place back and lets the bytes put go; a slot that ended
// already is not an error.
func (s *TxSlot) Cancel(ctx context.Context) error {
	_, err := s.from.askSlot(ctx, wire.MethodBlobsCancel, s.held)
	return err
}

// In is the slot inside a transaction of the database that keeps its files:
// its Commit makes the file with the transaction's rows, or not at all. One
// kept elsewhere is refused at its first call.
//
//	err := db.Tx(ctx, func(tx *sqldb.Tx) error {
//		if _, err := slot.In(tx).Commit(ctx); err != nil {
//			return err
//		}
//		_, err := tx.Exec(ctx, "insert into uploads (path) values (?)", slot.Path)
//		return err
//	})
func (s *Slot) In(tx tinystore.InTx) *TxSlot { return &TxSlot{from: s.files.In(tx), held: s.held} }

// askSlot makes a call that names a slot and nothing more.
func (f *TxFiles) askSlot(ctx context.Context, method uint16, held landing) ([]byte, error) {
	return f.call(ctx, method, func(handle uint64) []byte {
		return wire.Encode(&wire.BlobsSlotAt{Handle: handle, Folder: f.folder, Path: held.path, Id: held.id})
	}, core.Writing)
}
