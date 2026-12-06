TinyStore 0.13.0

**What's new, with code in every language:** https://tinyshed.org/tinystore/docs/releases/v0.13.0

```sh
bun add @tinyshed/tinystore@0.13.0
npm install @tinyshed/tinystore@0.13.0
pip install tinyshed-tinystore==0.13.0
```

Built for `linux-x64`, `linux-arm64`, `linux-x64-musl`, `linux-arm64-musl`, `darwin-arm64`, `darwin-x64`, `win32-x64`. Each archive holds the
`tinystore` executable in `bin/`, and in `lib/` the core's library and the Node addon; the Go
SDK fetches its platform's at the first open. `SHA256SUMS` checks them all.

## Changes since v0.12.0

### Changed names

- sql: describe a statement's columns and their declared types without running it

### Features

- records: cut a stream's events into sessions by a pause
- records: keep a stream's query to the values a database's statement gives
- search: ask one question of several indexes and merge their hits by rank
- jobs: hold a job due inside its quiet hours until they end
- jobs: gather what arrives under one id into one job that runs once it settles
- metrics: compare a window's aggregate with the usual of the windows before it
- sql: let a table hide its deleted rows and refuse an edit made from an old version
- locks: pause a semaphore's key after failed holds in a row and say whether it is up
- locks: let a semaphore's urgent holds pass its background ones, which take no more than their share
- search: find a word by its synonym, a short form by its phrase and a phrase by its short form
- search: cut a hit's snippet around its first match in a field
- sql: mirror a source's list into a table and answer what was added, changed and gone
- cli: print and read times in the zone --tz names
- cli: export a store's metrics as prometheus text and a stream's events as json lines
- metrics: write the newest sample of every series as prometheus text
- kv: answer a kept once at once while a new one is made, and keep it when the build fails

### Fixes

- web: show a rust doc's link to a path as its text, and give bun's and python's mirror their page in the reference
- jobs: build jobs with the wire and without replication

Full history: `v0.12.0...v0.13.0`.
