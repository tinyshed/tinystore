# The console

`tinystore console` opens a page in the browser that shows how a store stands:
which alerts fire, which queues fail or wait, when each schedule runs, the
last errors of the logs and what each engine weighs. It reads beside the
program or server that holds the directory, needs no change to the program,
and writes nothing (contract CLI-13).

```sh
tinystore console ./data
```

```text
tinystore console: reading ./data on http://127.0.0.1:7070 · Ctrl+C stops
```

Open `http://127.0.0.1:7070`. The page refreshes itself every five seconds
and stops while its tab is hidden.

## What the page shows

| Part        | Shows                                                                                               |
|-------------|-----------------------------------------------------------------------------------------------------|
| Alerts      | each [alert](../jobs/alerts.md) the program checks: firing, pending or clear, and since when        |
| Queues      | failed, waiting and scheduled jobs, the longest wait and the last failure, the failing queues first |
| Schedules   | the next run and how the last one went; one that is a minute late is marked                         |
| Last errors | the last 20 events of level `error` and above in 24 hours, from every stream                        |
| On disk     | what each engine's file weighs                                                                      |

It never shows a bucket's values or a job's value. It does show the text and
the fields of errors in the logs, so anyone who may open the page reads those.

Locks aren't on the page. They live in the memory of the process that holds
the store, and no file says who holds one.

A big store costs the page little. It shows at most 50 queues and 50
schedules of a file, counts a queue's jobs up to 1,000, and stops a read that
takes three seconds. What it left out, it says. However many people watch,
the store is read once.

## The same address for scripts

```sh
curl -s localhost:7070/status | jq .queues
curl -s 'localhost:7070/events?stream=audit&since=1h&level=warn'
curl -s 'localhost:7070/events?stream=audit&where=user%3A%3D42'
```

| Route          | Answers                                                                                    |
|----------------|--------------------------------------------------------------------------------------------|
| `GET /status`  | what the page shows, as JSON; its shape may change in any release                          |
| `GET /metrics` | what [`metrics scrape`](metrics.md#answer-prometheus-scrape) answers Prometheus            |
| `GET /events`  | the lines [`events list --json`](events.md) prints, `{"next": …}` last when a page follows |

`/events` takes `stream` and the flags of `events list` without their dashes:
`since`, `from`, `to`, `where`, `level`, `limit` and `after`. A value needs a
URL's encoding: `user:=42` is `user%3A%3D42`, and a `+` in a time's offset is
`%2B`. A parameter it doesn't know is refused with the nearest one that it
does (contract CLI-14).

## From another machine

On its own machine the console asks for no password. It answers only requests
made to `localhost` or a loopback address, so a page of another site can't
read it through a name that points at your machine. The simplest way in from
elsewhere is a tunnel, which needs nothing more:

```sh
ssh -L 7070:localhost:7070 server
```

To listen on an address that other machines reach, give it `--tokens`, a file
in the form that [serve's](serve.md) takes. Without it the console refuses to
start there:

```sh
tinystore token new read >> tokens.txt
tinystore console ./data --listen 0.0.0.0:7070 --tokens tokens.txt
```

The browser asks for a user name and a password: give any name, and the token
as the password. Prometheus and `curl` may send it as `Authorization: Bearer`.
A token of any kind may read, since reading is all there is (contract SEC-08).

The console speaks no TLS, so a token crosses the network in the clear. Put it
behind a proxy that does, or use the tunnel.

## See also

- [status and logs](status-and-logs.md): the same from a shell.
- [Running it in production](../../handbook/production/running-it.md).
- [Console lines](../records/console.md): the logger's console, another
  thing by that name.
