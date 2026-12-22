"""How each field of a message is written and read.

A message is a map from small integer keys to values. Its fields are declared
by the names docs/wire.md gives them, in snake_case, so that the tests read
every vector of protocol.json through them without a table.
"""

from __future__ import annotations

from datetime import datetime
from typing import TYPE_CHECKING, Any

from ..errors import InvalidError
from .msgpack import Reader, Writer

if TYPE_CHECKING:
    from collections.abc import Callable, Mapping, Sequence

    from .._rows import SqlArg, SqlValue


class Codec:
    """How a field's value is written and read; kind says what it is, for the vector tests."""

    __slots__ = ("item", "kind", "read", "write")

    def __init__(
        self,
        kind: str,
        write: Callable[[Writer, Any], None],
        read: Callable[[Reader], Any],
        item: Codec | Message | None = None,
    ) -> None:
        self.kind = kind
        self.write = write
        self.read = read
        self.item = item


uint = Codec("uint", lambda w, v: w.uint(v), lambda r: r.uint())
int_ = Codec("int", lambda w, v: w.int(v), lambda r: r.int())
float_ = Codec("float", lambda w, v: w.float(v), lambda r: r.float())
bool_ = Codec("bool", lambda w, v: w.bool(v), lambda r: r.bool())
str_ = Codec("str", lambda w, v: w.str(v), lambda r: r.str())
bin_ = Codec("bin", lambda w, v: w.bin(v), lambda r: r.bin())


def text_of(b: bytes) -> str | None:
    """The text bytes spell, or None when they are not UTF-8."""
    try:
        return b.decode("utf-8")
    except UnicodeDecodeError:
        return None


def _write_text(w: Writer, v: str | bytes) -> None:
    """Writes text: a str, or a bin whose bytes are text that is not UTF-8, as another program's output may be."""
    if isinstance(v, str):
        w.str(v)
        return
    spelled = text_of(v)
    if spelled is None:
        w.bin(v)
    else:
        w.str(spelled)


Key = str | bytes | int


def _write_key(w: Writer, v: Key) -> None:
    if isinstance(v, bool):
        raise InvalidError("a bool as a key; a key is text or an integer")
    if isinstance(v, int):
        w.str(str(v))
    else:
        _write_text(w, v)


def _read_key(r: Reader) -> str | bytes:
    t = r.type()
    if t == "bin":
        return r.bin()
    if t == "int":
        return str(r.int())
    return r.str()


key = Codec("key", _write_key, _read_key)
"""A kv key's text: a str, a bin, or an integer, which is its decimal spelling."""

Raw = None | int | bytes
"""A kv value as its row keeps it: nothing, an integer or bytes."""


def _write_raw(w: Writer, v: Raw) -> None:
    if v is None:
        w.nil()
    elif isinstance(v, bytes):
        w.bin(v)
    else:
        w.int(v)


def _read_raw(r: Reader) -> Raw:
    if r.nil():
        return None
    return r.bin() if r.type() == "bin" else r.int()


kv_value = Codec("kv value", _write_raw, _read_raw)


def _write_sql(w: Writer, v: SqlArg | datetime) -> None:
    if v is None:
        w.nil()
    elif isinstance(v, bool):
        w.bool(v)
    elif isinstance(v, int):
        w.int(v)
    elif isinstance(v, float):
        if v != v:
            raise InvalidError("NaN as an SQL argument, which SQLite would keep as NULL")
        w.float(v)
    elif isinstance(v, str):
        w.str(v)
    elif isinstance(v, datetime):
        if v.tzinfo is None:
            raise InvalidError("a naive datetime as an SQL argument: give it its zone")
        w.int(round(v.timestamp() * 1000))
    else:
        w.bin(v)


def _read_sql(r: Reader) -> SqlValue | bool:
    match r.type():
        case "nil":
            r.nil()
            return None
        case "bool":
            return r.bool()
        case "int":
            return r.int()
        case "float":
            return r.float()
        case "bin":
            return r.bin()
        case _:
            return r.str()


sql_value = Codec("sql value", _write_sql, _read_sql)


def names(value: Codec | Message) -> Codec:
    """Names mapped to values, written in the byte order of their UTF-8.

    That order is their code points'.
    """

    def write(w: Writer, v: Mapping[str, Any]) -> None:
        w.map(len(v))
        for name in sorted(v):
            w.str(name)
            value.write(w, v[name])

    def read(r: Reader) -> dict[str, Any]:
        named: dict[str, Any] = {}

        def each(name: str) -> None:
            named[name] = value.read(r)

        r.names(each)
        return named

    return Codec("names", write, read, value)


def list_(item: Codec | Message) -> Codec:
    def write(w: Writer, v: Sequence[Any]) -> None:
        w.array(len(v))
        for each in v:
            item.write(w, each)

    def read(r: Reader) -> list[Any]:
        items: list[Any] = []
        r.items(lambda _: items.append(item.read(r)))
        return items

    return Codec(f"[]{item.kind}", write, read, item)


class Message:
    """A map of the fields its declaration names, keys ascending.

    A field is written when its value is not None, so an absent field and a
    zero one stay what the caller said; a key the declaration lacks is skipped
    as it reads, well formed and within bounds. A message crates/protocol
    writes reads and writes a field at a time through the functions it is
    given, and keeps its table of fields for its readers and as the
    reference a test holds them to.
    """

    kind = "message"
    item = None

    def __init__(
        self,
        name: str,
        fields: Mapping[str, tuple[int, Codec | Message]],
        write: Callable[[Writer, Mapping[str, Any]], None] | None = None,
        read: Callable[[Reader], dict[str, Any]] | None = None,
    ) -> None:
        self.name = name
        self.fields = dict(fields)
        self._order = sorted(((key, field, codec) for field, (key, codec) in fields.items()))
        self._by_key = {key: (field, codec) for key, field, codec in self._order}
        if write is not None:
            self.write = write  # type: ignore[method-assign]
        if read is not None:
            self.read = read  # type: ignore[method-assign]

    def write(self, w: Writer, value: Mapping[str, Any]) -> None:
        self.write_by_table(w, value)

    def read(self, r: Reader) -> dict[str, Any]:
        return self.read_by_table(r)

    def write_by_table(self, w: Writer, value: Mapping[str, Any]) -> None:
        present = [(key, codec, value[field]) for key, field, codec in self._order if value.get(field) is not None]
        w.map(len(present))
        for key, codec, v in present:
            w.uint(key)
            codec.write(w, v)

    def read_by_table(self, r: Reader) -> dict[str, Any]:
        read: dict[str, Any] = {}

        def each(key: int) -> bool:
            found = self._by_key.get(key)
            if found is None:
                return False
            read[found[0]] = found[1].read(r)
            return True

        r.fields(each)
        return read

    def encode(self, value: Mapping[str, Any] | None = None, /, **fields: Any) -> bytes:
        """The message's bytes, from a mapping, keyword fields, or both."""
        w = Writer()
        self.write(w, {**(value or {}), **fields})
        return w.bytes()

    def decode(self, body: bytes) -> dict[str, Any]:
        """Reads a body that is this message and nothing after it."""
        r = Reader(body)
        value = self.read(r)
        r.end()
        return value
