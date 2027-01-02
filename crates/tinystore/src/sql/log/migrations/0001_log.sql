-- Logs kept in a database's file: entries appended under a key, each numbered
-- within it. A table's changes are one such log, of the empty key, whose
-- entries the table's own triggers write.

-- name: an append log's, or of_table: the table whose changes it lists, with
-- key_columns, the columns of its key as JSON; neither for a log dropped,
-- whose rows upkeep takes out;
-- keep: how long it keeps an entry, in milliseconds, null for always
create table _tinystore_logs (
    id          integer primary key,
    name        text unique,
    of_table    text unique,
    key_columns text,
    keep        integer
) strict;

-- gone: entries up to this number were compacted or dropped, whether or not
-- their rows are taken out yet, so that a number is never given twice;
-- due: the time of its oldest entry, or 0 while rows up to gone are left;
-- null for a key without an entry, and for a table's changes
create table _tinystore_log_keys (
    id   integer primary key,
    log  integer not null,
    key  text    not null,
    gone integer not null default 0,
    due  integer,
    unique (log, key)
) strict;

create index _tinystore_log_keys_due on _tinystore_log_keys (log, due) where due is not null;

-- what compacting made of the entries up to gone: JSON as text, bytes as a
-- blob; apart from its key, whose row is written more often
create table _tinystore_log_states (
    key   integer primary key,
    value any not null
) strict;

-- value: an appended one, JSON as text and bytes as a blob; or, where op says
-- what happened to a table's row, 1 inserted, 2 updated, 3 deleted, its key;
-- at: unix milliseconds by the store's clock, 0 where a trigger wrote the row
create table _tinystore_log_entries (
    key   integer not null,
    seq   integer not null,
    at    integer not null,
    op    integer,
    value any,
    primary key (key, seq)
) strict, without rowid;

-- how far a table's changes had come at a time by the store's clock, which a
-- trigger cannot read: what its keep drops by
create table _tinystore_log_marks (
    key integer not null,
    at  integer not null,
    seq integer not null,
    primary key (key, at)
) strict, without rowid;
