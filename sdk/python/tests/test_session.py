"""The session, and what the link and the handles make of it, without a server.

A peer in the test reads the frames the client writes and answers with frames
of its own, so that an order a server makes only by chance is made here.
"""

from __future__ import annotations

import asyncio
from typing import TYPE_CHECKING, Any

import pytest

from tinystore._connection import Connection, Field, Link, knows
from tinystore._runtime import Transport
from tinystore._session import Session
from tinystore._values import values_of
from tinystore._wire import frame as f
from tinystore._wire.protocol import (
    Empty,
    GoAway,
    Handle,
    KvEntry,
    KvWritten,
    SqlTxAnswer,
    SqlTxCall,
    Welcome,
    methods,
)
from tinystore.channels import Channel
from tinystore.errors import ClosedError, LimitError, OutcomeUnknownError, UnavailableError
from tinystore.kv import Bucket, Parts, bucket_open
from tinystore.sql import open_database

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable


@pytest.mark.parametrize(
    ("server", "field", "known"),
    [
        ("v0.10.0", "parts", False),
        ("v0.11.0-rc.1", "parts", False),
        ("v0.11.0", "parts", True),
        ("v0.13.0", "parts", True),
        ("v0.13.0", "now", False),
        ("v0.13.1-rc.1", "now", False),
        ("v0.13.1", "now", True),
        ("v0.14.0", "now", True),
        ("(devel)", "now", True),
    ],
)
def test_a_server_knows_a_field_from_the_release_that_added_it_on_whatever_the_release_of_this_sdk(
    server: str, field: Field, known: bool
) -> None:
    assert knows(server, field) is known


class Peer:
    """The other end of a session: what it wrote, a write at a time, and a way to answer."""

    def __init__(self) -> None:
        self.writes: list[bytes] = []
        self.session = Session(self.writes.append, "test")

    async def frames(self) -> list[tuple[f.Header, bytes]]:
        """Every frame written since the last look, once the loop's turns have let them leave."""
        for _ in range(5):
            await asyncio.sleep(0)
        frames: list[tuple[f.Header, bytes]] = []
        for written in self.writes:
            at = 0
            while at < len(written):
                h = f.parse_header(written, at)
                frames.append((h, written[at + f.HEADER_SIZE : at + f.HEADER_SIZE + h.length]))
                at += f.HEADER_SIZE + h.length
        self.writes.clear()
        return frames

    def welcome(self, **fields: Any) -> None:
        agreed: dict[str, Any] = {
            "protocol": 1,
            "server": "test",
            "capability": "admin",
            "max_body": 1 << 20,
            "in_flight": 4,
            "connection_credit": 1 << 20,
            "stream_credit": 1 << 16,
            **fields,
        }
        self.session.receive(f.frame(f.WELCOME, 0, 0, 0, Welcome.encode(**agreed)))

    def answer(self, stream: int, body: bytes) -> None:
        self.session.receive(f.frame(f.RESPONSE, f.END, 0, stream, body))


def requests(frames: list[tuple[f.Header, bytes]]) -> list[f.Header]:
    return [h for h, _ in frames if h.kind == f.REQUEST]


# contract: WIRE-07
async def test_a_request_a_goaway_refused_stays_unsent_when_the_credit_comes_back() -> None:
    peer = Peer()
    peer.welcome(connection_credit=1)
    await peer.frames()
    sent = asyncio.ensure_future(peer.session.call(0x0104, b"\x80"))
    unsent = asyncio.ensure_future(peer.session.call(0x0104, b"\x80"))
    [request] = requests(await peer.frames())
    peer.session.receive(f.frame(f.GOAWAY, 0, 0, 0, GoAway.encode(code="unavailable", message="closing")))
    with pytest.raises(UnavailableError):
        await unsent
    # the server grants credit back as it finishes the streams it still runs
    peer.session.receive(f.credit(0, 1))
    assert requests(await peer.frames()) == []
    peer.answer(request.stream, KvEntry.encode(found=True))
    assert KvEntry.decode(await sent)["found"]
    assert peer.session.ended is None


def scripted(script: Callable[[f.Header, bytes], list[bytes] | None], dialled: list[Session] | None = None) -> Link:
    """A link to a server that answers by script; each dial's session is added to dialled."""
    return Link(scripted_dial(script, dialled))


