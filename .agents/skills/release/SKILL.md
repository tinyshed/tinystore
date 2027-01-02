---
name: release
description: Use when preparing, trying or publishing a TinyStore release - the Release workflow, the seven targets, tools/native.sh, tools/core.sh, tools/stamp.sh, tools/release.ts and tools/smoke.sh, npm's packages, PyPI's wheels, the crates on crates.io, the GitHub release, the server image and the tags - or when changing any of them.
---

# Releasing TinyStore

This skill is the contract of a release, the targets, the machines that
build them, what each package carries and how it reaches its registry, and
how to work on it without publishing by mistake.

One version covers everything: the executable, the core's library, the Node
addon, Python's module, the npm packages, the wheels, the crates, the image
and the Go SDK's tag. The Go engine's candidates `0.1.0-rc.1` to `rc.5` sit on
npm and PyPI under the same names; the Rust core's were `v0.1.0-rc.6` and `rc.7` on
19 October, and `v0.1.0` on 20 October is the first release.

Tagging and publishing are outward-facing and cannot be taken back. Dispatch
with publish on, or approve the `release` environment, only when the user has
said to, for that version.

## Targets

| Target             | Rust's triple                | Machine                                         | Linked against               |
|--------------------|------------------------------|-------------------------------------------------|------------------------------|
| `linux-x64`        | `x86_64-unknown-linux-gnu`   | `ubuntu-24.04`, in `manylinux_2_28`'s container | glibc 2.28                   |
| `linux-arm64`      | `aarch64-unknown-linux-gnu`  | `ubuntu-24.04-arm`, in `manylinux_2_28`'s       | glibc 2.28                   |
| `linux-x64-musl`   | `x86_64-unknown-linux-musl`  | `ubuntu-24.04`, in `alpine:3.22`                | musl, dynamically            |
| `linux-arm64-musl` | `aarch64-unknown-linux-musl` | `ubuntu-24.04-arm`, in `alpine:3.22`            | musl, dynamically            |
| `darwin-arm64`     | `aarch64-apple-darwin`       | `macos-15`                                      | macOS 11                     |
| `darwin-x64`       | `x86_64-apple-darwin`        | `macos-15`, cross                               | macOS 10.13                  |
| `win32-x64`        | `x86_64-pc-windows-msvc`     | `windows-2025`                                  | the MSVC runtime, statically |

- glibc 2.28 is RHEL 8 and Debian 10: `manylinux_2_28` is the oldest image
  that still builds, and its wheels say so in their tag.
- musl's builds are native, in Alpine, with `-C target-feature=-crt-static`:
  a `cdylib` needs musl dynamic, and Bun, Node and Python on Alpine load it
  so.
- macOS on Intel is built on Apple silicon: the C of SQLite and of zstd
  cross-compile, and GitHub's Intel machines are being retired.
- Windows on ARM and 32-bit systems have no build.

## What a target builds

From one checkout, with the workspace's version stamped first, `tools/core.sh`:
`cargo build --release --locked -p tinystore-ffi -p tinystore-cli`, three
times, once for each feature set, each copied out before the next writes over
it:

| File                                                   | Built with                        | Carried by                        |
|--------------------------------------------------------|-----------------------------------|-----------------------------------|
| `tinystore`, `tinystore.exe`                           | nothing more                      | every package                     |
| `libtinystore_ffi.so` · `.dylib` · `tinystore_ffi.dll` | nothing more                      | npm, for Bun; the archive, for Go |
| `tinystore.node`                                       | `--features tinystore-ffi/node`   | npm, for Node                     |
| `_core.abi3.so`, `_core.pyd`                           | `--features tinystore-ffi/python` | the wheel                         |

- The library is compiled once and linked three times: each build names both
  packages, whose features Cargo joins, and `crates/ffi/Cargo.toml` asks of
  `syn` what pyo3's and napi's macros ask of it. CI's `sdk` job builds through
  the same script and fails when `tinystore` is compiled twice, which a new pyo3
  or napi may bring.
- **A release builds from nothing.** It reads no cache of compiled code, no
  shelf of ready cores (`target/cores`) and no artifact of another run: who may
  write there could put code into every package. `release.yml`'s `build` has no
  cache step, and none is added.

## Packages

