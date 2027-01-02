"""A set of files' get_or_create, as docs/blobs/get-or-create.md has it, through each way a store is reached.

A miss runs the function once while every other call of the path waits for
it; a put or a failure meanwhile answers them all.
"""

from __future__ import annotations

import asyncio
import contextlib
from typing import TYPE_CHECKING

import pytest

import tinystore
from tinystore import Fill

if TYPE_CHECKING:
    from collections.abc import AsyncIterator
    from pathlib import Path


def pattern(n: int, seed: int = 7) -> bytes:
    return bytes((i * 31 + seed) & 0xFF for i in range(n))


class Held:
    """A function that counts its runs and waits for go before it gives its bytes."""

    def __init__(self, data: bytes) -> None:
        self.data = data
        self.runs = 0
        self.started = asyncio.Event()
        self.go = asyncio.Event()

    async def __call__(self) -> Fill:
        self.runs += 1
        self.started.set()
        await self.go.wait()
        return Fill(self.data, content_type="application/pdf")


async def test_a_miss_runs_the_function_once_and_the_next_call_reads_its_file(store: tinystore.Store) -> None:
    pages = store.files("pages")
    runs = 0

    def convert() -> Fill:
        nonlocal runs
        runs += 1
        return Fill(b"%PDF-1.7", content_type="application/pdf", meta={"doc": "42"})

    page = await pages.get_or_create("7f3a.pdf", convert, content_type="text/plain")
    assert (page.content_type, page.meta) == ("application/pdf", {"doc": "42"})
    assert await page.read() == b"%PDF-1.7"
    again = await pages.get_or_create("7f3a.pdf", convert)
    assert again.etag == page.etag and await again.read() == b"%PDF-1.7"
    assert runs == 1, "the second call read the file"

    plain = await pages.get_or_create("plain.txt", lambda: Fill("text"), content_type="text/plain")
    assert plain.content_type == "text/plain", "the call's type when the Fill gives none"
    with pytest.raises(tinystore.InvalidError):
        Fill(b"both", path="both.bin")


# contract: BLOB-21
async def test_concurrent_calls_of_one_path_run_the_function_once_and_all_get_its_file(store: tinystore.Store) -> None:
    pages = store.files("pages")
    held = Held(b"made once")
    calls = [asyncio.create_task(pages.get_or_create("a.pdf", held)) for _ in range(6)]
    await held.started.wait()
    await asyncio.sleep(0.2)
    held.go.set()
    files = await asyncio.gather(*calls)
    assert held.runs == 1
    assert [await file.read() for file in files] == [b"made once"] * 6


# contract: BLOB-22
async def test_a_failure_is_the_caller_s_own_and_every_waiting_call_s_and_the_next_call_runs_again(
    store: tinystore.Store,
) -> None:
    pages = store.files("pages")
    started, go = asyncio.Event(), asyncio.Event()

    async def failing() -> Fill:
        started.set()
        await go.wait()
        raise ValueError("the document does not parse")

    run = asyncio.create_task(pages.get_or_create("bad.pdf", failing))
    await started.wait()
    waiting = asyncio.create_task(pages.get_or_create("bad.pdf", lambda: Fill(b"never")))
    await asyncio.sleep(0.2)
    go.set()
    with pytest.raises(ValueError, match="does not parse"):
        await run
    with pytest.raises(tinystore.ConflictError, match="the document does not parse"):
        await waiting
    again = await pages.get_or_create("bad.pdf", lambda: Fill(b"parsed"))
    assert await again.read() == b"parsed", "the next call ran it again"


# contract: BLOB-22
async def test_a_put_during_a_run_wins_and_the_run_s_call_gets_the_put_file(store: tinystore.Store) -> None:
    pages = store.files("pages")
    held = Held(b"made")
    run = asyncio.create_task(pages.get_or_create("a.pdf", held))
    await held.started.wait()
    await pages.put("a.pdf", b"put")
    held.go.set()
    page = await run
    assert await page.read() == b"put", "the run's result was dropped"
    stored = await pages.get("a.pdf")
    assert stored is not None and await stored.read() == b"put"


async def test_a_stream_and_a_file_past_one_message_land_and_read_back(store: tinystore.Store, tmp_path: Path) -> None:
    pages = store.files("pages")
    data = pattern(300_000) + pattern(40_000, 3)

    async def streamed() -> AsyncIterator[bytes]:
        yield data[:300_000]
        yield data[300_000:]

    from_stream = await pages.get_or_create("stream.bin", lambda: Fill(streamed()))
    assert from_stream.size == len(data) and await from_stream.read() == data
    source = tmp_path / "source.bin"
    source.write_bytes(data)
    from_file = await pages.get_or_create("file.bin", lambda: Fill(path=source, content_type="application/pdf"))
    assert (from_file.size, from_file.content_type) == (len(data), "application/pdf")
    assert from_file.etag == from_stream.etag and await from_file.read() == data


