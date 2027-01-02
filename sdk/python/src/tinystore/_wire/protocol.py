"""Every message and method of the protocol.

Written by crates/protocol from protocol/*.wire; `just protocol` writes it again.
"""

# ruff: noqa: PERF401, RUF100
from __future__ import annotations

from typing import TYPE_CHECKING, Any

from .codec import Message, bin_, bool_, float_, int_, key, kv_value, list_, names, sql_value, str_, uint

if TYPE_CHECKING:
    from collections.abc import Mapping

    from .msgpack import Reader, Writer

methods: dict[str, int] = {
    "backup.write": 0x0801,
    "blobs.open": 0x0401,
    "blobs.put": 0x0402,
    "blobs.upload": 0x0403,
    "blobs.get": 0x0404,
    "blobs.head": 0x0405,
    "blobs.delete": 0x0406,
    "blobs.copy": 0x0407,
    "blobs.rename": 0x0408,
    "blobs.expire": 0x0409,
    "blobs.list": 0x040A,
    "blobs.usage": 0x040B,
    "blobs.clear": 0x040C,
    "blobs.read": 0x040D,
    "blobs.directory": 0x040E,
    "blobs.scan": 0x040F,
    "blobs.changes": 0x0410,
    "blobs.forget": 0x0411,
    "blobs.getOrCreate": 0x0412,
    "blobs.setMaxSize": 0x0413,
    "blobs.trim": 0x0414,
    # reserve, commit and cancel join a transaction of the database that keeps the files
    "blobs.reserve": 0x0415,
    "blobs.slot": 0x0416,
    "blobs.commit": 0x0417,
    "blobs.cancel": 0x0418,
    # of a set in a bucket: a file's address; one a browser puts a slot's bytes to; whether they are there, landing them
    "blobs.link": 0x0419,
    "blobs.slotLink": 0x041A,
    "blobs.check": 0x041B,
    # Answers once the store has the message, not once anyone handled it; in a
    # database's transaction, it is handed over once the transaction commits.
    "channels.publish": 0x0A01,
    # Answers once the subscription is registered, then sends batches within the
    # client's credit until it cancels: a client that grants none falls behind.
    "channels.subscribe": 0x0A02,
    # Counts the subscriptions of every connection and of the program that holds
    # the store: the branch's own and the recursive ones of it and above it.
    "channels.subscribers": 0x0A03,
    "config.open": 0x0701,
    # The config's value now, then each time it changes, until the client
    # cancels: one stream a config a process, whose value every handle and
    # watcher of it there takes.
    "config.follow": 0x0702,
    "config.update": 0x0703,
    "config.reset": 0x0704,
    # A config read once from its layers and kept nowhere: its handle is 0 and its
    # version 0, and a live setting is refused. The one call of a connection to no
    # store, which a pipe opened on no directory is.
    "config.load": 0x0705,
    "jobs.queue.open": 0x0201,
    "jobs.schedule.open": 0x0202,
    "jobs.add": 0x0203,
    "jobs.set": 0x0204,
    "jobs.update": 0x0205,
    "jobs.cancel": 0x0206,
    "jobs.get": 0x0207,
    "jobs.list": 0x0208,
    "jobs.work": 0x0209,
    "jobs.step": 0x020A,
    "jobs.keep": 0x020B,
    "jobs.watch": 0x020C,
    "jobs.tx": 0x020D,
    "jobs.counts": 0x020E,
    # Adds the job under the call's id, or brings the one there to the call:
    # what differs written, its time, attempts and steps kept.
    "jobs.upsert": 0x020F,
    # A schedule's one run as soon as a worker is free, its later times as they
    # were: a schedule's handle alone.
    "jobs.runNow": 0x0210,
    # Gathers what arrives under one id into one job: see jobs.Gather.
    "jobs.gather": 0x0211,
    # An alert's handle takes jobs.work, jobs.cancel and jobs.runNow as a
    # schedule's does.
    "jobs.alert.open": 0x0212,
    "jobs.alert.get": 0x0213,
    # A run that waits for an answer, and the answer given to its job: changed is
    # whether this answer is the one the job gets. A job that is gone is not_found.
    "jobs.await": 0x0220,
    "jobs.answer": 0x0221,
    # Settles a job in the state unknown: changed is whether it was.
    "jobs.settle": 0x0222,
    "jobs.runs": 0x0223,
    "kv.bucket.open": 0x0101,
    "kv.get": 0x0102,
    "kv.has": 0x0103,
    "kv.set": 0x0104,
    "kv.create": 0x0105,
    "kv.take": 0x0106,
    "kv.delete": 0x0107,
    "kv.expire": 0x0108,
    "kv.clear": 0x0109,
    "kv.list": 0x010A,
    "kv.reseal": 0x010B,
    "kv.count": 0x010C,
    "kv.counters.open": 0x0110,
    "kv.counters.add": 0x0111,
    "kv.counters.get": 0x0112,
    "kv.counters.delete": 0x0113,
    "kv.counters.clear": 0x0114,
    "kv.rateLimit.open": 0x0120,
    "kv.quota.open": 0x0121,
    # An allow with a wait is answered once its turn came, or at once when it
    # cannot come in time or 512 of the connection's wait already, so that they
    # never take every stream it may have; a CANCEL leaves the line.
    "kv.allow": 0x0122,
    "kv.peek": 0x0123,
    "kv.reset": 0x0124,
    "kv.refund": 0x0125,
    # Lets no request of a rate limit's key through until expiresAt, or for ttl
    # from now; on disk as it answers. A shorter pause changes nothing.
    "kv.pause": 0x0126,
    # Counts n uses in every window of a quota's key, past their limits too, and
    # answers how the key stands after it.
    "kv.charge": 0x0127,
    "kv.once.open": 0x0130,
    "kv.once.run": 0x0131,
    "kv.once.get": 0x0132,
    "kv.once.delete": 0x0133,
    # Inside a transaction of the database that keeps the answers, as get and
    # delete are too: the answer kept, or not found, and the run is the client's
    # until the transaction ends.
    "kv.once.claim": 0x0135,
    "kv.once.keep": 0x0136,
    "kv.tx": 0x0140,
    # Answers once the key is held, or held past the wait, `in_use`; a CANCEL
    # takes the ask out of its line.
    "locks.hold": 0x0901,
    # A lease that ran out or was revoked is `lost`.
    "locks.renew": 0x0902,
    "locks.release": 0x0903,
    # Up, with nobody waiting or holding, for a key nothing was ever asked of.
    "locks.state": 0x0904,
    "metrics.read": 0x0601,
    "metrics.latest": 0x0602,
    "metrics.aggregate": 0x0603,
    "metrics.explain": 0x0604,
    "metrics.names": 0x0605,
    "metrics.labelNames": 0x0606,
    "metrics.labelValues": 0x0607,
    "metrics.description": 0x0608,
    "metrics.damaged": 0x0609,
    "metrics.ingest": 0x060A,
    "metrics.describe": 0x060B,
    "metrics.delete": 0x060C,
    "metrics.flush": 0x060D,
    "metrics.instruments": 0x060E,
    "metrics.ingestPrometheus": 0x060F,
    # Answers its RESPONSE at once; the store's memory for the whole text is
    # taken before a piece is kept, and the last piece is answered once the text
    # is written, every series or none. A cancel or a lost connection leaves
    # nothing written and lets go of what came.
    "metrics.uploadPrometheus": 0x0610,
    # A gauge's range replaced in one write: a read sees it as it was or as it
    # is, never half; the same samples sent again write nothing.
    "metrics.replace": 0x0611,
    # An ingest's message in pieces, as uploadPrometheus takes a text: written
    # once the last piece came, every series or none.
    "metrics.upload": 0x0612,
    "metrics.compare": 0x0613,
    "metrics.compareGroups": 0x0614,
    "records.open": 0x0501,
    "records.append": 0x0502,
    "records.list": 0x0503,
    "records.count": 0x0504,
    "records.top": 0x0505,
    "records.aggregate": 0x0506,
    "records.streams": 0x0507,
    "records.fieldNames": 0x0508,
    "records.poll": 0x0509,
    "records.tail": 0x050A,
    "records.lines": 0x050B,
    "records.damaged": 0x050C,
    "records.drop": 0x050D,
    "records.fields": 0x050E,
    "records.largest": 0x050F,
    "records.delete": 0x0510,
    "records.sessions": 0x0511,
    "search.open": 0x0B01,
    "search.set": 0x0B02,
    "search.setMany": 0x0B03,
    # Answers whether the index held the document.
    "search.delete": 0x0B04,
    "search.get": 0x0B05,
    "search.search": 0x0B06,
    "search.status": 0x0B07,
    # Drops an index and every document it holds, in the background.
    "search.dropIndex": 0x0B08,
    "search.list": 0x0B09,
    # Fails only where every index failed, with the first failure.
    "search.searchMany": 0x0B0A,
    # Stops the server as its closing does: the streams running finish, every
    # connection is told GOAWAY, and a sidecar gives back SERVE and its directory.
    "server.stop": 0x0001,
    "server.clock": 0x0002,
    "sql.open": 0x0301,
    "sql.query": 0x0302,
    "sql.exec": 0x0303,
    "sql.batch": 0x0304,
    "sql.tx": 0x0305,
    "sql.columns": 0x0306,
    "sql.describe": 0x0307,
    "sql.mirror": 0x0308,
    "sql.begin": 0x0309,
    "sql.add": 0x030A,
    "sql.commit": 0x030B,
    "sql.drop": 0x030C,
    "sql.reader": 0x030D,
    "sql.live.read": 0x0320,
    "sql.live.current": 0x0321,
    # One change after another, as commits make them, until the client cancels or
    # the store closes. The next is computed only once the client gave back the
    # credit the last one took: a client gives a change's last part back when its
    # program asks for the next, so that a slow one is sent fewer and larger.
    "sql.live.changes": 0x0322,
    # Inside a transaction alone, as a call of sql.TxCall: a conflict when the
    # answer is another, and the transaction stays as it was.
    "sql.live.expect": 0x0323,
    "sql.log.open": 0x0330,
    "sql.log.append": 0x0331,
    "sql.log.list": 0x0332,
    # The entries after a number and then each as its commit makes it, until the
    # client cancels or the store closes. The next page is read only once the
    # client gave back the credit the last one took.
    "sql.log.tail": 0x0333,
    "sql.log.compact": 0x0334,
    "sql.log.drop": 0x0335,
    "sql.table.follow": 0x0336,
    "sql.table.changes": 0x0337,
    "sql.table.tail": 0x0338,
    "sql.table.unfollow": 0x0339,
    "sql.log.delete": 0x033A,
    # Inside a transaction alone, as a call of sql.TxCall.
    "sql.undoable": 0x0340,
    "sql.undo": 0x0341,
    # Inside a transaction opened with preview alone, as a call of sql.TxCall:
    # every row changed so far, in as many answers as they take.
    "sql.preview": 0x0342,
    "sql.track": 0x0343,
    # What a replace would change, nothing written: its difference in parts, each
    # within the client's credit. Inside a transaction, a call of sql.TxCall too.
    "sql.mirror.diff": 0x0350,
    # Inside a transaction alone, as a call of sql.TxCall.
    "sql.mirror.part": 0x0351,
    "sql.fork": 0x0360,
    # Removes a fork at once: every handle of it is closed from then on.
    "sql.fork.drop": 0x0361,
}


