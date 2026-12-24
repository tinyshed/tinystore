"""Compares the tables of two metrics.db files, row by row."""
import sqlite3
import sys


ZSTD = bytes.fromhex("28b52ffd")


def has_frame(row):
    """The two use other builds of zstd, whose frames may differ in length."""
    return any(isinstance(value, bytes) and ZSTD in value for value in row)


def size(rows):
    return sum(len(value) for row in rows for value in row if isinstance(value, bytes))


def main(first, second):
    a = sqlite3.connect(f"file:{first}?mode=ro", uri=True)
    b = sqlite3.connect(f"file:{second}?mode=ro", uri=True)
    differ = 0
    for (table,) in a.execute("select name from sqlite_master where type = 'table' and name not like 'sqlite_%'").fetchall():
        columns = [row[1] for row in a.execute(f"pragma table_info({table})") if row[1] != "applied_at"]
        read = f"select {', '.join(columns)} from {table} order by {', '.join(columns)}"
        ours, theirs = a.execute(read).fetchall(), b.execute(read).fetchall()
        same = ours == theirs
        differ += not same
        print(f"{table}: {len(ours)} and {len(theirs)} rows, {'the same' if same else 'DIFFERENT'}")
        if not same:
            unlike = [(x, y) for x, y in zip(ours, theirs) if x != y]
            framed = sum(has_frame(x) or has_frame(y) for x, y in unlike)
            print(f"   {len(unlike)} rows are unlike, {framed} of them with a zstd frame in one or both")
            print(f"   {size(ours)} and {size(theirs)} bytes in all")
            without = [(x, y) for x, y in unlike if not has_frame(x) and not has_frame(y)]
            for x, y in unlike[:1] + without[:2]:
                for column, p, q in zip(columns, x, y):
                    if p != q:
                        show = lambda v: f"{len(v)} bytes {v[:80].hex()}" if isinstance(v, bytes) else v
                        print(f"   {column}: {show(p)} | {show(q)}")
    return differ


sys.exit(main(*sys.argv[1:]))
