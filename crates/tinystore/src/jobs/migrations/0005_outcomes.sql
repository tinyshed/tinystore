-- stands: what is known of a job's last run: 1 it ended without an answer, so
-- that nobody knows whether its work was done; 2 a check was asked or nobody
-- could be, and the job waits to be settled; 3 it ended to wait for the
-- answer waits names; null is known, as on every row a release before wrote,
-- so no row is rewritten. asked: how often a check could not say. well and
-- well_took: when the last run that ended well began, unix milliseconds, and
-- its milliseconds. A release before this one refuses the file at its open,
-- since it would run a job again whose work may have been done.
alter table _tinystore_jobs add column stands integer;
alter table _tinystore_jobs add column waits text;
alter table _tinystore_jobs add column asked integer;
alter table _tinystore_jobs add column well integer;
alter table _tinystore_jobs add column well_took integer;

-- the unknown and the blocked jobs of a queue, which a count finds without
-- walking the scheduled ones
create index _tinystore_jobs_aside on _tinystore_jobs (queue, stands) where stands >= 2;

-- holds: until when a done job's id is taken, when that is earlier than until,
-- when it goes: one kept to be read holds no id. Null is until, as a release
-- before wrote it. result: the JSON its last run answered, in a row of the
-- spilled values when it is long
alter table _tinystore_jobs_done add column holds integer;
alter table _tinystore_jobs_done add column result blob;
alter table _tinystore_jobs_done add column result_spill integer;

-- an answer a job waits for, or was given before it waited: until: when its
-- first wait is over, unix milliseconds, null for a wait without an end or an
-- answer no wait asked for yet; answer: its JSON, null until it comes. A job
-- that leaves the queue takes its answers along, as it does its steps.
create table _tinystore_jobs_answers (
    job    integer not null,
    name   text    not null,
    until  integer,
    answer blob,
    at     integer not null,
    primary key (job, name)
) strict, without rowid;

create trigger _tinystore_jobs_answers_go after delete on _tinystore_jobs begin
    delete from _tinystore_jobs_answers where job = old.id;
end;

-- the runs of a queue or a schedule that keeps them, a row written as a claim
-- takes the job, so that a run whose process died is here too: ended: null
-- while it runs; outcome: how it ended; until: when the row goes
create table _tinystore_jobs_runs (
    id      integer primary key,
    queue   integer not null,
    job     integer not null,
    key     text,
    at      integer not null,
    attempt integer not null,
    started integer not null,
    ended   integer,
    outcome text    not null,
    error   text,
    result  blob,
    until   integer not null
) strict;

create index _tinystore_jobs_runs_by_queue on _tinystore_jobs_runs (queue, id);
create index _tinystore_jobs_runs_by_key on _tinystore_jobs_runs (queue, key, id) where key is not null;
create index _tinystore_jobs_runs_by_time on _tinystore_jobs_runs (until);
-- the runs under way, which their settlements close
create index _tinystore_jobs_runs_open on _tinystore_jobs_runs (job) where ended is null;
