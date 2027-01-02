# Store API for Go

Every public type, function and constant of the store in `tinyshed.org/tinystore` and `tinyshed.org/tinystore/limits`, generated from its source. The [Store guide](../../handbook/start/directory.md) explains how to use them, and the [Bun and Node](../bun/store.md), [Python](../python/store.md) and [Rust](../rust/store.md) pages list the same API.

## Invalid

```go
const (
	Invalid          = core.Invalid
	NotFound         = core.NotFound
	Limit            = core.Limit
	Closed           = core.Closed
	InUse            = core.InUse
	Conflict         = core.Conflict
	Corrupt          = core.Corrupt
	TooOld           = core.TooOld
	TooNew           = core.TooNew
	Suspended        = core.Suspended
	OutcomeUnknown   = core.OutcomeUnknown
	CommittedLocally = core.CommittedLocally
	Lost             = core.Lost
	PermissionDenied = core.PermissionDenied
	Unimplemented    = core.Unimplemented
	Cancelled        = core.Cancelled
	Unavailable      = core.Unavailable
	Internal         = core.Internal
	Protocol         = core.Protocol
	Unauthenticated  = core.Unauthenticated
)
```

The kinds an error has.

## ErrInvalid

```go
var (
	ErrInvalid          = core.ErrInvalid
	ErrNotFound         = core.ErrNotFound
	ErrLimit            = core.ErrLimit
	ErrClosed           = core.ErrClosed
	ErrInUse            = core.ErrInUse
	ErrConflict         = core.ErrConflict
	ErrCorrupt          = core.ErrCorrupt
	ErrTooOld           = core.ErrTooOld
	ErrTooNew           = core.ErrTooNew
	ErrSuspended        = core.ErrSuspended
	ErrOutcomeUnknown   = core.ErrOutcomeUnknown
	ErrCommittedLocally = core.ErrCommittedLocally
	ErrLost             = core.ErrLost
	ErrPermissionDenied = core.ErrPermissionDenied
	ErrUnimplemented    = core.ErrUnimplemented
	ErrCancelled        = core.ErrCancelled
	ErrUnavailable      = core.ErrUnavailable
	ErrInternal         = core.ErrInternal
	ErrProtocol         = core.ErrProtocol
	ErrUnauthenticated  = core.ErrUnauthenticated
)
```

The sentinels errors.Is compares an error's kind with: errors.Is(err, tinystore.ErrConflict).

## Calendar

```go
type Calendar string
```

Calendar is a span of a calendar an aggregate's bucket covers in its time zone: a local day, a week from its Monday, or a month. A metrics or a records aggregate takes it with the zone's IANA name, in place of Every.

### Day

```go
const (
	// Day begins at a local midnight, 23 or 25 hours long on the days the clock moves.
	Day Calendar = "day"
	// Week begins at a Monday's local midnight, as ISO 8601 counts weeks.
	Week Calendar = "week"
	// Month begins at the local midnight of a month's first day.
	Month Calendar = "month"
)
```

## CallSum

```go
type CallSum = core.CallSum
```

CallSum is calls that are the same, summed: the same method on the same handle with the same statement.

## ConnectOption

```go
type ConnectOption func(*connectOptions)
```

ConnectOption is how a remote server is reached.

### TLS

```go
func TLS(config *tls.Config) ConnectOption
```

TLS is the configuration a tls:// server's certificate is checked with: the system's roots unless given.

## Constraint

```go
type Constraint = core.Constraint
```

Constraint is a constraint a database's write broke, as SQLite names it.

## Error

```go
type Error = core.Error
```

Error is a failure of the store or of the SDK: its kind, its message, the item it is about, and the cause it wraps.

	var e *tinystore.Error
	if errors.As(err, &e) && e.Kind == tinystore.Conflict && e.Constraint != nil { … }

## ErrorKind

```go
type ErrorKind = core.ErrorKind
```

ErrorKind is what failed, the same in every engine, on the wire and in every SDK.

## Home

```go
type Home = core.Home
```

Home is where a handle opens: the store, or a database of it whose file keeps the handle. \*Store and \*sqldb.DB are homes.

## InTx

```go
type InTx = core.InTx
```

InTx is a transaction a handle is taken into with its In: the store's, \*tinystore.Tx, or a database's, \*sqldb.Tx.

## Option

```go
type Option func(*options)
```

Option is how a store opens.

### Binary

```go
func Binary(path string) Option
```

