# Contracts

What TinyStore promises the program that opens it. A change that breaks one of
these is a regression, whatever the tests say; a change that means to move one
changes this file in the same commit, and says so in its subject.

A contract describes what a program can observe, never how it is built: no
SQLite, no codec, no function name. How each engine is built is in its own
module; the calls a program writes are in the guides.

**MUST** and **MUST NOT** are absolute. **MAY** says what a program cannot rely
on either way. Each contract has an id that never changes meaning; a contract
removed leaves its id unused. A test that keeps a contract names its id in a
comment, `// contract: KV-04`, and `just contracts` fails when a contract that
says MUST is named by no test, or a comment names an id this file lacks.

Until `1.0`, a minor release may still change names, and its notes say which.
These contracts are what does not.

## 1. The store

- **STORE-01** One store MUST hold a directory: a second open of it in another process MUST be refused or join as a guest that takes no lock, makes no file it does not hold, and refuses writes.
- **STORE-02** Each engine MUST keep its own file in the store's directory, and no engine MUST wait on another engine's writer.
- **STORE-03** Engines MUST close last opened first, each once, when the store closes or its last handle is dropped; a handle that outlives its store MUST fail `closed`.
- **STORE-04** A store dropped without `close` MUST close its engines, keep what they held, and let go of its directory.
- **STORE-05** The store's memory MUST stay within the budget its program gives, 256 MiB for a store given none, through every way a store is opened, never reading a container's limit on its own; a call that alone wants more than the budget MUST be `limit` naming `store memory`, and one that does not fit beside other work now, `store memory, now`; work that holds a writer MUST NOT wait for memory, and a large reservation MUST NOT be passed over forever by small ones.
- **STORE-06** Background work MUST stop with `background: false`; a failure of it MUST be logged once and its recovery once, never a line a run.
- **STORE-07** A program that links some engines MUST NOT pay for the others: an engine is a cargo feature, and a program that only logs links no store and no SQLite.
- **STORE-08** A time an engine keeps MUST lie inside `[now − retention, now + skew]`, `now` read once a call from the store's clock; outside it MUST be `too_old` or `too_new`, naming the item.
- **STORE-09** A read whose caller cancelled it, or whose timeout passed, MUST stop where it is, waiting or running, free at once what it held and fail `cancelled`; a cancel MUST NOT stop another caller's read, nor a write that runs.
- **STORE-10** An awaited call MUST NOT commit, sync the disk or wait on the thread that polls its future, whatever it waits for: a reader, memory, a file's writer, a lock, a run under way, another node's answer. That work runs on the store's own threads, or waits on no thread at all.
- **STORE-11** A store MUST read every format an earlier release wrote, and MUST refuse at its open a file a later release migrated, naming the step it lacks, rather than read that release's bytes as damage.
- **STORE-12** A store opened with `openTemp` MUST live in a directory of its own that its close removes.
- **STORE-13** A store opened with `cli` MUST remove its `SERVE` before it lets go of its `LOCK`, so that a client never finds a `SERVE` whose endpoint another process may hold.
- **STORE-14** A store opened beside its holder MUST refuse a file whose migrations the holder has not yet run to this release's steps `unavailable`, naming the step it lacks and saying that the program which holds the store applies it; it MUST NOT speak of a copy or a home, which only a node has.
- **STORE-15** A store opened with `wait` MUST take a directory another process lets go of within it, and MUST be `in_use` past it; without `wait` an open of a held directory MUST fail `in_use` at once.
- **STORE-16** An open store MUST NOT keep a Bun or Node program running once no call is under way and no worker, subscription, watch, tail or lock of the program's is open, and a program that ends so MUST close its stores first; a program that ends by `process.exit()` or a signal closes none.

## 2. Durability and transactions

- **DUR-01** A write that returned success MUST survive an abrupt exit of the process, at the durability the store or the database was opened with: unless told, `full` for kv, jobs, files, search and every database, `os` for records and metrics.
- **DUR-02** A transaction MUST commit all its changes or leave none observable; a call that fails inside it MUST leave it as it was before the call, unless that call ended the whole transaction, as a statement's `or rollback`, a trigger's `raise(rollback)` or a failing disk does: then the transaction MUST leave nothing observable, and every later call and its commit MUST fail `invalid`.
- **DUR-03** Writes grouped into one commit MUST each fail alone: one refused write MUST NOT fail its neighbours, unless it ended the whole commit, as a statement's `or rollback`, a trigger's `raise(rollback)` or a failing disk does: it then fails with its own error, the writes before it in that commit that had not failed MUST fail `unavailable` and write nothing, and those after it MUST run in the next commit.
- **DUR-04** A write whose caller left before its turn MUST write nothing; one that has started MUST finish with its group. An awaited write's turn is its future's first poll, or its read's finding that it writes (DUR-11), so one dropped after it still commits.
- **DUR-05** A write whose outcome cannot be established MUST answer `outcome_unknown`, never success and never an ordinary failure.
- **DUR-06** Atomicity MUST hold within one file. A write across two files is not atomic, unless the program opened one engine inside another's file (`db.bucket`, `db.queue`, `db.files`, `db.search_index`), which then commits with that file's rows; a database's file MUST NOT name bytes that are not there, whether its transaction commits, rolls back or its process dies.
- **DUR-07** A call on a file from inside that file's own transaction, on the same thread, MUST fail `invalid` rather than wait for itself or miss what the transaction wrote; so MUST a `once` run of a key from inside a run of that key, blocking or awaited, rather than wait for itself, while a run of another key inside it goes on; and so MUST the store's close from inside a handler that close waits for, a worker's, a schedule's or a subscription's, blocking or awaited, rather than wait for that handler, while a close of another store there goes on. Go is the exception for a transaction: its function takes no `ctx`, so the SDK cannot see that a call was made inside one, and the call waits for the writer or misses what the transaction wrote.
- **DUR-08** A reader MUST see one consistent snapshot: every commit whole, and each item once, while packing, merging or expiry go on.
- **DUR-09** Maintenance — packing, merging, purging, expiry — MUST NOT change an answer, and a crash between its steps MUST leave the last commit and go on from it.
- **DUR-10** A long read or transaction MUST NOT fail a grouped write behind it.
- **DUR-11** An awaited write whose future was polled MUST commit with its group whether or not its future is still awaited, and one whose future was dropped before its first poll MUST write nothing. A statement the database does not know writes, as one with `returning` is until it first runs, has its turn when its read finds that it writes: from then on it MUST commit as a polled write does.

## 3. Errors and limits

- **ERR-01** Every failure MUST be one `Error` whose `ErrorKind` means the same in every engine, on the wire and in every SDK.
- **ERR-02** An error MUST name what failed — engine, item, key — and keep its cause.
- **ERR-03** A key already held MUST be `conflict`; a request that breaks a rule `invalid`; bytes that no longer read `corrupt`, naming the invariant that broke. A store's directory that is a file, or sits under one, MUST be `invalid`, naming the file.
- **ERR-04** A decoder given any bytes MUST answer what they hold or fail `corrupt`, and MUST NOT panic.
- **ERR-05** A call past a bound MUST fail `limit`, naming the bound, what the call wanted and the bound's value, and MUST NOT return a smaller answer.
- **ERR-06** A call that fails `limit` or `invalid` MUST change nothing.
- **ERR-07** Damage to one item MUST NOT stop its neighbours: a damaged series, segment, head or row is named, listed by `damaged` and removable by `drop`, and work goes past it.
- **ERR-08** An error for a mistake a program's author can act on MUST carry its `reason`, a name of the catalogue that keeps its meaning from release to release, and a `fix` in the reader's language. A fix MUST be the catalogue's own text: no key, row or value of a store, and no way around a promise.
- **ERR-09** An option that a call does not know MUST be `invalid`, naming the option and the nearest known one, and MUST change nothing.
- **ERR-10** A transaction whose function ends while a call it made is not awaited MUST fail `invalid`, naming the call and no value of it, and MUST write nothing.

## 4. Engines

### KV

- **KV-01** A value MUST come back as it went in, bit for bit, for every serde type; a value read as another kind than it was written MUST be `corrupt`, never a plausible wrong value.
- **KV-02** A row MUST be the same bytes whether Rust, Bun, Go or Python wrote it.
- **KV-03** An expired or cleared key MUST be absent to every operation.
- **KV-04** A counter's overflow MUST be refused and leave its value as it was.
- **KV-05** A version MUST never repeat, and a write on a stale version MUST be `conflict`.
- **KV-06** A clear MUST empty a branch and every branch under it, and MUST NOT bring back a counter waiting to flush.
- **KV-07** A key with idle expiry read in its last minute MUST be renewed; a renewal MUST NOT extend a newer incarnation of the key.
- **KV-08** Counters kept in memory MUST reach the file at a flush, at close and when the store is dropped unclosed; a flush every so often, `flush_every`, MUST lose no more than its interval.
- **KV-09** A rate limit MUST let its burst through and then its rate, racing callers included.
- **KV-10** A quota MUST count a use in every window or in none; `peek` MUST count nothing, and a refund MUST NOT go below zero.
- **KV-11** `once` MUST run a key's function once and keep its answer; other callers MUST wait for it and get its answer, one too large to keep included, and a run that failed or was abandoned MUST let the next caller run.
- **KV-12** Of two transactions taking the last item, one MUST get it.
- **KV-13** A page MUST NOT hold a snapshot between pages, and MUST end before the value that passes its bytes.
- **KV-14** An update MUST write its change at the version it read, or create a key that was not there, so that updates racing on a key, two hundred at once in one process or over several, all succeed and keep their changes; an update MUST NOT wait for another to end, a cancel MUST end its wait for the next try, it MUST fail `conflict` only once other writes came first each time for 30 seconds and eight tries at least, and a change that returns nothing MUST write nothing.
- **KV-15** `count` MUST equal the number of keys `all` walks when nothing writes the branch meanwhile, and MUST NOT count an expired or a cleared key.
- **KV-16** `once` opened with `fresh` MUST answer a kept answer older than `fresh` at once, waiting for no build, and MUST run at most one build of a key in the background at a time across every client of the store, whose answer replaces the kept one, and nothing once the kept one was deleted or cleared while it ran; a handle opened without `fresh` MUST NOT be handed one.
- **KV-17** A build in the background that fails MUST leave the kept answer as it was until `keep` ends, and no other build of its key MUST start for a tenth of `fresh`, a second at least and a minute at most; past `keep` a failed build MUST give its error to its caller and keep nothing.
- **KV-18** An answer MUST say its age at the store's clock, within `[0, keep]`, and MUST be stale only when it is older than the `fresh` its answers opened with.
- **KV-19** A clear of once's answers MUST remove the answers of its branch and of every branch under it in one commit, and none beside it.
- **KV-20** An option `once` does not know MUST be refused when it opens, naming the option, before anything is sent.
- **KV-21** `once` opened `encrypted` MUST keep its answers as an encrypted bucket keeps its values, on a node's copy too, and a name MUST keep whether it is encrypted: opened the other way, it MUST fail `invalid`.
- **KV-22** A paused key of a rate limit MUST let nothing through before the pause ends, on every node and whatever rate or burst the limit is opened with since, and then one request and its rate; `allow` and `peek` MUST answer its end as when to try again, or later where the key's own times say so. A pause MUST be on disk as its call returns, MUST NOT be cut by a shorter one, and MUST end at a `reset`, which is then on disk too.
- **KV-23** A quota's window of a calendar MUST reset for every key as the local day, week or month in its time zone ends, 23 and 25 hour days included, whatever the window was before.
- **KV-24** A charge MUST be counted in every window whatever their limits, and the next `allow` MUST be refused until each window past its limit resets.
- **KV-25** A refund given the answer that counted its uses MUST lower only the windows they were counted in, and MUST leave alone a window that reset since.
- **KV-26** Callers that wait for their turn at a rate limit's key MUST pass in the order they came, whichever process of the store they came from and never faster than the limit, and one that does not wait MUST be refused while others do; on a node's copy the order is not promised.
- **KV-27** A wait for a turn MUST be refused at once when the turn cannot come within it, a pause set meanwhile included; a caller that cancels, or whose connection ends, MUST leave its turn to the next, and the store's close MUST answer every caller that waits.
- **KV-30** A run given an input MUST keep its digest beside the answer, and a run of the key with another input MUST fail `conflict` naming the key, while the answer is kept and while the first still runs; a run without one, and an answer kept without one, MUST behave as before inputs.
- **KV-31** An input's digest MUST be the same in every language, every release and every order of a map's keys, and MUST be the only thing kept of the input.
- **KV-32** An answer run inside a transaction of its file MUST commit with the transaction's rows or not at all, and another run of its key, in a transaction or outside one, MUST get that answer once it commits.
- **KV-33** Transactions of the store that read and write one key at once, fifty of them, MUST all commit, each on what the one before it wrote; where the function runs again because a key it read changed, as over the wire, it MUST fail `conflict` only once that happened each time for 30 seconds and eight tries at least.

