-- A database's files: what blobs.db's 0007_buckets.sql adds (#102), on the
-- same names, so that a database's files keep their bytes in a bucket too.
--
-- place: the bucket the set's bytes lie in, its endpoint, name and prefix, and
-- never its keys; null for this disk;
-- keep: how long an object stays once no file names it, milliseconds
alter table _tinystore_blobs_sets add column place text;
alter table _tinystore_blobs_sets add column keep integer;

-- key: the object that holds the content's bytes, null for this disk;
-- set_id: the set whose bucket has it;
-- hashed: whether sha256 is of its bytes, which a browser's upload shows no one
alter table _tinystore_blobs_contents add column key text;
alter table _tinystore_blobs_contents add column set_id integer;
alter table _tinystore_blobs_contents add column hashed integer not null default 1;

-- staged: the object a hold's links write, a copy of which lands in it
alter table _tinystore_blobs_holds add column staged text;

-- an object no row names, from before its first byte until it is gone:
-- due: unix milliseconds by the store's clock when it is deleted;
-- tries: the deletes of it that failed;
-- taken: the worker began to delete it, so that no commit may name it;
-- upload: the upload in parts it is part way through
create table _tinystore_blobs_leaving (
    key    text    primary key,
    set_id integer not null,
    due    integer not null,
    tries  integer not null default 0,
    taken  integer not null default 0,
    upload text
) strict, without rowid;

create index _tinystore_blobs_leaving_by_due on _tinystore_blobs_leaving (set_id, due);