Binary is the tinystore binary a sidecar or a private child runs; TINYSTORE\_BIN, PATH's, or the release's own, fetched into the user's cache at the first open, unless given.

### CLI

```go
func CLI() Option
```

CLI lets the tinystore command line write to this store while the program runs: the store listens on a socket, or on Windows a named pipe, that only the user it runs as may reach. It needs Embedded: a sidecar lets the command line in already.

### Clock

```go
func Clock(start time.Time) Option
```

Clock runs the store on a test's clock, starting at this time, which store.Clock() moves forward instead of a test waiting; it needs Private or Embedded.

### Durability

```go
func Durability(level string) Option
```

Durability is how far a commit of the store's files goes before it returns: "full" is synced to the disk; "os" survives the program's crash, and a power loss may take the last commits. Unless given, kv, jobs, files, search and every database are "full", and records and metrics "os"; given, every file is. It is the store's, set by whoever opens it first: one found open with another, or with none when this asks one, is refused.

### Embedded

```go
func Embedded() Option
```

Embedded runs the core inside this process, through the library Library names, TINYSTORE\_LIBRARY, or the release's own, fetched into the user's cache at the first open. On Linux and macOS it needs cgo.

### EncryptionKeyFile

```go
func EncryptionKeyFile(path string) Option
```

EncryptionKeyFile is the file of the store's encryption key, 64 hex digits, kept apart from the data; the store reads it and never makes it.

### Idle

```go
func Idle(d time.Duration) Option
```

Idle is how long a sidecar this process starts stays once its last connection has gone: 30 s unless given, 0 for ever. One found running keeps its own.

### Library

```go
func Library(path string) Option
```

Library is the core's library the store in this process loads: tinystore\_ffi.dll, libtinystore\_ffi.so or .dylib.

### MaxSeries

```go
func MaxSeries(count int) Option
```

MaxSeries is the metrics series the store holds at most: a new series past them is a limit error. 100,000 unless given; a sidecar found running keeps its own.

### Memory

```go
func Memory(bytes int64) Option
```

Memory is what the store's work holds at once, in bytes: a call that alone wants more is a limit error naming "store memory". 256 MiB unless given; a sidecar found running keeps its own.

### OlderEncryptionKeys

```go
func OlderEncryptionKeys(paths ...string) Option
```

OlderEncryptionKeys are the files of the store's older keys, which open the values they sealed and seal nothing new: a key being rotated out, until Reseal has sealed every value again, or one found after a restore that left it out. Each file must be there. A sidecar found running keeps the keys it was started with.

### Private

```go
func Private() Option
```

Private starts a server of this process's own, a child that lives and dies with it, for tests and scripts.

### SelfMetrics

```go
func SelfMetrics(opts ...SelfMetricsOption) Option
```

SelfMetrics measures the store into its own metrics, under names that start with tinystore\_: its commits and their waits, its files, its memory and the machine it runs on, which WithoutSystem leaves out. Off unless asked for; a sidecar found running keeps its own.

### TraceCalls

```go
func TraceCalls(opts ...TraceCallsOption) Option
```

TraceCalls keeps the calls this program makes with a ctx of records.WithTrace, for Store.Calls to read: a statement's text and never its values. Alone it keeps every trace's, for development; with Sample or SlowerThan, the traces either takes:

	tinystore.TraceCalls(tinystore.Sample(0.01), tinystore.SlowerThan(200*time.Millisecond))

They are kept seven days in the stream tinystore\_calls. Off unless asked for.

## Page

```go
type Page[T any] struct {
	Items []T
	// Next is where the next page starts, given to the list's After: "" on
	// the last page.
	Next string
}
```

Page is one page of a list, whichever engine keeps what it lists: a bucket's entries, files, jobs, runs, events, a table's rows, metrics' names.

	func shown[T any](page tinystore.Page[T]) string {
		return fmt.Sprintf("%v, more: %t", page.Items, page.Next != "")
	}

## SelfMetricsOption

```go
type SelfMetricsOption func(*options)
```

SelfMetricsOption is what a store's own metrics leave out.

### WithoutSystem

```go
func WithoutSystem() SelfMetricsOption
```

WithoutSystem leaves the machine out of the store's own metrics: its process's memory and processor, and the system's.

## Status

```go
type Status struct {
	// Server is its version: v0.1.0, or (devel) for one built from a checkout.
	Server   string
	Protocol uint64
	// Engines are the engines it serves.
	Engines []string
	// Capability is admin, data or read: admin may change a schema, data
	// reads and writes, read only reads.
	Capability string
}
```

