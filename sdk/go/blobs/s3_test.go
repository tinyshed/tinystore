package blobs_test

import (
	"bytes"
	"context"
	"crypto/md5"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/blobs"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/sqldb"
)

// Files in a bucket of S3, as docs/blobs/s3-and-directories.md has them, through each
// way a store is reached. The bucket is a double on this machine, at
// localhost/app/ and at app.localhost/, that checks no signature, which the
// core's own tests do.

const (
	accessKey = "AKOFTHETESTS"
	secretKey = "a+secret/of-the-tests"
)

// shows says whether a text shows a key: as it is, or as the bytes, the hex
// or the base64 of an encoded open would.
func shows(text string) bool {
	for _, key := range []string{accessKey, secretKey} {
		spelled := []string{key, hex.EncodeToString([]byte(key)), strings.Trim(fmt.Sprint([]byte(key)), "[]")}
		// three places a key may start at in base64, its ends left out
		for at := range 3 {
			encoded := base64.StdEncoding.EncodeToString(append(make([]byte, at), key...))
			spelled = append(spelled, encoded[4:len(encoded)-4])
		}
		for _, each := range spelled {
			if strings.Contains(text, each) {
				return true
			}
		}
	}
	return false
}

// bucket is a bucket named app: its objects by key, and the service it answers at.
type bucket struct {
	*httptest.Server
	mu      sync.Mutex
	objects map[string][]byte
	// hosts are those requests named, without their port.
	hosts map[string]bool
}

// inABucket runs test through every way that is ready here, given the way
// and a bucket that outlives the store.
func inABucket(t *testing.T, test func(t *testing.T, way ways.Way, store *tinystore.Store, there *bucket)) {
	ways.EachWay(t, func(t *testing.T, way ways.Way) {
		there := &bucket{objects: map[string][]byte{}, hosts: map[string]bool{}}
		there.Server = httptest.NewServer(there)
		t.Cleanup(there.Close)
		test(t, way, ways.Open(t, way), there)
	})
}

// named runs test through every way whose client names a bucket itself.
func named(t *testing.T, test func(t *testing.T, store *tinystore.Store, there *bucket)) {
	inABucket(t, func(t *testing.T, way ways.Way, store *tinystore.Store, there *bucket) {
		if way.Token {
			t.Skip("a connection that came with a token names no bucket")
		}
		test(t, store, there)
	})
}

func (b *bucket) options() blobs.Bucket {
	return blobs.Bucket{
		Endpoint: b.URL, Name: "app", Prefix: "prod/", AccessKey: accessKey, SecretKey: secretKey, Keep: time.Hour,
	}
}

// hosted is the same bucket, which requests name in the host.
func (b *bucket) hosted() blobs.Bucket {
	options := b.options()
	options.Endpoint = strings.Replace(b.URL, "127.0.0.1", "localhost", 1)
	options.Addressing = blobs.VirtualAddressing
	return options
}

// kept is how many bytes a set's objects hold, but the one that names the
// prefix's owner, and whether one is data.
func (b *bucket) kept(set string, data []byte) (size int, found bool) {
	b.mu.Lock()
	defer b.mu.Unlock()
	for key, object := range b.objects {
		if strings.HasPrefix(key, "prod/"+set+"/") && !strings.HasSuffix(key, "-owner") {
			size += len(object)
			found = found || bytes.Equal(object, data)
		}
	}
	return size, found
}

