package tinystore

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"time"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/temp"
	"tinyshed.org/tinystore/internal/wire"
)

// Store is the store in a directory, as this process reaches it. Close it
// once: its close stops every worker, sends what instruments changed, hands
// over the loggers' lines, and lets the directory go.
type Store struct {
	home
	core  *core.Store
	clock *TestClock
}

// home is how this module's packages reach the store, embedded by a name of
// this package's own, so that a program sees no field of it.
type home = core.At

// Option is how a store opens.
type Option func(*options)

type options struct {
	private, embedded bool
	cli               bool
	library, binary   string
	idle              time.Duration
	idleSet           bool
	clock             time.Time
	durability        string
	encryptionKeyFile string
	olderKeys         []string
	selfMetrics       bool
	withoutSystem     bool
	maxSeries         int
	maxSeriesSet      bool
	memory            int64
	memorySet         bool
	traceCalls        bool
	tracing           core.Tracing
	// embeddedUnlessPrivate is tinystoretest's: the core in this process,
	// unless the test asks for a child
	embeddedUnlessPrivate bool
}

func init() {
	temp.EmbeddedUnlessPrivate = Option(func(o *options) { o.embeddedUnlessPrivate = true })
}

// Private starts a server of this process's own, a child that lives and dies
// with it, for tests and scripts.
func Private() Option { return func(o *options) { o.private = true } }

// Embedded runs the core inside this process, through the library Library
// names, TINYSTORE_LIBRARY, or the release's own, fetched into the user's
// cache at the first open. On Linux and macOS it needs cgo.
func Embedded() Option { return func(o *options) { o.embedded = true } }

// CLI lets the tinystore command line write to this store while the program
// runs: the store listens on a socket, or on Windows a named pipe, that only
// the user it runs as may reach. It needs Embedded: a sidecar lets the
// command line in already.
func CLI() Option { return func(o *options) { o.cli = true } }

// Library is the core's library the store in this process loads:
// tinystore_ffi.dll, libtinystore_ffi.so or .dylib.
func Library(path string) Option {
	return func(o *options) {
		o.embedded = true
		o.library = path
	}
}

// Binary is the tinystore binary a sidecar or a private child runs;
// TINYSTORE_BIN, PATH's, or the release's own, fetched into the user's cache
// at the first open, unless given.
func Binary(path string) Option { return func(o *options) { o.binary = path } }

// Idle is how long a sidecar this process starts stays once its last
// connection has gone: 30 s unless given, 0 for ever. One found running keeps its own.
func Idle(d time.Duration) Option {
	return func(o *options) {
		o.idle = d
		o.idleSet = true
	}
}

// Clock runs the store on a test's clock, starting at this time, which
// store.Clock() moves forward instead of a test waiting; it needs Private or
// Embedded.
func Clock(start time.Time) Option { return func(o *options) { o.clock = start } }

// Durability is how far a commit of the store's files goes before it
// returns: "full" is synced to the disk; "os" survives the program's crash,
// and a power loss may take the last commits. Unless given, kv, jobs, files,
// search and every database are "full", and records and metrics "os"; given,
// every file is. It is the store's, set by whoever opens it first: one found
// open with another, or with none when this asks one, is refused.
func Durability(level string) Option { return func(o *options) { o.durability = level } }

// EncryptionKeyFile is the file of the store's encryption key, 64 hex digits,
// kept apart from the data; the store reads it and never makes it.
func EncryptionKeyFile(path string) Option { return func(o *options) { o.encryptionKeyFile = path } }

// OlderEncryptionKeys are the files of the store's older keys, which open
// the values they sealed and seal nothing new: a key being rotated out, until
// Reseal has sealed every value again, or one found after a restore that left
// it out. Each file must be there. A sidecar found running keeps the keys it
// was started with.
func OlderEncryptionKeys(paths ...string) Option {
	return func(o *options) { o.olderKeys = append(o.olderKeys, paths...) }
}

// SelfMetrics measures the store into its own metrics, under names that start
// with tinystore_: its commits and their waits, its files, its memory and the
// machine it runs on, which WithoutSystem leaves out. Off unless asked for; a
// sidecar found running keeps its own.
func SelfMetrics(opts ...SelfMetricsOption) Option {
	return func(o *options) {
		o.selfMetrics = true
		for _, opt := range opts {
			opt(o)
		}
	}
}

// SelfMetricsOption is what a store's own metrics leave out.
type SelfMetricsOption func(*options)

// WithoutSystem leaves the machine out of the store's own metrics: its
// process's memory and processor, and the system's.
func WithoutSystem() SelfMetricsOption { return func(o *options) { o.withoutSystem = true } }

