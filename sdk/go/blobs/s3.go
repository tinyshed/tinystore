package blobs

import (
	"context"
	"fmt"
	"hash/maphash"
	"log/slog"
	"strconv"
	"time"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Addressing is where a request names its bucket. The bucket is the same
// either way, so a set may change it from one open to the next.
type Addressing string

const (
	// PathAddressing names it in the path, https://host/bucket/key: the default.
	PathAddressing Addressing = "path"
	// VirtualAddressing names it in the host, https://bucket.host/key, which
	// some services ask for before a browser may use a link.
	VirtualAddressing Addressing = "virtual"
)

// Bucket is a bucket of S3, or of a service that speaks as it does: R2,
// Yandex Object Storage, MinIO. A set of files remembers which one it lies in
// and never its keys, which printing a Bucket does not show.
type Bucket struct {
	// Endpoint is the service's address without the bucket in it,
	// https://s3.eu-west-1.amazonaws.com.
	Endpoint string
	// Addressing is where requests and links name the bucket, PathAddressing when "".
	Addressing Addressing
	// Region is the one requests are signed for, us-east-1 when "".
	Region string
	Name   string
	// Prefix is what every object's key starts with, prod/, so that several
	// stores share a bucket.
	Prefix    string
	AccessKey string
	SecretKey string
	// Keep is how long an object stays once no file names it, for the backups
	// that do: 7 days when 0.
	Keep time.Duration
	// Adopt takes the prefix over from the store that wrote it first, for one
	// restored in its place.
	Adopt bool
}

// String is the bucket without its keys.
func (b Bucket) String() string {
	return fmt.Sprintf("blobs.Bucket{Endpoint: %q, Addressing: %q, Region: %q, Name: %q, Prefix: %q, Keep: %s, Adopt: %t}",
		b.Endpoint, b.Addressing, b.Region, b.Name, b.Prefix, b.Keep, b.Adopt)
}

// GoString is String, so that %#v shows no key either.
func (b Bucket) GoString() string { return b.String() }

// LogValue is String, since a handler that writes JSON asks for neither.
func (b Bucket) LogValue() slog.Value { return slog.StringValue(b.String()) }

// s3 keeps its bucket behind a pointer: fmt calls no String on a field it
// cannot reach, and would print the keys of one kept by value.
type s3 struct{ bucket *Bucket }

// S3 keeps the files' bytes in a bucket, their rows in the store as ever. A
// set that holds files on the store's disk takes no bucket, and one of
// another is tinystore.ErrConflict.
func S3(bucket Bucket) s3 { return s3{&bucket} }

func (s s3) open(o *openOptions) { o.s3 = s.bucket }

// message is the bucket as the open of the set `name` carries it.
func (b *Bucket) message(name string) (*wire.BlobsS3, error) {
	out := &wire.BlobsS3{
		Endpoint: b.Endpoint, Bucket: b.Name, Region: b.Region, Prefix: b.Prefix,
		AccessKey: b.AccessKey, SecretKey: b.SecretKey, Adopt: b.Adopt,
	}
	if b.Addressing != "" {
		addressing := string(b.Addressing)
		out.Addressing = &addressing
	}
	if b.Keep != 0 {
		keep, err := core.Millis(b.Keep, "files "+name+": a bucket's Keep")
		if err != nil {
			return nil, err
		}
		out.Keep = &keep
	}
	return out, nil
}

var keySeed = maphash.MakeSeed()

// keptBy is what a database keeps the set's opener by, its open's bytes: a
// map's keys are printed with the database, so a hash of this process's own
// stands where a bucket's keys do.
func keptBy(open wire.BlobsOpen) []byte {
	if open.S3 != nil {
		bucket := *open.S3
		hash := maphash.String(keySeed, bucket.AccessKey+"\x00"+bucket.SecretKey)
		bucket.AccessKey, bucket.SecretKey = strconv.FormatUint(hash, 16), ""
		open.S3 = &bucket
	}
	return wire.Encode(&open)
}

// LinkOption is what an address of a file says besides how long it works.
type LinkOption interface{ link(*wire.BlobsLink) }

type download string

// Download has a browser save the file under a name, rather than show it.
func Download(name string) download { return download(name) }

func (d download) link(l *wire.BlobsLink) { s := string(d); l.Download = &s }

// Link is an address that reads the file straight from the set's bucket until
// its ttl ends, 7 days at most, whoever has it, and whether there is a file.
// Files on the store's disk have none: tinystore.ErrInvalid.
//
//	url, found, err := files.Link(ctx, "42/report.pdf", 5*time.Minute, blobs.Download("Report.pdf"))
func (f *Files) Link(ctx context.Context, path string, ttl time.Duration, opts ...LinkOption) (string, bool, error) {
	lasts, err := core.Millis(ttl, "files "+f.name+": a link's ttl")
	if err != nil {
		return "", false, err
	}
	message := wire.BlobsLink{Folder: f.folder, Path: path, Ttl: lasts}
	for _, opt := range opts {
		opt.link(&message)
	}
	answer, err := f.call(ctx, wire.MethodBlobsLink, func(handle uint64) []byte {
		m := message
		m.Handle = handle
		return wire.Encode(&m)
	}, core.Reading)
	if err != nil {
		return "", false, err
	}
	return linked(answer)
}

func linked(answer []byte) (string, bool, error) {
	var link wire.BlobsLinked
	if err := core.Decode(answer, &link); err != nil || link.Url == nil {
		return "", false, err
	}
	return *link.Url, true, nil
}

// Link is an address a browser puts the file's bytes to, straight into the
// set's bucket, until the hold ends: fetch(url, { method: 'PUT', body }), a
// body of the slot's size, 5 GiB at most. What it writes after the bytes
// landed changes nothing. Files on the store's disk have none:
// tinystore.ErrInvalid.
func (s *Slot) Link(ctx context.Context) (string, error) {
	answer, err := s.files.askSlot(ctx, wire.MethodBlobsSlotLink, s.held)
	if err != nil {
		return "", err
	}
	// a slot's address is always there
	url, _, err := linked(answer)
	return url, err
}

// Check says whether the slot's bytes are there: those sent to its Link land
// in it here. A Commit outside a transaction does it by itself, and one
// inside needs it before, since no transaction waits for a bucket.
func (s *Slot) Check(ctx context.Context) (bool, error) {
	answer, err := s.files.askSlot(ctx, wire.MethodBlobsCheck, s.held)
	if err != nil {
		return false, err
	}
	var there wire.BlobsFound
	err = core.Decode(answer, &there)
	return there.Found, err
}
