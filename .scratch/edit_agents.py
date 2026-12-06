p='AGENTS.md'
lines=open(p,encoding='utf-8').read().split('\n')
out=[]
done=set()
for line in lines:
    out.append(line)
    if line.startswith('| config ') and 'config' not in done:
        out.append('| locks | locks and semaphores in the memory of the process that holds the store, which sees every holder: holds in line first come first served, a wait, `max_hold`, fences from an epoch kept in kv.db that grows each time the locks open; over the wire, a hold answered once its key is given and a lease renewed from its program and named by its id across connections | [plan/api/locks.md](plan/api/locks.md) |')
        done.add('config')
s='\n'.join(out)
def rep(old,new):
    global s
    if s.count(old)!=1:
        raise SystemExit(f"expected one of {old[:60]!r}: {s.count(old)}")
    s=s.replace(old,new)
rep("""- **Each engine is a cargo feature**, `kv`, `config`, `jobs`, `sql`, `blobs`, `records` and `metrics` the defaults today, and `backup` beside them.""",
    """- **Each engine is a cargo feature**, `kv`, `config`, `locks`, `jobs`, `sql`, `blobs`, `records` and `metrics` the defaults today, and `backup` beside them.""")
rep("""  the SQLite under it; `config` turns on kv, whose file keeps its changes;""",
    """  the SQLite under it; `config` turns on kv, whose file keeps its changes,
  and `locks` kv too, whose file keeps their epoch;""")
rep("""**Only the store starts threads that outlive a call**: the scheduler's thread,
the pipe's workers, and the threads a queue's `work` asks for, which its
worker's `stop` and the store's close stop.""",
    """**Only the store starts threads that outlive a call**: the scheduler's thread,
the pipe's workers, the locks' timer, and the threads a queue's `work` asks
for, which its worker's `stop` and the store's close stop.""")
rep("""| `crates/tinystore/src/kv/`       | kv: buckets, counters, rate limits, quotas, `once`, transactions                                       |""",
    """| `crates/tinystore/src/kv/`       | kv: buckets, counters, rate limits, quotas, `once`, transactions, locks and semaphores                 |""")
open(p,'w',encoding='utf-8',newline='\n').write(s)
print('ok')
