# Performance and Profiling

Measure first: same machine, one change, old and new runs interleaved.

## Which tool

| Question | Command |
|---|---|
| Which `blood` stage is slow or heavy? | add `--self-profile` (or `--self-profile-json`, `--self-profile-trace FILE`) |
| Where does my program spend its time? | `blood profile ENTRY --lines`; `--callers SUBSTR` shows who calls a function |
| What does a function compile to? | `blood profile ENTRY --fn SUBSTR --asm` |
| What allocates, and what's still live at exit? | `blood profile ENTRY --alloc`, `--heap-live` |
| Which traps and spills are left? | `blood profile ENTRY --static`; `--prove` counts checks before LLVM |
| What runs most in a PGO profile? | `blood profile --profdata PATH` (counts, not time) |
| Did it get slower? | `--save TAG`, then `--compare TAG`: exits 2 if instructions, allocations or copies rise |
| Which of two programs is faster? | `--against CMD` runs them in pairs (`--runs` even, 6 or more) |

`blood profile` checks stdout across runs, rivals and baselines; add `--no-checksum` if it varies.

In code: `std.perf.now_ns()`, and per-thread `heap_allocs()`, `heap_bytes()` and `buffer_copies()`. Keep a number or `bool` alive with `x.black_box()`.

## Benchmarks

`blood bench [-k SUBSTR] [--samples N] [--hw] [--save TAG] [--compare REF]` runs every public `bench_*` function (`mut b: std.perf.Bencher` -> `u64`, no `needs`, `fails`, `requires` or type params). Any matched benchmark declaring `needs` exits 1 (`unsupported_service_needs` in `--json`) before running any benchmark:

```blood
pub fn bench_sum(mut b: std.perf.Bencher) -> u64 {
    let acc: u64 = 0u64
    while b.step() {
        acc = acc.wrapping_add(1u64)
    }
    acc
}
```

- Release builds keep overflow checks. Compare with a rival that does too (`rustc -O -C overflow-checks=yes`) for the same CPU.
- Try `blood build` with `--lto thin`, `--opt 3`, or `--pgo generate` then `--pgo use=merged.profdata`. Re-profile after changes.
- `BLOOD_THREADS` (`1..=4096`; `0`, invalid or `>4096` fall back to CPUs) sets `PoolTasks` width up to `Tasks.carrier_limit()`, `BLOOD_JOBS` compiler workers. `BLOOD_OBJ_CACHE=0` turns off the object cache.
- To check hot-path allocations, warm up, then verify `heap_allocs()` and `buffer_copies()` stay flat (per worker in parallel code).

## Budgets and overflow

- `@budget(max_steps: .., max_heap_allocs: .., max_buffer_copies: ..)`: error in `const`, runtime trap (`step_budget_exceeded`, `heap_budget_exceeded`, `buffer_copy_budget_exceeded`) in `fn`. The trap lands on the allocation or copy that broke it. Budgets stop inlining; put them on a private test wrapper.
- `@overflow(wrap)` per function: `+`, `-`, `*`, unary `-` wrap, shifts mask counts; `MIN / -1` and `MIN % -1` still trap. `@overflow(trap)` is the default.

## Hints, SIMD, layout

- `@inline` is a hint, `@inline(always)` forces, `@inline(never)` keeps a hot helper out of line. Split a tiny `@inline` fast path from a `@cold` slow path; never put both on one function.
- SIMD: `std.simd.*.load_slice`/`store_slice`. On x86-64-v3 prefer two `u8x32` with `boolx32.bitmask()` over `u8x64`, and don't use `pdep`/`pext` without a check (slow on AMD Zen 1 and 2).
- Parallelism: `std.tasks.par_for_chunks_mut`, `par_map_dynamic`; pad atomics written by different threads with `@align(128)` or `std.sync.CachePadded<T>`.
- `@derive(Eq, Ord)` compares tags first; `@derive(std.SoA)` stores each field in its own `Vec`.

## Avoiding hidden clones and copies

- Borrow with `v[i]`/`v.get_view(i)`; `std.Vec.get` and `std.json.Value.get` clone on a hit. `std.buf.get` borrows and traps `bounds_check`.
- Byte keys: `Map<Vec<u8>, V>` + `m.index_of_slice(data[a..b])?`; for untrusted keys, `std.SecureMap<Vec<u8>, V>`.
- Reuse buffers: `v.clear()`/`v.truncate(0)` keep capacity; `Vec.with_capacity<T>(n)`, `v.reserve(spare)`.
- Hot output: `std.bytes.Bytes` (`push_byte`, `push_bytes`, `push_str`, `push_u64`, `push_hex`). Use `push_bytes(d[a..b])`, not byte by byte. `write_spare` appends without zero-filling first.
- Repeated `s.byte(i)` on an owned `str` checks where the text lives each time; take `let b: [u8] = s` once.
- Avoid `Vec.remove(0)` in loops (shifts the rest): use `std.VecDeque.pop_front`, a cursor, or `v.reverse()` + `v.pop()`.
- Replace loop scans with a `Map`/`Set`, sort once at the end, and move big buffers instead of cloning.

## Files and sockets

- `std.sys.Poll` is `epoll` on Linux, `kqueue` on macOS and `WSAPoll` on Windows. On Linux, `std.sys.Uring.open` returns `.None` when `io_uring` is blocked; fall back to `Poll`. `std.sys.Net.connect_start` connects without blocking.
- `std.os.SyncMode.Stable` asks for the strongest flush the system has. `.Ordered` is faster on macOS and Linux, but on macOS it only keeps writes in order.
- `std.sys.Fs.mmap_ro_os`/`mmap_ro_fd` are for files nobody else writes. For memory another process may change, use `mmap_shm_ro_fd`.
- `std.sys.caps_snapshot()` (needs `std.sys.Caps`, which isn't in `Host`) reports which optional kernel features really work. Don't go by version numbers.

See also: `blood guide ownership`, `blood guide traps`, `blood guide std`
