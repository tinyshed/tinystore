package core

import (
	"context"
	"fmt"
	"reflect"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
)

// The stages a store's close stops what runs in them, in order: workers
// finish their handlers, instruments send what they changed, loggers hand
// over their lines, and what follows a stream is cancelled before the
// connection ends.
const (
	StopWorkers = iota
	StopInstruments
	StopLoggers
	StopFollowers
	stopStages
)

// Store is what every package of this SDK shares of a store: the link to it,
// what its close stops, and what a package keeps once a store.
type Store struct {
	Link    *Link
	mu      sync.Mutex
	stops   [stopStages]map[int]func()
	nextID  int
	closed  bool
	kept    map[string]any
	closing chan struct{}
	// tracer keeps the calls of traces; nil unless the store opened with TraceCalls
	tracer *Tracer
}

// NewStore is a store reached through link.
func NewStore(link *Link) *Store {
	s := &Store{Link: link, kept: map[string]any{}, closing: make(chan struct{})}
	for i := range s.stops {
		s.stops[i] = map[int]func(){}
	}
	return s
}

// OnClose has the store's close call stop at its stage; the function it
// gives takes stop off once what it stops has ended by itself.
func (s *Store) OnClose(stage int, stop func()) (forget func()) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.closed {
		go stop()
		return func() {}
	}
	s.nextID++
	id := s.nextID
	s.stops[stage][id] = stop
	return func() {
		s.mu.Lock()
		delete(s.stops[stage], id)
		s.mu.Unlock()
	}
}

// Closing is closed once the store's close begins.
func (s *Store) Closing() <-chan struct{} { return s.closing }

// Kept is what a package keeps once a store under key, made the first time.
func (s *Store) Kept(key string, make func() any) any {
	s.mu.Lock()
	defer s.mu.Unlock()
	found, ok := s.kept[key]
	if !ok {
		found = make()
		s.kept[key] = found
	}
	return found
}

// Unkept lets go of what Kept made under key, while it is still value: an
// open that failed is made again by the next.
func (s *Store) Unkept(key string, value any) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.kept[key] == value {
		delete(s.kept, key)
	}
}

// Close stops what runs, a stage at a time, then closes the link.
func (s *Store) Close() {
	s.mu.Lock()
	if s.closed {
		s.mu.Unlock()
		return
	}
	s.closed = true
	close(s.closing)
	// copied under the lock: a stop that ends what it stops lets that forget
	// it, which takes it off its stage's map while the others still run
	var stages [stopStages][]func()
	for stage, stops := range s.stops {
		for _, stop := range stops {
			stages[stage] = append(stages[stage], stop)
		}
	}
	s.mu.Unlock()
	for _, stops := range stages {
		var running sync.WaitGroup
		for _, stop := range stops {
			running.Add(1)
			go func() {
				defer running.Done()
				stop()
			}()
		}
		running.Wait()
	}
	s.Link.Close()
}

// Home is where a handle opens: the store, or a database whose file keeps it.
// Its one method is this package's own, so a program sees none, and only a
// type that embeds an At has it.
type Home interface {
	home() HomeOf
}

// At makes the public type that embeds it a home of handles.
type At struct{ of HomeOf }

// AtHome is what the public type of this home embeds.
func AtHome(of HomeOf) At { return At{of} }

func (at At) home() HomeOf { return at.of }

// HomeIn is a home as the packages read it.
func HomeIn(home Home) HomeOf { return home.home() }

// HomeOf is a handle's home as the packages read it.
type HomeOf struct {
	Store *Store
	// Database is the database whose file keeps the handle; nil for the store's own files.
	Database Database
}

// Opener is the opener of a handle kept in one of the store's own files, or
// in the database's: body is the open's bytes, given the database's handle,
// nil for the store's own.
func (of HomeOf) Opener(method uint16, body func(database *uint64) []byte) *Opener {
	if of.Database == nil {
		return &Opener{Method: method, Body: body(nil)}
	}
	db := of.Database
	return db.Keep(method, body(nil), func(ctx context.Context, c *Connection) ([]byte, error) {
		handle, err := db.Handle(ctx, c)
		if err != nil {
			return nil, err
		}
		return body(&handle), nil
	})
}

// Via is how the calls of a handle kept there reach the store.
func (of HomeOf) Via() Via {
	if of.Database == nil {
		return ViaLink{Link: of.Store.Link}
	}
	return of.Database.Via()
}

// Database is a database a handle is kept in: its handle on a connection, its
// name as errors say it, and how its handles reach the store.
type Database interface {
	Describe() string
	// Kept is the store the database is of.
	Kept() *Store
	Handle(ctx context.Context, c *Connection) (uint64, error)
	// Keep is the opener of a handle kept in the database's file: the one made
	// first for the same open, so that the database's transaction opens each
	// once, before it holds the writer.
	Keep(method uint16, body []byte, make func(ctx context.Context, c *Connection) ([]byte, error)) *Opener
	// Via is how a handle kept in the database's file reaches the store
	// outside a transaction. A call made with it inside the database's own is
	// not refused, since fn of Tx takes no ctx that would tell: it waits for
	// the writer the transaction holds.
	Via() Via
}

// InTx is a transaction a handle is taken into: the store's or a database's.
// Its one method is this package's own, so a program sees none, and only a
// type that embeds an Inside has it.
type InTx interface {
	inside() TxOf
}

// Inside makes the public type that embeds it a transaction a handle is
// taken into.
type Inside struct{ of TxOf }

// InsideOf is what the public type of this transaction embeds.
func InsideOf(of TxOf) Inside { return Inside{of} }

