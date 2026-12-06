# A private child under Node on Windows stops answering part way through a large answer

Measured on 2026-11-10 on this machine: Windows 11 Pro 10.0.26300, Node
26.4.0, Bun 1.4.2, `tinystore` built for release from `main` at `02231bd0`.
Everything under "What was measured" was observed; "What is not known" is
guesswork and marked as such.

## What a program sees

A call that brings a large answer through a private child (`open(dir, {
private: true })` in the Bun and Node SDK, run under Node) now and then never
returns. The connection stays open and silent. The next call on the same
store is answered, because the child exits when that call's bytes reach it and
the SDK starts another child.

CI has shown it twice as a timeout of the Node suite on `sdk
(windows-latest)`, the same test both times, 2026-11-03 (run 41657311635,
attempt 1) and 2026-11-10 (run 42734713449, attempt 1):

    files through a private child › slice reads a range as Blob.slice takes one,
    from a large file or a small one (60005 ms)

## How to see it here

The scripts are in this folder. They import the SDK from
`D:/dev/projects/tinystore/sdk/js/src/index.ts` by its absolute path, so a
worktree's SDK is not what they run; the server they start is whatever
`TINYSTORE_BIN` names.

    export TINYSTORE_BIN=<a release build>/tinystore.exe
    cd D:/dev/projects/tinystore/sdk/js
    for p in 1 2 3 4 5 6; do (node <this folder>/stress-slice.ts 2000 > /tmp/s-$p.log 2>&1; echo "$p: $?") & done; wait

- `stress-slice.ts <rounds>`: the two tests around the hang, in a loop in one
  process: a 3 MiB file read whole twice, replaced, read again for its
  `ConflictError`; then a 5 MiB file put and its bytes 1,000,000 to 4,000,000
  read with `slice`. A step that does not settle in 30 s is named and ends the
  run with exit code 1.
- `stress-tap.ts <rounds>`: the same, with every frame on the child's stdin
  and stdout parsed beside the SDK. When a step hangs it prints the last
  frames each way, how much of an unfinished frame has come, the child's
  stderr and its exit. `STRESS_THREADS=1` adds each thread's wait reason.
- `stress-way.ts <rounds>`: `stress-slice.ts` with `STRESS_WAY=sidecar` for a
  sidecar instead of a private child.

## What was measured

| Run                                                            | Result                                            |
|----------------------------------------------------------------|---------------------------------------------------|
| Node, private child, one process, 20 rounds                    | passes, 1 s                                       |
| Node, private child, six processes at once, 2000 rounds each   | all six hang, between round 3 and round 181       |
| Bun, private child, six processes at once, 1500 rounds each    | all pass, 220 s                                   |
| Node, sidecar (named pipe), six processes at once, 1500 rounds | all pass, 216 s                                   |
| The Node suite's `blobs.test.ts`, 120 runs, four at once       | all pass: the suite alone does not load it enough |

Every hang, 18 of 18 looked at, is the same step, `slice of the film`, and the
same place in it. `tap-report.log` is one of them:

- The answer is a RESPONSE of 1,048,567 bytes, a DATA of 1,048,567, a DATA of
  902,887 and the stream's last frame. The server needs no credit from the
  client for it: the three pieces fit the stream's 2 MiB.
- The client received all of the first two frames and 786,414 bytes of the
  third's body: 2,883,584 bytes since the RESPONSE began, which is exactly
  eleven of the writer's rooms, `WRITE_ROOM` = 256 KiB in
  `crates/cli/src/connection.rs`. The twelfth and last room, 116,609 bytes,
  never arrived, and nothing after it.
- The child was alive. One of its threads waited in the kernel for I/O
  (`Executive`), which is the read of stdin; no second one did, so no write
  was blocked.

A build with prints in the writer (`diag-prints.patch`, never committed) says
why, the same line in six hangs of six, `diag-build-report.log`:

    DIAG write_frames: flush gave Error { kind: WriteZero, message: "failed to write whole buffer" }
    DIAG write_frames: the writer leaves

So the write of the last room, which `tokio::fs::File` runs on its blocking
pool as std's `write_all` on the handle `frames_out` cloned from stdout, got
`Ok(0)` from `std::fs::File::write` for bytes that were not empty: `WriteFile`
on the pipe succeeded and wrote nothing. `write_all` turns that into
`WriteZero`, and the error surfaces at the pass's `flush`.

What follows is in the code as it stands:

- `write_frames` breaks out of its loop on any error and leaves, setting
  `output.gone` and notifying `output.drained`.
- `read_frames` reads `output.gone` only at the top of its loop, and the
  `drained` notification wakes its `select!` only while the pipe is full. It
  is parked in `reader.read`, so the child stays up, with no writer, until
  the client sends something. Then the reader loops, sees `gone`, the drain
  ends at once, and the process exits 0 logging `stopped`.
- The client meanwhile waits for the rest of a frame that will never come.
  Nothing tells it the connection is dead until it sends its next call.

## What is not known

- **Why `WriteFile` returns success with nothing written.** The child's end
  of a pipe Node makes for `stdio: 'pipe'` is a synchronous handle, and a
  blocking write to it should return once every byte is taken. A guess, not
  checked: libuv waits for a pipe's bytes with a zero-length overlapped read,
  and the failing write is always the short one that follows writes of an
  exact multiple of the pipe's 64 KiB, so it arrives when the pipe is empty
  and that zero-length read is pending. Bun's reader and a sidecar's named
  pipe (tokio's, overlapped) never showed it.
- **Whether a write tried again succeeds, and how soon.** Not tried.
- **Whether a write short of its bytes, more than none, also happens.** std's
  `write_all` would hide it.
- **Who else is exposed.** Anything that writes to a pipe a Node process
  reads: `tinystore mcp`, whose hosts are Node and Electron programs that
  start it on stdio, and a Rust program's own MCP server on
  `crates/tinystore/src/mcp/`. Not looked at.

## An earlier fix that this explains

`.agents/skills/platform-traps/SKILL.md` has, under "Rust and its libraries":

> A private child's frames leave through a file on its stdout's handle, never
> std's `Stdout` (`frames_out` in `crates/cli/src/serve.rs`). Tokio's
> `stdout()` writes through std's line-buffered, locked `Stdout` on its
> blocking pool, and on Windows, under Node's pipes, such a write now and then
> never finished: an answer stopped part way, one run in ten of Node's metrics
> suite, and every time within thirty answers of 400 KiB in a row.

That symptom is this one. Moving to a file on the handle changed how the
writes are cut and made it rarer; it did not remove the cause.
