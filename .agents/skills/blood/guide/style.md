# Style and Idioms

Each entry has a `name: str` and an `ok: bool`. This loop collects the names of
successful entries:

```blood
let names: Vec<str> = []
for entry in entries {
    if entry.ok {
        names.push(entry.name.clone())
    }
}
```

The comprehension says which names belong in the list:

```blood
let names = [entry.name.clone() for entry in entries if entry.ok]
```

The `.clone()` stays: each name belongs to the new list, and the copy is worth
seeing.

## Everyday idioms

- Write plain `let`, omitting `;`, binder types, generic arguments, and numeric
  suffixes when context fixes them; keep one cue like `0u8` when ambiguous. Use
  `xs.len()` and leading-dot variants like `.Some(v)`.
- Name every variant in a match; for one case write `if x is .Some(v) { use(v) }`.
  Hand owned values on with `match move x { .. }`.
- Use `m.get_view(k)` when a borrow will do; `m.get_cloned(k)` clones.
  `m.get(k) ?? d` gives a fallback on a miss, but still clones on a hit.
- Use `errdefer close(move h)` for failure cleanup.

## Which states are possible?

This door can be open and locked at once:

```blood
@derive(Copy) pub struct Door { pub open: bool, pub locked: bool }
```

This one cannot, so nobody has to check:

```blood
@derive(Copy) pub enum Door { Open, Closed, Locked }
```

## Packages, folders, files

`Package { name: "ui.desktop" }` in `pkg/ui/desktop` matches
`namespace ui.desktop` and the folder. Internal subfolders keep the parent
namespace without a manifest. Child `package.blood` marks only capability, FFI,
or optional-dependency boundaries. Fold three or more `x_*` files into `x/`.
Tests use `*_tests.blood` in `Batch "tests"`; app folders and app package names
use kebab-case.

## Visibility

Bare items are public today. Mark exports and exported fields `pub`, hidden
items and fields `priv`. Sibling files in the same package and namespace can
call a private free function by its short name. A private method stays in its
file.

## Build DSLs from functions

Pass the builder first in a helper or use it as the method receiver. Put options
next and the callback last:

```blood
ui.kit.card_toned(mut v, "account", .Elevated, theme) { v =>
    ui.kit.section_heading(mut v, "title", "Account", theme)
    v.text("name", name, ui.StyleId.none())
}
```

Single-item helpers and value records omit the callback. Callers use scoped
blocks. Primitive `open_*` groups require an immediate `defer v.end(move g)`
and a direct `body(mut v)`; when `v.begin_memo(...)` returns `.Some(g)`,
close it with `v.end_memo(move g)`.

## Fluent configuration

A configuration step like `with_confidence` returns a configured `Self`: a
`Copy` receiver borrows so the base stays reusable, while an owning receiver
takes `move`.

```blood
let base = std.perf.stats.VerdictConfig.default()
let ship = base.with_confidence(990).with_min_effect(30)
```

For one field, use
`std.perf.stats.VerdictConfig { min_effect_permille: 50, ..base }`.

## Tuned kernels

When tuning obscures the operation in a dedicated file, add exactly three `//`
lines after any license above `namespace`:

```text
// Kernel: unescape_into uses SIMD to copy runs of non-quote bytes at once.
// Reference: pkg/csv/csv_tests.blood#ref_unescape
// Test: pkg/csv/csv_tests.blood#SIMD unescape_into matches scalar reference across short fields, lone quotes, and high bytes
```

`Kernel` names the operation and technique, `Reference` gives the scalar
implementation as `path#symbol`, and `Test` gives the exact test title comparing
both on the same inputs.

See also: `blood guide language`, `blood guide naming`, `blood guide ownership`,
`blood map --sig std.perf.stats.VerdictConfig`