Status is what a server is, as its WELCOME said it to this store's connection.

## Store

```go
type Store struct {
	// contains filtered or unexported fields
}
```

Store is the store in a directory, as this process reaches it. Close it once: its close stops every worker, sends what instruments changed, hands over the loggers' lines, and lets the directory go.

### Connect

```go
func Connect(ctx context.Context, url, token string, opts ...ConnectOption) (*Store, error)
```

Connect connects to a remote server with a token. tls:// checks the server's certificate before the token leaves; tcp:// sends the token in the clear, for a network its operator trusts. Connect returns at ctx's end, as Open does.

### Open

```go
func Open(ctx context.Context, directory string, opts ...Option) (*Store, error)
```

Open opens the store in a directory, and returns once it answers: through the directory's sidecar, found through its SERVE file or started, unless Private or Embedded says otherwise. A directory that cannot be served fails here, and one another process keeps to itself, embedded or private, is ErrInUse once no sidecar has answered for 15 s: to share a directory between processes, open it without Embedded in each. Open returns at ctx's end, its error wrapping ctx.Err() and saying what it waited for, and what it started for the store is let go.

### Store.Calls

```go
func (s *Store) Calls(ctx context.Context, traceID string) (TracedCalls, error)
```

Calls is the calls made inside a trace, summed by what they are, of whichever process made them: kept by a store opened with TraceCalls, for seven days. A trace nothing was kept of has a Count of 0.

	seen, err := store.Calls(ctx, traceID)
	fmt.Println(seen.Summary())
	// 51 calls, 14 ms
	//   ×50 sql.one app select title from pages where id = ?  (9 ms)
	//    ×1 sql.all app select id from pages  (1 ms)

### Store.Clock

```go
func (s *Store) Clock() *TestClock
```

Clock is the test's clock of a private or embedded store opened with tinystore.Clock; on any other store its calls are Invalid.

### Store.Close

```go
func (s *Store) Close() error
```

Close stops every worker, each once its handlers under way have answered, sends what instruments changed, then closes the connection. A private child or the core in this process lets the directory go before it returns; the directory's sidecar goes once it has been idle.

### Store.Now

```go
func (s *Store) Now() time.Time
```

Now is the time on this machine, which a row written now is stamped with.

### Store.Status

```go
func (s *Store) Status(ctx context.Context) (Status, error)
```

Status is what the server this store reaches is: its version, protocol, engines and capability.

### Store.Tx

```go
func (s *Store) Tx(ctx context.Context, fn func(tx *Tx) error) error
```

Tx runs fn as one transaction over the handles it takes in with In: reads go at once; writes commit together when fn returns, after a check that nothing it read has changed, and fn runs again a moment later when something did, so it does nothing else that must happen once. An error fn returns rolls it back and is Tx's; a Conflict of Tx's own comes only once other writes came first for 30 seconds.

## TestClock

```go
type TestClock struct {
	// contains filtered or unexported fields
}
```

TestClock is the clock a private or embedded store opened with tinystore.Clock runs on: moving it forward expires keys, makes jobs due and ages records at once.

### TestClock.Advance

```go
func (c *TestClock) Advance(ctx context.Context, d time.Duration) error
```

Advance moves the clock forward by d.

### TestClock.Now

```go
func (c *TestClock) Now(ctx context.Context) (time.Time, error)
```

Now is the time the server's clock reads.

### TestClock.Set

```go
func (c *TestClock) Set(ctx context.Context, to time.Time) error
```

Set sets the clock to a time, which may not be before its own.

## TraceCallsOption

```go
type TraceCallsOption func(*core.Tracing)
```

TraceCallsOption is which traces' calls are kept.

### Sample

```go
func Sample(share float64) TraceCallsOption
```

Sample keeps a share of the traces, 0.01 one in a hundred: the same ones in every process, picked by the trace's id.

### SlowerThan

```go
func SlowerThan(d time.Duration) TraceCallsOption
```

SlowerThan keeps a trace whose calls took longer than d, from its first call to its last answer.

## TracedCalls

```go
type TracedCalls = core.TracedCalls
```

TracedCalls is the calls of one trace, as Calls gives them.

## Tx

```go
type Tx struct {
	// contains filtered or unexported fields
}
```

Tx is the store's transaction while its function runs: a handle takes it in with In, stock.In(tx), and its calls then go through it.

## limits.ValueBytes