def _write_backup_write(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("include")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("include_encryption_key")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_backup_write(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["include"] = items0
            case 2:
                read["include_encryption_key"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# What a backup takes beside every engine's files: the files of the
# program's it includes, by their paths inside the store's directory, and
# whether it includes the store's encryption key.
BackupWrite = Message(
    "backup.Write",
    {
        "include": (1, list_(str_)),
        "include_encryption_key": (2, bool_),
    },
    _write_backup_write,
    _read_backup_write,
)


def _write_backup_piece(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("bytes")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    w.close_map(head, n)


def _read_backup_piece(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["bytes"] = r.bin()
            case _:
                r.skip()
    r.leave()
    return read


# A piece of the zip, in order.
BackupPiece = Message(
    "backup.Piece",
    {
        "bytes": (1, bin_),
    },
    _write_backup_piece,
    _read_backup_piece,
)


def _write_backup_written(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("files")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("bytes")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("key_left_out")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    if (x := v.get("excluded")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_backup_written(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["files"] = r.uint()
            case 2:
                read["bytes"] = r.uint()
            case 3:
                read["key_left_out"] = r.bool()
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["excluded"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What the backup holds, once its zip has gone whole.
BackupWritten = Message(
    "backup.Written",
    {
        "files": (1, uint),
        "bytes": (2, uint),
        # the store seals values with a key the backup does not hold
        "key_left_out": (3, bool_),
        # the databases opened with backup false, which it holds nothing of
        "excluded": (4, list_(str_)),
    },
    _write_backup_written,
    _read_backup_written,
)


def _write_blobs_builds(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("concurrency")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("max_waiting")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_builds(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["concurrency"] = r.uint()
            case 2:
                read["max_waiting"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The bound of a set's builds: a getOrCreate past it waits for its turn, and
# one past maxWaiting fails limit at once. One that waits for another's run of
# its path is no build.
BlobsBuilds = Message(
    "blobs.Builds",
    {
        # one at least
        "concurrency": (1, uint),
        # any number when absent
        "max_waiting": (2, uint),
    },
    _write_blobs_builds,
    _read_blobs_builds,
)


def _write_blobs_s3(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("endpoint")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("bucket")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("region")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("access_key")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("secret_key")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("adopt")) is not None:
        w.uint(8)
        w.bool(x)
        n += 1
    if (x := v.get("addressing")) is not None:
        w.uint(9)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_s3(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["endpoint"] = r.str()
            case 2:
                read["bucket"] = r.str()
            case 3:
                read["region"] = r.str()
            case 4:
                read["prefix"] = r.str()
            case 5:
                read["access_key"] = r.str()
            case 6:
                read["secret_key"] = r.str()
            case 7:
                read["keep"] = r.uint()
            case 8:
                read["adopt"] = r.bool()
            case 9:
                read["addressing"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A bucket of S3, or of a service that speaks as it does. The set keeps the
# endpoint, the bucket and the prefix; its keys stay in the server's memory.
BlobsS3 = Message(
    "blobs.S3",
    {
        # https:// and a host
        "endpoint": (1, str_),
        "bucket": (2, str_),
        # us-east-1 when empty
        "region": (3, str_),
        # what every object's key starts with
        "prefix": (4, str_),
        "access_key": (5, str_),
        "secret_key": (6, str_),
        # how long an object stays once no file names it; 7 days when absent
        "keep": (7, uint),
        # takes the prefix over from the store that wrote it first
        "adopt": (8, bool_),
        # path, https://host/bucket/key, or virtual, https://bucket.host/key; path when absent
        "addressing": (9, str_),
    },
    _write_blobs_s3,
    _read_blobs_s3,
)


def _write_blobs_at(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_at(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Where a call stands: the files, a folder's segments, a path within it.
BlobsAt = Message(
    "blobs.At",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
    },
    _write_blobs_at,
    _read_blobs_at,
)


def _write_blobs_info(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("path")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("size")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("etag")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("content_type")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("last_modified")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    if (x := v.get("expires")) is not None:
        w.uint(6)
        w.int(x)
        n += 1
    if (x := v.get("meta")) is not None:
        w.uint(7)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    w.close_map(head, n)


def _read_blobs_info(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["path"] = r.str()
            case 2:
                read["size"] = r.uint()
            case 3:
                read["etag"] = r.str()
            case 4:
                read["content_type"] = r.str()
            case 5:
                read["last_modified"] = r.int()
            case 6:
                read["expires"] = r.int()
            case 7:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["meta"] = named0
            case _:
                r.skip()
    r.leave()
    return read


# What a file carries: what serving it needs.
BlobsInfo = Message(
    "blobs.Info",
    {
        # within the folder the call stood in
        "path": (1, str_),
        "size": (2, uint),
        # the SHA-256 of its bytes in hex, quoted
        "etag": (3, str_),
        "content_type": (4, str_),
        "last_modified": (5, int_),
        "expires": (6, int_),
        "meta": (7, names(str_)),
    },
    _write_blobs_info,
    _read_blobs_info,
)


def _write_blobs_write(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("content_type")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("meta")) is not None:
        w.uint(5)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("if_match")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    if (x := v.get("size")) is not None:
        w.uint(8)
        w.uint(x)
        n += 1
    if (x := v.get("create")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("bytes")) is not None:
        w.uint(10)
        w.bin(x)
        n += 1
    if (x := v.get("fill")) is not None:
        w.uint(11)
        w.uint(x)
        n += 1
    if (x := v.get("slot")) is not None:
        w.uint(12)
        w.uint(x)
        n += 1
    if (x := v.get("uncached")) is not None:
        w.uint(13)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_write(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["content_type"] = r.str()
            case 5:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["meta"] = named0
            case 6:
                read["ttl"] = r.uint()
            case 7:
                read["if_match"] = r.str()
            case 8:
                read["size"] = r.uint()
            case 9:
                read["create"] = r.bool()
            case 10:
                read["bytes"] = r.bin()
            case 11:
                read["fill"] = r.uint()
            case 12:
                read["slot"] = r.uint()
            case 13:
                read["uncached"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A write of a whole file: a put, or with create a write only where no file
# is. Its bytes are in the message, or, for an upload, the DATA that follow.
BlobsWrite = Message(
    "blobs.Write",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
        "content_type": (4, str_),
        "meta": (5, names(str_)),
        # the file's own term, from its write
        "ttl": (6, uint),
        # the ETag of the one file it may replace
        "if_match": (7, str_),
        # the body's length: one longer or shorter is refused
        "size": (8, uint),
        # writes only where no file is
        "create": (9, bool_),
        # a put's whole body; nothing for an upload
        "bytes": (10, bin_),
        # a getOrCreate's stream on this connection: the write lands its run, only while that run's claim holds the path
        # and only where no file is, and info is none when it did not
        "fill": (11, uint),
        # the id of the path's reservation, which the bytes land in rather than the path: beside size alone, never
        # contentType, meta, ttl, ifMatch, create or fill
        "slot": (12, uint),
        # beside fill, a put's alone: the bytes go to the getOrCreates that waited for the run, as it ends, and are
        # written nowhere; info is what they carry
        "uncached": (13, bool_),
    },
    _write_blobs_write,
    _read_blobs_write,
)


def _write_blobs_written(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("info")) is not None:
        w.uint(1)
        BlobsInfo.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_blobs_written(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["info"] = BlobsInfo.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# What a write wrote: none when a create found a file there.
BlobsWritten = Message(
    "blobs.Written",
    {
        "info": (1, BlobsInfo),
    },
    _write_blobs_written,
    _read_blobs_written,
)


def _write_blobs_piece(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("bytes")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    if (x := v.get("size")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("last_modified")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_piece(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["bytes"] = r.bin()
            case 2:
                read["size"] = r.uint()
            case 3:
                read["last_modified"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# A piece of a file's bytes: an upload's DATA from the client, a read's from
# the server. A piece of a growing directory's file brings the file's size
# and time as it was read, so that the reader sees it moved.
BlobsPiece = Message(
    "blobs.Piece",
    {
        "bytes": (1, bin_),
        "size": (2, uint),
        "last_modified": (3, int_),
    },
    _write_blobs_piece,
    _read_blobs_piece,
)


def _write_blobs_got(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("info")) is not None:
        w.uint(1)
        BlobsInfo.write(w, x)
        n += 1
    if (x := v.get("bytes")) is not None:
        w.uint(2)
        w.bin(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_got(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["info"] = BlobsInfo.read(r)
            case 2:
                read["bytes"] = r.bin()
            case _:
                r.skip()
    r.leave()
    return read


# A get's answer: what the file carries, none when there is no file, and all
# its bytes when they fit one message; a larger file's are left to blobs.read,
# so that a read of a range sends no byte before it.
BlobsGot = Message(
    "blobs.Got",
    {
        "info": (1, BlobsInfo),
        # the whole file, or nothing when it is larger
        "bytes": (2, bin_),
    },
    _write_blobs_got,
    _read_blobs_got,
)


def _write_blobs_read(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("if_match")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("offset")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("length")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_read(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["if_match"] = r.str()
            case 5:
                read["offset"] = r.uint()
            case 6:
                read["length"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A read of a file's bytes, as S3's GET with a range and If-Match: the whole
# file, checked, its last piece sent once its bytes matched their SHA-256 and a
# changed byte ending the stream corrupt instead; or a range, not checked.
BlobsRead = Message(
    "blobs.Read",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
        # the ETag a get gave: another file there, or none, is a conflict
        "if_match": (4, str_),
        # from the first byte when absent
        "offset": (5, uint),
        # to the last byte when absent
        "length": (6, uint),
    },
    _write_blobs_read,
    _read_blobs_read,
)


def _write_blobs_head(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("info")) is not None:
        w.uint(1)
        BlobsInfo.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_blobs_head(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["info"] = BlobsInfo.read(r)
            case _:
                r.skip()
    r.leave()
    return read


BlobsHead = Message(
    "blobs.Head",
    {
        "info": (1, BlobsInfo),
    },
    _write_blobs_head,
    _read_blobs_head,
)


def _write_blobs_delete(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("if_match")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_delete(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["if_match"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


BlobsDelete = Message(
    "blobs.Delete",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
        "if_match": (4, str_),
    },
    _write_blobs_delete,
    _read_blobs_delete,
)


def _write_blobs_move(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("to")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("if_match")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_move(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["from"] = r.str()
            case 4:
                read["to"] = r.str()
            case 5:
                read["if_match"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A copy or a rename: from a path to another of the same folder. A file at
# to is a conflict, unless ifMatch names the version to replace.
BlobsMove = Message(
    "blobs.Move",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "from": (3, str_),
        "to": (4, str_),
        "if_match": (5, str_),
    },
    _write_blobs_move,
    _read_blobs_move,
)


def _write_blobs_expire(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_expire(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["after"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


BlobsExpire = Message(
    "blobs.Expire",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
        "after": (4, uint),
    },
    _write_blobs_expire,
    _read_blobs_expire,
)


def _write_blobs_found(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_found(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


BlobsFound = Message(
    "blobs.Found",
    {
        "found": (1, bool_),
    },
    _write_blobs_found,
    _read_blobs_found,
)


def _write_blobs_list(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_list(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["prefix"] = r.str()
            case 4:
                read["after"] = r.str()
            case 5:
                read["limit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A page of a folder's files, in the byte order of their paths.
BlobsList = Message(
    "blobs.List",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        # text within the folder
        "prefix": (3, str_),
        # a page's next
        "after": (4, str_),
        # 1000 at most, and when absent
        "limit": (5, uint),
    },
    _write_blobs_list,
    _read_blobs_list,
)


def _write_blobs_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("files")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            BlobsInfo.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [BlobsInfo.read(r) for _ in range(r.array())]
                r.leave()
                read["files"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


BlobsPage = Message(
    "blobs.Page",
    {
        "files": (1, list_(BlobsInfo)),
        "next": (2, str_),
    },
    _write_blobs_page,
    _read_blobs_page,
)


def _write_blobs_folder(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_blobs_folder(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case _:
                r.skip()
    r.leave()
    return read


BlobsFolder = Message(
    "blobs.Folder",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
    },
    _write_blobs_folder,
    _read_blobs_folder,
)


def _write_blobs_usage(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("count")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("size")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("max_size")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("evictions")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("reserved")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_usage(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["count"] = r.uint()
            case 2:
                read["size"] = r.uint()
            case 3:
                read["max_size"] = r.uint()
            case 4:
                read["evictions"] = r.uint()
            case 5:
                read["reserved"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


BlobsUsage = Message(
    "blobs.Usage",
    {
        "count": (1, uint),
        "size": (2, uint),
        # the set's ceiling, none when it keeps none
        "max_size": (3, uint),
        # the files the ceiling removed since the store opened
        "evictions": (4, uint),
        # the bytes held for files to come, which count toward the ceilings beside size
        "reserved": (5, uint),
    },
    _write_blobs_usage,
    _read_blobs_usage,
)


def _write_blobs_reserve(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("size")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("hold")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("content_type")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("meta")) is not None:
        w.uint(7)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(8)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_reserve(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["size"] = r.uint()
            case 5:
                read["hold"] = r.uint()
            case 6:
                read["content_type"] = r.str()
            case 7:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["meta"] = named0
            case 8:
                read["ttl"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Holds the place of a file before its bytes come: its size counts toward the
# set's ceiling and the folder's bound from the answer on, until a commit, a
# cancel or a clear ends it or its hold runs out.
BlobsReserve = Message(
    "blobs.Reserve",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        # one that holds a live reservation is a conflict
        "path": (3, str_),
        # what its body is exactly
        "size": (4, uint),
        # how long the place is held
        "hold": (5, uint),
        "content_type": (6, str_),
        "meta": (7, names(str_)),
        # the file's own term, from its commit
        "ttl": (8, uint),
    },
    _write_blobs_reserve,
    _read_blobs_reserve,
)


def _write_blobs_slot(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("path")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("size")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("content_type")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("meta")) is not None:
        w.uint(5)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("expires")) is not None:
        w.uint(6)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_slot(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["path"] = r.str()
            case 2:
                read["id"] = r.uint()
            case 3:
                read["size"] = r.uint()
            case 4:
                read["content_type"] = r.str()
            case 5:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["meta"] = named0
            case 6:
                read["expires"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# A place held: what its commit publishes once its bytes landed, by a
# blobs.put or a blobs.upload whose slot names its id.
BlobsSlot = Message(
    "blobs.Slot",
    {
        # within the folder the call stood in
        "path": (1, str_),
        "id": (2, uint),
        "size": (3, uint),
        "content_type": (4, str_),
        "meta": (5, names(str_)),
        # when its hold runs out
        "expires": (6, int_),
    },
    _write_blobs_slot,
    _read_blobs_slot,
)


def _write_blobs_slot_found(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("slot")) is not None:
        w.uint(1)
        BlobsSlot.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_blobs_slot_found(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["slot"] = BlobsSlot.read(r)
            case _:
                r.skip()
    r.leave()
    return read


BlobsSlotFound = Message(
    "blobs.SlotFound",
    {
        "slot": (1, BlobsSlot),
    },
    _write_blobs_slot_found,
    _read_blobs_slot_found,
)


def _write_blobs_slot_at(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_slot_at(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["id"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


BlobsSlotAt = Message(
    "blobs.SlotAt",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
        "id": (4, uint),
    },
    _write_blobs_slot_at,
    _read_blobs_slot_at,
)


def _write_blobs_link(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("download")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_link(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["ttl"] = r.uint()
            case 5:
                read["download"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# An address that reads a file from its set's bucket, whoever has it.
BlobsLink = Message(
    "blobs.Link",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
        # 7 days at most
        "ttl": (4, uint),
        # what a browser saves the file as, rather than show it
        "download": (5, str_),
    },
    _write_blobs_link,
    _read_blobs_link,
)


def _write_blobs_linked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("url")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_linked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["url"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


BlobsLinked = Message(
    "blobs.Linked",
    {
        # none when no file is there; a slot's always is
        "url": (1, str_),
    },
    _write_blobs_linked,
    _read_blobs_linked,
)


def _write_blobs_set_max_size(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("max_size")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("when_full")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("if_current")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_set_max_size(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["max_size"] = r.uint()
            case 3:
                read["when_full"] = r.str()
            case 4:
                read["if_current"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A change of a set's ceiling, which every handle follows from its commit:
# a lower one evicts at once, and one the set keeps already writes nothing.
BlobsSetMaxSize = Message(
    "blobs.SetMaxSize",
    {
        "handle": (1, uint),
        # none removes the ceiling
        "max_size": (2, uint),
        # evict or refuse; what the set does now when absent
        "when_full": (3, str_),
        # changes it only while the set keeps this ceiling: another is a conflict
        "if_current": (4, uint),
    },
    _write_blobs_set_max_size,
    _read_blobs_set_max_size,
)


def _write_blobs_trim(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("to")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_trim(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["to"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Removes files in the eviction's order until the set holds at most to
# bytes, a batch of 10,000 a commit; a refusing set is invalid.
BlobsTrim = Message(
    "blobs.Trim",
    {
        "handle": (1, uint),
        "to": (2, uint),
    },
    _write_blobs_trim,
    _read_blobs_trim,
)


def _write_blobs_trimmed(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("evictions")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("freed")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_trimmed(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["evictions"] = r.uint()
            case 2:
                read["freed"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


BlobsTrimmed = Message(
    "blobs.Trimmed",
    {
        "evictions": (1, uint),
        # the files' sizes, as usage counts them
        "freed": (2, uint),
    },
    _write_blobs_trimmed,
    _read_blobs_trimmed,
)


def _write_blobs_directory(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("every")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("ignore")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("growing")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_directory(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["path"] = r.str()
            case 3:
                read["every"] = r.uint()
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["ignore"] = items0
            case 5:
                read["growing"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a directory by name: a folder of the server's machine, which the
# store lists and reads and never writes. Its handle takes get, head, list,
# usage and read as a set of files' does, each answered from the list the
# last scan wrote but a get's and a read's bytes, which come from the disk;
# every call that writes a file is invalid. A connection that came with a
# token names no path: it opens the directory the server was given under the
# name, and one the server was not given is invalid.
BlobsDirectory = Message(
    "blobs.Directory",
    {
        # [a-z0-9][a-z0-9_-]{0,63}, never a set of files' name too
        "name": (1, str_),
        # the folder on the server's machine; the server's own when absent
        "path": (2, str_),
        # a scan on the store's background work, a period apart
        "every": (3, uint),
        # names a scan passes over, * for any run of a name's characters
        "ignore": (4, list_(str_)),
        # a read holds to no version and goes up to the size now
        "growing": (5, bool_),
    },
    _write_blobs_directory,
    _read_blobs_directory,
)


def _write_blobs_scanned(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("added")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("changed")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("removed")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("skipped")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("size")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_scanned(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["added"] = r.uint()
            case 2:
                read["changed"] = r.uint()
            case 3:
                read["removed"] = r.uint()
            case 4:
                read["skipped"] = r.uint()
            case 5:
                read["count"] = r.uint()
            case 6:
                read["size"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What a scan found, and what the list holds once it ended.
BlobsScanned = Message(
    "blobs.Scanned",
    {
        "added": (1, uint),
        "changed": (2, uint),
        "removed": (3, uint),
        # what it met and could not list: a link, a folder it cannot read, another disk
        "skipped": (4, uint),
        "count": (5, uint),
        "size": (6, uint),
    },
    _write_blobs_scanned,
    _read_blobs_scanned,
)


def _write_blobs_since(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_since(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["after"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# The changes of a directory past a cursor, from the first file it listed
# when absent.
BlobsSince = Message(
    "blobs.Since",
    {
        "handle": (1, uint),
        # a page's next
        "after": (2, str_),
    },
    _write_blobs_since,
    _read_blobs_since,
)


def _write_blobs_change(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("path")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("change")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("info")) is not None:
        w.uint(3)
        BlobsInfo.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_blobs_change(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["path"] = r.str()
            case 2:
                read["change"] = r.str()
            case 3:
                read["info"] = BlobsInfo.read(r)
            case _:
                r.skip()
    r.leave()
    return read


BlobsChange = Message(
    "blobs.Change",
    {
        # the whole path in the directory
        "path": (1, str_),
        # added, changed or removed
        "change": (2, str_),
        # none once removed
        "info": (3, BlobsInfo),
    },
    _write_blobs_change,
    _read_blobs_change,
)


def _write_blobs_changes(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("items")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            BlobsChange.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_changes(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [BlobsChange.read(r) for _ in range(r.array())]
                r.leave()
                read["items"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A page of changes in the order the scans wrote them, 1000 at most; next is
# always there, with no items the cursor to ask from after the next scan.
BlobsChanges = Message(
    "blobs.Changes",
    {
        "items": (1, list_(BlobsChange)),
        "next": (2, str_),
    },
    _write_blobs_changes,
    _read_blobs_changes,
)


def _write_blobs_claim(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("folder")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("timeout")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("input")) is not None:
        w.uint(5)
        w.bin(x)
        n += 1
    if (x := v.get("serve_stale")) is not None:
        w.uint(6)
        w.bool(x)
        n += 1
    if (x := v.get("backoff")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_claim(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["folder"] = items0
            case 3:
                read["path"] = r.str()
            case 4:
                read["timeout"] = r.uint()
            case 5:
                read["input"] = r.bin()
            case 6:
                read["serve_stale"] = r.bool()
            case 7:
                read["backoff"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A getOrCreate of a path: the file there, or the run of the function that
# makes it, handed to the client while no other run holds the path's claim.
BlobsClaim = Message(
    "blobs.Claim",
    {
        "handle": (1, uint),
        "folder": (2, list_(str_)),
        "path": (3, str_),
        # how long the run holds the path; 10 minutes when absent
        "timeout": (4, uint),
        # the JSON the file is made from: a file made from another, or from nothing the server knows, is made again
        "input": (5, bin_),
        # answers a file made from another input at once, stale; never without input
        "serve_stale": (6, bool_),
        # how long the run's failure answers the getOrCreates of its input, which build nothing until then
        "backoff": (7, uint),
    },
    _write_blobs_claim,
    _read_blobs_claim,
)


def _write_channels_publish(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_channels_publish(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case 3:
                read["value"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A message published on a channel's branch, as docs/channels/README.md has
# it: every subscription listening there now receives it.
ChannelsPublish = Message(
    "channels.Publish",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (1, str_),
        # the branch's owners, 1 KiB together at most
        "under": (2, list_(str_)),
        # the message, 1 MiB at most
        "value": (3, str_),
    },
    _write_channels_publish,
    _read_channels_publish,
)


def _write_channels_subscribe(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("recursive")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_channels_subscribe(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case 3:
                read["recursive"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A subscription of a branch, or of it and every branch below it.
ChannelsSubscribe = Message(
    "channels.Subscribe",
    {
        "name": (1, str_),
        "under": (2, list_(str_)),
        "recursive": (3, bool_),
    },
    _write_channels_subscribe,
    _read_channels_subscribe,
)


def _write_channels_branch(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_channels_branch(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A channel's branch, for a count of who listens there.
ChannelsBranch = Message(
    "channels.Branch",
    {
        "name": (1, str_),
        "under": (2, list_(str_)),
    },
    _write_channels_branch,
    _read_channels_branch,
)


def _write_channels_count(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("subscribers")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_channels_count(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["subscribers"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# How many subscriptions a message published on a branch now would reach.
ChannelsCount = Message(
    "channels.Count",
    {
        "subscribers": (1, uint),
    },
    _write_channels_count,
    _read_channels_count,
)


def _write_channels_message(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("under")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_channels_message(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case 2:
                read["value"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


ChannelsMessage = Message(
    "channels.Message",
    {
        # the branch it was published under
        "under": (1, list_(str_)),
        "value": (2, str_),
    },
    _write_channels_message,
    _read_channels_message,
)


def _write_config_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("declaration")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("layers")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("strict")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("kept")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_config_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["declaration"] = r.str()
            case 3:
                read["layers"] = r.str()
            case 4:
                read["strict"] = r.bool()
            case 5:
                read["kept"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A config a program opens: its declaration and its layers as data, as
# docs/config/README.md has them, with what the program read itself, a file's
# text and its variables, since those belong to it and not to the server.
ConfigOpen = Message(
    "config.Open",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (1, str_),
        # each setting's kind, rules, default and marks
        "declaration": (2, str_),
        # objects, files and the environment, in the order written
        "layers": (3, str_),
        # a kept change that no longer fits refuses the open
        "strict": (4, bool_),
        # as kv.db keeps it, for a command: the last declaration a program opened it with,
        "kept": (5, bool_),
    },
    _write_config_open,
    _read_config_open,
)


def _write_config_origin(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("kind")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("place")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("variable")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("dotenv")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("file")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(7)
        w.int(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(8)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_config_origin(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["kind"] = r.str()
            case 2:
                read["place"] = r.uint()
            case 3:
                read["path"] = r.str()
            case 4:
                read["variable"] = r.str()
            case 5:
                read["dotenv"] = r.str()
            case 6:
                read["file"] = r.str()
            case 7:
                read["version"] = r.int()
            case 8:
                read["at"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# Where a value came from: its kind, and only the fields that kind names.
ConfigOrigin = Message(
    "config.Origin",
    {
        # declaration, layer, file, env or change
        "kind": (1, str_),
        # a layer's place in the list, the declaration 1
        "place": (2, uint),
        # a file's path
        "path": (3, str_),
        # an env's variable
        "variable": (4, str_),
        # the .env file that set the variable
        "dotenv": (5, str_),
        # the file a NAME_FILE variable named
        "file": (6, str_),
        # a change's version
        "version": (7, int_),
        # when a change was made
        "at": (8, int_),
    },
    _write_config_origin,
    _read_config_origin,
)


def _write_config_update(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("changes")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_config_update(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["version"] = r.int()
            case 3:
                read["changes"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A change of live settings, made on the version the program's value had.
ConfigUpdate = Message(
    "config.Update",
    {
        "handle": (1, uint),
        # a change made since is a conflict
        "version": (2, int_),
        # the settings it changes, in the declaration's shape
        "changes": (3, str_),
    },
    _write_config_update,
    _read_config_update,
)


def _write_config_reset(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("path")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_config_reset(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["path"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Drops the changes kept of a setting or of a group, or of every setting.
ConfigReset = Message(
    "config.Reset",
    {
        "handle": (1, uint),
        # empty for every change
        "path": (2, str_),
    },
    _write_config_reset,
    _read_config_reset,
)


def _write_hello(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("protocol")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("client")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("token")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("max_body")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("stream_credit")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("challenge")) is not None:
        w.uint(6)
        w.bin(x)
        n += 1
    if (x := v.get("max_message")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_hello(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["protocol"] = r.uint()
            case 2:
                read["client"] = r.str()
            case 3:
                read["token"] = r.str()
            case 4:
                read["max_body"] = r.uint()
            case 5:
                read["stream_credit"] = r.uint()
            case 6:
                read["challenge"] = r.bin()
            case 7:
                read["max_message"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What a client says first.
Hello = Message(
    "Hello",
    {
        # the newest the client speaks
        "protocol": (1, uint),
        # a name and version, for logs
        "client": (2, str_),
        # required on TCP
        "token": (3, str_),
        # the largest body the client takes; the server's when absent
        "max_body": (4, uint),
        # the DATA the server may send a stream before the client grants more; 2 MiB when absent
        "stream_credit": (5, uint),
        # 16 random bytes, when the client found the server through SERVE
        "challenge": (6, bin_),
        # the largest message the client sends and takes in several frames; it joins none when absent
        "max_message": (7, uint),
    },
    _write_hello,
    _read_hello,
)


def _write_welcome(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("protocol")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("server")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("instance")) is not None:
        w.uint(3)
        w.bin(x)
        n += 1
    if (x := v.get("capability")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("max_body")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("in_flight")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("connection_credit")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("stream_credit")) is not None:
        w.uint(8)
        w.uint(x)
        n += 1
    if (x := v.get("engines")) is not None:
        w.uint(9)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("now")) is not None:
        w.uint(10)
        w.int(x)
        n += 1
    if (x := v.get("proof")) is not None:
        w.uint(11)
        w.bin(x)
        n += 1
    if (x := v.get("durability")) is not None:
        w.uint(12)
        w.str(x)
        n += 1
    if (x := v.get("max_message")) is not None:
        w.uint(13)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_welcome(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["protocol"] = r.uint()
            case 2:
                read["server"] = r.str()
            case 3:
                read["instance"] = r.bin()
            case 4:
                read["capability"] = r.str()
            case 5:
                read["max_body"] = r.uint()
            case 6:
                read["in_flight"] = r.uint()
            case 7:
                read["connection_credit"] = r.uint()
            case 8:
                read["stream_credit"] = r.uint()
            case 9:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["engines"] = items0
            case 10:
                read["now"] = r.int()
            case 11:
                read["proof"] = r.bin()
            case 12:
                read["durability"] = r.str()
            case 13:
                read["max_message"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What a server answers HELLO with: what the connection agrees.
Welcome = Message(
    "Welcome",
    {
        # the one this connection speaks
        "protocol": (1, uint),
        # its version
        "server": (2, str_),
        # 16 random bytes a start
        "instance": (3, bin_),
        # admin, data or read
        "capability": (4, str_),
        # the largest body either side sends
        "max_body": (5, uint),
        # the streams a client may have open at once
        "in_flight": (6, uint),
        # the REQUEST and DATA bytes a client may send before credit comes back
        "connection_credit": (7, uint),
        # the DATA bytes a client may send a stream before credit comes back
        "stream_credit": (8, uint),
        # what this server serves
        "engines": (9, list_(str_)),
        # the store's clock
        "now": (10, int_),
        # the HMAC-SHA256 of HELLO's challenge, keyed with SERVE's secret
        "proof": (11, bin_),
        # full or os, when the store was opened with one: how far its files' commits go
        "durability": (12, str_),
        # the largest message either side sends in several frames, when HELLO gave one; absent, a message is one frame
        "max_message": (13, uint),
    },
    _write_welcome,
    _read_welcome,
)


def _write_store_options(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("durability")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("encryption_key_file")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("node")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("serve")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("files")) is not None:
        w.uint(6)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("token")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    if (x := v.get("synchronous")) is not None:
        w.uint(8)
        w.bool(x)
        n += 1
    if (x := v.get("catalog")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("advertise")) is not None:
        w.uint(10)
        w.str(x)
        n += 1
    if (x := v.get("synchronous_with")) is not None:
        w.uint(11)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("insecure")) is not None:
        w.uint(12)
        w.bool(x)
        n += 1
    if (x := v.get("self_metrics")) is not None:
        w.uint(13)
        w.bool(x)
        n += 1
    if (x := v.get("without_system")) is not None:
        w.uint(14)
        w.bool(x)
        n += 1
    if (x := v.get("max_series")) is not None:
        w.uint(15)
        w.uint(x)
        n += 1
    if (x := v.get("older_encryption_keys")) is not None:
        w.uint(16)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("clock")) is not None:
        w.uint(17)
        w.int(x)
        n += 1
    if (x := v.get("cli")) is not None:
        w.uint(18)
        w.bool(x)
        n += 1
    if (x := v.get("memory")) is not None:
        w.uint(19)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_store_options(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["durability"] = r.str()
            case 2:
                read["encryption_key_file"] = r.str()
            case 3:
                read["node"] = r.bool()
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["from"] = items0
            case 5:
                read["serve"] = r.str()
            case 6:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["files"] = items0
            case 7:
                read["token"] = r.str()
            case 8:
                read["synchronous"] = r.bool()
            case 9:
                read["catalog"] = r.bool()
            case 10:
                read["advertise"] = r.str()
            case 11:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["synchronous_with"] = items0
            case 12:
                read["insecure"] = r.bool()
            case 13:
                read["self_metrics"] = r.bool()
            case 14:
                read["without_system"] = r.bool()
            case 15:
                read["max_series"] = r.uint()
            case 16:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["older_encryption_keys"] = items0
            case 17:
                read["clock"] = r.int()
            case 18:
                read["cli"] = r.bool()
            case 19:
                read["memory"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# How a host opens the store in its own process: the pipe's open takes it,
# and a server reads the same from its command line.
StoreOptions = Message(
    "store.Options",
    {
        # full or os: how far a commit of the store's files goes before it returns; each engine's own when absent
        "durability": (1, str_),
        # the file of the store's encryption key, which the store only reads; encryption.key of its directory, made when
        # needed, when absent
        "encryption_key_file": (2, str_),
        # makes the store a node, which keeps a log of each file it writes; from or serve make it one too
        "node": (3, bool_),
        # where the node takes the files it copies, host:port, tried in order
        "from": (4, list_(str_)),
        # where other nodes take files from this one, host:port
        "serve": (5, str_),
        # the files it copies, as kv.db or sql/app.db; every file but its own records and metrics when empty
        "files": (6, list_(str_)),
        # what it says to the node it takes from, and asks of the nodes that take from it
        "token": (7, str_),
        # a write of a file it writes answers once a node copying it holds the commit
        "synchronous": (8, bool_),
        # it is the home of the catalog, which names each file's home
        "catalog": (9, bool_),
        # where other nodes reach it, host:port; the address serve listens on when absent
        "advertise": (10, str_),
        # the nodes, by address or id, a synchronous commit waits for one of; any when empty
        "synchronous_with": (11, list_(str_)),
        # plain TCP on links beyond this machine, which anyone on the way reads
        "insecure": (12, bool_),
        # measures the store into its own metrics.db, under names that start with tinystore_
        "self_metrics": (13, bool_),
        # with selfMetrics, leaves out the machine it runs on: its process's memory and processor, the system's
        "without_system": (14, bool_),
        # the metrics series the store holds at most; 100,000 when absent
        "max_series": (15, uint),
        # the files of the store's older keys, which open the values they sealed and seal none
        "older_encryption_keys": (16, list_(str_)),
        # a test's clock, starting at this time, which server.clock moves; the system's clock when absent
        "clock": (17, int_),
        # lets the command line write to the store while the program runs, through an endpoint of the user's alone that
        # server/SERVE names
        "cli": (18, bool_),
        # the bytes the engines' work holds at once; 256 MiB when absent
        "memory": (19, uint),
    },
    _write_store_options,
    _read_store_options,
)


def _write_go_away(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("code")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("message")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_go_away(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["code"] = r.str()
            case 2:
                read["message"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# The last frame of a connection.
GoAway = Message(
    "GoAway",
    {
        "code": (1, str_),
        "message": (2, str_),
    },
    _write_go_away,
    _read_go_away,
)


def _write_failure(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("code")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("message")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("what")) is not None:
        w.uint(3)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    w.close_map(head, n)


def _read_failure(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["code"] = r.str()
            case 2:
                read["message"] = r.str()
            case 3:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["what"] = named0
            case _:
                r.skip()
    r.leave()
    return read


# A stream's last frame when it failed, with ERROR set: its kind's code, what
# failed, and the item it names. A message refused is one too.
Failure = Message(
    "Failure",
    {
        "code": (1, str_),
        "message": (2, str_),
        "what": (3, names(str_)),
    },
    _write_failure,
    _read_failure,
)


def _write_handle(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_handle(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What a call that opens something answers: its handle, which later calls name.
Handle = Message(
    "Handle",
    {
        "handle": (1, uint),
    },
    _write_handle,
    _read_handle,
)


def _write_empty(w: Writer, v: Mapping[str, Any]) -> None:
    w.map(0)


def _read_empty(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        r.field(seen)
        r.skip()
    r.leave()
    return read


# A message with nothing to say.
Empty = Message(
    "Empty",
    {},
    _write_empty,
    _read_empty,
)


def _write_jobs_concurrency(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("total")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("group")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_concurrency(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["total"] = r.uint()
            case 2:
                read["group"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# How many jobs of a queue run at once: in all, across every worker of the
# store, and in each group.
JobsConcurrency = Message(
    "jobs.Concurrency",
    {
        "total": (1, uint),
        "group": (2, uint),
    },
    _write_jobs_concurrency,
    _read_jobs_concurrency,
)


def _write_jobs_calendar(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("calendar")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_calendar(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["calendar"] = r.str()
            case 2:
                read["time_zone"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A span of a local calendar in a time zone: a done job holds its id until
# the day, week or month it was done in ends.
JobsCalendar = Message(
    "jobs.Calendar",
    {
        # day, week or month
        "calendar": (1, str_),
        # an IANA name, UTC among them
        "time_zone": (2, str_),
    },
    _write_jobs_calendar,
    _read_jobs_calendar,
)


def _write_jobs_backoff(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("initial")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("max")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_backoff(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["initial"] = r.uint()
            case 2:
                read["max"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The wait before a retry: initial, doubling each time up to max.
JobsBackoff = Message(
    "jobs.Backoff",
    {
        "initial": (1, uint),
        "max": (2, uint),
    },
    _write_jobs_backoff,
    _read_jobs_backoff,
)


def _write_jobs_rate(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("count")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("per")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_rate(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["count"] = r.uint()
            case 2:
                read["per"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Jobs started in any span of per.
JobsRate = Message(
    "jobs.Rate",
    {
        "count": (1, uint),
        "per": (2, uint),
    },
    _write_jobs_rate,
    _read_jobs_rate,
)


def _write_jobs_quiet(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("from")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("to")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_quiet(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["from"] = r.str()
            case 2:
                read["to"] = r.str()
            case 3:
                read["time_zone"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Hours in which a job does not run: from and to, HH:MM on the wall clock of
# timeZone; a from after to wraps midnight. A time the store gives a job
# inside them is their end.
JobsQuiet = Message(
    "jobs.Quiet",
    {
        "from": (1, str_),
        "to": (2, str_),
        # an IANA name, UTC among them
        "time_zone": (3, str_),
    },
    _write_jobs_quiet,
    _read_jobs_quiet,
)


def _write_jobs_queue_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("attempts")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("backoff")) is not None:
        w.uint(3)
        JobsBackoff.write(w, x)
        n += 1
    if (x := v.get("timeout")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("concurrency")) is not None:
        w.uint(5)
        JobsConcurrency.write(w, x)
        n += 1
    if (x := v.get("rate")) is not None:
        w.uint(6)
        JobsRate.write(w, x)
        n += 1
    if (x := v.get("dedupe")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(8)
        w.uint(x)
        n += 1
    if (x := v.get("max_waiting")) is not None:
        w.uint(9)
        w.uint(x)
        n += 1
    if (x := v.get("database")) is not None:
        w.uint(10)
        w.uint(x)
        n += 1
    if (x := v.get("group_rate")) is not None:
        w.uint(11)
        JobsRate.write(w, x)
        n += 1
    if (x := v.get("dedupe_calendar")) is not None:
        w.uint(12)
        JobsCalendar.write(w, x)
        n += 1
    if (x := v.get("quiet")) is not None:
        w.uint(13)
        JobsQuiet.write(w, x)
        n += 1
    if (x := v.get("failed_to")) is not None:
        w.uint(14)
        w.uint(x)
        n += 1
    if (x := v.get("keep_done")) is not None:
        w.uint(15)
        w.uint(x)
        n += 1
    if (x := v.get("keep_runs")) is not None:
        w.uint(16)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_queue_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["attempts"] = r.uint()
            case 3:
                read["backoff"] = JobsBackoff.read(r)
            case 4:
                read["timeout"] = r.uint()
            case 5:
                read["concurrency"] = JobsConcurrency.read(r)
            case 6:
                read["rate"] = JobsRate.read(r)
            case 7:
                read["dedupe"] = r.uint()
            case 8:
                read["keep"] = r.uint()
            case 9:
                read["max_waiting"] = r.uint()
            case 10:
                read["database"] = r.uint()
            case 11:
                read["group_rate"] = JobsRate.read(r)
            case 12:
                read["dedupe_calendar"] = JobsCalendar.read(r)
            case 13:
                read["quiet"] = JobsQuiet.read(r)
            case 14:
                read["failed_to"] = r.uint()
            case 15:
                read["keep_done"] = r.uint()
            case 16:
                read["keep_runs"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a queue; an option left out takes its default.
JobsQueueOpen = Message(
    "jobs.QueueOpen",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (1, str_),
        # 10 when absent, the first run counted
        "attempts": (2, uint),
        # 1 s doubling to 1 h when absent
        "backoff": (3, JobsBackoff),
        # how long one run may take: a minute when absent
        "timeout": (4, uint),
        # one at a time in each worker when absent
        "concurrency": (5, JobsConcurrency),
        "rate": (6, JobsRate),
        # how long a done job's id stays taken
        "dedupe": (7, uint),
        # how long a failed job stays: a week when absent; 0 not at all
        "keep": (8, uint),
        # ten million when absent
        "max_waiting": (9, uint),
        # a database's handle: the queue lives in its file; jobs.db when absent
        "database": (10, uint),
        # each group's starts, beside the queue's rate
        "group_rate": (11, JobsRate),
        # in the place of dedupe: until the local unit a job was done in ends
        "dedupe_calendar": (12, JobsCalendar),
        # hours in which the queue's jobs do not run
        "quiet": (13, JobsQuiet),
        # a queue's handle, one kept in the same file: a job that failed for good is added to it, in that commit
        "failed_to": (14, uint),
        # how long a done job with an id is kept to be read, its id free: when absent an hour with a result, not at all
        # without; 0 not at all
        "keep_done": (15, uint),
        # how long a run is kept, for jobs.runs: not at all when absent
        "keep_runs": (16, uint),
    },
    _write_jobs_queue_open,
    _read_jobs_queue_open,
)


def _write_jobs_schedule_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("every")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("cron")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("attempts")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("backoff")) is not None:
        w.uint(6)
        JobsBackoff.write(w, x)
        n += 1
    if (x := v.get("timeout")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("keep_runs")) is not None:
        w.uint(8)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_schedule_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["every"] = r.uint()
            case 3:
                read["cron"] = r.str()
            case 4:
                read["time_zone"] = r.str()
            case 5:
                read["attempts"] = r.uint()
            case 6:
                read["backoff"] = JobsBackoff.read(r)
            case 7:
                read["timeout"] = r.uint()
            case 8:
                read["keep_runs"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a schedule: one repeating job the code owns, under its name, whose
# repeat replaces the one kept.
JobsScheduleOpen = Message(
    "jobs.ScheduleOpen",
    {
        "name": (1, str_),
        "every": (2, uint),
        # five fields, with timeZone
        "cron": (3, str_),
        # an IANA name, UTC among them
        "time_zone": (4, str_),
        "attempts": (5, uint),
        "backoff": (6, JobsBackoff),
        "timeout": (7, uint),
        # how long a run is kept, for jobs.runs: not at all when absent
        "keep_runs": (8, uint),
    },
    _write_jobs_schedule_open,
    _read_jobs_schedule_open,
)


def _write_jobs_alert_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("notify")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("for")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("every")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("cron")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("attempts")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("backoff")) is not None:
        w.uint(8)
        JobsBackoff.write(w, x)
        n += 1
    if (x := v.get("timeout")) is not None:
        w.uint(9)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_alert_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["notify"] = r.uint()
            case 3:
                read["for"] = r.uint()
            case 4:
                read["every"] = r.uint()
            case 5:
                read["cron"] = r.str()
            case 6:
                read["time_zone"] = r.str()
            case 7:
                read["attempts"] = r.uint()
            case 8:
                read["backoff"] = JobsBackoff.read(r)
            case 9:
                read["timeout"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens an alert: a schedule whose runs say whether a condition holds, each
# by its answer's holds. Once it has held for `for`, one job goes to the queue
# notify names, and one more once it no longer holds, each kept with the
# answer that decided it. What the checks found stays through another open.
JobsAlertOpen = Message(
    "jobs.AlertOpen",
    {
        "name": (1, str_),
        # a queue's handle, one kept in jobs.db
        "notify": (2, uint),
        # the first check that finds the condition fires when absent
        "for": (3, uint),
        "every": (4, uint),
        # five fields, with timeZone
        "cron": (5, str_),
        # an IANA name, UTC among them
        "time_zone": (6, str_),
        "attempts": (7, uint),
        "backoff": (8, JobsBackoff),
        "timeout": (9, uint),
    },
    _write_jobs_alert_open,
    _read_jobs_alert_open,
)


def _write_jobs_alert(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("state")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("since")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("checked_at")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_alert(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["state"] = r.str()
            case 3:
                read["since"] = r.int()
            case 4:
                read["checked_at"] = r.int()
            case 5:
                read["next"] = r.int()
            case 6:
                read["error"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Where an alert stands, as its last check left it.
JobsAlert = Message(
    "jobs.Alert",
    {
        # false once a cancel took it
        "found": (1, bool_),
        # clear, pending or firing
        "state": (2, str_),
        # when a check first found the condition that holds now
        "since": (3, int_),
        # when the last check began
        "checked_at": (4, int_),
        "next": (5, int_),
        # why the last check failed; the state is of the check before it
        "error": (6, str_),
    },
    _write_jobs_alert,
    _read_jobs_alert,
)


def _write_jobs_call(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("delay")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("group")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("every")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("cron")) is not None:
        w.uint(8)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(9)
        w.str(x)
        n += 1
    if (x := v.get("dedupe")) is not None:
        w.uint(10)
        w.uint(x)
        n += 1
    if (x := v.get("dedupe_calendar")) is not None:
        w.uint(11)
        JobsCalendar.write(w, x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(12)
        w.uint(x)
        n += 1
    if (x := v.get("expires_at")) is not None:
        w.uint(13)
        w.int(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(14)
        w.uint(x)
        n += 1
    if (x := v.get("quiet")) is not None:
        w.uint(15)
        JobsQuiet.write(w, x)
        n += 1
    if (x := v.get("no_quiet")) is not None:
        w.uint(16)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_call(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["id"] = r.str()
            case 3:
                read["value"] = r.str()
            case 4:
                read["at"] = r.int()
            case 5:
                read["delay"] = r.uint()
            case 6:
                read["group"] = r.str()
            case 7:
                read["every"] = r.uint()
            case 8:
                read["cron"] = r.str()
            case 9:
                read["time_zone"] = r.str()
            case 10:
                read["dedupe"] = r.uint()
            case 11:
                read["dedupe_calendar"] = JobsCalendar.read(r)
            case 12:
                read["ttl"] = r.uint()
            case 13:
                read["expires_at"] = r.int()
            case 14:
                read["keep"] = r.uint()
            case 15:
                read["quiet"] = JobsQuiet.read(r)
            case 16:
                read["no_quiet"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A call on one job: an add, a set or an update.
JobsCall = Message(
    "jobs.Call",
    {
        "handle": (1, uint),
        # 1 to 1024 bytes; a set and an update need one
        "id": (2, str_),
        "value": (3, str_),
        "at": (4, int_),
        # from now; not beside at
        "delay": (5, uint),
        "group": (6, str_),
        # a repeat, which needs an id
        "every": (7, uint),
        "cron": (8, str_),
        "time_zone": (9, str_),
        # this job's own, in the place of its queue's; not 0
        "dedupe": (10, uint),
        # this job's own, in the place of dedupe
        "dedupe_calendar": (11, JobsCalendar),
        # it leaves its queue this long after its last write unless written again; not 0
        "ttl": (12, uint),
        # it leaves its queue then; not beside ttl
        "expires_at": (13, int_),
        # this job's own once it failed for good; 0 not at all
        "keep": (14, uint),
        # this job's own hours in which it does not run, in the place of its queue's
        "quiet": (15, JobsQuiet),
        # no quiet hours hold this job, its queue's neither; not beside quiet
        "no_quiet": (16, bool_),
    },
    _write_jobs_call,
    _read_jobs_call,
)


def _write_jobs_id(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("row")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_id(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["id"] = r.str()
            case 3:
                read["row"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# The job under an id; or, for a cancel, a job without one by the row a page
# gave, its id left out.
JobsId = Message(
    "jobs.Id",
    {
        "handle": (1, uint),
        "id": (2, str_),
        "row": (3, str_),
    },
    _write_jobs_id,
    _read_jobs_id,
)


def _write_jobs_changed(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("changed")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_changed(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["changed"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Whether a call did what it asked: an add added, an update changed, a cancel
# found a job.
JobsChanged = Message(
    "jobs.Changed",
    {
        "changed": (1, bool_),
    },
    _write_jobs_changed,
    _read_jobs_changed,
)


def _write_jobs_gather(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("call")) is not None:
        w.uint(1)
        JobsCall.write(w, x)
        n += 1
    if (x := v.get("settle")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("max")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_gather(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["call"] = JobsCall.read(r)
            case 2:
                read["settle"] = r.uint()
            case 3:
                read["max"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A gather: the call's value, a JSON list, appended to the list of the job
# under its id, which runs settle after the last gather and never later
# than max after the gather that started it.
JobsGather = Message(
    "jobs.Gather",
    {
        # its id, its list, its group and options; no at, delay or repeat
        "call": (1, JobsCall),
        "settle": (2, uint),
        "max": (3, uint),
    },
    _write_jobs_gather,
    _read_jobs_gather,
)


def _write_jobs_gathered(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("added")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_gathered(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["added"] = r.bool()
            case 2:
                read["count"] = r.uint()
            case 3:
                read["at"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# What a gather did: whether it started the job, the items the job holds
# now, and when it is due; a done job its dedupe holds gathers nothing,
# count 0.
JobsGathered = Message(
    "jobs.Gathered",
    {
        "added": (1, bool_),
        "count": (2, uint),
        "at": (3, int_),
    },
    _write_jobs_gathered,
    _read_jobs_gathered,
)


def _write_jobs_job(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("state")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    if (x := v.get("attempt")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("ahead")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("progress")) is not None:
        w.uint(8)
        w.str(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(9)
        w.str(x)
        n += 1
    if (x := v.get("group")) is not None:
        w.uint(10)
        w.str(x)
        n += 1
    if (x := v.get("repeat")) is not None:
        w.uint(11)
        w.str(x)
        n += 1
    if (x := v.get("started_at")) is not None:
        w.uint(12)
        w.int(x)
        n += 1
    if (x := v.get("ended_at")) is not None:
        w.uint(13)
        w.int(x)
        n += 1
    if (x := v.get("row")) is not None:
        w.uint(14)
        w.str(x)
        n += 1
    if (x := v.get("failure")) is not None:
        w.uint(15)
        Failure.write(w, x)
        n += 1
    if (x := v.get("expires_at")) is not None:
        w.uint(16)
        w.int(x)
        n += 1
    if (x := v.get("ahead_at_least")) is not None:
        w.uint(17)
        w.bool(x)
        n += 1
    if (x := v.get("result")) is not None:
        w.uint(18)
        w.str(x)
        n += 1
    if (x := v.get("waits_for")) is not None:
        w.uint(19)
        w.str(x)
        n += 1
    if (x := v.get("success_started_at")) is not None:
        w.uint(20)
        w.int(x)
        n += 1
    if (x := v.get("success_ended_at")) is not None:
        w.uint(21)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_job(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["id"] = r.str()
            case 3:
                read["value"] = r.str()
            case 4:
                read["state"] = r.str()
            case 5:
                read["at"] = r.int()
            case 6:
                read["attempt"] = r.uint()
            case 7:
                read["ahead"] = r.uint()
            case 8:
                read["progress"] = r.str()
            case 9:
                read["error"] = r.str()
            case 10:
                read["group"] = r.str()
            case 11:
                read["repeat"] = r.str()
            case 12:
                read["started_at"] = r.int()
            case 13:
                read["ended_at"] = r.int()
            case 14:
                read["row"] = r.str()
            case 15:
                read["failure"] = Failure.read(r)
            case 16:
                read["expires_at"] = r.int()
            case 17:
                read["ahead_at_least"] = r.bool()
            case 18:
                read["result"] = r.str()
            case 19:
                read["waits_for"] = r.str()
            case 20:
                read["success_started_at"] = r.int()
            case 21:
                read["success_ended_at"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# A job as its queue holds it.
JobsJob = Message(
    "jobs.Job",
    {
        "found": (1, bool_),
        "id": (2, str_),
        "value": (3, str_),
        # scheduled, waiting, running, blocked, unknown, done, failed or cancelled
        "state": (4, str_),
        # when it runs next; for one done or failed, when its last run was for; for one blocked, when its wait is over
        "at": (5, int_),
        "attempt": (6, uint),
        # the jobs that run before a waiting one: exactly up to 10,000
        "ahead": (7, uint),
        "progress": (8, str_),
        "error": (9, str_),
        "group": (10, str_),
        # as the job keeps it: @every 30s +6178ms, 10 3 * * * Europe/Berlin
        "repeat": (11, str_),
        # the last run a handler finished
        "started_at": (12, int_),
        "ended_at": (13, int_),
        # where a job without an id lies, which a cancel names it by
        "row": (14, str_),
        # a walk's: why the job's value no longer reads, the job left out
        "failure": (15, Failure),
        # when it leaves its queue unless written again: its ttl's end, or its expiresAt
        "expires_at": (16, int_),
        # ahead stopped counting at 10,000, more being there
        "ahead_at_least": (17, bool_),
        # what a done job's last run answered
        "result": (18, str_),
        # the name of the answer a blocked job waits for
        "waits_for": (19, str_),
        # the last run of a job that repeats that went well
        "success_started_at": (20, int_),
        "success_ended_at": (21, int_),
    },
    _write_jobs_job,
    _read_jobs_job,
)


def _write_jobs_list(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("state")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("walk")) is not None:
        w.uint(6)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_list(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["prefix"] = r.str()
            case 3:
                read["state"] = r.str()
            case 4:
                read["after"] = r.str()
            case 5:
                read["limit"] = r.uint()
            case 6:
                read["walk"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A page of a queue's jobs: those whose ids start with a prefix, in the byte
# order of their ids; with no prefix every job, those with ids first, then
# those without as they run, then those without that failed, the last failed
# first; with no prefix and the failed state the failed alone, the last first.
JobsList = Message(
    "jobs.List",
    {
        "handle": (1, uint),
        "prefix": (2, str_),
        # scheduled, waiting, running, blocked, unknown, done or failed
        "state": (3, str_),
        # the page before's next
        "after": (4, str_),
        # 100 when absent, 1000 at most
        "limit": (5, uint),
        # a job whose value no longer reads comes as its failure in its place, not the page's
        "walk": (6, bool_),
    },
    _write_jobs_list,
    _read_jobs_list,
)


def _write_jobs_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("jobs")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            JobsJob.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [JobsJob.read(r) for _ in range(r.array())]
                r.leave()
                read["jobs"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


JobsPage = Message(
    "jobs.Page",
    {
        "jobs": (1, list_(JobsJob)),
        "next": (2, str_),
    },
    _write_jobs_page,
    _read_jobs_page,
)


def _write_jobs_counts(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("scheduled")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("waiting")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("running")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("failed")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("blocked")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("unknown")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_counts(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["scheduled"] = r.uint()
            case 2:
                read["waiting"] = r.uint()
            case 3:
                read["running"] = r.uint()
            case 4:
                read["failed"] = r.uint()
            case 5:
                read["blocked"] = r.uint()
            case 6:
                read["unknown"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# How many jobs a queue holds in each state, from one snapshot; a done job
# has left it.
JobsCounts = Message(
    "jobs.Counts",
    {
        # due later
        "scheduled": (1, uint),
        # due, and no handler runs it yet
        "waiting": (2, uint),
        "running": (3, uint),
        # kept for the queue's keep
        "failed": (4, uint),
        # waiting for an answer
        "blocked": (5, uint),
        # ended without an answer, and not settled yet
        "unknown": (6, uint),
    },
    _write_jobs_counts,
    _read_jobs_counts,
)


def _write_jobs_work(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("concurrency")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("until_idle")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    if (x := v.get("check")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_work(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["concurrency"] = r.uint()
            case 3:
                read["until_idle"] = r.bool()
            case 4:
                read["check"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Starts the queue's worker for the client: the server claims its jobs as they
# fall due and hands each over as a held job, no more at once than the
# client's handlers, and the client answers each. A stop, or the server's
# GOAWAY, hands no job more, and the server ends the stream with DATA·END once
# the jobs the client holds are answered and written. The client's DATA·END
# ends the worker at once, the attempt of a job it still holds failing.
JobsWork = Message(
    "jobs.Work",
    {
        "handle": (1, uint),
        # the handlers the client runs at once, 1024 at most: the queue's total, or one
        "concurrency": (2, uint),
        # runDue: the server ends the stream once no job is due and none is held
        "until_idle": (3, bool_),
        # a job whose last run ended without an answer: ask, its held job asks the client's check first; unknown, it is
        # left unknown; run again when absent
        "check": (4, str_),
    },
    _write_jobs_work,
    _read_jobs_work,
)


def _write_jobs_held(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("run")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("attempt")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("group")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("cancelled")) is not None:
        w.uint(7)
        w.bool(x)
        n += 1
    if (x := v.get("last_attempt")) is not None:
        w.uint(8)
        w.bool(x)
        n += 1
    if (x := v.get("ask")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("spent")) is not None:
        w.uint(10)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_held(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["run"] = r.uint()
            case 2:
                read["id"] = r.str()
            case 3:
                read["value"] = r.str()
            case 4:
                read["at"] = r.int()
            case 5:
                read["attempt"] = r.uint()
            case 6:
                read["group"] = r.str()
            case 7:
                read["cancelled"] = r.bool()
            case 8:
                read["last_attempt"] = r.bool()
            case 9:
                read["ask"] = r.bool()
            case 10:
                read["spent"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A job the server hands the client's worker. Its run's number names it to the
# answer, a step and a keep; a cancel sends it again, cancelled, so that its
# handler stops.
JobsHeld = Message(
    "jobs.Held",
    {
        "run": (1, uint),
        "id": (2, str_),
        "value": (3, str_),
        # when the run was due
        "at": (4, int_),
        # the first being 1
        "attempt": (5, uint),
        "group": (6, str_),
        "cancelled": (7, bool_),
        # a run that fails now fails its job for good
        "last_attempt": (8, bool_),
        # its last run ended without an answer: ask the check before the handler
        "ask": (9, bool_),
        # with ask: no attempt is left, and the handler does not run
        "spent": (10, bool_),
    },
    _write_jobs_held,
    _read_jobs_held,
)


def _write_jobs_answer(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("run")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("how")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("progress")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("delay")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("holds")) is not None:
        w.uint(7)
        w.bool(x)
        n += 1
    if (x := v.get("result")) is not None:
        w.uint(8)
        w.str(x)
        n += 1
    if (x := v.get("unanswered")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(10)
        w.str(x)
        n += 1
    if (x := v.get("timeout")) is not None:
        w.uint(11)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_answer(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["run"] = r.uint()
            case 2:
                read["how"] = r.str()
            case 3:
                read["at"] = r.int()
            case 4:
                read["error"] = r.str()
            case 5:
                read["progress"] = r.str()
            case 6:
                read["delay"] = r.uint()
            case 7:
                read["holds"] = r.bool()
            case 8:
                read["result"] = r.str()
            case 9:
                read["unanswered"] = r.bool()
            case 10:
                read["name"] = r.str()
            case 11:
                read["timeout"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The client's answer for a held job: how its run ended, or how far it got,
# which settles nothing; or a stop, which names no run. An answer for a job a
# cancel took settles nothing.
JobsAnswer = Message(
    "jobs.Answer",
    {
        "run": (1, uint),
        # done, retry, snooze, fail, wait, not-done, unknown, back, progress or stop
        "how": (2, str_),
        # when a retry or a snooze runs again; a retry without one waits its backoff
        "at": (3, int_),
        # why a retry or a failure
        "error": (4, str_),
        # 4 KiB at most
        "progress": (5, str_),
        # from now on the server's clock; not beside at
        "delay": (6, uint),
        # with done, an alert's: whether its condition holds, which an alert's done says and no other's
        "holds": (7, bool_),
        # with done: what came of the job, 1 MiB at most
        "result": (8, str_),
        # with retry: the run ended without an answer, as a throw does, and nobody knows what it did
        "unanswered": (9, bool_),
        # with wait: the answer the job waits for
        "name": (10, str_),
        # with wait: for how long from its first wait; without an end when absent
        "timeout": (11, uint),
    },
    _write_jobs_answer,
    _read_jobs_answer,
)


def _write_jobs_step(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("run")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("answer")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_step(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["run"] = r.uint()
            case 2:
                read["name"] = r.str()
            case 3:
                read["answer"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A step of a held job's run: jobs.step asks for its kept answer, jobs.keep
# keeps one.
JobsStep = Message(
    "jobs.Step",
    {
        "run": (1, uint),
        # 1 to 256 bytes
        "name": (2, str_),
        # jobs.keep's: 1 MiB at most
        "answer": (3, str_),
    },
    _write_jobs_step,
    _read_jobs_step,
)


def _write_jobs_kept(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("answer")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_kept(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["answer"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


JobsKept = Message(
    "jobs.Kept",
    {
        "found": (1, bool_),
        "answer": (2, str_),
    },
    _write_jobs_kept,
    _read_jobs_kept,
)


def _write_jobs_await(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("run")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_await(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["run"] = r.uint()
            case 2:
                read["name"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Looks for the answer a held job's run waits for.
JobsAwait = Message(
    "jobs.Await",
    {
        "run": (1, uint),
        # 1 to 256 bytes
        "name": (2, str_),
    },
    _write_jobs_await,
    _read_jobs_await,
)


def _write_jobs_awaited(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("answer")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("over")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_awaited(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["answer"] = r.str()
            case 3:
                read["over"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# What a run that comes to a wait finds: the answer; or the wait over, without
# one; or neither, and the client ends the run with how wait.
JobsAwaited = Message(
    "jobs.Awaited",
    {
        "found": (1, bool_),
        "answer": (2, str_),
        "over": (3, bool_),
    },
    _write_jobs_awaited,
    _read_jobs_awaited,
)


def _write_jobs_answer_to(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("answer")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_answer_to(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["id"] = r.str()
            case 3:
                read["name"] = r.str()
            case 4:
                read["answer"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# An answer given to the job under an id, which its run waits for by name.
JobsAnswerTo = Message(
    "jobs.AnswerTo",
    {
        "handle": (1, uint),
        "id": (2, str_),
        # 1 to 256 bytes
        "name": (3, str_),
        # 1 MiB at most
        "answer": (4, str_),
    },
    _write_jobs_answer_to,
    _read_jobs_answer_to,
)


def _write_jobs_settle(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("done")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    if (x := v.get("result")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_settle(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["id"] = r.str()
            case 3:
                read["done"] = r.bool()
            case 4:
                read["result"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# What a person says of a job in the state unknown: done, with a result, or
# not done, after which it runs again or, with no attempt left, fails.
JobsSettle = Message(
    "jobs.Settle",
    {
        "handle": (1, uint),
        "id": (2, str_),
        "done": (3, bool_),
        # with done alone
        "result": (4, str_),
    },
    _write_jobs_settle,
    _read_jobs_settle,
)


def _write_jobs_runs(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_runs(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["id"] = r.str()
            case 3:
                read["after"] = r.str()
            case 4:
                read["limit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The runs of a queue or a schedule that keeps them, the last started first.
JobsRuns = Message(
    "jobs.Runs",
    {
        "handle": (1, uint),
        # one job's
        "id": (2, str_),
        # the page before's next
        "after": (3, str_),
        # 100 when absent, 1000 at most
        "limit": (4, uint),
    },
    _write_jobs_runs,
    _read_jobs_runs,
)


def _write_jobs_past_run(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("id")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("attempt")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("started_at")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("ended_at")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    if (x := v.get("outcome")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    if (x := v.get("result")) is not None:
        w.uint(8)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_past_run(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["id"] = r.str()
            case 2:
                read["at"] = r.int()
            case 3:
                read["attempt"] = r.uint()
            case 4:
                read["started_at"] = r.int()
            case 5:
                read["ended_at"] = r.int()
            case 6:
                read["outcome"] = r.str()
            case 7:
                read["error"] = r.str()
            case 8:
                read["result"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


JobsPastRun = Message(
    "jobs.PastRun",
    {
        "id": (1, str_),
        # when it was due
        "at": (2, int_),
        "attempt": (3, uint),
        "started_at": (4, int_),
        # absent while it runs
        "ended_at": (5, int_),
        # running, done, failed, retried, snoozed, blocked, unknown, died or cancelled
        "outcome": (6, str_),
        "error": (7, str_),
        "result": (8, str_),
    },
    _write_jobs_past_run,
    _read_jobs_past_run,
)


def _write_jobs_runs_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("runs")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            JobsPastRun.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_jobs_runs_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [JobsPastRun.read(r) for _ in range(r.array())]
                r.leave()
                read["runs"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


JobsRunsPage = Message(
    "jobs.RunsPage",
    {
        "runs": (1, list_(JobsPastRun)),
        "next": (2, str_),
    },
    _write_jobs_runs_page,
    _read_jobs_runs_page,
)


def _write_jobs_op(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("method")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("call")) is not None:
        w.uint(2)
        JobsCall.write(w, x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(3)
        JobsId.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_jobs_op(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["method"] = r.uint()
            case 2:
                read["call"] = JobsCall.read(r)
            case 3:
                read["id"] = JobsId.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# One write of a transaction: an add, a set or an update with its call, or a
# cancel with its id or its row.
JobsOp = Message(
    "jobs.Op",
    {
        # jobs.add, jobs.set, jobs.update, jobs.upsert or jobs.cancel
        "method": (1, uint),
        "call": (2, JobsCall),
        "id": (3, JobsId),
    },
    _write_jobs_op,
    _read_jobs_op,
)


def _write_jobs_tx(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("writes")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            JobsOp.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_jobs_tx(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [JobsOp.read(r) for _ in range(r.array())]
                r.leave()
                read["writes"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A transaction of jobs.db across the wire: its writes, all applied or none.
# One that fails names its place in what, as write.
JobsTx = Message(
    "jobs.Tx",
    {
        "writes": (1, list_(JobsOp)),
    },
    _write_jobs_tx,
    _read_jobs_tx,
)


def _write_jobs_tx_results(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("outcomes")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            JobsChanged.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_jobs_tx_results(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [JobsChanged.read(r) for _ in range(r.array())]
                r.leave()
                read["outcomes"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What each write of a transaction did, in their order: whether an add added,
# an update changed or a cancel found a job; a set changes always.
JobsTxResults = Message(
    "jobs.TxResults",
    {
        "outcomes": (1, list_(JobsChanged)),
    },
    _write_jobs_tx_results,
    _read_jobs_tx_results,
)


def _write_kv_bucket_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("idle")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("database")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("encrypted")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_kv_bucket_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["ttl"] = r.uint()
            case 3:
                read["idle"] = r.uint()
            case 4:
                read["database"] = r.uint()
            case 5:
                read["encrypted"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a bucket of values by key. Its keys expire ttl after they are written,
# or idle after they were last read or written; not both.
KvBucketOpen = Message(
    "kv.BucketOpen",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (1, str_),
        "ttl": (2, uint),
        "idle": (3, uint),
        # a database's handle: the bucket lives in its file; kv.db when absent
        "database": (4, uint),
        # its values are sealed with the server's encryption key; a read connection opens none
        "encrypted": (5, bool_),
    },
    _write_kv_bucket_open,
    _read_kv_bucket_open,
)


def _write_kv_entry(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        kv_value.write(w, x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(3)
        w.bin(x)
        n += 1
    if (x := v.get("expires_at")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(5)
        key.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_kv_entry(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["value"] = kv_value.read(r)
            case 3:
                read["version"] = r.bin()
            case 4:
                read["expires_at"] = r.int()
            case 5:
                read["key"] = key.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A key's value with what a conditional write needs.
KvEntry = Message(
    "kv.Entry",
    {
        "found": (1, bool_),
        "value": (2, kv_value),
        # compared only for equality
        "version": (3, bin_),
        # absent for a key that never expires
        "expires_at": (4, int_),
        # a page's entry alone
        "key": (5, key),
    },
    _write_kv_entry,
    _read_kv_entry,
)


def _write_kv_written(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("written")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(2)
        w.bin(x)
        n += 1
    if (x := v.get("expires_at")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_kv_written(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["written"] = r.bool()
            case 2:
                read["version"] = r.bin()
            case 3:
                read["expires_at"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# What a write left: whether it wrote, and the version and expiry the key has
# now, the live key's own when a create found one.
KvWritten = Message(
    "kv.Written",
    {
        "written": (1, bool_),
        "version": (2, bin_),
        "expires_at": (3, int_),
    },
    _write_kv_written,
    _read_kv_written,
)


def _write_kv_found(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_kv_found(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


KvFound = Message(
    "kv.Found",
    {
        "found": (1, bool_),
    },
    _write_kv_found,
    _read_kv_found,
)


def _write_kv_resealed(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("count")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_kv_resealed(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["count"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# How many values a reseal sealed again with the sealing key.
KvResealed = Message(
    "kv.Resealed",
    {
        "count": (1, uint),
    },
    _write_kv_resealed,
    _read_kv_resealed,
)


def _write_kv_branch(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            key.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_kv_branch(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [key.read(r) for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A branch of a handle, for a clear, a reseal or a count; a clear and a reseal
# take once's answers too.
KvBranch = Message(
    "kv.Branch",
    {
        "handle": (1, uint),
        "under": (2, list_(key)),
    },
    _write_kv_branch,
    _read_kv_branch,
)


def _write_kv_list(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            key.write(w, item0)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(3)
        key.write(w, x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_kv_list(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [key.read(r) for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case 3:
                read["after"] = key.read(r)
            case 4:
                read["limit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A page of a branch's own keys, in the byte order of their text.
KvList = Message(
    "kv.List",
    {
        "handle": (1, uint),
        "under": (2, list_(key)),
        # the key the page starts after
        "after": (3, key),
        # 100 when absent, 1000 at most
        "limit": (4, uint),
    },
    _write_kv_list,
    _read_kv_list,
)


def _write_kv_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("entries")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            KvEntry.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        key.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_kv_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [KvEntry.read(r) for _ in range(r.array())]
                r.leave()
                read["entries"] = items0
            case 2:
                read["next"] = key.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A page of entries, as many as the limit asks and the body holds, and where
# the next page starts, when there is one.
KvPage = Message(
    "kv.Page",
    {
        "entries": (1, list_(KvEntry)),
        "next": (2, key),
    },
    _write_kv_page,
    _read_kv_page,
)


def _write_kv_counters_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("flush_every")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_kv_counters_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["ttl"] = r.uint()
            case 3:
                read["flush_every"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens counters: numbers by key that only add up.
KvCountersOpen = Message(
    "kv.CountersOpen",
    {
        "name": (1, str_),
        # a counter lasts this long from its first add
        "ttl": (2, uint),
        # kept in memory and written every span; each add written when absent
        "flush_every": (3, uint),
    },
    _write_kv_counters_open,
    _read_kv_counters_open,
)


def _write_kv_count(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("value")) is not None:
        w.uint(1)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_kv_count(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["value"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# A counter's value, or how many keys a branch holds.
KvCount = Message(
    "kv.Count",
    {
        "value": (1, int_),
    },
    _write_kv_count,
    _read_kv_count,
)


def _write_kv_rate_limit_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("rate")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("per")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("burst")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_kv_rate_limit_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["rate"] = r.uint()
            case 3:
                read["per"] = r.uint()
            case 4:
                read["burst"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a rate limit: rate requests a key every per, burst at once.
KvRateLimitOpen = Message(
    "kv.RateLimitOpen",
    {
        "name": (1, str_),
        "rate": (2, uint),
        "per": (3, uint),
        # the rate when absent
        "burst": (4, uint),
    },
    _write_kv_rate_limit_open,
    _read_kv_rate_limit_open,
)


def _write_kv_window(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("per")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("calendar")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_kv_window(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["limit"] = r.uint()
            case 3:
                read["per"] = r.uint()
            case 4:
                read["calendar"] = r.str()
            case 5:
                read["time_zone"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# One window of a quota: a key may use up to limit every per from its first
# use, or every local day, week or month of a time zone.
KvWindow = Message(
    "kv.Window",
    {
        # [a-z][a-z0-9_]{0,31}
        "name": (1, str_),
        "limit": (2, uint),
        # 0 beside a calendar
        "per": (3, uint),
        # day, week or month, in the place of per; with timeZone
        "calendar": (4, str_),
        # an IANA name, Europe/Moscow
        "time_zone": (5, str_),
    },
    _write_kv_window,
    _read_kv_window,
)


def _write_kv_quota_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("windows")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            KvWindow.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_kv_quota_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                items0 = [KvWindow.read(r) for _ in range(r.array())]
                r.leave()
                read["windows"] = items0
            case _:
                r.skip()
    r.leave()
    return read


KvQuotaOpen = Message(
    "kv.QuotaOpen",
    {
        "name": (1, str_),
        # one to eight
        "windows": (2, list_(KvWindow)),
    },
    _write_kv_quota_open,
    _read_kv_quota_open,
)


def _write_kv_window_use(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("used")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("left")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("resets_at")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_kv_window_use(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["used"] = r.uint()
            case 3:
                read["limit"] = r.uint()
            case 4:
                read["left"] = r.uint()
            case 5:
                read["resets_at"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# One window of a quota as a key stands in it.
KvWindowUse = Message(
    "kv.WindowUse",
    {
        "name": (1, str_),
        "used": (2, uint),
        "limit": (3, uint),
        "left": (4, uint),
        # absent for a span not started
        "resets_at": (5, int_),
    },
    _write_kv_window_use,
    _read_kv_window_use,
)


def _write_kv_allowance(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("ok")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("left")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("retry_at")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("windows")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            KvWindowUse.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_kv_allowance(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["ok"] = r.bool()
            case 2:
                read["left"] = r.uint()
            case 3:
                read["retry_at"] = r.int()
            case 4:
                items0 = [KvWindowUse.read(r) for _ in range(r.array())]
                r.leave()
                read["windows"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What a rate limit or a quota answers a request.
KvAllowance = Message(
    "kv.Allowance",
    {
        "ok": (1, bool_),
        # how many more would pass now
        "left": (2, uint),
        # when the request would pass; absent when it did
        "retry_at": (3, int_),
        # a quota's, in the order it names them
        "windows": (4, list_(KvWindowUse)),
    },
    _write_kv_allowance,
    _read_kv_allowance,
)


def _write_kv_once_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("fresh")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("aged")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("encrypted")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    if (x := v.get("database")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_kv_once_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["keep"] = r.uint()
            case 3:
                read["fresh"] = r.uint()
            case 4:
                read["aged"] = r.bool()
            case 5:
                read["encrypted"] = r.bool()
            case 6:
                read["database"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens once's answers: a function run once a key, its answer kept. Only a
# client that reads refresh sends fresh, so an older one is never handed a
# build in the background.
KvOnceOpen = Message(
    "kv.OnceOpen",
    {
        "name": (1, str_),
        # a day when absent
        "keep": (2, uint),
        # how long an answer is answered without making a new one, shorter than keep
        "fresh": (3, uint),
        # the client reads age and stale; an older one sends none and is sent neither
        "aged": (4, bool_),
        # its answers are sealed with the server's encryption key; a read connection opens none
        "encrypted": (5, bool_),
        # a database's handle: the answers live in its file, and join its transactions; kv.db when absent
        "database": (6, uint),
    },
    _write_kv_once_open,
    _read_kv_once_open,
)


def _write_kv_answer(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        kv_value.write(w, x)
        n += 1
    if (x := v.get("age")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("stale")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("refresh")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_kv_answer(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["value"] = kv_value.read(r)
            case 3:
                read["age"] = r.uint()
            case 4:
                read["stale"] = r.bool()
            case 5:
                read["refresh"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# An answer of once: in the server's RESPONSE, found when one was kept, and
# otherwise the run is the client's; in the client's last DATA, found with the
# answer to keep, or not found when the function failed. A RESPONSE found
# with refresh leaves the stream open: the client answers its caller with the
# kept answer at once, makes the new one in the background, and sends it as
# its last DATA, or not found when it failed, which keeps the kept one.
KvAnswer = Message(
    "kv.Answer",
    {
        "found": (1, bool_),
        "value": (2, kv_value),
        # how old the kept answer is, to a handle opened aged
        "age": (3, uint),
        # older than the handle's fresh
        "stale": (4, bool_),
        # the client makes the new answer in the background
        "refresh": (5, bool_),
    },
    _write_kv_answer,
    _read_kv_answer,
)


def _write_kv_kept(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            key.write(w, item0)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        key.write(w, x)
        n += 1
    if (x := v.get("found")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(5)
        kv_value.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_kv_kept(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [key.read(r) for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case 3:
                read["key"] = key.read(r)
            case 4:
                read["found"] = r.bool()
            case 5:
                read["value"] = kv_value.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# The end of a run a database's transaction claimed: what it answered, kept in
# the transaction's commit, or not found when its function failed, which lets
# the transaction run the key again.
KvKept = Message(
    "kv.Kept",
    {
        "handle": (1, uint),
        "under": (2, list_(key)),
        "key": (3, key),
        "found": (4, bool_),
        "value": (5, kv_value),
    },
    _write_kv_kept,
    _read_kv_kept,
)


def _write_kv_check(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            key.write(w, item0)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        key.write(w, x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    w.close_map(head, n)


def _read_kv_check(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [key.read(r) for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case 3:
                read["key"] = key.read(r)
            case 4:
                read["version"] = r.bin()
            case _:
                r.skip()
    r.leave()
    return read


# A read a transaction made, which its commit checks: the key still at the
# version it was found at, or still absent.
KvCheck = Message(
    "kv.Check",
    {
        "handle": (1, uint),
        "under": (2, list_(key)),
        "key": (3, key),
        # absent: the read found nothing
        "version": (4, bin_),
    },
    _write_kv_check,
    _read_kv_check,
)


def _write_kv_outcome(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("written")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        kv_value.write(w, x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    if (x := v.get("expires_at")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(6)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_kv_outcome(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["written"] = r.bool()
            case 3:
                read["value"] = kv_value.read(r)
            case 4:
                read["version"] = r.bin()
            case 5:
                read["expires_at"] = r.int()
            case 6:
                read["count"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# What one write of a transaction did.
KvOutcome = Message(
    "kv.Outcome",
    {
        # a take, a delete or an expire found a live key
        "found": (1, bool_),
        # a set or a create wrote
        "written": (2, bool_),
        # what a take took
        "value": (3, kv_value),
        "version": (4, bin_),
        "expires_at": (5, int_),
        # a counter's value after its add
        "count": (6, int_),
    },
    _write_kv_outcome,
    _read_kv_outcome,
)


def _write_kv_tx_results(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("outcomes")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            KvOutcome.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_kv_tx_results(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [KvOutcome.read(r) for _ in range(r.array())]
                r.leave()
                read["outcomes"] = items0
            case _:
                r.skip()
    r.leave()
    return read


KvTxResults = Message(
    "kv.TxResults",
    {
        "outcomes": (1, list_(KvOutcome)),
    },
    _write_kv_tx_results,
    _read_kv_tx_results,
)


def _write_locks_hold(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("kind")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("max_hold")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("wait")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("request")) is not None:
        w.uint(8)
        w.bin(x)
        n += 1
    if (x := v.get("priority")) is not None:
        w.uint(9)
        w.str(x)
        n += 1
    if (x := v.get("background")) is not None:
        w.uint(10)
        w.uint(x)
        n += 1
    if (x := v.get("failures")) is not None:
        w.uint(11)
        w.uint(x)
        n += 1
    if (x := v.get("pause")) is not None:
        w.uint(12)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_locks_hold(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["kind"] = r.str()
            case 2:
                read["name"] = r.str()
            case 3:
                read["key"] = r.str()
            case 4:
                read["limit"] = r.uint()
            case 5:
                read["ttl"] = r.uint()
            case 6:
                read["max_hold"] = r.uint()
            case 7:
                read["wait"] = r.uint()
            case 8:
                read["request"] = r.bin()
            case 9:
                read["priority"] = r.str()
            case 10:
                read["background"] = r.uint()
            case 11:
                read["failures"] = r.uint()
            case 12:
                read["pause"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A key of a lock or a semaphore that a holder through a connection asks
# for, as docs/locks/README.md has it: the lease lasts `ttl` from its grant and
# from each renewal, so that a holder whose program froze loses it.
LocksHold = Message(
    "locks.Hold",
    {
        # lock or semaphore
        "kind": (1, str_),
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (2, str_),
        # 1 to 1024 bytes
        "key": (3, str_),
        # how many may hold the key at once: 1 for a lock, 1 to 1000
        "limit": (4, uint),
        # 1 s to 1 hour
        "ttl": (5, uint),
        # from the grant, however the lease is renewed
        "max_hold": (6, uint),
        # 0 takes the key only if it is free
        "wait": (7, uint),
        # 16 random bytes: asked again, the lease given answers
        "request": (8, bin_),
        # urgent or background; empty is urgent
        "priority": (9, str_),
        # how many places background holds may take, 1 to limit; 0 for every place
        "background": (10, uint),
        # a breaker's failed holds in a row that put the key down; 0 for none
        "failures": (11, uint),
        # how long the key is down once they failed, given with failures
        "pause": (12, uint),
    },
    _write_locks_hold,
    _read_locks_hold,
)


def _write_locks_held(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("acquired")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("lease")) is not None:
        w.uint(2)
        w.bin(x)
        n += 1
    if (x := v.get("fence")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("revoke_in")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_locks_held(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["acquired"] = r.bool()
            case 2:
                read["lease"] = r.bin()
            case 3:
                read["fence"] = r.str()
            case 4:
                read["revoke_in"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A lease, or the key held by others when the hold would not wait.
LocksHeld = Message(
    "locks.Held",
    {
        "acquired": (1, bool_),
        # 16 random bytes only its holder learns
        "lease": (2, bin_),
        # a decimal integer of up to 128 bits; empty for a semaphore
        "fence": (3, str_),
        # how long until maxHold revokes the lease, from now
        "revoke_in": (4, uint),
    },
    _write_locks_held,
    _read_locks_held,
)


def _write_locks_renew(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("lease")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_locks_renew(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["lease"] = r.bin()
            case 2:
                read["ttl"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


LocksRenew = Message(
    "locks.Renew",
    {
        "lease": (1, bin_),
        # how long the lease lasts from now
        "ttl": (2, uint),
    },
    _write_locks_renew,
    _read_locks_renew,
)


def _write_locks_lease(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("lease")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    if (x := v.get("failed")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_locks_lease(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["lease"] = r.bin()
            case 2:
                read["failed"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


LocksLease = Message(
    "locks.Lease",
    {
        "lease": (1, bin_),
        # a release: the hold's work failed, which the key's breaker counts
        "failed": (2, bool_),
    },
    _write_locks_lease,
    _read_locks_lease,
)


def _write_locks_state_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("kind")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_locks_state_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["kind"] = r.str()
            case 2:
                read["name"] = r.str()
            case 3:
                read["key"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A key of a lock or a semaphore whose standing is read.
LocksStateAsked = Message(
    "locks.StateAsked",
    {
        # lock or semaphore
        "kind": (1, str_),
        "name": (2, str_),
        "key": (3, str_),
    },
    _write_locks_state_asked,
    _read_locks_state_asked,
)


def _write_locks_state(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("up")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("down_since")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("last_failure")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("waiting")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("holding")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("failures")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_locks_state(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["up"] = r.bool()
            case 2:
                read["down_since"] = r.int()
            case 3:
                read["last_failure"] = r.int()
            case 4:
                read["waiting"] = r.uint()
            case 5:
                read["holding"] = r.uint()
            case 6:
                read["failures"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# How a key stands: whether what it guards is up, as its breaker says, and its line.
LocksState = Message(
    "locks.State",
    {
        "up": (1, bool_),
        # the failure that put the key down
        "down_since": (2, int_),
        # kept until a success after it
        "last_failure": (3, int_),
        "waiting": (4, uint),
        "holding": (5, uint),
        # the failed holds in a row the breaker counts now, reset by a success
        "failures": (6, uint),
    },
    _write_locks_state,
    _read_locks_state,
)


def _write_metrics_condition(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("values")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("not")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_condition(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 2:
                read["not"] = r.bool()
            case 3:
                read["prefix"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# What a label's value must be: one of values, none of them with not, the
# label absent too, or a value that starts with prefix.
MetricsCondition = Message(
    "metrics.Condition",
    {
        "values": (1, list_(str_)),
        "not": (2, bool_),
        "prefix": (3, str_),
    },
    _write_metrics_condition,
    _read_metrics_condition,
)


def _write_metrics_query(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("where")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            MetricsCondition.write(w, x[name0])
        n += 1
    if (x := v.get("since")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("to")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_query(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = MetricsCondition.read(r)
                r.leave()
                read["where"] = named0
            case 3:
                read["since"] = r.uint()
            case 4:
                read["from"] = r.int()
            case 5:
                read["to"] = r.int()
            case 6:
                read["limit"] = r.uint()
            case 7:
                read["after"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# The series a call finds, and its range: since before now, or from and to.
MetricsQuery = Message(
    "metrics.Query",
    {
        "name": (1, str_),
        "where": (2, names(MetricsCondition)),
        "since": (3, uint),
        "from": (4, int_),
        # excluded; now, a sample taken now in the range, unless given
        "to": (5, int_),
        # a page's samples, buckets or groups at most, 100,000 at most: a page, which read, aggregate and compareGroups
        # take
        "limit": (6, uint),
        # a page's next, with limit
        "after": (7, str_),
    },
    _write_metrics_query,
    _read_metrics_query,
)


def _write_metrics_series(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("kind")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(3)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("times")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(5)
        w.bin(x)
        n += 1
    if (x := v.get("more")) is not None:
        w.uint(6)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_series(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["kind"] = r.str()
            case 3:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 4:
                read["times"] = r.bin()
            case 5:
                read["values"] = r.bin()
            case 6:
                read["more"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A series and its samples, or a part of them: a series longer than a body
# goes on in the next part.
MetricsSeries = Message(
    "metrics.Series",
    {
        "name": (1, str_),
        # gauge, counter or histogram
        "kind": (2, str_),
        "labels": (3, names(str_)),
        # an int64 a sample
        "times": (4, bin_),
        # a float64 a sample
        "values": (5, bin_),
        # the next part goes on with this series; on a page's last, the next page's first
        "more": (6, bool_),
    },
    _write_metrics_series,
    _read_metrics_series,
)


def _write_metrics_read(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("series")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            MetricsSeries.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_read(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [MetricsSeries.read(r) for _ in range(r.array())]
                r.leave()
                read["series"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


MetricsRead = Message(
    "metrics.Read",
    {
        "series": (1, list_(MetricsSeries)),
        # on the last part of a page that has more, to a request that gave limit
        "next": (2, str_),
    },
    _write_metrics_read,
    _read_metrics_read,
)


def _write_metrics_newest(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(4)
        w.float(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_newest(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 3:
                read["at"] = r.int()
            case 4:
                read["value"] = r.float()
            case _:
                r.skip()
    r.leave()
    return read


# A series' newest sample in the range.
MetricsNewest = Message(
    "metrics.Newest",
    {
        "name": (1, str_),
        "labels": (2, names(str_)),
        "at": (3, int_),
        "value": (4, float_),
    },
    _write_metrics_newest,
    _read_metrics_newest,
)


def _write_metrics_latest(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("series")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            MetricsNewest.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_metrics_latest(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [MetricsNewest.read(r) for _ in range(r.array())]
                r.leave()
                read["series"] = items0
            case _:
                r.skip()
    r.leave()
    return read


MetricsLatest = Message(
    "metrics.Latest",
    {
        "series": (1, list_(MetricsNewest)),
    },
    _write_metrics_latest,
    _read_metrics_latest,
)


def _write_metrics_aggregate_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        MetricsQuery.write(w, x)
        n += 1
    if (x := v.get("every")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("op")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("by")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("without")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("estimate")) is not None:
        w.uint(6)
        w.bool(x)
        n += 1
    if (x := v.get("calendar")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(8)
        w.str(x)
        n += 1
    if (x := v.get("skip_nan")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("fill")) is not None:
        w.uint(10)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_aggregate_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = MetricsQuery.read(r)
            case 2:
                read["every"] = r.uint()
            case 3:
                read["op"] = r.str()
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["by"] = items0
            case 5:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["without"] = items0
            case 6:
                read["estimate"] = r.bool()
            case 7:
                read["calendar"] = r.str()
            case 8:
                read["time_zone"] = r.str()
            case 9:
                read["skip_nan"] = r.bool()
            case 10:
                read["fill"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# An aggregate: read's query, its buckets, its op and its groups. Without
# by and without, every series of a name is one group; without: [] keeps
# every series apart.
MetricsAggregateAsked = Message(
    "metrics.AggregateAsked",
    {
        "query": (1, MetricsQuery),
        "every": (2, uint),
        # count, sum, avg, min, max, increase, rate, delta, first, last, or p and a rank; none for a read's plan
        "op": (3, str_),
        "by": (4, list_(str_)),
        "without": (5, list_(str_)),
        # a timer's percentile also gives a point between its bounds
        "estimate": (6, bool_),
        # day, week or month: buckets of a calendar in timeZone, in place of every
        "calendar": (7, str_),
        # an IANA name, UTC among them, which calendar takes
        "time_zone": (8, str_),
        # a NaN sample counts in no bucket, which says how many it passed over: skipped
        "skip_nan": (9, bool_),
        # every bucket of the range retention keeps, one without samples with no value; with since or from, and a page's
        # limit counts the empty ones too
        "fill": (10, bool_),
    },
    _write_metrics_aggregate_asked,
    _read_metrics_aggregate_asked,
)


def _write_metrics_bucket(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("at")) is not None:
        w.uint(1)
        w.int(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        w.float(x)
        n += 1
    if (x := v.get("lower")) is not None:
        w.uint(3)
        w.float(x)
        n += 1
    if (x := v.get("upper")) is not None:
        w.uint(4)
        w.float(x)
        n += 1
    if (x := v.get("estimate")) is not None:
        w.uint(5)
        w.float(x)
        n += 1
    if (x := v.get("samples")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("resets")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("partial")) is not None:
        w.uint(8)
        w.bool(x)
        n += 1
    if (x := v.get("gap")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("skipped")) is not None:
        w.uint(10)
        w.uint(x)
        n += 1
    if (x := v.get("date")) is not None:
        w.uint(11)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_bucket(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["at"] = r.int()
            case 2:
                read["value"] = r.float()
            case 3:
                read["lower"] = r.float()
            case 4:
                read["upper"] = r.float()
            case 5:
                read["estimate"] = r.float()
            case 6:
                read["samples"] = r.uint()
            case 7:
                read["resets"] = r.uint()
            case 8:
                read["partial"] = r.bool()
            case 9:
                read["gap"] = r.bool()
            case 10:
                read["skipped"] = r.uint()
            case 11:
                read["date"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A bucket of an aggregate: its value, or a timer's percentile's bounds.
MetricsBucket = Message(
    "metrics.Bucket",
    {
        # where it begins
        "at": (1, int_),
        # none for a timer's percentile
        "value": (2, float_),
        "lower": (3, float_),
        # infinity past the last bound
        "upper": (4, float_),
        "estimate": (5, float_),
        "samples": (6, uint),
        "resets": (7, uint),
        # its value comes from less than its span
        "partial": (8, bool_),
        # its first step began before the bucket before it
        "gap": (9, bool_),
        # the NaN samples it passed over, with skipNan
        "skipped": (10, uint),
        # a calendar's: the local date its span begins on, 2026-11-19
        "date": (11, str_),
    },
    _write_metrics_bucket,
    _read_metrics_bucket,
)


def _write_metrics_group(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("buckets")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            MetricsBucket.write(w, item0)
        n += 1
    if (x := v.get("more")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_group(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 3:
                items0 = [MetricsBucket.read(r) for _ in range(r.array())]
                r.leave()
                read["buckets"] = items0
            case 4:
                read["more"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A group's buckets, or a part of them: a group longer than a body goes on
# in the next part.
MetricsGroup = Message(
    "metrics.Group",
    {
        "name": (1, str_),
        "labels": (2, names(str_)),
        "buckets": (3, list_(MetricsBucket)),
        # the next part goes on with this group; on a page's last, the next page's first
        "more": (4, bool_),
    },
    _write_metrics_group,
    _read_metrics_group,
)


def _write_metrics_aggregates(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("groups")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            MetricsGroup.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_aggregates(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [MetricsGroup.read(r) for _ in range(r.array())]
                r.leave()
                read["groups"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


MetricsAggregates = Message(
    "metrics.Aggregates",
    {
        "groups": (1, list_(MetricsGroup)),
        # on the last part of a page that has more, to a request that gave limit
        "next": (2, str_),
    },
    _write_metrics_aggregates,
    _read_metrics_aggregates,
)


def _write_metrics_compare_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        MetricsQuery.write(w, x)
        n += 1
    if (x := v.get("op")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("window")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("against")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("same_hour")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    if (x := v.get("estimate")) is not None:
        w.uint(6)
        w.bool(x)
        n += 1
    if (x := v.get("skip_nan")) is not None:
        w.uint(7)
        w.bool(x)
        n += 1
    if (x := v.get("by")) is not None:
        w.uint(8)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("without")) is not None:
        w.uint(9)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_metrics_compare_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = MetricsQuery.read(r)
            case 2:
                read["op"] = r.str()
            case 3:
                read["window"] = r.uint()
            case 4:
                read["against"] = r.uint()
            case 5:
                read["same_hour"] = r.bool()
            case 6:
                read["estimate"] = r.bool()
            case 7:
                read["skip_nan"] = r.bool()
            case 8:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["by"] = items0
            case 9:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["without"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# The newest window's aggregate against the median of the windows before it:
# the same hours of each earlier day with sameHour, every window before
# otherwise. The query gives its name and where, and no range; compare
# takes no page, and compareGroups a page of groups with limit and after.
MetricsCompareAsked = Message(
    "metrics.CompareAsked",
    {
        "query": (1, MetricsQuery),
        # as an aggregate's
        "op": (2, str_),
        "window": (3, uint),
        # how far back the windows compared with reach
        "against": (4, uint),
        "same_hour": (5, bool_),
        # a timer's percentile compares its estimate
        "estimate": (6, bool_),
        "skip_nan": (7, bool_),
        # compareGroups': the labels a group keeps, as an aggregate's
        "by": (8, list_(str_)),
        # compareGroups': the labels a group leaves out
        "without": (9, list_(str_)),
    },
    _write_metrics_compare_asked,
    _read_metrics_compare_asked,
)


def _write_metrics_compared(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("value")) is not None:
        w.uint(1)
        w.float(x)
        n += 1
    if (x := v.get("usual")) is not None:
        w.uint(2)
        w.float(x)
        n += 1
    if (x := v.get("ratio")) is not None:
        w.uint(3)
        w.float(x)
        n += 1
    if (x := v.get("samples")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("windows")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_compared(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["value"] = r.float()
            case 2:
                read["usual"] = r.float()
            case 3:
                read["ratio"] = r.float()
            case 4:
                read["samples"] = r.uint()
            case 5:
                read["windows"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What compare found; a value it could not give is none, never zero.
MetricsCompared = Message(
    "metrics.Compared",
    {
        # none when the newest window holds no sample
        "value": (1, float_),
        # the median of the windows before that hold samples
        "usual": (2, float_),
        # value / usual; none when either is none or usual is 0
        "ratio": (3, float_),
        # the newest window's
        "samples": (4, uint),
        # the windows the usual stands on
        "windows": (5, uint),
    },
    _write_metrics_compared,
    _read_metrics_compared,
)


def _write_metrics_compared_group(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.float(x)
        n += 1
    if (x := v.get("usual")) is not None:
        w.uint(4)
        w.float(x)
        n += 1
    if (x := v.get("ratio")) is not None:
        w.uint(5)
        w.float(x)
        n += 1
    if (x := v.get("samples")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("windows")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_compared_group(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 3:
                read["value"] = r.float()
            case 4:
                read["usual"] = r.float()
            case 5:
                read["ratio"] = r.float()
            case 6:
                read["samples"] = r.uint()
            case 7:
                read["windows"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What compareGroups found of one group: its name and the labels by kept,
# and what compare finds of a group.
MetricsComparedGroup = Message(
    "metrics.ComparedGroup",
    {
        "name": (1, str_),
        "labels": (2, names(str_)),
        "value": (3, float_),
        "usual": (4, float_),
        "ratio": (5, float_),
        "samples": (6, uint),
        "windows": (7, uint),
    },
    _write_metrics_compared_group,
    _read_metrics_compared_group,
)


def _write_metrics_compared_groups(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("groups")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            MetricsComparedGroup.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_compared_groups(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [MetricsComparedGroup.read(r) for _ in range(r.array())]
                r.leave()
                read["groups"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A page of compareGroups, or a part of it.
MetricsComparedGroups = Message(
    "metrics.ComparedGroups",
    {
        "groups": (1, list_(MetricsComparedGroup)),
        # on the last part of a page that has more, to a request that gave limit
        "next": (2, str_),
    },
    _write_metrics_compared_groups,
    _read_metrics_compared_groups,
)


def _write_metrics_exceeds(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("limit")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("wanted")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("bound")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_exceeds(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["limit"] = r.str()
            case 2:
                read["wanted"] = r.uint()
            case 3:
                read["bound"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


MetricsExceeds = Message(
    "metrics.Exceeds",
    {
        # store memory
        "limit": (1, str_),
        "wanted": (2, uint),
        "bound": (3, uint),
    },
    _write_metrics_exceeds,
    _read_metrics_exceeds,
)


def _write_metrics_new_series(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("kind")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(3)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("times")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(5)
        w.bin(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_new_series(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["kind"] = r.str()
            case 3:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 4:
                read["times"] = r.bin()
            case 5:
                read["values"] = r.bin()
            case 6:
                read["keep"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A series to write, its samples as two columns.
MetricsNewSeries = Message(
    "metrics.NewSeries",
    {
        "name": (1, str_),
        # gauge, counter or histogram
        "kind": (2, str_),
        "labels": (3, names(str_)),
        # an int64 a sample
        "times": (4, bin_),
        # a float64 a sample
        "values": (5, bin_),
        # how long the name's samples stay: its own, kept in the file
        "keep": (6, uint),
    },
    _write_metrics_new_series,
    _read_metrics_new_series,
)


def _write_metrics_ingest(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("series")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            MetricsNewSeries.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_metrics_ingest(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [MetricsNewSeries.read(r) for _ in range(r.array())]
                r.leave()
                read["series"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Series to write, every one or none.
MetricsIngest = Message(
    "metrics.Ingest",
    {
        "series": (1, list_(MetricsNewSeries)),
    },
    _write_metrics_ingest,
    _read_metrics_ingest,
)


def _write_metrics_replace(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("series")) is not None:
        w.uint(1)
        MetricsNewSeries.write(w, x)
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("to")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_replace(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["series"] = MetricsNewSeries.read(r)
            case 2:
                read["from"] = r.int()
            case 3:
                read["to"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# A gauge's samples of from to to, packed or not, replaced by the series'
# own: a time given takes its value, a time not there before is added, and a
# time the series does not give goes.
MetricsReplace = Message(
    "metrics.Replace",
    {
        "series": (1, MetricsNewSeries),
        "from": (2, int_),
        # excluded
        "to": (3, int_),
    },
    _write_metrics_replace,
    _read_metrics_replace,
)


def _write_metrics_exposition(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("text")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_exposition(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["text"] = r.bin()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 3:
                read["at"] = r.int()
            case 4:
                read["keep"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A text an exporter serves, in Prometheus' format or OpenMetrics', whose
# series the store writes every one or none, each with labels beside its own.
MetricsExposition = Message(
    "metrics.Exposition",
    {
        # UTF-8, read a line at a time, so that an error names its line
        "text": (1, bin_),
        "labels": (2, names(str_)),
        # of a sample the text gives no time; now unless given
        "at": (3, int_),
        # how long each name of the text keeps its samples
        "keep": (4, uint),
    },
    _write_metrics_exposition,
    _read_metrics_exposition,
)


def _write_metrics_upload(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("size")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_upload(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["size"] = r.uint()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 3:
                read["at"] = r.int()
            case 4:
                read["keep"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A text past what one message holds: what metrics.Exposition carries but
# the text, whose bytes follow as the client's DATA, a metrics.Piece each.
MetricsUpload = Message(
    "metrics.Upload",
    {
        # the text's bytes, 32 MiB at most: pieces that come to more or fewer are refused
        "size": (1, uint),
        "labels": (2, names(str_)),
        "at": (3, int_),
        "keep": (4, uint),
    },
    _write_metrics_upload,
    _read_metrics_upload,
)


def _write_metrics_ingest_upload(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("size")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_ingest_upload(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["size"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# An ingest past what one message holds: the bytes of its metrics.Ingest,
# whose pieces follow as the client's DATA, a metrics.Piece each.
MetricsIngestUpload = Message(
    "metrics.IngestUpload",
    {
        # the bytes of its metrics.Ingest, 32 MiB at most: pieces that come to more or fewer are refused
        "size": (1, uint),
    },
    _write_metrics_ingest_upload,
    _read_metrics_ingest_upload,
)


def _write_metrics_piece(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("bytes")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_piece(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["bytes"] = r.bin()
            case _:
                r.skip()
    r.leave()
    return read


# A piece of an uploaded text, cut anywhere.
MetricsPiece = Message(
    "metrics.Piece",
    {
        "bytes": (1, bin_),
    },
    _write_metrics_piece,
    _read_metrics_piece,
)


def _write_metrics_page_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("label")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_page_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["label"] = r.str()
            case 3:
                read["prefix"] = r.str()
            case 4:
                read["after"] = r.str()
            case 5:
                read["limit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A page of names, of a name's labels or of a label's values.
MetricsPageAsked = Message(
    "metrics.PageAsked",
    {
        # the name whose labels, or whose label's values, it lists
        "name": (1, str_),
        # the label whose values it lists
        "label": (2, str_),
        "prefix": (3, str_),
        # a page's next
        "after": (4, str_),
        # 1000 unless given, 10,000 at most
        "limit": (5, uint),
    },
    _write_metrics_page_asked,
    _read_metrics_page_asked,
)


def _write_metrics_name(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("kind")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("series_count")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("unit")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("help")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("retained_from")) is not None:
        w.uint(7)
        w.int(x)
        n += 1
    if (x := v.get("newest")) is not None:
        w.uint(8)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_name(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["kind"] = r.str()
            case 3:
                read["series_count"] = r.uint()
            case 4:
                read["unit"] = r.str()
            case 5:
                read["help"] = r.str()
            case 6:
                read["keep"] = r.uint()
            case 7:
                read["retained_from"] = r.int()
            case 8:
                read["newest"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# A name the store holds samples of.
MetricsName = Message(
    "metrics.Name",
    {
        "name": (1, str_),
        "kind": (2, str_),
        "series_count": (3, uint),
        "unit": (4, str_),
        "help": (5, str_),
        "keep": (6, uint),
        # its oldest sample, or where its keep begins while it holds older
        "retained_from": (7, int_),
        "newest": (8, int_),
    },
    _write_metrics_name,
    _read_metrics_name,
)


def _write_metrics_name_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("names")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            MetricsName.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_name_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [MetricsName.read(r) for _ in range(r.array())]
                r.leave()
                read["names"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


MetricsNamePage = Message(
    "metrics.NamePage",
    {
        "names": (1, list_(MetricsName)),
        # the page after it; the last page has none
        "next": (2, str_),
    },
    _write_metrics_name_page,
    _read_metrics_name_page,
)


def _write_metrics_text_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("texts")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_text_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["texts"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A page of a name's labels, or of a label's values.
MetricsTextPage = Message(
    "metrics.TextPage",
    {
        "texts": (1, list_(str_)),
        "next": (2, str_),
    },
    _write_metrics_text_page,
    _read_metrics_text_page,
)


def _write_metrics_description(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("unit")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("help")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_description(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["unit"] = r.str()
            case 3:
                read["help"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A name's unit and help; empty ones remove them.
MetricsDescription = Message(
    "metrics.Description",
    {
        "name": (1, str_),
        "unit": (2, str_),
        "help": (3, str_),
    },
    _write_metrics_description,
    _read_metrics_description,
)


def _write_metrics_name_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_name_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


MetricsNameAsked = Message(
    "metrics.NameAsked",
    {
        "name": (1, str_),
    },
    _write_metrics_name_asked,
    _read_metrics_name_asked,
)


def _write_metrics_series_named(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    w.close_map(head, n)


def _read_metrics_series_named(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case _:
                r.skip()
    r.leave()
    return read


# One series, by exactly its name and labels.
MetricsSeriesNamed = Message(
    "metrics.SeriesNamed",
    {
        "name": (1, str_),
        "labels": (2, names(str_)),
    },
    _write_metrics_series_named,
    _read_metrics_series_named,
)


def _write_metrics_deleted(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_deleted(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


MetricsDeleted = Message(
    "metrics.Deleted",
    {
        "found": (1, bool_),
    },
    _write_metrics_deleted,
    _read_metrics_deleted,
)


def _write_metrics_damage(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(2)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_damage(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 3:
                read["error"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A series whose bytes no longer read, and what broke.
MetricsDamage = Message(
    "metrics.Damage",
    {
        "name": (1, str_),
        "labels": (2, names(str_)),
        "error": (3, str_),
    },
    _write_metrics_damage,
    _read_metrics_damage,
)


def _write_metrics_damages(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("damages")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            MetricsDamage.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_metrics_damages(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [MetricsDamage.read(r) for _ in range(r.array())]
                r.leave()
                read["damages"] = items0
            case _:
                r.skip()
    r.leave()
    return read


MetricsDamages = Message(
    "metrics.Damages",
    {
        "damages": (1, list_(MetricsDamage)),
    },
    _write_metrics_damages,
    _read_metrics_damages,
)


def _write_metrics_session(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("id")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_session(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["id"] = r.bin()
            case 2:
                read["after"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# An SDK's instruments' stream: its session, sixteen random bytes drawn when
# it opened the store, and the last batch the store answered it, 0 for none.
MetricsSession = Message(
    "metrics.Session",
    {
        "id": (1, bin_),
        "after": (2, uint),
    },
    _write_metrics_session,
    _read_metrics_session,
)


def _write_metrics_instrument(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("number")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("form")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("unit")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("help")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("bounds")) is not None:
        w.uint(7)
        w.array(len(x))
        for item0 in x:
            w.float(item0)
        n += 1
    if (x := v.get("exponential")) is not None:
        w.uint(8)
        w.bool(x)
        n += 1
    if (x := v.get("max_series")) is not None:
        w.uint(9)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_instrument(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["number"] = r.uint()
            case 2:
                read["name"] = r.str()
            case 3:
                read["form"] = r.str()
            case 4:
                read["unit"] = r.str()
            case 5:
                read["help"] = r.str()
            case 6:
                read["keep"] = r.uint()
            case 7:
                items0 = [r.float() for _ in range(r.array())]
                r.leave()
                read["bounds"] = items0
            case 8:
                read["exponential"] = r.bool()
            case 9:
                read["max_series"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# An instrument a batch counts into, by a number the stream gives it.
MetricsInstrument = Message(
    "metrics.Instrument",
    {
        "number": (1, uint),
        "name": (2, str_),
        # counter, gauge, timer or histogram
        "form": (3, str_),
        "unit": (4, str_),
        "help": (5, str_),
        "keep": (6, uint),
        # a timer's or a histogram's upper bounds, ascending
        "bounds": (7, list_(float_)),
        # a timer's spread on the store's grid
        "exponential": (8, bool_),
        # the sets of labels it holds at once, 1 to 2000, 2000 unless given
        "max_series": (9, uint),
    },
    _write_metrics_instrument,
    _read_metrics_instrument,
)


def _write_metrics_set(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("number")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("instrument")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("labels")) is not None:
        w.uint(3)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("overflow")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_set(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["number"] = r.uint()
            case 2:
                read["instrument"] = r.uint()
            case 3:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["labels"] = named0
            case 4:
                read["overflow"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A set of labels of an instrument, by a number the stream gives it, or its
# series of __overflow, where a client counts past the sets it holds.
MetricsSet = Message(
    "metrics.Set",
    {
        "number": (1, uint),
        "instrument": (2, uint),
        "labels": (3, names(str_)),
        "overflow": (4, bool_),
    },
    _write_metrics_set,
    _read_metrics_set,
)


def _write_metrics_change(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("set")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("add")) is not None:
        w.uint(2)
        w.float(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.float(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("sum")) is not None:
        w.uint(5)
        w.float(x)
        n += 1
    if (x := v.get("longest")) is not None:
        w.uint(6)
        w.float(x)
        n += 1
    if (x := v.get("buckets")) is not None:
        w.uint(7)
        w.array(len(x))
        for item0 in x:
            w.uint(item0)
        n += 1
    if (x := v.get("bins")) is not None:
        w.uint(8)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.uint(x[name0])
        n += 1
    w.close_map(head, n)


def _read_metrics_change(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["set"] = r.uint()
            case 2:
                read["add"] = r.float()
            case 3:
                read["value"] = r.float()
            case 4:
                read["count"] = r.uint()
            case 5:
                read["sum"] = r.float()
            case 6:
                read["longest"] = r.float()
            case 7:
                items0 = [r.uint() for _ in range(r.array())]
                r.leave()
                read["buckets"] = items0
            case 8:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.uint()
                r.leave()
                read["bins"] = named0
            case _:
                r.skip()
    r.leave()
    return read


# What a set of labels changed since the batch before: a counter's sum to
# add, a gauge's value, or what a timer or a histogram measured.
MetricsChange = Message(
    "metrics.Change",
    {
        "set": (1, uint),
        "add": (2, float_),
        "value": (3, float_),
        "count": (4, uint),
        "sum": (5, float_),
        "longest": (6, float_),
        # each bound's own count, +Inf last
        "buckets": (7, list_(uint)),
        # each interval of the grid's count, by its label: 3:13, zero
        "bins": (8, names(uint)),
    },
    _write_metrics_change,
    _read_metrics_change,
)


def _write_metrics_batch(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("number")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("instruments")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            MetricsInstrument.write(w, item0)
        n += 1
    if (x := v.get("sets")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            MetricsSet.write(w, item0)
        n += 1
    if (x := v.get("changes")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            MetricsChange.write(w, item0)
        n += 1
    if (x := v.get("flush")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_batch(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["number"] = r.uint()
            case 2:
                items0 = [MetricsInstrument.read(r) for _ in range(r.array())]
                r.leave()
                read["instruments"] = items0
            case 3:
                items0 = [MetricsSet.read(r) for _ in range(r.array())]
                r.leave()
                read["sets"] = items0
            case 4:
                items0 = [MetricsChange.read(r) for _ in range(r.array())]
                r.leave()
                read["changes"] = items0
            case 5:
                read["flush"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A batch of an SDK's changes, numbered from 1 in its session, with the
# instruments and the sets of labels it names that the stream has not
# declared yet.
MetricsBatch = Message(
    "metrics.Batch",
    {
        "number": (1, uint),
        "instruments": (2, list_(MetricsInstrument)),
        "sets": (3, list_(MetricsSet)),
        "changes": (4, list_(MetricsChange)),
        # the store writes its totals before it answers
        "flush": (5, bool_),
    },
    _write_metrics_batch,
    _read_metrics_batch,
)


def _write_metrics_refused(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("instrument")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_metrics_refused(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["instrument"] = r.uint()
            case 2:
                read["error"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# An instrument the store refused, by the stream's number for it.
MetricsRefused = Message(
    "metrics.Refused",
    {
        "instrument": (1, uint),
        "error": (2, str_),
    },
    _write_metrics_refused,
    _read_metrics_refused,
)


def _write_metrics_ack(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("applied")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("known")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    if (x := v.get("refused")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            MetricsRefused.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_metrics_ack(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["applied"] = r.uint()
            case 2:
                read["known"] = r.bool()
            case 3:
                items0 = [MetricsRefused.read(r) for _ in range(r.array())]
                r.leave()
                read["refused"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# The store's answer: the last batch of the session it applied, and whether
# it knew the session; the stream's RESPONSE says it first.
MetricsAck = Message(
    "metrics.Ack",
    {
        "applied": (1, uint),
        "known": (2, bool_),
        "refused": (3, list_(MetricsRefused)),
    },
    _write_metrics_ack,
    _read_metrics_ack,
)


def _write_records_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("stream")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("database")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["stream"] = r.str()
            case 2:
                read["keep"] = r.uint()
            case 3:
                read["database"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a stream of events by name, made with its first event. Opened
# through a database, the stream is records.db's all the same, and its
# appends inside the database's transactions and batches are kept in the
# database's file until they commit, then written to the stream before the
# transaction or the batch answers.
RecordsOpen = Message(
    "records.Open",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "stream": (1, str_),
        # how long it keeps its events: its own, kept in the file
        "keep": (2, uint),
        # a database's handle: its appends join its transactions and batches; none when absent
        "database": (3, uint),
    },
    _write_records_open,
    _read_records_open,
)


def _write_records_new_event(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("level")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("message")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("fields")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("context")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("trace_id")) is not None:
        w.uint(7)
        w.bin(x)
        n += 1
    if (x := v.get("span_id")) is not None:
        w.uint(8)
        w.bin(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(9)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_new_event(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["at"] = r.int()
            case 3:
                read["level"] = r.int()
            case 4:
                read["message"] = r.str()
            case 5:
                read["fields"] = r.str()
            case 6:
                read["context"] = r.str()
            case 7:
                read["trace_id"] = r.bin()
            case 8:
                read["span_id"] = r.bin()
            case 9:
                read["id"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# An event to write.
RecordsNewEvent = Message(
    "records.NewEvent",
    {
        "name": (1, str_),
        # the store's clock's now unless given
        "at": (2, int_),
        # -4 debug, 0 info, 4 warn, 8 error, between them as slog counts
        "level": (3, int_),
        "message": (4, str_),
        # an object
        "fields": (5, str_),
        # an object
        "context": (6, str_),
        # 16 bytes
        "trace_id": (7, bin_),
        # 8 bytes
        "span_id": (8, bin_),
        # 1 to 128 bytes: an event of an id its stream holds is written as nothing
        "id": (9, str_),
    },
    _write_records_new_event,
    _read_records_new_event,
)


def _write_records_append(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("events")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            RecordsNewEvent.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_append(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [RecordsNewEvent.read(r) for _ in range(r.array())]
                r.leave()
                read["events"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Events to write to a stream, all of them or none.
RecordsAppend = Message(
    "records.Append",
    {
        "handle": (1, uint),
        "events": (2, list_(RecordsNewEvent)),
    },
    _write_records_append,
    _read_records_append,
)


def _write_records_appended(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("held")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_appended(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["held"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What an append wrote: none of an event whose id its stream held, or an
# earlier event of the append held.
RecordsAppended = Message(
    "records.Appended",
    {
        # the events written as nothing
        "held": (1, uint),
    },
    _write_records_appended,
    _read_records_appended,
)


def _write_records_event(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("at")) is not None:
        w.uint(1)
        w.int(x)
        n += 1
    if (x := v.get("stream")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("level")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("message")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("fields")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("context")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    if (x := v.get("trace_id")) is not None:
        w.uint(8)
        w.bin(x)
        n += 1
    if (x := v.get("span_id")) is not None:
        w.uint(9)
        w.bin(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(10)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_event(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["at"] = r.int()
            case 2:
                read["stream"] = r.str()
            case 3:
                read["name"] = r.str()
            case 4:
                read["level"] = r.int()
            case 5:
                read["message"] = r.str()
            case 6:
                read["fields"] = r.str()
            case 7:
                read["context"] = r.str()
            case 8:
                read["trace_id"] = r.bin()
            case 9:
                read["span_id"] = r.bin()
            case 10:
                read["id"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# An event as a read gives it.
RecordsEvent = Message(
    "records.Event",
    {
        "at": (1, int_),
        "stream": (2, str_),
        "name": (3, str_),
        "level": (4, int_),
        "message": (5, str_),
        # an object; none when it has no field
        "fields": (6, str_),
        "context": (7, str_),
        "trace_id": (8, bin_),
        "span_id": (9, bin_),
        "id": (10, str_),
    },
    _write_records_event,
    _read_records_event,
)


def _write_records_condition(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("values")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("not")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("statement")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_condition(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 2:
                read["not"] = r.bool()
            case 3:
                read["prefix"] = r.str()
            case 4:
                read["statement"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What a key's value must be: one of values, each the JSON it is written
# as; none of them with not, the key absent too; or a text that starts with
# prefix. A statement of the query's, by its place, stands for the values
# its one column gives, read once as the read starts.
RecordsCondition = Message(
    "records.Condition",
    {
        "values": (1, list_(str_)),
        "not": (2, bool_),
        "prefix": (3, str_),
        # in place of values: its place among the query's statements
        "statement": (4, uint),
    },
    _write_records_condition,
    _read_records_condition,
)


def _write_records_statement(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("database")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("text")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_statement(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["database"] = r.uint()
            case 2:
                read["text"] = r.str()
            case 3:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A statement of a database this connection opened, whose one column gives
# the values a condition keeps to, as sql.Statement's text and values.
RecordsStatement = Message(
    "records.Statement",
    {
        # a database's handle
        "database": (1, uint),
        "text": (2, str_),
        "values": (3, list_(sql_value)),
    },
    _write_records_statement,
    _read_records_statement,
)


def _write_records_query(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("since")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("to")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("streams")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("names")) is not None:
        w.uint(6)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("min_level")) is not None:
        w.uint(7)
        w.int(x)
        n += 1
    if (x := v.get("trace_id")) is not None:
        w.uint(8)
        w.bin(x)
        n += 1
    if (x := v.get("where")) is not None:
        w.uint(9)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("search")) is not None:
        w.uint(10)
        w.str(x)
        n += 1
    if (x := v.get("newest")) is not None:
        w.uint(11)
        w.bool(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(12)
        w.uint(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(13)
        w.str(x)
        n += 1
    if (x := v.get("conditions")) is not None:
        w.uint(14)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            RecordsCondition.write(w, x[name0])
        n += 1
    if (x := v.get("statements")) is not None:
        w.uint(15)
        w.array(len(x))
        for item0 in x:
            RecordsStatement.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_query(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["since"] = r.uint()
            case 3:
                read["from"] = r.int()
            case 4:
                read["to"] = r.int()
            case 5:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["streams"] = items0
            case 6:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["names"] = items0
            case 7:
                read["min_level"] = r.int()
            case 8:
                read["trace_id"] = r.bin()
            case 9:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["where"] = named0
            case 10:
                read["search"] = r.str()
            case 11:
                read["newest"] = r.bool()
            case 12:
                read["limit"] = r.uint()
            case 13:
                read["after"] = r.str()
            case 14:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = RecordsCondition.read(r)
                r.leave()
                read["conditions"] = named0
            case 15:
                items0 = [RecordsStatement.read(r) for _ in range(r.array())]
                r.leave()
                read["statements"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What a read finds: each condition given holds. A key of where is found
# by its value itself, as a client older than conditions meant it; a key of
# conditions by its condition, and a key is in one of them at most.
RecordsQuery = Message(
    "records.Query",
    {
        # the stream opened as it; every stream without one
        "handle": (1, uint),
        # the span before now; or from and to
        "since": (2, uint),
        "from": (3, int_),
        "to": (4, int_),
        "streams": (5, list_(str_)),
        "names": (6, list_(str_)),
        "min_level": (7, int_),
        "trace_id": (8, bin_),
        # each key with this value itself, in fields or in context
        "where": (9, names(str_)),
        "search": (10, str_),
        "newest": (11, bool_),
        # a page's events, top's values, fieldNames' keys
        "limit": (12, uint),
        # a page's next
        "after": (13, str_),
        "conditions": (14, names(RecordsCondition)),
        # what a condition's statement names, by its place
        "statements": (15, list_(RecordsStatement)),
    },
    _write_records_query,
    _read_records_query,
)


def _write_records_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("events")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsEvent.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsEvent.read(r) for _ in range(r.array())]
                r.leave()
                read["events"] = items0
            case 2:
                read["next"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


RecordsPage = Message(
    "records.Page",
    {
        "events": (1, list_(RecordsEvent)),
        # the page after it; the last page has none
        "next": (2, str_),
    },
    _write_records_page,
    _read_records_page,
)


def _write_records_count(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("count")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_count(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["count"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The events a count found, or a delete deleted: a delete takes a query
# with a where and no search, newest, limit or after.
RecordsCount = Message(
    "records.Count",
    {
        "count": (1, uint),
    },
    _write_records_count,
    _read_records_count,
)


def _write_records_top_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        RecordsQuery.write(w, x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_top_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = RecordsQuery.read(r)
            case 2:
                read["key"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A key's most frequent values among what a query finds.
RecordsTopAsked = Message(
    "records.TopAsked",
    {
        "query": (1, RecordsQuery),
        # a field's or a context's, or stream, name, level or message
        "key": (2, str_),
    },
    _write_records_top_asked,
    _read_records_top_asked,
)


def _write_records_top(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("value")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_top(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["value"] = r.str()
            case 2:
                read["count"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


RecordsTop = Message(
    "records.Top",
    {
        "value": (1, str_),
        "count": (2, uint),
    },
    _write_records_top,
    _read_records_top,
)


def _write_records_tops(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("values")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsTop.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_tops(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsTop.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsTops = Message(
    "records.Tops",
    {
        "values": (1, list_(RecordsTop)),
    },
    _write_records_tops,
    _read_records_tops,
)


def _write_records_largest_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        RecordsQuery.write(w, x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_largest_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = RecordsQuery.read(r)
            case 2:
                read["key"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# The events whose value at key is a number, the largest first, as many as
# the query's limit: ten unless it says, 1000 at most.
RecordsLargestAsked = Message(
    "records.LargestAsked",
    {
        "query": (1, RecordsQuery),
        # a field's, else a context's
        "key": (2, str_),
    },
    _write_records_largest_asked,
    _read_records_largest_asked,
)


def _write_records_events(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("events")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsEvent.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_events(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsEvent.read(r) for _ in range(r.array())]
                r.leave()
                read["events"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsEvents = Message(
    "records.Events",
    {
        "events": (1, list_(RecordsEvent)),
    },
    _write_records_events,
    _read_records_events,
)


def _write_records_percents(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("percents")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.float(item0)
        n += 1
    w.close_map(head, n)


def _read_records_percents(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.float() for _ in range(r.array())]
                r.leave()
                read["percents"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# The percentiles asked of a field, each above 0 and at most 100.
RecordsPercents = Message(
    "records.Percents",
    {
        "percents": (1, list_(float_)),
    },
    _write_records_percents,
    _read_records_percents,
)


def _write_records_percentile(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("percent")) is not None:
        w.uint(1)
        w.float(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_percentile(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["percent"] = r.float()
            case 2:
                read["value"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A percentile of a field's numbers in a row: the number at its nearest rank
# among them, a JSON number, an integer's exact.
RecordsPercentile = Message(
    "records.Percentile",
    {
        "percent": (1, float_),
        "value": (2, str_),
    },
    _write_records_percentile,
    _read_records_percentile,
)


def _write_records_percentiles(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("percentiles")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsPercentile.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_percentiles(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsPercentile.read(r) for _ in range(r.array())]
                r.leave()
                read["percentiles"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A field's percentiles in a row, in the order they were asked.
RecordsPercentiles = Message(
    "records.Percentiles",
    {
        "percentiles": (1, list_(RecordsPercentile)),
    },
    _write_records_percentiles,
    _read_records_percentiles,
)


def _write_records_stats(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("samples")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("sum")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("min")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("max")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("avg")) is not None:
        w.uint(5)
        w.float(x)
        n += 1
    w.close_map(head, n)


def _read_records_stats(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["samples"] = r.uint()
            case 2:
                read["sum"] = r.str()
            case 3:
                read["min"] = r.str()
            case 4:
                read["max"] = r.str()
            case 5:
                read["avg"] = r.float()
            case _:
                r.skip()
    r.leave()
    return read


# A field's numbers in a row: a sum, a min and a max are JSON numbers, an
# integer's exact.
RecordsStats = Message(
    "records.Stats",
    {
        "samples": (1, uint),
        "sum": (2, str_),
        "min": (3, str_),
        "max": (4, str_),
        "avg": (5, float_),
    },
    _write_records_stats,
    _read_records_stats,
)


def _write_records_row(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("at")) is not None:
        w.uint(1)
        w.int(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("by")) is not None:
        w.uint(3)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("stats")) is not None:
        w.uint(4)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            RecordsStats.write(w, x[name0])
        n += 1
    if (x := v.get("distinct")) is not None:
        w.uint(5)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.uint(x[name0])
        n += 1
    if (x := v.get("date")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("percentiles")) is not None:
        w.uint(7)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            RecordsPercentiles.write(w, x[name0])
        n += 1
    w.close_map(head, n)


def _read_records_row(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["at"] = r.int()
            case 2:
                read["count"] = r.uint()
            case 3:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["by"] = named0
            case 4:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = RecordsStats.read(r)
                r.leave()
                read["stats"] = named0
            case 5:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.uint()
                r.leave()
                read["distinct"] = named0
            case 6:
                read["date"] = r.str()
            case 7:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = RecordsPercentiles.read(r)
                r.leave()
                read["percentiles"] = named0
            case _:
                r.skip()
    r.leave()
    return read


RecordsRow = Message(
    "records.Row",
    {
        # where the row's span begins, counted from 1970
        "at": (1, int_),
        "count": (2, uint),
        "by": (3, names(str_)),
        "stats": (4, names(RecordsStats)),
        "distinct": (5, names(uint)),
        # a calendar's row: the local date its span begins on, 2026-11-19
        "date": (6, str_),
        "percentiles": (7, names(RecordsPercentiles)),
    },
    _write_records_row,
    _read_records_row,
)


def _write_records_rows(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("rows")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsRow.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_rows(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsRow.read(r) for _ in range(r.array())]
                r.leave()
                read["rows"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsRows = Message(
    "records.Rows",
    {
        "rows": (1, list_(RecordsRow)),
    },
    _write_records_rows,
    _read_records_rows,
)


def _write_records_sessions_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        RecordsQuery.write(w, x)
        n += 1
    if (x := v.get("by")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("gap")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("max")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("first_sessions")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("max_events")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_sessions_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = RecordsQuery.read(r)
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["by"] = items0
            case 3:
                read["gap"] = r.uint()
            case 4:
                read["max"] = r.uint()
            case 5:
                read["first_sessions"] = r.uint()
            case 6:
                read["max_events"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The events a query finds cut into sessions: those of one value of each key
# of by, each within gap of the one before. The query takes no newest, limit
# or after; the answer is whole, held of the store's memory.
RecordsSessionsAsked = Message(
    "records.SessionsAsked",
    {
        "query": (1, RecordsQuery),
        # fields', contexts', or stream, name or level
        "by": (2, list_(str_)),
        # a pause past it begins the next session
        "gap": (3, uint),
        # a session ends this long after its first event, pause or none
        "max": (4, uint),
        # each value's first sessions alone, its later events passed over
        "first_sessions": (5, uint),
        # the first events each session keeps, 1000 at most
        "max_events": (6, uint),
    },
    _write_records_sessions_asked,
    _read_records_sessions_asked,
)


def _write_records_session(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("by")) is not None:
        w.uint(1)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("to")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("events")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            RecordsEvent.write(w, item0)
        n += 1
    if (x := v.get("partial")) is not None:
        w.uint(6)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_records_session(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["by"] = named0
            case 2:
                read["from"] = r.int()
            case 3:
                read["to"] = r.int()
            case 4:
                read["count"] = r.uint()
            case 5:
                items0 = [RecordsEvent.read(r) for _ in range(r.array())]
                r.leave()
                read["events"] = items0
            case 6:
                read["partial"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


RecordsSession = Message(
    "records.Session",
    {
        "by": (1, names(str_)),
        # its first event's time
        "from": (2, int_),
        # its last event's
        "to": (3, int_),
        # every event of it, however few it keeps
        "count": (4, uint),
        "events": (5, list_(RecordsEvent)),
        # its first event within gap of the range's start, or its last of its end
        "partial": (6, bool_),
    },
    _write_records_session,
    _read_records_session,
)


def _write_records_sessions(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("sessions")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsSession.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_sessions(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsSession.read(r) for _ in range(r.array())]
                r.leave()
                read["sessions"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsSessions = Message(
    "records.Sessions",
    {
        "sessions": (1, list_(RecordsSession)),
    },
    _write_records_sessions,
    _read_records_sessions,
)


def _write_records_stream(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("retained_from")) is not None:
        w.uint(3)
        w.int(x)
        n += 1
    if (x := v.get("newest")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_records_stream(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["keep"] = r.uint()
            case 3:
                read["retained_from"] = r.int()
            case 4:
                read["newest"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


RecordsStream = Message(
    "records.Stream",
    {
        "name": (1, str_),
        "keep": (2, uint),
        # its oldest event, or where its keep begins while it holds older
        "retained_from": (3, int_),
        "newest": (4, int_),
    },
    _write_records_stream,
    _read_records_stream,
)


def _write_records_streams(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("streams")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsStream.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_streams(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsStream.read(r) for _ in range(r.array())]
                r.leave()
                read["streams"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsStreams = Message(
    "records.Streams",
    {
        "streams": (1, list_(RecordsStream)),
    },
    _write_records_streams,
    _read_records_streams,
)


def _write_records_fields_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("stream")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_fields_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["stream"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# What the events of a stream carry, counted as they are packed and from
# what waits, none of it read from a packed event.
RecordsFieldsAsked = Message(
    "records.FieldsAsked",
    {
        "stream": (1, str_),
    },
    _write_records_fields_asked,
    _read_records_fields_asked,
)


def _write_records_name_count(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_name_count(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["count"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


RecordsNameCount = Message(
    "records.NameCount",
    {
        "name": (1, str_),
        "count": (2, uint),
    },
    _write_records_name_count,
    _read_records_name_count,
)


def _write_records_field_info(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("kinds")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("count")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_field_info(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["kinds"] = items0
            case 3:
                read["count"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A key of a stream's events' fields or contexts.
RecordsFieldInfo = Message(
    "records.FieldInfo",
    {
        "name": (1, str_),
        # float, integer, text, bool, object, list or null, in that order
        "kinds": (2, list_(str_)),
        # the events that carry it
        "count": (3, uint),
    },
    _write_records_field_info,
    _read_records_field_info,
)


def _write_records_stream_fields(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("event_names")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsNameCount.write(w, item0)
        n += 1
    if (x := v.get("fields")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            RecordsFieldInfo.write(w, item0)
        n += 1
    if (x := v.get("context")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            RecordsFieldInfo.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_stream_fields(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsNameCount.read(r) for _ in range(r.array())]
                r.leave()
                read["event_names"] = items0
            case 2:
                items0 = [RecordsFieldInfo.read(r) for _ in range(r.array())]
                r.leave()
                read["fields"] = items0
            case 3:
                items0 = [RecordsFieldInfo.read(r) for _ in range(r.array())]
                r.leave()
                read["context"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsStreamFields = Message(
    "records.StreamFields",
    {
        "event_names": (1, list_(RecordsNameCount)),
        "fields": (2, list_(RecordsFieldInfo)),
        "context": (3, list_(RecordsFieldInfo)),
    },
    _write_records_stream_fields,
    _read_records_stream_fields,
)


def _write_records_field_names_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        RecordsQuery.write(w, x)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_field_names_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = RecordsQuery.read(r)
            case 2:
                read["prefix"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# The keys the events a query finds hold, sorted.
RecordsFieldNamesAsked = Message(
    "records.FieldNamesAsked",
    {
        "query": (1, RecordsQuery),
        "prefix": (2, str_),
    },
    _write_records_field_names_asked,
    _read_records_field_names_asked,
)


def _write_records_names(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("names")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_records_names(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["names"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsNames = Message(
    "records.Names",
    {
        "names": (1, list_(str_)),
    },
    _write_records_names,
    _read_records_names,
)


def _write_records_poll_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("cursor")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_poll_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["cursor"] = r.str()
            case 2:
                read["limit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Every packed event once, a batch a call, from a cursor the program keeps.
RecordsPollAsked = Message(
    "records.PollAsked",
    {
        # the oldest event kept without one
        "cursor": (1, str_),
        # 1000 unless given
        "limit": (2, uint),
    },
    _write_records_poll_asked,
    _read_records_poll_asked,
)


def _write_records_batch(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("events")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsEvent.write(w, item0)
        n += 1
    if (x := v.get("cursor")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("expired")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_batch(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsEvent.read(r) for _ in range(r.array())]
                r.leave()
                read["events"] = items0
            case 2:
                read["cursor"] = r.str()
            case 3:
                read["expired"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


RecordsBatch = Message(
    "records.Batch",
    {
        "events": (1, list_(RecordsEvent)),
        "cursor": (2, str_),
        # the events keep removed before the cursor reached them
        "expired": (3, uint),
    },
    _write_records_batch,
    _read_records_batch,
)


def _write_records_tail_batch(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("events")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsEvent.write(w, item0)
        n += 1
    if (x := v.get("missed")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_tail_batch(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsEvent.read(r) for _ in range(r.array())]
                r.leave()
                read["events"] = items0
            case 2:
                read["missed"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A tail's batch: the events appended since the last that its query finds,
# and how many left the store's hold before the tail read them.
RecordsTailBatch = Message(
    "records.TailBatch",
    {
        "events": (1, list_(RecordsEvent)),
        "missed": (2, uint),
    },
    _write_records_tail_batch,
    _read_records_tail_batch,
)


def _write_records_piece(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("bytes")) is not None:
        w.uint(1)
        w.bin(x)
        n += 1
    w.close_map(head, n)


def _read_records_piece(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["bytes"] = r.bin()
            case _:
                r.skip()
    r.leave()
    return read


# A piece of another program's output, cut anywhere.
RecordsPiece = Message(
    "records.Piece",
    {
        "bytes": (1, bin_),
    },
    _write_records_piece,
    _read_records_piece,
)


def _write_records_dropped(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("dropped")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_records_dropped(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["dropped"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# What a writer of lines dropped: lines past its buffer, longer than an
# event holds, or refused by the file.
RecordsDropped = Message(
    "records.Dropped",
    {
        "dropped": (1, uint),
    },
    _write_records_dropped,
    _read_records_dropped,
)


def _write_records_damage(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("part")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("stream")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("first")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("last")) is not None:
        w.uint(5)
        w.int(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_records_damage(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["part"] = r.str()
            case 2:
                read["id"] = r.uint()
            case 3:
                read["stream"] = r.str()
            case 4:
                read["first"] = r.int()
            case 5:
                read["last"] = r.int()
            case 6:
                read["error"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A head row or a segment that no longer reads, as damaged lists it and drop
# takes it: a head row holds events not packed yet, a segment packed ones.
RecordsDamage = Message(
    "records.Damage",
    {
        # head row or segment
        "part": (1, str_),
        "id": (2, uint),
        "stream": (3, str_),
        # its events' oldest time
        "first": (4, int_),
        "last": (5, int_),
        # what broke
        "error": (6, str_),
    },
    _write_records_damage,
    _read_records_damage,
)


def _write_records_damages(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("damages")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            RecordsDamage.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_records_damages(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [RecordsDamage.read(r) for _ in range(r.array())]
                r.leave()
                read["damages"] = items0
            case _:
                r.skip()
    r.leave()
    return read


RecordsDamages = Message(
    "records.Damages",
    {
        "damages": (1, list_(RecordsDamage)),
    },
    _write_records_damages,
    _read_records_damages,
)


def _write_search_field(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("path")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("weight")) is not None:
        w.uint(2)
        w.float(x)
        n += 1
    w.close_map(head, n)


def _read_search_field(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["path"] = r.str()
            case 2:
                read["weight"] = r.float()
            case _:
                r.skip()
    r.leave()
    return read


# A field a search reads, by its path into the document, and what a word
# found there weighs.
SearchField = Message(
    "search.Field",
    {
        "path": (1, str_),
        # above 0, at most 1000
        "weight": (2, float_),
    },
    _write_search_field,
    _read_search_field,
)


def _write_search_set(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("vector")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    if (x := v.get("no_vector")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    if (x := v.get("aliases")) is not None:
        w.uint(6)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    w.close_map(head, n)


def _read_search_set(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["id"] = r.str()
            case 3:
                read["value"] = r.str()
            case 4:
                read["vector"] = r.bin()
            case 5:
                read["no_vector"] = r.bool()
            case 6:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["aliases"] = named0
            case _:
                r.skip()
    r.leave()
    return read


# A document set by its id, replacing it whole.
SearchSet = Message(
    "search.Set",
    {
        "handle": (1, uint),
        # 1 to 1024 bytes
        "id": (2, str_),
        # 1 MiB at most
        "value": (3, str_),
        # four bytes a dimension, little-endian floats
        "vector": (4, bin_),
        # the document has no vector, on an index with vectors
        "no_vector": (5, bool_),
        # each alias, one word, with the path of the field whose text it stands for
        "aliases": (6, names(str_)),
    },
    _write_search_set,
    _read_search_set,
)


def _write_search_document(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("id")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("vector")) is not None:
        w.uint(3)
        w.bin(x)
        n += 1
    if (x := v.get("no_vector")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("aliases")) is not None:
        w.uint(5)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    w.close_map(head, n)


def _read_search_document(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["id"] = r.str()
            case 2:
                read["value"] = r.str()
            case 3:
                read["vector"] = r.bin()
            case 4:
                read["no_vector"] = r.bool()
            case 5:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["aliases"] = named0
            case _:
                r.skip()
    r.leave()
    return read


SearchDocument = Message(
    "search.Document",
    {
        "id": (1, str_),
        "value": (2, str_),
        "vector": (3, bin_),
        "no_vector": (4, bool_),
        "aliases": (5, names(str_)),
    },
    _write_search_document,
    _read_search_document,
)


def _write_search_key(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("id")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_search_key(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["id"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


SearchKey = Message(
    "search.Key",
    {
        "handle": (1, uint),
        "id": (2, str_),
    },
    _write_search_key,
    _read_search_key,
)


def _write_search_deleted(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("deleted")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_search_deleted(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["deleted"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


SearchDeleted = Message(
    "search.Deleted",
    {
        "deleted": (1, bool_),
    },
    _write_search_deleted,
    _read_search_deleted,
)


def _write_search_got(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("found")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_search_got(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["found"] = r.bool()
            case 2:
                read["value"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


SearchGot = Message(
    "search.Got",
    {
        "found": (1, bool_),
        "value": (2, str_),
    },
    _write_search_got,
    _read_search_got,
)


def _write_search_cut(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("field")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("around")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("unit")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_search_cut(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["field"] = r.str()
            case 2:
                read["around"] = r.uint()
            case 3:
                read["unit"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# The snippet a search cuts of each hit: of which field, a path as the
# index's fields name it, how many characters on each side of the field's
# first match, and what its marks count, as a query's matches do.
SearchCut = Message(
    "search.Cut",
    {
        "field": (1, str_),
        # 1 to 1000; 80 when absent
        "around": (2, uint),
        # utf8, utf16 or chars
        "unit": (3, str_),
    },
    _write_search_cut,
    _read_search_cut,
)


def _write_search_statement(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("text")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_search_statement(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["text"] = r.str()
            case 2:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A statement of a table's index's database whose rows give one column, as
# sql.Statement's text and values: a where keeps to the values it gives.
SearchStatement = Message(
    "search.Statement",
    {
        "text": (1, str_),
        "values": (2, list_(sql_value)),
    },
    _write_search_statement,
    _read_search_statement,
)


def _write_search_mark(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("start")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("end")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_search_mark(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["start"] = r.uint()
            case 2:
                read["end"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


SearchMark = Message(
    "search.Mark",
    {
        "start": (1, uint),
        "end": (2, uint),
    },
    _write_search_mark,
    _read_search_mark,
)


def _write_search_match(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("field")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("item")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("start")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("end")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("word")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_search_match(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["field"] = r.str()
            case 2:
                read["item"] = r.uint()
            case 3:
                read["start"] = r.uint()
            case 4:
                read["end"] = r.uint()
            case 5:
                read["word"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Where a search's word matched a hit: a range of a field's text, or of a
# string of a field that holds a list, counted in the unit the query asked:
# bytes of UTF-8, units of UTF-16 or code points. The whole word for a word
# found as written, by its stem, in another form or once corrected; the
# letters typed for a word a prefix began.
SearchMatch = Message(
    "search.Match",
    {
        # the field's path or the table's column; empty for a document that is its own text
        "field": (1, str_),
        # the string's place in a field that holds a list
        "item": (2, uint),
        "start": (3, uint),
        "end": (4, uint),
        # the query's word, as its text wrote it
        "word": (5, str_),
    },
    _write_search_match,
    _read_search_match,
)


def _write_search_total(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("count")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("at_least")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_search_total(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["count"] = r.uint()
            case 2:
                read["at_least"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# How many documents a search finds, under its where and whatever its offset
# and limit: exactly up to 10,000, and past it 10,000 and atLeast.
SearchTotal = Message(
    "search.Total",
    {
        "count": (1, uint),
        "at_least": (2, bool_),
    },
    _write_search_total,
    _read_search_total,
)


def _write_search_status(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("state")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("done")) is not None:
        w.uint(2)
        w.float(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_search_status(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["state"] = r.str()
            case 2:
                read["done"] = r.float()
            case 3:
                read["error"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Where an index stands: ready, rebuilding and how far, or failed and why.
SearchStatus = Message(
    "search.Status",
    {
        # ready, rebuilding or failed
        "state": (1, str_),
        # the share a rebuild has read
        "done": (2, float_),
        # why a rebuild failed
        "error": (3, str_),
    },
    _write_search_status,
    _read_search_status,
)


def _write_search_name(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("database")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_search_name(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["database"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


SearchName = Message(
    "search.Name",
    {
        "name": (1, str_),
        # a database's handle, for a table's index
        "database": (2, uint),
    },
    _write_search_name,
    _read_search_name,
)


def _write_search_dropped(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("dropped")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_search_dropped(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["dropped"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


SearchDropped = Message(
    "search.Dropped",
    {
        "dropped": (1, bool_),
    },
    _write_search_dropped,
    _read_search_dropped,
)


def _write_search_index(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("documents")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("vectors")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("opened")) is not None:
        w.uint(4)
        w.int(x)
        n += 1
    if (x := v.get("state")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("done")) is not None:
        w.uint(6)
        w.float(x)
        n += 1
    if (x := v.get("error")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_search_index(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["documents"] = r.uint()
            case 3:
                read["vectors"] = r.uint()
            case 4:
                read["opened"] = r.int()
            case 5:
                read["state"] = r.str()
            case 6:
                read["done"] = r.float()
            case 7:
                read["error"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# An index as the store's search.db holds it.
SearchIndex = Message(
    "search.Index",
    {
        "name": (1, str_),
        "documents": (2, uint),
        "vectors": (3, uint),
        # when a program last opened it
        "opened": (4, int_),
        "state": (5, str_),
        "done": (6, float_),
        "error": (7, str_),
    },
    _write_search_index,
    _read_search_index,
)


def _write_search_listed(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("indexes")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SearchIndex.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_search_listed(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SearchIndex.read(r) for _ in range(r.array())]
                r.leave()
                read["indexes"] = items0
            case _:
                r.skip()
    r.leave()
    return read


SearchListed = Message(
    "search.Listed",
    {
        "indexes": (1, list_(SearchIndex)),
    },
    _write_search_listed,
    _read_search_listed,
)


def _write_search_merged(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("group")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("hit")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_search_merged(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["group"] = r.uint()
            case 2:
                read["hit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A hit of merged, by its group's place and its own place in that group's hits.
SearchMerged = Message(
    "search.Merged",
    {
        "group": (1, uint),
        "hit": (2, uint),
    },
    _write_search_merged,
    _read_search_merged,
)


def _write_server_clock(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("at")) is not None:
        w.uint(1)
        w.int(x)
        n += 1
    if (x := v.get("advance")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_server_clock(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["at"] = r.int()
            case 2:
                read["advance"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A private server's clock: a time to set it to, a span to move it forward by,
# or neither to read it. The answer is the time it reads once moved.
ServerClock = Message(
    "server.Clock",
    {
        "at": (1, int_),
        "advance": (2, uint),
    },
    _write_server_clock,
    _read_server_clock,
)


def _write_sql_migration(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("sql")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_migration(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["sql"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A migration as its file has it: the name that numbers it, and its SQL.
SqlMigration = Message(
    "sql.Migration",
    {
        # 0001_notes.sql
        "name": (1, str_),
        "sql": (2, str_),
    },
    _write_sql_migration,
    _read_sql_migration,
)


def _write_sql_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("migrations")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SqlMigration.write(w, item0)
        n += 1
    if (x := v.get("durability")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("backup")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("fork")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    if (x := v.get("migration_copies")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                items0 = [SqlMigration.read(r) for _ in range(r.array())]
                r.leave()
                read["migrations"] = items0
            case 3:
                read["durability"] = r.str()
            case 4:
                read["backup"] = r.bool()
            case 5:
                read["fork"] = r.bool()
            case 6:
                read["migration_copies"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a database. Migrations, when given, are applied and checked; without
# them the file opens as it is. One that backups leave out lies in local/
# rather than sql/, and a name whose file lies in the other folder is invalid.
SqlOpen = Message(
    "sql.Open",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (1, str_),
        "migrations": (2, list_(SqlMigration)),
        # full or os: how far its commits go before they return; the store's own when absent
        "durability": (3, str_),
        # false: no backup takes it, nor any node; true when absent
        "backup": (4, bool_),
        # a fork a client made, opened again after its connection was lost: one that is gone is not_found rather than
        # made
        "fork": (5, bool_),
        # a copy of the file is kept from before migrations that shipped are applied, and of those the newest so many;
        # none when absent
        "migration_copies": (6, uint),
    },
    _write_sql_open,
    _read_sql_open,
)


def _write_sql_text(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("text")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("method")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("body")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    w.close_map(head, n)


def _read_sql_text(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["text"] = r.str()
            case 2:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 3:
                read["method"] = r.uint()
            case 4:
                read["body"] = r.bin()
            case _:
                r.skip()
    r.leave()
    return read


# A statement's text and the values of its ?s, in order. In a batch it may
# be a call of another engine instead, with its request in body and no
# text, which commits with the batch's rows: jobs.add on a queue kept in the
# database's file, or records.append on a stream opened through the
# database, whose events reach the stream before the batch answers.
SqlText = Message(
    "sql.Text",
    {
        "text": (1, str_),
        "values": (2, list_(sql_value)),
        # in a batch, jobs.add or records.append: the call in body
        "method": (3, uint),
        "body": (4, bin_),
    },
    _write_sql_text,
    _read_sql_text,
)


def _write_sql_history(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("table")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("history")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("merge")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("by")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("unit")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_history(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["table"] = r.str()
            case 2:
                read["history"] = r.str()
            case 3:
                read["version"] = r.str()
            case 4:
                read["keep"] = r.uint()
            case 5:
                read["merge"] = r.uint()
            case 6:
                read["by"] = r.str()
            case 7:
                read["unit"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# What a write of a table's handle keeps of the rows it changes: each as it
# was, in a table of the program's own beside it, with the store's time in
# changed_at, in the write's own savepoint. The history has every column of
# the table, changed_at, and the table's primary key with version last, or
# the write is invalid. A statement that begins with delete takes the rows'
# history with them.
SqlHistory = Message(
    "sql.History",
    {
        # the table the statement writes
        "table": (1, str_),
        "history": (2, str_),
        # the table's version column
        "version": (3, str_),
        # the newest past versions of a row kept; every one when absent
        "keep": (4, uint),
        # an update this close to the row's newest past version keeps none of its own; each keeps one when absent
        "merge": (5, uint),
        # merges only while this column stays as it was
        "by": (6, str_),
        # s or ms: what changed_at counts in; ms when absent
        "unit": (7, str_),
    },
    _write_sql_history,
    _read_sql_history,
)


def _write_sql_statement(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("text")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("now")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("history")) is not None:
        w.uint(5)
        SqlHistory.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_sql_statement(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["text"] = r.str()
            case 3:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 4:
                read["now"] = r.str()
            case 5:
                read["history"] = SqlHistory.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A statement on a database: a write, or a read answered by its columns.
SqlStatement = Message(
    "sql.Statement",
    {
        "handle": (1, uint),
        "text": (2, str_),
        "values": (3, list_(sql_value)),
        # s or ms: the store's time in this unit is the first ?'s value, before values: a table's delete marks with it
        "now": (4, str_),
        # a write of a table's handle that keeps the rows it changes
        "history": (5, SqlHistory),
    },
    _write_sql_statement,
    _read_sql_statement,
)


def _write_sql_reader(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("databases")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.uint(item0)
        n += 1
    w.close_map(head, n)


def _read_sql_reader(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.uint() for _ in range(r.array())]
                r.leave()
                read["databases"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Opens a reader of several databases, each named in a statement by its name
# as SQL's schema: a handle that sql.query, sql.columns and sql.describe take
# as they take a database's, and every other call refuses. Ten at most.
SqlReader = Message(
    "sql.Reader",
    {
        # their handles, in the order a table named without one is looked for
        "databases": (1, list_(uint)),
    },
    _write_sql_reader,
    _read_sql_reader,
)


def _write_sql_order(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("column")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("descending")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_order(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["column"] = r.str()
            case 2:
                read["descending"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A column a statement's rows are ordered by, named as its rows name it.
SqlOrder = Message(
    "sql.Order",
    {
        "column": (1, str_),
        "descending": (2, bool_),
    },
    _write_sql_order,
    _read_sql_order,
)


def _write_sql_query(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("text")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("want")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("order")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            SqlOrder.write(w, item0)
        n += 1
    if (x := v.get("history")) is not None:
        w.uint(6)
        SqlHistory.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_sql_query(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["text"] = r.str()
            case 3:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 4:
                read["want"] = r.str()
            case 5:
                items0 = [SqlOrder.read(r) for _ in range(r.array())]
                r.leave()
                read["order"] = items0
            case 6:
                read["history"] = SqlHistory.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# What a statement gives back: its rows, one row or none, one value, or each
# row as the reader reads it. A write with returning runs on the writer, its
# rows given once it is durable. Each reads one snapshot of five seconds at
# most; with order, the columns its text orders its rows by, a unique one
# last, it reads on past that after the last row it sent, and without it
# fails limit there.
SqlQuery = Message(
    "sql.Query",
    {
        "handle": (1, uint),
        "text": (2, str_),
        "values": (3, list_(sql_value)),
        # all, one, scalar or each
        "want": (4, str_),
        "order": (5, list_(SqlOrder)),
        # an upsert's, with want all or one
        "history": (6, SqlHistory),
    },
    _write_sql_query,
    _read_sql_query,
)


def _write_sql_rows(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("columns")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("rows")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    w.close_map(head, n)


def _read_sql_rows(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case 2:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["rows"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Rows a statement gave, a part of them a message: the first part names the
# columns, and every row holds a value a column, in their order.
SqlRows = Message(
    "sql.Rows",
    {
        "columns": (1, list_(str_)),
        "rows": (2, list_(list_(sql_value))),
    },
    _write_sql_rows,
    _read_sql_rows,
)


def _write_sql_column(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("integers")) is not None:
        w.uint(2)
        w.bin(x)
        n += 1
    if (x := v.get("reals")) is not None:
        w.uint(3)
        w.bin(x)
        n += 1
    if (x := v.get("nulls")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_column(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["integers"] = r.bin()
            case 3:
                read["reals"] = r.bin()
            case 4:
                read["nulls"] = r.bin()
            case 5:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A column of a statement's rows, a part of it a message, as one of three. A
# column of INTEGERs alone goes as integers and one of REALs alone as reals,
# 8 bytes a row, little end first; where a row holds NULL its bit of nulls is
# set, and its value is 0 among integers and a NaN among reals, which SQLite
# keeps none of. Any other column goes as values: text, blobs, and INTEGERs
# beside REALs, neither read as the other.
SqlColumn = Message(
    "sql.Column",
    {
        "name": (1, str_),
        # an int64 a row
        "integers": (2, bin_),
        # a float64 a row
        "reals": (3, bin_),
        # a bit a row, a byte's lowest first, set where the row holds NULL; absent when none does
        "nulls": (4, bin_),
        "values": (5, list_(sql_value)),
    },
    _write_sql_column,
    _read_sql_column,
)


def _write_sql_columns(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("rows")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("total")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("columns")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            SqlColumn.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_columns(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["rows"] = r.uint()
            case 2:
                read["total"] = r.uint()
            case 3:
                items0 = [SqlColumn.read(r) for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Rows a statement gave, by their columns, a part of them a message: every
# part holds every column, in the statement's order and as the same one of
# three, for the same rows.
SqlColumns = Message(
    "sql.Columns",
    {
        # the rows of this part
        "rows": (1, uint),
        # the rows of every part
        "total": (2, uint),
        "columns": (3, list_(SqlColumn)),
    },
    _write_sql_columns,
    _read_sql_columns,
)


def _write_sql_done(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("changes")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("last_insert_rowid")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    w.close_map(head, n)


def _read_sql_done(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["changes"] = r.uint()
            case 2:
                read["last_insert_rowid"] = r.int()
            case _:
                r.skip()
    r.leave()
    return read


# What a write changed: the rows, and SQLite's rowid of the row it inserted,
# 0 when it inserted none.
SqlDone = Message(
    "sql.Done",
    {
        "changes": (1, uint),
        "last_insert_rowid": (2, int_),
    },
    _write_sql_done,
    _read_sql_done,
)


def _write_sql_batch(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("statements")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SqlText.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_batch(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [SqlText.read(r) for _ in range(r.array())]
                r.leave()
                read["statements"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Writes known before they run, written as one in a shared commit: its
# statements, the adds of a queue kept in the database's file, and the
# appends of a stream opened through the database.
SqlBatch = Message(
    "sql.Batch",
    {
        "handle": (1, uint),
        "statements": (2, list_(SqlText)),
    },
    _write_sql_batch,
    _read_sql_batch,
)


def _write_sql_batched(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("done")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SqlDone.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_batched(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SqlDone.read(r) for _ in range(r.array())]
                r.leave()
                read["done"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What each write of a batch did, in their order: a job's add changed one
# job, or none when its id was taken, and a stream's append the events its
# stream holds no id of.
SqlBatched = Message(
    "sql.Batched",
    {
        "done": (1, list_(SqlDone)),
    },
    _write_sql_batched,
    _read_sql_batched,
)


def _write_sql_tx_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("preview")) is not None:
        w.uint(2)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_tx_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["preview"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a transaction: it holds the database's writer until the client's last
# DATA, five seconds at most.
SqlTxOpen = Message(
    "sql.TxOpen",
    {
        "handle": (1, uint),
        # never commits, whatever its last DATA says: sql.preview tells what its calls changed
        "preview": (2, bool_),
    },
    _write_sql_tx_open,
    _read_sql_tx_open,
)


def _write_sql_tx_call(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("text")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("want")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("commit")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("method")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("body")) is not None:
        w.uint(6)
        w.bin(x)
        n += 1
    if (x := v.get("parts")) is not None:
        w.uint(7)
        w.bool(x)
        n += 1
    if (x := v.get("now")) is not None:
        w.uint(8)
        w.str(x)
        n += 1
    if (x := v.get("history")) is not None:
        w.uint(9)
        SqlHistory.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_sql_tx_call(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["text"] = r.str()
            case 2:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 3:
                read["want"] = r.str()
            case 4:
                read["commit"] = r.bool()
            case 5:
                read["method"] = r.uint()
            case 6:
                read["body"] = r.bin()
            case 7:
                read["parts"] = r.bool()
            case 8:
                read["now"] = r.str()
            case 9:
                read["history"] = SqlHistory.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A transaction's call, or its end: the last DATA commits, or not. A call is
# a statement, or a call of kv or jobs on a bucket or a queue kept in the
# database's file: a method of theirs with its request, kv.set or jobs.add,
# which runs in the transaction; or records.append on a stream opened
# through the database, whose events reach the stream once the transaction
# commits, before its last DATA answers.
SqlTxCall = Message(
    "sql.TxCall",
    {
        "text": (1, str_),
        "values": (2, list_(sql_value)),
        # all, one, scalar or exec; call for a method; nothing in the last
        "want": (3, str_),
        # in the last: true commits, false rolls back
        "commit": (4, bool_),
        # with want call: the method, its request in body
        "method": (5, uint),
        "body": (6, bin_),
        # with want all: the rows may come in several answers, each within the client's credit
        "parts": (7, bool_),
        # s or ms: the store's time in this unit is the first ?'s value, before values, as a statement's
        "now": (8, str_),
        # as a statement's
        "history": (9, SqlHistory),
    },
    _write_sql_tx_call,
    _read_sql_tx_call,
)


def _write_sql_tx_answer(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("rows")) is not None:
        w.uint(1)
        SqlRows.write(w, x)
        n += 1
    if (x := v.get("done")) is not None:
        w.uint(2)
        SqlDone.write(w, x)
        n += 1
    if (x := v.get("failure")) is not None:
        w.uint(3)
        Failure.write(w, x)
        n += 1
    if (x := v.get("body")) is not None:
        w.uint(4)
        w.bin(x)
        n += 1
    if (x := v.get("more")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_tx_answer(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["rows"] = SqlRows.read(r)
            case 2:
                read["done"] = SqlDone.read(r)
            case 3:
                read["failure"] = Failure.read(r)
            case 4:
                read["body"] = r.bin()
            case 5:
                read["more"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A call's answer: its rows, what it changed, a method's answer, or why it
# failed, which leaves the transaction as it was before the call. A call
# that asked for parts may have its rows in several answers, every one but
# the last saying more; one that did not is refused rows past one answer.
SqlTxAnswer = Message(
    "sql.TxAnswer",
    {
        "rows": (1, SqlRows),
        "done": (2, SqlDone),
        "failure": (3, Failure),
        # what a method answered, as its own answer
        "body": (4, bin_),
        # more of the same call's rows, or of a mirror's difference, follow in the next answer
        "more": (5, bool_),
    },
    _write_sql_tx_answer,
    _read_sql_tx_answer,
)


def _write_sql_described_column(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("declared")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("nullable")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    if (x := v.get("table")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("column")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_described_column(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["declared"] = r.str()
            case 3:
                read["nullable"] = r.bool()
            case 4:
                read["table"] = r.str()
            case 5:
                read["column"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A column a statement answers, without its rows: its name, the type its table
# declares for it where it is a table's own column, as SQLite keeps it, which
# table and column that is, and whether a row may hold null there.
SqlDescribedColumn = Message(
    "sql.DescribedColumn",
    {
        "name": (1, str_),
        # absent for an expression
        "declared": (2, str_),
        # false: no row holds null there; absent where the statement does not tell, and from a server older than the
        # field
        "nullable": (3, bool_),
        # the table whose own column it is, through any view or subquery; absent for an expression
        "table": (4, str_),
        # the column of that table, whatever the statement calls it
        "column": (5, str_),
    },
    _write_sql_described_column,
    _read_sql_described_column,
)


def _write_sql_described(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("columns")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SqlDescribedColumn.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_described(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SqlDescribedColumn.read(r) for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A statement's columns in its order, whether or not it answers a row: it is
# compiled on a reader and nothing of it runs. One that writes is invalid.
SqlDescribed = Message(
    "sql.Described",
    {
        "columns": (1, list_(SqlDescribedColumn)),
    },
    _write_sql_described,
    _read_sql_described,
)


def _write_sql_mirror(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("table")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("gone")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("change_on")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("mode")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("scope")) is not None:
        w.uint(7)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("scope_values")) is not None:
        w.uint(8)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("rows")) is not None:
        w.uint(9)
        SqlRows.write(w, x)
        n += 1
    if (x := v.get("min_kept")) is not None:
        w.uint(10)
        w.float(x)
        n += 1
    if (x := v.get("gone_unit")) is not None:
        w.uint(11)
        w.str(x)
        n += 1
    if (x := v.get("if_same")) is not None:
        w.uint(12)
        w.str(x)
        n += 1
    if (x := v.get("gone_keys")) is not None:
        w.uint(13)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("parts")) is not None:
        w.uint(14)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_mirror(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["table"] = r.str()
            case 3:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["key"] = items0
            case 4:
                read["gone"] = r.str()
            case 5:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["change_on"] = items0
            case 6:
                read["mode"] = r.str()
            case 7:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["scope"] = items0
            case 8:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["scope_values"] = items0
            case 9:
                read["rows"] = SqlRows.read(r)
            case 10:
                read["min_kept"] = r.float()
            case 11:
                read["gone_unit"] = r.str()
            case 12:
                read["if_same"] = r.str()
            case 13:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["gone_keys"] = items0
            case 14:
                read["parts"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A table that mirrors another system, given the source's list: replace
# makes the scope, the rows whose columns hold its values, what the list
# lists, and upsert writes what the list adds and changes. The table's key,
# the columns that name a row at the source, is covered by a unique index or
# its primary key. A row the same as held is not written. Inside a
# transaction, as a call of sql.TxCall, it is the transaction's own, and its
# handle is not read.
SqlMirror = Message(
    "sql.Mirror",
    {
        "handle": (1, uint),
        "table": (2, str_),
        "key": (3, list_(str_)),
        # the column that marks what the source dropped with the store's time, rather than a delete
        "gone": (4, str_),
        # the columns whose change makes a row changed: every column of the rows but the key's when absent
        "change_on": (5, list_(str_)),
        # replace or upsert
        "mode": (6, str_),
        # replace: the columns of its scope
        "scope": (7, list_(str_)),
        # and their values, in their order
        "scope_values": (8, list_(sql_value)),
        # the list, one message at most
        "rows": (9, SqlRows),
        # replace: writes nothing, and answers suspect, when fewer than this fraction of the live rows would stay live
        "min_kept": (10, float_),
        # s or ms: the unit gone marks the store's time in; ms when absent
        "gone_unit": (11, str_),
        # replace: the tag of the one difference it may write; another is a conflict, and nothing written
        "if_same": (12, str_),
        # upsert: the keys of rows to mark gone in the same write, each its values in the key's order
        "gone_keys": (13, list_(list_(sql_value))),
        # inside a transaction: the number of the parts sent before it, whose rows and keys come before its own
        "parts": (14, uint),
    },
    _write_sql_mirror,
    _read_sql_mirror,
)


def _write_sql_diff(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("columns")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("added")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("before")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("gone")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("same")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("suspect")) is not None:
        w.uint(7)
        w.bool(x)
        n += 1
    if (x := v.get("returned")) is not None:
        w.uint(8)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("tag")) is not None:
        w.uint(9)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_diff(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case 2:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["added"] = items0
            case 3:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["before"] = items0
            case 4:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["after"] = items0
            case 5:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["gone"] = items0
            case 6:
                read["same"] = r.uint()
            case 7:
                read["suspect"] = r.bool()
            case 8:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["returned"] = items0
            case 9:
                read["tag"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# What a mirror's call changed, each row by columns: the list's, or the
# table's when the list names none. A changed row is before as it was held
# and after as the list gave it, in the same order; suspect wrote nothing.
# The last of added, as many as returned has, were held marked gone, as
# returned has them, in the same order. The tag digests the difference, the
# same for the same one in every language; in parts, the last has it.
SqlDiff = Message(
    "sql.Diff",
    {
        "columns": (1, list_(str_)),
        "added": (2, list_(list_(sql_value))),
        "before": (3, list_(list_(sql_value))),
        "after": (4, list_(list_(sql_value))),
        "gone": (5, list_(list_(sql_value))),
        "same": (6, uint),
        "suspect": (7, bool_),
        "returned": (8, list_(list_(sql_value))),
        "tag": (9, str_),
    },
    _write_sql_diff,
    _read_sql_diff,
)


def _write_sql_begin(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("table")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("gone")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    if (x := v.get("gone_unit")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("change_on")) is not None:
        w.uint(6)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("scope")) is not None:
        w.uint(7)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("scope_values")) is not None:
        w.uint(8)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("min_kept")) is not None:
        w.uint(9)
        w.float(x)
        n += 1
    if (x := v.get("if_same")) is not None:
        w.uint(10)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_begin(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["table"] = r.str()
            case 3:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["key"] = items0
            case 4:
                read["gone"] = r.str()
            case 5:
                read["gone_unit"] = r.str()
            case 6:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["change_on"] = items0
            case 7:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["scope"] = items0
            case 8:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["scope_values"] = items0
            case 9:
                read["min_kept"] = r.float()
            case 10:
                read["if_same"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Begins a mirror's replace whose list comes in parts: the mirror and its
# scope as sql.Mirror names them. Each add gives a part, which waits on the
# database's writer outside the file; the commit makes the scope what every
# part listed in one write, so that only what no part named is gone, and
# answers its difference in parts, each within the client's credit. A run
# is its connection's: one dropped, never committed, whose connection ended,
# or that no call reached for five minutes writes nothing. A connection
# holds 64 runs at once.
SqlBegin = Message(
    "sql.Begin",
    {
        "handle": (1, uint),
        "table": (2, str_),
        "key": (3, list_(str_)),
        # as sql.Mirror's
        "gone": (4, str_),
        # s or ms; ms when absent
        "gone_unit": (5, str_),
        "change_on": (6, list_(str_)),
        # the columns of its scope
        "scope": (7, list_(str_)),
        # and their values, in their order
        "scope_values": (8, list_(sql_value)),
        # the commit writes nothing, and answers suspect, when fewer than this fraction would stay live
        "min_kept": (9, float_),
        # as sql.Mirror's: the commit is a conflict when its difference is another
        "if_same": (10, str_),
    },
    _write_sql_begin,
    _read_sql_begin,
)


def _write_sql_add(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("run")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("rows")) is not None:
        w.uint(2)
        SqlRows.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_sql_add(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["run"] = r.uint()
            case 2:
                read["rows"] = SqlRows.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A part of a run's list, one message at most: rows of the first part's
# columns, inside the scope, each key once in the whole run.
SqlAdd = Message(
    "sql.Add",
    {
        # the handle its begin answered
        "run": (1, uint),
        "rows": (2, SqlRows),
    },
    _write_sql_add,
    _read_sql_add,
)


def _write_sql_run(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("run")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_run(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["run"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A run, by the handle its begin answered.
SqlRun = Message(
    "sql.Run",
    {
        "run": (1, uint),
    },
    _write_sql_run,
    _read_sql_run,
)


def _write_sql_live(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("text")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("tag")) is not None:
        w.uint(4)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_live(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["text"] = r.str()
            case 3:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 4:
                read["tag"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A live query: a query whose answer is asked about later. A tag is a digest
# of an answer's columns, rows and order, as text, the same for the same
# answer on every platform and in every process.
SqlLive = Message(
    "sql.Live",
    {
        "handle": (1, uint),
        "text": (2, str_),
        "values": (3, list_(sql_value)),
        # with sql.live.current: the tag asked about
        "tag": (4, str_),
    },
    _write_sql_live,
    _read_sql_live,
)


def _write_sql_seen(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("rows")) is not None:
        w.uint(1)
        SqlRows.write(w, x)
        n += 1
    if (x := v.get("tag")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_seen(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["rows"] = SqlRows.read(r)
            case 2:
                read["tag"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A part of a live query's answer, and, in the last, its tag.
SqlSeen = Message(
    "sql.Seen",
    {
        "rows": (1, SqlRows),
        "tag": (2, str_),
    },
    _write_sql_seen,
    _read_sql_seen,
)


def _write_sql_current(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("same")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_current(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["same"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Whether a live query's answer is the one of the tag asked about.
SqlCurrent = Message(
    "sql.Current",
    {
        "same": (1, bool_),
    },
    _write_sql_current,
    _read_sql_current,
)


def _write_sql_changes(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("text")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("table")) is not None:
        w.uint(5)
        w.str(x)
        n += 1
    if (x := v.get("since")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_changes(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["text"] = r.str()
            case 3:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["key"] = items0
            case 5:
                read["table"] = r.str()
            case 6:
                read["since"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# A live query's changes, its rows told apart by the columns key names, or by
# the primary key of table. With since, the tag of the answer the client
# holds, nothing comes first while that is the answer still.
SqlChanges = Message(
    "sql.Changes",
    {
        "handle": (1, uint),
        "text": (2, str_),
        "values": (3, list_(sql_value)),
        "key": (4, list_(str_)),
        # without key: the table whose primary key it is
        "table": (5, str_),
        "since": (6, str_),
    },
    _write_sql_changes,
    _read_sql_changes,
)


def _write_sql_change(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("columns")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("added")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("changed")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("gone")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    if (x := v.get("reset")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    if (x := v.get("tag")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("more")) is not None:
        w.uint(7)
        w.bool(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(8)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_sql_change(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case 2:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["added"] = items0
            case 3:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["changed"] = items0
            case 4:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["gone"] = items0
            case 5:
                read["reset"] = r.bool()
            case 6:
                read["tag"] = r.str()
            case 7:
                read["more"] = r.bool()
            case 8:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["key"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What moved of an answer since the change before: the rows added and
# changed as they are now, and the keys of those gone, each key's values in
# the key's order. With reset, added is the whole answer, and what the client
# held is to be forgotten. A change past one message goes in parts, each but
# the last with more; only the first names the columns, and only the last
# has the tag.
SqlChange = Message(
    "sql.Change",
    {
        "columns": (1, list_(str_)),
        "added": (2, list_(list_(sql_value))),
        "changed": (3, list_(list_(sql_value))),
        "gone": (4, list_(list_(sql_value))),
        "reset": (5, bool_),
        "tag": (6, str_),
        "more": (7, bool_),
        # in the first part: the columns whose values gone holds
        "key": (8, list_(str_)),
    },
    _write_sql_change,
    _read_sql_change,
)


def _write_sql_expect(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("text")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("values")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("tag")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_expect(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["text"] = r.str()
            case 2:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["values"] = items0
            case 3:
                read["tag"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# What a transaction expects of a live query: that its answer, read inside
# the transaction, is the one of this tag still.
SqlExpect = Message(
    "sql.Expect",
    {
        "text": (1, str_),
        "values": (2, list_(sql_value)),
        "tag": (3, str_),
    },
    _write_sql_expect,
    _read_sql_expect,
)


def _write_sql_log_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("log")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["log"] = r.str()
            case 3:
                read["keep"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Opens a log of the database's, made the first time: entries appended under a
# key, each key numbering its own from 1. A connection that only reads makes
# none, and is refused one the file does not hold.
SqlLogOpen = Message(
    "sql.LogOpen",
    {
        "handle": (1, uint),
        # [a-z0-9][a-z0-9_-]{0,63}
        "log": (2, str_),
        # how long the log keeps an entry, its own, kept in the file; absent changes nothing
        "keep": (3, uint),
    },
    _write_sql_log_open,
    _read_sql_log_open,
)


def _write_sql_log_append(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("log")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        sql_value.write(w, x)
        n += 1
    if (x := v.get("if_seq")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_append(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["log"] = r.uint()
            case 2:
                read["key"] = r.str()
            case 3:
                read["value"] = sql_value.read(r)
            case 4:
                read["if_seq"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Appends a value under a key. Inside a transaction, as a call of sql.TxCall,
# it commits with the rows.
SqlLogAppend = Message(
    "sql.LogAppend",
    {
        # the handle its open answered
        "log": (1, uint),
        "key": (2, str_),
        # its JSON as str, or bytes as bin; always there, no bytes being a value too
        "value": (3, sql_value),
        # only while the key's newest entry has this number, 0 for none: a conflict otherwise
        "if_seq": (4, uint),
    },
    _write_sql_log_append,
    _read_sql_log_append,
)


def _write_sql_log_appended(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("seq")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_appended(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["seq"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


SqlLogAppended = Message(
    "sql.LogAppended",
    {
        # the entry's number, the next of its key
        "seq": (1, uint),
    },
    _write_sql_log_appended,
    _read_sql_log_appended,
)


def _write_sql_log_read(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("log")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_read(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["log"] = r.uint()
            case 2:
                read["key"] = r.str()
            case 3:
                read["after"] = r.uint()
            case 4:
                read["limit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The entries of a key after a number, 0 for the first.
SqlLogRead = Message(
    "sql.LogRead",
    {
        "log": (1, uint),
        "key": (2, str_),
        "after": (3, uint),
        # sql.log.list: the entries at most, 1000 or past the first a megabyte whatever it says
        "limit": (4, uint),
    },
    _write_sql_log_read,
    _read_sql_log_read,
)


def _write_sql_log_entry(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("seq")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("at")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        sql_value.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_entry(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["seq"] = r.uint()
            case 2:
                read["at"] = r.int()
            case 3:
                read["value"] = sql_value.read(r)
            case _:
                r.skip()
    r.leave()
    return read


SqlLogEntry = Message(
    "sql.LogEntry",
    {
        "seq": (1, uint),
        "at": (2, int_),
        "value": (3, sql_value),
    },
    _write_sql_log_entry,
    _read_sql_log_entry,
)


def _write_sql_log_reset(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("seq")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("state")) is not None:
        w.uint(2)
        w.bin(x)
        n += 1
    if (x := v.get("bytes")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_reset(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["seq"] = r.uint()
            case 2:
                read["state"] = r.bin()
            case 3:
                read["bytes"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# What stands for the entries a log has no more: those after seq follow.
SqlLogReset = Message(
    "sql.LogReset",
    {
        "seq": (1, uint),
        # what they were compacted to; absent where they were dropped, or none were there
        "state": (2, bin_),
        # the state is bytes; its JSON as UTF-8 when not
        "bytes": (3, bool_),
    },
    _write_sql_log_reset,
    _read_sql_log_reset,
)


def _write_sql_log_page(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("entries")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SqlLogEntry.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("newest")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("reset")) is not None:
        w.uint(4)
        SqlLogReset.write(w, x)
        n += 1
    if (x := v.get("more")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_page(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SqlLogEntry.read(r) for _ in range(r.array())]
                r.leave()
                read["entries"] = items0
            case 2:
                read["next"] = r.uint()
            case 3:
                read["newest"] = r.uint()
            case 4:
                read["reset"] = SqlLogReset.read(r)
            case 5:
                read["more"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Entries of a key in their order. A reset comes before them, where what was
# asked for is not all there. A tail gives a state past one message in parts,
# each but the last with more, the last with the entries.
SqlLogPage = Message(
    "sql.LogPage",
    {
        "entries": (1, list_(SqlLogEntry)),
        # sql.log.list: the next page's after; absent once this holds the newest
        "next": (2, uint),
        # the number of the key's newest entry; 0 before the first
        "newest": (3, uint),
        "reset": (4, SqlLogReset),
        "more": (5, bool_),
    },
    _write_sql_log_page,
    _read_sql_log_page,
)


def _write_sql_log_compact(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("log")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("began")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("through")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("state")) is not None:
        w.uint(5)
        sql_value.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_compact(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["log"] = r.uint()
            case 2:
                read["key"] = r.str()
            case 3:
                read["began"] = r.uint()
            case 4:
                read["through"] = r.uint()
            case 5:
                read["state"] = sql_value.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# Puts a state in the place of the entries it was made of: a conflict when
# the key was compacted since they were read.
SqlLogCompact = Message(
    "sql.LogCompact",
    {
        "log": (1, uint),
        "key": (2, str_),
        # the seq of the reset the entries were read with, 0 without one
        "began": (3, uint),
        # the last entry the state holds
        "through": (4, uint),
        # as an entry's value
        "state": (5, sql_value),
    },
    _write_sql_log_compact,
    _read_sql_log_compact,
)


def _write_sql_log_delete(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("log")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_delete(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["log"] = r.uint()
            case 2:
                read["key"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# Deletes every entry of a key and its state in one commit. Inside a
# transaction, as a call of sql.TxCall, it commits with the rows.
SqlLogDelete = Message(
    "sql.LogDelete",
    {
        "log": (1, uint),
        "key": (2, str_),
    },
    _write_sql_log_delete,
    _read_sql_log_delete,
)


def _write_sql_log_drop(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("log")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_log_drop(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["log"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


SqlLogDrop = Message(
    "sql.LogDrop",
    {
        "handle": (1, uint),
        "log": (2, str_),
    },
    _write_sql_log_drop,
    _read_sql_log_drop,
)


def _write_sql_dropped(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("dropped")) is not None:
        w.uint(1)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_dropped(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["dropped"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


SqlDropped = Message(
    "sql.Dropped",
    {
        # whether there was one
        "dropped": (1, bool_),
    },
    _write_sql_dropped,
    _read_sql_dropped,
)


def _write_sql_table_follow(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("table")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("keep")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_table_follow(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["table"] = r.str()
            case 3:
                read["keep"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Follows a table, and reads its changes: a log its own triggers write.
SqlTableFollow = Message(
    "sql.TableFollow",
    {
        "handle": (1, uint),
        "table": (2, str_),
        # as a log's
        "keep": (3, uint),
    },
    _write_sql_table_follow,
    _read_sql_table_follow,
)


def _write_sql_table_read(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("changes")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_table_read(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["changes"] = r.uint()
            case 2:
                read["after"] = r.uint()
            case 3:
                read["limit"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


SqlTableRead = Message(
    "sql.TableRead",
    {
        # the handle its follow answered
        "changes": (1, uint),
        "after": (2, uint),
        # as sql.LogRead's
        "limit": (3, uint),
    },
    _write_sql_table_read,
    _read_sql_table_read,
)


def _write_sql_table_change(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("seq")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("op")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_table_change(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["seq"] = r.uint()
            case 2:
                read["op"] = r.str()
            case 3:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["key"] = items0
            case _:
                r.skip()
    r.leave()
    return read


SqlTableChange = Message(
    "sql.TableChange",
    {
        "seq": (1, uint),
        # insert, update or delete
        "op": (2, str_),
        # the row's primary key's values, in the key's order
        "key": (3, list_(sql_value)),
    },
    _write_sql_table_change,
    _read_sql_table_change,
)


def _write_sql_table_changes(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("changes")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SqlTableChange.write(w, item0)
        n += 1
    if (x := v.get("next")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("newest")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("reset")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_table_changes(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SqlTableChange.read(r) for _ in range(r.array())]
                r.leave()
                read["changes"] = items0
            case 2:
                read["next"] = r.uint()
            case 3:
                read["newest"] = r.uint()
            case 4:
                read["reset"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A table's changes in their order. With reset, those asked for are not all
# there, and these come after the number it gives.
SqlTableChanges = Message(
    "sql.TableChanges",
    {
        "changes": (1, list_(SqlTableChange)),
        "next": (2, uint),
        "newest": (3, uint),
        "reset": (4, uint),
    },
    _write_sql_table_changes,
    _read_sql_table_changes,
)


def _write_sql_table_unfollow(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("table")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_table_unfollow(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["table"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


SqlTableUnfollow = Message(
    "sql.TableUnfollow",
    {
        "handle": (1, uint),
        "table": (2, str_),
    },
    _write_sql_table_unfollow,
    _read_sql_table_unfollow,
)


def _write_sql_undoable(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("keep")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_undoable(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["keep"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# Has everything the transaction changes from here on be taken back for as
# long as keep says. A call of sql.TxCall alone; asked twice in a
# transaction, it answers the same id, kept for the longer of the two.
SqlUndoable = Message(
    "sql.Undoable",
    {
        "keep": (1, uint),
    },
    _write_sql_undoable,
    _read_sql_undoable,
)


def _write_sql_undo_id(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("undo")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_undo_id(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["undo"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


SqlUndoId = Message(
    "sql.UndoId",
    {
        # what sql.undo takes
        "undo": (1, str_),
    },
    _write_sql_undo_id,
    _read_sql_undo_id,
)


def _write_sql_undo(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("undo")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("if_unchanged")) is not None:
        w.uint(3)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_undo(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["undo"] = r.str()
            case 3:
                read["if_unchanged"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Takes back what a transaction changed, in a transaction of its own: a
# column goes back if it still holds what the transaction left there, a row it
# inserted goes if nobody touched it, and one it deleted comes back. An id
# whose time ran out is not_found.
SqlUndo = Message(
    "sql.Undo",
    {
        "handle": (1, uint),
        "undo": (2, str_),
        # all of it or none: a conflict when anything was changed since
        "if_unchanged": (3, bool_),
    },
    _write_sql_undo,
    _read_sql_undo,
)


def _write_sql_skipped(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("table")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("columns")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_sql_skipped(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["table"] = r.str()
            case 2:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["key"] = items0
            case 3:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A row that stayed, in whole or in the columns somebody changed since.
SqlSkipped = Message(
    "sql.Skipped",
    {
        "table": (1, str_),
        # its primary key's values in the key's order, or its rowid
        "key": (2, list_(sql_value)),
        # none when the row as a whole cannot go back
        "columns": (3, list_(str_)),
    },
    _write_sql_skipped,
    _read_sql_skipped,
)


def _write_sql_undone(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("undone")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("skipped")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SqlSkipped.write(w, item0)
        n += 1
    if (x := v.get("redo")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    w.close_map(head, n)


def _read_sql_undone(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["undone"] = r.uint()
            case 2:
                items0 = [SqlSkipped.read(r) for _ in range(r.array())]
                r.leave()
                read["skipped"] = items0
            case 3:
                read["redo"] = r.str()
            case _:
                r.skip()
    r.leave()
    return read


# What an undo took back: nothing, and no redo, at the second of one id.
SqlUndone = Message(
    "sql.Undone",
    {
        # the rows that went back
        "undone": (1, uint),
        "skipped": (2, list_(SqlSkipped)),
        # takes this undo back; absent when it changed nothing
        "redo": (3, str_),
    },
    _write_sql_undone,
    _read_sql_undone,
)


def _write_sql_row_change(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("table")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("op")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("columns")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("before")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("after")) is not None:
        w.uint(6)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_row_change(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["table"] = r.str()
            case 2:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["key"] = items0
            case 3:
                read["op"] = r.str()
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case 5:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["before"] = items0
            case 6:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["after"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What a transaction did to a row: insert, update or delete in op, with the
# columns an update changed, or the whole row. A row that ended as it began
# is not among them.
SqlRowChange = Message(
    "sql.RowChange",
    {
        "table": (1, str_),
        "key": (2, list_(sql_value)),
        # insert, update or delete
        "op": (3, str_),
        "columns": (4, list_(str_)),
        # absent for an insert
        "before": (5, list_(sql_value)),
        # absent for a delete
        "after": (6, list_(sql_value)),
    },
    _write_sql_row_change,
    _read_sql_row_change,
)


def _write_sql_row_changes(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("changes")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SqlRowChange.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_row_changes(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SqlRowChange.read(r) for _ in range(r.array())]
                r.leave()
                read["changes"] = items0
            case _:
                r.skip()
    r.leave()
    return read


SqlRowChanges = Message(
    "sql.RowChanges",
    {
        "changes": (1, list_(SqlRowChange)),
    },
    _write_sql_row_changes,
    _read_sql_row_changes,
)


def _write_sql_tracked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("table")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("history")) is not None:
        w.uint(3)
        SqlHistory.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_sql_tracked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["table"] = r.str()
            case 2:
                read["version"] = r.str()
            case 3:
                read["history"] = SqlHistory.read(r)
            case _:
                r.skip()
    r.leave()
    return read


SqlTracked = Message(
    "sql.Tracked",
    {
        "table": (1, str_),
        # its version column
        "version": (2, str_),
        "history": (3, SqlHistory),
    },
    _write_sql_tracked,
    _read_sql_tracked,
)


def _write_sql_mirror_part(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("parts")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("rows")) is not None:
        w.uint(2)
        SqlRows.write(w, x)
        n += 1
    if (x := v.get("gone_keys")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.array(len(item0))
            for item1 in item0:
                sql_value.write(w, item1)
        n += 1
    w.close_map(head, n)


def _read_sql_mirror_part(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["parts"] = r.uint()
            case 2:
                read["rows"] = SqlRows.read(r)
            case 3:
                items0: list[Any] = []
                for _ in range(r.array()):
                    items1 = [sql_value.read(r) for _ in range(r.array())]
                    r.leave()
                    items0.append(items1)
                r.leave()
                read["gone_keys"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A part of the list of a mirror's call inside a transaction, which one
# message does not carry: its rows, of the first part's columns, and its keys
# to mark gone. The sql.mirror or sql.mirror.diff that names parts by the
# same number takes them, and ends them; a part that fails ends them too.
SqlMirrorPart = Message(
    "sql.MirrorPart",
    {
        # a number of the client's own, one a call
        "parts": (1, uint),
        "rows": (2, SqlRows),
        "gone_keys": (3, list_(list_(sql_value))),
    },
    _write_sql_mirror_part,
    _read_sql_mirror_part,
)


def _write_sql_fork(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("name")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("backup")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("run_jobs")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_sql_fork(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["name"] = r.str()
            case 3:
                read["ttl"] = r.uint()
            case 4:
                read["backup"] = r.bool()
            case 5:
                read["run_jobs"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# Copies a database whole, as it stands at one moment, under a name the store
# does not hold, conflict otherwise, and opens the copy. It lies in local/,
# in no backup and no node's to copy, unless backup says; its queues' workers
# take no job unless runJobs does.
SqlFork = Message(
    "sql.Fork",
    {
        "handle": (1, uint),
        "name": (2, str_),
        # the store removes it once it is this old; kept until dropped when absent
        "ttl": (3, uint),
        "backup": (4, bool_),
        "run_jobs": (5, bool_),
    },
    _write_sql_fork,
    _read_sql_fork,
)


def _write_sql_drop_fork(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_sql_drop_fork(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A fork, by its handle: any other database is invalid, and stays.
SqlDropFork = Message(
    "sql.DropFork",
    {
        "handle": (1, uint),
    },
    _write_sql_drop_fork,
    _read_sql_drop_fork,
)


def _write_blobs_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("max_file_size")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("database")) is not None:
        w.uint(4)
        w.uint(x)
        n += 1
    if (x := v.get("idle")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("max_size")) is not None:
        w.uint(6)
        w.uint(x)
        n += 1
    if (x := v.get("when_full")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    if (x := v.get("max_folder_size")) is not None:
        w.uint(8)
        w.uint(x)
        n += 1
    if (x := v.get("s3")) is not None:
        w.uint(9)
        BlobsS3.write(w, x)
        n += 1
    if (x := v.get("builds")) is not None:
        w.uint(10)
        BlobsBuilds.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_blobs_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                read["ttl"] = r.uint()
            case 3:
                read["max_file_size"] = r.uint()
            case 4:
                read["database"] = r.uint()
            case 5:
                read["idle"] = r.uint()
            case 6:
                read["max_size"] = r.uint()
            case 7:
                read["when_full"] = r.str()
            case 8:
                read["max_folder_size"] = r.uint()
            case 9:
                read["s3"] = BlobsS3.read(r)
            case 10:
                read["builds"] = BlobsBuilds.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# Opens a set of files by name, made the first time.
BlobsOpen = Message(
    "blobs.Open",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (1, str_),
        # the term of every file written without its own
        "ttl": (2, uint),
        # the largest file a write may leave
        "max_file_size": (3, uint),
        # a database's handle: the files live in its file, and put, head, delete, copy, rename, list and clear join its
        # transactions; blobs.db when absent
        "database": (4, uint),
        # the term of every file written without its own, from its last get or head; never beside ttl
        "idle": (5, uint),
        # the set's ceiling, kept in the set: an open with another is a conflict
        "max_size": (6, uint),
        # evict or refuse, what a write past the ceiling does; kept with it
        "when_full": (7, str_),
        # the most a write through this handle may grow a folder directly in the set to, its files and its reservations
        # together
        "max_folder_size": (8, uint),
        # keeps the files' bytes in a bucket; a connection that came with a token names none, and reaches the one its
        # server was given for the set
        "s3": (9, BlobsS3),
        # how many getOrCreates of the set run their function at once for this handle, every client's counted
        "builds": (10, BlobsBuilds),
    },
    _write_blobs_open,
    _read_blobs_open,
)


def _write_blobs_filled(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("info")) is not None:
        w.uint(1)
        BlobsInfo.write(w, x)
        n += 1
    if (x := v.get("bytes")) is not None:
        w.uint(2)
        w.bin(x)
        n += 1
    if (x := v.get("failure")) is not None:
        w.uint(3)
        Failure.write(w, x)
        n += 1
    if (x := v.get("stale")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("refresh")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    w.close_map(head, n)


def _read_blobs_filled(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["info"] = BlobsInfo.read(r)
            case 2:
                read["bytes"] = r.bin()
            case 3:
                read["failure"] = Failure.read(r)
            case 4:
                read["stale"] = r.bool()
            case 5:
                read["refresh"] = r.bool()
            case _:
                r.skip()
    r.leave()
    return read


# A getOrCreate's answer. As the server's RESPONSE·END: the file at the path,
# its bytes when they fit one message, as a get's. As the RESPONSE alone:
# the run is the client's, which writes its function's result with a put or
# an upload whose fill names this stream, then sends a blobs.Filled as its
# last DATA, with the failure when the function or the write failed, which
# every call that waited for the run then gets. The server's DATA·END,
# empty, follows.
BlobsFilled = Message(
    "blobs.Filled",
    {
        "info": (1, BlobsInfo),
        "bytes": (2, bin_),
        "failure": (3, Failure),
        # the file was made from another input, and a new one is to be made
        "stale": (4, bool_),
        # the client makes the new one in the background
        "refresh": (5, bool_),
    },
    _write_blobs_filled,
    _read_blobs_filled,
)


def _write_channels_batch(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("missed")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("messages")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            ChannelsMessage.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_channels_batch(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["missed"] = r.uint()
            case 2:
                items0 = [ChannelsMessage.read(r) for _ in range(r.array())]
                r.leave()
                read["messages"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What a subscription receives at once: how many it missed since its last
# batch, then messages in the order they were released.
ChannelsBatch = Message(
    "channels.Batch",
    {
        # lost because it fell behind its branch's log
        "missed": (1, uint),
        "messages": (2, list_(ChannelsMessage)),
    },
    _write_channels_batch,
    _read_channels_batch,
)


def _write_config_given(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("value")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(2)
        ConfigOrigin.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_config_given(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["value"] = r.str()
            case 2:
                read["from"] = ConfigOrigin.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A value a setting was given, and where it came from.
ConfigGiven = Message(
    "config.Given",
    {
        # as JSON, a span spelled, a secret as ***
        "value": (1, str_),
        "from": (2, ConfigOrigin),
    },
    _write_config_given,
    _read_config_given,
)


def _write_kv_call(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("under")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            key.write(w, item0)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(3)
        key.write(w, x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(4)
        kv_value.write(w, x)
        n += 1
    if (x := v.get("ttl")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("expires_at")) is not None:
        w.uint(6)
        w.int(x)
        n += 1
    if (x := v.get("if_version")) is not None:
        w.uint(7)
        w.bin(x)
        n += 1
    if (x := v.get("n")) is not None:
        w.uint(8)
        w.int(x)
        n += 1
    if (x := v.get("input")) is not None:
        w.uint(9)
        w.bin(x)
        n += 1
    if (x := v.get("windows")) is not None:
        w.uint(10)
        w.array(len(x))
        for item0 in x:
            KvWindowUse.write(w, item0)
        n += 1
    if (x := v.get("wait")) is not None:
        w.uint(11)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_kv_call(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [key.read(r) for _ in range(r.array())]
                r.leave()
                read["under"] = items0
            case 3:
                read["key"] = key.read(r)
            case 4:
                read["value"] = kv_value.read(r)
            case 5:
                read["ttl"] = r.uint()
            case 6:
                read["expires_at"] = r.int()
            case 7:
                read["if_version"] = r.bin()
            case 8:
                read["n"] = r.int()
            case 9:
                read["input"] = r.bin()
            case 10:
                items0 = [KvWindowUse.read(r) for _ in range(r.array())]
                r.leave()
                read["windows"] = items0
            case 11:
                read["wait"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# A call on one key of a handle's branch.
KvCall = Message(
    "kv.Call",
    {
        "handle": (1, uint),
        # the branch's owners, outermost first; the bucket's root when empty
        "under": (2, list_(key)),
        "key": (3, key),
        # what a set or a create writes
        "value": (4, kv_value),
        # the expiry a write gives, or how long a pause lasts, from now
        "ttl": (5, uint),
        # the expiry a write gives, or when a pause ends, as a time; a pause takes one of the two
        "expires_at": (6, int_),
        # the version the key must still be at
        "if_version": (7, bin_),
        # what a counter adds; the requests or uses a limit is asked for, the uses a charge counts, 1 when absent
        "n": (8, int_),
        # the JSON a once's answer is made from: one made from another is a conflict, kept or still being made
        "input": (9, bin_),
        # the windows a refund's uses were counted in, as an allow or a charge answered them, their names and resets
        # alone; every window there is now when empty
        "windows": (10, list_(KvWindowUse)),
        # how long an allow of a rate limit waits for its turn in the key's line; not at all when absent
        "wait": (11, uint),
    },
    _write_kv_call,
    _read_kv_call,
)


def _write_kv_op(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("method")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("call")) is not None:
        w.uint(2)
        KvCall.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_kv_op(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["method"] = r.uint()
            case 2:
                read["call"] = KvCall.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# One write of a transaction: the method it is, and its call.
KvOp = Message(
    "kv.Op",
    {
        # kv.set, kv.create, kv.take, kv.delete, kv.expire, kv.clear or kv.counters.add
        "method": (1, uint),
        "call": (2, KvCall),
    },
    _write_kv_op,
    _read_kv_op,
)


def _write_kv_tx(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("checks")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            KvCheck.write(w, item0)
        n += 1
    if (x := v.get("writes")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            KvOp.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_kv_tx(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [KvCheck.read(r) for _ in range(r.array())]
                r.leave()
                read["checks"] = items0
            case 2:
                items0 = [KvOp.read(r) for _ in range(r.array())]
                r.leave()
                read["writes"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A transaction across the wire: its reads' checks, then its writes, all
# applied or none. A failed check or write names its place in what.
KvTx = Message(
    "kv.Tx",
    {
        "checks": (1, list_(KvCheck)),
        "writes": (2, list_(KvOp)),
    },
    _write_kv_tx,
    _read_kv_tx,
)


def _write_metrics_plan(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("series")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("bytes")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("decoded")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    if (x := v.get("exceeds")) is not None:
        w.uint(4)
        MetricsExceeds.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_metrics_plan(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["series"] = r.uint()
            case 2:
                read["bytes"] = r.uint()
            case 3:
                read["decoded"] = r.uint()
            case 4:
                read["exceeds"] = MetricsExceeds.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# What a call would read, and the store's memory where its answer is more than that holds.
MetricsPlan = Message(
    "metrics.Plan",
    {
        "series": (1, uint),
        "bytes": (2, uint),
        "decoded": (3, uint),
        "exceeds": (4, MetricsExceeds),
    },
    _write_metrics_plan,
    _read_metrics_plan,
)


def _write_records_aggregate_asked(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        RecordsQuery.write(w, x)
        n += 1
    if (x := v.get("every")) is not None:
        w.uint(2)
        w.uint(x)
        n += 1
    if (x := v.get("by")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("stats")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("distinct")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("calendar")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("time_zone")) is not None:
        w.uint(7)
        w.str(x)
        n += 1
    if (x := v.get("fill")) is not None:
        w.uint(8)
        w.bool(x)
        n += 1
    if (x := v.get("percentiles")) is not None:
        w.uint(9)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            RecordsPercents.write(w, x[name0])
        n += 1
    w.close_map(head, n)


def _read_records_aggregate_asked(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = RecordsQuery.read(r)
            case 2:
                read["every"] = r.uint()
            case 3:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["by"] = items0
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["stats"] = items0
            case 5:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["distinct"] = items0
            case 6:
                read["calendar"] = r.str()
            case 7:
                read["time_zone"] = r.str()
            case 8:
                read["fill"] = r.bool()
            case 9:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = RecordsPercents.read(r)
                r.leave()
                read["percentiles"] = named0
            case _:
                r.skip()
    r.leave()
    return read


# A row for each span of every and each value of the keys of by.
RecordsAggregateAsked = Message(
    "records.AggregateAsked",
    {
        "query": (1, RecordsQuery),
        "every": (2, uint),
        "by": (3, list_(str_)),
        "stats": (4, list_(str_)),
        "distinct": (5, list_(str_)),
        # day, week or month: rows of a calendar in timeZone, in place of every
        "calendar": (6, str_),
        # an IANA name, UTC among them, which calendar takes
        "time_zone": (7, str_),
        # a row for every span of the range the stream keeps, an empty one counting 0
        "fill": (8, bool_),
        # the percentiles of each field's numbers
        "percentiles": (9, names(RecordsPercents)),
    },
    _write_records_aggregate_asked,
    _read_records_aggregate_asked,
)


def _write_search_open(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("name")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("fields")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SearchField.write(w, item0)
        n += 1
    if (x := v.get("filters")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("typo_tolerance")) is not None:
        w.uint(4)
        w.bool(x)
        n += 1
    if (x := v.get("dimensions")) is not None:
        w.uint(5)
        w.uint(x)
        n += 1
    if (x := v.get("recall")) is not None:
        w.uint(6)
        w.float(x)
        n += 1
    if (x := v.get("vector_weight")) is not None:
        w.uint(7)
        w.float(x)
        n += 1
    if (x := v.get("rerank")) is not None:
        w.uint(8)
        w.bool(x)
        n += 1
    if (x := v.get("manual")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("reindex")) is not None:
        w.uint(10)
        w.bool(x)
        n += 1
    if (x := v.get("database")) is not None:
        w.uint(11)
        w.uint(x)
        n += 1
    if (x := v.get("table")) is not None:
        w.uint(12)
        w.str(x)
        n += 1
    if (x := v.get("key")) is not None:
        w.uint(13)
        w.str(x)
        n += 1
    if (x := v.get("vector_column")) is not None:
        w.uint(14)
        w.str(x)
        n += 1
    if (x := v.get("layouts")) is not None:
        w.uint(15)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("keys")) is not None:
        w.uint(16)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("synonyms")) is not None:
        w.uint(17)
        w.map(len(x))
        for name0 in sorted(x):
            w.str(name0)
            w.str(x[name0])
        n += 1
    w.close_map(head, n)


def _read_search_open(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["name"] = r.str()
            case 2:
                items0 = [SearchField.read(r) for _ in range(r.array())]
                r.leave()
                read["fields"] = items0
            case 3:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["filters"] = items0
            case 4:
                read["typo_tolerance"] = r.bool()
            case 5:
                read["dimensions"] = r.uint()
            case 6:
                read["recall"] = r.float()
            case 7:
                read["vector_weight"] = r.float()
            case 8:
                read["rerank"] = r.bool()
            case 9:
                read["manual"] = r.bool()
            case 10:
                read["reindex"] = r.bool()
            case 11:
                read["database"] = r.uint()
            case 12:
                read["table"] = r.str()
            case 13:
                read["key"] = r.str()
            case 14:
                read["vector_column"] = r.str()
            case 15:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["layouts"] = items0
            case 16:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["keys"] = items0
            case 17:
                named0: dict[str, Any] = {}
                names0: set[str] = set()
                for _ in range(r.map()):
                    name0 = r.name(names0)
                    named0[name0] = r.str()
                r.leave()
                read["synonyms"] = named0
            case _:
                r.skip()
    r.leave()
    return read


# Opens an index, made the first time; one that holds other settings is
# changed to these, as docs/search/tables-many-and-rebuilds.md has it. A read
# connection opens an index only as it is. With a database, the index
# follows a table of it: its fields and filters are columns.
SearchOpen = Message(
    "search.Open",
    {
        # [a-z0-9][a-z0-9_-]{0,63}
        "name": (1, str_),
        # in order; none for a document that is its own text
        "fields": (2, list_(SearchField)),
        # the fields a search may filter by
        "filters": (3, list_(str_)),
        # on when absent
        "typo_tolerance": (4, bool_),
        # the vectors' dimensions; none for an index without vectors
        "dimensions": (5, uint),
        # above 0 and below 1; exact when absent
        "recall": (6, float_),
        # 0.5 when absent
        "vector_weight": (7, float_),
        "rerank": (8, bool_),
        # a change that needs reading again waits for reindex
        "manual": (9, bool_),
        # reads the index again beside itself
        "reindex": (10, bool_),
        # a database's handle: the index follows a table in its file
        "database": (11, uint),
        # the table a database's index follows
        "table": (12, str_),
        # the table's column of unique values; its primary key when absent
        "key": (13, str_),
        # the column of each row's vector, a blob of little-endian floats
        "vector_column": (14, str_),
        # the keyboard layouts its readers type with: ru and en, or none
        "layouts": (15, list_(str_)),
        # a key of several columns, in place of key: their values unique together
        "keys": (16, list_(str_)),
        # each short form, one word, with the phrase of 1 to 8 words it stands for
        "synonyms": (17, names(str_)),
    },
    _write_search_open,
    _read_search_open,
)


def _write_search_set_many(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("documents")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SearchDocument.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_search_set_many(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [SearchDocument.read(r) for _ in range(r.array())]
                r.leave()
                read["documents"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Documents set in one commit, all of them or none: 1,000 at most, and no more
# than one request body holds, 2 MiB from every SDK.
SearchSetMany = Message(
    "search.SetMany",
    {
        "handle": (1, uint),
        "documents": (2, list_(SearchDocument)),
    },
    _write_search_set_many,
    _read_search_set_many,
)


def _write_search_query(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("text")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("vector")) is not None:
        w.uint(3)
        w.bin(x)
        n += 1
    if (x := v.get("vector_weight")) is not None:
        w.uint(4)
        w.float(x)
        n += 1
    if (x := v.get("rerank")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    if (x := v.get("where")) is not None:
        w.uint(6)
        w.str(x)
        n += 1
    if (x := v.get("offset")) is not None:
        w.uint(7)
        w.uint(x)
        n += 1
    if (x := v.get("limit")) is not None:
        w.uint(8)
        w.uint(x)
        n += 1
    if (x := v.get("prefix")) is not None:
        w.uint(9)
        w.bool(x)
        n += 1
    if (x := v.get("prefix_every")) is not None:
        w.uint(10)
        w.bool(x)
        n += 1
    if (x := v.get("matches")) is not None:
        w.uint(11)
        w.str(x)
        n += 1
    if (x := v.get("min_similarity")) is not None:
        w.uint(12)
        w.float(x)
        n += 1
    if (x := v.get("statements")) is not None:
        w.uint(13)
        w.array(len(x))
        for item0 in x:
            SearchStatement.write(w, item0)
        n += 1
    if (x := v.get("total")) is not None:
        w.uint(14)
        w.bool(x)
        n += 1
    if (x := v.get("snippet")) is not None:
        w.uint(15)
        SearchCut.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_search_query(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["text"] = r.str()
            case 3:
                read["vector"] = r.bin()
            case 4:
                read["vector_weight"] = r.float()
            case 5:
                read["rerank"] = r.bool()
            case 6:
                read["where"] = r.str()
            case 7:
                read["offset"] = r.uint()
            case 8:
                read["limit"] = r.uint()
            case 9:
                read["prefix"] = r.bool()
            case 10:
                read["prefix_every"] = r.bool()
            case 11:
                read["matches"] = r.str()
            case 12:
                read["min_similarity"] = r.float()
            case 13:
                items0 = [SearchStatement.read(r) for _ in range(r.array())]
                r.leave()
                read["statements"] = items0
            case 14:
                read["total"] = r.bool()
            case 15:
                read["snippet"] = SearchCut.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A search: by `text`'s words, `vector`, or both, kept to what `where` passes.
SearchQuery = Message(
    "search.Query",
    {
        "handle": (1, uint),
        "text": (2, str_),
        "vector": (3, bin_),
        # this search's, in place of the index's
        "vector_weight": (4, float_),
        "rerank": (5, bool_),
        # the conditions, as docs/wire.md's "search's where" writes them
        "where": (6, str_),
        "offset": (7, uint),
        # 10 when absent; offset and limit together 1000 at most
        "limit": (8, uint),
        # the last word read as the start of a word too, as a search box types
        "prefix": (9, bool_),
        # every word read so, a document holding a word for each first; in place of prefix
        "prefix_every": (10, bool_),
        # utf8, utf16 or chars: each hit says where it matched, counted in that unit
        "matches": (11, str_),
        # the least cosine a document's vector has for the vector to find it
        "min_similarity": (12, float_),
        # what where's {"statement": n} names, by its place
        "statements": (13, list_(SearchStatement)),
        # counts what it finds as well, exactly up to 10,000; invalid beside a vector
        "total": (14, bool_),
        # each hit's snippet of a field, around its first match there
        "snippet": (15, SearchCut),
    },
    _write_search_query,
    _read_search_query,
)


def _write_search_snippet(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("text")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("marks")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SearchMark.write(w, item0)
        n += 1
    if (x := v.get("item")) is not None:
        w.uint(3)
        w.uint(x)
        n += 1
    w.close_map(head, n)


def _read_search_snippet(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["text"] = r.str()
            case 2:
                items0 = [SearchMark.read(r) for _ in range(r.array())]
                r.leave()
                read["marks"] = items0
            case 3:
                read["item"] = r.uint()
            case _:
                r.skip()
    r.leave()
    return read


# The piece of a field around a hit's first match there, the field's own
# text with … where it was cut; its start, without marks, where the hit
# matched elsewhere or by its vector alone.
SearchSnippet = Message(
    "search.Snippet",
    {
        "text": (1, str_),
        # every match inside text, in its order, counted in the cut's unit
        "marks": (2, list_(SearchMark)),
        # the string's place in a field that holds a list
        "item": (3, uint),
    },
    _write_search_snippet,
    _read_search_snippet,
)


def _write_search_among(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("query")) is not None:
        w.uint(1)
        SearchQuery.write(w, x)
        n += 1
    if (x := v.get("boost")) is not None:
        w.uint(2)
        w.float(x)
        n += 1
    w.close_map(head, n)


def _read_search_among(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["query"] = SearchQuery.read(r)
            case 2:
                read["boost"] = r.float()
            case _:
                r.skip()
    r.leave()
    return read


# One index a ManyQuery asks, and its search as a query of it alone says it:
# its where, offset, limit, prefix, matches and snippet; its own text,
# vector or total are invalid.
SearchAmong = Message(
    "search.Among",
    {
        # offset and limit together 1000 at most, limit 10 when absent
        "query": (1, SearchQuery),
        # what its hits weigh in merged, above 0; 1 when absent
        "boost": (2, float_),
    },
    _write_search_among,
    _read_search_among,
)


def _write_sql_track(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("tables")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SqlTracked.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_sql_track(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                items0 = [SqlTracked.read(r) for _ in range(r.array())]
                r.leave()
                read["tables"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# What the client's handles declare of their tables, so that a write of
# anybody's keeps their histories and an undo raises their versions: until
# the store closes, the last said of a table standing.
SqlTrack = Message(
    "sql.Track",
    {
        "handle": (1, uint),
        "tables": (2, list_(SqlTracked)),
    },
    _write_sql_track,
    _read_sql_track,
)


def _write_config_line(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("path")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("from")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("over")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("given")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            ConfigGiven.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_config_line(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["path"] = r.str()
            case 2:
                read["value"] = r.str()
            case 3:
                read["from"] = r.str()
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["over"] = items0
            case 5:
                items0 = [ConfigGiven.read(r) for _ in range(r.array())]
                r.leave()
                read["given"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A setting's line of explain.
ConfigLine = Message(
    "config.Line",
    {
        "path": (1, str_),
        # as JSON, a span spelled, a secret as ***
        "value": (2, str_),
        "from": (3, str_),
        # the values it went over, newest first
        "over": (4, list_(str_)),
        # every value it was given, newest first: its own, then the ones it went over
        "given": (5, list_(ConfigGiven)),
    },
    _write_config_line,
    _read_config_line,
)


def _write_search_hit(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("id")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("score")) is not None:
        w.uint(3)
        w.float(x)
        n += 1
    if (x := v.get("row")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            sql_value.write(w, item0)
        n += 1
    if (x := v.get("matches")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            SearchMatch.write(w, item0)
        n += 1
    if (x := v.get("text_score")) is not None:
        w.uint(6)
        w.float(x)
        n += 1
    if (x := v.get("similarity")) is not None:
        w.uint(7)
        w.float(x)
        n += 1
    if (x := v.get("snippet")) is not None:
        w.uint(8)
        SearchSnippet.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_search_hit(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["id"] = r.str()
            case 2:
                read["value"] = r.str()
            case 3:
                read["score"] = r.float()
            case 4:
                items0 = [sql_value.read(r) for _ in range(r.array())]
                r.leave()
                read["row"] = items0
            case 5:
                items0 = [SearchMatch.read(r) for _ in range(r.array())]
                r.leave()
                read["matches"] = items0
            case 6:
                read["text_score"] = r.float()
            case 7:
                read["similarity"] = r.float()
            case 8:
                read["snippet"] = SearchSnippet.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# A hit: a document and its value, or a table's row, a value a column of
# the answer's columns, as sql.Rows holds one, where the search's words
# matched it when the query asked, and what each half of the search gave it.
SearchHit = Message(
    "search.Hit",
    {
        "id": (1, str_),
        # null for a table's row
        "value": (2, str_),
        "score": (3, float_),
        "row": (4, list_(sql_value)),
        "matches": (5, list_(SearchMatch)),
        # its words' score, where they found it among their best
        "text_score": (6, float_),
        # its vector's cosine with the search's, where both have one
        "similarity": (7, float_),
        # when the query asked for one and the hit holds the field
        "snippet": (8, SearchSnippet),
    },
    _write_search_hit,
    _read_search_hit,
)


def _write_search_found(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("hits")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SearchHit.write(w, item0)
        n += 1
    if (x := v.get("corrected")) is not None:
        w.uint(2)
        w.str(x)
        n += 1
    if (x := v.get("columns")) is not None:
        w.uint(3)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("total")) is not None:
        w.uint(4)
        SearchTotal.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_search_found(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SearchHit.read(r) for _ in range(r.array())]
                r.leave()
                read["hits"] = items0
            case 2:
                read["corrected"] = r.str()
            case 3:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case 4:
                read["total"] = SearchTotal.read(r)
            case _:
                r.skip()
    r.leave()
    return read


SearchFound = Message(
    "search.Found",
    {
        "hits": (1, list_(SearchHit)),
        # the text the search read in fact, when a word was misspelt
        "corrected": (2, str_),
        # the columns of a table's index's rows
        "columns": (3, list_(str_)),
        # how many it finds, when the query asked
        "total": (4, SearchTotal),
    },
    _write_search_found,
    _read_search_found,
)


def _write_search_many_query(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("text")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("among")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SearchAmong.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_search_many_query(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["text"] = r.str()
            case 2:
                items0 = [SearchAmong.read(r) for _ in range(r.array())]
                r.leave()
                read["among"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# One question asked of several indexes in one call, as a "find anything"
# box asks it: the store's indexes of documents searched in one snapshot of
# search.db, a table's index in a snapshot of its database's file.
SearchManyQuery = Message(
    "search.ManyQuery",
    {
        # every index's, as a query's text
        "text": (1, str_),
        # 1 to 32, in order; the same index twice with another where
        "among": (2, list_(SearchAmong)),
    },
    _write_search_many_query,
    _read_search_many_query,
)


def _write_search_group(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("index")) is not None:
        w.uint(1)
        w.str(x)
        n += 1
    if (x := v.get("hits")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SearchHit.write(w, item0)
        n += 1
    if (x := v.get("corrected")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("columns")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("more")) is not None:
        w.uint(5)
        w.bool(x)
        n += 1
    if (x := v.get("failure")) is not None:
        w.uint(6)
        Failure.write(w, x)
        n += 1
    w.close_map(head, n)


def _read_search_group(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["index"] = r.str()
            case 2:
                items0 = [SearchHit.read(r) for _ in range(r.array())]
                r.leave()
                read["hits"] = items0
            case 3:
                read["corrected"] = r.str()
            case 4:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["columns"] = items0
            case 5:
                read["more"] = r.bool()
            case 6:
                read["failure"] = Failure.read(r)
            case _:
                r.skip()
    r.leave()
    return read


# An index's hits, the best by its own scores first, or why its search failed.
SearchGroup = Message(
    "search.Group",
    {
        # the index's name
        "index": (1, str_),
        # none where it failed
        "hits": (2, list_(SearchHit)),
        # as search.Found's
        "corrected": (3, str_),
        # the columns of a table's index's rows
        "columns": (4, list_(str_)),
        # the index has hits past the group's offset and limit
        "more": (5, bool_),
        # why its search failed
        "failure": (6, Failure),
    },
    _write_search_group,
    _read_search_group,
)


def _write_config_value(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("handle")) is not None:
        w.uint(1)
        w.uint(x)
        n += 1
    if (x := v.get("version")) is not None:
        w.uint(2)
        w.int(x)
        n += 1
    if (x := v.get("value")) is not None:
        w.uint(3)
        w.str(x)
        n += 1
    if (x := v.get("lines")) is not None:
        w.uint(4)
        w.array(len(x))
        for item0 in x:
            ConfigLine.write(w, item0)
        n += 1
    if (x := v.get("notes")) is not None:
        w.uint(5)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    if (x := v.get("unknown")) is not None:
        w.uint(6)
        w.array(len(x))
        for item0 in x:
            w.str(item0)
        n += 1
    w.close_map(head, n)


def _read_config_value(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                read["handle"] = r.uint()
            case 2:
                read["version"] = r.int()
            case 3:
                read["value"] = r.str()
            case 4:
                items0 = [ConfigLine.read(r) for _ in range(r.array())]
                r.leave()
                read["lines"] = items0
            case 5:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["notes"] = items0
            case 6:
                items0 = [r.str() for _ in range(r.array())]
                r.leave()
                read["unknown"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# A config's value at a version of its changes, and where each setting's
# value came from.
ConfigValue = Message(
    "config.Value",
    {
        "handle": (1, uint),
        "version": (2, int_),
        # the settings, each span its milliseconds, each secret its text
        "value": (3, str_),
        "lines": (4, list_(ConfigLine)),
        # what was read and not used, each with why
        "notes": (5, list_(str_)),
        # the notes among them of variables that name no setting, which the SDK that
        "unknown": (6, list_(str_)),
    },
    _write_config_value,
    _read_config_value,
)


def _write_search_many_found(w: Writer, v: Mapping[str, Any]) -> None:
    head = w.open_map()
    n = 0
    if (x := v.get("groups")) is not None:
        w.uint(1)
        w.array(len(x))
        for item0 in x:
            SearchGroup.write(w, item0)
        n += 1
    if (x := v.get("merged")) is not None:
        w.uint(2)
        w.array(len(x))
        for item0 in x:
            SearchMerged.write(w, item0)
        n += 1
    w.close_map(head, n)


def _read_search_many_found(r: Reader) -> dict[str, Any]:
    read: dict[str, Any] = {}
    seen: set[int] = set()
    for _ in range(r.map()):
        match r.field(seen):
            case 1:
                items0 = [SearchGroup.read(r) for _ in range(r.array())]
                r.leave()
                read["groups"] = items0
            case 2:
                items0 = [SearchMerged.read(r) for _ in range(r.array())]
                r.leave()
                read["merged"] = items0
            case _:
                r.skip()
    r.leave()
    return read


# Each index's group in the order asked, and every group's hits in one
# order, by reciprocal rank fusion: the hit at rank r of its index, from 1
# and counting its group's offset, weighs boost / (60 + r); equal weights by
# the group asked first, then rank.
SearchManyFound = Message(
    "search.ManyFound",
    {
        "groups": (1, list_(SearchGroup)),
        "merged": (2, list_(SearchMerged)),
    },
    _write_search_many_found,
    _read_search_many_found,
)


messages: dict[str, Message] = {
    "backup.Write": BackupWrite,
    "backup.Piece": BackupPiece,
    "backup.Written": BackupWritten,
    "blobs.Builds": BlobsBuilds,
    "blobs.S3": BlobsS3,
    "blobs.At": BlobsAt,
    "blobs.Info": BlobsInfo,
    "blobs.Write": BlobsWrite,
    "blobs.Written": BlobsWritten,
    "blobs.Piece": BlobsPiece,
    "blobs.Got": BlobsGot,
    "blobs.Read": BlobsRead,
    "blobs.Head": BlobsHead,
    "blobs.Delete": BlobsDelete,
    "blobs.Move": BlobsMove,
    "blobs.Expire": BlobsExpire,
    "blobs.Found": BlobsFound,
    "blobs.List": BlobsList,
    "blobs.Page": BlobsPage,
    "blobs.Folder": BlobsFolder,
    "blobs.Usage": BlobsUsage,
    "blobs.Reserve": BlobsReserve,
    "blobs.Slot": BlobsSlot,
    "blobs.SlotFound": BlobsSlotFound,
    "blobs.SlotAt": BlobsSlotAt,
    "blobs.Link": BlobsLink,
    "blobs.Linked": BlobsLinked,
    "blobs.SetMaxSize": BlobsSetMaxSize,
    "blobs.Trim": BlobsTrim,
    "blobs.Trimmed": BlobsTrimmed,
    "blobs.Directory": BlobsDirectory,
    "blobs.Scanned": BlobsScanned,
    "blobs.Since": BlobsSince,
    "blobs.Change": BlobsChange,
    "blobs.Changes": BlobsChanges,
    "blobs.Claim": BlobsClaim,
    "channels.Publish": ChannelsPublish,
    "channels.Subscribe": ChannelsSubscribe,
    "channels.Branch": ChannelsBranch,
    "channels.Count": ChannelsCount,
    "channels.Message": ChannelsMessage,
    "config.Open": ConfigOpen,
    "config.Origin": ConfigOrigin,
    "config.Update": ConfigUpdate,
    "config.Reset": ConfigReset,
    "Hello": Hello,
    "Welcome": Welcome,
    "store.Options": StoreOptions,
    "GoAway": GoAway,
    "Failure": Failure,
    "Handle": Handle,
    "Empty": Empty,
    "jobs.Concurrency": JobsConcurrency,
    "jobs.Calendar": JobsCalendar,
    "jobs.Backoff": JobsBackoff,
    "jobs.Rate": JobsRate,
    "jobs.Quiet": JobsQuiet,
    "jobs.QueueOpen": JobsQueueOpen,
    "jobs.ScheduleOpen": JobsScheduleOpen,
    "jobs.AlertOpen": JobsAlertOpen,
    "jobs.Alert": JobsAlert,
    "jobs.Call": JobsCall,
    "jobs.Id": JobsId,
    "jobs.Changed": JobsChanged,
    "jobs.Gather": JobsGather,
    "jobs.Gathered": JobsGathered,
    "jobs.Job": JobsJob,
    "jobs.List": JobsList,
    "jobs.Page": JobsPage,
    "jobs.Counts": JobsCounts,
    "jobs.Work": JobsWork,
    "jobs.Held": JobsHeld,
    "jobs.Answer": JobsAnswer,
    "jobs.Step": JobsStep,
    "jobs.Kept": JobsKept,
    "jobs.Await": JobsAwait,
    "jobs.Awaited": JobsAwaited,
    "jobs.AnswerTo": JobsAnswerTo,
    "jobs.Settle": JobsSettle,
    "jobs.Runs": JobsRuns,
    "jobs.PastRun": JobsPastRun,
    "jobs.RunsPage": JobsRunsPage,
    "jobs.Op": JobsOp,
    "jobs.Tx": JobsTx,
    "jobs.TxResults": JobsTxResults,
    "kv.BucketOpen": KvBucketOpen,
    "kv.Entry": KvEntry,
    "kv.Written": KvWritten,
    "kv.Found": KvFound,
    "kv.Resealed": KvResealed,
    "kv.Branch": KvBranch,
    "kv.List": KvList,
    "kv.Page": KvPage,
    "kv.CountersOpen": KvCountersOpen,
    "kv.Count": KvCount,
    "kv.RateLimitOpen": KvRateLimitOpen,
    "kv.Window": KvWindow,
    "kv.QuotaOpen": KvQuotaOpen,
    "kv.WindowUse": KvWindowUse,
    "kv.Allowance": KvAllowance,
    "kv.OnceOpen": KvOnceOpen,
    "kv.Answer": KvAnswer,
    "kv.Kept": KvKept,
    "kv.Check": KvCheck,
    "kv.Outcome": KvOutcome,
    "kv.TxResults": KvTxResults,
    "locks.Hold": LocksHold,
    "locks.Held": LocksHeld,
    "locks.Renew": LocksRenew,
    "locks.Lease": LocksLease,
    "locks.StateAsked": LocksStateAsked,
    "locks.State": LocksState,
    "metrics.Condition": MetricsCondition,
    "metrics.Query": MetricsQuery,
    "metrics.Series": MetricsSeries,
    "metrics.Read": MetricsRead,
    "metrics.Newest": MetricsNewest,
    "metrics.Latest": MetricsLatest,
    "metrics.AggregateAsked": MetricsAggregateAsked,
    "metrics.Bucket": MetricsBucket,
    "metrics.Group": MetricsGroup,
    "metrics.Aggregates": MetricsAggregates,
    "metrics.CompareAsked": MetricsCompareAsked,
    "metrics.Compared": MetricsCompared,
    "metrics.ComparedGroup": MetricsComparedGroup,
    "metrics.ComparedGroups": MetricsComparedGroups,
    "metrics.Exceeds": MetricsExceeds,
    "metrics.NewSeries": MetricsNewSeries,
    "metrics.Ingest": MetricsIngest,
    "metrics.Replace": MetricsReplace,
    "metrics.Exposition": MetricsExposition,
    "metrics.Upload": MetricsUpload,
    "metrics.IngestUpload": MetricsIngestUpload,
    "metrics.Piece": MetricsPiece,
    "metrics.PageAsked": MetricsPageAsked,
    "metrics.Name": MetricsName,
    "metrics.NamePage": MetricsNamePage,
    "metrics.TextPage": MetricsTextPage,
    "metrics.Description": MetricsDescription,
    "metrics.NameAsked": MetricsNameAsked,
    "metrics.SeriesNamed": MetricsSeriesNamed,
    "metrics.Deleted": MetricsDeleted,
    "metrics.Damage": MetricsDamage,
    "metrics.Damages": MetricsDamages,
    "metrics.Session": MetricsSession,
    "metrics.Instrument": MetricsInstrument,
    "metrics.Set": MetricsSet,
    "metrics.Change": MetricsChange,
    "metrics.Batch": MetricsBatch,
    "metrics.Refused": MetricsRefused,
    "metrics.Ack": MetricsAck,
    "records.Open": RecordsOpen,
    "records.NewEvent": RecordsNewEvent,
    "records.Append": RecordsAppend,
    "records.Appended": RecordsAppended,
    "records.Event": RecordsEvent,
    "records.Condition": RecordsCondition,
    "records.Statement": RecordsStatement,
    "records.Query": RecordsQuery,
    "records.Page": RecordsPage,
    "records.Count": RecordsCount,
    "records.TopAsked": RecordsTopAsked,
    "records.Top": RecordsTop,
    "records.Tops": RecordsTops,
    "records.LargestAsked": RecordsLargestAsked,
    "records.Events": RecordsEvents,
    "records.Percents": RecordsPercents,
    "records.Percentile": RecordsPercentile,
    "records.Percentiles": RecordsPercentiles,
    "records.Stats": RecordsStats,
    "records.Row": RecordsRow,
    "records.Rows": RecordsRows,
    "records.SessionsAsked": RecordsSessionsAsked,
    "records.Session": RecordsSession,
    "records.Sessions": RecordsSessions,
    "records.Stream": RecordsStream,
    "records.Streams": RecordsStreams,
    "records.FieldsAsked": RecordsFieldsAsked,
    "records.NameCount": RecordsNameCount,
    "records.FieldInfo": RecordsFieldInfo,
    "records.StreamFields": RecordsStreamFields,
    "records.FieldNamesAsked": RecordsFieldNamesAsked,
    "records.Names": RecordsNames,
    "records.PollAsked": RecordsPollAsked,
    "records.Batch": RecordsBatch,
    "records.TailBatch": RecordsTailBatch,
    "records.Piece": RecordsPiece,
    "records.Dropped": RecordsDropped,
    "records.Damage": RecordsDamage,
    "records.Damages": RecordsDamages,
    "search.Field": SearchField,
    "search.Set": SearchSet,
    "search.Document": SearchDocument,
    "search.Key": SearchKey,
    "search.Deleted": SearchDeleted,
    "search.Got": SearchGot,
    "search.Cut": SearchCut,
    "search.Statement": SearchStatement,
    "search.Mark": SearchMark,
    "search.Match": SearchMatch,
    "search.Total": SearchTotal,
    "search.Status": SearchStatus,
    "search.Name": SearchName,
    "search.Dropped": SearchDropped,
    "search.Index": SearchIndex,
    "search.Listed": SearchListed,
    "search.Merged": SearchMerged,
    "server.Clock": ServerClock,
    "sql.Migration": SqlMigration,
    "sql.Open": SqlOpen,
    "sql.Text": SqlText,
    "sql.History": SqlHistory,
    "sql.Statement": SqlStatement,
    "sql.Reader": SqlReader,
    "sql.Order": SqlOrder,
    "sql.Query": SqlQuery,
    "sql.Rows": SqlRows,
    "sql.Column": SqlColumn,
    "sql.Columns": SqlColumns,
    "sql.Done": SqlDone,
    "sql.Batch": SqlBatch,
    "sql.Batched": SqlBatched,
    "sql.TxOpen": SqlTxOpen,
    "sql.TxCall": SqlTxCall,
    "sql.TxAnswer": SqlTxAnswer,
    "sql.DescribedColumn": SqlDescribedColumn,
    "sql.Described": SqlDescribed,
    "sql.Mirror": SqlMirror,
    "sql.Diff": SqlDiff,
    "sql.Begin": SqlBegin,
    "sql.Add": SqlAdd,
    "sql.Run": SqlRun,
    "sql.Live": SqlLive,
    "sql.Seen": SqlSeen,
    "sql.Current": SqlCurrent,
    "sql.Changes": SqlChanges,
    "sql.Change": SqlChange,
    "sql.Expect": SqlExpect,
    "sql.LogOpen": SqlLogOpen,
    "sql.LogAppend": SqlLogAppend,
    "sql.LogAppended": SqlLogAppended,
    "sql.LogRead": SqlLogRead,
    "sql.LogEntry": SqlLogEntry,
    "sql.LogReset": SqlLogReset,
    "sql.LogPage": SqlLogPage,
    "sql.LogCompact": SqlLogCompact,
    "sql.LogDelete": SqlLogDelete,
    "sql.LogDrop": SqlLogDrop,
    "sql.Dropped": SqlDropped,
    "sql.TableFollow": SqlTableFollow,
    "sql.TableRead": SqlTableRead,
    "sql.TableChange": SqlTableChange,
    "sql.TableChanges": SqlTableChanges,
    "sql.TableUnfollow": SqlTableUnfollow,
    "sql.Undoable": SqlUndoable,
    "sql.UndoId": SqlUndoId,
    "sql.Undo": SqlUndo,
    "sql.Skipped": SqlSkipped,
    "sql.Undone": SqlUndone,
    "sql.RowChange": SqlRowChange,
    "sql.RowChanges": SqlRowChanges,
    "sql.Tracked": SqlTracked,
    "sql.MirrorPart": SqlMirrorPart,
    "sql.Fork": SqlFork,
    "sql.DropFork": SqlDropFork,
    "blobs.Open": BlobsOpen,
    "blobs.Filled": BlobsFilled,
    "channels.Batch": ChannelsBatch,
    "config.Given": ConfigGiven,
    "kv.Call": KvCall,
    "kv.Op": KvOp,
    "kv.Tx": KvTx,
    "metrics.Plan": MetricsPlan,
    "records.AggregateAsked": RecordsAggregateAsked,
    "search.Open": SearchOpen,
    "search.SetMany": SearchSetMany,
    "search.Query": SearchQuery,
    "search.Snippet": SearchSnippet,
    "search.Among": SearchAmong,
    "sql.Track": SqlTrack,
    "config.Line": ConfigLine,
    "search.Hit": SearchHit,
    "search.Found": SearchFound,
    "search.ManyQuery": SearchManyQuery,
    "search.Group": SearchGroup,
    "config.Value": ConfigValue,
    "search.ManyFound": SearchManyFound,
}
"""Every message by its name in the schema."""

declared: dict[int, tuple[str, Message, Message, str, bool]] = {
    0x0801: ("backup.write", BackupWrite, BackupPiece, "download", True),
    0x0401: ("blobs.open", BlobsOpen, Handle, "call", False),
    0x0402: ("blobs.put", BlobsWrite, BlobsWritten, "call", True),
    0x0403: ("blobs.upload", BlobsWrite, BlobsWritten, "exchange", True),
    0x0404: ("blobs.get", BlobsAt, BlobsGot, "call", False),
    0x0405: ("blobs.head", BlobsAt, BlobsHead, "call", False),
    0x0406: ("blobs.delete", BlobsDelete, Empty, "call", True),
    0x0407: ("blobs.copy", BlobsMove, BlobsInfo, "call", True),
    0x0408: ("blobs.rename", BlobsMove, BlobsInfo, "call", True),
    0x0409: ("blobs.expire", BlobsExpire, BlobsFound, "call", True),
    0x040A: ("blobs.list", BlobsList, BlobsPage, "call", False),
    0x040B: ("blobs.usage", BlobsFolder, BlobsUsage, "call", False),
    0x040C: ("blobs.clear", BlobsFolder, Empty, "call", True),
    0x040D: ("blobs.read", BlobsRead, BlobsPiece, "download", False),
    0x040E: ("blobs.directory", BlobsDirectory, Handle, "call", False),
    0x040F: ("blobs.scan", BlobsFolder, BlobsScanned, "call", True),
    0x0410: ("blobs.changes", BlobsSince, BlobsChanges, "call", False),
    0x0411: ("blobs.forget", BlobsFolder, Empty, "call", True),
    0x0412: ("blobs.getOrCreate", BlobsClaim, BlobsFilled, "handover", True),
    0x0413: ("blobs.setMaxSize", BlobsSetMaxSize, Empty, "call", True),
    0x0414: ("blobs.trim", BlobsTrim, BlobsTrimmed, "call", True),
    0x0415: ("blobs.reserve", BlobsReserve, BlobsSlot, "call", True),
    0x0416: ("blobs.slot", BlobsAt, BlobsSlotFound, "call", False),
    0x0417: ("blobs.commit", BlobsSlotAt, BlobsInfo, "call", True),
    0x0418: ("blobs.cancel", BlobsSlotAt, Empty, "call", True),
    0x0419: ("blobs.link", BlobsLink, BlobsLinked, "call", False),
    0x041A: ("blobs.slotLink", BlobsSlotAt, BlobsLinked, "call", True),
    0x041B: ("blobs.check", BlobsSlotAt, BlobsFound, "call", True),
    0x0A01: ("channels.publish", ChannelsPublish, Empty, "call", True),
    0x0A02: ("channels.subscribe", ChannelsSubscribe, ChannelsBatch, "download", False),
    0x0A03: ("channels.subscribers", ChannelsBranch, ChannelsCount, "call", False),
    0x0701: ("config.open", ConfigOpen, ConfigValue, "call", False),
    0x0702: ("config.follow", Handle, ConfigValue, "download", False),
    0x0703: ("config.update", ConfigUpdate, ConfigValue, "call", True),
    0x0704: ("config.reset", ConfigReset, ConfigValue, "call", True),
    0x0705: ("config.load", ConfigOpen, ConfigValue, "call", False),
    0x0201: ("jobs.queue.open", JobsQueueOpen, Handle, "call", False),
    0x0202: ("jobs.schedule.open", JobsScheduleOpen, Handle, "call", True),
    0x0203: ("jobs.add", JobsCall, JobsChanged, "call", True),
    0x0204: ("jobs.set", JobsCall, Empty, "call", True),
    0x0205: ("jobs.update", JobsCall, JobsChanged, "call", True),
    0x0206: ("jobs.cancel", JobsId, JobsChanged, "call", True),
    0x0207: ("jobs.get", JobsId, JobsJob, "call", False),
    0x0208: ("jobs.list", JobsList, JobsPage, "call", False),
    0x0209: ("jobs.work", JobsWork, JobsHeld, "exchange", True),
    0x020A: ("jobs.step", JobsStep, JobsKept, "call", True),
    0x020B: ("jobs.keep", JobsStep, Empty, "call", True),
    0x020C: ("jobs.watch", JobsId, JobsJob, "download", False),
    0x020D: ("jobs.tx", JobsTx, JobsTxResults, "call", True),
    0x020E: ("jobs.counts", Handle, JobsCounts, "call", False),
    0x020F: ("jobs.upsert", JobsCall, JobsChanged, "call", True),
    0x0210: ("jobs.runNow", Handle, Empty, "call", True),
    0x0211: ("jobs.gather", JobsGather, JobsGathered, "call", True),
    0x0212: ("jobs.alert.open", JobsAlertOpen, Handle, "call", True),
    0x0213: ("jobs.alert.get", Handle, JobsAlert, "call", False),
    0x0220: ("jobs.await", JobsAwait, JobsAwaited, "call", False),
    0x0221: ("jobs.answer", JobsAnswerTo, JobsChanged, "call", True),
    0x0222: ("jobs.settle", JobsSettle, JobsChanged, "call", True),
    0x0223: ("jobs.runs", JobsRuns, JobsRunsPage, "call", False),
    0x0101: ("kv.bucket.open", KvBucketOpen, Handle, "call", False),
    0x0102: ("kv.get", KvCall, KvEntry, "call", False),
    0x0103: ("kv.has", KvCall, KvFound, "call", False),
    0x0104: ("kv.set", KvCall, KvWritten, "call", True),
    0x0105: ("kv.create", KvCall, KvWritten, "call", True),
    0x0106: ("kv.take", KvCall, KvEntry, "call", True),
    0x0107: ("kv.delete", KvCall, KvFound, "call", True),
    0x0108: ("kv.expire", KvCall, KvFound, "call", True),
    0x0109: ("kv.clear", KvBranch, Empty, "call", True),
    0x010A: ("kv.list", KvList, KvPage, "call", False),
    0x010B: ("kv.reseal", KvBranch, KvResealed, "call", True),
    0x010C: ("kv.count", KvBranch, KvCount, "call", False),
    0x0110: ("kv.counters.open", KvCountersOpen, Handle, "call", False),
    0x0111: ("kv.counters.add", KvCall, KvCount, "call", True),
    0x0112: ("kv.counters.get", KvCall, KvCount, "call", False),
    0x0113: ("kv.counters.delete", KvCall, KvFound, "call", True),
    0x0114: ("kv.counters.clear", KvBranch, Empty, "call", True),
    0x0120: ("kv.rateLimit.open", KvRateLimitOpen, Handle, "call", False),
    0x0121: ("kv.quota.open", KvQuotaOpen, Handle, "call", False),
    0x0122: ("kv.allow", KvCall, KvAllowance, "call", True),
    0x0123: ("kv.peek", KvCall, KvAllowance, "call", False),
    0x0124: ("kv.reset", KvCall, Empty, "call", True),
    0x0125: ("kv.refund", KvCall, Empty, "call", True),
    0x0126: ("kv.pause", KvCall, Empty, "call", True),
    0x0127: ("kv.charge", KvCall, KvAllowance, "call", True),
    0x0130: ("kv.once.open", KvOnceOpen, Handle, "call", False),
    0x0131: ("kv.once.run", KvCall, KvAnswer, "handover", True),
    0x0132: ("kv.once.get", KvCall, KvAnswer, "call", False),
    0x0133: ("kv.once.delete", KvCall, KvFound, "call", True),
    0x0135: ("kv.once.claim", KvCall, KvAnswer, "call", True),
    0x0136: ("kv.once.keep", KvKept, Empty, "call", True),
    0x0140: ("kv.tx", KvTx, KvTxResults, "call", True),
    0x0901: ("locks.hold", LocksHold, LocksHeld, "call", True),
    0x0902: ("locks.renew", LocksRenew, Empty, "call", True),
    0x0903: ("locks.release", LocksLease, Empty, "call", True),
    0x0904: ("locks.state", LocksStateAsked, LocksState, "call", False),
    0x0601: ("metrics.read", MetricsQuery, MetricsRead, "download", False),
    0x0602: ("metrics.latest", MetricsQuery, MetricsLatest, "download", False),
    0x0603: ("metrics.aggregate", MetricsAggregateAsked, MetricsAggregates, "download", False),
    0x0604: ("metrics.explain", MetricsAggregateAsked, MetricsPlan, "call", False),
    0x0605: ("metrics.names", MetricsPageAsked, MetricsNamePage, "call", False),
    0x0606: ("metrics.labelNames", MetricsPageAsked, MetricsTextPage, "call", False),
    0x0607: ("metrics.labelValues", MetricsPageAsked, MetricsTextPage, "call", False),
    0x0608: ("metrics.description", MetricsNameAsked, MetricsDescription, "call", False),
    0x0609: ("metrics.damaged", Empty, MetricsDamages, "call", False),
    0x060A: ("metrics.ingest", MetricsIngest, Empty, "call", True),
    0x060B: ("metrics.describe", MetricsDescription, Empty, "call", True),
    0x060C: ("metrics.delete", MetricsSeriesNamed, MetricsDeleted, "call", True),
    0x060D: ("metrics.flush", Empty, Empty, "call", True),
    0x060E: ("metrics.instruments", MetricsSession, MetricsAck, "exchange", True),
    0x060F: ("metrics.ingestPrometheus", MetricsExposition, Empty, "call", True),
    0x0610: ("metrics.uploadPrometheus", MetricsUpload, Empty, "exchange", True),
    0x0611: ("metrics.replace", MetricsReplace, Empty, "call", True),
    0x0612: ("metrics.upload", MetricsIngestUpload, Empty, "exchange", True),
    0x0613: ("metrics.compare", MetricsCompareAsked, MetricsCompared, "call", False),
    0x0614: ("metrics.compareGroups", MetricsCompareAsked, MetricsComparedGroups, "download", False),
    0x0501: ("records.open", RecordsOpen, Handle, "call", False),
    0x0502: ("records.append", RecordsAppend, RecordsAppended, "call", True),
    0x0503: ("records.list", RecordsQuery, RecordsPage, "call", False),
    0x0504: ("records.count", RecordsQuery, RecordsCount, "call", False),
    0x0505: ("records.top", RecordsTopAsked, RecordsTops, "call", False),
    0x0506: ("records.aggregate", RecordsAggregateAsked, RecordsRows, "call", False),
    0x0507: ("records.streams", Empty, RecordsStreams, "call", False),
    0x0508: ("records.fieldNames", RecordsFieldNamesAsked, RecordsNames, "call", False),
    0x0509: ("records.poll", RecordsPollAsked, RecordsBatch, "call", False),
    0x050A: ("records.tail", RecordsQuery, RecordsTailBatch, "download", False),
    0x050B: ("records.lines", Handle, RecordsDropped, "exchange", True),
    0x050C: ("records.damaged", Empty, RecordsDamages, "call", False),
    0x050D: ("records.drop", RecordsDamage, Empty, "call", True),
    0x050E: ("records.fields", RecordsFieldsAsked, RecordsStreamFields, "call", False),
    0x050F: ("records.largest", RecordsLargestAsked, RecordsEvents, "call", False),
    0x0510: ("records.delete", RecordsQuery, RecordsCount, "call", True),
    0x0511: ("records.sessions", RecordsSessionsAsked, RecordsSessions, "call", False),
    0x0B01: ("search.open", SearchOpen, Handle, "call", False),
    0x0B02: ("search.set", SearchSet, Empty, "call", True),
    0x0B03: ("search.setMany", SearchSetMany, Empty, "call", True),
    0x0B04: ("search.delete", SearchKey, SearchDeleted, "call", True),
    0x0B05: ("search.get", SearchKey, SearchGot, "call", False),
    0x0B06: ("search.search", SearchQuery, SearchFound, "call", False),
    0x0B07: ("search.status", Handle, SearchStatus, "call", False),
    0x0B08: ("search.dropIndex", SearchName, SearchDropped, "call", True),
    0x0B09: ("search.list", Empty, SearchListed, "call", False),
    0x0B0A: ("search.searchMany", SearchManyQuery, SearchManyFound, "call", False),
    0x0001: ("server.stop", Empty, Empty, "call", True),
    0x0002: ("server.clock", ServerClock, ServerClock, "call", True),
    0x0301: ("sql.open", SqlOpen, Handle, "call", False),
    0x0302: ("sql.query", SqlQuery, SqlRows, "download", False),
    0x0303: ("sql.exec", SqlStatement, SqlDone, "call", True),
    0x0304: ("sql.batch", SqlBatch, SqlBatched, "call", True),
    0x0305: ("sql.tx", SqlTxOpen, SqlTxAnswer, "exchange", True),
    0x0306: ("sql.columns", SqlStatement, SqlColumns, "download", False),
    0x0307: ("sql.describe", SqlStatement, SqlDescribed, "call", False),
    0x0308: ("sql.mirror", SqlMirror, SqlDiff, "call", True),
    0x0309: ("sql.begin", SqlBegin, Handle, "call", True),
    0x030A: ("sql.add", SqlAdd, Empty, "call", True),
    0x030B: ("sql.commit", SqlRun, SqlDiff, "download", True),
    0x030C: ("sql.drop", SqlRun, Empty, "call", True),
    0x030D: ("sql.reader", SqlReader, Handle, "call", False),
    0x0320: ("sql.live.read", SqlLive, SqlSeen, "download", False),
    0x0321: ("sql.live.current", SqlLive, SqlCurrent, "call", False),
    0x0322: ("sql.live.changes", SqlChanges, SqlChange, "download", False),
    0x0323: ("sql.live.expect", SqlExpect, Empty, "call", False),
    0x0330: ("sql.log.open", SqlLogOpen, Handle, "call", False),
    0x0331: ("sql.log.append", SqlLogAppend, SqlLogAppended, "call", True),
    0x0332: ("sql.log.list", SqlLogRead, SqlLogPage, "call", False),
    0x0333: ("sql.log.tail", SqlLogRead, SqlLogPage, "download", False),
    0x0334: ("sql.log.compact", SqlLogCompact, Empty, "call", True),
    0x0335: ("sql.log.drop", SqlLogDrop, SqlDropped, "call", True),
    0x0336: ("sql.table.follow", SqlTableFollow, Handle, "call", False),
    0x0337: ("sql.table.changes", SqlTableRead, SqlTableChanges, "call", False),
    0x0338: ("sql.table.tail", SqlTableRead, SqlTableChanges, "download", False),
    0x0339: ("sql.table.unfollow", SqlTableUnfollow, SqlDropped, "call", True),
    0x033A: ("sql.log.delete", SqlLogDelete, SqlDropped, "call", True),
    0x0340: ("sql.undoable", SqlUndoable, SqlUndoId, "call", True),
    0x0341: ("sql.undo", SqlUndo, SqlUndone, "call", True),
    0x0342: ("sql.preview", Empty, SqlRowChanges, "call", True),
    0x0343: ("sql.track", SqlTrack, Empty, "call", False),
    0x0350: ("sql.mirror.diff", SqlMirror, SqlDiff, "download", False),
    0x0351: ("sql.mirror.part", SqlMirrorPart, Empty, "call", True),
    0x0360: ("sql.fork", SqlFork, Handle, "call", True),
    0x0361: ("sql.fork.drop", SqlDropFork, Empty, "call", True),
}
"""Every method by its number, as the schema declares it.

Its name, the message that asks it, the one the server sends back, its
stream's shape, call, download, handover or exchange, and whether it may
change what a client wrote.
"""
