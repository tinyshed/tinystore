# Serve and deploy

`tinystore serve` shares a store with local processes and remote clients over TLS. This page covers tokens, TLS, containers, rolling deploys on one volume, and single-file Bun or Node builds. Run `tinystore help serve` for every flag.

```sh
tinystore token new admin >> tokens.txt
tinystore token new data >> tokens.txt
tinystore serve ./data --listen tls://0.0.0.0:7443 --tls-cert cert.pem --tls-key key.pem --tokens tokens.txt
```

## Serve locally or remotely

Without `--listen`, `serve` listens only on a local Unix socket or Windows named pipe listed in `<dir>/server/SERVE`. Only the server's OS user can read `SERVE` or connect. If another user created `<dir>/server/`, `serve` refuses to start.

With `--listen tls://`, you must pass a certificate, key, and tokens file. `--listen tcp://` sends tokens in plain text, so use it only on a trusted private network.

| Capability | Allowed actions                                            |
|------------|------------------------------------------------------------|
| `admin`    | everything, including backups                              |
| `data`     | read and write store data                                  |
| `read`     | read only (no migrations, no publishes, no `idle` buckets) |

- `--max-connections` caps remote clients. Local socket clients are not counted. Extra remote clients receive `GOAWAY` with `limit`.
- Token clients cannot pass server disk paths. `--directory` names folders they may read.
- On a terminal, `serve` prints readable lines. In pipes or containers, it prints JSON lines to stderr. `LOG_LEVEL` sets the minimum level (default `info`), and `LOG_CONSOLE_LEVEL` sets the level of stderr alone.
- `tinystore stop ./data` tells clients to leave, waits for active work, and closes the store.

```ts
import { connect } from '@tinyshed/tinystore'

await using store = await connect('tls://db.internal:7443', { token: process.env.TINYSTORE_TOKEN! })
```

```python
store = await tinystore.connect("tls://db.internal:7443", token=os.environ["TINYSTORE_TOKEN"])
```

```go
store, err := tinystore.Connect(ctx, "tls://db.internal:7443", os.Getenv("TINYSTORE_TOKEN"))
```

```rust
// A Rust program runs the store in its own process: Store::open.
```

## Run in a container

Use the published `ghcr.io/tinyshed/tinystore` image (amd64 and arm64) to run a standalone server:

```sh
docker run -v /srv/chat:/data -p 7443:7443 ghcr.io/tinyshed/tinystore:0.16 \
  serve /data --listen tls://0.0.0.0:7443 --tls-cert /data/cert.pem --tls-key /data/key.pem --tokens /data/tokens.txt
```

## Run rolling deploys on one volume

When two app containers overlap during a deploy, both can open the same volume through the default sidecar. The first starts `tinystore serve`. The second connects to it.

```ts
const store = await open('/data') // the old copy and the new copy run this same line
```

```python
store = await tinystore.open("/data")  # the old copy and the new copy run this same line
```

```go
store, err := tinystore.Open(ctx, "/data") // the old copy and the new copy run this same line
```

```rust
// A Rust program holds the store itself, so its two copies can't overlap.
// With `wait`, the new copy opens as soon as the old one has closed.
let options = Options { wait: Some(Duration::from_secs(30)), ..Options::default() };
let store = Store::open("/data", options)?; // ErrorKind::InUse when the old copy still runs after 30 s
```

> [!IMPORTANT]
> **Tested with processes, not containers**
> TinyStore tests process sharing on one host, not two containers. Test your container setup before relying on it.

Both containers must share:

| Requirement | Rule                                                                              |
|-------------|-----------------------------------------------------------------------------------|
| Host        | same Linux host (sockets and `LOCK` work inside one kernel)                       |
| Volume      | local disk only; never NFS or SMB (SQLite WAL fails there)                        |
| Mount path  | identical path in both containers, 85 bytes max (else socket moves out of volume) |
| User id     | same UID (only the sidecar owner can read `SERVE` and connect)                    |

