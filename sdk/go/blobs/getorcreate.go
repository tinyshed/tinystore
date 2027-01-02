package blobs

import (
	"bytes"
	"context"
	"io"
	"os"
	"time"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Fill is what a GetOrCreate's function gives: the file's bytes, whole, as a
// reader, or in a file of this machine, one of the three, and the type and
// the meta it is written with in place of the call's.
type Fill struct {
	Data []byte
	// Reader is read to its end as it is written, a piece at a time.
	Reader io.Reader
	// Path is a file of this machine, opened and read as it is written.
	Path        string
	ContentType string
	Meta        map[string]string
	// NoCache gives the file to this call and to those that waited for it, and
	// writes it nowhere: an older file at the path stays, and the next call
	// runs its function again. For a stand-in made while what makes the real
	// one is down. It travels whole, so it is held in memory here and in the
	// store.
	NoCache bool
}

type timeout time.Duration

// Timeout is how long a GetOrCreate holds its path while its function runs: 10
// minutes unless said. A function still running then has lost the path, and
// another call may run its own.
func Timeout(d time.Duration) timeout { return timeout(d) }

// write keeps nothing in a write: a GetOrCreate reads it from its options.
func (timeout) write(*wire.BlobsWrite) {}

type input struct{ value any }

// Input is what a GetOrCreate makes its file from: its source, its style, the
// version of the code that makes it. A digest of its JSON is kept beside the
// file, and a call with another input makes the file again, as it does over
// one put by hand or made without an input. The order of a map's keys does not
// matter, and a []byte is the list of its numbers.
func Input(value any) input { return input{value} }

func (input) write(*wire.BlobsWrite) {}

type serveStale struct{}

// ServeStale has a GetOrCreate give a file made from another input at once,
// its Stale true, while one call's function makes the new one in the
// background, on a context that the caller's cancel does not reach. It needs
// an Input.
func ServeStale() serveStale { return serveStale{} }

func (serveStale) write(*wire.BlobsWrite) {}

type backoff time.Duration

// Backoff is how long after a failed GetOrCreate its input is not built again:
// until then each call with it fails with the kept error and runs nothing,
// after a restart too. The next call runs its own function unless it is given.
func Backoff(d time.Duration) backoff { return backoff(d) }

func (backoff) write(*wire.BlobsWrite) {}

// claimOf is a getOrCreate's claim of path as its options ask it.
func (f *Files) claimOf(path string, opts []WriteOption) (wire.BlobsClaim, error) {
	claim := wire.BlobsClaim{Folder: f.folder, Path: path}
	what := "files " + f.name + ": a getOrCreate's "
	for _, opt := range opts {
		switch o := opt.(type) {
		case timeout:
			ms, err := core.Millis(time.Duration(o), what+"timeout")
			if err != nil {
				return claim, err
			}
			claim.Timeout = &ms
		case backoff:
			ms, err := core.Millis(time.Duration(o), what+"backoff")
			if err != nil {
				return claim, err
			}
			claim.Backoff = &ms
		case input:
			text, err := core.InputJSON(o.value, "files "+f.name+": "+path)
			if err != nil {
				return claim, err
			}
			claim.Input = &text
		case serveStale:
			claim.ServeStale = true
		}
	}
	return claim, nil
}

// GetOrCreate is the file at path, or, on a miss, the one fn makes, written
// with the call's ContentType, Meta and TTL unless the Fill says its own.
//
//	page, err := pages.GetOrCreate(ctx, hash+".pdf", func(ctx context.Context) (blobs.Fill, error) {
//		pdf, err := convert(ctx, doc)
//		return blobs.Fill{Data: pdf, ContentType: "application/pdf"}, err
//	})
//
//	pdf, err := pdfs.GetOrCreate(ctx, "book/42.pdf", build,
//		blobs.Input([]any{pages, style, 30}), blobs.ServeStale(), blobs.Backoff(10*time.Minute))
//
// While one call runs fn, every other GetOrCreate of the path, in this
// process or another of the store's clients, waits for it and gets the file
// it wrote. The call holds the path while fn runs, up to its Timeout; what fn
// gives lands only while it still does. A Put of the path meanwhile wins, and
// the calls get the put's file, unless they have an Input, which it is not
// known to be made from; a Delete drops what fn gave, and one of the calls
// runs it again, so fn may run more than once. An error of fn is the caller's
// own and the answer of every call that waited for it, a store error of its
// kind and any other Conflict with its text; the next call runs fn again,
// unless Backoff keeps the failure. A connection lost while fn runs loses
// the path, and the call asks again on the next connection.
//
// fn's ctx ends with the call's, and once fn's Timeout is over, the store
// closes or the connection is lost: what fn makes then lands nowhere, and the
// calls that waited ask again. A run behind a stale file outlives its call, and
// ends with the other three.
func (f *Files) GetOrCreate(ctx context.Context, path string, fn func(ctx context.Context) (Fill, error), opts ...WriteOption) (*StoredFile, error) {
	claim, err := f.claimOf(path, opts)
	if err != nil {
		return nil, err
	}
	for {
		file, again, err := f.getOrCreateOnce(ctx, claim, fn, opts)
		if err != nil || !again {
			return file, err
		}
	}
}

// getOrCreateOnce asks for the path once on a connection: the file there,
// or the run handed over and what it wrote. It says to ask again when the
// run's write was dropped, the file it wrote went, or the connection was lost.
func (f *Files) getOrCreateOnce(ctx context.Context, claim wire.BlobsClaim, fn func(ctx context.Context) (Fill, error), opts []WriteOption) (*StoredFile, bool, error) {
	c, err := f.store.Link.Connection(ctx)
	if err != nil {
		return nil, false, err
	}
	handle, err := core.HandleOn(ctx, c, f.opener)
	if lost, _ := core.IsConnectionLost(err); lost {
		return nil, true, nil
	}
	if err != nil {
		return nil, false, err
	}
	claim.Handle = handle
	stream, err := c.Session.Open(ctx, wire.MethodBlobsGetOrCreate, wire.Encode(&claim), false)
	if err != nil {
		if lost, _ := core.IsConnectionLost(err); lost {
			return nil, true, nil
		}
		return nil, false, err
	}
	first, err := stream.Next(ctx)
	if err != nil {
		stream.Cancel()
		if lost, _ := core.IsConnectionLost(err); lost {
			return nil, true, nil
		}
		return nil, false, err
	}
	var filled wire.BlobsFilled
	if err := core.Decode(first.Body, &filled); err != nil {
		stream.Cancel()
		return nil, false, err
	}
	if first.End || filled.Refresh {
		if filled.Info == nil {
			stream.Cancel()
			return nil, false, core.Errorf(core.Protocol, "files %s: a getOrCreate ended without its file", f.name)
		}
		file := f.stored(ctx, claim.Path, *filled.Info, filled.Bytes)
		file.Stale = filled.Stale
		if filled.Refresh {
			// its error is no caller's: the store keeps the old file, and the failure as Backoff says
			go func() { _, _, _ = f.run(context.WithoutCancel(ctx), c, stream, claim, fn, opts) }()
		}
		return file, false, nil
	}
	given, landed, err := f.run(ctx, c, stream, claim, fn, opts)
	if lost, _ := core.IsConnectionLost(err); lost {
		return nil, true, nil
	}
	if err != nil || given != nil {
		return given, false, err
	}
	if !landed {
		return nil, true, nil
	}
	file, found, err := f.Get(ctx, claim.Path)
	return file, err == nil && !found, err
}

// run runs fn for the run handed over on stream, writes what it gave on
// the stream's connection naming the stream, and ends the run with its last
// DATA: none, or the failure every waiting call then gets. It says whether
// the write landed, or gives the file fn said not to keep.
func (f *Files) run(ctx context.Context, c *core.Connection, stream *core.Stream, claim wire.BlobsClaim, fn func(ctx context.Context) (Fill, error), opts []WriteOption) (*StoredFile, bool, error) {
	// what fn gave may still read under its ctx as it is written
	building, over := stopping(ctx, stream, claim)
	defer over()
	fill, err := fn(building)
	if err != nil && building.Err() != nil {
		return nil, false, stoppedWith(ctx, stream, err)
	}
	var given *StoredFile
	var written *wire.BlobsInfo
	if err == nil {
		if fill.NoCache {
			given, err = f.give(ctx, c, stream.ID, claim, fill, opts)
		} else {
			written, err = f.land(ctx, c, stream.ID, claim, fill, opts)
		}
		if err == nil {
			return given, written != nil, ended(ctx, stream, nil)
		}
		if lost, _ := core.IsConnectionLost(err); lost {
			stream.Cancel()
			return nil, false, err
		}
	}
	code := string(core.KindOf(err))
	if code == "" {
		code = string(core.Conflict)
	}
	// fn's own error, or the write's, is the one to give
	_ = ended(ctx, stream, &wire.Failure{Code: code, Message: err.Error()})
	return nil, false, err
}

// buildTimeout is how long a call holds its path while its function runs,
// unless its Timeout says.
const buildTimeout = 10 * time.Minute

// stopping is ctx for the function of a run handed over on stream, which ends
// too once the run's time is over or its stream ended, as a store's close and
// a lost connection end it. Its cause says which.
func stopping(ctx context.Context, stream *core.Stream, claim wire.BlobsClaim) (context.Context, context.CancelFunc) {
	timeout := buildTimeout
	if claim.Timeout != nil {
		timeout = time.Duration(*claim.Timeout) * time.Millisecond
	}
	late := core.Errorf(core.Cancelled, "a getOrCreate's function ran past its timeout of %s", timeout)
	timed, over := context.WithTimeoutCause(ctx, timeout, late)
	stopped, stop := context.WithCancelCause(timed)
	go func() {
		select {
		case <-stream.Ended():
			stop(core.Errorf(core.Closed, "the store closed or the connection was lost while a getOrCreate's function ran"))
		case <-stopped.Done():
		}
	}()
	return stopped, func() { stop(nil); over() }
}

// stoppedWith is what a run ends with whose function was told to stop and gave
// err: the lost connection, which has the call ask again, or err. The run goes
// back, and is no failure of the file.
func stoppedWith(ctx context.Context, stream *core.Stream, err error) error {
	if stream.Finished() {
		if _, failure := stream.Next(ctx); failure != nil {
			if lost, _ := core.IsConnectionLost(failure); lost {
				return failure
			}
		}
	}
	stream.Cancel()
	return err
}

// writing is the write of what fn gave, naming the run's stream in fill, and
// its bytes with how many they are, less than 0 for a reader's.
func (f *Files) writing(run uint32, claim wire.BlobsClaim, fill Fill, opts []WriteOption) (wire.BlobsWrite, io.ReadCloser, int, error) {
	stream := uint64(run)
	message := wire.BlobsWrite{Handle: claim.Handle, Folder: claim.Folder, Path: claim.Path, Fill: &stream}
	for _, opt := range opts {
		opt.write(&message)
	}
	if fill.ContentType != "" {
		message.ContentType = &fill.ContentType
	}
	if fill.Meta != nil {
		message.Meta = &fill.Meta
	}
	switch {
	case fill.Reader != nil:
		return message, io.NopCloser(fill.Reader), -1, nil
	case fill.Path != "":
		file, err := os.Open(fill.Path)
		if err != nil {
			return message, nil, 0, core.Wrap(core.Invalid, err, "files %s: %s: the file a getOrCreate's function gave", f.name, claim.Path)
		}
		return message, file, -1, nil
	}
	return message, io.NopCloser(bytes.NewReader(fill.Data)), len(fill.Data), nil
}

// give hands a file not to be kept to the calls that wait for the run, and
// gives it to this one.
func (f *Files) give(ctx context.Context, c *core.Connection, run uint32, claim wire.BlobsClaim, fill Fill, opts []WriteOption) (*StoredFile, error) {
	message, body, _, err := f.writing(run, claim, fill, opts)
	if err != nil {
		return nil, err
	}
	defer body.Close()
	whole, err := io.ReadAll(body)
	if err != nil {
		return nil, err
	}
	message.Uncached = true
	info, err := put(ctx, c, message, whole)
	if err != nil {
		return nil, err
	}
	return f.stored(ctx, claim.Path, *info, whole), nil
}

// land writes what fn gave on connection c, as a put when it fits a piece,
// else as an upload, naming the run's stream in fill.
func (f *Files) land(ctx context.Context, c *core.Connection, run uint32, claim wire.BlobsClaim, fill Fill, opts []WriteOption) (*wire.BlobsInfo, error) {
	message, body, known, err := f.writing(run, claim, fill, opts)
	if err != nil {
		return nil, err
	}
	defer body.Close()
	piece := core.Piece(c)
	if known >= 0 && known <= piece {
		return put(ctx, c, message, fill.Data)
	}
	upload, err := c.Session.Open(ctx, wire.MethodBlobsUpload, wire.Encode(&message), false)
	if err != nil {
		return nil, err
	}
	return uploaded(ctx, upload, body, piece, false)
}

// ended sends a run's last DATA and waits for the server's end; a stream
// that could not end so, its context gone, is cancelled, which lets the
// claim go rather than hold it until the connection ends.
func ended(ctx context.Context, stream *core.Stream, failure *wire.Failure) error {
	err := stream.Send(ctx, wire.Encode(&wire.BlobsFilled{Failure: failure}), true)
	if err == nil {
		_, err = stream.Next(ctx)
	}
	if err != nil {
		stream.Cancel()
	}
	return err
}

// stored is the file a getOrCreate's answer found, as Get makes it from a get's.
func (f *Files) stored(ctx context.Context, path string, info wire.BlobsInfo, whole []byte) *StoredFile {
	stored := &StoredFile{FileInfo: infoOf(info), ctx: context.WithoutCancel(ctx)}
	etag := stored.ETag
	stored.reader = func(ctx context.Context, offset, length int64) (*reading, error) {
		return f.read(ctx, path, etag, offset, length)
	}
	if int64(len(whole)) == stored.Size {
		stored.whole = whole
	}
	return stored
}
