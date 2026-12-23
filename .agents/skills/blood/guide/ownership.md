# Ownership and Memory

One writer or many readers, with **no lifetime syntax**: a place is a local or a path into one, and the checker works out where each view came from (its **origins**). There's no hidden reference counting, and you copy with `.clone()`. A slice `s[a..b]` is a view too, even as a `str`. You can return a slice of a borrowed parameter; to keep an owned `str`, in a field or a `Vec<str>`, write `s[a..b].clone()`.

## Words
- **Owner**: frees; `.clone()` duplicates. `.to_owned()` turns a `view str`/`view T` into an owner; a slice uses `.to_vec()`.
- **View**: read-only borrow (`let w = v[0]`); `view str`/`[T]` borrow storage; plain `str` owns, `-> view str` lends.
- **Holder**: holds a view (local, `view T` field, `Vec<view T>`, return); loan ends at last use.

## Call sites
| Param | Meaning |
|---|---|
| `x: T` | read borrow |
| `mut x: T` | exclusive borrow; may write |
| `move x: T` | takes ownership (`let File { fd, .. } = move f`) |

Write read param: `cannot_mutate_immutable_borrow`; move out: `moved_read_param`. `for x in move xs` items pass with or without `move`; sinks (`Vec.push`, `Map.insert`) store by `move`.

## Rules (refusal)
1. Call states access; direct arg-0 `mut` args evaluate first (`v.push(v.len())`), rest reserve (`call_aliases`, `aliased_call_arguments`).
2. `move s` is gone until reassigned (`use_after_move`). A field can move out alone; refill it before using the whole struct.
3. Loan ends at holder's last use.
4. Live view blocks writes to its place; sibling fields writable (`live_view`).
5. `mut` call conflicts only with places the callee changes.
6. `rows[i].n = ..` writes in place; `let r = rows[i]` views (`live_view`).
7. `mut` place empty between statements, full at exit (`mut_place_empty`).
8. Copy out of element, never move (`move_from_index`); plain bits move.
9. Returned view carries sources' origins (`from { a, b }` sets ceiling); locals cannot escape (`view_escapes`).
10. Arena slice confined to its `provide { std.mem.Arena }` block (`region_escape_return`).
11. `view T` field keeps lender live through holder move/clone.
12. `Vec<view str>` accepted (`std.text.split_views`); `Vec<str>` never views.
13. Closures second-class: pass literals directly (`second_class_closure`).
14. View cannot outlive its lender's block.

## Zero-RC buffers
- 64-bit `buf<T>` is 24B `{ ptr, len, cap }` (`Vec`); `Box<T>` is 8B. `str` is 24B, <=23 inline.
- No hidden refcounts/CoW. `Shared<T>`, `Channel<T>`/`Sink<T>`, `std.sys.Waker` use atomics. Recursive enum cells are headerless, uniquely owned, deep-copied on `.clone()`.
- Static (`cap == 0`) and borrowed text are never freed in place.
- `v[i]`, `v[i].field`, `for x in v`, `Map.get_view` view until last use, never an owner; `Map.get`/`Vec.get` clone, `get_view` borrows.

## Linear types
`linear` releases once (`linear_not_consumed`); `defer`/`errdefer` unwind in reverse on structured exits.
- `Shared<T>` is `linear`: `new`/`release`, `new_mutex`/`release_mutex`, `release_with(move x) { move v => ... }`. `x.share()` inside `fork { ... }`.
- Also linear: `std.os.Fd`, `DirFd`, `Task<T, E>`, `kv.KvDb`.
- `Option<linear T>`: `if x is .Some(v)` borrows a local unless `move x`; fresh linear `let .Some(v) = x else { return }`.
- `T: ?Discard`: `Vec.new_linear<T>()`, `push_linear`/`pop_linear`, `Vec.drain_with(move v) { move x => ... }`.
- Swap: `std.mem.take(mut x)`, `replace(mut x, move v)`, `Vec.replace`/`Vec.take`.

## Clone ladder
1. Borrow: `view`, `get_view`, `get_view_str`, `view_of`/`view_of_mut`.
2. `move` into a single-caller sink.
3. `.to_owned()`/`.to_vec()` own what a view shows; `.clone()` duplicates an owner.
`as_*` borrows, `to_*` copies, `into_*` consumes, `from_*` constructs. Views don't keep buffers alive; reuse `Vec`/`Bytes` with `.clear()`.

See also: `blood guide std`, `blood guide language`, `blood map --sig std.text.split_views`.