On `docker stop`, Linux sends `SIGKILL` to the sidecar after the main process exits. The surviving container's SDK starts a new sidecar on the next call. Reads retry on their own. In-flight writes fail with `outcome unknown`, and committed writes survive. Locks and channels reset empty.

To avoid `outcome unknown`, run `tinystore stop /data` in the old container after its app closes the store. Do not call the store there again, because a call starts a new sidecar. Give the container over 10 seconds to stop (for example `docker stop -t 30`).

- A newer TinyStore SDK stops an older sidecar cleanly and starts its own.
- A running sidecar keeps its startup options. Opening with another `durability` fails until it stops.
- The new copy applies its migrations while the old copy still runs. So each migration must also suit the old version.
- Before a deploy with migrations, run `tinystore rehearse`. For non-additive migrations, set `migrationCopies`. Roll back with `tinystore migrate <dir> <db> --take-back` (loses writes made after the migration).
- Moving from `embedded` to sidecar (or deploying Rust) cannot overlap: stop the old copy first.

## Ship Bun and Node single-file builds

Native files do not bundle into `bun build --compile` or Node single executables. Copy the right file from `@tinyshed/tinystore-<platform>-<arch>` next to your binary. Copy it again after each update, so that both have the same version. This section is for Bun and Node only.

```ts title="main.ts"
import { open } from '@tinyshed/tinystore'

await using store = await open('./data', { embedded: true })
await store.bucket<string>('notes').set('a', 'kept')
```

```sh for=bun
bun build --compile main.ts --outfile dist/app
cp node_modules/@tinyshed/tinystore-linux-x64/lib/libtinystore_ffi.so dist/
./dist/app
```

| Mode                 | Runtime | File to copy                                  |
|----------------------|---------|-----------------------------------------------|
| sidecar or `private` | both    | `bin/tinystore` (`tinystore.exe` on Windows)  |
| `embedded`           | Bun     | `lib/libtinystore_ffi.so` / `.dylib` / `.dll` |
| `embedded`           | Node    | `lib/tinystore.node`                          |
| `connect`            | both    | none                                          |

On Linux, name the full package (`tinystore-linux-x64` for glibc or `tinystore-linux-x64-musl` for Alpine). A wildcard can copy the wrong one.

For Node single executables, bundle to CommonJS and exclude `bun:ffi`. CommonJS has no top-level `await`, so open the store inside a function. `node --build-sea` needs Node 25.5 or later:

```sh for=bun
npx esbuild main.ts --bundle --platform=node --format=cjs --outfile=app.cjs \
  --external:bun:ffi --define:import.meta.url=__url \
  "--banner:js=const __url = require('node:url').pathToFileURL(process.execPath).href"
mkdir -p dist
echo '{ "main": "app.cjs", "output": "dist/app" }' > sea.json
node --build-sea sea.json
cp node_modules/@tinyshed/tinystore-linux-x64/lib/tinystore.node dist/
```

`open` checks these places in order:

- the `binary` or `library` option
- `TINYSTORE_BIN` (or `TINYSTORE_LIBRARY` / `TINYSTORE_ADDON`)
- `node_modules`
- the executable's folder (single-file builds only)
- `PATH` (server only)

## Limits and defaults

| Setting                     | Value                             |
|-----------------------------|-----------------------------------|
| Default `--memory`          | 256 MiB (`1 GiB` with `--listen`) |
| Default `--keep-free`       | 1 GiB                             |
| Default `--max-series`      | 100,000                           |
| Clean stop wait for calls   | 10 s                              |
| Container mount path length | 85 bytes max for in-volume socket |

## See also

- [Connect](../start/connect.md): open modes and client reconnects.
- [Command line](cli.md): shared CLI rules and `cli: true`.
- [Nodes](nodes.md): multi-node copies and failover.
- [Migrations](../sql/migrations.md): additive and rollback-safe schema changes.
