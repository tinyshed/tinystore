package kv

import (
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/wire"
)

// Each call takes the options it has a use for, and a call given one it has
// none for does not compile: kv.Idle opens a bucket and never sets a key.

// BucketOption is how a bucket opens.
type BucketOption interface{ bucket(*bucketOptions) }

// CountersOption is how counters open.
type CountersOption interface{ counters(*countersOptions) }

// SetOption is what a Set gives besides its value: an expiry, or the version
// the key must still be at.
type SetOption interface{ set(*writeOptions) }

// CreateOption is what a Create or an Add gives besides its value: an expiry.
type CreateOption interface{ create(*writeOptions) }

// CheckOption is the version a Take, a Delete or an Expire needs the key at.
type CheckOption interface{ check(*writeOptions) }

// ListOption is how a page of keys reads.
type ListOption interface{ list(*listOptions) }

// OnceOption is how answers kept once a key open.
type OnceOption interface{ once(*onceOptions) }

// RunOption is what a once's Run or Fetch gives besides its function.
type RunOption interface{ run(*runOptions) }

// RateLimitOption is how a rate limit opens.
type RateLimitOption interface{ rateLimit(*rateLimitOptions) }

// QuotaOption is how a quota opens.
type QuotaOption interface{ quota(*quotaOptions) }

// AllowOption is what a rate limit is asked besides the key: Uses and Wait.
type AllowOption interface{ allow(*allowOptions) }

// RefundOption is what a quota is given back besides the key: Uses and Of.
type RefundOption interface{ refund(*refundOptions) }

type bucketOptions struct {
	ttl, idle *time.Duration
	encrypted bool
}

type countersOptions struct {
	ttl, flushEvery *time.Duration
}

type writeOptions struct {
	ttl       *time.Duration
	expiresAt *time.Time
	ifVersion Version
	checked   bool
}

type listOptions struct {
	limit *uint64
	after *string
}

type onceOptions struct {
	keep, fresh *time.Duration
	encrypted   bool
}

type runOptions struct {
	input any
	given bool
}

type rateLimitOptions struct {
	rate  uint64
	per   time.Duration
	burst *uint64
}

type quotaOptions struct{ windows []window }

type allowOptions struct {
	n    uses
	wait *time.Duration
}

type refundOptions struct {
	n  uses
	of *Allowance
}

type window struct {
	name     string
	limit    uint64
	per      time.Duration
	calendar *tinystore.Calendar // in the place of per, with its zone
	timeZone string
}

type ttl time.Duration

// TTL is how long a key lives from its last write: a bucket's or counters'
// for every key, or one write's own.
func TTL(d time.Duration) ttl { return ttl(d) }

func (t ttl) bucket(o *bucketOptions)     { d := time.Duration(t); o.ttl = &d }
func (t ttl) counters(o *countersOptions) { d := time.Duration(t); o.ttl = &d }
func (t ttl) set(o *writeOptions)         { d := time.Duration(t); o.ttl = &d }
func (t ttl) create(o *writeOptions)      { d := time.Duration(t); o.ttl = &d }

type idle time.Duration

// Idle is how long a key lives from its last read or write: a session gone
// unused. A bucket has a TTL or an Idle, not both.
func Idle(d time.Duration) idle { return idle(d) }

func (i idle) bucket(o *bucketOptions) { d := time.Duration(i); o.idle = &d }

type encrypted struct{}

// Encrypted keeps every value of the bucket, or every answer of a once,
// sealed with the store's encryption key; a name keeps whether it is.
func Encrypted() encrypted { return encrypted{} }

func (encrypted) bucket(o *bucketOptions) { o.encrypted = true }
func (encrypted) once(o *onceOptions)     { o.encrypted = true }

type input struct{ value any }

// Input is what a run's answer is made from, a request's body: the store
// keeps a digest of its JSON beside the answer. The key run with another
// input is tinystore.ErrConflict, while its answer is kept and while the
// first still runs. The order of a map's keys does not matter, and a []byte
// is the list of its numbers.
//
//	id, err := orders.Run(ctx, key, place, kv.Input(body))
func Input(value any) input { return input{value} }

func (i input) run(o *runOptions) { o.input, o.given = i.value, true }

type flushEvery time.Duration

// FlushEvery keeps counts in memory and writes them that often, so that an
// add costs no commit and a crash loses at most that span.
func FlushEvery(d time.Duration) flushEvery { return flushEvery(d) }

