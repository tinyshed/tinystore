# FFI, C ABI and WebAssembly

`extern service`, `@export`/`@c_fn` and `std.os.Libc` need `ffi: Ffi { symbols: [...] }` (exact or trailing `*`). Include Objective-C selectors and classes, `"_Block_copy"` for `@objc_block`, and `"@indirect"`, which no `*` covers. `std.os.Libc` alone: `Ffi {}`. External deps using FFI directly or indirectly need `Dep { allow_ffi: true }` or a root `Grant { via, allow_ffi: true }`; list callbacks in `allow_callbacks`. With `allow_ffi`, `main` or tests can `provide` a direct dep's service without `ffi`.

C build: `Ffi` fields `common`, `macos`, `linux` and `windows`, each a `Link` with `c_sources`, `include_dirs`, `c_flags`, `libs`, `lib_dirs`, `frameworks` or `ld_flags`.

## Imports: `extern service`

`extern service Name { fn op(p: T) -> R = "c_symbol"; }`

- `[T]`/`mut [T]`: `(ptr, size_t)`; `@ptr [T]`/`Option<[T]>`: flat `T *` (`None` -> `NULL`).
- Flat `@repr(C)` structs/tagged enums: `s: S` is `const S *`, `mut s: S` `S *`, `move s: S` `S` by value (`NSRange`); `@repr(transparent)` by value unless `mut`; returns by value (also `@export`).
- `std.ffi.CStr`: NUL-terminated `const char *`; `c"..."` static; `from_str`/`from_bytes` need `std.mem.Arena`, fail `std.Malformed` on NUL.
- `fails { std.os.Errno }`: negative result fails with errno.
- `std.ffi.{Ptr, MutPtr}`: `from_raw`/`read`/`write`/arithmetic need `std.Unsafe` (local `ffi` only); `raw`/`null`/`is_null` don't. `CSize.from_u64`/`to_u64`.
- `@objc`/`@objc_class`/`@objc_super`: handles need `@repr(transparent) struct Obj { priv raw: u64 }` (`priv` required; `pkg/objc` or one-`priv`-variant `u64` enum).
- `@objc_block("once"|"repeatable") fn mk(f: A -> R) -> objc.ObjcBlock<fn(A) -> R>` (`OnceBlock` for `"once"`, no `fails`): `f` is a closure type, type arg `fn(...)` (closures are second-class). Linear 64-bit Darwin heap block; release via `objc.block_release`/`once_block_release` (`BlockSys`, `DarwinBlockRuntime`); `"once"` traps on 2nd call. Captures copyable values (`"once"` also moves owned; no borrows/`mut`/`linear`/pinned/atomics/align>16); may run off-thread.

## Exports: `@export`, `@c_fn`

`@export("f") pub fn f(s: [u8], mut e: [u8]) -> i32`: non-generic, no `fails`, `needs` only non-`@indirect` `extern service`s. Wire `provide { L }` in a needs-free local-FFI export (nest `std.Unsafe` if needed).

- `[T]`/`mut [T]`: `(ptr, size_t)`; `(NULL, 0)` empty, `(NULL, n>0)` traps; `mut` disjoint. No slice returns: `Ptr<u8>` + `mut u32`, or pack `u64`.
- Only `@c_fn` callbacks marked `signal_safe: true` can be signal handlers.
- `NULL` for `CStr` traps on entry, even on wasm32. Use `Option<CStr>` if nullable. Native `staticlib`/`cdylib` entries (except `signal_safe`) return zero on trap. Check `blood_last_trap_code()` immediately on the same thread (0 = success).

## `abi.C`, `bind.Pack`

`@repr(C)` structs/unions (union fields share offset 0) and `@repr(C, uN|iN)` payload enums are ABI shapes.

```blood
@repr(C) @derive(abi.C, Copy)
pub struct Quad {
    rect: simd<f32, 4>
    color: u32
}
```

- `abi.C.c_decl(Option<Quad>.None)` -> C11; `abi.c_header("TYPES_H", [d1, d2])` joins them.
- `@derive(abi.C)` on non-generic `fn`/`extern service` -> `C_for_<name>() -> str` (`@export` name).
- `@derive(bind.Pack)`: `v.pack(mut out)`, `bind.reader(b)?`, `bind.Pack.unpack(b, mut r)?`, `bind.finished(b, r)?`.

## Builds

`blood build`:
- `PKG --emit cdylib --emit-header out.h -o libfoo.so`: hidden-runtime shared lib.
- `PKG --emit staticlib --target ios-arm64 -o libfoo.a`: Apple arm64 (per slice), Linux x86-64/arm64 (glibc/musl; not Android).
- `app.tick --dev --emit dylib --state-type app.State -o tick.dylib`: hot-reload for `--export-rt` host.
- Apple: `ios-arm64`, `ios-sim-arm64`, `maccatalyst-arm64`; `tvos`/`visionos`/`watchos` + `-arm64`/`-sim-arm64`. `BLOOD_IOS_SDK`, `BLOOD_XROS_SIMULATOR_SDK` etc. set SDKs.
- `--emit-header` roots `@export`s; declares `blood_thread_enter`/`leave`, `blood_last_trap_code`/`msg`, `blood_cdylib_last_trap` (`--rt-prefix NAME` renames).

## WebAssembly

`blood build app.main --target wasm32-wasip1 -o app.wasm` (or `wasm32-unknown-unknown --emit cdylib`, `--export-memory`). Single-threaded (`Tasks.width() == 1`; `PoolTasks` runs inline). WASI: `std.sys.Stdio` only. SIMD128 on (`BLOOD_CPU=-mno-simd128` off). Wasm `ld_flags`: `--allow-undefined`, `--export-memory`, `-L<dir>` (`-pthread`, `-Wl,-rpath,<dir>` native-only; `wasm-ld` rejects); else `BLOOD_WASM_LD`.

- Imports: `extern service` + `ffi.symbols`; Wasm `common: Link { ld_flags: ["--allow-undefined"] }` needs its own package.
- Buffers: `[T]`/`mut [T]` or `Option<Ptr<T>>`/`MutPtr` + `CSize`. JS: `u32` signed (`x >>> 0`), `u64` `BigInt`; rebuild views on `memory.grow`.
- Scratch: `e.blood_alloc(n, 16) >>> 0` (0 fails), `e.blood_free(p, n)`; call `__wasm_call_ctors()` once if exported.

See also: `blood guide std`, `blood map --sig 'abi.*'`.