| Channel | What                                                                                                                                          |
|---------|-----------------------------------------------------------------------------------------------------------------------------------------------|
| GitHub  | `tinystore-<v>-<target>.tar.gz`, `.zip` on Windows: `bin/` the executable, `lib/` the core's library and the Node addon; `SHA256SUMS`         |
| npm     | `@tinyshed/tinystore-<target>` a target, `bin/` and `lib/`, with `os`, `cpu` and `libc`; `@tinyshed/tinystore`, naming the seven as optional  |
| PyPI    | `tinyshed-tinystore`, one abi3 wheel a target for CPython 3.12 on: the SDK, `tinystore/_core` and `tinystore/bin/`                            |
| crates  | `tinystore`, the library, and `tinystore-cli`, the command, which names it at the same version exactly; `ffi` and `protocol` stay unpublished |
| GHCR    | `ghcr.io/tinyshed/tinystore:<v>`, the glibc executables for amd64 and arm64 on `gcr.io/distroless/cc-debian12`                                |

- npm's SDK, the wheel, the crate and the Go module each carry the skill for AI
  agents of their language, `skills/tinystore/SKILL.md`, in the wheel
  `tinystore/.agents/skills/tinystore/SKILL.md`: `tinystore agents` finds it by
  that path, so the path is a promise, and `tools/smoke.sh` runs it.
- An SDK finds what its platform's package carries before it asks
  `PATH`: the executable for a sidecar or a private child, and, for
  `embedded`, the core's library under Bun and the addon under Node. Linux's
  package is chosen by the C library the process runs on, glibc or musl,
  as npm chose it at install.
- A wheel's tag is the target's: `manylinux_2_28_x86_64`,
  `manylinux_2_28_aarch64`, `musllinux_1_2_x86_64`, `musllinux_1_2_aarch64`,
  `macosx_11_0_arm64`, `macosx_10_13_x86_64`, `win_amd64`. There is no
  sdist and no pure wheel: without the core the SDK runs nothing.
- The manifests say `0.0.0`; the release stamps its version into the
  workspace before it builds and into every package it writes. PyPI spells a
  pre-release its own way, `0.1.0rc1` for `v0.1.0-rc.1`.
- The Go SDK fetches its release's archive for its platform at the first
  open that finds no executable or library given, in `TINYSTORE_BIN` and
  `TINYSTORE_LIBRARY` or on `PATH`, checks it against `SHA256SUMS` and keeps
  `bin/` and `lib/` in the user's cache; `TINYSTORE_RELEASES` names a mirror
  or `off`, `TINYSTORE_CACHE` another cache. A module a platform with the
  core's static library, is not built.

## The run

A release is one run of `.github/workflows/release.yml`, dispatched from
`main` with the version and publish. A version that is not a candidate has
its page, `docs/releases/vX.Y.Z.md`, pushed before it is dispatched, as the
docs skill says, so that its notes link to the page and the page is on the
site when the release is.

Who cuts the release writes the page's draft, each fact with its code. Its
prose is best written by a model of the Gemini family, Helium by preference,
as the docs are, and then compared with the draft sentence by sentence. The
docs skill has both, what the page holds and who does what.

1. `version` refuses a version npm, PyPI, crates.io or a tag has already, and one
   published from another branch.
2. `ci` runs on the commit unless a push passed it already.
3. `build`, seven jobs: `tools/native.sh` stamps the version into the
   workspace through `tools/stamp.sh` and builds the target's `tinystore` and its core three times
   through `tools/core.sh`, plain, with `node` and with `python`, into `native/<target>/`. Linux's run
   in `manylinux_2_28` and `alpine` through `docker run`.
4. `package`: `tools/release.ts` packs `native/` into `dist/`: the archives,
   `npm/*.tgz`, `pypi/*.whl`, `SHA256SUMS`, `NOTES.md`. The notes are a link
   to the release's page in `docs/releases/` when the commit carries one (the
   docs skill says how one is written), the install lines, then the commits
   since the release before, from their
   subjects: those marked `!` first under Changed names, then Features, Fixes
   and Performance from `feat:`, `fix:` and `perf:`; every other type is left
   out.
5. `smoke` and `smoke-musl`: `tools/smoke.sh` installs `dist/` into empty
   projects and opens a store embedded and as a private child, from Node, Bun
   and Python. Intel macOS is not tried: no machine runs it.
6. With publish: `tags` waits for a reviewer, then pushes `vX.Y.Z` and
   `sdk/go/vX.Y.Z` atomically; `npm`, `pypi`, `crates` and `image` publish; `github`
   makes the release last, with the archives and `SHA256SUMS`.