### Config

- **CFG-01** A config MUST be its declaration, then each layer in the order written, each overriding what came before, then a live setting's kept change over them all, across a restart.
- **CFG-02** Only a setting marked live MAY change while the program runs.
- **CFG-03** A required setting missing, a value that does not read, or a key that names no setting MUST keep the config from opening, every problem said at once, each naming the layer that gave it and the setting it may have meant.
- **CFG-04** A change MUST reach every handle and watcher before it returns, versions in order; `if_version` MUST refuse a change made since.
- **CFG-05** A change that `validate` or any open handle's declaration refuses MUST keep nothing.
- **CFG-06** A secret MUST print as `***` wherever it goes — debug, logs, errors, JSON — and only `reveal` gives it; a secret MUST NOT be changed at run time.
- **CFG-07** A kept change that no longer fits the declaration, or that holds a secret as the program's type reads it, as another program's change of a map whose values hold none in its own type, MUST be ignored and said, and applied again once it fits; `strict` MUST refuse to open instead.
- **CFG-08** Files, variables, `NAME_FILE` and `.env` MUST read the same in every language.
- **CFG-09** `explain` MUST give each setting every value it was given, newest first, each with where it came from as data the same in every language: the declaration, a layer by its place, a file by its path, a variable with the `.env` file or the `NAME_FILE` file its text came from, or a change with its version and time; a line's `from` and `over` MUST be that data as text, and a secret's value MUST be `***` in it too.
- **CFG-10** A config loaded without a store MUST read the same layers, rules and secrets as one opened from a store, write nothing to disk, and refuse a live setting when it opens, naming it.
- **CFG-11** A map of entries MUST take each entry field by field: a later layer MUST merge into an entry an earlier one made rather than replace it, a variable named by the map, the entry's key and the field, or its `NAME_FILE`, MUST give that one field of an entry an earlier layer made, every field MUST keep its default, rules, `required` and `secret` in every entry and never be live, and two keys one variable would name MUST be refused.
- **CFG-12** A program that only loads its settings, with the `config-load` feature alone, MUST link no store and no SQLite.
- **CFG-13** A config declared as data, the JSON every SDK sends, MUST read the same layers, rules, secrets and `explain` as one declared by a type, and a declaration that means nothing MUST be refused when it opens, naming where.
- **CFG-14** A group a text setting beside it chooses MUST be read, checked, masked and named as the group that setting names once every layer is read: a value that names no group MUST be refused naming the nearest, a field of a group not chosen MUST be refused, and what a layer gave a group that is not chosen MUST be dropped and said.
- **CFG-15** A setting declared with no value, `"default": null` as data or each language's own optional, MUST be null until a layer gives it, a value a layer gives MUST be checked against its kind and rules, one declared a secret MUST stay a secret, and `explain` MUST say it is `unset` rather than show a value.
- **CFG-16** A file marked to hold no secrets, `secrets: false`, MUST keep the config from opening when it gives a secret, wherever the secret stands, naming the setting, the file and the variable and its `_FILE` that give it, never its value; the hint for a required secret that no layer gave MUST NOT name that file.
- **CFG-17** A variable set to nothing MUST be its setting's text, and as absent in every layer that says `empty: unset`, its `NAME_FILE` and a `.env` file's among them, each noted in `explain`.
- **CFG-18** Changes of one config made at once without `if_version`, fifty of them, MUST all be kept; one MUST fail `conflict` only once others came first each time for 30 seconds and eight tries at least.

### Locks

- **LOCK-01** A key MUST be held by one holder at a time, and given to waiters of one priority in the order they came.
- **LOCK-02** Each lease's fence MUST be larger than every earlier lease's fence of the store, across restarts and whatever the clock does.
- **LOCK-03** A hold past `max_hold` MUST lose its lease and fail `lost`, even if its function succeeded.
- **LOCK-04** A hold inside its own hold of the key, or inside a transaction, MUST be refused at once. Go is the exception for a transaction, as in DUR-07: a hold made inside one waits for the key while the transaction keeps its writer.
- **LOCK-05** A lease over a connection MUST last its ttl from its last renewal; one that ran out MUST NOT be renewed nor release a key another holds.
- **LOCK-06** A panic, a cancel or the store's close MUST let the key go and answer every waiter.
- **LOCK-07** A semaphore's name has one limit in a program: an open of the name with another limit than its first open in the program gave MUST fail `invalid`, naming both.
- **LOCK-08** A holding's `waited` MUST be at least the time its ask stood in line.
- **LOCK-09** A semaphore's place MUST be given to an urgent hold waiting before any background hold, and a background hold waiting MUST NOT keep an urgent one from a free place.
- **LOCK-10** A semaphore's background holds of a key MUST NOT hold more of its places at once than its `background`.
- **LOCK-11** A hold's `timeout` MUST count from its grant, not its ask, and a hold past it MUST lose its place and fail `lost`, as at `max_hold`.
- **LOCK-12** A semaphore's key whose holds failed `failures` times in a row, each within `pause` of the one before, a hold that ran past its timeout or `max_hold` among them and none whose client went or whose permit said `healthy`, MUST be down for `pause`: every ask of it, waiting or new, MUST be refused at once `unavailable`, naming the key and since when it is down; a success of a hold asked with the breaker MUST reset the count.
- **LOCK-13** Once a down key's pause is over, one ask of it MUST go through while the others are refused: its success MUST put the key up, its failure MUST pause it again, and if its holder goes without saying, the next ask MUST go through.
- **LOCK-14** A key's state MUST say whether it is up, since when it is down, its last failed hold, and how many wait for it and hold it; a key of a semaphore without a breaker MUST be up.
- **LOCK-15** A key's state MUST say how many holds failed in a row as LOCK-12 counts them: none after a success or a pause with no failure, the count that put the key down while it is down, and none without a breaker.

### Channels

- **CHAN-01** A subscriber MUST receive what is published after it subscribes, in order, and nothing after it stops.
- **CHAN-02** A publisher MUST NOT wait for a subscriber; a subscriber that falls behind MUST be told exactly how many messages it missed before the next.
- **CHAN-03** A message published inside a transaction MUST be handed over after its commit, in commit order, and never after a rollback.
- **CHAN-04** A handler that fails or a message that does not decode MUST be reported, and the next message MUST follow.
- **CHAN-05** `subscribers` MUST count every subscription that a publish on that branch at that moment would reach, of every process that reaches the store, and none that stopped.

### Jobs

