-- What a file is made from, for a getOrCreate given an input: the digest of
-- that input beside the file, null for a file put by hand, one made without an
-- input and every file of an earlier release. A failure it keeps till later is
-- a row of the table below. And a getOrCreate's claim of its path is no row
-- any more: one process holds the store, so who runs is kept in its memory.
alter table _tinystore_blobs_files add column input blob;

-- a function that failed, for the calls of its path with its input until then:
-- input: the digest, empty for a call that gave none;
-- kind: the error's kind, and message its text;
-- until: unix milliseconds by the store's clock. Any write or delete of the
-- path forgets it.
create table _tinystore_blobs_failures (
    set_id  integer not null,
    path    text    not null,
    input   blob    not null,
    kind    text    not null,
    message text    not null,
    until   integer not null,
    primary key (set_id, path, input)
) strict, without rowid;

drop table _tinystore_blobs_filling;
