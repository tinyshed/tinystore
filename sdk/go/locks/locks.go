// Package locks is locks and semaphores, as docs/guides/locks/README.md has them: a
// key that one holder at a time, or a semaphore's limit, may hold while a
// function runs, across every program of a store. The store keeps them in
// its process's memory; a holder here renews its lease at a third of its ttl
// from this program, so that a program that froze stops renewing and loses
// the key.
//
//	invoices, err := locks.OpenLock(store, "invoices", locks.TTL(10*time.Second))
//	err = invoices.Hold(ctx, invoice.ID, func(ctx context.Context, lease *locks.Lease) error {
//		return charge(ctx, invoice, lease.Fence) // ctx ends when the lease is lost
//	})
package locks

import (
	"context"
	"crypto/rand"
	"fmt"
	"math/big"
	"strconv"
	"sync/atomic"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

const defaultWait = 10 * time.Second

// Fence grows with every lease the store gives a lock, 128 bits: hand it to
// whatever must refuse a late holder, which keeps the greatest it saw.
type Fence struct{ hi, lo uint64 }

// Less says f came before other.
func (f Fence) Less(other Fence) bool { return f.hi < other.hi || f.hi == other.hi && f.lo < other.lo }

// String is the fence in decimal, as the store writes it.
func (f Fence) String() string {
	n := new(big.Int).Lsh(new(big.Int).SetUint64(f.hi), 64)
	return n.Or(n, new(big.Int).SetUint64(f.lo)).String()
}

func fenceOf(text string) Fence {
	n, ok := new(big.Int).SetString(text, 10)
	if !ok {
		return Fence{}
	}
	lo := new(big.Int).And(n, new(big.Int).SetUint64(math64))
	return Fence{hi: new(big.Int).Rsh(n, 64).Uint64(), lo: lo.Uint64()}
}

const math64 = 1<<64 - 1

// Lease is a holding of a key: a lock's Fence, none for a semaphore's, and
// how long the hold Waited for it, from its call to the grant, the round trip
// included.
type Lease struct {
	Fence  Fence
	Waited time.Duration

	healthy *atomic.Bool
}

// Healthy says the service a semaphore's hold guards is healthy, so that its
// Breaker does not count the hold a failure though fn then returns an error:
// a 404 that is the caller's, not the service's.
func (l *Lease) Healthy() {
	if l.healthy != nil {
		l.healthy.Store(true)
	}
}

// KeyState is how a semaphore's key stands now: Up is false from the failure
// that put the key down until a hold after the pause succeeds, and always
// true without a Breaker; DownSince and LastFailure are zero when there are
// none, the last failure kept until a success after it. Failures is the
// failed holds in a row the breaker counts now, toward its failures: reset by
// a success, and by a pause with no failure; while the key is down, those that
// put it down; 0 without a Breaker.
type KeyState struct {
	Up          bool
	DownSince   time.Time
	LastFailure time.Time
	Waiting     int
	Holding     int
	Failures    int
}

// Option is how a lock or a semaphore opens.
type Option func(*keys)

// TTL is how long a lease lasts from its last renewal, 1 s to 1 hour, 10 s
// unless given; this program renews it at a third of it while the function runs.
func TTL(d time.Duration) Option { return func(k *keys) { k.ttl = d } }

// MaxHold is how long a lease lasts from its grant, however it is renewed:
// past it the next in line holds the key, and the holder's ctx ends.
func MaxHold(d time.Duration) Option { return func(k *keys) { k.maxHold = &d } }

// Limit is how many may hold a semaphore's key at once, 1 to 1000.
func Limit(n int) Option { return func(k *keys) { k.limit = n } }

// Background is how many of a semaphore's key's places background holds may
// take at once, 1 to its Limit, so that urgent holds always find the rest;
// every place unless given.
func Background(n int) Option { return func(k *keys) { k.background = &n } }

// Breaker puts a semaphore's key down for pause once failures holds of it
// failed in a row: every hold is then ErrUnavailable at once. A hold failed
// when fn returned an error, unless its lease said Healthy, or when it ran
// past its Timeout or MaxHold; a success resets the count. Once the pause is
// over, one hold goes through: its success puts the key up, its failure
// pauses it again. The store's process keeps it in memory, so a restart of
// that process puts every key up.
func Breaker(failures int, pause time.Duration) Option {
	return func(k *keys) { k.breaker = &breaker{failures, pause} }
}

type breaker struct {
	failures int
	pause    time.Duration
}

// HoldOption is how a hold asks for its key.
type HoldOption func(*asked)

// asked is how a hold asks for its key: how long it waits, in which line, and
// how long it may keep it.
type asked struct {
	wait time.Duration
	// tries says a key held is an answer, TryHold's false, rather than ErrInUse
	tries      bool
	background bool
	timeout    *time.Duration
}

// Wait is how long a hold waits in line for its key, 10 s unless given: a
// key still held past it is ErrInUse.
func Wait(d time.Duration) HoldOption { return func(a *asked) { a.wait = d } }

// InBackground asks for a semaphore's place in the background: behind every
// urgent hold of the key, and among no more than the semaphore's Background
// places. Nothing promises it a place: while urgent holds keep coming and
// take the room, it waits, its Wait at most.
func InBackground() HoldOption { return func(a *asked) { a.background = true } }

// Timeout is how long a semaphore's hold may keep its place, from its grant:
// past it the place goes to the next in line, fn's ctx ends and the hold is
// ErrLost, as at MaxHold, the shorter of the two counting.
func Timeout(d time.Duration) HoldOption { return func(a *asked) { a.timeout = &d } }

func askedOf(opts []HoldOption) asked {
	a := asked{wait: defaultWait}
	for _, opt := range opts {
		opt(&a)
	}
	return a
}

// keys is what a lock and a semaphore share: asking for a key, and the lease once given.
type keys struct {
	link       *core.Link
	store      *core.Store
	kind       string
	name       string
	limit      int
	background *int
	breaker    *breaker
	ttl        time.Duration
	maxHold    *time.Duration
}

func open(store *tinystore.Store, kind, name string, opts []Option) (*keys, error) {
	k := &keys{store: store.CoreHome().Store, kind: kind, name: name, limit: 1, ttl: 10 * time.Second}
	k.link = k.store.Link
	for _, opt := range opts {
		opt(k)
	}
	if err := core.CheckName(name, kind); err != nil {
		return nil, err
	}
	if kind == "semaphore" && (k.limit < 1 || k.limit > 1000) {
		return nil, core.Errorf(core.Invalid, "semaphore %s: a limit of %d, not 1 to 1000", name, k.limit)
	}
	if k.background != nil && (kind != "semaphore" || *k.background < 1 || *k.background > k.limit) {
		return nil, core.Errorf(core.Invalid, "%s %s: a background of %d, not 1 to its limit %d", kind, name, *k.background, k.limit)
	}
	if _, err := core.Millis(k.ttl, kind+" "+name+": its ttl"); err != nil {
		return nil, err
	}
	if k.breaker != nil && (kind != "semaphore" || k.breaker.failures < 1 || k.breaker.pause < time.Millisecond) {
		return nil, core.Errorf(core.Invalid, "%s %s: a breaker of %d failures and %v, not 1 or more and 1 ms or more",
			kind, name, k.breaker.failures, k.breaker.pause)
	}
	if kind == "semaphore" {
		given := shape{limit: k.limit, background: k.backgroundOrZero()}
		if given.background == k.limit {
			// a background of the limit is every place, as none is
			given.background = 0
		}
		if k.breaker != nil {
			given.breaker = *k.breaker
		}
		if err := keepShape(k.store, name, given); err != nil {
			return nil, err
		}
	}
	return k, nil
}

func (k *keys) backgroundOrZero() int {
	if k.background == nil {
		return 0
	}
	return *k.background
}

// shape is what a semaphore's first open in a program gives: its limit, its
// background, zero for none, and its breaker, zero for none.
type shape struct {
	limit, background int
	breaker           breaker
}

// keepShape keeps the limit and the background a semaphore's first open on
// store gives: another is ErrInvalid, naming both. One name keeps one of each
// in a program, and two stores are two programs, each of whose holds the
// store admits by its own.
func keepShape(store *core.Store, name string, given shape) error {
	first := store.Kept("locks.semaphore\x00"+name, func() any { return given }).(shape)
	if first.limit != given.limit {
		return core.Errorf(core.Invalid, "semaphore %s: open in this program with a limit of %d, not %d", name, first.limit, given.limit)
	}
	if first.background != given.background {
		shown := func(n int) string {
			if n == 0 {
				return "none"
			}
			return strconv.Itoa(n)
		}
		return core.Errorf(core.Invalid, "semaphore %s: open in this program with a background of %s, not %s",
			name, shown(first.background), shown(given.background))
	}
	if first.breaker != given.breaker {
		shown := func(b breaker) string {
			if b.failures == 0 {
				return "none"
			}
			return fmt.Sprintf("%d failures and %v", b.failures, b.pause)
		}
		return core.Errorf(core.Invalid, "semaphore %s: open in this program with a breaker of %s, not %s",
			name, shown(first.breaker), shown(given.breaker))
	}
	return nil
}

// Lock is keys held one holder at a time.
type Lock struct{ keys *keys }

// OpenLock opens a lock: keys held one holder at a time, across every program of the store.
func OpenLock(store *tinystore.Store, name string, opts ...Option) (*Lock, error) {
	k, err := open(store, "lock", name, opts)
	if err != nil {
		return nil, err
	}
	return &Lock{k}, nil
}

// Hold waits for key in line, holds it while fn runs and lets it go. A key
// still held past the wait is ErrInUse; a lease lost while fn ran ends its
// ctx, and Hold is ErrLost though fn succeeded, since another holder may
// have run beside it.
func (l *Lock) Hold(ctx context.Context, key any, fn func(ctx context.Context, lease *Lease) error, opts ...HoldOption) error {
	a := askedOf(opts)
	if a.background || a.timeout != nil {
		return core.Errorf(core.Invalid, "lock %s: InBackground and Timeout are a semaphore's", l.keys.name)
	}
	_, err := l.keys.hold(ctx, key, a, fn)
	return err
}

// TryHold holds key while fn runs if nobody holds it, and says whether it did.
func (l *Lock) TryHold(ctx context.Context, key any, fn func(ctx context.Context, lease *Lease) error) (bool, error) {
	return l.keys.hold(ctx, key, asked{tries: true}, fn)
}

// Semaphore is keys held by up to their limit at a time.
type Semaphore struct{ keys *keys }

// OpenSemaphore opens a semaphore: each key held by up to Limit holders at once.
func OpenSemaphore(store *tinystore.Store, name string, opts ...Option) (*Semaphore, error) {
	k, err := open(store, "semaphore", name, opts)
	if err != nil {
		return nil, err
	}
	return &Semaphore{k}, nil
}

// Hold waits for one of key's places in line and holds it while fn runs, as a
// lock's Hold does; InBackground and Timeout say in which line it waits and
// how long it may keep its place:
//
//	err = cabinet.Hold(ctx, "requests", sync, locks.InBackground(), locks.Timeout(15*time.Second))
func (s *Semaphore) Hold(ctx context.Context, key any, fn func(ctx context.Context, lease *Lease) error, opts ...HoldOption) error {
	_, err := s.keys.hold(ctx, key, askedOf(opts), fn)
	return err
}

// TryHold holds one of key's places while fn runs if one is free, and says
// whether it did; a Wait among opts is passed by, since it waits for none.
func (s *Semaphore) TryHold(ctx context.Context, key any, fn func(ctx context.Context, lease *Lease) error, opts ...HoldOption) (bool, error) {
	a := askedOf(opts)
	a.wait, a.tries = 0, true
	return s.keys.hold(ctx, key, a, fn)
}

// holding is the keys a ctx holds or waits for, so that a hold inside its own hold is refused.
type holdingKey struct{}

func held(ctx context.Context, store *core.Store, place string) bool {
	for at, ok := ctx.Value(holdingKey{}).(*holdingPlace); ok && at != nil; at = at.outer {
		if at.store == store && at.place == place {
			return true
		}
	}
	return false
}

type holdingPlace struct {
	store *core.Store
	place string
	outer *holdingPlace
}

func (k *keys) place(key string) string {
	return fmt.Sprintf("%s %s: key %s", k.kind, k.name, strconv.Quote(key))
}

func (k *keys) hold(ctx context.Context, given any, a asked, fn func(context.Context, *Lease) error) (bool, error) {
	key, err := core.KeyText(given)
	if err != nil {
		return false, err
	}
	place := k.place(key)
	if held(ctx, k.store, place) {
		return false, core.Errorf(core.Invalid, "%s: a hold of a key inside its own hold would wait for itself", place)
	}
	// the store counts a hold's time in milliseconds: less would reach it as none
	if a.timeout != nil && *a.timeout < time.Millisecond {
		return false, core.Errorf(core.Invalid, "%s: a timeout of %v, not 1 ms or more", place, *a.timeout)
	}
	started := time.Now()
	answer, err := k.ask(ctx, key, a)
	if err != nil {
		return false, core.Wrap(core.KindOf(err), err, "%s", place)
	}
	waited := time.Since(started)
	if !answer.Acquired {
		if a.tries {
			return false, nil
		}
		return false, core.Errorf(core.InUse, "%s: held, and the hold would not wait", place)
	}
	outer, _ := ctx.Value(holdingKey{}).(*holdingPlace)
	inner, cancel := context.WithCancelCause(context.WithValue(ctx, holdingKey{}, &holdingPlace{k.store, place, outer}))
	defer cancel(nil)
	lease := newLeasing(k, place, answer, cancel)
	defer lease.stop()
	healthy := new(atomic.Bool)
	ran := fn(inner, &Lease{Fence: fenceOf(answer.Fence), Waited: waited, healthy: healthy})
	if lost := lease.stop(); lost != nil {
		return true, lost
	}
	k.release(answer.Lease, ran != nil && !healthy.Load())
	return true, ran
}

// State says how key stands now: up or down and since when, its last failed
// hold, and how many wait for it and hold it.
func (s *Semaphore) State(ctx context.Context, key any) (KeyState, error) {
	text, err := core.KeyText(key)
	if err != nil {
		return KeyState{}, err
	}
	body := wire.LocksStateAsked{Kind: s.keys.kind, Name: s.keys.name, Key: text}
	answer, err := s.keys.link.Call(ctx, core.Reading, wire.MethodLocksState, wire.Encode(&body))
	if err != nil {
		return KeyState{}, core.Wrap(core.KindOf(err), err, "%s", s.keys.place(text))
	}
	var state wire.LocksState
	if err := wire.Decode(answer, &state); err != nil {
		return KeyState{}, core.Wrap(core.Protocol, err, "an answer that does not read")
	}
	at := func(ms *int64) time.Time {
		if ms == nil {
			return time.Time{}
		}
		return time.UnixMilli(*ms).UTC()
	}
	return KeyState{
		Up: state.Up, DownSince: at(state.DownSince), LastFailure: at(state.LastFailure),
		Waiting: int(state.Waiting), Holding: int(state.Holding), Failures: int(state.Failures),
	}, nil
}

// ask is the key once the store gives it, or that it was held for all of
// wait. A connection lost on the way asks again with the same request, which
// the store answers with the lease it gave, or with the ask's place in line.
// A hold's Timeout is a MaxHold of its own: the shorter of the two revokes.
func (k *keys) ask(ctx context.Context, key string, a asked) (wire.LocksHeld, error) {
	request := make([]byte, 16)
	_, _ = rand.Read(request)
	body := wire.LocksHold{
		Kind: k.kind, Name: k.name, Key: key, Limit: uint64(k.limit), Ttl: uint64(k.ttl / time.Millisecond),
		Wait: uint64(max(a.wait, 0) / time.Millisecond), Request: request, Background: uint64(k.backgroundOrZero()),
	}
	if a.background {
		body.Priority = "background"
	}
	if k.breaker != nil {
		pause := uint64(k.breaker.pause / time.Millisecond)
		body.Failures, body.Pause = uint64(k.breaker.failures), &pause
	}
	bound := k.maxHold
	if a.timeout != nil && (bound == nil || *a.timeout < *bound) {
		bound = a.timeout
	}
	if bound != nil {
		ms := uint64(*bound / time.Millisecond)
		body.MaxHold = &ms
	}
	var held wire.LocksHeld
	answer, err := k.link.Call(ctx, core.Reading, wire.MethodLocksHold, wire.Encode(&body))
	if err != nil {
		return held, err
	}
	if err := wire.Decode(answer, &held); err != nil {
		return held, core.Wrap(core.Protocol, err, "an answer that does not read")
	}
	return held, nil
}

// release lets the key go, saying whether the hold failed, which the key's
// breaker counts: a lease that ran out meanwhile lets go nothing another
// holds now.
func (k *keys) release(lease []byte, failed bool) {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	_, _ = k.link.Call(ctx, core.Reading, wire.MethodLocksRelease, wire.Encode(&wire.LocksLease{Lease: lease, Failed: failed}))
}

// leasing renews a lease while its holder runs, and ends the holder's ctx
// when the lease is lost: not renewed in time, revoked at its max hold, or
// given by a store that has since closed.
type leasing struct {
	keys   *keys
	place  string
	lease  []byte
	cancel context.CancelCauseFunc
	done   chan struct{}
	ended  chan struct{}
	lost   error
}

func newLeasing(k *keys, place string, answer wire.LocksHeld, cancel context.CancelCauseFunc) *leasing {
	l := &leasing{keys: k, place: place, lease: answer.Lease, cancel: cancel, done: make(chan struct{}), ended: make(chan struct{})}
	var revoke <-chan time.Time
	if answer.RevokeIn != nil {
		revoke = time.After(time.Duration(*answer.RevokeIn) * time.Millisecond)
	}
	go l.renew(revoke)
	return l
}

func (l *leasing) renew(revoke <-chan time.Time) {
	defer close(l.ended)
	ttl := l.keys.ttl
	every := time.NewTicker(max(time.Millisecond, ttl/3))
	defer every.Stop()
	// the lease runs out at its ttl from the last renewal sent, less a margin
	margin := min(time.Second, ttl/10)
	runsOut := time.NewTimer(ttl - margin)
	defer runsOut.Stop()
	for {
		select {
		case <-l.done:
			return
		case <-revoke:
			l.lose("it was revoked at its max hold or its timeout", nil)
			return
		case <-runsOut.C:
			l.lose("it was not renewed in time", nil)
			return
		case <-every.C:
			sent := time.Now()
			ctx, cancel := context.WithTimeout(context.Background(), ttl)
			_, err := l.keys.link.Call(ctx, core.Reading, wire.MethodLocksRenew,
				wire.Encode(&wire.LocksRenew{Lease: l.lease, Ttl: uint64(ttl / time.Millisecond)}))
			cancel()
			switch lost, _ := core.IsConnectionLost(err); {
			case err == nil:
				runsOut.Reset(time.Until(sent.Add(ttl - margin)))
			case core.KindOf(err) == core.Lost:
				l.lose("it ran out before it was renewed", nil)
				return
			case core.KindOf(err) == core.Closed && !lost:
				l.lose("its store closed", err)
				return
			}
			// any other failure keeps renewing until the lease's own deadline
		}
	}
}

func (l *leasing) lose(why string, cause error) {
	if cause == nil {
		cause = core.Errorf(core.Lost, "%s: the lease was lost: %s", l.place, why)
	}
	l.lost = cause
	l.cancel(cause)
}

// stop stops renewing, and says why the lease was lost, if it was.
func (l *leasing) stop() error {
	select {
	case <-l.done:
	default:
		close(l.done)
	}
	<-l.ended
	return l.lost
}