- **JOB-01** A job MUST NOT run before its time, and jobs due MUST start in the order of their time.
- **JOB-02** A job added in a transaction or a batch MUST commit with its rows or not at all, and a worker MUST NOT see it before the commit.
- **JOB-03** An id MUST name one job; `add` MUST add only to a free id, one held by no job to run, no job running and no job done within its `dedupe`, and `set` MUST make the id's job its value whatever it was.
- **JOB-04** `update` MUST change only a job that is not running, and drop the steps kept for its old value; `cancel` MUST tell a running job's handler to stop.
- **JOB-05** A job whose lease ended MUST run again, and its stale lease MUST settle nothing.
- **JOB-06** A step MUST run once in a run, across its attempts.
- **JOB-07** A failure MUST be retried with growing waits and then fail for good; a snooze MUST count no attempt; a job that kills its process MUST fail after its attempts.
- **JOB-08** A repeating job MUST NOT overlap itself nor pile up; a cron MUST keep its zone across daylight saving and MUST be given one.
- **JOB-09** Concurrency in all, by group, and rate limits in all and by group MUST hold across workers and claims, a rate within the process that counts it; a full group, or one past its rate, MUST NOT hold back another.
- **JOB-10** `maxWaiting` MUST hold under concurrent adds; a failure that `failedTo` adds is never refused by it.
- **JOB-11** A stopping worker MUST wait for its handlers and give back, uncounted, the jobs it had not started.
- **JOB-12** A value that no longer decodes MUST fail its job, not its queue.
- **JOB-13** A page with no prefix MUST list every job its queue holds, those without ids too, and walking its pages MUST meet each job that stayed where it was once.
- **JOB-14** A page of jobs in a state MUST hold its `limit` of them unless it is the last, which has no `next`, or their values reach the 4 MiB a page holds.
- **JOB-15** `cancel` of a listed job MUST remove that job or none, never another.
- **JOB-16** `counts` MUST read every state of a queue from one snapshot.
- **JOB-17** An `upsert` MUST leave a job's time, attempts and steps as they were when the call's value and repeat are the job's, and MUST NOT add a job whose id a done job holds.
- **JOB-18** A done job's id MUST stay taken until its `dedupe` ends: a span from when it was done, or the end of the local calendar unit it was done in, across daylight saving.
- **JOB-19** A job MUST NOT start at or after its term, `ttl` or `expiresAt`, and a repeat MUST end at it.
- **JOB-20** A job that failed for good MUST be gone once its own `keep`, or its queue's, has passed, and at once for a `keep` of zero.
- **JOB-21** `runNow` MUST run its schedule once as soon as a worker is free, never beside a run under way, and MUST leave its later times as they were.
- **JOB-22** Items gathered under one id while its job waits MUST be one job's list, in the order they came, each item's JSON as it came, and none MUST be lost, also across a run: the items gathered while a job runs MUST be the next run's list alone once the run ends well, MUST follow the run's own in its retry, and MUST run as a job of their own under the id once the run fails for good.
- **JOB-23** A gathered job MUST run `settle` after the last gather under its id, and never later than `max` after the gather that started its list.
- **JOB-24** A time the store gives a job inside its quiet hours MUST be their end, for its first run and every later one: a retry's, a snooze's, a repeat's and a gather's. A set, an update or an upsert that gives no hours MUST hold its time by the job's own. A job MUST NOT start inside the hours the claiming process holds it by: a claim inside them MUST move it to their end. A call's own hours MUST win over its queue's, and a call's none MUST leave its job held by none.
- **JOB-25** A waiting job's `ahead` MUST count exactly the jobs that run before it up to 10,000; past them it MUST be 10,000 with `aheadAtLeast` true, never an estimate and never a count cut silently.
- **JOB-26** An alert MUST add one job to its queue once its condition has held for its `for`, within a second, and one once a later check finds it false, each in the commit that keeps the alert's state: a crash, a restart, a lost lease or a second process with the alert open MUST add neither twice nor lose one.
- **JOB-27** A check that fails, one that answers no boolean among them, runs again as a schedule's failed run does; it, and a check whose lease ended before its answer, MUST leave its alert's state as it was, and MUST NOT count as finding the condition false. A queue at its `maxWaiting` MUST delay an alert's job, never lose it.
- **JOB-28** An alert opened again, with another repeat, `for` or queue too, MUST keep its state, and one firing MUST NOT fire again before it clears.
- **JOB-29** A done job's result MUST be kept with it for the longer of its `dedupe` and its queue's `keepDone`, or for an hour where neither is given, and no longer; a job done without a result MUST be kept by those two alone, and one without an id not at all; a job that its `dedupe` does not keep MUST hold no id; a watcher of a done job MUST be told its result whether or not the job is kept.
- **JOB-30** A job that failed for good MUST be added to its queue's `failedTo` once, in the commit that fails it, whichever way it failed: an error past its attempts, `run.fail`, a lease lost with its process, a check that found it not done. A queue of another file, or the queue itself, MUST be refused as `failedTo`.
- **JOB-31** A worker with a `check` MUST ask it before any run that follows one that ended without an answer, a throw, a panic, a lost lease or a dead process among them, past the job's last attempt too, and MUST NOT ask it after an answer the handler returned. A job its check finds done MUST NOT run, and one past its attempts MUST fail only once its check finds it not done.
- **JOB-32** A job in the state `unknown` MUST NOT run, MUST hold its id and no place of its group or its queue's concurrency, and MUST stay so until `settle`, a later check, a write that replaces it, a cancel or its term; `settle` MUST change only such a job, and once.
- **JOB-33** A run that waits for an answer MUST end without holding a worker or counting an attempt, its steps kept, and its job MUST run again once the answer comes or the timeout from its first wait passes, across restarts and from any node. One answer MUST count: the first, one that came before the wait too, and none once the wait is over; every run of the job MUST be given the same. An answer to a job that is gone MUST be `not_found`, an answer MUST go with the value it was given for, and a handler that goes on past the end of its wait MUST fail its attempt and never settle its job.
- **JOB-34** A schedule or a queue that keeps its runs MUST hold each, with how it ended, for its span, a run whose process died among them; `lastSuccess` MUST be the last run that went well whatever failed since.

### SQL

