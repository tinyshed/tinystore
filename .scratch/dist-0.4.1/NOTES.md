TinyStore 0.4.1

```sh
bun add @tinyshed/tinystore@0.4.1
npm install @tinyshed/tinystore@0.4.1
pip install tinyshed-tinystore==0.4.1
```

Built for `linux-x64`, `linux-arm64`, `linux-x64-musl`, `linux-arm64-musl`, `darwin-arm64`, `darwin-x64`, `win32-x64`. Each archive holds the
`tinystore` executable in `bin/`, and in `lib/` the core's library and the Node addon; the Go
SDK fetches its platform's at the first open. `SHA256SUMS` checks them all.

## Changes since v0.4.0

### Features

- search: read a search's last word as the start of a word too with prefix, as a search box types
- web: keep the header to the docs' width, show memory at rest by service, offer each page to Claude and ChatGPT, and close the landing on its install commands
- web: open the docs to agents: a page's markdown on Accept, llms.txt named in every response and in .well-known, a markdown 404, copies that link copies, skill.md and its index, agents counted by provider, and a Content-Signal in robots.txt

### Fixes

- records: let a key a nested with gives again replace the outer one where it prints, is kept and is found
- web: draw the dark theme on a neutral graphite with its own softer amber, so that the accent no longer glares on violet, and quieten the five services to one lightness
- replication: read a blobs.db whose tables are not made yet as holding no file, so that a copy that took its home's first commit of it no longer drops its link at every turn
- jobs: keep a worker before its loop starts, so that a store closing as it starts stops it instead of closing the file under it, and end a worker's loop quietly when its store's close reaches a write

Full history: `v0.4.0...v0.4.1`.