func (b *bucket) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	body, err := io.ReadAll(r.Body)
	if err != nil {
		return
	}
	b.mu.Lock()
	defer b.mu.Unlock()
	host, _, _ := strings.Cut(r.Host, ":")
	b.hosts[host] = true
	before := "/app/"
	if host == "app.localhost" {
		before = "/"
	}
	key := strings.TrimPrefix(r.URL.Path, before)
	etag := func(data []byte) string { return fmt.Sprintf(`"%x"`, md5.Sum(data)) }
	source := r.Header.Get("X-Amz-Copy-Source")
	switch {
	case r.Method == http.MethodDelete:
		delete(b.objects, key)
		w.WriteHeader(http.StatusNoContent)
		return
	case r.Method == http.MethodPut && source == "":
		b.objects[key] = body
		w.Header().Set("ETag", etag(body))
		return
	}
	from := key
	if source != "" {
		from, _ = url.PathUnescape(source)
		from = strings.TrimPrefix(from, "/app/")
	}
	object, found := b.objects[from]
	if !found {
		w.WriteHeader(http.StatusNotFound)
		_, _ = io.WriteString(w, "<Error><Code>NoSuchKey</Code></Error>")
		return
	}
	if source != "" {
		b.objects[key] = object
		_, _ = fmt.Fprintf(w, "<CopyObjectResult><ETag>%s</ETag></CopyObjectResult>", etag(object))
		return
	}
	w.Header().Set("ETag", etag(object))
	for _, name := range []string{"Content-Type", "Content-Disposition"} {
		if asked := r.URL.Query().Get("response-" + strings.ToLower(name)); asked != "" {
			w.Header().Set(name, asked)
		}
	}
	status := http.StatusOK
	if span := r.Header.Get("Range"); span != "" {
		at, err := strconv.Atoi(strings.TrimSuffix(strings.TrimPrefix(span, "bytes="), "-"))
		if err != nil || at > len(object) {
			w.WriteHeader(http.StatusRequestedRangeNotSatisfiable)
			return
		}
		object, status = object[at:], http.StatusPartialContent
	}
	w.Header().Set("Content-Length", strconv.Itoa(len(object)))
	w.WriteHeader(status)
	if r.Method != http.MethodHead {
		_, _ = w.Write(object)
	}
}

// browser is what a browser does with an address: fetches it, or puts a body to it.
func browser(t *testing.T, method, url string, body []byte) (*http.Response, []byte) {
	t.Helper()
	request := ways.Must(http.NewRequestWithContext(t.Context(), method, url, bytes.NewReader(body)))
	// as a browser finds every name under localhost, which not every system's resolver does
	request.Host, request.URL.Host = request.URL.Host, "127.0.0.1:"+request.URL.Port()
	answer := ways.Must(http.DefaultClient.Do(request))
	defer answer.Body.Close()
	return answer, ways.Must(io.ReadAll(answer.Body))
}

// contract: SEC-09
func TestAConnectionThatCameWithATokenNamesNoBucket(t *testing.T) {
	inABucket(t, func(t *testing.T, way ways.Way, store *tinystore.Store, there *bucket) {
		if !way.Token {
			t.Skip("a client of this machine names a bucket of its own")
		}
		files := ways.Must(blobs.OpenFiles(store, "spaces", blobs.S3(there.options())))
		_, _, err := files.Head(context.Background(), "a")
		is(t, err, tinystore.ErrInvalid)
		if text := fmt.Sprintf("%v %+v %#v", err, err, err); shows(text) {
			t.Fatal("the refusal shows a key")
		}
	})
}

// contract: BLOB-31
func TestTheBytesLieInTheBucketAndComeBackWholeOrByARange(t *testing.T) {
	named(t, func(t *testing.T, store *tinystore.Store, there *bucket) {
		ctx := context.Background()
		files := ways.Must(blobs.OpenFiles(store, "spaces", blobs.S3(there.options())))
		large := pattern(100<<10, 7)
		ways.Must(files.Put(ctx, "42/a.txt", strings.NewReader("small"), blobs.ContentType("text/plain")))
		ways.Must(files.Put(ctx, "42/b.bin", bytes.NewReader(large)))
		if size, found := there.kept("spaces", large); size != 5+len(large) || !found {
			t.Fatalf("the bucket keeps %d bytes, the large file whole: %v", size, found)
		}
		small, _ := ways.Must2(files.Get(ctx, "42/a.txt"))
		if string(readAll(t, small)) != "small" {
			t.Fatal("the small file comes back")
		}
		file, _ := ways.Must2(files.Get(ctx, "42/b.bin"))
		part := make([]byte, 100)
		ways.Must(file.ReadAt(part, 90_000))
		if !bytes.Equal(readAll(t, file), large) || !bytes.Equal(part, large[90_000:90_100]) {
			t.Fatal("the large file comes back, whole and by a range")
		}
		_ = file.Close()
		if usage := ways.Must(files.Folder(42).Usage(ctx)); usage.Size != int64(5+len(large)) {
			t.Fatalf("usage %+v", usage)
		}

		elsewhere := there.options()
		elsewhere.Prefix = "other/"
		other := ways.Must(blobs.OpenFiles(store, "spaces", blobs.S3(elsewhere)))
		_, _, err := other.Head(ctx, "42/a.txt")
		is(t, err, tinystore.ErrConflict)
		if shows(err.Error()) {
			t.Fatal("the conflict shows a key")
		}
	})
}