- **SQL-01** A read MUST run on a connection that cannot write; a write with `returning` MUST run on the writer and answer once its commit is durable.
- **SQL-02** A statement MUST NOT change its connection: attaching a file, beginning or ending a transaction, or setting a pragma MUST be `invalid`, for every caller and in a migration too, and so MUST a statement whose text holds a NUL character, rather than run only what comes before it.
- **SQL-03** Migrations MUST apply in the order of their numbers; an applied migration that changed, was renamed, went missing or was put before another MUST stop the database from opening; one the program never had stops it too, but for SQL-96.
- **SQL-04** A migration that leaves a row without its parent MUST be refused.
- **SQL-05** A value MUST come back as it went in; a value SQLite would change MUST be refused; a placeholder without its value MUST be refused, not read as `NULL`.
- **SQL-06** An integer MUST travel whole in every SDK, as a bigint past what a number holds.
- **SQL-07** A transaction MUST see its own writes, roll back on an error, and roll back past five seconds, an awaited one's counted from its future's first poll.
- **SQL-08** A broken constraint MUST name it: a unique key `conflict`, anything else `invalid`, with its table and columns or its name.
- **SQL-09** An update or a delete with an empty condition MUST be refused, and so MUST a step its call would drop: a limit, an offset, an order, a group, a select or an include before an update or a delete, and a limit or an offset before a page.
- **SQL-10** Every SDK's query builder MUST write the same statement from the same steps, and refuse the same steps; a comment at the end of a piece MUST NOT hide what the builder writes after it, and a piece that ends inside a `/*` comment MUST be refused.
- **SQL-11** A database's name MUST NOT leave `sql/` nor meet another's on a file system that folds case, and a new database MUST NOT take a name Windows reads as a device, on any platform; one a store already holds under such a name MUST still open.
- **SQL-12** A migration named `….draft.sql` MUST be applied only after every one that shipped and with a copy of the database from before the first draft kept; a draft edited since it was applied MUST refuse the open, naming the command that takes the database back, and the store MUST NOT take it back by itself; `--redo-drafts` MUST take the database back to that copy and apply the drafts again; a draft renamed without `.draft`, its text the same, MUST become a migration that shipped, and its copy MUST go.
- **SQL-13** `each` MUST hold a part of its rows in memory, not all of them, and see one snapshot for as long as that snapshot lasts; a walk ordered by columns by their names MUST read on past it only after the last row it gave, and any other walk MUST fail `limit` there.
- **SQL-14** A read inside a transaction MUST carry the rows the same read carries outside it, through every way a store is reached.
- **SQL-15** An upsert of a list MUST write every row or none, in one statement.
- **SQL-16** `describe` MUST answer a statement's columns in the statement's order, each with the type its table declares where it is a table's own column, whether or not the statement answers a row, and MUST run nothing of it.
- **SQL-17** A mirror's `replace` and `upsert` MUST answer exactly the rows they added, the rows they changed as they were and as they are, the rows the source dropped, and how many the list gave as they were held; a row that came back after it was marked gone MUST be among the added with what it was before, and a new one with nothing; `upsert` MUST mark nothing gone but the keys it is given as gone.
- **SQL-18** A mirror's call MUST write all of its difference or none of it.
- **SQL-19** A mirror MUST NOT write a row the list gives as it is held, nor one whose `changeOn` columns are as held.
- **SQL-20** A `replace` its `minKept` guard holds back MUST write nothing and answer what it would have written, `suspect`.
- **SQL-21** A table's handle with a deleted column MUST NOT show, count or change a row its column marks, unless `withDeleted` or `deletedOnly` asks for the marked rows; its `delete` MUST mark the rows rather than delete them, and a statement written by hand MUST NOT be rewritten. A marked row still holds its key, which an insert of it fails `conflict` on; an upsert of that key MUST bring the row back, its mark cleared.
- **SQL-22** `purge` MUST be refused, `invalid`, on a handle that shows the live rows alone.
- **SQL-23** An update or a delete with `ifVersion` MUST write every row its conditions match when each is at that version, and none otherwise, failing `conflict` with a message that names the table and the version a row is at; no row at all MUST change nothing and fail nothing.
- **SQL-24** Every update through a versioned handle, a marking delete, a restore and an upsert's update among them, MUST raise the version by one; an update that sets the version column MUST be refused, and an insert, an upsert's among them, MUST start a row at version 0 whatever the row gives for it.
- **SQL-25** A table's `delete` and a mirror's `gone` MUST mark a row with the store's clock, a test clock among them, in the unit the mark's column names: whole unix seconds, as `unixepoch()` gives them, or milliseconds, which a column named without a unit keeps; in every SDK, and a unit that is neither MUST be refused `invalid`.
- **SQL-26** A mirror's run MUST write nothing before its commit, and its commit MUST write and answer what one `replace` of every part's rows would, in one write; a run never committed, closed, dropped, idle past five minutes, its connection gone or its store closed, MUST write nothing and leave nothing in the file; every SDK's `replace` MUST take a list or answer past one message, as a run.
- **SQL-27** The pages of a query MUST together give every row it finds once, a page having a `next` only when a row follows it: by an order that ends in a unique column whatever is written between two pages, a row its cursor names gone among it; by an order whose last values rows share, at a page's edge too, while none of the rows that share them is written between the pages.
- **SQL-28** A reader of several databases MUST answer a statement over them, each by its name, from what each had committed when the statement first read it, and MUST write to none of them however it is asked; it promises no one moment of them all. Inside a transaction of one of them it MUST be refused, as that database's own read is.
- **SQL-29** An update, a marking delete, a restore and an upsert's update through a handle with a history MUST keep each row they change as it was, with the store's time in the unit of the table's mark, in the edit's own write: both or neither. From the handle on until the store closes, so MUST a statement by hand, a batch, a mirror, a trigger and a cascade of the same store, the version raised where the write left it no higher.
- **SQL-30** A history MUST hold at most the newest `keep` past versions of a row after each edit of it, and a delete for good, the handle's or any other write's, MUST remove the row's history.
- **SQL-31** An edit MUST merge only within `merge` of its row's newest past version and only while `by` stays as it was; a delete and a restore MUST NOT merge; an update or an upsert through the handle that leaves `by` unset, and a history that cannot hold every column of its table, MUST be refused `invalid`, nothing written; any other write that leaves `by` unset MUST leave it null, where its column may be, and merge into none.
- **SQL-32** A live query MUST run again after every commit that wrote a table it reads, whoever wrote it: a statement, a batch, a transaction, a mirror, a trigger, a foreign key's cascade, a migration, a copy's home, and within a second another process. What a commit wrote that is not known MUST count as every table; a commit that leaves the answer as it was MUST give no change.
- **SQL-33** An answer's tag MUST be the same for the same columns, rows and order, cell for cell and type for type, in every language, on every platform, after a restart and in every later release, and another for any other answer.
- **SQL-34** A live query's changes MUST begin with the whole answer, `reset`, or with nothing when `since` is the tag of the answer as it stands; each change after it, applied by key to what the reader holds, MUST give the answer of its tag, and one that keys cannot give MUST be a `reset`. The next MUST be computed only once the reader took the last, and an SDK MUST go on over a lost connection from the last tag. They end when the store closes.
- **SQL-35** Changes without a key, by a column the answer has not, or by one whose value two rows share MUST be refused `invalid`, naming the key; a table's query's are by its primary key.
- **SQL-36** `expectSame` MUST fail `conflict` when the query's answer inside the transaction, what the transaction wrote among it, is not the one the tag given with the query is of, whether a read here gave the tag or a browser sent it back.
- **SQL-37** What a live query's subscriptions hold of its answer MUST count against the store's memory, and one there is no room for MUST fail `limit`.
- **SQL-38** `describe` MUST answer a column's `nullable` as `false` only where no row of any answer can hold null there, and as `true` only where its table's column takes null or the statement may make one; where the statement does not tell, it MUST say so rather than guess. The `table` and `column` it names MUST be those the value is read from, through every view, subquery and alias.
- **SQL-50** A mirror taken into its database's transaction MUST commit its writes with the transaction or not at all, see what the transaction wrote, and take a list and give an answer of any size the transaction has time for, in every SDK.
- **SQL-51** A mirror's `diff` MUST answer what `replace` would change, its `tag` among it, and write nothing; a `replace`, or a run, with `ifSame` MUST write only when its difference has that tag and otherwise fail `conflict` with nothing written; the tag MUST be the same for the same difference in every language, whatever order the list has, and in every later release.
- **SQL-52** An `upsert` given gone keys MUST mark them in its one write, or delete them in a mirror without a mark; a key its rows hold too MUST be refused `invalid`, compared as the table compares it, and one the table does not hold live MUST be ignored and not answered.
- **SQL-60** An undo MUST put back each column that still holds what its transaction left there, as the type and the bytes it was, and MUST leave every other, naming its row and the columns in `skipped`; whichever statement of the transaction changed it after `undoable`.
- **SQL-61** An undo MUST delete a row its transaction inserted only when nobody changed it since, and MUST insert one it deleted as it was, unless its key is another's by now.
- **SQL-62** An id MUST be undone once: a second undo of it MUST change nothing and give no `redo`. The `redo` of an undo MUST take that undo back by the same rules. An id past its time MUST be `not_found`, whether or not upkeep took it out.
- **SQL-63** An undo with `ifUnchanged` MUST take back everything its transaction changed or nothing, failing `conflict`, and the id MUST work still.
- **SQL-64** What a batch of a transaction's statements, a trigger, a foreign key's cascade and a `replace` changed MUST go back as what its statements wrote; an undo MUST NOT delete or change a row that others made, by a cascade among them: a row it cannot put back without that, or that a constraint refuses, MUST be skipped whole.
- **SQL-65** An undo MUST raise the version column a handle declared of each row it updates, never take it back, and MUST leave the past version of each in the table's history as an edit does.
- **SQL-66** A preview MUST name every row its function changed, by any statement, in every table of rows, and MUST leave nothing of it: no row, job, message or event.
- **SQL-70** A log's append MUST give its entry the number after its key's newest, from 1 and with never a hole, in every process and after a restart; a number a rollback gave back is the next append's, and one whose entry was compacted, dropped or deleted MUST NOT be given again. A delete of the key takes a number too, which its `reset` names.
- **SQL-71** An append with `ifSeq` MUST write only while the key's newest entry has that number, 0 for none, and fail `conflict` otherwise, leaving a transaction as it was.
- **SQL-72** A log's tail MUST give every entry after its number once, in the order of their numbers, those there and then each as its commit makes it, with no gap between the two: over a lost connection too, from its place. A reader slower than the writers MUST hold its place and a page at most.
- **SQL-73** A compaction MUST write its state and let go of the entries it was made of in one commit, or neither. What is appended while its function runs MUST stay, and when the key was compacted meanwhile it MUST fail `conflict` and write nothing. Its function MUST hold no writer.
- **SQL-74** A read from a number whose next entries were compacted or dropped, or past the newest entry, MUST begin with a `reset` that gives the state and the number it goes up to, or no state where `keep` dropped them, and never start in the middle without it; on a node's copy a number past the newest waits for the copy instead.
- **SQL-75** What another process, or a copy's home, appended or changed MUST reach a tail within a second of reaching the file. An append, a compaction or a drop on a copy MUST be its home's, and a page is read on the copy.
- **SQL-76** A table's changes MUST name every row inserted, updated or deleted after they were opened, by any statement, batch, trigger, cascade or process, in the commit that changed it and in the order of the commits, by its primary key with each value's type, and nothing of a rollback. An update that changes the key is a delete of the old and an insert of the new.
- **SQL-77** A row that SQLite removes to make room for another, as `replace into` does, MUST be told as the other's insert alone. A table whose triggers went, as when a migration rebuilt it, MUST have them back at the next open or read of its changes, and every reader MUST then begin with a `reset`. `dropLog` and `dropChanges` MUST leave no trigger and no row behind once upkeep ran.
- **SQL-78** A log's `keep` MUST keep an entry for that long by the store's clock and drop it within a minute or so after, a table's change within a hundredth of `keep` more. It is the log's own, kept in the file: an open that says none changes nothing.
- **SQL-79** A log's `delete` MUST take out every entry of the key and its state in one commit, a transaction's with the rest of it or not at all, and answer whether there was any. Every reader of the key from before it, one that holds its newest entry too, MUST then begin with a `reset` that has no state, an append that expects an entry from before MUST fail `conflict`, and a compaction under way MUST write nothing. Only the key's name and its last number stay.
- **SQL-80** A table opened with a rule of who sees its rows MUST read and write nothing until it is told for whom, or `unscoped`: such a call MUST NOT compile where the language can refuse it, and elsewhere MUST fail `invalid` before anything is sent. A rule that gives no SQL MUST be refused `invalid`, and never read as every row.
- **SQL-81** Every statement the builder writes for a viewer, a read, a count, an aggregate, a page, a walk, a live query, a join or an include of the handle, MUST find only rows the table's rule shows, whatever the query's own conditions and the rule's hold; a left join MUST give a row it hides as one that is not there; a join that names such a table alone MUST be refused `invalid`. A statement written by hand MUST NOT be rewritten.
- **SQL-82** An update, a delete, a restore, a purge and an upsert's update for a viewer MUST leave a row the rule hides as it was, and with `ifVersion` MUST answer as if it were not there. An insert MUST NOT be asked about by the rule: it gives back the row it wrote, seen or not.
- **SQL-83** A history read for a viewer MUST give nothing of a row the rule hides now, and no version the rule hides as it was.
- **SQL-84** A table's handle taken into a transaction of its database MUST keep the rule, the deleted and the version columns and the history it was opened with. A page's `next` MUST read on though the rule gives other values for the next page than for the one before.
- **SQL-90** A fork MUST hold its database as it stood at one moment, all that lives in the file among it and the bytes of its files; a write of either after that MUST NOT reach the other, and a drop of the fork MUST leave the database and its files as they were, and a fork MUST delete no object of a bucket. One that would leave the disk less free than the store keeps MUST fail `limit` before a byte is written.
- **SQL-91** A fork under a name the store holds MUST be `conflict`; a fork cut short by a crash MUST NOT open, and what it left MUST go at the next open of a database. A fork past its `ttl` MUST go within a minute while the store runs background work, or as the store's first database opens; a handle of one that is gone MUST fail `closed`, and a drop of a database that is no fork MUST be `invalid` and change nothing.
- **SQL-92** A worker on a queue of a fork MUST take no job, copied or added, unless the fork was made to run them.
- **SQL-93** A backup MUST hold no fork unless the fork was made for backups, and a node MUST copy none; one restored from a backup MUST be a fork still, its `ttl` and its jobs' rest with it.
- **SQL-94** An open with `migrationCopies` MUST keep the database as it was, its files among it, before it applies a migration that shipped, and apply nothing when it cannot; it MUST keep the newest so many. Taking the database back MUST give what the newest copy holds, whole or not at all. In a file a node keeps both MUST be `invalid`.
- **SQL-95** A migration marked `-- additive` MUST be refused when it drops, renames or changes a table, column, index, view or trigger there was, asks a value of every insert, deletes rows there were, updates a column there was, or has a new constraint refuse a write that was taken before, as SQLite says what it did and not its text.
- **SQL-96** A program MUST open a file that applied migrations it lacks when each of them was found additive as it was applied, with one warning that names them, and MUST be refused the file for any other, one a release before the mark applied among them.
- **SQL-97** A migration, or the copy before it, that holds the database's writer past a few seconds MUST say so in the log now and then until it ends.

### Blobs

- **BLOB-01** A file MUST appear whole at its commit or not at all; an upload that does not commit, is cancelled, or disagrees with its size MUST leave nothing.
- **BLOB-02** A whole read MUST be checked against the file's SHA-256 and fail `corrupt` before its end if a byte changed; the scrub MUST find each change once.
- **BLOB-03** A reader MUST keep what it opened through a replace or a delete, on every platform.
- **BLOB-04** Of two writes that read one ETag, one MUST conflict unless the first put back the very bytes it read, since an ETag names a file's bytes alone; `create` MUST write once.
- **BLOB-05** A copy MUST share the bytes and outlive its source.
- **BLOB-06** Opening the store MUST remove what a process that died left half written.
- **BLOB-07** A file past `max_file_size`, or one that would leave the disk less free than the store keeps, MUST be refused and leave nothing.
- **BLOB-08** A path MUST be its own bytes on every file system.
- **BLOB-09** Memory MUST NOT follow a file's size.
- **BLOB-10** The store MUST NOT write, rename or remove anything under a directory's path.
- **BLOB-11** A file that appeared, went, or whose size or modification time changed MUST be told by the next scan that reads its folder, and a reader that follows its cursor, or walks from the start, MUST end with what the list holds.
- **BLOB-12** A scan MUST NOT tell a file removed whose folder it could not read, MUST NOT enter a folder on another file system, and a scan of a missing, unreadable or newly empty folder MUST fail and change nothing.
- **BLOB-13** A read MUST hand back only bytes of the version its `get` opened, and fail `conflict` once the file moved; in a `growing` directory each piece MUST bring the size and the time of the file as it was read. A copy MUST NOT serve a file whose size or time is not the list's.
- **BLOB-14** No read MUST leave the directory's folder, through a link or a path, even one swapped for a link between the scan and the read.
- **BLOB-15** A connection that came with a token MUST NOT name a path of the server's machine.
- **BLOB-16** A scan's memory MUST NOT follow the number of files.
- **BLOB-17** A file of a set with `idle` MUST live its term from its last `get` or `head`, and `list` and `usage` MUST renew nothing.
- **BLOB-18** A write past `max_size` MUST remove the lowest rank first, the rank a file's last use, a day later for a file read since its write, and never the file it writes.
- **BLOB-19** A write MUST commit only leaving its set, its files and reservations together, at most `max(max_size, its size before)`, or fail `limit` with nothing it evicted removed.
- **BLOB-20** `max_size` and `when_full` MUST be the set's, kept in its file: an open with another MUST fail `conflict`, and only `set_max_size` MUST change them.
- **BLOB-21** Concurrent `getOrCreate`s of one path, in the store's process and through its server, MUST run the function once while its run holds the path, and each MUST get the file that run wrote or the error it failed with.
- **BLOB-22** A `getOrCreate`'s result MUST land only while its run holds the path, and only on an empty path or over the file its input made old: a `put` or a `delete` of the path meanwhile ends the run, and a run past its `timeout` writes nothing.
- **BLOB-23** With `when_full` refuse, a write that grows its set past `max_size` MUST fail `limit` and remove nothing.
- **BLOB-24** `trim` MUST leave its set's files at most `to` in the eviction's order and keep its ceiling, and MUST be refused on a set whose ceiling refuses.
- **BLOB-25** A `list` and a `clear` of files kept in a database, inside that database's transaction, MUST see what the transaction wrote and deleted; a `clear` MUST end the reservations in its folder; the `clear` MUST commit with the transaction's rows or not at all, and leave what the transaction writes to the folder after it.
- **BLOB-26** A reservation MUST count its size toward its set's `max_size` and its folder's `max_folder_size` from its commit until it is committed, cancelled or runs out; of reservations and writes made at once, those that succeed MUST fit together.
- **BLOB-27** A write through a handle with `max_folder_size` that grows a folder directly in the set past it MUST fail `limit` and remove nothing.
- **BLOB-28** A reservation whose hold ran out MUST give its place to the next write that needs it, without waiting for maintenance, and its `put` and `commit` MUST fail `lost`.
- **BLOB-29** A slot's `commit` MUST publish exactly the bytes put, whole, and MUST NOT fail for room; without bytes it MUST fail `invalid` and keep the hold.
- **BLOB-30** A `reserve`, a `commit` and a `cancel` inside a database's transaction MUST commit with its rows or not at all; a slot whose bytes landed MUST survive a restart until its hold runs out.
- **BLOB-31** A set in a bucket MUST keep its rows, ceilings, reservations and transactions as one on the store's disk does, and no call MUST wait for the bucket while it holds a file's writer.
- **BLOB-32** A file MUST NOT name an object that was not whole in the bucket at its commit; an object no file names MUST be deleted once its `keep` is over, through a crash and a bucket that does not answer.
- **BLOB-33** What a slot's link writes once its bytes landed MUST NOT change the file.
- **BLOB-34** A store that does not own a bucket's prefix, another having written there first, MUST delete no object under it until an open adopts it.
- **BLOB-35** A set opened with another `addressing` MUST go on in its bucket: its files, its ownership of the prefix and the objects it let go stay as they were.
- **BLOB-40** A `getOrCreate` given an input MUST return a file made from that input alone: one made from another, put by hand or kept by a release before inputs MUST be made again over the one there, and a call without an input MUST take whatever file is there.
- **BLOB-41** With `serveStale` a file of another input MUST be returned at once, marked stale, while at most one run makes the new one, whose failure MUST leave the old file.
- **BLOB-42** A failure kept by `backoff` MUST answer every `getOrCreate` of its path and input until its time, across a restart, and run nothing; a write or a delete of the path MUST forget it.
- **BLOB-43** A file its function gave with `cache: false` MUST reach every call that waited for the run, and MUST be written nowhere: a file already at the path MUST stay as it is.
- **BLOB-44** Of a set's builds, every client's counted, no more than a handle's `concurrency` MUST run at once for its calls, and a call whose build would be one past its `maxWaiting` waiting MUST fail `limit` at once; a call that waits for another's build of its path MUST count as none.
- **BLOB-45** The function of a `getOrCreate` MUST be told to stop once its `timeout` passes, its store closes, or, unless its run is one behind an old file, its caller gives up; what it then fails with MUST be kept by no `backoff`, and a call that waited for it MUST ask again.

