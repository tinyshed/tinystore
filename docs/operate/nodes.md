# Nodes

Nodes let you put read copies of a store's files in another region. Every file has one home node that writes it, and copy nodes read locally and pass writes to the home. Option names for nodes are drafts and may change before `1.0`.

```sh
# America: the home, where the chat was deployed and its migrations run
tinystore serve ./us --node-listen 0.0.0.0:7444 --node-config node.toml

# Europe: copies every file from America, and serves the programs in Europe
tinystore serve ./eu --from us.internal:7444 --node-listen 0.0.0.0:7444 --node-config node.toml
```

```toml title="node.toml"
token-file = "/etc/tinystore/node-token" # the token nodes show each other
advertise = "eu.internal:7444"           # where other nodes reach this one

[tls]
cert = "/etc/tinystore/node.pem"
key = "/etc/tinystore/node.key"
roots = "/etc/tinystore/ca.pem"
```

Links between machines require TLS unless `node.toml` sets `insecure = true`. `node.toml` also accepts `files`, `catalog`, `synchronous`, `synchronous-with`, and `failover`. Run `tinystore help serve` and `tinystore help node` for flags.

```mermaid
flowchart LR
  us[(America<br>home of every file)] -->|pages| eu[(Europe<br>copy)]
  eu -->|writes| us
```

## Know what copies and what stays local

A copy node replicates every file except three kinds that stay local to each node:

- `records.db` (logs and events)
- `metrics.db` (metrics)
- databases in `local/` (opened with `backup: false`)

Listing any of those in `files` fails at startup. Bun, Node, or Rust can run as a node via `node` options. Python and Go open a node run by `tinystore serve`.

## Read locally and pass writes home

Copies receive committed SQLite pages in order and apply each commit whole, so readers never see half a commit. A copy can be behind its home, so a read there can miss the newest commits. A program still reads what it wrote through that copy.

| Operation                          | Where it runs                              | What the caller waits for                            |
|------------------------------------|--------------------------------------------|------------------------------------------------------|
| a read                             | local copy                                 | nothing on the network                               |
| idle key renewal                   | sent to home once a second                 | nothing; in the last minute, up to 5 s for home      |
| counter `add`                      | queued locally and sent to home with an id | nothing; answers at once, counted once               |
| write (`set`, `insert`, job `add`) | passed to home, then shipped back as pages | one round trip until the local copy holds the commit |
| transaction                        | refused on a copy                          | run it at the home                                   |

If no link reaches the home, an idle key renewal does not wait and sends once the link returns.

By default, a home answers a write after committing locally while copies trail. With `synchronous = true`, the home waits until a copy holds the commit on disk. If no copy confirms within 5 seconds, the commit still stands on the home and answers `committed locally`.

To keep writes local to a region, create files on that region's node. One node marked `catalog = true` tracks each file's home in `catalog.db`. Each node claims a new file's name there first, so two nodes never make the same file.

## Handle a dead home with epochs and promote

No node can tell a dead home from a cut cable. Every change of home raises the file's epoch, a counter that grows each time. Nodes reject pages from older epochs, and an old home stops taking writes once it sees a newer epoch.

In Rust, you can move a live home with no lost commits:

```rust
tinystore::replication::move_home(&store, "sql/app.db")?; // on the node that takes the file over
```

No SDK or CLI command offers live moves yet.

When a home is gone, check yourself that it is stopped. A home behind a cut cable does not answer, so `promote` cannot refuse. Writes that the old home takes after the promotion are lost. Then stop the copy's server and promote it by hand:

```sh
# stop Europe's server first
tinystore node promote ./eu --from us.internal:7444
tinystore serve ./eu --node-listen 0.0.0.0:7444 --node-config node.toml   # without --from: it is the home now
```

- `promote` checks each `--from` node first and refuses if any still serves the file, unless you pass `--force`.
- Unshipped commits from the old home are lost (unless `synchronous = true`), and promotion reports them.
- When the old home returns, demote it before serving again. It drops unshipped commits and copies the new home:

```sh
tinystore node demote ./us
tinystore serve ./us --from eu.internal:7444 --node-listen 0.0.0.0:7444 --node-config node.toml
```

Check links and lag anytime with `tinystore node status ./eu`.

```scene
code ts
  await sessions.under(userId).set(digest(token), session)
end
actor us   "America home" at 12,50 icon=globe
actor eu   "Europe copy"  at 52,50 icon=database
actor app  "Chat"         at 90,50 icon=server
link us eu
link app eu
mark us home
mark eu copy
set us "commit 500"
set eu "commit 498"

step "America commits 499 and 500, and goes down before their pages reach Europe." line=1
  mark us down
  cut us eu
  say eu "at commit 498"

step "A person checks that America is stopped, and runs node promote on Europe. Europe becomes the home at the next epoch." line=1
  mark eu home
  set eu "commit 498, epoch 2"

step "Writes go on in Europe. Commits 499 and 500 were never shipped: they are lost, and the promotion says so." line=1
  send app -> eu "set" color=ok
  set eu "commit 499 (epoch 2)"
  say us "499, 500 lost" color=bad

step "America comes back. Its epoch is older, so it takes no writes, and node demote makes its files copies of Europe." line=1
  link us eu
  set us "copy of Europe"
  mark us copy
```

## Understand the draft witness

`tinystore witness` is a draft. It stores file leases (a timed right to write) with no data. When a home goes quiet, it gives the lease to the freshest copy (latest epoch, then most entries). A home writes only while holding its lease. A write past lease expiry fails `unavailable` and commits nothing. Nodes name it in `failover`.

## Limits and defaults

| Setting                          | Value                                |
|----------------------------------|--------------------------------------|
| Unreplicated files               | `records.db`, `metrics.db`, `local/` |
| Idle key renewal wait (last min) | 5 s max                              |
| Synchronous commit wait          | 5 s max (else `committed locally`)   |
| Remote node link TLS             | required unless `insecure = true`    |

## See also

- [Serve and deploy](serve-and-deploy.md): `tinystore serve`, tokens, and containers.
- [Limits and promises](limits-and-promises.md): replication bounds and guarantees.
- [Command line](cli.md): shared CLI rules.
