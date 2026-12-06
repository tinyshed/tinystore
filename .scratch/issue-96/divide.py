"""Divides a store's metrics.db by table: rows and the bytes of each table's blobs."""
import os
import sqlite3
import sys

path = os.path.join(sys.argv[1], 'metrics.db')
db = sqlite3.connect(path)
samples = int(sys.argv[2])
print(f'metrics.db {os.path.getsize(path)} bytes, {os.path.getsize(path) / samples:.3f} B/sample')
for (table,) in db.execute("select name from sqlite_master where type = 'table' order by name").fetchall():
    columns = [row[1] for row in db.execute(f'pragma table_info("{table}")')]
    lengths = ' + '.join(f'coalesce(length("{column}"), 0)' for column in columns)
    rows, size = db.execute(f'select count(*), coalesce(sum({lengths}), 0) from "{table}"').fetchone()
    if rows:
        print(f'  {table:16} {rows:>8} rows {size:>10} bytes {size / samples:.3f} B/sample')