def scripted_dial(
    script: Callable[[f.Header, bytes], list[bytes] | None], dialled: list[Session] | None = None
) -> Callable[[], Awaitable[Connection]]:
    """Dials a server that answers by script, a turn after each write as a socket would, a connection each dial."""
    welcome = Welcome.encode(
        protocol=1,
        server="script/0",
        capability="admin",
        max_body=1 << 20,
        in_flight=64,
        connection_credit=1 << 20,
        stream_credit=1 << 20,
    )

    async def dial() -> Connection:
        loop = asyncio.get_running_loop()
        session: Session | None = None

        def answer(written: bytes) -> None:
            at = 0
            while at < len(written) and session is not None:
                h = f.parse_header(written, at)
                body = written[at + f.HEADER_SIZE : at + f.HEADER_SIZE + h.length]
                at += f.HEADER_SIZE + h.length
                if h.kind == f.HELLO:
                    session.receive(f.frame(f.WELCOME, 0, 0, 0, welcome))
                if h.kind not in (f.REQUEST, f.DATA):
                    continue
                answered = script(h, body)
                if answered is None:
                    session.end(ClosedError("the script ended the connection"))
                    return
                for each in answered:
                    session.receive(each)

        def write(written: bytes) -> None:
            loop.call_soon(answer, written)

        session = Session(write, "test/0")
        if dialled is not None:
            dialled.append(session)
        connection = Connection(session, Transport(lambda _: None, lambda: None))
        await connection.handshake()
        return connection

    return dial


def committing(h: f.Header, body: bytes) -> list[bytes] | None:
    """Opens the database, begins the transaction, answers each statement, and ends the connection at the commit."""
    if h.method == methods["sql.open"]:
        return [f.frame(f.RESPONSE, f.END, 0, h.stream, Handle.encode(handle=1))]
    if h.method == methods["sql.tx"]:
        return [f.frame(f.RESPONSE, 0, 0, h.stream, Empty.encode())]
    if SqlTxCall.decode(body).get("commit"):
        return None
    return [f.frame(f.DATA, 0, 0, h.stream, SqlTxAnswer.encode(done={"changes": 1}))]


# contract: WIRE-05
async def test_a_transaction_whose_commit_left_unanswered_has_an_unknown_outcome() -> None:
    db = await open_database(scripted(committing), set(), "app", None, None)

    async def sell(tx: Any) -> None:
        await tx.exec("update items set stock = stock - 1 where sku = 'a'")

    with pytest.raises(OutcomeUnknownError, match="sql app"):
        await db.tx(sell)


# contract: WIRE-06
async def test_a_transaction_lost_before_its_commit_left_is_closed_since_the_server_rolls_it_back() -> None:
    dialled: list[Session] = []
    db = await open_database(scripted(committing, dialled), set(), "app", None, None)

    async def sell(tx: Any) -> None:
        await tx.exec("update items set stock = stock - 1 where sku = 'a'")
        dialled[-1].end(ClosedError("reset"))

    with pytest.raises(ClosedError) as failed:
        await db.tx(sell)
    assert not isinstance(failed.value, OutcomeUnknownError)


# contract: WIRE-05
async def test_a_write_whose_handles_open_lost_the_connection_goes_again_on_the_next_since_it_never_left() -> None:
    dialled: list[Session] = []
    sets: list[int] = []

    def opening_lost_first(h: f.Header, body: bytes) -> list[bytes] | None:
        if h.method == methods["kv.bucket.open"]:
            if len(dialled) == 1:
                return None
            return [f.frame(f.RESPONSE, f.END, 0, h.stream, Handle.encode(handle=7))]
        sets.append(h.stream)
        return [f.frame(f.RESPONSE, f.END, 0, h.stream, KvWritten.encode(written=True, version=bytes(8)))]

    link = scripted(opening_lost_first, dialled)
    sessions: Bucket[str] = Bucket(
        Parts(
            link,
            "sessions",
            bucket_open("sessions", None, None, False, None),
            "kv.bucket.open",
            (),
            values_of(str),
            None,
        )
    )
    await sessions.set("k", "v")
    assert len(dialled) == 2
    assert len(sets) == 1