### Records

- **REC-01** An event MUST come back as it was written: each value as it was spelled, its fields, its time, its id.
- **REC-02** A list of events MUST be appended whole or not at all; a refused one names its place, and an event whose id its stream holds is nothing, not a refusal (REC-11).
- **REC-03** An appended event MUST be readable at once, before it is packed, and MUST survive an abrupt exit.
- **REC-04** A read MUST return events in event time, those of one time in the order they were appended, within a stream and across streams, each once, across packed segments and what waits; events of one time that v0.1.0 packed keep the order v0.1.0 read them in (NOT-12).
- **REC-05** A page MUST hold its `limit` of events that match, less those of a time the limit would split, unless it is the last, which has no `next`; it MUST NOT split one timestamp nor lose one.
- **REC-06** A count MUST find what a list finds; a sum of integers MUST be exact past 2⁶³.
- **REC-07** A poll MUST give every packed event once from its cursor, across merges, and MUST say how many `keep` removed before it reached them.
- **REC-08** A tail MUST give the events appended after it opened, and say how many it missed when slower than the writers.
- **REC-09** A stream's `keep` MUST be its own; another `keep` for an open stream MUST be refused, naming both.
- **REC-10** Another program's lines MUST become events however they were cut; a stack trace's or a JSON value's lines MUST become one event.
- **REC-11** An event's id MUST name one event of its stream while the stream holds that event for a read or a poll, or held it until a delete took it out, and MUST be let go once no part the stream keeps spans the event's time, or a drop removed it: an append of an id the stream holds, or of one an earlier event of its list has, MUST write nothing and say so, the rest of its list written whole, and the first event of an id stands whatever a later one carries.
- **REC-12** A filter MUST find a key written twice by its last value, the one a read gives for it, before the event is packed and after.
- **REC-13** An event appended to a stream opened from a database (`db.events`), inside the database's transaction or batch, MUST reach the stream exactly when that transaction or batch commits: never when it rolls back, in the stream when the commit returns unless the stream refused it then, and once even after a crash between the commit and its move, which the stream's next open from the database or maintenance completes; an append of it around the transaction from inside its function MUST be refused where the SDK can tell.
- **REC-14** A stream MUST say which names its events have and which keys their fields and contexts hold, each with how many events carry it and a key with the kinds of value it holds, without the program reading its events; the counts MUST follow what the stream holds, waiting and packed, across merges and expiry, and a segment an earlier release packed is counted once upkeep reaches it.
- **REC-15** A records query field an SDK does not know MUST be refused `invalid`, naming the field, and never dropped.
- **REC-16** An aggregate given `fill` MUST answer a row for every span of the range the stream keeps, for each value of `by` the answer has, an empty one counting 0; one without a start MUST be refused, and rows past what the store's memory holds refused `limit`, never a smaller answer.
- **REC-17** A row of a calendar MUST carry the local date its span begins on, in the aggregate's time zone.
- **REC-18** A `where` with a list MUST find what each of its values would find on its own, joined; `not` MUST find an event without the key; a `where` whose value it cannot take MUST be refused, never match nothing; each before the event is packed and after.
- **REC-19** `largest` MUST give the events that sorting every event the query finds by the key's number, largest first, would give first, events of one number in read order, an integer compared with a float exactly; past the memory budget it MUST be `limit`, never a shorter list.
- **REC-20** Once a delete returns, no read, count, top, aggregate, poll, field list or stream's list MUST find an event it deleted, nor a value only those events held: in a context, among a stream's keys and their counts, in a block's filter, or in records.db's free pages and its WAL; an event appended before the call that its query finds MUST be deleted, waiting or packed.
- **REC-21** A delete MUST NOT move what a cursor, a place or an order names: a poll from any cursor given before it MUST give every other packed event once, and events of one time MUST keep their order, those v0.1.0 packed included (NOT-12).
- **REC-22** A `where` kept to a database's statement MUST find what a list of the values its one column gives would find, the statement read once as the query starts, on a reader of its database, and again for a page asked after: no moment of the database is promised with the events. An integer MUST equal the JSON integer it spells, 1 and 0 also `true` and `false`, a text the JSON string of it and never a number, a real the number JSON writes; a null MUST match nothing and a blob MUST be `invalid`; it MUST answer however many rows the statement gives, held of the store's memory as they are read; a value past 4 KiB or past the store's memory it MUST be `limit`, a statement that writes or gives other than one column `invalid`, and a tail's `where` MUST refuse one.
- **REC-23** `sessions` MUST cut the events a query finds in the order of their times, equal times in their arrivals, across streams, segments and what waits, those v0.1.0 packed included: a session the events of one value of `by`, each within `gap` of the one before, a pause past `gap` or a span past `max` from its first event beginning the next; `firstSessions` MUST keep each value's first sessions of the range; a session's `count` MUST be every event of it however few it keeps; one whose first event lies within `gap` of the range's start, or its last of the range's end, MUST be `partial`; past what the store's memory holds of its sessions and the events they keep it MUST be `limit`, never fewer sessions.
- **REC-24** A count of a range alone, with no name, level, trace, `where` or text, MUST take the own count of a block or of a row that waits where the range and its stream's keep hold the row whole, no event was deleted from its segment and no read met it damaged, and read none of its bytes; of a block the range cuts it MUST read the times alone. What it reads MUST NOT grow with the events outside its range.
- **REC-25** An aggregate of a range alone that only counts, with no `by`, `stats` or `distinct`, MUST count as REC-24 has a count do, a row's own count taken where one span of time holds the row whole and the times alone read of a block a span or the range cuts; its rows MUST be those an aggregate that reads every event gives.
- **REC-26** A count, a `top` and an aggregate MUST answer what they would had they read every event whole, whichever of an event's parts they read: a key written twice by its last value, a field's value before its context's, a message before a field of that name, and the fields a segment keeps whole as those it keeps in columns.
- **REC-27** An aggregate, a `top` and `sessions` MUST answer whole however many rows, different values or sessions the answer has, what they hold reserved of the store's memory as it fills; the store's memory alone MUST refuse them, `limit`, and never with a smaller answer.
- **REC-28** A percentile an aggregate gives of a field MUST be the number at its nearest rank, ⌈percent × samples⌉ and 1 at least, among the row's numbers of that field in their order, one of the row's own with its bits, an integer against a float compared exactly and the rank the decimal that was written; a percent that is not above 0 and at most 100 MUST be `invalid`, and the numbers a row holds are reserved of the store's memory, which alone refuses them.

### Logger and console

- **LOG-01** A log call MUST NOT wait for the file: a full buffer drops the line, counts it and says so once a quiet period.
- **LOG-02** A logger or writer dropped or closed MUST lose none of the lines it holds.
- **LOG-03** A console line MUST be the same bytes in Rust, Bun, Python and Go.
- **LOG-04** A redacted field MUST be kept nowhere; a secret MUST be hidden whatever its key's spelling, URL passwords included.
- **LOG-05** Each of `LOG_LEVEL`, `LOG_CONSOLE_LEVEL`, `LOG_FORMAT` and `LOG_TIME` MUST win over its own option or part of one in the code, `LOG_LEVEL` over `level` or its `store` part and `LOG_CONSOLE_LEVEL` over its `console` part, and none MUST turn a console on; `LOG_LEVEL` MUST leave a `console` part the code gave as it is, and `LOG_CONSOLE_LEVEL` MUST change only what is printed, and so on a logger of the console alone, which only prints, it wins over `level` and `LOG_LEVEL` too; a value no one can mean is ignored and said once.
- **LOG-06** Writing a log line MUST NOT log again.
- **LOG-07** A store's logger MUST follow the config `log`, its level live for every logger of the store, Python's `log_handler` among them: the level kept, and the level printed too unless the code's `level` has a `console` part.
- **LOG-08** A store's logger's `level` MUST set what it keeps and what it prints, one level both and `{ store, console }` each apart, a part left out as `level` left out: no `store` part keeps every level, and no `console` part prints what is kept. The `console` part MUST change only what is printed: every line at the `store` level MUST be kept with the same fields and context whatever the `console` part, and an event, which has no level, MUST be printed and kept.
- **LOG-09** A field given no value, `undefined` in TypeScript or what a `replace` drops (`undefined` in TypeScript, `None` in Rust, an empty `slog.Attr` in Go), MUST be left out of the console line and of what is kept, in a logger's fields and context and in an appended event's, and `null` MUST stay `null`; Python's `None`, which a Python `replace` cannot drop a field with, and Go's `nil` are values and stay `null`, and a Rust field's `None` stays what `tracing` and serde make of it.
- **LOG-10** A key a nested `with` gives again (`bind` in Python, a span inside another in Rust) MUST replace the outer one's value where that stood, once, on the console, in what is kept and for a filter.
- **LOG-11** Whether a stream shows colours MUST follow one rule in every logger, in every language, in the command line and in `colors`: off under a `NO_COLOR` of any value but an empty one or a `TERM` of `dumb`; otherwise on where `FORCE_COLOR` is other than `0`, a pipe or a file too, and on a terminal alone without it.

