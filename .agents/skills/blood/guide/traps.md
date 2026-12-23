# Traps, Gotchas and Current Gaps

## CLI and refusals
- `blood --json check` prints `{ ok, diagnostics }`. Outside a `package.blood` or `workspace.blood` tree, `check`/`test`/`build` exit 2 (JSON: `no_project`).
- `--frozen needs an accepted head`: run `blood check` first.

| Refusal | Fix |
|---|---|
| `untyped_literal` | Annotate/suffix: `let x: u64 = 5`, `5u64`. |
| `unbound_name`, `dot_call` | Check spelling. Use `.Some(x)`/`.None` for values. |
| `syntax_error` | No `/* */`; use `//`/`///`. `region`/`recur` are keywords: use `r#region`. Parenthesize trailing-brace closures in `if`/`while`/`for`/`match` headers. |
| `loop_arity_mismatch`, `infinite_loop_without_type` | `continue(..)` passes all state; `loop` needs `break`/`return`. |
| `moved_read_param`, `region_escape_return` | Read params need `move`/clone; views cannot outlive `provide { std.mem.Arena }`. |
| `totality_violation` | For `requires a < b` on `K: Ord`, `blood check` verifies the trait signature. At specialization, `build`/`run`/`test` must prove the concrete method terminates without effects. |
| `service_wiring` | Declare `fn f() needs { std.os.Libc }`. Use `provide` at the root or in a helper with the service. |

## Runtime traps
Traps: native `blood test` prints `blood trap: <code>` and exits 1. Built programs exit 101 on traps, 1 on uncaught failures.
- Checked: `+ - *` and unary `-` (`integer_overflow`), shift counts (`shift_out_of_bounds`), division (`division_by_zero`). `@overflow(wrap)` wraps arithmetic and masks shift counts; `/ 0` and signed `MIN / -1` still trap.
- Integer conversions never trap; a value that doesn't fit wraps: with `let n: i64 = -4`, `n.to_u64()` is 18446744073709551612. Limit it first: `std.num.max(n, 0).to_u64()`, or `std.num.clamp(n, 0, 255).to_u8()`. A float stops at the type's limits instead, and NaN gives 0.
- `bounds_check` (use `v.get(i)?`); contracts: `requires_violation`/`ensures_violation`; `assertion_failed` (native test: `blood failure: assert failed`); ownership: `empty_read`, `use_after_free`, `double_free`, `change_under_view`.
- `step_budget_exceeded`/`heap_budget_exceeded`/`buffer_copy_budget_exceeded` hit `max_steps`/`max_heap_allocs`/`max_buffer_copies`; put `@budget(max_heap_allocs: 0)` on a test wrapper, not a hot leaf.
- No guaranteed tail calls; use `loop` + `continue(...)`. Hostile keys can slow unseeded `Map`, `Set` and `std.OrderedMap`. Use `std.SecureMap<K, V>`.

## Clone and ownership traps
| Clones | Prefer |
|---|---|
| `Vec.append_cloned(mut v, more)` | `append_move(mut v, move more)` / `append_copy` |
| `Vec.slice(v, a, b)` | `v.view_of()[a..b]` / `v.slice_mut(a, b)` |
| `v.get(i)`, `find(p)`, `filter(k)` | `v.get_view(i)` / `v[i]`; `find_index(p)`; `retain(k)` |
| `Map.get`, `get_str`, `lookup*`; `std.OrderedMap.get`, `*_at` | `get_view(k)`, `get_view_str(key)`, `key_view_at(i)`, `value_view_at(i)` |
| `Map.keys/values/entries` | `keys_view()`, `values_view()`, `for_each`, `into_entries()` |

- `std.buf.get<T>` borrows/traps; `Vec.get`, `std.json.Value.get`/`at` clone: use `get_view`/`at_view`. `to_str()` is owned; drop `.clone()`.
- Avoid slice allocation: `let tail: view str = s[a..b]`.
- `for x in vec` borrows, `for x in move xs` owns. FIFO drain: `v.reverse()`, `v.pop()`; after `v[last]`, `v.truncate(last)`. No `move v[i]`: use `std.Vec.replace(mut v, i, move x)` / `std.Vec.take(mut v, i)`.

## Not here yet
- No imports: only `@prelude` items are bare; use full paths for `std`, `bind`, `cli`, `abi`, `ws`.
- No implicit sharing (`Box<T>` owns one value). No arithmetic overloads or `as`: `==`/`!=` use `std.Eq`, comparisons `std.Ord`; write `x.to_u8()`/`to_i64()`/`to_u64()`.
- No `Map.iter()` or `Vec.iter()`: use `for_each`, `Vec.map`/`filter`/`fold`.
- Second-class closures cannot name failures. Pass literals directly. Inline `Shared.with_mutex` callbacks may `fail`/`?` via `fails E`.
- No `String`/`Substring`: use `str` or `std.bytes.Bytes`. Binary encoding: `@derive(bind.Pack)`.

See also: `blood guide effects`, `blood guide language`, `blood guide std`
