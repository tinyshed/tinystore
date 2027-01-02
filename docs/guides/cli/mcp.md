# AI agents

`tinystore mcp` lets an AI agent read a store through the Model Context
Protocol, on stdin and stdout. By default its tools only read: an agent can
find why a job failed, which lines a request logged and what a row holds, and
it can change nothing. `--write` adds the tools that write, one operation
each, only those it names.

```sh
claude mcp add tinystore -- tinystore mcp ./data
claude mcp add tinystore -- tinystore mcp ./data --write kv_set,jobs_add
```

Any MCP client takes it the same way: the command is `tinystore`, its
arguments `mcp` and the store's directory. The server speaks version
`2026-07-28` of the protocol and the older ones from `2024-11-05` on, so you
don't choose one: [Protocol versions](mcp-server.md#protocol-versions) has the
details.

## Tools

| Tool          | Takes                                                    | Gives                                                                                          |
|---------------|----------------------------------------------------------|------------------------------------------------------------------------------------------------|
| `status`      | nothing                                                  | the store's files and sizes, its server, its node                                              |
| `logs`        | `since`, `level`, `grep`, `stream`, `limit`              | the latest lines and events, newest last; 50, 200 at most                                      |
| `kv_get`      | `bucket`, `key`, `database`                              | one value                                                                                      |
| `kv_list`     | `bucket`, `branch`, `database`, `limit`, `after`         | a bucket's keys and values, in key order; 200 a page, then `next`                              |
| `jobs_list`   | `queue`, `prefix`, `state`, `database`, `limit`, `after` | jobs with their state, attempts, last error and result; 200 a page, then `next`                |
| `alerts_list` | none                                                     | each alert of the program: clear, pending or firing, since when, and why its last check failed |
| `sql_query`   | `database`, `query`                                      | the rows of one statement that reads, 200 at most                                              |
| `sql_preview` | `database`, `statement`                                  | every row a statement that writes would change, and nothing is written; 200 rows at most       |
| `search_list` | nothing                                                  | the store's search indexes, with their documents                                               |

- Every tool reads as [every read](README.md#how-it-behaves) of the command
  line does, beside whoever holds the directory (contract CLI-01).
- `sql_query` runs on a read-only connection: a statement that writes is
  refused. A query that gives more than 200 rows is refused too, rather than
  cut, so that an agent never takes the first 200 rows for all of them: it
  pages with `limit` and `offset`.
- `sql_preview` runs the statement and rolls it back, so an agent can show its
  person what `sql_exec` would do before anybody allows it. It answers
  `{ "changes": [{ "table": "tasks", "key": 3, "op": "update", "before": {…}, "after": {…} }] }`,
  as [`db.preview`](../sql/undo.md#see-what-a-change-would-do) does (contract
  SQL-66). It needs the writer for a moment, so it runs where a write would:
  through the server that holds the directory, or on the store that the
  command opens.
- `kv_list` and `jobs_list` answer a list. When more follow than one call
  answers, they answer `{ "entries": [...], "next": "..." }` and
  `{ "jobs": [...], "next": "..." }` instead: pass `next` back as `after` to
  read the next page. A bare list is the whole rest, so an agent never takes
  the first 200 for all of them (contract MCP-10).
- `jobs_list` with `state: 'failed'` and no prefix gives a queue's failed
  jobs, the last failed first: where a question about an error usually
  starts.
- A bucket or a queue the program opened from a database, `db.bucket(…)` or
  `db.queue(…)`, lives in that database's file rather than in `kv.db` or
  `jobs.db`: `kv_get`, `kv_list` and `jobs_list` read it with `database`, as
  `{ "queue": "reminders", "database": "app" }`.

## What an agent can answer

> Why did the reply to message 41 fail?

The agent reads the queue's failed jobs, finds the one for message 41 and its
last error, reads the request's log lines around that time by `grep`, and the
message's row by `sql_query`. Each step is a read; none needs a person to copy
anything into the chat.

## Writing

An agent that can write can also write the wrong thing, confidently, and a
prompt injection in a log line it reads can ask it to. So `--write` names
each tool that writes:

```sh
tinystore mcp ./data --write kv_set,jobs_add   # these two, and no other
tinystore mcp ./data --write all               # every tool below
```

| Tool               | Takes                                                  | Removes or replaces |
|--------------------|--------------------------------------------------------|---------------------|
| `kv_set`           | `bucket`, `key`, `value`, `as`, `ttl`, `database`      | no                  |
| `kv_delete`        | `bucket`, `key`, `database`                            | yes                 |
| `jobs_add`         | `queue`, `job`, `id`, `delay`, `database`              | no                  |
| `jobs_cancel`      | `queue`, `id`, `database`                              | yes                 |
| `files_put`        | `set`, `path`, `text`, `type`                          | yes                 |
| `files_delete`     | `set`, `path`                                          | yes                 |
| `events_append`    | `stream`, `name`, `fields`, `level`, `id`              | no                  |
| `channels_publish` | `channel`, `message`, `under`                          | no                  |
| `config_update`    | `config`, `changes`, as `{"model.max_tokens": "2048"}` | no                  |
| `config_reset`     | `config`, `path`                                       | yes                 |
| `sql_exec`         | `database`, `statement`                                | yes                 |

- Each tool is one operation and is marked as writing, and as destructive
  where it removes or replaces something, so the agent's host asks its person
  for each, as Claude Code does for any tool not yet allowed.
- A tool `--write` doesn't name is not offered, and a call of it is refused.
- They write as [every write](README.md#who-writes) of the command line
  does.
- A flag is no boundary for an agent that also has a shell: it can run
  `tinystore kv set` itself. Give an agent `--write` where its host decides
  what it may run, not as a sandbox.

## See also

- [The command line](README.md).
- [Your own MCP server](mcp-server.md): the same server, tools and `--write`
  in your Rust program, with these tools mounted on your store.
- [Let an AI agent read the store](../../handbook/production/running-it.md#let-an-ai-agent-read-the-store)
  in the Handbook.
