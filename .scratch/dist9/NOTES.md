TinyStore 9.9.9-rc.1

```sh
bun add @tinyshed/tinystore@9.9.9-rc.1
npm install @tinyshed/tinystore@9.9.9-rc.1
pip install tinyshed-tinystore==9.9.9rc1
```

Built for `linux-x64`, `linux-arm64`, `linux-x64-musl`, `linux-arm64-musl`, `darwin-arm64`, `darwin-x64`, `win32-x64`. Each archive holds the
`tinystore` executable in `bin/`, and in `lib/` the core's library and the Node addon; the Go
SDK fetches its platform's at the first open. `SHA256SUMS` checks them all.

## Changes since v0.2.0-rc.1

### Features

- metrics: stream an exposition larger than one message from every sdk, written whole

### Fixes

- metrics: reserve the memory a prometheus text's series hold before reading it, and let each line's series go once gathered

### Performance

- jobs: read back a job's id, its lease's attempt and its spill with a select beside the write rather than returning
- metrics: register a series without insert returning, its pairs shared with the series before and the store's count written once a write

Full history: `v0.2.0-rc.1...v9.9.9-rc.1`.
