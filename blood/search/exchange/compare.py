"""Compares the tables of two search.db files, row by row.

The order of the keys in a JSON object may differ, nothing else.
"""
import json
import sqlite3
import sys

# When it was opened, and counters that only tell a cache to read again.
SKIPPED = {"opened_at", "lists_version", "gone_version", "words_version"}


def rows(path, table):
    db = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    columns = [row[1] for row in db.execute(f"pragma table_info({table})") if row[1] not in SKIPPED]
    order = ", ".join(columns)
    read = db.execute(f"select {order} from {table} order by {order}").fetchall()
    parsed = [i for i, name in enumerate(columns) if name in ("settings", "value")]
    return columns, [tuple(json.loads(x) if i in parsed else x for i, x in enumerate(row)) for row in read]


def main(first, second):
    db = sqlite3.connect(f"file:{first}?mode=ro", uri=True)
    tables = [row[0] for row in db.execute("select name from sqlite_master where type = 'table' and name like '\\_tinystore%' escape '\\'")]
    differ = 0
    for table in tables:
        columns, a = rows(first, table)
        _, b = rows(second, table)
        same = a == b
        differ += not same
        print(f"{table}: {len(a)} and {len(b)} rows, {'the same' if same else 'DIFFERENT'}")
        if not same:
            for x, y in [(x, y) for x, y in zip(a, b) if x != y][:2]:
                print("  ", dict(zip(columns, x)))
                print("  ", dict(zip(columns, y)))
    return differ


sys.exit(main(*sys.argv[1:]))