func TestALinkReadsAFileFromTheBucketShownOrSavedUnderAName(t *testing.T) {
	named(t, func(t *testing.T, store *tinystore.Store, there *bucket) {
		ctx := context.Background()
		files := ways.Must(blobs.OpenFiles(store, "linked", blobs.S3(there.options())))
		ways.Must(files.Put(ctx, "42/report.txt", strings.NewReader("the report"), blobs.ContentType("text/plain")))
		link, found := ways.Must2(files.Folder(42).Link(ctx, "report.txt", 5*time.Minute))
		if !found {
			t.Fatal("a file has a link")
		}
		shown, body := browser(t, http.MethodGet, link, nil)
		if shown.Header.Get("Content-Type") != "text/plain" || string(body) != "the report" {
			t.Fatalf("shown %v %q", shown.Header, body)
		}
		link, _ = ways.Must2(files.Link(ctx, "42/report.txt", 5*time.Minute, blobs.Download("Report.txt")))
		saved, body := browser(t, http.MethodGet, link, nil)
		if !strings.Contains(saved.Header.Get("Content-Disposition"), `filename="Report.txt"`) || string(body) != "the report" {
			t.Fatalf("saved %v %q", saved.Header, body)
		}
		if _, found := ways.Must2(files.Link(ctx, "42/none.txt", 5*time.Minute)); found {
			t.Fatal("no file has no link")
		}

		here := ways.Must(blobs.OpenFiles(store, "on-this-disk"))
		ways.Must(here.Put(ctx, "a", strings.NewReader("a")))
		_, _, err := here.Link(ctx, "a", 5*time.Minute)
		is(t, err, tinystore.ErrInvalid)
	})
}

// contract: BLOB-35
func TestABucketInTheHostTakesItsRequestsAndItsLinksThere(t *testing.T) {
	named(t, func(t *testing.T, store *tinystore.Store, there *bucket) {
		ctx := context.Background()
		files := ways.Must(blobs.OpenFiles(store, "hosted", blobs.S3(there.hosted())))
		ways.Must(files.Put(ctx, "42/report.txt", strings.NewReader("the report")))
		link, _ := ways.Must2(files.Link(ctx, "42/report.txt", 5*time.Minute))
		if at := strings.Replace(there.hosted().Endpoint, "//", "//app.", 1) + "/prod/hosted/"; !strings.HasPrefix(link, at) {
			t.Fatalf("%s is not at %s", link, at)
		}
		if _, body := browser(t, http.MethodGet, link, nil); string(body) != "the report" {
			t.Fatalf("read %q", body)
		}
		slot := ways.Must(files.Reserve(ctx, "film.mp4", 4, time.Hour))
		if sent, _ := browser(t, http.MethodPut, ways.Must(slot.Link(ctx)), []byte("film")); sent.StatusCode != http.StatusOK {
			t.Fatalf("sent %s", sent.Status)
		}
		ways.Must(slot.Commit(ctx))
		there.mu.Lock()
		hosts := len(there.hosts)
		hosted := there.hosts["app.localhost"]
		there.mu.Unlock()
		if hosts != 1 || !hosted {
			t.Fatal("a request went to another host")
		}

		byPath := there.hosted()
		byPath.Addressing = blobs.PathAddressing
		again := ways.Must(blobs.OpenFiles(store, "hosted", blobs.S3(byPath)))
		if link, _ := ways.Must2(again.Link(ctx, "film.mp4", 5*time.Minute)); !strings.Contains(link, "/app/prod/hosted/") {
			t.Fatalf("by its path %s", link)
		}

		address := there.options()
		address.Addressing = blobs.VirtualAddressing
		_, _, err := ways.Must(blobs.OpenFiles(store, "nowhere", blobs.S3(address))).Head(ctx, "a")
		is(t, err, tinystore.ErrInvalid)
		if failed := new(tinystore.Error); !errors.As(err, &failed) || failed.Reason != "blobs/bucket-host" {
			t.Fatalf("the reason is not the host's: %v", err)
		}
	})
}

