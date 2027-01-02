-- What a transaction that can be taken back changed. `tables` names, as JSON,
-- how the rows of its steps lie; `steps` holds them in the order they
-- happened, a version byte first.
create table _tinystore_undos (
    id integer primary key,
    name text not null unique,
    kept_for integer not null,
    expires_at integer not null,
    undone integer not null default 0,
    tables text not null default ''
) strict;

create index _tinystore_undos_by_expiry on _tinystore_undos (expires_at);

create table _tinystore_undo_steps (
    undo integer not null,
    part integer not null,
    steps blob not null,
    primary key (undo, part)
) strict;
