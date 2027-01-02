# Quickstart

This page helps you install TinyStore and run one small program. It saves a value, runs a background job, logs a line, and inspects the store with `tinystore`. It takes about ten minutes in TypeScript, Python, Go, or Rust.

## Install TinyStore

```sh for=bun
bun add @tinyshed/tinystore
```

```sh for=python
pip install tinyshed-tinystore
```

```sh for=go
go get tinyshed.org/tinystore
go install tinyshed.org/tinystore/cmd/tinystore   # the tinystore command, of the same release
```

```sh for=rust
cargo add tinystore
cargo add serde --features derive
cargo add tracing tracing-subscriber
```

```toml title=".cargo/config.toml" for=rust
# the SQLite build TinyStore expects, which a dependency cannot set for you
[env]
LIBSQLITE3_FLAGS = "SQLITE_DQS=0 -USQLITE_ENABLE_MEMORY_MANAGEMENT SQLITE_ENABLE_DBPAGE_VTAB -DHAVE_FDATASYNC=1"
```

| Language     | Needs                   | The core comes as                                        |
|--------------|-------------------------|----------------------------------------------------------|
| Bun and Node | Bun 1.4 or Node 22      | the `tinystore` program and libraries in the npm package |
| Python       | Python 3.12             | the `tinystore` program and a module in the wheel        |
| Go           | Go 1.25                 | the release's program and library, fetched at first open |
| Rust         | Rust 1.95, a C compiler | the crate, compiled into your program                    |

On Node, you can also install with `npm install @tinyshed/tinystore`. In Go and Rust, run these commands inside a module or a crate. If you have none, run `go mod init hello` or `cargo new hello` first.

In Rust, put `LIBSQLITE3_FLAGS` in `.cargo/config.toml` because a dependency cannot set them for you. Without those flags, concurrent readers wait for each other and synced writes on Linux run slower.

Until `1.0`, a minor release may rename calls.

## Run your first program

```ts title="hello.ts"
import { open } from '@tinyshed/tinystore'

interface User {
	name: string
	visits: number
}

interface Email {
	to: string
	subject: string
}

await using store = await open('./data')

const users = store.bucket<User>('users')
await users.set('42', { name: 'Ada', visits: 1 })
console.log(await users.get('42')) // { name: 'Ada', visits: 1 }

const emails = store.queue<Email>('emails')
await emails.add({ to: 'ada@example.com', subject: 'Welcome' })

const log = store.logger('hello')
await emails.runDue(async email => {
	log.info('email sent', { to: email.to })
})
```

```python title="hello.py"
import asyncio
from dataclasses import dataclass

import tinystore


@dataclass
class User:
    name: str
    visits: int


@dataclass
class Email:
    to: str
    subject: str


async def main() -> None:
    async with await tinystore.open("data") as store:
        users = store.bucket("users", User)
        await users.set("42", User(name="Ada", visits=1))
        print(await users.get("42"))  # User(name='Ada', visits=1)

        emails = store.queue("emails", Email)
        await emails.add(Email(to="ada@example.com", subject="Welcome"))

        log = store.logger("hello")

        async def send(email: Email, run: tinystore.Run) -> None:
            log.info("email sent", to=email.to)

        await emails.run_due(send)


asyncio.run(main())
```

```go title="main.go"
package main

import (
	"context"
	"fmt"
	"log/slog"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/records"
)

type User struct {
	Name   string `json:"name"`
	Visits int    `json:"visits"`
}

type Email struct {
	To      string `json:"to"`
	Subject string `json:"subject"`
}

func main() {
	ctx := context.Background()
	store, err := tinystore.Open(ctx, "data")
	if err != nil {
		panic(err)
	}
	defer store.Close()

	// errors left out from here on
	users, err := kv.OpenBucket[User](store, "users")
	err = users.Set(ctx, "42", User{Name: "Ada", Visits: 1})
	user, found, err := users.Get(ctx, "42")
	fmt.Println(user, found) // {Ada 1} true

	emails, err := jobs.OpenQueue[Email](store, "emails")
	_, err = emails.Add(ctx, Email{To: "ada@example.com", Subject: "Welcome"})

	log := slog.New(records.NewHandler(store, "hello"))
	err = emails.RunDue(ctx, func(ctx context.Context, email Email, run *jobs.Run) error {
		log.Info("email sent", "to", email.To)
		return nil
	})
}
```

```rust title="main.rs"
use serde::{Deserialize, Serialize};
use tinystore::{Options, Store};
use tracing_subscriber::prelude::*;

#[derive(Serialize, Deserialize, Debug)]
struct User {
    name: String,
    visits: u32,
}

#[derive(Serialize, Deserialize)]
struct Email {
    to: String,
    subject: String,
}

fn main() -> tinystore::Result<()> {
    let store = Store::open("data", Options::default())?;

    let users = store.bucket::<User>("users").open()?;
    users.set("42", &User { name: "Ada".into(), visits: 1 })?;
    println!("{:?}", users.get("42")?); // Some(User { name: "Ada", visits: 1 })

    let emails = store.queue::<Email>("emails").open()?;
    emails.add(&Email { to: "ada@example.com".into(), subject: "Welcome".into() })?;

    let log = store.logger("hello").layer()?;
    tracing_subscriber::registry().with(log).init();
    emails.run_due(|email: Email, _run| {
        tracing::info!(to = %email.to, "email sent");
        Ok::<_, std::convert::Infallible>(())
    })?;
    store.close()
}
```

Run it:

```sh for=bun
bun hello.ts
```

```sh for=python
python hello.py
```

```sh for=go
go run .
```

```sh for=rust
cargo run
```

In Rust, the program is `src/main.rs`. On Node 24, run `node hello.ts`. Node 22 cannot read `await using`. There, write `const store = await open('./data')` and end the file with `await store.close()`.