### Metrics

- **MET-01** A sample MUST be kept bit for bit — `-0`, NaN payloads and infinities included — through every codec, file and restart.
- **MET-02** A series MUST be its name and its labels; names and labels beginning `tinystore_` or `__` are the store's and MUST be refused from a program.
- **MET-03** An ingest MUST be applied whole; a late sample behind what is sealed MUST be refused, never reopen a block (MET-16): a gauge's `replace` is the one call that rewrites what is sealed (MET-19).
- **MET-04** An aggregate MUST be exact and rounded once, across blocks, counter resets and retention; buckets of any width, or of a calendar in a time zone, MUST add up to the range, and a rate MUST count the seconds its bucket has.
- **MET-05** A bucket the range, the clock or retention cut MUST say `partial`; a step across a whole empty bucket MUST say `gap`; no other bucket says either.
- **MET-06** A summary MUST answer only for a whole block inside one bucket and the range; anything else MUST be decoded.
- **MET-07** A `read`, a `latest`, a comparison and an aggregate MUST read any number of series and samples, a snapshot's room of their bytes at a time, and hold of the store's memory what they answer, a read 32 bytes a sample; they MUST fail `limit` only by the store's memory, naming it, and never with a smaller answer; a plan MUST say what the call will read, the series, the bytes and the samples it decodes, and name the store's memory where the call's answer whole is more than it holds, and MUST decode no block.
- **MET-08** A gauge's percentile MUST be a sample at its nearest rank; a timer's MUST be the bucket that holds the rank.
- **MET-09** Instruments MUST count into one total across threads and connections; a batch sent again MUST change nothing, and one whose answer a lost connection took MUST count once.
- **MET-10** A call an instrument refuses MUST change nothing; one refused instrument MUST NOT keep the others out of a flush.
- **MET-11** A set of labels past 2000 an instrument MUST count into `__overflow`, and groups MUST still add up to the total.
- **MET-12** A name's `keep` MUST be its own; retention MUST clip a read before a summary is chosen.
- **MET-13** A series MUST be deletable whole, damaged or not, its neighbours untouched.
- **MET-14** `self_metrics` MUST be off unless asked for, and a store opened without it holds none of its own names.
- **MET-15** A text in Prometheus' format or OpenMetrics' MUST be written whole, each sample as the kind its family's type gives and its value bit for bit, or refused whole, naming the line it cannot read; a family's `# HELP` MUST give each name it writes a help, and its `# UNIT` the names whose values are in that unit, where the name has none, never replacing what `describe` gave.
- **MET-16** An ingest sent again MUST change nothing, packed or not: a sample behind what its series has packed that is bit for bit the one packed at its time MUST be taken as nothing, and any other MUST refuse the ingest whole, naming the sample's time, `at`, and the time its series has packed before, `packed`.
- **MET-17** A read or an aggregate given `limit` MUST answer a page of `limit` samples or buckets at most, stopped by no bound of a query, with `next` unless it is the last, each `next` past the `after` it went on from; the pages `next` leads to MUST give, for data unchanged between them, exactly the samples or the buckets one call without `limit` gives, each once and in order; a page MUST NOT split a bucket nor make one `partial`; an aggregate's page MUST read the stretch of the range its buckets cover and nothing the pages before it read; a cursor MUST be refused with another query.
- **MET-18** An aggregate of series a program holds MUST answer, bucket for bucket, what a query of the same samples in a store answers for the same range and buckets.
- **MET-19** A gauge's `replace` of a range MUST leave the range holding exactly the samples given, each bit for bit, whether the store had packed the range or not, in one write that a read sees whole or not at all; an aggregate over the range MUST answer what a read of its samples gives; the same samples sent again MUST change nothing; a counter's or a histogram's MUST be refused `invalid`, a sample outside the range `invalid`, a range outside what the name keeps `too_old` or `too_new`, and what the range holds MUST be held of the store's memory as it is read, which alone refuses a range too long, `limit`.
- **MET-20** An aggregate MUST answer a group of any number of series, for every `op`, a percentile's too, with `limit` or without, and give each group the buckets a call of that group alone gives; a page MUST decode the samples of the series of its own groups alone, each series once a stretch of the range it reads.
- **MET-21** An aggregate's page MUST count toward its `limit` only the buckets it answers, unless it fills (MET-35), so that a stretch without samples ends no page; a page that is not the last MUST hold `limit` buckets, and a group a page cut MUST go on with a bucket on the page after, for data unchanged between them.
- **MET-22** A read's page that is not the last MUST hold a sample.
- **MET-23** An aggregate that skips NaN MUST say each bucket's NaN samples it passed over, count them in no value, and refuse an infinity as one that does not skip; a bucket of NaN alone MUST have no value, never a zero, and is left out as a bucket without samples is.
- **MET-24** A `read`, an `aggregate` or a `latest` MUST see every change the caller's own instruments made before the call, and every change other processes' instruments had delivered to the store before it, without a `flush`; a page after the first MUST keep the first page's clock, and `explain` MUST write nothing.
- **MET-25** A metrics query field an SDK does not take MUST be refused `invalid`, naming the field, never dropped; a query of no condition at all MUST be refused saying so, not as one of `Not` alone.
- **MET-26** An aggregate given `fill` MUST answer, for every group it answers, every bucket of the range that retention keeps, an empty one with no samples and no value, never a zero; one with no start, or without `limit` of more buckets a group than the store's memory holds, MUST be refused before anything is read (MET-35).
- **MET-27** A bucket of a calendar MUST carry the local date its span begins on, in the aggregate's time zone; a bucket of `every` none.
- **MET-28** A walk of an aggregate's pages MUST yield each group once, its buckets whole and in order, its parts from the pages it spans joined; a page read by hand keeps `more`.
- **MET-29** An instrument given `maxSeries` MUST count a new set of labels past it into `__overflow`, and the first overflow MUST be said once where the program's TinyStore lines go, in every SDK; another `maxSeries` for an instrument the store holds MUST be refused `invalid`.
- **MET-30** An ingest of up to 100,000 samples and 32 MiB MUST be one write, applied whole, through every way a store is reached, a message past one body going up in pieces; past either bound it MUST be `limit`, writing nothing.
- **MET-31** The Prometheus text an exposition writes MUST be read back by the store's own ingest to the same names, labels, kinds and help, and to each series' newest sample bit for bit, a NaN's payload alone excepted, which no text spells; a name or a label past the 0.0.4 format's characters MUST be written, and read back, with `_` in their place, and a series whose name or labels so spelt are another's MUST be left out and counted as skipped.
- **MET-32** An exposition MUST write every series the store holds within its prefix and `since`, however many a name has, or fail; it MUST NOT stop short of them silently.
- **MET-33** A `compare` MUST answer the `op` of the newest window, `[now − window, now]` at one reading of the store's clock, its millisecond included, against the median of the same `op` over the windows before it: with `sameHour`, `[now − k·24h − window, now − k·24h)` for k = 1 … `against` / 24h, otherwise `[now − (k+1)·window, now − k·window)` for k = 1 … `against` / `window` − 1, 1000 at most, more refused `invalid`; a window without a sample MUST count in no median and the answer MUST say how many windows its usual stands on; a value, a usual or a ratio it cannot give MUST be absent, never zero; and it MUST read any number of series, each window on a walk of its own under the one clock, the store's memory its one bound (MET-07).
- **MET-34** A comparison by groups MUST answer, as its page's `items`, for each group of its series by `by` or `without`, what a `compare` of that group's series alone answers, a group of any number of series for every `op`, a percentile's too, and a group without a sample in any window left out; given `limit`, a page MUST hold `limit` groups, fewer only on the last, going on past the groups it leaves out, and give `next` unless it is the last; the pages MUST give, for data unchanged between them, exactly the groups one call without `limit` gives, each once and in order, and keep the first page's clock; a cursor of another query or other windows MUST be refused.
- **MET-35** An aggregate given `fill` and `limit` MUST count every bucket a page answers toward its `limit`, an empty one too, and MUST fill each group's stretch of every page, so that the pages give, for data unchanged between them, exactly the buckets one call without `limit` gives, a group without a sample in the range still left out; past the buckets one call answers a group, the pages MUST go on to the range's end.
- **MET-36** An ingest within MET-30's bounds MUST be written whole however many of its samples are one series', a series packed in the call's own write where its samples not packed yet would pass 16,384; what that write packs MUST lie before every later sample of the call, and the call sent again MUST change nothing.

### Search

