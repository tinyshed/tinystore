# Running it

Use `tinystore status`, `alerts`, `logs`, and self-metrics to watch a live store without stopping it or taking its lock. This page covers health checks, full disks, corrupt items, and a production checklist.

## Check health and names

```sh
tinystore status ./data
```

```text
● ./data  served by tinystore 0.16.0 · pid 37420 · up 12m · durability full

  kv         36 KiB
  jobs       60 KiB
  search    2.1 MiB
  sql/chat  1.2 MiB
  records    24 KiB
  ────────────────
  total     3.4 MiB
```

- A program that sets `durability` must ask for the one the server started with, or `open` fails. A server started without `--durability` reports `not set` and refuses programs asking for `full` or `os`.
- On a node, `status` shows homes, copies, and lag. Use `tinystore node status` for links.
- `tinystore status ./data --names` shows counts and bytes per bucket, queue, file set, stream, and index.

> [!NOTE]
> **`--names` scans every name**
> On large stores, `--names` is slow because it scans every bucket, queue, file set, stream, and index. Plain `status` reads only names.

- `tinystore alerts ./data` shows firing, pending, and clear alerts, plus failed checks. Alerts more than five minutes late are marked unmonitored and not counted as firing.
- `tinystore console ./data` shows alerts, queues, schedules, last errors, and sizes in the browser.

## Follow logs and query data

```sh
tinystore logs ./data -f --level warn               # every warning as it happens
tinystore logs ./data --since 1h --grep "timeout"   # the last hour's lines that mention it
tinystore sql ./data chat "select count(*) from messages where created_at > unixepoch('now', '-1 hour') * 1000"
tinystore kv ./data list sessions 42                # one user's sessions
```

`-f` polls every half second, looking ten seconds back from the newest printed line so late commits still appear. `logs` escapes control characters (except tabs) so stored lines cannot forge terminal output. Run `tinystore help logs` for flags.

## Alert on self-metrics

Enable `selfMetrics` (`tinystore serve --self-metrics`) so the store writes `tinystore_` series into `metrics.db`:

| Watch                | Series                                                        | Problem sign                   |
|----------------------|---------------------------------------------------------------|--------------------------------|
| Write commit latency | `tinystore_commit_ms`                                         | p95 climbing with load         |
| Jobs piling up       | `tinystore_jobs_waiting`                                      | line only going up             |
| Job runtime          | `tinystore_jobs_run_ms`                                       | p95 near queue `timeout`       |
| Retries and failures | `tinystore_jobs_retried_total`, `tinystore_jobs_failed_total` | rate above zero for long       |
| Disk space           | `tinystore_disk_free_bytes`, `tinystore_file_bytes`           | free space nearing `keep_free` |
| Memory               | `tinystore_memory_used_bytes`                                 | near the memory budget         |
| Dropped log lines    | `tinystore_records_lines_dropped_total`                       | any increase                   |
| Background failures  | `tinystore_background_failures_total`                         | any increase                   |

## Recover from full disk or corruption

- **Full disk.** TinyStore keeps `keep_free` (`--keep-free`, 1 GiB default) free so files are never left half written. Writes that would drop below it fail with `limit` and write nothing. Shorten `keep` windows, expire files, or move to a larger disk with backup and restore.
- **Corrupt items.** A bad hash or undecodable block fails with `corrupt` and names the item. Damage to one item does not stop its neighbors. Restore from backup if you need it, or drop damaged event segments and metric series.

## Production checklist

- Back up nightly with a schedule, and test a restore monthly on another machine.
- Keep `encryption.key` separate from data and backups if you use encrypted buckets.
- Watch `tinystore_jobs_waiting` and `tinystore_disk_free_bytes`.
- Set a `keep` window on every stream that matches your retention needs.
- Serve remote clients over TLS only, with `data` tokens for apps and `read` tokens for dashboards.

## Limits and defaults

| Setting                     | Value        |
|-----------------------------|--------------|
| Default `keep_free`         | 1 GiB        |
| Alert unmonitored threshold | 5 min late   |
| `logs -f` poll / lookback   | 0.5 s / 10 s |

## See also

- [Command line](cli.md): shared CLI rules and commands.
- [Backup and encryption keys](backup-and-keys.md): nightly backups and restores.
- [AI agents and MCP](mcp.md): read-only access for AI agents.
- [Metrics](../metrics/prometheus-and-self-metrics.md): Prometheus text and self-metrics.
