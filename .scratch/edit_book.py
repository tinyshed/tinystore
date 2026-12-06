p='plan/api/locks.md'
s=open(p,encoding='utf-8').read()
def rep(old,new):
    global s
    if s.count(old)!=1:
        raise SystemExit(f"expected one of {old[:60]!r}: {s.count(old)}")
    s=s.replace(old,new)
rep("""- `lock.hold` is an exchange: the server answers once the key is held, with
  the lease's id, its fence and its deadline; the SDK renews over it and
  ends it to let go.""", """- `locks.hold` is a call the server answers once the key is held, with the
  lease's id, its fence and how long until `maxHold` revokes it; a CANCEL
  takes it out of its line. `locks.renew` and `locks.release` are calls of
  their own that name the lease, so that they work from any connection. The
  SDK counts `maxHold` from the answer itself, which no renewal moves, and
  aborts the signal there; the store revokes the lease at the same moment.""")
rep("""1. The Rust core: locks and semaphores in memory, the epoch in kv.db,
   fences, the line of waiters and the timer, `hold`, `try_hold`, `maxHold`,
   `lost`, the two places `hold` is refused.
2. The wire and the Bun SDK: the exchange, renewals from the SDK, the
   lease's and the request's ids across connections, `lease.signal`.""", """1. The Rust core: locks and semaphores in memory, the epoch in kv.db,
   fences, the line of waiters and the timer, `hold`, `try_hold`, `maxHold`,
   `lost`, the two places `hold` is refused.
2. The wire and the Bun SDK: `locks.hold`, `locks.renew` and
   `locks.release`, renewals from the SDK, the lease's and the request's ids
   across connections, `lease.signal`.""")
open(p,'w',encoding='utf-8',newline='\n').write(s)
print('ok')