It prints the user that it saved and read back. Then it prints one log line:

```log
15:39:52.006 INFO  hello  email sent  to=ada@example.com
```

<div data-steps>

## Open and close the store

`open` takes a directory path and creates the folder if it does not exist. Everything your program stores goes inside that directory, and nothing goes anywhere else.

`await using`, `async with`, `defer store.Close()`, and `store.close()` close the store when your program ends. A closed store has finished writing everything you gave it.

In Python without an event loop, use `tinystore.sync`. See [Python without asyncio](python-sync.md).

## Save a value

A bucket is a named group of values of one type, looked up by key. You give the type in your language, such as an interface, dataclass, or struct. TinyStore stores each value as JSON, so a Python program can read what a Go program wrote.

`set` returns only after the value is synced to disk. `get` returns the value, or nothing when the key is missing.

## Add and run a job

A queue holds work to do now, after a delay, or at a chosen time. `add` saves the job to disk before it returns. If your handler returns cleanly, the job is done. If it fails or throws an error, the job runs again after a pause.

`runDue / run_due / RunDue / run_due` runs the jobs that are due now and returns. That fits a script or a test. In a server, call `work` instead so jobs keep running until the store closes:

```ts
emails.work(async email => {
	await smtp.send(email)
})
```

```python
async def deliver(email: Email, run: tinystore.Run) -> None:
    await smtp.send(email)


emails.work(deliver)
```

```go
err = emails.Work(ctx, func(ctx context.Context, email Email, run *jobs.Run) error {
	return smtp.Send(ctx, email)
})
```

```rust
let worker = emails.work(|email: Email, _run| smtp.send(&email))?;
```

## Survive a crash

Because `add` writes to disk before it returns, a crash right after `add` does not lose the job.

```scene
code ts
  await emails.add({ to: 'ada@example.com', subject: 'Welcome' })

  emails.work(async email => {
    await smtp.send(email)
  })
end
actor app   "Your program" at 10,28 icon=terminal
actor again "Restarted"    at 10,78 icon=terminal
actor disk  "jobs.db"      at 50,50 icon=database
actor smtp  "Mail server"  at 90,50 icon=mail
link app disk
set disk "waiting: 0"

step "Your program adds a job. add returns only after the job is written to jobs.db and synced to the disk." line=1
  send app -> disk "add"
  set disk "waiting: 1"
  send disk -> app "saved" color=ok

step "The program crashes before any worker has run the job. Everything it held in memory is gone." line=1
  mark app down
  cut app disk

step "You start the program again. The job is still in jobs.db, because it was on the disk before add returned." line=3
  link again disk
  send again -> disk "work"
  send disk -> again "the job"

step "The worker sends the email and the job is done. Nothing was lost, and you wrote no code for it." line=4
  send again -> smtp "Welcome" color=ok
  set disk "waiting: 0"
```

Jobs run at least once, not exactly once. If your program dies after sending the email and before marking the job done, the job runs again after restart.

## Log a line

`store.logger('hello')` prints each line to the console and saves it in `records.db`. Go uses `slog`, and Rust uses `tracing`.

A log call never waits for the disk because a log line matters less than the request. The logger keeps lines in memory and writes them within a second. It drops a line rather than block when its buffer is full.

## Inspect what you saved

The `tinystore` command reads a live store without stopping your app. For Python and Go, the steps above installed it. With Bun or Node, write `bunx @tinyshed/tinystore` or `npx @tinyshed/tinystore` in its place. For Rust, run `cargo install tinystore-cli` with the same `LIBSQLITE3_FLAGS` set in your shell.

Write commands go through the process that serves the store.

```sh
tinystore status ./data
```

```text
● ./data  served by tinystore 0.16.0 · pid 15865 · up 4s · durability not set: full, os for records and metrics

  kv        76 KiB
  jobs     125 KiB
  records   42 KiB
  ────────────────
  total    243 KiB
```

The first line names a server only while one runs. After your program ends, the server stays for 30 seconds. Then the line says `not served`, as it always does for this Rust program.

```sh
tinystore kv ./data list users    # 42  {"name":"Ada","visits":1}
tinystore logs ./data             # 15:39:52.006 INFO  hello  email sent  to=ada@example.com
tinystore logs ./data -f          # every new line as it arrives, until Ctrl+C
```

The `data` directory now holds one file per engine you opened:

```tree
data/
├── LOCK               held by the process that serves the store
├── kv.db              the bucket
├── jobs.db            the queue
├── records.db         the log line
└── server/
    └── SERVE          how other programs find the sidecar
```

</div>

A Rust program runs the store inside its own process, so it has no `SERVE` file. While it runs, a second program that opens the directory fails with `in use`. By default, Bun, Node, Python, and Go start a small `tinystore` process beside your program. That process is called a sidecar, and it owns the directory. A second process that opens the same directory joins the same sidecar instead of making a copy.

Each engine file appears only when you first open that engine. A program that never logs has no `records.db`.

## Why this design?

A web app often runs several processes, and only one process can own a directory. The sidecar gives them one shared owner. If only one process ever opens the directory, pass `embedded` instead to skip the sidecar.

`set` and `add` wait for the disk so saved data survives a power loss. Writes that arrive together share one disk sync. Logs and metrics skip the disk sync by default so they stay fast.

## See also

- [Connect](connect.md): pick sidecar, `private`, `embedded`, or remote mode, and see the full directory layout.
- [KV](../kv/README.md): add expiry, versions, and transactions to your buckets.
- [Jobs](../jobs/README.md): add retries, steps, and schedules to your queues.
- [Command line](../operate/cli.md): inspect and manage a store while it runs, or run `tinystore agents` for AI agents.