func (in Inside) inside() TxOf { return in.of }

// TxIn is a transaction as the packages read it.
func TxIn(tx InTx) TxOf { return tx.inside() }

// TxOf is a transaction as the packages read it: one of the two.
type TxOf struct {
	Store    *StoreTx
	Database DatabaseTx
}

// DatabaseTx is a database's transaction as a handle taken into it sees it:
// its database, how calls go on its stream, and a call of another engine in it.
type DatabaseTx interface {
	Database() Database
	Via() Via
	Nested(ctx context.Context, method uint16, body []byte) ([]byte, error)
}

var (
	name    = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,63}$`)
	unnamed = regexp.MustCompile(`[^a-z0-9_-]`)
)

// CheckName refuses a name the store would, before anything leaves, with
// the nearest name that is when there is one: focusroom.rooms as focusroom_rooms.
func CheckName(n, of string) error {
	if name.MatchString(n) {
		return nil
	}
	nearest := strings.TrimLeft(unnamed.ReplaceAllString(strings.ToLower(n), "_"), "_-")
	if len(nearest) > 64 {
		nearest = nearest[:64]
	}
	if name.MatchString(nearest) {
		return Mistake(ReasonNameInvalid, "the %s name %q: a name is [a-z0-9][a-z0-9_-]{0,63}, as %q", of, n, nearest)
	}
	return Mistake(ReasonNameInvalid, "the %s name %q: a name is [a-z0-9][a-z0-9_-]{0,63}", of, n)
}

// KeyText is a key or an owner as the store spells it: text as it is, an
// integer its decimal text.
func KeyText(key any) (string, error) {
	switch k := key.(type) {
	case string:
		return k, nil
	case []byte:
		return string(k), nil
	case fmt.Stringer:
		return k.String(), nil
	}
	v := reflect.ValueOf(key)
	switch v.Kind() {
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		return strconv.FormatInt(v.Int(), 10), nil
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
		return strconv.FormatUint(v.Uint(), 10), nil
	case reflect.String:
		return v.String(), nil
	}
	return "", Errorf(Invalid, "the key %v: a key is text or an integer", key)
}

// Millis is a span's milliseconds; a negative one is refused.
func Millis(d time.Duration, of string) (uint64, error) {
	if d < 0 {
		return 0, Errorf(Invalid, "%s of %s, before nothing", of, d)
	}
	return uint64(d / time.Millisecond), nil
}

// MillisOf is a span's milliseconds, none for none; a negative one is refused.
func MillisOf(d *time.Duration, of string) (*uint64, error) {
	if d == nil {
		return nil, nil
	}
	ms, err := Millis(*d, of)
	return &ms, err
}

// Moment is a time the server named in unix milliseconds.
func Moment(ms int64) time.Time { return time.UnixMilli(ms).UTC() }

// MomentOf is a time the server named, the zero time for none or 0.
func MomentOf(ms *int64) time.Time {
	if ms == nil || *ms == 0 {
		return time.Time{}
	}
	return Moment(*ms)
}

// Spelled is milliseconds as a span is written, largest units first: 1h30m, 0s.
func Spelled(ms uint64) string {
	if ms == 0 {
		return "0s"
	}
	text := ""
	for _, unit := range []struct {
		name string
		size uint64
	}{{"w", 604_800_000}, {"d", 86_400_000}, {"h", 3_600_000}, {"m", 60_000}, {"s", 1000}, {"ms", 1}} {
		if ms >= unit.size {
			text += strconv.FormatUint(ms/unit.size, 10) + unit.name
			ms %= unit.size
		}
	}
	return text
}

// spanUnits are a span's units, largest first, as every SDK writes a span.
var spanUnits = []struct {
	name string
	size uint64
}{{"w", 604_800_000}, {"d", 86_400_000}, {"h", 3_600_000}, {"m", 60_000}, {"s", 1000}, {"ms", 1}}

// ParseSpan reads a span as every SDK writes one, each unit once and largest
// first, into milliseconds: 1h30m, 250ms, 2w1d; a bare number is refused, so
// that 30 is never thirty milliseconds to one reader and thirty seconds to another.
func ParseSpan(text, of string) (uint64, error) {
	refused := Mistake(ReasonOptionDuration, "%s %q: no span with its unit", of, text)
	rest := strings.TrimSpace(text)
	if rest == "" {
		return 0, refused
	}
	var total uint64
	next := 0
	for rest != "" {
		digits := 0
		for digits < len(rest) && rest[digits] >= '0' && rest[digits] <= '9' {
			digits++
		}
		if digits == 0 {
			return 0, refused
		}
		n, err := strconv.ParseUint(rest[:digits], 10, 64)
		if err != nil {
			return 0, Errorf(Invalid, "%s %q: past what 64 bits of milliseconds hold", of, text)
		}
		rest = rest[digits:]
		unit := -1
		for i := next; i < len(spanUnits); i++ {
			// ms before m, so that 250ms is not 250m and an s
			name := spanUnits[i].name
			if strings.HasPrefix(rest, name) && !(name == "m" && strings.HasPrefix(rest, "ms")) {
				unit = i
				break
			}
		}
		if unit < 0 {
			return 0, refused
		}
		size := spanUnits[unit].size
		if n > (1<<63-1-total)/size {
			return 0, Errorf(Invalid, "%s %q: past what 64 bits of milliseconds hold", of, text)
		}
		total += n * size
		rest = rest[len(spanUnits[unit].name):]
		next = unit + 1
	}
	return total, nil
}
