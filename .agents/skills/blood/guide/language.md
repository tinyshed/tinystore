# Blood Language

Each `.blood` file belongs to one package. `namespace a.b` runs to the next `namespace` or the file's end. No imports: write `p.thing`, or a bare `@prelude` name (`Vec`, `Option`, `Result`, `Map`, `Eq`). `//` and `///` only; omit `;`. Dot paths, never `::`.

## Definitions & visibility
`pub` exports an item or field. `priv` hides an item; on a field it stops other packages building the struct or writing the field.
```blood
namespace shop.cart
pub struct Line { sku: str, qty: u64 = 1 }
@derive(Copy, Eq) pub enum Status { Open, Paid { at: u64 } }
pub fn Line.total(l: Line) -> u64 { l.qty * 3 }
```
A `T.f` that takes a `T` first is a method. Constructors: `T.new`, `T.from_*`, `T.open`.

## Types & ownership
- `u8..u64`, `i8..i64`, `f32`, `f64`, `bool`, `str`, `[T]`, `[T; N]`, `Vec<T>`, `Option<T>`, `Box<T>`, tuples `(A, B)` (`.0`/`.1`), `view T`.
- Strings: `"$name"`, or `"${user.name}"` for anything longer (`"$user.name"` is `user`, then the text `.name`); types need `Show`. `$$` is a dollar, `r#".."#` is raw, and `s.push(t)` appends (no `+`).
- Struct fields may have defaults; `Row { n: 6, ..old }` takes the rest from `old` (moving fields that aren't `Copy`), `Row { next, n: 0 }` shorthands a local. Recursive structs use `Vec`/`Box`; enums can recurse.
- Enums: `Shape.Pt(3, 4)` or `.Pt(3, 4)`; a sole named field sits at position 0 (`Option.Some(x)`, `.Ok(v)`, `.Err(e)`); multi-field use braces `.Note { tag: "ok" }`; units `.None`, `.Empty`. No bare `Some(x)`/`Ok(x)`: write `.Some(x)` where the type is known, else `Option.Some(x)`.
- `type Percent = u64 where self <= 100` traps on violation; `Percent.check(n)` -> `Option`.
- `let` is mutable (no `mut`). Params are read borrows unless `mut`/`move`; repeat at call sites (dot receiver `mut` automatic). `@derive(Copy)` copies; `linear` consumes once; others affine (move/`.clone()`).

## Pattern matching
`if x is .Some(v)`, `k is .A | .B`, `let .Some(v) = x else { return }`, `match x { .Some(v) if v > 0 => v, .Some(_) => 0, .None => 0 }`. `match` is exhaustive; `Row { a, .. }` skips the rest; no range/slice patterns; guards only read. `is` binds tighter than `??`.

## Loops
```blood
for i in 0..n { }     // or 1..=n
for x in xs { }       // borrow
for x in mut xs { }   // edit in place
for x in move xs { }  // consume Vec
loop (i: u64 = 0, acc: u64 = 0) {
    if i > n { break acc }
    continue(i + 1, acc + i)
}
```
`if`/`match` are expressions; `for` may take `else`; `break val` is the loop value; bare `break`/`return` yield `()`. Stateful loops end every path in `continue(..)`/`break`.

## Generics & traits
`fn twice<T>(x: T, f: T -> T from { f }) -> T { f(f(x)) }`. Type args infer from arguments and expected type; write explicit `<Line>` only when unconstrained. Plain `<T>` on `fn`/`impl`/`trait` requires `Discard`; `?Discard` accepts linear values. `struct`/`enum` headers have no implicit `Discard`; `<T: Discard>` opts in. `@derive(...)` writes impls; `==`/`!=` dispatch via `std.Eq`, `< <= > >=` via `std.Ord` (only operator traits; arithmetic built-in). `.clone()` is built in: never derive it, and never `impl` a structural trait (`std.Clone`, `std.Copy`, `Discard`). No `as`: write `x.to_u64()`.

## Functions, failures, closures
`fn f(x: T) -> U needs { S } fails { E }`: return type precedes `needs`/`fails`; optional `requires cond`, `ensures { r => cond }`. `fail .Bad { code: 42 }` picks the unique `fails` variant. `?` propagates, `??` defaults, `catch { E { .. } => v }` handles: name the variant of an enum error, join patterns with `|`, and pass other errors on with `_ => ?`. Closures are second-class (inline only): `xs.filter { x => x.ok }`, `{ (a: T, b: T) -> Ordering => b.n.cmp(a.n) }`; zero-arg `retry() { refresh() }` / `{ => refresh() }` (argument). Types: `A -> B` (bare read borrow, right-assoc), `() -> R`, `(A, B) -> R`, `(mut T) -> R`; clauses `from { ... }` then `fails E`.

See also: `blood guide std`, `blood guide ownership`, `blood guide effects`
