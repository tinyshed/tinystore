# Concurrency and Parallelism

Task code `needs { std.tasks.Tasks }`. Provide `std.tasks.PoolTasks` in `main` or a test (OS threads; inline with `width() == 1` on `wasm32`). `main` omits `Tasks` from `needs`.

`blood test --engine vm` runs `std.tasks.Tasks.Deterministic` on fibers. Add `std.tasks.SimClock` for virtual time. Natively, deterministic forks run inline: the first `race` arm can beat a shorter sleep. `SimClock` stays at zero and skips sleeps. `std.tasks.sleep` can block.

## Scoped tasks
- `scope { ... }` joins on exit. With `scope(max_concurrency = N)`, waiting forks may run queued work.
- `fork { expr }` -> linear `Task<T,E>`; `Task.join(move t) -> Result<T,E>`, `Task.join_ok(move t) -> T` (tasks that can't fail), `Task.cancel(move t)` (scope joins).
- `all { a(), b() }`: failure cancels and joins siblings, then propagates. `race` cancels siblings on first result and joins all. `race_ok` waits for first success, else returns first error.
- `with_timeout(d) { ... }` cancels, joins, fails `std.tasks.Timeout` (`d <= 0` immediately); blocked work needs concurrent `Tasks`.
- `scope_token()->CancelToken` (`is_cancelled`,`cancel`); `CancelSource` (`new`,`token`,`share`,`cancel`,`close`). Cancelling wakes `sleep`, `CancelToken.wait`, `WaitFlag.wait_cancel`, `Channel.recv`/`send` and, except on VM fibers, `wait_any`. It doesn't wake `Semaphore.acquire` or `Latch.wait` (use `_timeout`).

## Parallel CPU work
`std.tasks.Tasks.width()` gives `PoolTasks` parallelism.
- `par_map(items, f) -> Vec<U>` preserves order; `par_for(items, f)` visits all items even if cancelled.
- `par_map_dynamic(items, chunk_len, f)` work-steals; `par_for_chunks_mut(items, chunk_len, f)` gets `(chunk_index, disjoint mut slice)`, `chunk_len == 0` traps; cancelling skips no chunk.
- Workers reach only `shareable` services and state (`Mutex`, `Atomic`). Channels, locks and most `std.sys` I/O lend the slot while threads remain; most `std.os`, `Bytes.read_from_fd` and C calls don't.

## Atomics, Mutex, Shared
- `std.sync.Atomic<T>`: inline `Portable + Shareable` int/bool. `Atomic.new(move v)`, `a.load(o)`, `a.store(v, o)`, `Atomic.into_inner(move a)`; ints add `fetch_add(v, o)`; `a.compare_exchange(expected, desired, ok, fail) -> (T, bool)`; `std.sync.Ordering.{Relaxed,Acquire,Release,AcqRel,SeqCst}`. Borrow across scoped `fork`s; `Shared.new_atomic<u64>(0)` escapes.
- `std.sync.Mutex<T>`: inline linear zero-heap lock. `Mutex.new(move v)`, `m.with { mut v => ... }` (borrows without `mut`), `Mutex.into_inner(move m)`. Re-entry/poison trap; failure unlocks.
- `std.sync.Shared<T>`: linear atomic-RC. `new(v)`, `share()` (in `fork`), `with(f)`; `new_mutex(v)`, `Shared.with_mutex(s, f)` (forwards `fails`), `try_with_mutex`; release: `Shared.release`/`release_mutex`/`release_atomic`.

## Channels
`std.sync.Channel<T>`: linear MPMC FIFO, `T: ?Discard + std.Portable`. `Channel.new(cap)` (0 = unbounded).
- `ch.try_send(move item)` gives `.Ok(())`, `.Err(.Full { item })` or `.Err(.Closed { item })`; `ch.try_recv()` gives `.Ok(item)`, `.Err(.Empty)` or `.Err(.Closed)`.
- `ch.send(move item)` blocks; `ch.recv() -> T fails { ChannelClosed }` blocks until item or closed-empty. In a cancelled scope both answer closed instead of waiting.
- `Channel.close(ch)` wakes waiters, keeps handle; consume: `Channel.release(move ch)` (discardable `T`) or `close_drain(move ch) { move item => ... }`/`into_vec(move ch)` (linear `T`).
- Sinks: `ch.sink()`, `Sink.share(s)`, `s.try_send`/`s.send`, `Sink.close(s)` (all producers), `Sink.release(move s)` (last sink closes and wakes).
- Close inputs before joining; bounded outputs before joining blocked senders.
- `std.sync.WaitFlag` signals without an fd: `new()`, `notify_all()`, `wait_timeout(timeout_ns) -> bool`, `WaitFlag.close(move f)`.

See also: `blood guide language`, `blood guide std`, `blood map --sig std.tasks.par_map`
