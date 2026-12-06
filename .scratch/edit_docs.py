def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        if s.count(old) != 1:
            raise SystemExit(f"{p}: expected one of {old[:50]!r}: {s.count(old)}")
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='\n').write(s)
edit('docs/wire.md', [
("""| `in_use`             | a name is taken                                                                                                                     | no                          |""",
 """| `in_use`             | a name is taken, or a lock's key stayed held past a hold's wait                                                                     | later                       |"""),
("""| `outcome_unknown`    | a commit whose result is unknown                                                                                                    | after reading what it wrote |""",
 """| `outcome_unknown`    | a commit whose result is unknown                                                                                                    | after reading what it wrote |
| `lost`               | a lease ran out or was revoked at its maxHold: another holder may have run beside it                                                | no                          |"""),
])
edit('protocol/README.md', [
("""byte is the engine, `00` the server, `01` kv, `02` jobs, `03` sql, `04`
blobs, `05` records, `06` metrics, `07` config and `08` backup, and its
second the method.""", """byte is the engine, `00` the server, `01` kv, `02` jobs, `03` sql, `04`
blobs, `05` records, `06` metrics, `07` config, `08` backup and `09` locks,
and its second the method."""),
])
print('ok')