Without publish the run stops after the smoke tests and keeps `dist` as an
artifact: that is how a release is tried in CI, from a branch of its own, beside
a release under way.

## Trying it here

- `bun tools/release.ts --version vX.Y.Z --notes-only --out dist` writes
  `dist/NOTES.md` alone, from the commits since the release before up to
  `HEAD`: read it before dispatching. A release whose notes need more than
  its subjects say gets them with `gh release edit vX.Y.Z --notes-file` once
  it is published, as `v0.1.1`'s Changed names were written by hand.
- `just release-native <version> <target> <triple>` builds this machine's
  target into `native/`. It rewrites `Cargo.toml` and `Cargo.lock`'s
  version, so run it in a clone or a worktree (`git worktree add`), never in
  the checkout you work in.
- Linux from Windows or macOS: in the worktree,
  `MSYS_NO_PATHCONV=1 docker run --rm -v "<worktree>:/src" -w /src -e VERSION -e TARGET -e TRIPLE quay.io/pypa/manylinux_2_28_x86_64 sh tools/native.sh`;
  Alpine for musl. A bind mount from Windows is slow: twenty minutes and
  more for three builds.
- `just release-pack <version> <target>` packs `native/` into `dist/` and
  runs the smoke test for `<target>` here.
- Try with a version nobody published, `v9.9.9-rc.1`: Bun and npm fetch an
  optional dependency the registry has under the same name and version, and
  `@tinyshed/tinystore-win32-x64@0.1.0-rc.1` is the Go engine's executable,
  which answers the Rust SDK `invalid message`.
- With no `node_modules`, Bun installs an import from the registry on its
  own: a test that found the old published SDK instead of the one packed
  failed with `store.bucket is not a function`. Look in `node_modules`
  before believing a result.
- `bunx tinystore` may run another `tinystore` than the package's: call
  `./node_modules/.bin/tinystore`.
- `uvx twine check dist/pypi/*` before a wheel reaches PyPI, which refuses
  what pip installs: a RECORD that lists a file after its bytes, a tag it
  does not know.
- Before pushing a workflow: `just lint-actions`. A release workflow that
  does not parse fails only when a release needs it.

## Why it is safe

- Nothing leaves the runners before every target built and the smoke tests
  passed on what was packed; the reviewers of `release` see that run first.
- The two tags go in one `git push --atomic`, both or neither, on the commit
  CI passed. A tag is never moved: a mistake is the next patch.
- A publish that failed is run again with "Re-run failed jobs", which reuses
  `dist`: npm skips what it has, PyPI skips files it has, `crates` skips a
  crate whose version crates.io has, the GitHub release
  is made once. Never build again once the tags are pushed: what the build
  made wrong is the next version.
- The repository keeps `0.0.0` everywhere; only a build stamps a version, and
  each package reads its own back (`package.json`, `importlib.metadata`).

## Set up once

Done on 19 October: the environments `release`, with the owner as its
reviewer, `npm` with `NPM_TOKEN`, `pypi` with PyPI's trusted publisher,
`crates` with `CARGO_REGISTRY_TOKEN`; GHCR's package public; the ruleset
`release tags`, which refuses moving or deleting `v*` and `sdk/go/v*`.

Done on 20 October, once `v0.1.0-rc.6` had published: trusted publishing for
each of the eight npm packages (`release.yml`, environment `npm`, publish and
dist-tag allowed) and for `tinystore` and `tinystore-cli` on crates.io
(`release.yml`, environment `crates`). A job uses its token while one is set,
and OIDC once it is gone: with `NPM_TOKEN` and `CARGO_REGISTRY_TOKEN`
deleted, every publish goes through OIDC. npm marks a new trusted publisher
pending, and asks for a publish through it within about two days to validate it.

## Where a Go program finds its core

A released Go SDK fetches `tinystore-<v>-<target>` from the release at the
first open that finds no executable or library given, in `TINYSTORE_BIN`
and `TINYSTORE_LIBRARY` or on `PATH`, checks it against `SHA256SUMS`, and
keeps `bin/` and `lib/` in the user's cache (`sdk/go/internal/core/fetch.go`).
An archive's name, its top folder and the two files' names are therefore a
promise to every released Go SDK: changing one breaks the versions before.
`go get tinyshed.org/tinystore` reads the module from `sdk/go` through the
`go-import` tag the site's server answers (`web/server/http.ts`).

## Not built yet

Go's modules a platform with the core's static library (the SDK fetches the archive instead),
Windows on ARM.