// MaxSeries is the metrics series the store holds at most: a new series past
// them is a limit error. 100,000 unless given; a sidecar found running keeps
// its own.
func MaxSeries(count int) Option {
	return func(o *options) {
		o.maxSeries = count
		o.maxSeriesSet = true
	}
}

// Memory is what the store's work holds at once, in bytes: a call that alone
// wants more is a limit error naming "store memory". 256 MiB unless given; a
// sidecar found running keeps its own.
func Memory(bytes int64) Option {
	return func(o *options) {
		o.memory = bytes
		o.memorySet = true
	}
}

// TraceCalls keeps the calls this program makes with a ctx of
// records.WithTrace, for Store.Calls to read: a statement's text and never
// its values. Alone it keeps every trace's, for development; with Sample or
// SlowerThan, the traces either takes:
//
//	tinystore.TraceCalls(tinystore.Sample(0.01), tinystore.SlowerThan(200*time.Millisecond))
//
// They are kept seven days in the stream tinystore_calls. Off unless asked for.
func TraceCalls(opts ...TraceCallsOption) Option {
	return func(o *options) {
		o.traceCalls = true
		if len(opts) == 0 {
			o.tracing = core.Tracing{Sample: 1}
		}
		for _, opt := range opts {
			opt(&o.tracing)
		}
	}
}

// TraceCallsOption is which traces' calls are kept.
type TraceCallsOption func(*core.Tracing)

// Sample keeps a share of the traces, 0.01 one in a hundred: the same ones in
// every process, picked by the trace's id.
func Sample(share float64) TraceCallsOption { return func(t *core.Tracing) { t.Sample = share } }

// SlowerThan keeps a trace whose calls took longer than d, from its first
// call to its last answer.
func SlowerThan(d time.Duration) TraceCallsOption {
	return func(t *core.Tracing) { t.SlowerThan = d }
}

// Open opens the store in a directory, and returns once it answers: through
// the directory's sidecar, found through its SERVE file or started, unless
// Private or Embedded says otherwise. A directory that cannot be served fails
// here, and one another process keeps to itself, embedded or private, is
// ErrInUse once no sidecar has answered for 15 s: to share a directory between
// processes, open it without Embedded in each. Open returns at ctx's end, its
// error wrapping ctx.Err() and saying what it waited for, and what it started
// for the store is let go.
func Open(ctx context.Context, directory string, opts ...Option) (*Store, error) {
	var o options
	for _, opt := range opts {
		opt(&o)
	}
	if err := checkDirectory(directory); err != nil {
		return nil, err
	}
	if o.durability != "" && o.durability != "full" && o.durability != "os" {
		return nil, core.Errorf(core.Invalid, "open: durability %q: it is \"full\" or \"os\"", o.durability)
	}
	if o.embeddedUnlessPrivate && !o.private {
		o.embedded = true
	}
	if o.private && o.embedded {
		return nil, core.Errorf(core.Invalid, "a store is private or embedded, not both")
	}
	if o.cli && !o.embedded {
		return nil, core.Errorf(core.Invalid, "cli is for an embedded store: a sidecar or a server lets the command line write already")
	}
	if !o.clock.IsZero() && !o.private && !o.embedded {
		return nil, core.Errorf(core.Invalid, "a clock is a private or an embedded store's: a shared sidecar runs on the system's time")
	}
	if o.maxSeriesSet && o.maxSeries < 1 {
		return nil, core.Errorf(core.Invalid, "open: MaxSeries %d: a count above 0", o.maxSeries)
	}
	if o.memorySet && o.memory < 1 {
		return nil, core.Errorf(core.Invalid, "open: Memory %d: bytes above 0", o.memory)
	}
	if err := checkTracing(o); err != nil {
		return nil, err
	}
	started := core.Started{Durability: o.durability, EncryptionKeyFile: o.encryptionKeyFile, OlderEncryptionKeys: o.olderKeys, SelfMetrics: o.selfMetrics, WithoutSystem: o.withoutSystem, MaxSeries: uint64(max(o.maxSeries, 0)), Memory: uint64(max(o.memory, 0)), CLI: o.cli}
	if o.idleSet {
		ms, err := core.Millis(o.idle, "a sidecar's idle")
		if err != nil {
			return nil, err
		}
		started.Idle = core.Spelled(ms)
	}
	binary := func(ctx context.Context) (string, error) { return core.FindBinary(ctx, o.binary) }
	var dial func(context.Context) (*core.Connection, error)
	switch {
	case o.embedded:
		started.Clock = o.clock
		dial = core.InProcess(directory, o.library, started)
	case o.private:
		clock := ""
		if !o.clock.IsZero() {
			clock = o.clock.UTC().Format(time.RFC3339Nano)
		}
		dial = core.PrivateChild(directory, binary, clock, started)
	default:
		dial = core.Sidecar(directory, binary, started)
	}
	if o.durability != "" {
		dial = asking(dial, directory, o.durability)
	}
	s, err := reach(ctx, core.NewLink(dial), "open "+directory)
	if err == nil && o.traceCalls {
		s.core.Trace(o.tracing)
	}
	return s, err
}