async def test_a_cancelled_waiting_call_stops_while_the_run_goes_on(store: tinystore.Store) -> None:
    pages = store.files("pages")
    held = Held(b"made")
    run = asyncio.create_task(pages.get_or_create("a.pdf", held))
    await held.started.wait()
    waiting = asyncio.create_task(pages.get_or_create("a.pdf", lambda: Fill(b"never")))
    await asyncio.sleep(0.1)
    waiting.cancel()
    with contextlib.suppress(asyncio.CancelledError):
        await waiting
    assert waiting.cancelled()
    held.go.set()
    page = await run
    assert await page.read() == b"made" and held.runs == 1


# contract: BLOB-40, BLOB-41
async def test_a_file_is_made_again_when_its_input_differs_the_old_one_served_meanwhile(
    store: tinystore.Store,
) -> None:
    pdfs = store.files("inputs")
    one = await pdfs.get_or_create("book.pdf", lambda: Fill("one"), input={"pages": 12, "style": "mono"})
    assert not one.stale
    same = await pdfs.get_or_create("book.pdf", lambda: Fill("no"), input={"style": "mono", "pages": 12})
    assert await same.read() == b"one"

    slow = Held(b"two")

    async def asked() -> tinystore.StoredFile:
        return await pdfs.get_or_create("book.pdf", slow, input=13, serve_stale=True)

    old = await asked()
    assert (old.stale, await old.read()) == (True, b"one")
    assert (await asked()).stale
    slow.go.set()
    now = await asked()
    for _ in range(500):
        if not now.stale:
            break
        await asyncio.sleep(0.01)
        now = await asked()
    assert (now.stale, await now.read(), slow.runs) == (False, b"two", 1)

    await pdfs.put("book.pdf", b"by hand")
    over = await pdfs.get_or_create("book.pdf", lambda: Fill("three"), input=3)
    assert await over.read() == b"three"
    with pytest.raises(tinystore.InvalidError):
        await pdfs.get_or_create("book.pdf", lambda: Fill("no"), serve_stale=True)


# contract: BLOB-42
async def test_a_failure_kept_with_backoff_answers_its_input_and_runs_nothing(store: tinystore.Store) -> None:
    pdfs = store.files("failures")
    tries = 0

    def broken() -> Fill:
        nonlocal tries
        tries += 1
        raise RuntimeError("line 12: undefined command")

    for asked in range(5):
        kind = RuntimeError if asked == 0 else tinystore.ConflictError
        with pytest.raises(kind, match="line 12: undefined command"):
            await pdfs.get_or_create("a.pdf", broken, input=1, backoff="10m")
    assert tries == 1
    fixed = await pdfs.get_or_create("a.pdf", lambda: Fill("fixed"), input=2)
    assert await fixed.read() == b"fixed"


# contract: BLOB-43
async def test_a_file_given_with_cache_false_reaches_every_call_that_waited_and_is_kept_nowhere(
    store: tinystore.Store,
) -> None:
    pdfs = store.files("uncached")
    large = pattern(3 << 20)
    go = asyncio.Event()

    async def stand_in() -> Fill:
        await go.wait()
        return Fill(large, content_type="application/pdf", cache=False)

    first = asyncio.create_task(pdfs.get_or_create("a.pdf", stand_in))
    await asyncio.sleep(0.1)
    second = asyncio.create_task(pdfs.get_or_create("a.pdf", lambda: Fill("ran again")))
    await asyncio.sleep(0.2)
    go.set()
    for given in await asyncio.gather(first, second):
        assert (given.size, given.content_type) == (len(large), "application/pdf")
        assert await given.read() == large
    assert await pdfs.head("a.pdf") is None


# contract: BLOB-44
async def test_a_build_past_its_bound_waits_its_turn_and_past_max_waiting_is_a_limit_error(
    store: tinystore.Store,
) -> None:
    pdfs = store.files("bounded", builds=tinystore.Builds(concurrency=2, max_waiting=3))
    now = peak = 0

    async def build() -> Fill:
        nonlocal now, peak
        now += 1
        peak = max(peak, now)
        await asyncio.sleep(0.15)
        now -= 1
        return Fill("x")

    asked = [pdfs.get_or_create(f"{i}.pdf", build) for i in range(12)]
    came = await asyncio.gather(*asked, return_exceptions=True)
    assert sum(isinstance(one, tinystore.StoredFile) for one in came) == 5
    assert sum(isinstance(one, tinystore.LimitError) for one in came) == 7
    assert peak == 2


# contract: BLOB-45
async def test_an_async_function_is_cancelled_as_its_timeout_passes_and_the_next_call_runs_its_own(
    store: tinystore.Store,
) -> None:
    pages = store.files("stopped")
    ends: list[str] = []

    async def hangs() -> Fill:
        try:
            await asyncio.Event().wait()
        except asyncio.CancelledError:
            ends.append("told")
            raise
        return Fill("never")

    with pytest.raises(tinystore.CallCancelledError, match="ran past its timeout of 200ms"):
        await pages.get_or_create("a.pdf", hangs, timeout="200ms")
    assert ends == ["told"]

    async def gives_up() -> Fill:
        raise TimeoutError("the builder's own")

    with pytest.raises(TimeoutError, match="the builder's own"):
        await pages.get_or_create("a.pdf", gives_up)
    made = await pages.get_or_create("a.pdf", lambda: Fill("its own"))
    assert await made.text() == "its own"