func (f flushEvery) counters(o *countersOptions) { d := time.Duration(f); o.flushEvery = &d }

type expiresAt time.Time

// ExpiresAt is when a key a write gives expires, as a time.
func ExpiresAt(t time.Time) expiresAt { return expiresAt(t) }

func (e expiresAt) set(o *writeOptions)    { t := time.Time(e); o.expiresAt = &t }
func (e expiresAt) create(o *writeOptions) { t := time.Time(e); o.expiresAt = &t }

type ifVersion Version

// IfVersion writes only while the key is at this version, an entry's
// Version: tinystore.ErrConflict otherwise.
func IfVersion(v Version) ifVersion { return ifVersion(v) }

func (v ifVersion) set(o *writeOptions)   { o.ifVersion, o.checked = Version(v), true }
func (v ifVersion) check(o *writeOptions) { o.ifVersion, o.checked = Version(v), true }

type limit uint64

// Limit is how many keys a page holds: 1000, and 10,000 at most.
func Limit(n int) limit { return limit(max(n, 0)) }

func (l limit) list(o *listOptions) { n := uint64(l); o.limit = &n }

type after string

// After starts a page after a key: the page before's Next.
func After(key string) after { return after(key) }

func (a after) list(o *listOptions) {
	if a != "" {
		key := string(a)
		o.after = &key
	}
}

type keep time.Duration

// Keep is how long an answer is kept: a day unless given.
func Keep(d time.Duration) keep { return keep(d) }

func (k keep) once(o *onceOptions) { d := time.Duration(k); o.keep = &d }

type fresh time.Duration

// Fresh is how long an answer is answered without making a new one, shorter
// than Keep: past it, the kept answer is answered at once and one new one is
// made in the background.
func Fresh(d time.Duration) fresh { return fresh(d) }

func (f fresh) once(o *onceOptions) { d := time.Duration(f); o.fresh = &d }

type rate struct {
	n   int
	per time.Duration
}

// Rate is a rate limit's smooth rate: n requests a per, kv.Rate(100, time.Second).
func Rate(n int, per time.Duration) rate { return rate{n, per} }

func (r rate) rateLimit(o *rateLimitOptions) { o.rate, o.per = uint64(max(r.n, 0)), r.per }

type burst int

// Burst is how many requests a rate limit lets through at once.
func Burst(n int) burst { return burst(n) }

func (b burst) rateLimit(o *rateLimitOptions) { n := uint64(max(int(b), 0)); o.burst = &n }

type windowOption window

// Window is a quota's window: n uses a per, counted from a key's first use,
// kv.Window("daily", 100, 24*time.Hour).
func Window(name string, n int, per time.Duration) windowOption {
	return windowOption{name: name, limit: uint64(max(n, 0)), per: per}
}

// WindowCalendar is a quota's window of n uses every local day, week or month
// in a time zone, an IANA name, reset for every key as it ends:
// kv.WindowCalendar("daily", 1000, tinystore.Day, "Europe/Moscow").
func WindowCalendar(name string, n int, c tinystore.Calendar, timeZone string) windowOption {
	return windowOption{name: name, limit: uint64(max(n, 0)), calendar: &c, timeZone: timeZone}
}

func (w windowOption) quota(o *quotaOptions) { o.windows = append(o.windows, window(w)) }

type uses int64

// Uses is how many requests or uses a call asks for, or gives back, in place
// of one: tokens.Allow(ctx, "team-1", kv.Uses(400)).
func Uses(n int64) uses { return uses(n) }

func (u uses) allow(o *allowOptions)   { o.n = u }
func (u uses) refund(o *refundOptions) { o.n = u }

// last is the last of n, or u for none.
func (u uses) last(n []uses) uses {
	for _, given := range n {
		u = given
	}
	return u
}

// of is a call of key for these uses; one goes unsaid.
func (u uses) of(key string) wire.KvCall {
	call := wire.KvCall{Key: key}
	if u != 1 {
		n := int64(u)
		call.N = &n
	}
	return call
}

type wait time.Duration

// Wait is how long a rate limit's Allow waits for its turn; not at all unless
// given.
func Wait(d time.Duration) wait { return wait(d) }

func (w wait) allow(o *allowOptions) { d := time.Duration(w); o.wait = &d }

type of struct{ answer Allowance }

// Of has a Refund give the uses back to the windows they were counted in, as
// the Allow or the Charge that counted them answered.
func Of(answer Allowance) of { return of{answer} }

func (a of) refund(o *refundOptions) { o.of = &a.answer }
