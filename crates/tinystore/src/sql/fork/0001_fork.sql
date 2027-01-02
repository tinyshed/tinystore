-- What a database that is a fork says of itself: the database it is a copy
-- of, the first of them where that one was a fork, when it was made and when
-- it goes, both in unix milliseconds, and whether the jobs copied with it run.
create table _tinystore_fork (
    one       integer primary key check (one = 1),
    of        text not null,
    made      integer not null,
    expires   integer,
    runs_jobs integer not null
) strict;
