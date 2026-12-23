# Effects, Errors and Diagnostics

## Signatures

`fn f(x: T) -> U needs { S } fails { E }` — return first; tests infer `fails`.

- `needs { .. }`: services/bundles the body uses; never layer/value/fn (`effect_kind_mismatch`).
- `fails { .. }`: error types (struct/enum satisfying `Discard`; else `invalid_error_type`); a `fail` the row doesn't name is `unhandled_failure`.
- `service S default L`: `main` can't build an `L` that can fail or has params, `let` or `defer`/`errdefer`; tests write `provide`.

## Services and provide

Roots (`main`, tests) wire `provide { L } { .. }`, and `main` leaves what it provides itself out of its `needs`. Helpers need authority for host services (`service_wiring`).

```blood
test "clock" {
    provide { std.sys.Clock.Fixed } { assert std.sys.Clock.now() == 0 }
}
```

- One `provide` sorts deps and drops stateful layers LIFO. Wrapping layers (`layer S.Wrap: S needs { S }`) stack left to right above the base regardless of base position (`provide { S.Live, S.Auth, S.Log }` puts `S.Log` closest to the body).
- Single-service layers are bare (`S = L` disambiguates); `bundle B = { A, C }` groups layers; `provide { std.sys.Host }` is roots-only, lazy.
- Layers take `view`/`move` state (`mut`: `layer_captures_borrow`), may declare `fails`, bind `let` steps, and register `defer`/`errdefer` calls (one direct non-generic call, no nested args; `errdefer` cannot fail); ops narrow/omit the op's `fails`.

## Failures, `?`, `??`, try/catch

```blood
@derive(Copy, Show) struct TooBig { n: u64 }

fn checked(n: u64) -> u64 fails { TooBig } {
    if n > 100 { fail TooBig { n } } else { n }
}

fn use(x: u64) -> u64 {
    let a = try { checked(x)? } catch { TooBig { .. } => 100 }
    a + (checked(x) ?? 100)
}

pub fn main() -> u8 needs { std.sys.Stdio } {
    try { let _ = checked(200)?; 0 } catch { e => { std.sys.Stdio.eprintln("app: $e"); 1 } }
}
```

- `fail .NotFound`, `fail .Bad { code: 42 }`, `fail .Bad(42)` infer the type from the unique `fails` variant.
- `?` propagates; on Option/Result values it early-returns `.None`/`.Err(e)` when the fn returns that enum. `??` defaults a failure or `.None` (right-associative). `try f()`, or `try { .. }` with no `catch`, turns one error type into a `Result<T, E>`.
- `try { .. } catch { .. }`: name an enum error's variant; `|` joins patterns, even across error types; cover every failure or end `_ => ?` / `_ => v`. `SilentCatch`/`EmptyCatchSwallow` warn on dropping catch-alls or `()`/`""` arms.
- `catch` guards must be pure read-only: no assignment, mutation, move, `defer`, `fail`, or `needs` calls (`invalid_pattern_guard`).
- `main` returns `()` or its `u8` exit status. Uncaught failures print `blood failure:` and exit 1; catch them to say more.
- A last arm `e => ..` catches what the earlier arms leave. If that's one error type, `"$e"` prints it (with `Show`). If it's several, `e` can only be raised again (`fail e`), so give each type its own arm: `std.sys.IoError { path, kind } => ..`.

## defer and errdefer

```blood
fn write_line(path: str, line: str) -> () needs { std.sys.Fs } fails { std.sys.IoError } {
    let fd: std.os.Fd = std.sys.Fs.open(path, std.sys.OpenHow.Truncate)?
    defer std.sys.Fs.close_quiet(move fd)
    std.sys.Fs.write_all(fd, line)?
}
```

- `defer action` runs reverse on fallthrough, `return`, `?`, `fail`, `break`, `continue`; traps skip defers. `errdefer action`/`errdefer { .. }` runs only on failure and cannot fail.
- `defer close(move fd)?` propagates on normal exit; an existing failure wins during unwinding. Handle cleanup errors locally before returning a linear value, or the transfer is cancelled (`linear_not_consumed`).
- Jumping out of an action (including `?` early return) is `jump_out_of_defer`.

## Diagnostic codes

| Code | Raised when / fix |
|---|---|
| `unhandled_failure` | `try`/fn misses a failure: catch or add to `fails` |
| `unreachable_catch_arm` | arm for impossible failure: delete or fix body |
| `service_wiring` | `provide` capability fn cannot hold, or no provider: add `needs` or provide at root |
| `missing_provider` | layer needs unprovided service: add to same `provide` or `needs` one level up |
| `ambiguous_provider` / `provider_cycle` | duplicate provider / cyclic providers |

`blood --json check`: `ok` + sorted `diagnostics`.

See also: `blood guide language`, `blood guide ownership`, `blood guide traps`.
