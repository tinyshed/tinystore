# Testing and Verification

## Tests and assertions

```blood
test "greets" { assert greet("blood") == "hello, blood" }
test "rt" (seed: u64) { provide { std.sys.MemFs } { assert round_trip()? == "hi" } }
```

- `test "name" { ... }` in `*_tests.blood` (batch `"tests"`) allows `provide { ... }` and `?`.
- `(seed: u64)` runs seeds 0..7. Add `mut t: std.Tape` for VM shrinking; native
  uses `std.tape.fresh(seed)` and replays by seed. Both engines allocate strings.
- `assert <bool>` uses `RecordAsserts` in tests and `needs { std.test.Asserts }` helpers;
  elsewhere it traps. `a == b` can show both values.
- Helpers: `std.test.assert_eq(label, got, want)`, `fail_msg(label)`.
- `dbg(expr)` returns the value and prints to stderr (no-op on Wasm; stripped in
  `--release` with `dbg_in_release`). Use `std.Log` in deps (`dbg_in_external`).

## Test layers

- `std.r#test.TempDir` (linear disk): `new()`, `with_prefix(p)`, `new_in(base, p)` need
  `Fs` (first two also `Env`), fail `IoError`; `t.path()`, `t.join(rel)`,
  `close(move t)`, `keep(move t) -> str`.
- `provide { std.sys.MemFs }` keeps `std.sys.Fs` in memory; an owned
  `std.r#test.MemFs.new()` has `write`, `read_text`, `list`, `remove_tree`.
- Fresh state per `provide`: `std.sys.Clock.Test`, `Env.Test`, `Stdio.Capture`, steered through
  `Clock.TestControl`, `Env.TestControl`, `Stdio.CaptureControl`. Stateless: `Clock.Fixed`,
  `Stdio.{Null,BrokenPipe,Full}`, `Random.Fixed`, `Fs.Empty`.

## `blood test` flags

| Flag | Effect |
|---|---|
| `TARGET...` | Non-test file runs sibling `*_tests.blood` + 1-hop callers; `--all-reaching` widens. |
| `-k TEXT`, `--list` | Name filter; list only. |
| `--seeds START:COUNT`, `--seed S` | Sweep (`--seeds COUNT` = `0:COUNT`); refuses named plain tests; not with `--fuzz`/`--replay`. |
| `--fuzz N\|Ns` | VM candidate (N) or timed (Ns) search. |
| `--replay TOKEN` | Replay a `bt1_` token. |
| `--engine vm\|native` | Tape parameters and fibers need `vm`. `--dev` (-O0, default), `--release` (-O3), or `--guard` (rejects `--fuzz`). |
| `--trace TEST\|TOKEN` | One VM case (seeded TEST: `--seed S`): verdict, frames, last 256 events. |
| `--show-output`, `--slowest N`, `--last`, `--failed`, `--update` | Output; N slowest; saved report; rerun failures; `--update` may alter sources. |

No matching test exits `2`.

## `pkg/verify`

```blood
test "zigzag" {
    verify.property(seed: 494, trials: 200) { mut t =>
        let bits = t.draw<u64>()
        zigzag_decode(zigzag_encode(bits)) == bits
    }
}
```

- `verify.property(seed:, trials:) { mut t => ... }` / `verify.check` run tape properties
  (shrinking, `replay:`, `regress:`); `verify.compare` shrinks differential failures.
  `t.draw<T>()`, `pick(n)`, `uint_span(lo, hi)`, `vec(max, elem)`.
- `Model<S, A>`: `init`, `actions`, `step` (`Option<S>`), `check`. Bind once:
  `let sp = verify.spec<M, S, A>(model)`; drivers `explore`/`try_explore`,
  `liveness`/`try_liveness`, `conform`/`try_conform` (`Sut<S, A>`),
  `linearizable`/`try_linearizable`. `verify.simulate`/`simulate_with` need no model.
- The model drivers assert `.Proved` (`linearizable` with `replay` also takes `.Sampled`); `property`,
  `compare` and `sp.campaign` take either. `try_*`, `simulate` and `verify.campaign` assert nothing:
  call `proof.assert_ok()` or `explored.verdict.assert_proved()`. No valid trial is `.Unknown`. Mutation:
  `verify.breaks(mutant, proof, op: .Some(...), kind: .Some(...)).assert_caught()`,
  `verify.assert_all_break(checks)`.
- `Proof<A>`: `.Proved`, `.Bounded`, `.Sampled`, `.Violated`, `.Unknown`. Replay via
  `replay:`/`regress:`, `LinearOptions.replay`, `verify.replay_simulate`; CLI `--replay`
  needs an exact test root taking `(seed: u64)`.

See also: `blood guide std`, `blood map --sig 'verify.*'`.
