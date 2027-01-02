package kv

import (
	"context"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// TxCounters is what counters can do inside the store's transaction too, from
// In. Counters have it.
type TxCounters struct{ parts }

// Counters are numbers by key that only add up: 0 for one never added to, or
// expired. They add by TxCounters' Add.
type Counters struct{ TxCounters }

// OpenCounters opens counters by key on the store.
//
//	attempts, err := kv.OpenCounters(store, "login-attempts", kv.TTL(15*time.Minute))
func OpenCounters(home tinystore.Home, name string, opts ...CountersOption) (*Counters, error) {
	var o countersOptions
	for _, opt := range opts {
		opt.counters(&o)
	}
	if err := core.CheckName(name, "counters"); err != nil {
		return nil, err
	}
	ttl, err := core.MillisOf(o.ttl, "kv counters "+name+": ttl")
	if err != nil {
		return nil, err
	}
	flush, err := core.MillisOf(o.flushEvery, "kv counters "+name+": flush every")
	if err != nil {
		return nil, err
	}
	of := core.HomeIn(home)
	open := &core.Opener{Method: wire.MethodKvCountersOpen, Body: wire.Encode(&wire.KvCountersOpen{Name: name, Ttl: ttl, FlushEvery: flush})}
	return &Counters{TxCounters{parts{store: of.Store, name: name, opener: open, via: core.ViaLink{Link: of.Store.Link}}}}, nil
}

// Under is the counters of a branch, each key apart from the same key elsewhere.
func (c *TxCounters) Under(owners ...any) *TxCounters { return &TxCounters{c.below(owners)} }

// Under is the counters of a branch, each key apart from the same key elsewhere.
func (c *Counters) Under(owners ...any) *Counters {
	return &Counters{*c.TxCounters.Under(owners...)}
}

// In is the counters inside the store's transaction: an add commits with its writes.
func (c *Counters) In(tx tinystore.InTx) *TxCounters {
	return &TxCounters{c.in(tx, "kv counters "+c.name)}
}

// Add adds n and gives the new count; inside a transaction the count is
// known once it committed, and Add gives 0.
func (c *TxCounters) Add(ctx context.Context, key string, n int64) (int64, error) {
	call := wire.KvCall{Key: key, N: &n}
	if c.tx != nil || c.err != nil {
		if c.err != nil {
			return 0, c.err
		}
		return 0, c.tx.Write(wire.MethodKvCountersAdd, c.part(), call, nil)
	}
	return c.count(ctx, wire.MethodKvCountersAdd, call, core.Writing)
}

// Get is the key's count.
func (c *Counters) Get(ctx context.Context, key string) (int64, error) {
	return c.count(ctx, wire.MethodKvCountersGet, wire.KvCall{Key: key}, core.Reading)
}

// Delete removes the counter, and says whether it was there.
func (c *Counters) Delete(ctx context.Context, key string) (bool, error) {
	answer, err := c.call(ctx, wire.MethodKvCountersDelete, wire.KvCall{Key: key}, core.Writing)
	return foundOf(answer, err)
}

// Clear removes this branch's counters and every branch's under it.
func (c *Counters) Clear(ctx context.Context) error {
	if c.err != nil {
		return c.err
	}
	_, err := c.via.Call(ctx, c.opener, wire.MethodKvCountersClear, func(handle uint64) []byte {
		return wire.Encode(&wire.KvBranch{Handle: handle, Under: c.under})
	}, core.Writing)
	return err
}

func (c *TxCounters) count(ctx context.Context, method uint16, call wire.KvCall, idempotence core.Idempotence) (int64, error) {
	answer, err := c.call(ctx, method, call, idempotence)
	if err != nil {
		return 0, err
	}
	var count wire.KvCount
	err = core.Decode(answer, &count)
	return count.Value, err
}

// call calls a method of a handle's branch on the link's connection, the
// handle opened there first.
func (p parts) call(ctx context.Context, method uint16, call wire.KvCall, idempotence core.Idempotence) ([]byte, error) {
	if p.err != nil {
		return nil, p.err
	}
	return p.via.Call(ctx, p.opener, method, func(handle uint64) []byte {
		call.Handle, call.Under = handle, p.under
		return wire.Encode(&call)
	}, idempotence)
}

// Allowance is what a rate limit or a quota answers a request.
type Allowance struct {
	OK bool
	// Left is how many more would pass now.
	Left uint64
	// RetryAt is when a refused request may try again; the zero time when it passed.
	RetryAt time.Time
	// Windows are a quota's windows by name; none for a rate limit.
	Windows map[string]WindowUse
}

// WindowUse is one window of a quota as a key stands in it.
type WindowUse struct {
	// Used is what was counted, more than Limit after a Charge past it.
	Used, Limit, Left uint64
	// ResetsAt is when the window resets; the zero time for a span not
	// started, which begins at a key's first use.
	ResetsAt time.Time
}

func allowanceOf(answer []byte, err error) (Allowance, error) {
	if err != nil {
		return Allowance{}, err
	}
	var a wire.KvAllowance
	if err := core.Decode(answer, &a); err != nil {
		return Allowance{}, err
	}
	out := Allowance{OK: a.Ok, Left: a.Left, RetryAt: core.MomentOf(a.RetryAt)}
	if len(a.Windows) > 0 {
		out.Windows = map[string]WindowUse{}
		for _, w := range a.Windows {
			out.Windows[w.Name] = WindowUse{w.Used, w.Limit, w.Left, core.MomentOf(w.ResetsAt)}
		}
	}
	return out, nil
}

// limiter is what a rate limit and a quota are both asked.
type limiter struct{ parts }

// Peek is how key stands, in every window of a quota, using nothing: its OK
// is whether one request would pass.
func (l *limiter) Peek(ctx context.Context, key string) (Allowance, error) {
	return allowanceOf(l.call(ctx, wire.MethodKvPeek, wire.KvCall{Key: key}, core.Reading))
}

// Reset forgets key, so that its next request starts afresh: a rate limit's
// pause ends, and a quota's uses go in every window.
func (l *limiter) Reset(ctx context.Context, key string) error {
	_, err := l.call(ctx, wire.MethodKvReset, wire.KvCall{Key: key}, core.Writing)
	return err
}

// RateLimit is a smooth rate of requests a key, the generic cell rate
// algorithm with its times in the core's memory.
type RateLimit struct{ limiter }

// OpenRateLimit opens a rate limit: kv.OpenRateLimit(store, "api", kv.Rate(100, time.Second), kv.Burst(20)).
func OpenRateLimit(home tinystore.Home, name string, opts ...RateLimitOption) (*RateLimit, error) {
	var o rateLimitOptions
	for _, opt := range opts {
		opt.rateLimit(&o)
	}
	if err := core.CheckName(name, "rate limit"); err != nil {
		return nil, err
	}
	per, err := core.Millis(o.per, "kv rate limit "+name+": its rate's span")
	if err != nil {
		return nil, err
	}
	if o.rate < 1 || per < 1 {
		return nil, core.Errorf(core.Invalid, "kv rate limit %s: a rate of %d a %s; give kv.Rate", name, o.rate, o.per)
	}
	if o.burst != nil && *o.burst < 1 {
		return nil, core.Errorf(core.Invalid, "kv rate limit %s: a burst of %d", name, *o.burst)
	}
	of := core.HomeIn(home)
	open := &core.Opener{Method: wire.MethodKvRateLimitOpen, Body: wire.Encode(&wire.KvRateLimitOpen{Name: name, Rate: o.rate, Per: per, Burst: o.burst})}
	return &RateLimit{limiter{parts{store: of.Store, name: name, opener: open, via: core.ViaLink{Link: of.Store.Link}}}}, nil
}

// Under is the rate limit of a branch, each key apart from the same key elsewhere.
func (r *RateLimit) Under(owners ...any) *RateLimit { return &RateLimit{limiter{r.below(owners)}} }

// Pause lets no request of key through before until, whoever asks: what a
// service that answered 429 asked for. A shorter pause than the key's changes
// nothing, and Reset ends it. It is on disk when this returns.
func (r *RateLimit) Pause(ctx context.Context, key string, until time.Time) error {
	// a pause ends no earlier than asked, and the wire carries whole milliseconds
	ends := until.Add(time.Millisecond - time.Nanosecond).UnixMilli()
	_, err := r.call(ctx, wire.MethodKvPause, wire.KvCall{Key: key, ExpiresAt: &ends}, core.Writing)
	return err
}

// Allow asks for one request of key, or for the Uses given: all pass or none.
// More than the burst is Invalid. With Wait the call waits for its turn:
//
//	turn, err := api.Allow(ctx, "account-1", kv.Wait(10*time.Second))
//
// Who came first goes first, whichever process of the store it came from, and
// a call that does not wait is refused while others do. One whose turn cannot
// come within the wait, as when the key is paused for longer, is answered at
// once with its RetryAt. The end of ctx ends the wait and uses nothing. Past
// 512 calls of this program that wait, one more is answered without waiting.
// A wait inside Store.Tx keeps the transaction's writer meanwhile: ask before it.
func (r *RateLimit) Allow(ctx context.Context, key string, opts ...AllowOption) (Allowance, error) {
	o := allowOptions{n: 1}
	for _, opt := range opts {
		opt.allow(&o)
	}
	call := o.n.of(key)
	if o.wait != nil {
		wait, err := core.Millis(*o.wait, "kv rate limit "+r.name+": a wait for a turn")
		if err != nil {
			return Allowance{}, err
		}
		call.Wait = &wait
	}
	return allowanceOf(r.call(ctx, wire.MethodKvAllow, call, core.Writing))
}

// Quota counts uses by key in named windows that reset, all of them or none
// in one durable write.
type Quota struct{ limiter }

// OpenQuota opens a quota of windows, each counted from a key's first use:
// kv.OpenQuota(store, "ai", kv.Window("daily", 100, 24*time.Hour)); or in a
// local day, week or month, as kv.WindowCalendar gives one.
func OpenQuota(home tinystore.Home, name string, opts ...QuotaOption) (*Quota, error) {
	var o quotaOptions
	for _, opt := range opts {
		opt.quota(&o)
	}
	if err := core.CheckName(name, "quota"); err != nil {
		return nil, err
	}
	message := wire.KvQuotaOpen{Name: name}
	for _, w := range o.windows {
		per, err := core.Millis(w.per, "kv quota "+name+": window "+w.name)
		if err != nil {
			return nil, err
		}
		window := wire.KvWindow{Name: w.name, Limit: w.limit, Per: per}
		if w.calendar != nil {
			calendar, timeZone := string(*w.calendar), w.timeZone
			window.Calendar, window.TimeZone = &calendar, &timeZone
		}
		message.Windows = append(message.Windows, window)
	}
	of := core.HomeIn(home)
	open := &core.Opener{Method: wire.MethodKvQuotaOpen, Body: wire.Encode(&message)}
	return &Quota{limiter{parts{store: of.Store, name: name, opener: open, via: core.ViaLink{Link: of.Store.Link}}}}, nil
}

// Under is the quota of a branch, each key apart from the same key elsewhere.
func (q *Quota) Under(owners ...any) *Quota { return &Quota{limiter{q.below(owners)}} }

// Allow counts one use of key, or the Uses given, in every window or in
// none. More than a window's limit is Invalid.
func (q *Quota) Allow(ctx context.Context, key string, n ...uses) (Allowance, error) {
	return allowanceOf(q.call(ctx, wire.MethodKvAllow, uses(1).last(n).of(key), core.Writing))
}

// Charge counts n uses in key's every window, past their limits too: a cost
// known once the work is done. The answer is how key stands after it, its OK
// whether one use more would pass.
func (q *Quota) Charge(ctx context.Context, key string, n int64) (Allowance, error) {
	return allowanceOf(q.call(ctx, wire.MethodKvCharge, wire.KvCall{Key: key, N: &n}, core.Writing))
}

// Refund gives one use back, or the Uses given, and never below none. Given
// Of, what the Allow or the Charge answered, they go to the windows they were
// counted in, and a window that reset since is left alone; without it, to
// every window of key as it is now.
//
//	held, err := tokens.Allow(ctx, "team-1", kv.Uses(400))
//	err = tokens.Refund(ctx, "team-1", kv.Uses(400-used), kv.Of(held))
func (q *Quota) Refund(ctx context.Context, key string, opts ...RefundOption) error {
	o := refundOptions{n: 1}
	for _, opt := range opts {
		opt.refund(&o)
	}
	call := o.n.of(key)
	if o.of != nil {
		if len(o.of.Windows) == 0 {
			return core.Errorf(core.Invalid, "kv quota %s: a refund of an answer without windows: give it what the quota's Allow or Charge answered", q.name)
		}
		for name, window := range o.of.Windows {
			counted := wire.KvWindowUse{Name: name}
			if !window.ResetsAt.IsZero() {
				resets := window.ResetsAt.UnixMilli()
				counted.ResetsAt = &resets
			}
			call.Windows = append(call.Windows, counted)
		}
	}
	_, err := q.call(ctx, wire.MethodKvRefund, call, core.Writing)
	return err
}
