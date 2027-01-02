# Rolling deploys

A rolling deploy starts the new copy of your app before it stops the old one.
For a while two copies, often in two containers with one volume, use the same
store directory. They can share it when both open it through the
[sidecar](../start/directory.md#four-ways-to-open-a-store), which is what
`open` does by default in TypeScript, Python and Go.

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

The first copy starts `tinystore serve` beside itself. The second copy finds
that sidecar in the directory and connects to it.

> [!IMPORTANT]
> **Tested with processes, not with containers**
> TinyStore's tests share a directory between programs on one machine. No test
> runs them in two containers. What this page says about containers follows
> from the code and from how Linux treats sockets, file locks and processes,
> so try a deploy in your own setup before you rely on it.

## What the two containers must share

```sh
docker run -d --name chat-42 --user 1000:1000 -v /srv/chat:/data chat:42
docker run -d --name chat-43 --user 1000:1000 -v /srv/chat:/data chat:43   # the new copy, beside the old one
docker stop chat-42
```

| What            | Both containers need                    | Why                                                                                              |
|-----------------|-----------------------------------------|--------------------------------------------------------------------------------------------------|
| the host        | the same Linux host                     | the sidecar's socket and the lock on `LOCK` work only inside one kernel                          |
| the volume      | a directory on that host's own disk     | see [Copies on two machines](#copies-on-two-machines)                                            |
| the mount path  | the same path, such as `/data`          | `server/SERVE` contains the socket's full path, as the first container sees it                   |
| the path's size | 85 bytes at most                        | the socket of a longer path is made outside the volume, in `$XDG_RUNTIME_DIR` or the temp folder |
| the user        | the same user id, such as `--user 1000` | only the user that the sidecar runs as can read `SERVE` and connect (contract SEC-06)            |

The socket is the file `server/tinystore.sock` in the store's directory, so
the volume carries it to the other container. The containers don't need to
share a network or a pid namespace. A client connects through the file, and
it never uses the pid in `SERVE`.

If the mount paths differ, the second copy sees that the directory is held,
but it can't reach the socket. Its `open` then fails after 15 seconds, with an
error that says that another process holds the directory.

## When the sidecar's container stops

The sidecar runs in the container of the copy that started it, so it ends with
that container. `docker stop` signals only the container's first process,
which is usually your app. When that process exits, Linux ends the others with
`SIGKILL`. So the sidecar is killed even when your app closes its store and
exits cleanly.

The other copy recovers without your help:

1. Linux releases the lock on the directory when the sidecar's process ends.
2. The other copy's connection closes. On its next call, its SDK finds no
   server that answers.
3. The SDK starts a new sidecar, in its own container, and sends the call to
   it.

What happens to a call depends on how far it got:

| When the sidecar ended             | What your program sees                                                                                                                                        |
|------------------------------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------|
| the call was not sent yet          | nothing: the SDK sends it to the new sidecar                                                                                                                  |
| a read was sent                    | nothing: the SDK sends it again                                                                                                                               |
| a write was sent and had no answer | it fails with an outcome unknown error (`OutcomeUnknownError` in TypeScript and Python, `tinystore.ErrOutcomeUnknown` in Go): read what it wrote, then decide |
| a write had returned               | the write is kept                                                                                                                                             |

- **Every write that returned is kept**, at both
  [durabilities](../start/directory.md#a-file-per-engine), because `SIGKILL`
  ends the program and not the operating system (contract DUR-01).
- **Locks and channels start empty**, because they live in the sidecar's
  memory. A program that held a lock [learns that it lost
  it](../../guides/locks/leases.md#a-store-that-restarts), and a subscriber
  [learns that it missed messages](../../guides/channels/subscriptions.md).

A user tried this with 0.14.0 on Linux x64, in processes and not in
containers. Two programs shared a directory, and `kill -9` ended the
`tinystore serve` between them. The client started a new one, and all 200 of
200 rows were there ([issue
134](https://github.com/tinyshed/tinystore/issues/134)).

## Stop the sidecar cleanly

To avoid writes with an unknown outcome, stop the sidecar before its container
stops. Run this in the container that is about to stop, after your app has
closed its store:

```sh
tinystore stop /data
```

The sidecar finishes the calls that are running, for up to 10 seconds, and
then releases the directory. It doesn't run the calls that arrive after the
stop (contract WIRE-07), so the other copy's SDK can safely send them again,
to a sidecar of its own.

Give the container more than those 10 seconds, for example with
`docker stop -t 30`. Don't call the store again in the container that stops,
because the call would start another sidecar there.

## When the two copies differ

- **A newer TinyStore.** When the new copy's SDK is a newer release than the
  running sidecar, it stops that sidecar cleanly and starts its own. The old
  copy then connects to the new sidecar.
- **Other options.** A sidecar that is running keeps the options that it was
  started with, such as `memory`. A new `durability` is the exception. The new
  copy's `open` fails until the old sidecar has stopped, as [Running
  it](running-it.md#is-it-healthy) explains.
- **New migrations.** The new copy applies them while the old copy still runs.
  [Several programs, one
  database](../../guides/sql/migrations.md#several-programs-one-database) says
  which changes are safe.

## When you have to go back

A deploy that you can undo needs a database that the previous version can
open. Decide that before the deploy, because afterwards it's too late:

1. Run [`tinystore rehearse`](../../guides/cli/rehearse.md) on last night's
   backup. Its last line says whether the version before can open the database
   after the new migrations.
2. If it says yes, the new migrations are
   [additive](../../guides/sql/migrations.md#a-migration-the-version-before-can-live-with).
   Start the previous version, and it opens with a warning. Nothing is lost.
3. If it says no, set
   [`migrationCopies`](../../guides/sql/migrations.md#go-back-after-a-deploy)
   in the new version. To go back, stop your app and the sidecar, take the
   database back, and start the previous version:

```sh
tinystore stop /data
tinystore migrate /data app --take-back   # says what is lost since the copy, and asks
```

Going back to a copy loses every write since the migration. So when you can,
split the change in two deploys. First add what is new, in an additive
migration. Drop what is old in a later deploy, when you no longer need to go
back.

## The first deploy after `embedded`

If the old copy opens the store with `embedded`, it holds the directory inside
its own process, and no sidecar can serve it. The two copies can't overlap in
this one deploy, so stop the old copy first:

```sh
docker stop chat-42
docker run -d --name chat-43 --user 1000:1000 -v /srv/chat:/data chat:43
```

If they do overlap, the new copy's `open` [waits up to 15
seconds](../start/directory.md#give-up-on-a-store-that-does-not-open) for the
old one to exit, and then fails. When the old copy was opened with `cli`,
`open` fails at once with an in use error. From the next deploy on, both
copies use the sidecar and can overlap.

The same order applies when you go back to `embedded`, and to every deploy of
a Rust program.

## Copies on two machines

Don't share a store's directory through a network file system, such as NFS or
SMB. A socket file there can't connect two machines, and [SQLite's write-ahead
log](https://sqlite.org/wal.html), which every engine uses, doesn't work over
a network file system.

Run [one server](../nodes/server.md) instead, in a container of its own, and
let both copies `connect` to it with a token. This also suits two containers
on one host that can't share a path or a user. The server isn't part of
either copy, so a deploy of your app doesn't stop it.

## See also

- [One directory, many engines](../start/directory.md): the four ways to open
  a store, and what each file is.
- [The sidecar and its proof](../inside/one-core.md#the-sidecar-and-its-proof):
  how a program finds its sidecar and trusts it.
- [Running it](running-it.md): who serves a directory, and what to watch.