async def test_a_call_cancelled_while_a_dial_runs_leaves_the_dial_to_the_next_call_and_to_close() -> None:
    dials = 0
    started = asyncio.Event()
    finish = asyncio.Event()
    dial = scripted_dial(lambda h, body: [])

    async def slow() -> Connection:
        nonlocal dials
        dials += 1
        started.set()
        await finish.wait()
        return await dial()

    link = Link(slow)
    given_up = asyncio.ensure_future(link.connection())
    await started.wait()
    given_up.cancel()
    with pytest.raises(asyncio.CancelledError):
        await given_up
    waiting = asyncio.ensure_future(link.connection())
    finish.set()
    connection = await waiting
    assert dials == 1
    await link.close()
    assert connection.session.ended is not None


# contract: WIRE-11
async def test_a_link_closed_while_it_dials_stops_the_dial_and_every_call_waiting_fails_closed() -> None:
    started = asyncio.Event()
    stopped = asyncio.Event()

    async def endless() -> Connection:
        started.set()
        try:
            await asyncio.Event().wait()
        except asyncio.CancelledError:
            stopped.set()
            raise
        raise AssertionError("a dial nothing ends ended")

    link = Link(endless)
    waiting = [asyncio.ensure_future(link.connection()) for _ in range(2)]
    await started.wait()
    await asyncio.wait_for(link.close(), 1)
    assert stopped.is_set()
    for each in waiting:
        with pytest.raises(ClosedError, match="the store is closed"):
            await each


async def test_a_subscription_stopped_while_it_subscribes_again_cancels_the_stream_it_then_gets() -> None:
    peers = [Peer(), Peer()]
    dials = iter(peers)

    async def dial() -> Connection:
        peer = next(dials)
        connection = Connection(peer.session, Transport(lambda _: None, lambda: None))
        await connection.handshake()
        return connection

    lost, then = peers
    lost.welcome()
    subscribing = asyncio.ensure_future(Channel[str](Link(dial), "chat", str).subscribe(lambda _: None))
    [first] = requests(await lost.frames())
    lost.session.receive(f.frame(f.RESPONSE, 0, 0, first.stream, Empty.encode()))
    sub = await subscribing

    lost.session.end(ClosedError("reset"))
    then.welcome()
    [again] = requests(await then.frames())
    stopping = asyncio.ensure_future(sub.stop())
    then.session.receive(f.frame(f.RESPONSE, 0, 0, again.stream, Empty.encode()))
    await stopping
    cancels = [h.stream for h, _ in await then.frames() if h.kind == f.CANCEL]
    assert cancels == [again.stream]


# contract: WIRE-13
async def test_a_request_past_the_body_goes_in_pieces_and_an_answer_in_pieces_is_joined() -> None:
    peer = Peer()
    peer.welcome(max_body=8, max_message=64)
    await peer.frames()
    answered = asyncio.ensure_future(peer.session.call(0x0104, bytes(20)))
    pieces = requests(await peer.frames())
    assert [(h.flags, h.method, h.length) for h in pieces] == [
        (f.MORE, 0x0104, 8),
        (f.MORE, 0x0104, 8),
        (f.END, 0x0104, 4),
    ]
    peer.session.receive(f.frame(f.RESPONSE, f.MORE, 0, pieces[0].stream, b"12345678"))
    peer.answer(pieces[0].stream, b"9a")
    assert await answered == b"123456789a"
    assert peer.session.streams == 0


# contract: WIRE-15
async def test_a_server_that_agrees_no_max_message_is_sent_one_frame_and_sends_none_in_pieces() -> None:
    peer = Peer()
    peer.welcome(max_body=8)
    await peer.frames()
    with pytest.raises(LimitError) as refused:
        await peer.session.call(0x0104, bytes(20))
    assert str(refused.value) == "kv.set: a request of 20 bytes, past the 8 a body holds"
    asked = asyncio.ensure_future(peer.session.call(0x0102, bytes(2)))
    [request] = requests(await peer.frames())
    peer.session.receive(f.frame(f.RESPONSE, f.MORE, 0, request.stream, b"12"))
    with pytest.raises(ClosedError):
        await asked
    assert peer.session.ended is not None