```go
var (
	// ValueBytes is a bucket's value, as it is stored.
	ValueBytes = Limit{"value bytes", 1 << 20}
	// SettingBytes is a live setting's change, as JSON.
	SettingBytes = Limit{"setting bytes", 16 << 10}
	// ConfigBytes is every change a config keeps, together.
	ConfigBytes = Limit{"config bytes", 256 << 10}
	// LockWaiters is the callers that wait for one lock or semaphore at once.
	LockWaiters = Limit{"lock waiters", 10_000}
	// Subscriptions is the subscriptions to the store's channels at once.
	Subscriptions = Limit{"subscriptions", 10_000}
	// JobBytes is a job's payload, its result or a step's answer, as JSON.
	JobBytes = Limit{"job bytes", 1 << 20}
	// ProgressBytes is a run's progress, as JSON.
	ProgressBytes = Limit{"progress bytes", 4 << 10}
	// MirrorRows is the rows of a mirror's list, and those its scope holds.
	MirrorRows = Limit{"mirror rows", 100_000}
	// LogEntryBytes is an entry of a log of a database's, as its JSON or its bytes.
	LogEntryBytes = Limit{"log entry bytes", 1 << 20}
	// EventBytes is one event, its name, fields and text together.
	EventBytes = Limit{"event bytes", 256 << 10}
	// AppendBytes is the events of one append together.
	AppendBytes = Limit{"append bytes", 4 << 20}
	// WhereValueBytes is a value a Where's statement gives, as JSON.
	WhereValueBytes = Limit{"where value bytes", 4 << 10}
	// SumRange is the bits an aggregate row's sum of integers is held in, its
	// sign among them: a sum is exact, and past them a limit error.
	SumRange = Limit{"sum range", 128}
	// IngestSamples is the samples of one Ingest, written in one write: what
	// one exporter's text takes.
	IngestSamples = Limit{"ingest samples", 100_000}
	// IngestBytes is the bytes of one Ingest's samples, each with its labels.
	IngestBytes = Limit{"ingest bytes", 32 << 20}
	// ReplaceSamples is the samples of one gauge's Replace.
	ReplaceSamples = Limit{"replace samples", 10_000}
	// ReplaceBytes is the bytes of one Replace's samples, with the series' labels.
	ReplaceBytes = Limit{"replace bytes", 4 << 20}
	// TextSamples is the samples of one exporter's text.
	TextSamples = Limit{"text samples", 100_000}
	// TextBytes is one exporter's text, and the bytes of its samples.
	TextBytes = Limit{"text bytes", 32 << 20}
	// SetManyDocuments is the documents of one SetMany.
	SetManyDocuments = Limit{"set_many documents", 1000}
	// SetManyBytes is the documents of one SetMany as JSON.
	SetManyBytes = Limit{"set_many bytes", 16 << 20}
	// DocumentBytes is one document as JSON, or a table's row as its index
	// reads it.
	DocumentBytes = Limit{"document bytes", 1 << 20}
	// SearchHits is the hits a search reaches, its offset and its limit together.
	SearchHits = Limit{"search hits", 1000}
	// SearchText is a search's text, in bytes.
	SearchText = Limit{"search text", 1 << 10}
	// FilterConditions is the conditions of one search's filter.
	FilterConditions = Limit{"filter conditions", 8}
	// FilterValues is the values the lists of one search's conditions hold together.
	FilterValues = Limit{"filter values", 1000}
	// FilterText is a text a filter keeps or asks for, in bytes.
	FilterText = Limit{"filter text", 256}
	// VectorDimensions is a vector's dimensions.
	VectorDimensions = Limit{"vector dimensions", 4096}
	// RequestBytes is one request, its message as the SDK sends it, in
	// several frames past one: a larger one fails before it is sent. A server
	// released before messages in several frames takes one frame's body, 2 MiB.
	RequestBytes = Limit{"request bytes", 64 << 20}
	// AnswerBytes is one answer, its message as the store sends it.
	AnswerBytes = Limit{"answer bytes", 64 << 20}
)
```

## limits.Limit

```go
type Limit struct {
	Name  string
	Bound int64
}
```

Limit is a bound by its name, as an Error's Limit says it, and the most it takes, as its Bound says it.

<!-- Generated by `bun run reference` in web/ from sdk/go/store.go, sdk/go/tinystore.go, sdk/go/page.go, sdk/go/calendar.go and sdk/go/limits/. Edit the doc comments there, not this file. -->
