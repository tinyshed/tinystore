# Can the port be a library?

An SDK loads the core into its own process, so before anything more is ported I
wanted to see the port loaded by Bun, on Linux and on Windows. `cabi/` puts kv behind
four C functions, `try.ts` calls them, `try_worker.ts` is one of its threads.

| Question                             | Answer                                                       |
|--------------------------------------|--------------------------------------------------------------|
| A shared library, called from Bun    | Works on Linux x64 and Windows 11 x64, 2.6 and 2.2 MB        |
| Several threads on one store         | Works, 4 workers of Bun, see below                           |
| All four engines on Windows          | Work: every scene gives the Rust's answer                    |
| Alpine                               | **No.** "musl targets support static executables only"       |
| A static library on Windows          | No, says `docs/targets.md`. Our Go SDK loads the DLL         |
| macOS and Linux on arm64             | Not tried. Its docs list both, and test macOS arm64 in CI    |
| macOS on Intel                       | Not tried. Its docs say it is only cross-compiled, never run |

A read through Bun takes 5.7 µs on Linux and 6.9 on Windows, a write without
waiting for the disk 46 and 51.

## What we learned

- **A `linear` type can't be shared between threads.** `std.sync.Shared` wants
  `Shareable`, and no `linear struct` is. `Kv` is one, so that nobody forgets to
  close it. `build.sh` takes the word away in its copy. A real library needs another
  way: an inner type that is not linear, and the linear one around it.
- **Only an `@export` function may `provide` SQLite.** What it calls says `needs`.
- **Matching a claimed box as a tuple passes `check` and fails to build.** Take the
  ticket and open it in a line of its own, as the compiler's own packages do.
- **Windows keeps SQLite's own locks.** The ones in `shim.c` are written on pthreads.

## Windows beside the Rust

One pass, 24 December 2026, Windows 11, Ryzen 7 7700, low priority, so only the
big differences mean something. The port is within 25% of the Rust or faster in all
scenes but two, where many callers write at once:

| Scene                  | rust  | blood |
|------------------------|-------|-------|
| `kv-fill`, 64 callers  | 143k  | 44k   |
| `kv-set-os`, 8 callers | 25.8k | 7.6k  |

On Linux both are level. I did not look for the reason.

## Running it

`build.sh` in the lab's container, then `bun try.ts <library> <empty directory>`.
`windows.sh` builds the DLL on Linux and needs the headers and libraries of a
Visual Studio at hand, mounted read-only; nothing is installed on Windows:

    docker run --rm --volumes-from tinystore-blood-lab
        -v "C:\Program Files (x86)\Windows Kits\10:/winsdk:ro"
        -v "<Visual Studio>\VC\Tools\MSVC\<version>:/msvc:ro"
        tinystore-blood sh /src/blood/experiments/library/windows.sh