- **SRCH-01** A search by words MUST answer what scoring every document answers, under sets, deletes, packing and purging; of equal scores the document set first comes first.
- **SRCH-02** A search by a vector MUST answer the exact best by cosine unless `recall` is asked for; with `recall`, each hit's score MUST still be its exact cosine.
- **SRCH-03** A filtered search MUST answer what scoring every document the filter passes answers.
- **SRCH-04** A set MUST be seen by the next search; a deleted document MUST never answer again.
- **SRCH-05** `set_many` MUST set every document in one commit or none.
- **SRCH-06** A change that needs the documents read again MUST NOT expose a half-built index: the old one answers and takes writes until the new one switches in, and a restart goes on.
- **SRCH-07** A table's index MUST change in the commit that changes the row, and a rollback MUST change neither; a search in the transaction that wrote MUST see its writes. A row SQLite itself removes for a `replace` on a unique column other than the key, which no trigger tells of, MUST leave its index when a search next meets it, and such a hit MUST never be answered.
- **SRCH-08** A write from beside the store MUST reach a table's index at the store's next write to the file, or within a second.
- **SRCH-09** A misspelt word that no other form of it is held for (SRCH-32) MUST be read as its nearest and `corrected` MUST say so; a word that matches MUST never be changed.
- **SRCH-10** An index MUST answer after a restart as before.
- **SRCH-11** A search with `prefix` MUST find every document holding a word its last word begins, of the 64 most held it begins in a field, unless a space follows that word or it is a single letter, and MUST answer what scoring every document answers.
- **SRCH-12** An index with `layouts` MUST read a piece of a search's text whose words find nothing as typed as the same keys type in its other layout when every word that reading gives finds something, and `corrected` MUST say so; a word that finds something as typed MUST never be read so.
- **SRCH-13** A search with `prefix_every` MUST read each of its first eight words of two letters or more as the start of others too, whatever follows it, and MUST answer first the documents that hold a word for every word of its text, then the rest, each part as scoring every document answers and its scores never rising down the page.
- **SRCH-14** A search with `matches` MUST say in each hit where each of its words matched, by the keys it found documents by: ranges, in the unit its client slices strings in, that slice the text the document or the row holds to a word found as written, by its stem, in another form or once corrected, whole, and to the letters typed of a word its prefix began, the query's word as its text wrote it beside each, overlapping ranges joined; a text whose letters cannot be placed MUST answer no range rather than a wrong one.
- **SRCH-15** Each hit of a search MUST carry its vector's cosine with the search's where both have one, and the score its words gave it where they found it, as a search by its words alone scores it; with `minSimilarity`, a search MUST find by its vector no document whose cosine is under it.
- **SRCH-16** A maintenance pass of an index that keeps failing MUST be told by its `status()`, beside `ready` or `rebuilding`, from its first failure until a pass of it passes; `ready()` MUST NOT fail for it where it waited before.
- **SRCH-17** A table's index's search kept to the rows of a statement of its database MUST answer what the same search with those rows' values as a list answers, the statement read in the snapshot the search reads, however many its rows, held of the store's memory, which alone refuses them, `limit`.
- **SRCH-18** A search with `total` MUST answer the exact number of documents it finds, under its filter and in its snapshot, whatever its `limit` and `offset`, when that number is 10,000 or less, and otherwise 10,000 with `atLeast`; it MUST never answer an estimate.
- **SRCH-19** A table's index keyed by several columns MUST hold each row once, by its key's values together, and follow every change of it as an index keyed by one column does; an index keyed by one column MUST keep its ids, triggers and settings as before.
- **SRCH-20** A table's index opened with another table or key MUST read the new table beside it while its old rows answer every search and take the old table's writes, and switch in only once the new table is read whole, with the writes to it made meanwhile, as SRCH-06 holds a rebuild to; from the switch on, a write to the old table MUST NOT reach it.
- **SRCH-21** A table's index whose table a migration dropped MUST be dropped, its rows and its name, when search next starts in that database's file, said once in the log; a table a migration rebuilt under its name MUST keep its index, read again.
- **SRCH-22** A search with `snippet` MUST give each hit that holds the field a piece of the field's own text, from the first word that starts within `around` characters before the field's first match to the last that ends within `around` after it, `…` where text was cut and no markup added, and MUST never cut inside a character; its marks MUST name every match inside the piece and no other. A hit that matched elsewhere, or by its vector alone, MUST get the field's start, `2 × around` characters, unmarked.
- **SRCH-23** An index with `synonyms` MUST find, by a search for a short form, each document whose field holds its phrase, the phrase's words adjacent and in order by the index's stems, and by a search for the phrase's words each document that holds the short form; its `matches` and snippets MUST mark the text that stands there. The words a synonym adds MUST count in no field's length, so that a field's statistics are its written words alone.
- **SRCH-24** A search among several indexes MUST search every one of the store's indexes of documents it names in one snapshot of search.db, so that a write committed while it runs reaches none of their groups or all of them; a table's index is searched in a snapshot of its database's file, and groups of different files are not one moment.
- **SRCH-25** An index of a search among several that fails MUST be said in its own group, its error's kind and message and no hit, while every other group answers; the call MUST fail only when every group fails, with the first group's error, or when its cancel or its timeout stops it, `cancelled`, whichever group it stopped in.
- **SRCH-26** A search among several indexes MUST order `merged` by reciprocal rank fusion, the hit at rank `r` of its index, from 1 and counting its group's offset, weighing `boost / (60 + r)`, equal weights by the group asked first and then by rank, and MUST NOT compare the scores of two indexes; each entry MUST name its group and carry the hit its group holds.
- **SRCH-27** A group's `more` MUST say exactly whether its index has a hit past the group's offset and limit under the group's filter: false at exactly the limit, true at one past it, the 1001st hit included.
- **SRCH-28** An index rebuilt beside itself MUST be listed, once its rebuild switches in, with the time a program last opened it, the open the rebuild followed among them, never as never opened.
- **SRCH-29** A group of a search among several indexes MUST page as a search of its index alone does: its hits MUST be that search's at the same `offset` and `limit`, `offset` and `limit` together 1000 at most and past it `limit` before any index is searched.
- **SRCH-30** A document set with `aliases` MUST be found by a search for each alias, the word read as the index reads any, as a match of the field the alias names and weighed as that field, and no other document MUST be found by it, whatever the same alias means in another; its `matches` and snippets MUST mark that field's text whole, from its first word to its last. An alias MUST count in no field's length.
- **SRCH-31** A document's aliases MUST be those its last set gave: a set without them MUST leave it none and a delete MUST take them, changing no other document and reading the index again for none; they MUST survive merges, purges and rebuilds, and an alias of a field a rebuild no longer reads MUST find nothing until a rebuild reads the field again.
- **SRCH-32** A word of two or more letters, all of them English, that an index holds nowhere as written MUST be read, before a layout or a typo, as the index's own words of its English stem, the 8 that the most documents hold, by the dictionary SRCH-09 reads and only where the search's snapshot holds them; `corrected` MUST NOT tell of it, and `matches` and snippets MUST mark the word found. A word held as written MUST answer as before, a last word of a `prefix` search that begins another MUST stay a prefix, and an index with typo tolerance off MUST read no other form.

## 5. Replication

These hold for a node, `Options::node`; a store alone keeps no log.

- **REPL-01** Every commit of a home's file MUST be handed to its log once, in commit order, and the log MUST rebuild the file byte for byte.
- **REPL-02** A commit its log could not take MUST answer `outcome_unknown`, and the file MUST take no write until it opens again.
- **REPL-03** A process that died MUST lose no commit to its log.
- **REPL-04** A copy MUST be its home's file page for page after each commit it applies; a reader of a copy MUST NOT see half a commit.
- **REPL-05** A copy MAY be behind its home: reads on it are stale by its lag.
- **REPL-06** A copy MUST NOT write its file: kv's, sql's, search's, jobs' and blobs' writes MUST pass to the home and answer once the copy holds them; a transaction on a copy MUST be `unavailable`.
- **REPL-07** A copy MUST refuse an entry that does not follow, and MUST NOT apply one twice after a crash.
- **REPL-08** A file MUST have at most one home taking writes at an epoch: a home MUST refuse writes once a later epoch reaches it, and a judged home MUST write only while it holds its lease.
- **REPL-09** A synchronous home's success MUST mean a copy it names holds the write; a write no copy held in time MUST answer `committed_locally` and stand.
- **REPL-10** A live move MUST hand a file's home over with no commit lost.
- **REPL-11** A link beyond loopback MUST use TLS unless the node says `insecure`; a node whose token is wrong MUST take nothing.
- **REPL-12** A counter's add on a copy MUST count once at its home however often it is sent.
- **REPL-13** A node MUST copy no `records.db`, no `metrics.db` and no database of `local/`, which are each node's own; a node whose `files` name one MUST be refused at its open, naming the file.
- **REPL-14** A commit past what one entry of a file's log holds, 1 GiB of its pages, MUST be kept by the file and written to its log as a gap, which the log and every copy read back: a copy MUST take that commit with the snapshot it starts again from, and never an entry it reads as damage.

## 6. Wire and SDKs

- **WIRE-01** Every SDK MUST give the same answer as the Rust core for the same call, `open` among them and a failure of the same kind, whether the core runs in its process, as a private child, as a sidecar or remote.
- **WIRE-02** A request MUST be understood whole or refused, naming the field and the server's version; a frame past its agreed size MUST be refused unread.
- **WIRE-03** A client past its credit MUST be cut off; a server MUST NOT wait on a slow reader, and a connection's output MUST stay bounded.
- **WIRE-04** Every stream MUST end with one final frame.
- **WIRE-05** A write whose connection ended before its answer MUST surface as `outcome_unknown`; a read MAY be sent again.
- **WIRE-06** A transaction whose client stalls, cancels or leaves MUST be rolled back by the server, freeing the writer.
- **WIRE-07** A closing server MUST say `GOAWAY`, let running streams finish, and answer later requests `unavailable` unrun.
- **WIRE-08** Every codec and every SDK MUST read the protocol's vectors as the same messages.
- **WIRE-09** A private child MUST leave when its stdin ends; a sidecar MUST leave once idle with its `SERVE` and lock.
- **WIRE-10** A read whose client cancels its stream or leaves MUST stop on the server as a cancelled read does, its stream ending `cancelled`.
- **WIRE-11** An `open` or `connect` whose caller cancelled it, or whose timeout passed, MUST fail at once with that caller's own cancel, start no further server and keep no connection, so that a sidecar it started leaves once idle with no client, never sooner than the 15 seconds a client may wait for it; a store closed while it dials MUST fail its waiting calls `closed`.
- **WIRE-12** A server given `--max-connections` MUST serve no more remote connections at once than it says, answer the next one's `HELLO` with `GOAWAY` `limit` naming the bound, and count no connection of its local endpoint.
- **WIRE-13** A request or an answer past one frame's body, on a connection whose `WELCOME` agreed a max message, MUST travel in pieces that the other side joins into one message and handles as that message in one frame, so that a call that commits once commits once or not at all; every SDK and the command line MUST send and join them without their caller seeing it.
- **WIRE-14** A request past the agreed max message, alone or beside the others its connection joins at once, MUST fail `limit` naming `request bytes`, what it wanted and the bound, run nothing of it, and leave its connection usable; an SDK MUST refuse one past it before it sends it.
- **WIRE-15** A server MUST send no message in pieces to a client whose `HELLO` asked for no max message, and answer it as before, one past the body failing `limit` or `outcome_unknown`; a client MUST send none to a server whose `WELCOME` names none.
- **WIRE-16** An answer in pieces MUST leave the server a piece at a time while its connection owes its client little, in turn with the other answers in pieces, so that the frames of other streams go out between them.
- **WIRE-17** What an SDK records of a store's calls in a test, or keeps of a trace's with `traceCalls`, MUST name each call the program made, its handle and its statement's text, and MUST NOT hold a value, a key or a body; it MUST NOT count what the SDK asks for itself; a store opened without `traceCalls` keeps nothing.
- **WIRE-18** A test's store given an order MUST show the program only orders and answers a server could give, a call that waits for another never stopping the rest, and the same order for the same seed while the program itself does the same; with faults, a write that loses its answer MUST have been made.

## 7. Security

