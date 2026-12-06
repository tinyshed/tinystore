TinyStore 0.5.0

```sh
bun add @tinyshed/tinystore@0.5.0
npm install @tinyshed/tinystore@0.5.0
pip install tinyshed-tinystore==0.5.0
```

Built for `linux-x64`, `linux-arm64`, `linux-x64-musl`, `linux-arm64-musl`, `darwin-arm64`, `darwin-x64`, `win32-x64`. Each archive holds the
`tinystore` executable in `bin/`, and in `lib/` the core's library and the Node addon; the Go
SDK fetches its platform's at the first open. `SHA256SUMS` checks them all.

## Changes since v0.4.1

### Changed names

- search: say in each hit where the search's words matched with matches, as a search box bolds them
- sdk: export the bounds a call meets in bun, python and go, and name the call and the body in a request past it
- errors: name the bound, what a call wanted and the bound in every limit error, the bounds in tinystore::limits

### Features

- search: read every word of a search as the start of a word with prefix every, a document holding one for each first
- search: read a word typed with the other keyboard layout on as its keys type there, with an index's layouts
- cli: show what each bucket, queue, set of files, stream, metric and index holds with status --names
- kv: add a bucket's update, a change written at the version it read and made again when another write came first

Full history: `v0.4.1...v0.5.0`.
