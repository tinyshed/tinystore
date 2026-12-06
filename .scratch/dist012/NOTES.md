TinyStore 0.12.0

```sh
bun add @tinyshed/tinystore@0.12.0
npm install @tinyshed/tinystore@0.12.0
pip install tinyshed-tinystore==0.12.0
```

Built for `linux-x64`, `linux-arm64`, `linux-x64-musl`, `linux-arm64-musl`, `darwin-arm64`, `darwin-x64`, `win32-x64`. Each archive holds the
`tinystore` executable in `bin/`, and in `lib/` the core's library and the Node addon; the Go
SDK fetches its platform's at the first open. `SHA256SUMS` checks them all.

## Changes since v0.11.0

### Features

- blobs: list and clear a folder of a database's files inside its transaction, so that a folder is replaced whole
- metrics: read a group past 1000 series in parts on its page, so that a counter of any number of series has a total

### Fixes

- search: let a program choose its unicode crates' versions, an index keeping the unicode its words were read by
- replication: refuse a node whose files name one no node copies, and say which files those are
- cli: build the command line with a node's tls, which a release's binaries refused at their start
- metrics: pay a page a clock's own length, so that a group past 256 series is not read a bucket a page

### Performance

- metrics: check an exact sum's spelling in a directory without building the sum
- metrics: copy the bodies of a snapshot's blocks last, a statement a thousand of them in the order of their ids
- metrics: keep 64 decoded clocks a snapshot, where series a second apart decoded theirs again each
- metrics: read a rice code with one shift and an even clock's times without a division a step
- metrics: count a bucket's samples in a run and a counter's rising steps at once, finding no bucket for each sample

Full history: `v0.11.0...v0.12.0`.
