"""The bytes docs/wire.md spells out, testdata/wire/vectors.json, through this SDK's own codec.

The server is tested against them too. The messages' vectors are
test_protocol's.
"""

from __future__ import annotations

import json
import struct
from pathlib import Path
from typing import Any

import pytest

from tinystore._session import proves
from tinystore._wire import frame as f
from tinystore._wire.msgpack import Reader, Writer
from tinystore.errors import ProtocolError

VECTORS = json.loads((Path(__file__).parents[3] / "testdata" / "wire" / "vectors.json").read_text(encoding="utf-8"))

MAX_BODY = 1 << 20


def named(vectors: list[dict[str, Any]]) -> Any:
    return pytest.mark.parametrize("vector", vectors, ids=[vector["name"] for vector in vectors])


def read(r: Reader, want: Any) -> Any:
    """Reads a value as the notation it is expected in says, and returns it in that notation."""
    if want is None:
        assert r.nil()
        return None
    if isinstance(want, bool):
        return r.bool()
    ((kind, value),) = want.items()
    match kind:
        case "uint":
            return {"uint": str(r.uint())}
        case "int":
            return {"int": str(r.int())}
        case "float":
            return {"float": struct.pack(">d", r.float()).hex()}
        case "str":
            return {"str": r.str()}
        case "bin":
            return {"bin": r.bin().hex()}
        case "array":
            items: list[Any] = []
            r.items(lambda i: items.append(read(r, value[i])))
            return {"array": items}
        case "map":
            return {"map": read_map(r, value)}
        case _:
            raise AssertionError(f"a vector of {want}")


def read_map(r: Reader, want: list[Any]) -> list[Any]:
    pairs: list[Any] = []

    def field(key: int) -> bool:
        pairs.append([{"uint": str(key)}, read(r, want[len(pairs)][1])])
        return True

    if want and "str" in want[0][0]:
        r.names(lambda name: pairs.append([{"str": name}, read(r, want[len(pairs)][1])]))
    else:
        r.fields(field)
    return pairs


def write(w: Writer, value: Any) -> None:
    """Writes a value of the notation canonically: a map's keys ascending."""
    if value is None:
        w.nil()
        return
    if isinstance(value, bool):
        w.bool(value)
        return
    ((kind, given),) = value.items()
    match kind:
        case "uint":
            w.uint(int(given))
        case "int":
            w.int(int(given))
        case "float":
            w.float(struct.unpack(">d", bytes.fromhex(given))[0])
        case "str":
            w.str(given)
        case "bin":
            w.bin(bytes.fromhex(given))
        case "array":
            w.array(len(given))
            for item in given:
                write(w, item)
        case "map":
            w.map(len(given))
            for key, item in sorted(
                given, key=lambda pair: int(pair[0]["uint"]) if "uint" in pair[0] else pair[0]["str"]
            ):
                write(w, key)
                write(w, item)
        case _:
            raise AssertionError(f"a vector of {value}")


@named(VECTORS["values"])
def test_a_value_reads_as_its_vector_says_and_is_written_canonically(vector: dict[str, Any]) -> None:
    r = Reader(bytes.fromhex(vector["hex"]))
    assert read(r, vector["value"]) == vector["value"]
    r.end()
    w = Writer()
    write(w, vector["value"])
    assert w.bytes().hex() == vector.get("canonical", vector["hex"])


@named(VECTORS["refused"])
def test_what_the_profile_refuses_is_refused(vector: dict[str, Any]) -> None:
    r = Reader(bytes.fromhex(vector["hex"]))
    reads = {
        "any": r.skip,
        "uint": r.uint,
        "int": r.int,
        "float": r.float,
        "str": r.str,
        "bin": r.bin,
        "map": lambda: r.fields(lambda _: False),
    }
    with pytest.raises(ProtocolError, match="invalid message"):
        reads[vector["as"]]()
        r.end()


@named(VECTORS["frames"])
def test_a_frame_reads_as_its_vector_says_and_is_written_again(vector: dict[str, Any]) -> None:
    whole = bytes.fromhex(vector["hex"])
    h = f.parse_header(whole)
    f.check_header(h, MAX_BODY)
    assert h == f.Header(**vector["header"])
    body = whole[f.HEADER_SIZE : f.HEADER_SIZE + h.length]
    if "raw" in vector:
        assert body.hex() == vector["raw"]
        return
    r = Reader(body)
    assert read(r, vector.get("body")) == vector.get("body")
    r.end()
    w = Writer()
    write(w, vector.get("body"))
    assert f.frame(h.kind, h.flags, h.method, h.stream, w.bytes()).hex() == vector["hex"]


@named(VECTORS["refused frames"])
def test_a_frame_that_breaks_the_protocol_is_refused(vector: dict[str, Any]) -> None:
    with pytest.raises(ProtocolError):
        f.check_header(f.parse_header(bytes.fromhex(vector["hex"])), vector.get("max body", MAX_BODY))


@named(VECTORS["proofs"])
def test_a_proof_is_the_challenge_keyed_with_the_secret(vector: dict[str, Any]) -> None:
    secret, challenge, proof = (bytes.fromhex(vector[part]) for part in ("secret", "challenge", "proof"))
    assert proves(secret, challenge, proof)
    assert not proves(secret, challenge, bytes(32))
