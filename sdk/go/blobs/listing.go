package blobs

import (
	"context"
	"strconv"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// listing is what a set of files and a directory both are, or a folder of
// one: where their calls go, and the files they list.
type listing struct {
	store  *core.Store
	name   string
	opener *core.Opener
	via    core.Via
	folder []string
	// err is what In refused, which every call answers
	err error
}

func (l *listing) call(ctx context.Context, method uint16, body func(handle uint64) []byte, idempotence core.Idempotence) ([]byte, error) {
	if l.err != nil {
		return nil, l.err
	}
	return l.via.Call(ctx, l.opener, method, body, idempotence)
}

// Name is the set's name, or the directory's.
func (l *listing) Name() string { return l.name }

// Head is what the file at path carries and none of its bytes, and whether
// there is one; of a directory, as the last scan wrote it down, and no disk is
// read.
func (l *listing) Head(ctx context.Context, path string) (FileInfo, bool, error) {
	answer, err := l.call(ctx, wire.MethodBlobsHead, func(handle uint64) []byte {
		return wire.Encode(&wire.BlobsAt{Handle: handle, Folder: l.folder, Path: path})
	}, core.Reading)
	if err != nil {
		return FileInfo{}, false, err
	}
	var head wire.BlobsHead
	if err := core.Decode(answer, &head); err != nil || head.Info == nil {
		return FileInfo{}, false, err
	}
	return infoOf(*head.Info), true, nil
}

// List is a page of the files in the folder and in the folders in it, in the
// byte order of their paths; of a directory, as the last scan wrote them down.
func (l *listing) List(ctx context.Context, opts ...ListOption) (tinystore.Page[FileInfo], error) {
	message := wire.BlobsList{Folder: l.folder}
	for _, opt := range opts {
		opt.list(&message)
	}
	answer, err := l.call(ctx, wire.MethodBlobsList, func(handle uint64) []byte {
		message.Handle = handle
		return wire.Encode(&message)
	}, core.Reading)
	if err != nil {
		return tinystore.Page[FileInfo]{}, err
	}
	var page wire.BlobsPage
	if err := core.Decode(answer, &page); err != nil {
		return tinystore.Page[FileInfo]{}, err
	}
	out := tinystore.Page[FileInfo]{Items: make([]FileInfo, 0, len(page.Files))}
	for _, each := range page.Files {
		out.Items = append(out.Items, infoOf(each))
	}
	if page.Next != nil {
		out.Next = *page.Next
	}
	return out, nil
}

// usage is the files in the folder and their bytes: a set's Usage and a
// directory's, and no transaction's.
func (l *listing) usage(ctx context.Context) (Usage, error) {
	answer, err := l.call(ctx, wire.MethodBlobsUsage, func(handle uint64) []byte {
		return wire.Encode(&wire.BlobsFolder{Handle: handle, Folder: l.folder})
	}, core.Reading)
	if err != nil {
		return Usage{}, err
	}
	var usage wire.BlobsUsage
	err = core.Decode(answer, &usage)
	out := Usage{Count: int64(usage.Count), Size: int64(usage.Size), Evictions: int64(usage.Evictions), Reserved: int64(usage.Reserved)}
	if usage.MaxSize != nil {
		out.MaxSize = int64(*usage.MaxSize)
	}
	return out, err
}

// folderOf is the folder of these segments in base, an integer its decimal spelling.
func folderOf(base []string, segments []any) []string {
	folder := append([]string{}, base...)
	for _, segment := range segments {
		switch s := segment.(type) {
		case string:
			folder = append(folder, s)
		case int:
			folder = append(folder, strconv.Itoa(s))
		case int64:
			folder = append(folder, strconv.FormatInt(s, 10))
		default:
			text, _ := core.KeyText(segment)
			folder = append(folder, text)
		}
	}
	return folder
}