// contract: BLOB-31, BLOB-33
func TestABrowserSendsASlotItsBytesWhichItsCheckLandsForTheCommit(t *testing.T) {
	named(t, func(t *testing.T, store *tinystore.Store, there *bucket) {
		ctx := context.Background()
		app := ways.Must(sqldb.Open(ctx, store, "app"))
		files := ways.Must(blobs.OpenFiles(app, "films", blobs.S3(there.options())))
		film := bytes.Repeat([]byte{7}, 100<<10)
		slot := ways.Must(files.Reserve(ctx, "film.mp4", int64(len(film)), time.Hour, blobs.ContentType("video/mp4")))
		link := ways.Must(slot.Link(ctx))
		if ways.Must(slot.Check(ctx)) {
			t.Fatal("no bytes came yet")
		}
		_, err := slot.Commit(ctx)
		is(t, err, tinystore.ErrInvalid)
		if sent, _ := browser(t, http.MethodPut, link, film); sent.StatusCode != http.StatusOK {
			t.Fatalf("sent %s", sent.Status)
		}
		if !ways.Must(slot.Check(ctx)) || !ways.Must(slot.Check(ctx)) {
			t.Fatal("the bytes came, and stay")
		}
		if _, found := ways.Must2(files.Head(ctx, "film.mp4")); found {
			t.Fatal("a check commits nothing")
		}
		var info blobs.FileInfo
		ways.Must(0, app.Tx(ctx, func(tx *sqldb.Tx) error {
			var err error
			info, err = slot.In(tx).Commit(ctx)
			return err
		}))
		if info.Size != int64(len(film)) || info.ContentType != "video/mp4" {
			t.Fatalf("committed %+v", info)
		}

		// the link still works, and what it writes now is no file's
		browser(t, http.MethodPut, link, bytes.Repeat([]byte{8}, len(film)))
		file, _ := ways.Must2(files.Get(ctx, "film.mp4"))
		if file.ETag != info.ETag || !bytes.Equal(readAll(t, file), film) {
			t.Fatal("the file is what was committed")
		}
		_ = file.Close()
	})
}

// contract: SEC-09
func TestNoPrintAndNoErrorShowsTheKeys(t *testing.T) {
	named(t, func(t *testing.T, store *tinystore.Store, there *bucket) {
		ctx := context.Background()
		options := there.options()
		app := ways.Must(sqldb.Open(ctx, store, "app"))
		printed := []any{options, &options, blobs.S3(options), store, app}
		for _, home := range []tinystore.Home{store, app} {
			files := ways.Must(blobs.OpenFiles(home, "hidden", blobs.S3(options)))
			slot := ways.Must(files.Reserve(ctx, "a", 1, time.Hour))
			printed = append(printed, files, *files, slot, *slot)
		}
		for _, each := range printed {
			for _, verb := range []string{"%v", "%+v", "%#v"} {
				if shows(fmt.Sprintf(verb, each)) {
					t.Errorf("%s of a %T shows a key", verb, each)
				}
			}
		}
		var log bytes.Buffer
		slog.New(slog.NewJSONHandler(&log, nil)).Info("opened", "bucket", options)
		if !json.Valid(log.Bytes()) || shows(log.String()) {
			t.Error("a logged bucket shows a key")
		}
		options.Endpoint = "ftp://nowhere/at/all"
		wrong := ways.Must(blobs.OpenFiles(store, "wrong", blobs.S3(options)))
		_, err := wrong.Put(ctx, "a", strings.NewReader("a"))
		is(t, err, tinystore.ErrInvalid)
		if shows(err.Error()) {
			t.Error("a refused bucket shows a key")
		}
	})
}