- **SEC-01** A read token MUST read only: a method the protocol calls `write` or `admin`, a write statement, an `ATTACH` or a `PRAGMA` MUST be `permission` and make no file. Its opens and its reads MUST open only what the store holds, as it is, MUST make no file, no name and no row, and MUST bind nothing a later open meets; a file the store does not hold MUST be `not_found`, a name it does not hold `invalid`.
- **SEC-02** A remote connection MUST present its token; a `SERVE` server MUST prove itself to a local challenge, and an endpoint taken after its server left MUST NOT.
- **SEC-03** An encrypted bucket's file MUST show no value, and encrypted once's no answer; a sealed value MUST open only at its own place under its own key, and a moved one MUST be `corrupt`.
- **SEC-04** A value MUST open only with the key that sealed it, one of the store's own or older keys, and a value sealed with a key the store does not hold MUST be `invalid` naming it and stay as it is; a write MUST seal with the store's own key, and `reseal` MUST move every value an older key sealed to it, keeping its version and expiry; the store MUST NOT make a key while values sealed with a lost one remain.
- **SEC-05** `status`, logs and errors MUST NOT print `SERVE`'s secret, a token or a config secret.
- **SEC-06** On Linux, macOS and Windows alike, a local user other than the one a local server runs as, short of root or an administrator, MUST NOT read its `SERVE` nor connect to its socket or named pipe, whatever the store's directory lets other users do.
- **SEC-07** On Linux, macOS and Windows alike, a store opened with `cli` MUST admit no local user other than the one its program runs as, short of root or an administrator, to its `SERVE` or its endpoint, as SEC-06 asks of a server.
- **SEC-08** `console` MUST refuse an address other machines reach without `--tokens`; with them every route MUST refuse a request without one of them; without them a request whose `Host` does not name this machine to itself MUST be refused; a page of another site MUST read nothing.
- **SEC-09** The keys of a bucket MUST NOT be in a file of the store, a log, an error or a debug print, nor an address signed with them in a log or an error; a connection that came with a token MUST NOT name a bucket.

## 8. Backup and recovery

- **BAK-01** A backup MUST hold one moment of the whole store, every engine's file at the same instant, while the store keeps working.
- **BAK-02** A restore MUST check every byte against the manifest and the zip, write only into an empty directory, and leave nothing when it fails; on Windows it MUST refuse a backup that holds a file whose name Windows reads as a device, as a database named `nul`, before it writes anything; a directory whose restore's process died before the restore ended MUST NOT open, as a store or as a guest.
- **BAK-03** The store's encryption key and the program's own files MUST be left out unless asked for, and a backup without the key MUST say so.
- **BAK-04** A backup that fails MUST leave no zip and no snapshot.
- **BAK-05** A database opened with `backup: false` MUST NOT be in a backup, its file nor any byte of its files, whether it is open or not and through every way a backup is taken, and a backup MUST name it among what it left out; no node MUST copy it.
- **BAK-06** A backup's verify MUST make every check its restore makes, the zip's directory, the manifest, each file's size, CRC-32 and SHA-256 and on Windows the names read as devices, fail `corrupt` naming the file that does not match, and write nothing.

## 9. The command line

- **CLI-01** A command that reads beside a running server MUST NOT write the store nor make one of a directory.
- **CLI-02** A misspelt command, flag or setting MUST be told the nearest one.
- **CLI-03** `stop` MUST return once `SERVE` is gone and the server's store is closed, so that its directory can be opened or removed at once, and MUST fail when no server runs.
- **CLI-04** A command whose reader closes stdout, as `| head` does, MUST end quietly with exit 0, and MUST NOT panic.
- **CLI-05** A command that writes MUST write through the server that holds the directory, a sidecar it starts, or the endpoint of a program that opened its store with `cli`, and MUST refuse a directory that a program holds inside its own process without it, or that holds no store, making nothing in it. `sql --write` MAY open a store that no program holds itself, and `migrate`, `search drop`, `node promote` and `node demote`, which open it themselves, MUST refuse a directory that a program or a server holds.
- **CLI-06** `metrics ingest -f` MUST write a stream's lines while the stream is still open, a batch at most a second after its first line, and MUST skip a line it cannot read, or one the store refuses, saying its number, ending 1 once the stream ends.
- **CLI-07** Tab completion MUST make no store and write nothing, and MUST offer nothing rather than fail.
- **CLI-08** `lock hold` MUST run its command only once it holds the key, MUST stop the command once the lease is lost, and MUST let the key go and end with the command's exit once it ends.
- **CLI-09** `events export` MUST write every event of its range once, oldest first, each as `events list --json` prints it, holding a page at a time; `events list` given a `--limit` past what a page holds MUST be refused, naming the bound.
- **CLI-10** `events count` MUST answer the rows an SDK's `aggregate` of the same range, `by`, `every` and `stats` answers, and `events sessions` the sessions an SDK's `sessions` of the same `by`, `gap`, `max` and first sessions cuts, a session's events as `events list --json` prints each; `metrics aggregate` without `--op` MUST answer a counter's `increase` and refuse any other kind, naming the ops, and `metrics read` MUST say on stderr, and never on stdout, that a counter's samples are totals since a start.
- **CLI-11** `metrics scrape` MUST answer `GET /metrics` on the address it was given with what `metrics export` writes at that moment, read beside whoever holds the directory, a program that holds its store in its own process among them; it MUST answer any other path or method with no series, and MUST write nothing to the store.
- **CLI-12** `alerts` and `status` MUST say which alerts fire, whose last check failed, and which no program checks, one whose check is due for more than five minutes; one that no program checks MUST NOT count as firing in `status`.
- **CLI-13** `console` MUST read beside whoever holds the directory, MUST answer no method but GET and HEAD, and MUST write nothing to the store nor make a file; it MUST show no value of a bucket or of a job, and a part it cut or could not read MUST say so.
- **CLI-14** The console's `GET /events` MUST answer the lines `events list --json` prints for the same stream and flags, and MUST refuse a parameter it does not know, naming the nearest.
- **CLI-15** A client of `console` or `metrics scrape` that sends or reads slowly MUST NOT hold up another, and MUST be let go once its request takes 5 seconds, or its answer 30.
- **CLI-16** `types` MUST apply the migrations as a database's open applies them, drafts among them, and refuse what an open refuses, in a database in memory: it MUST open no store and write nothing but the file `--out` names. A comment that is a note MUST follow its column through every later migration.
- **CLI-17** `types` MUST print a type for each table and view of the application's, with a field for every column `select *` answers, one that takes null saying so, in TypeScript, Python, Go and Rust, the same text for the same migrations.
- **CLI-18** `types --check` MUST compile every statement it reads whole in the source against the migrated schemas, and MUST compare the type its rows read into by name, by null and by what a column of plain text cannot be read into, exiting 1 with a line for each finding; what it cannot read for sure it MUST count, and MUST NOT report.
- **CLI-19** `migrate` MUST say how long each file it applied took. `migrate --take-back` MUST say the migrations it undoes and that what was written since is lost before it changes anything, and MUST change nothing without `--yes` or a person's yes at a terminal.
- **CLI-20** `rehearse` MUST write nothing to the store or the backup it is given, and remove the copy it makes; it MUST count, for each statement, the rows that lose a value that is not null, say what an open would refuse in the same words, and exit 1 when the migrations fail, hold the writer past `--max`, or lose a value with `--no-loss`.
- **CLI-21** `agents` MUST change no byte of `AGENTS.md` outside its two markers, which it adds after the file's end when there are none, and MUST refuse a file whose markers do not pair. Run again with the same packages installed it MUST change nothing, and `--check` MUST write nothing and exit 1 when the lines are not what a run would write. No other command, and no install or open of a store, MAY write that file.

### MCP

The server `tinystore mcp` runs, and a program's own through the `mcp` feature.

- **MCP-01** A tool that writes or removes MUST be offered only when the server's allow list names it or says `all`, and a call of one it does not name MUST be refused as the tool's error, running nothing.
- **MCP-02** Every tool MUST carry its mark: one that reads `readOnlyHint` true; one that writes `readOnlyHint` false and `destructiveHint` false; one that removes or replaces `destructiveHint` true.
- **MCP-03** An allow list that names no tool that writes MUST be refused, with the nearest name of one, before the server answers anything.
- **MCP-04** TinyStore's tools on a store MUST write nothing to it, a name it does not hold included, and a call MUST see what was committed before it.
- **MCP-05** A message that follows a call, a `ping` or another call, MUST be answered while that call runs, without waiting for it.
- **MCP-06** A call its host cancels with `notifications/cancelled` MUST get no answer, and its handler's token MUST be cancelled; a cancel of a call that is not running MUST be ignored.
- **MCP-07** Every read a cancelled call makes through a store MUST stop with `Cancelled`, an awaited call's too, wherever the read's future is awaited.
- **MCP-08** A server awaited on the program's runtime MUST answer a message that follows a call while that call awaits, a blocking tool's call among them, and a call its host cancels MUST have its future dropped and get no answer.
- **MCP-09** A program's own MCP server, blocking or awaited, with `mcp` and `async` and no engine, MUST link no store and no SQLite.
- **MCP-10** `kv_list` and `jobs_list` MUST answer the bare list when nothing follows it, and `{ entries | jobs, next }` when more follow, `next` passed as `after` reading on; a page cut short MUST NOT pass for the whole list.
- **MCP-11** A server MUST answer a request that names `2026-07-28` in its `_meta` by that version, with no `initialize` before it, and one that names none by the versions agreed in `initialize`, whatever either was sent before; an answer MUST hold no field of the other's.
- **MCP-12** A request whose `_meta` names a version the server does not speak MUST be refused with `-32022`, the versions it may name instead and the one it named, and one whose `_meta` lacks its version or its client's capabilities with `-32602`, running nothing.
- **MCP-13** `initialize` MUST answer the version its client asks for when it is `2025-11-25`, `2025-06-18`, `2025-03-26` or `2024-11-05`, and `2025-11-25` otherwise, never a version the server does not speak.

## 10. What TinyStore does not promise

- **NOT-01** No write is atomic across two files, unless the program joined them (DUR-06).
- **NOT-02** Channels deliver at most once, in memory: a message published while no one listens, or before a restart, is gone.
- **NOT-03** Locks and semaphores live in the memory of the process that holds the store; they do not coordinate two stores.
- **NOT-04** A copy's reads are stale by its lag (REPL-05).
- **NOT-05** A `node promote` made while the old home still writes — during a network split — may lose the commits the old home took after the promotion; the new home counts them as lost and the old one is fenced once it hears of it.
- **NOT-06** `committed_locally` means no copy held the write: a failover may lose it.
- **NOT-07** Counters with `flush_every` may lose up to their interval at a crash.
- **NOT-08** An ingest's metrics sample behind its series' sealed frontier is refused, not stored, unless it is bit for bit the sample packed at its time (MET-16); a gauge's samples behind it change only through `replace` (MET-19), and a counter's never.
- **NOT-09** A log line that finds its buffer full is dropped and counted, never waited for.
- **NOT-10** A search with `recall` may miss some of the exact best; without it a vector search is exact.
- **NOT-11** Nothing before `v0.1.0` is compatible: formats, schemas and the protocol change without migration.
- **NOT-12** Records' events of one time that v0.1.0 packed keep the order v0.1.0 read them in, which is not always the order they were appended: a stream's late events apart from its others, and the streams by the blocks their events lie in (REC-04).
- **NOT-13** A semaphore's background hold is promised no place: it waits while urgent holds keep coming and take the room, its `wait` at most (LOCK-09).
- **NOT-14** A semaphore's breaker lives in the memory of the process that holds the store: a restart of that process puts every key up with no failure counted (LOCK-12).
