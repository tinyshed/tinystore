-- A database's files: what blobs.db's 0006_holds.sql adds (#102), on the same
-- names, so that a place held in a database's file commits with its rows.
--
-- id: drawn at random, so that a slot whose hold ended never reaches a later
-- hold of its path;
-- size: the bytes it promises, counted by its set and its folder until it ends;
-- ttl: the file's own term from its commit, null for its handle's;
-- until: unix milliseconds by the store's clock when the hold runs out;
-- content: its bytes once they landed, a name of theirs its own until then
create table _tinystore_blobs_holds (
    set_id  integer not null,
    path    text    not null,
    id      integer not null,
    size    integer not null,
    type    text    not null,
    meta    text,
    ttl     integer,
    until   integer not null,
    content integer,
    primary key (set_id, path)
) strict, without rowid;

create index _tinystore_blobs_holds_by_end on _tinystore_blobs_holds (set_id, until, path);

-- reserved: the sizes of the set's holds together, one that ran out among
-- them until a write that needs its place or maintenance ends it;
-- by_folder: whether the table below keeps the set's folders, which the first
-- write under a bound of theirs asks for
alter table _tinystore_blobs_sets add column reserved integer not null default 0;
alter table _tinystore_blobs_sets add column by_folder integer not null default 0;

-- what each folder directly in a set holds, its files and its holds, kept by
-- the triggers below once by_folder says so; a folder of no bytes has no row
create table _tinystore_blobs_folders (
    set_id integer not null,
    folder text    not null,
    size   integer not null,
    primary key (set_id, folder)
) strict, without rowid;

create trigger _tinystore_blobs_holds_added after insert on _tinystore_blobs_holds begin
    update _tinystore_blobs_sets set reserved = reserved + new.size where id = new.set_id;
end;

create trigger _tinystore_blobs_holds_removed after delete on _tinystore_blobs_holds begin
    update _tinystore_blobs_sets set reserved = reserved - old.size where id = old.set_id;
end;

create trigger _tinystore_blobs_folder_file_added after insert on _tinystore_blobs_files
    when instr(new.path, '/') > 0 and new.size > 0
        and (select by_folder from _tinystore_blobs_sets where id = new.set_id) begin
    insert into _tinystore_blobs_folders (set_id, folder, size)
        values (new.set_id, substr(new.path, 1, instr(new.path, '/') - 1), new.size)
        on conflict (set_id, folder) do update set size = size + excluded.size;
end;

create trigger _tinystore_blobs_folder_file_removed after delete on _tinystore_blobs_files
    when instr(old.path, '/') > 0 and old.size > 0
        and (select by_folder from _tinystore_blobs_sets where id = old.set_id) begin
    update _tinystore_blobs_folders set size = size - old.size
        where set_id = old.set_id and folder = substr(old.path, 1, instr(old.path, '/') - 1);
    delete from _tinystore_blobs_folders
        where set_id = old.set_id and folder = substr(old.path, 1, instr(old.path, '/') - 1) and size = 0;
end;

create trigger _tinystore_blobs_folder_file_resized after update of size on _tinystore_blobs_files
    when instr(new.path, '/') > 0 and new.size <> old.size
        and (select by_folder from _tinystore_blobs_sets where id = new.set_id) begin
    insert into _tinystore_blobs_folders (set_id, folder, size)
        values (new.set_id, substr(new.path, 1, instr(new.path, '/') - 1), new.size - old.size)
        on conflict (set_id, folder) do update set size = size + excluded.size;
    delete from _tinystore_blobs_folders
        where set_id = new.set_id and folder = substr(new.path, 1, instr(new.path, '/') - 1) and size = 0;
end;

create trigger _tinystore_blobs_folder_hold_added after insert on _tinystore_blobs_holds
    when instr(new.path, '/') > 0 and new.size > 0
        and (select by_folder from _tinystore_blobs_sets where id = new.set_id) begin
    insert into _tinystore_blobs_folders (set_id, folder, size)
        values (new.set_id, substr(new.path, 1, instr(new.path, '/') - 1), new.size)
        on conflict (set_id, folder) do update set size = size + excluded.size;
end;

create trigger _tinystore_blobs_folder_hold_removed after delete on _tinystore_blobs_holds
    when instr(old.path, '/') > 0 and old.size > 0
        and (select by_folder from _tinystore_blobs_sets where id = old.set_id) begin
    update _tinystore_blobs_folders set size = size - old.size
        where set_id = old.set_id and folder = substr(old.path, 1, instr(old.path, '/') - 1);
    delete from _tinystore_blobs_folders
        where set_id = old.set_id and folder = substr(old.path, 1, instr(old.path, '/') - 1) and size = 0;
end;