// checkTracing refuses options that keep no trace, and a share that is none.
func checkTracing(o options) error {
	t := o.tracing
	switch {
	case !o.traceCalls:
		return nil
	case !(t.Sample >= 0 && t.Sample <= 1):
		return core.Errorf(core.Invalid, "open: TraceCalls Sample %v: a share of the traces, 0 to 1", t.Sample)
	case t.SlowerThan < 0 || t.Sample == 0 && t.SlowerThan == 0:
		return core.Errorf(core.Invalid, "open: TraceCalls keeps no trace without a Sample or a SlowerThan above 0")
	}
	return nil
}

// asking dials as dial does, and refuses a store whose files commit another
// way than this program asked for: a store has one durability, its first
// opener's, and a program that needs another must not be told it has it.
func asking(dial func(context.Context) (*core.Connection, error), directory, durability string) func(context.Context) (*core.Connection, error) {
	return func(ctx context.Context) (*core.Connection, error) {
		c, err := dial(ctx)
		if err != nil {
			return nil, err
		}
		if opened := c.Session.Agreed().Durability; opened != durability {
			c.Close()
			said := fmt.Sprintf("with durability %q", opened)
			if opened == "" {
				said = "with no durability set, full but os for records and metrics"
			}
			return nil, core.Errorf(core.Invalid,
				"the store in %s is open %s, and this program asked for %q: open it without durability, or start its server with --durability %s",
				directory, said, durability, durability)
		}
		return c, nil
	}
}

// ConnectOption is how a remote server is reached.
type ConnectOption func(*connectOptions)

type connectOptions struct{ tls *tls.Config }

// TLS is the configuration a tls:// server's certificate is checked with: the
// system's roots unless given.
func TLS(config *tls.Config) ConnectOption { return func(o *connectOptions) { o.tls = config } }

// Connect connects to a remote server with a token. tls:// checks the
// server's certificate before the token leaves; tcp:// sends the token in the
// clear, for a network its operator trusts. Connect returns at ctx's end, as
// Open does.
func Connect(ctx context.Context, url, token string, opts ...ConnectOption) (*Store, error) {
	var o connectOptions
	for _, opt := range opts {
		opt(&o)
	}
	return reach(ctx, core.NewLink(func(ctx context.Context) (*core.Connection, error) {
		core.Waiting(ctx, "the server has not answered")
		return core.Dial(ctx, url, token, nil, o.tls)
	}), "connect "+url)
}

// reach waits for the link's first connection. A caller who gives up, or a
// dial that fails, closes the link, which stops the dial and closes what it
// made; the caller's own cancel says what the dial waited for.
func reach(ctx context.Context, link *core.Link, of string) (*Store, error) {
	if _, err := link.Connection(ctx); err != nil {
		waiting := link.Waiting()
		link.Close()
		if given := ctx.Err(); given != nil && errors.Is(err, given) {
			return nil, core.Wrap(core.Cancelled, err, "%s: cancelled while %s", of, waiting)
		}
		return nil, err
	}
	kept := core.NewStore(link)
	s := &Store{home: core.AtHome(core.HomeOf{Store: kept}), core: kept, clock: &TestClock{link: link}}
	return s, nil
}

// two letters or more before a colon: an address, never a Windows drive
var address = regexp.MustCompile(`^([a-zA-Z][a-zA-Z0-9+.-]+):`)

// checkDirectory refuses an address where a directory belongs: Open of
// "tcp://..." would make a folder of that name and start a server in it,
// rather than reach the one meant. It refuses a directory that is a file, or
// sits under one, in the core's words, before a server starts or the core
// loads, so that every way says it alike.
func checkDirectory(directory string) error {
	if scheme := address.FindStringSubmatch(directory); scheme != nil {
		if s := strings.ToLower(scheme[1]); s == "tcp" || s == "tls" {
			return core.Errorf(core.Invalid, "Open takes a store's directory, and %s is a server's address: Connect reaches it", directory)
		}
		return core.Errorf(core.Invalid, "Open takes a store's directory, and %s is an address: open the directory its server serves", directory)
	}
	absolute, err := filepath.Abs(directory)
	if err != nil {
		return nil
	}
	switch file := fileInTheWay(absolute); file {
	case "":
		return nil
	case absolute:
		return core.Errorf(core.Invalid, "store %s is a file, not a directory", absolute)
	default:
		return core.Errorf(core.Invalid, "store %s: %s is a file, not a directory", absolute, file)
	}
}

