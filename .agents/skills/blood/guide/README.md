# Blood guides

Short reference cards built into the `blood` binary. They work offline and outside a project.

`blood guide` prints a one-screen start, `blood guide std` the everyday `std` signatures, and `blood guide <topic>` one of these cards:

| Topic | Covers |
| --- | --- |
| [`language`](language.md) | Syntax, types, structs/enums, pattern matching, traits, generics, loops, closures, visibility |
| [`ownership`](ownership.md) | Borrows, mut/move at call sites, linear types, 24-byte buffers, views, clone ladder |
| [`effects`](effects.md) | needs/fails/provide, try/catch, ?/??, defer/errdefer, diagnostic codes |
| [`bytes`](bytes.md) | Bytes, [u8], str vs Vec<u8>, what copies vs borrows, UTF-8, Reader/Writer, bind.Pack |
| [`packages`](packages.md) | package.blood, workspace.blood, blood pkg, blood toolchain, and a list of Blood's own packages |
| [`concurrency`](concurrency.md) | Tasks, PoolTasks, scoped parallelism, channels, Mutex, atomics, cancellation |
| [`testing`](testing.md) | test blocks, assert, dbg(), TempDir, MemFs, blood test flags, --seeds, pkg/verify |
| [`ui`](ui.md) | pkg/ui native GUI, pkg/tui terminal UI, pkg/terminal (App, Style, tokens) |
| [`perf`](perf.md) | blood profile, blood bench, @budget, @overflow, SIMD, hidden clones, files and sockets |
| [`ffi`](ffi.md) | Declaring C code, extern service, @export, abi.C, library builds, WebAssembly |
| [`style`](style.md) | Everyday Prefer/Avoid idioms, package/file layout, visibility, fluent config, build DSLs |
| [`naming`](naming.md) | Canonical vocabulary, lookup/ownership suffixes, predicates, avoiding stutter |
| [`traps`](traps.md) | Common compiler/runtime traps, CLI refusals, and what Blood does not have yet |

## Changing a card

1. Edit the card here, never `compiler/drive/guide_data.blood`. [`topics.tsv`](topics.tsv) holds each card's title, summary and size limit; copy a changed summary into the table above.
2. Put its `blood` code in [`examples.blood`](examples.blood) too, so CI compiles it. Code that needs `pkg/ui` goes in [`guide_tests.blood`](../../pkg/ui/app/guide_tests.blood).
3. Run `bdev gen-guide --out compiler/drive/guide_data.blood`.

`<!-- include: path -->` on its own line pulls in a whole file. `packages.md` uses it for the package list.