// fileInTheWay is the first of a directory and the folders above it that is
// there, when it is a file: what keeps the directory from being made.
func fileInTheWay(directory string) string {
	for path := directory; ; path = filepath.Dir(path) {
		if info, err := os.Stat(path); err == nil {
			if info.IsDir() {
				return ""
			}
			return path
		}
		if filepath.Dir(path) == path {
			return ""
		}
	}
}

// Close stops every worker, each once its handlers under way have
// answered, sends what instruments changed, then closes the connection. A
// private child or the core in this process lets the directory go before it
// returns; the directory's sidecar goes once it has been idle.
func (s *Store) Close() error {
	s.core.Close()
	return nil
}

// CallSum is calls that are the same, summed: the same method on the same
// handle with the same statement.
type CallSum = core.CallSum

// TracedCalls is the calls of one trace, as Calls gives them.
type TracedCalls = core.TracedCalls

// Calls is the calls made inside a trace, summed by what they are, of
// whichever process made them: kept by a store opened with TraceCalls, for
// seven days. A trace nothing was kept of has a Count of 0.
//
//	seen, err := store.Calls(ctx, traceID)
//	fmt.Println(seen.Summary())
//	// 51 calls, 14 ms
//	//   ×50 sql.one app select title from pages where id = ?  (9 ms)
//	//    ×1 sql.all app select id from pages  (1 ms)
func (s *Store) Calls(ctx context.Context, traceID string) (TracedCalls, error) {
	return s.core.Calls(ctx, traceID)
}

// Status is what a server is, as its WELCOME said it to this store's connection.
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

// Status is what the server this store reaches is: its version, protocol,
// engines and capability.
func (s *Store) Status(ctx context.Context) (Status, error) {
	c, err := s.core.Link.Connection(ctx)
	if err != nil {
		return Status{}, err
	}
	agreed, err := c.Session.Welcomed(ctx)
	if err != nil {
		return Status{}, err
	}
	return Status{agreed.Server, agreed.Protocol, agreed.Engines, agreed.Capability}, nil
}

// Clock is the test's clock of a private or embedded store opened with
// tinystore.Clock; on any other store its calls are Invalid.
func (s *Store) Clock() *TestClock { return s.clock }

// Now is the time on this machine, which a row written now is stamped with.
func (s *Store) Now() time.Time { return time.Now().UTC() }

// TestClock is the clock a private or embedded store opened with
// tinystore.Clock runs on: moving it forward expires keys, makes jobs due and ages records at once.
type TestClock struct{ link *core.Link }

// Now is the time the server's clock reads.
func (c *TestClock) Now(ctx context.Context) (time.Time, error) {
	return c.move(ctx, wire.ServerClock{})
}

// Advance moves the clock forward by d.
func (c *TestClock) Advance(ctx context.Context, d time.Duration) error {
	ms, err := core.Millis(d, "a clock's advance")
	if err != nil {
		return err
	}
	_, err = c.move(ctx, wire.ServerClock{Advance: &ms})
	return err
}

// Set sets the clock to a time, which may not be before its own.
func (c *TestClock) Set(ctx context.Context, to time.Time) error {
	at := to.UnixMilli()
	_, err := c.move(ctx, wire.ServerClock{At: &at})
	return err
}

func (c *TestClock) move(ctx context.Context, message wire.ServerClock) (time.Time, error) {
	answer, err := c.link.Call(ctx, core.Writing, wire.MethodServerClock, wire.Encode(&message))
	if err != nil {
		return time.Time{}, err
	}
	var moved wire.ServerClock
	if err := wire.Decode(answer, &moved); err != nil {
		return time.Time{}, core.Wrap(core.Protocol, err, "a clock's answer that does not read")
	}
	if moved.At == nil {
		return core.Moment(0), nil
	}
	return core.Moment(*moved.At), nil
}

// Tx is the store's transaction while its function runs: a handle takes it
// in with In, stock.In(tx), and its calls then go through it.
type Tx struct{ inside }

// inside is what In reads of a transaction, embedded by a name of this
// package's own so that it shows nowhere.
type inside = core.Inside

// Tx runs fn as one transaction over the handles it takes in with In: reads
// go at once; writes commit together when fn returns, after a check that
// nothing it read has changed, and fn runs again a moment later when something
// did, so it does nothing else that must happen once. An error fn returns
// rolls it back and is Tx's; a Conflict of Tx's own comes only once other
// writes came first for 30 seconds.
func (s *Store) Tx(ctx context.Context, fn func(tx *Tx) error) error {
	return core.RunTx(ctx, s.core, func(tx *core.StoreTx) error { return fn(&Tx{core.InsideOf(core.TxOf{Store: tx})}) })
}
