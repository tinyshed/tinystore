"""Metrics as docs/guides/metrics/README.md has them, through each way a store is reached.

Series ingested whole and read back bit for bit, the buckets of an
aggregate, the newest samples, what a store holds and its removal, and
instruments whose changes reach the store's totals once.
"""

from __future__ import annotations

import asyncio
import json
import math
import struct
from array import array
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import TYPE_CHECKING, cast

import pytest

import tinystore
from tinystore._connection import Link, Started, in_process
from tinystore.instruments import Instruments, bin_of
from tinystore.metrics import Metrics, Series, exponential_buckets
from ways import CORE, SERVED

if TYPE_CHECKING:
    from tinystore._connection import Connection


async def last(metrics: Metrics, name: str) -> dict[str, float]:
    """The last value of each series of a name, by its labels."""
    read = (await metrics.read(name=name, since="1h")).series
    return {json.dumps(series.labels, sort_keys=True): series.values[-1] for series in read if series.values}


def now_ms() -> int:
    return int(datetime.now(UTC).timestamp() * 1000)


async def test_a_series_comes_back_bit_for_bit_its_samples_as_two_columns(store: tinystore.Store) -> None:
    at = now_ms() - 60_000
    values = array("d", [0.42, -0.0, math.nan, math.inf])
    values[2] = struct.unpack("<d", struct.pack("<Q", 0x7FF8_0000_DEAD_BEEF))[0]
    times = [at, at + 1000, at + 2000, at + 3000]
    await store.metrics.ingest(Series(name="cpu", kind="gauge", labels={"host": "web-1"}, times=times, values=values))
    [cpu] = (await store.metrics.read(name="cpu", where={"host": "web-1"}, since="1h")).series
    assert cpu.labels == {"host": "web-1"}
    assert list(cpu.times or []) == times
    assert isinstance(cpu.values, array)
    assert cpu.values.tobytes() == values.tobytes()
    newest = await store.metrics.latest(name="cpu", since="1h")
    assert [(point.at, point.labels["host"]) for point in newest] == [
        (datetime.fromtimestamp((at + 3000) / 1000, UTC), "web-1")
    ]


# contract: MET-19
async def test_a_gauges_stretch_is_replaced_whole_and_a_counters_is_refused(store: tinystore.Store) -> None:
    today = datetime.now(UTC).replace(hour=0, minute=0, second=0, microsecond=0)
    days = [today - timedelta(days=back) for back in [5, 4, 3, 2, 1, 0]]
    labels = {"shop": "msk"}
    await store.metrics.ingest(Series(name="revenue", kind="gauge", labels=labels, samples=[(at, 1000) for at in days]))
    corrected = Series(name="revenue", kind="gauge", labels=labels, samples=[(days[2], 1000), (days[4], 900)])
    for _ in range(2):
        await store.metrics.replace(corrected, from_=days[2], to=days[5])
    [revenue] = (await store.metrics.read(name="revenue", since="7d")).series
    assert list(revenue.times or []) == [int(at.timestamp() * 1000) for at in [*days[:3], *days[4:]]]
    assert list(revenue.values or []) == [1000, 1000, 1000, 900, 1000]
    with pytest.raises(tinystore.InvalidError, match="gauge"):
        await store.metrics.replace(Series(name="orders_total", kind="counter", samples=[]), from_=days[2], to=days[5])


# contract: MET-17, MET-28
async def test_a_read_and_an_aggregate_given_limit_come_in_pages_that_walk_on(store: tinystore.Store) -> None:
    at = now_ms() - 600_000
    samples = [(at + index * 1000, float(index)) for index in range(500)]
    for host in ["a", "b"]:
        await store.metrics.ingest(Series(name="paged", kind="gauge", labels={"host": host}, samples=samples))
    whole = await store.metrics.read(name="paged", since="1h")
    assert (len(whole.series), whole.next) == (2, None)
    first = await store.metrics.read(name="paged", since="1h", limit=300)
    assert first.series[-1].more and first.next is not None
    more = await store.metrics.read(name="paged", since="1h", limit=300, after=first.next)
    assert more.series[0].labels == first.series[-1].labels
    read: dict[str, int] = {}
    async for part in first:
        assert len(part.times or []) <= 300
        host = str(part.labels["host"])
        read[host] = read.get(host, 0) + len(part.times or [])
    assert read == {"a": 500, "b": 500}
    paged = await store.metrics.aggregate(name="paged", since="1h", every="1m", op="avg", by=["host"], limit=3)
    assert paged.groups[-1].more
    walked = [group async for group in paged]
    once = await store.metrics.aggregate(name="paged", since="1h", every="1m", op="avg", by=["host"])
    assert walked == once.groups, "each group once, its parts joined"


PROMETHEUS = json.loads(
    (Path(__file__).parents[3] / "testdata" / "metrics" / "prometheus.json").read_text(encoding="utf-8")
)
"""Texts an exporter serves and the series each writes, which every language reads alike."""


Seen = tuple[str, str, str, list[tuple[int, int]]]
"""A series as a vector compares it: its samples' times and their values' bits."""


def _bits(value: float) -> int:
    return struct.unpack("<Q", struct.pack("<d", value))[0]


def _seen(series: Series) -> Seen:
    times, values = cast("array[int]", series.times), cast("array[float]", series.values)
    bits: tuple[int, ...] = struct.unpack(f"<{len(values)}Q", values.tobytes())
    return (series.name, series.kind, json.dumps(series.labels, sort_keys=True), list(zip(times, bits, strict=True)))


# contract: MET-15
async def test_every_text_of_the_vectors_writes_its_series_or_is_refused_whole(store: tinystore.Store) -> None:
    for case in PROMETHEUS["cases"]:
        ingested = store.metrics.ingest_prometheus(
            case["text"], labels=case.get("labels"), at=PROMETHEUS["at"], keep=PROMETHEUS["keep"]
        )
        if "error" in case:
            with pytest.raises(tinystore.TinystoreError) as refused:
                await ingested
            assert (case["name"], refused.value.code) == (case["name"], case["error"]["kind"])
            assert case["error"]["has"] in refused.value.message
            continue
        await ingested
        want = sorted(
            (
                one["name"],
                one["kind"],
                json.dumps(one["labels"], sort_keys=True),
                [(at, _bits(float(value))) for at, value in one["samples"]],
            )
            for one in case["series"]
        )
        got: list[Seen] = []
        for name in {one["name"] for one in case["series"]}:
            got += [_seen(series) for series in (await store.metrics.read(name=name, since=PROMETHEUS["keep"])).series]
        assert (case["name"], sorted(got)) == (case["name"], want)
    await store.metrics.ingest_prometheus(b"# TYPE bytes_given gauge\nbytes_given 1\n", keep="1d")
    assert await last(store.metrics, "bytes_given") == {"{}": 1}


# contract: MET-15
async def test_a_text_past_one_message_goes_in_pieces_and_is_written_whole(store: tinystore.Store) -> None:
    long = "x" * 640
    text = "".join(f'wide_{n % 10}{{n="{n}",long="{long}"}} {n}\n' for n in range(6000))
    assert len(text) > 3 << 20
    await store.metrics.ingest_prometheus(text, labels={"instance": "web-1"})
    for name in range(10):
        read = (await store.metrics.read(name=f"wide_{name}", since="1h")).series
        wrong = [
            series.labels
            for series in read
            if (series.labels["instance"], series.labels["long"]) != ("web-1", long)
            or list(series.values or []) != [float(series.labels["n"])]
        ]
        assert (len(read), wrong) == (600, [])
    with pytest.raises(tinystore.LimitError):
        await store.metrics.ingest_prometheus(b"#" * ((32 << 20) + 1))


# contract: MET-30
async def test_an_ingest_of_98000_samples_past_one_message_is_one_call_written_whole(store: tinystore.Store) -> None:
    at = now_ms() - 20 * 3_600_000
    times = [at + index * 5000 for index in range(14_000)]
    values = array("d", (float(index) for index in range(14_000)))
    hosts = [
        Series(name="seeded", kind="gauge", labels={"host": host}, times=times, values=values) for host in "abcdefg"
    ]
    await store.metrics.ingest(hosts)
    page = await store.metrics.read(name="seeded", since="1d", limit=100_000)
    assert sum([len(series.times or []) async for series in page]) == 98_000
    # 600 series of a 4,000-byte label pass one message, and go up in pieces
    wide = "w" * 4000
    many = [
        Series(name="seeded_wide", kind="gauge", labels={"n": f"{n}{wide}"}, samples=[(now_ms(), 1.0)])
        for n in range(600)
    ]
    await store.metrics.ingest(many)
    assert len((await store.metrics.read(name="seeded_wide", since="1h")).series) == 600
    with pytest.raises(tinystore.LimitError):
        await store.metrics.ingest(
            [*hosts, Series(name="seeded", kind="gauge", labels={"host": "h"}, times=times, values=values)]
        )


# contract: MET-04
async def test_a_calendars_buckets_begin_at_the_local_midnight_of_their_time_zone(store: tinystore.Store) -> None:
    # a Moscow day ten days ago, a sample an hour after its midnight and one an hour before its end
    today = datetime.now(UTC).replace(hour=0, minute=0, second=0, microsecond=0)
    midnight = today - timedelta(days=10, hours=3)
    samples = [(midnight + timedelta(hours=1), 1.0), (midnight + timedelta(hours=23), 1.0)]
    await store.metrics.ingest(Series(name="orders", kind="gauge", labels={}, samples=samples))
    end = midnight + timedelta(days=1)
    [local] = (
        await store.metrics.aggregate(
            name="orders", from_=midnight, to=end, op="sum", calendar="day", time_zone="Europe/Moscow"
        )
    ).groups
    assert [(bucket.at, bucket.value) for bucket in local.buckets] == [(midnight, 2)]
    [utc] = (await store.metrics.aggregate(name="orders", from_=midnight, to=end, op="sum", every="1d")).groups
    assert [bucket.value for bucket in utc.buckets] == [1, 1]
    # contract: MET-27
    assert [bucket.date for bucket in local.buckets] == [(midnight + timedelta(hours=3)).date()]
    assert [bucket.date for bucket in utc.buckets] == [None, None]


# contract: MET-26
async def test_an_aggregate_given_fill_answers_every_bucket_of_the_range(store: tinystore.Store) -> None:
    hour = datetime.now(UTC).replace(minute=0, second=0, microsecond=0)
    samples = [(hour - timedelta(hours=5, minutes=-1), 1.0), (hour - timedelta(minutes=59), 2.0)]
    await store.metrics.ingest(Series(name="filled_errors", kind="counter", labels={}, samples=samples))
    sparse = (await store.metrics.aggregate(name="filled_errors", since="1d", every="1h", op="increase")).groups
    assert len(sparse[0].buckets) == 2
    [group] = (
        await store.metrics.aggregate(name="filled_errors", since="1d", every="1h", op="increase", fill=True)
    ).groups
    assert len(group.buckets) == 25
    empty = [bucket for bucket in group.buckets if bucket.samples == 0]
    assert len(empty) == 23
    assert all(bucket.value is None for bucket in empty)
    with pytest.raises(tinystore.InvalidError, match="`since` or `from`"):
        await store.metrics.aggregate(name="filled_errors", every="1h", op="increase", fill=True)


# contract: MET-23
async def test_an_aggregate_that_skips_nan_says_how_many_each_bucket_passed_over(store: tinystore.Store) -> None:
    minute = datetime.now(UTC).replace(second=0, microsecond=0) - timedelta(minutes=3)
    nan = math.nan

    def quantile(q: str, values: list[float]) -> Series:
        samples = [(minute + timedelta(seconds=15 * i), value) for i, value in enumerate(values)]
        return Series(name="scraped_seconds", kind="gauge", labels={"quantile": q}, samples=samples)

    # an idle summary's quantiles: NaN in the second minute, and 0.99 never computed
    await store.metrics.ingest(
        [quantile("0.5", [1, 2, nan, 3, nan, nan, nan, nan, 4, nan, 4, 4]), quantile("0.99", [nan] * 12)]
    )
    end = minute + timedelta(minutes=3)
    groups = (
        await store.metrics.aggregate(
            name="scraped_seconds", from_=minute, to=end, every="1m", op="avg", by=["quantile"], skip_nan=True
        )
    ).groups
    told = [(group.labels["quantile"], [(b.value, b.samples, b.skipped) for b in group.buckets]) for group in groups]
    assert told == [("0.5", [(2, 3, 1), (4, 3, 1)])]
    with pytest.raises(tinystore.InvalidError):
        await store.metrics.aggregate(name="scraped_seconds", from_=minute, to=end, op="avg")
    await store.metrics.ingest(Series(name="scraped_level", kind="gauge", labels={}, samples=[(minute, math.inf)]))
    with pytest.raises(tinystore.InvalidError):
        await store.metrics.aggregate(name="scraped_level", from_=minute, to=end, op="max", skip_nan=True)


# contract: MET-04
async def test_an_aggregates_buckets_are_exact_by_group_and_a_timers_percentile_is_its_bounds(
    store: tinystore.Store,
) -> None:
    at = datetime.now(UTC) - timedelta(minutes=1)

    def route(name: str, values: list[float]) -> Series:
        samples = [(at + timedelta(seconds=i), value) for i, value in enumerate(values)]
        return Series(name="requests_total", kind="counter", labels={"route": name}, samples=samples)

    await store.metrics.ingest([route("/a", [0, 10, 25]), route("/b", [0, 3, 1])])
    traffic = (await store.metrics.aggregate(name="requests_total", since="1h", op="increase", by=["route"])).groups
    by_route = {group.labels["route"]: group.buckets[0] for group in traffic}
    assert (by_route["/a"].value, by_route["/a"].resets) == (25, 0)
    assert (by_route["/b"].value, by_route["/b"].resets) == (4, 1)

    async def routes(where: dict[str, tinystore.metrics.Condition]) -> list[str]:
        read = (await store.metrics.read(name="requests_total", where=where, since="1h")).series
        return sorted(str(series.labels["route"]) for series in read)

    assert await routes({"route": {"not": "/a"}}) == ["/b"]
    assert await routes({"route": ["/a", "/b"]}) == ["/a", "/b"]
    assert await routes({"route": {"prefix": "/"}}) == ["/a", "/b"]
    latency = store.metrics.timer("db_ms", buckets=[5, 10, 25])
    for took in (3, 7, 20, 100):
        latency.record(timedelta(milliseconds=took))
    await store.metrics.flush()
    [p50] = (await store.metrics.aggregate(name="db_ms", since="1h", op="p50")).groups
    assert (p50.buckets[0].lower, p50.buckets[0].upper, p50.buckets[0].samples) == (5, 10, 4)
    [p99] = (await store.metrics.aggregate(name="db_ms", since="1h", op="p99.9", estimate=True)).groups
    assert (p99.buckets[0].lower, p99.buckets[0].upper, p99.buckets[0].estimate) == (25, math.inf, 25)
    [mean] = (await store.metrics.aggregate(name="db_ms", since="1h", op="avg")).groups
    assert mean.buckets[0].value == 32.5
    with pytest.raises(tinystore.InvalidError):
        await store.metrics.aggregate(name="db_ms", since="1h", op="p")


async def test_instruments_count_into_the_stores_totals_a_set_of_labels_a_series_each(
    store: tinystore.Store,
) -> None:
    requests = store.metrics.counter("http_requests_total", help="Requests served.")
    requests.labels(route="/notes", status=200).inc()
    requests.labels(status=200, route="/notes").add(2)
    requests.labels(route="/users", status=200).add(0)
    depth = store.metrics.gauge("queue_depth", unit="jobs")
    depth.set(12)
    depth.inc()

    async def tickets() -> float:
        return 7

    store.metrics.gauge_func("open_tickets", tickets)
    sizes = store.metrics.histogram("response_bytes", unit="bytes", buckets=[100, 1000])
    sizes.record(50)
    sizes.record(5000)
    await store.metrics.flush()
    assert await last(store.metrics, "http_requests_total") == {
        '{"route": "/notes", "status": "200"}': 3,
        '{"route": "/users", "status": "200"}': 0,
    }
    assert await last(store.metrics, "queue_depth") == {"{}": 13}
    assert await last(store.metrics, "open_tickets") == {"{}": 7}
    assert await last(store.metrics, "response_bytes_count") == {"{}": 2}
    assert await last(store.metrics, "response_bytes_sum") == {"{}": 5050}
    description = await store.metrics.description("http_requests_total")
    assert (description.unit, description.help) == ("", "Requests served.")


async def test_a_timers_measure_records_whether_its_block_returns_or_raises(store: tinystore.Store) -> None:
    took = store.metrics.timer("measured_ms")
    async with took.measure():
        await asyncio.sleep(0)
    with pytest.raises(tinystore.InvalidError):
        async with took.measure():
            raise tinystore.InvalidError("no")
    timing = took.start()
    assert timing.stop() >= timedelta(0)
    await store.metrics.flush()
    assert await last(store.metrics, "measured_ms_count") == {"{}": 3}


# contract: MET-24
async def test_a_read_sees_what_the_programs_instruments_counted_with_no_flush(store: tinystore.Store) -> None:
    calls = store.metrics.counter("read_back_total")
    calls.labels(op="a").inc()
    groups = (await store.metrics.aggregate(name="read_back_total", since="1h", op="increase")).groups
    assert groups[0].buckets[0].value == 1
    calls.labels(op="a").inc()
    calls.labels(op="a").inc()
    assert (await store.metrics.latest(name="read_back_total", since="1h"))[0].value == 3
    store.metrics.timer("read_back_ms").record("5ms")
    assert await last(store.metrics, "read_back_ms_count") == {"{}": 1}


# contract: MET-29
async def test_max_series_counts_past_its_sets_into_the_overflow_and_says_so_once(
    store: tinystore.Store, capsys: pytest.CaptureFixture[str]
) -> None:
    people = store.metrics.counter("op_people", max_series=2)
    for user in range(1, 6):
        people.labels(user=user).inc()
    said = [line for line in capsys.readouterr().err.splitlines() if "counting into __overflow" in line]
    assert len(said) == 1 and "op_people" in said[0], said
    groups = (await store.metrics.aggregate(name="op_people", since="1h", op="last", by=["user"])).groups
    overflow = [group for group in groups if "__overflow" in group.labels]
    assert (len(groups), overflow[0].buckets[0].value) == (3, 3)
    with pytest.raises(tinystore.InvalidError):
        store.metrics.counter("op_people", max_series=3)
    for sets in (0, 2001):
        with pytest.raises(tinystore.InvalidError):
            store.metrics.counter("op_bounded", max_series=sets)


# contract: MET-10
async def test_an_instrument_the_store_refuses_fails_the_next_flush_and_keeps_no_other_out(
    store: tinystore.Store,
) -> None:
    await store.metrics.ingest(Series(name="taken", kind="gauge", samples=[(now_ms() - 1000, 1)]))
    store.metrics.counter("taken").inc()
    store.metrics.counter("others_total").inc()
    with pytest.raises(tinystore.InvalidError):
        await store.metrics.flush()
    await store.metrics.flush()
    assert await last(store.metrics, "others_total") == {"{}": 1}
    assert await last(store.metrics, "taken") == {"{}": 1}


async def test_a_call_that_would_take_a_sum_past_the_largest_number_raises_where_the_program_made_it(
    store: tinystore.Store,
) -> None:
    huge = store.metrics.histogram("huge_bytes")
    huge.record(1e308)
    with pytest.raises(tinystore.InvalidError):
        huge.record(1e308)
    added = store.metrics.counter("huge_total")
    added.add(1e308)
    with pytest.raises(tinystore.InvalidError):
        added.add(1e308)
    await store.metrics.flush()
    assert await last(store.metrics, "huge_bytes_count") == {"{}": 1}
    assert await last(store.metrics, "huge_total") == {"{}": 1e308}


async def test_a_gauges_functions_read_a_set_of_labels_each_and_a_set_is_read_by_one(store: tinystore.Store) -> None:
    async def sms() -> float:
        return 5

    store.metrics.gauge_func("queue_depth_jobs", lambda: 3, labels={"queue": "emails"})
    store.metrics.gauge_func("queue_depth_jobs", sms, labels={"queue": "sms"})
    with pytest.raises(tinystore.InvalidError):
        store.metrics.gauge_func("queue_depth_jobs", lambda: 7, labels={"queue": "sms"})
    with pytest.raises(tinystore.InvalidError):
        store.metrics.gauge("queue_depth_jobs")
    await store.metrics.flush()
    assert await last(store.metrics, "queue_depth_jobs") == {'{"queue": "emails"}': 3, '{"queue": "sms"}': 5}


# contract: MET-10
async def test_a_call_an_instrument_refuses_raises_where_the_program_made_it(store: tinystore.Store) -> None:
    counter = store.metrics.counter("refusals_total")
    refused = [
        lambda: counter.add(-1),
        lambda: counter.add(math.nan),
        lambda: counter.labels(__store="a"),
        lambda: store.metrics.gauge("refused_depth").set(math.inf),
        lambda: store.metrics.timer("refused_ms").record(timedelta(milliseconds=-5)),
        lambda: store.metrics.timer("refused_ms").labels(le="5"),
        lambda: store.metrics.timer("unordered_ms", buckets=[10, 5]),
        lambda: store.metrics.gauge("refusals_total"),
        lambda: store.metrics.timer("bare_ms").record(5),  # pyright: ignore[reportArgumentType]
    ]
    for call in refused:
        with pytest.raises(tinystore.InvalidError):
            call()
    store.metrics.gauge_func("read_once", lambda: 1)
    with pytest.raises(tinystore.InvalidError):
        store.metrics.gauge_func("read_once", lambda: 2)


async def test_a_call_made_while_a_batch_is_on_its_way_counts_in_the_next(store: tinystore.Store) -> None:
    jobs = store.metrics.counter("jobs_total")
    for _ in range(20):
        jobs.inc()
        flushing = asyncio.ensure_future(store.metrics.flush())
        await asyncio.sleep(0)
        jobs.inc()
        await flushing
    await store.metrics.flush()
    assert await last(store.metrics, "jobs_total") == {"{}": 40}


async def test_what_a_store_holds_a_page_at_a_time_and_its_removal(store: tinystore.Store) -> None:
    requests = store.metrics.counter("http_requests_total", help="Requests served.")
    requests.labels(route="/notes", status=200).inc()
    requests.labels(route="/users", status=200).inc()
    await store.metrics.flush()
    at = now_ms() - 1000
    await store.metrics.ingest(Series(name="cpu", kind="gauge", labels={"host": "web-1"}, samples=[(at, 0.5)]))
    page = await store.metrics.names(prefix="http_")
    [held] = [name for name in page.names if name.name == "http_requests_total"]
    assert (held.kind, held.series_count, held.help, held.keep) == ("counter", 2, "Requests served.", "30d")
    assert held.retained_from <= held.newest
    assert page.next is None
    first = await store.metrics.names(limit=1)
    assert len(first.names) == 1
    rest = await store.metrics.names(after=first.next)
    assert first.names[0].name not in [name.name for name in rest.names]
    assert (await store.metrics.label_names("http_requests_total")).labels == ["route", "status"]
    assert (await store.metrics.label_values("http_requests_total", "route", prefix="/n")).values == ["/notes"]
    await store.metrics.describe("cpu", unit="%", help="Busy.")
    assert await store.metrics.description("cpu") == tinystore.metrics.Description("%", "Busy.")
    await store.metrics.describe("cpu")
    assert await store.metrics.description("cpu") == tinystore.metrics.Description("", "")
    assert await store.metrics.delete(name="cpu", labels={"host": "web-1"})
    assert not await store.metrics.delete(name="cpu", labels={"host": "web-1"})
    assert await store.metrics.damaged() == []
    plan = await store.metrics.explain(name="http_requests_total", since="1h", every="1m", op="rate")
    assert (plan.series, plan.exceeds) == (2, None)


# contract: MET-33
async def test_compare_sets_the_newest_window_against_the_median_of_the_windows_before(store: tinystore.Store) -> None:
    now = datetime.now(UTC)
    samples = [
        (now - timedelta(seconds=150), 2.0),
        (now - timedelta(seconds=90), 4.0),
        (now - timedelta(seconds=30), 12.0),
    ]
    await store.metrics.ingest([Series(name="compared_ms", kind="gauge", labels={"source": "server"}, samples=samples)])
    where = {"source": "server"}
    compared = await store.metrics.compare("compared_ms", op="max", window="1m", against="10m", where=where)
    assert compared == tinystore.Compared(12.0, 3.0, 4.0, 1, 2)
    none = await store.metrics.compare("compared_nothing", op="max", window="1m", against="10m")
    assert none == tinystore.Compared(None, None, None, 0, 0)
    with pytest.raises(tinystore.InvalidError, match="1000 at most"):
        await store.metrics.compare("compared_ms", op="max", window="1m", against="1002m")


# contract: MET-34
async def test_compare_groups_given_limit_walk_on_a_page_at_a_time(store: tinystore.Store) -> None:
    now = datetime.now(UTC)
    hosts = [
        Series(
            name="paged_rtt",
            kind="gauge",
            labels={"host": f"{host:02}"},
            samples=[(now - timedelta(minutes=90), 1.0), (now - timedelta(minutes=1), float(host + 1))],
        )
        for host in range(12)
    ]
    await store.metrics.ingest(hosts)
    page = await store.metrics.compare_groups("paged_rtt", by=["host"], op="avg", window="1h", against="3h", limit=5)
    assert (len(page.groups), page.next is None) == (5, False)
    assert page.groups[1] == tinystore.ComparedGroup("paged_rtt", {"host": "01"}, 2.0, 1.0, 2.0, 1, 1)
    walked = [group async for group in page]
    whole = await store.metrics.compare_groups("paged_rtt", by=["host"], op="avg", window="1h", against="3h")
    assert (walked, whole.next) == (whole.groups, None)
    [one] = (await store.metrics.compare_groups("paged_rtt", op="avg", window="1h", against="3h")).groups
    assert (one.labels, one.value) == ({}, 6.5)


# contract: MET-35
async def test_an_aggregate_given_fill_and_limit_fills_each_page(store: tinystore.Store) -> None:
    hour = datetime.now(UTC).replace(minute=0, second=0, microsecond=0)
    samples = [(hour - timedelta(hours=5, minutes=-1), 1.0)]
    await store.metrics.ingest(Series(name="filled_pages", kind="gauge", labels={}, samples=samples))
    whole = await store.metrics.aggregate(name="filled_pages", since="1d", every="1h", op="max", fill=True)
    page = await store.metrics.aggregate(name="filled_pages", since="1d", every="1h", op="max", fill=True, limit=10)
    assert (len(page.groups[0].buckets), page.next is None) == (10, False)
    assert [group async for group in page] == whole.groups


async def test_a_query_is_refused_before_it_leaves(store: tinystore.Store) -> None:
    with pytest.raises(tinystore.InvalidError, match="not both"):
        await store.metrics.read(name="cpu", since="1h", from_=datetime.now(UTC))
    with pytest.raises(tinystore.InvalidError, match="None"):
        await store.metrics.read(name="cpu", where={"host": None})  # pyright: ignore[reportArgumentType]
    with pytest.raises(tinystore.InvalidError, match="as long as each other"):
        await store.metrics.ingest(Series(name="cpu", kind="gauge", times=[1, 2], values=[1.0]))
    with pytest.raises(tinystore.InvalidError, match="no zone"):
        await store.metrics.ingest(Series(name="cpu", kind="gauge", samples=[(datetime(2026, 10, 18), 1.0)]))


# contract: MET-25
async def test_a_query_field_the_sdk_does_not_know_is_refused_by_name(store: tinystore.Store) -> None:
    unknown = cast("dict[str, object]", {"names": ["calls"], "since": "1h", "op": "increase"})
    with pytest.raises(tinystore.InvalidError, match="no field `names`; did you mean `name`"):
        await store.metrics.aggregate(**unknown)  # pyright: ignore[reportArgumentType]
    with pytest.raises(tinystore.InvalidError, match="`every` is an aggregate's"):
        await store.metrics.read(name="cpu", every="1h")  # pyright: ignore[reportCallIssue]
    with pytest.raises(tinystore.InvalidError, match="no field `snice`"):
        await store.metrics.latest(name="cpu", snice="1h")  # pyright: ignore[reportCallIssue]
    # a query of no condition reaches the store, which says so in its own words
    with pytest.raises(tinystore.InvalidError, match="by `name` or by a label's value") as none:
        await store.metrics.aggregate(since="1h", op="increase")
    assert "Not" not in str(none.value)


def _embedded(directory: Path, dialled: list[Connection], down: list[bool] | None = None) -> Link:
    """A link to the core in this process that a test can cut, keeping each connection it dialled."""
    dial = in_process(directory, None, Started())

    async def dialling() -> Connection:
        if down is not None and down[0]:
            raise tinystore.UnavailableError("the store is down")
        connection = await dial()
        dialled.append(connection)
        return connection

    return Link(dialling)


@pytest.mark.skipif(not CORE, reason="the core is not built here")
async def test_a_batch_whose_answer_a_lost_connection_took_counts_once(directory: Path) -> None:
    # a second handle keeps the store open while the connection under test is cut
    keeper = await tinystore.open(directory, embedded=True)
    dialled: list[Connection] = []
    link = _embedded(directory, dialled)
    instruments = Instruments(link)
    metrics = Metrics(link, instruments)
    jobs = metrics.counter("cut_jobs_total")
    jobs.inc()
    await metrics.flush()
    for cut in range(5):
        jobs.add(2)
        flushed = asyncio.ensure_future(metrics.flush())
        await asyncio.sleep(cut / 1000)
        dialled[-1].session.end(ConnectionError("cut"))
        await flushed
    assert await last(keeper.metrics, "cut_jobs_total") == {"{}": 11}
    await instruments.stop()
    await link.close()
    # a cut connection's pipe still holds the store until it closes
    for connection in dialled:
        await connection.close()
    await keeper.close()


@pytest.mark.skipif(not CORE, reason="the core is not built here")
async def test_a_flush_the_store_cannot_be_reached_for_fails_and_what_it_carried_goes_once_it_can_be(
    directory: Path,
) -> None:
    keeper = await tinystore.open(directory, embedded=True)
    dialled: list[Connection] = []
    down = [False]
    link = _embedded(directory, dialled, down)
    instruments = Instruments(link)
    metrics = Metrics(link, instruments)
    jobs = metrics.counter("down_jobs_total")
    jobs.inc()
    await metrics.flush()
    down[0] = True
    dialled[-1].session.end(ConnectionError("cut"))
    jobs.add(2)
    with pytest.raises(tinystore.UnavailableError):
        await metrics.flush()
    down[0] = False
    await metrics.flush()
    assert await last(keeper.metrics, "down_jobs_total") == {"{}": 3}
    await instruments.stop()
    await link.close()
    # a cut connection's pipe still holds the store until it closes
    for connection in dialled:
        await connection.close()
    await keeper.close()


@pytest.mark.skipif(not CORE, reason="the core is not built here")
async def test_a_flush_a_store_that_started_again_may_have_counted_fails_its_outcome_unknown(
    directory: Path,
) -> None:
    first, second = directory / "first", directory / "second"
    keeper = await tinystore.open(first, embedded=True)
    dials = [in_process(first, None, Started())]
    # a connection that hears nothing: the store applies a batch whose answer never comes
    deaf = [False]
    dialled: list[Connection] = []

    async def dialling() -> Connection:
        connection = await dials[-1]()
        receive = connection.session.receive
        connection.session.receive = lambda chunk: None if deaf[0] else receive(chunk)  # type: ignore[method-assign]
        dialled.append(connection)
        return connection

    link = Link(dialling)
    instruments = Instruments(link)
    metrics = Metrics(link, instruments)
    jobs = metrics.counter("restart_jobs_total")
    jobs.inc()
    await metrics.flush()
    deaf[0] = True
    jobs.add(2)
    flushed = asyncio.ensure_future(metrics.flush())
    totals: dict[str, float] = {}

    async def counted() -> None:
        totals.update(await last(keeper.metrics, "restart_jobs_total"))

    deadline = asyncio.get_running_loop().time() + 10
    while totals.get("{}") != 3 and asyncio.get_running_loop().time() < deadline:
        await counted()
        await asyncio.sleep(0.02)
    # the next connection reaches a store that knows no session, as one started again does
    dials.append(in_process(second, None, Started()))
    deaf[0] = False
    dialled[-1].session.end(ConnectionError("restarted"))
    with pytest.raises(tinystore.OutcomeUnknownError):
        await flushed
    jobs.inc()
    await metrics.flush()
    restarted = await tinystore.open(second, embedded=True)
    assert await last(keeper.metrics, "restart_jobs_total") == {"{}": 3}
    assert await last(restarted.metrics, "restart_jobs_total") == {"{}": 1}
    await instruments.stop()
    await link.close()
    # a cut connection's pipe still holds the store until it closes
    for connection in dialled:
        await connection.close()
    await restarted.close()
    await keeper.close()


def test_a_value_falls_in_the_interval_of_the_grid_where_the_store_puts_it() -> None:
    assert [bin_of(0), bin_of(1), bin_of(1.05), bin_of(0.99), bin_of(math.sqrt(2))] == [
        "zero",
        "3:0",
        "3:1",
        "3:0",
        "3:5",
    ]
    below = struct.unpack(">d", struct.pack(">Q", struct.unpack(">Q", struct.pack(">d", math.sqrt(2)))[0] - 1))[0]
    assert bin_of(below) == "3:4"
    assert bin_of(1.7976931348623157e308) == "3:8192"
    assert exponential_buckets(1, 2, 4) == [1, 2, 4, 8]


def test_a_label_is_written_as_every_language_writes_it() -> None:
    from tinystore.instruments import label_text

    assert [label_text("a", value) for value in (200, 5.0, 0.25, 1e21, True, "x")] == [
        "200",
        "5",
        "0.25",
        "1e+21",
        "true",
        "x",
    ]


@pytest.mark.parametrize(
    ("name", "ready", "embedded"),
    [("the core in this process", CORE, True), ("a private child", SERVED, False)],
)
async def test_a_store_opened_with_self_metrics_measures_its_commits(
    name: str, ready: bool, embedded: bool, directory: Path
) -> None:
    if not ready:
        pytest.skip(f"{name}: not built here")
    store = await tinystore.open(directory, self_metrics=True, embedded=embedded, private=not embedded)
    await store.bucket("sessions").set("a", "x")
    await store.metrics.flush()
    newest = await store.metrics.latest(name="tinystore_commits_total", where={"file": "kv"}, since="1h")
    assert newest
    assert newest[0].value > 0
    await store.close()


@pytest.mark.parametrize(
    ("name", "ready", "embedded"),
    [("the core in this process", CORE, True), ("a private child", SERVED, False)],
)
async def test_a_store_holds_the_series_max_series_says(
    name: str, ready: bool, embedded: bool, directory: Path
) -> None:
    if not ready:
        pytest.skip(f"{name}: not built here")
    store = await tinystore.open(directory, max_series=2, embedded=embedded, private=not embedded)

    def host(name: str) -> Series:
        return Series(name="cpu", kind="gauge", labels={"host": name}, samples=[(now_ms() - 1000, 1)])

    await store.metrics.ingest([host("a"), host("b")])
    with pytest.raises(tinystore.LimitError, match="a series past the 2 a store holds"):
        await store.metrics.ingest(host("c"))
    await store.close()


@pytest.mark.parametrize(
    ("name", "ready", "embedded"),
    [("the core in this process", CORE, True), ("a private child", SERVED, False)],
)
async def test_a_store_holds_the_memory_its_open_says(name: str, ready: bool, embedded: bool, directory: Path) -> None:
    if not ready:
        pytest.skip(f"{name}: not built here")
    store = await tinystore.open(directory, memory="1MiB", embedded=embedded, private=not embedded)
    # a day of seconds, filled, is 86,401 buckets: more than a megabyte holds
    with pytest.raises(tinystore.LimitError, match="the store's memory"):
        await store.metrics.aggregate(name="cpu", since="1d", every="1s", op="max", fill=True)
    hours = await store.metrics.aggregate(name="cpu", since="1d", every="1h", op="max", fill=True)
    assert hours.groups == []
    await store.close()


async def test_a_memory_no_store_can_work_in_is_refused_before_anything_opens(directory: Path) -> None:
    with pytest.raises(tinystore.InvalidError):
        await tinystore.open(directory, memory=0)


async def test_a_count_of_series_no_store_can_hold_is_refused_before_anything_opens(directory: Path) -> None:
    with pytest.raises(tinystore.InvalidError):
        await tinystore.open(directory, max_series=0)


async def test_a_store_opened_without_self_metrics_holds_none_of_its_own_names(store: tinystore.Store) -> None:
    await store.bucket("sessions").set("a", "x")
    await store.metrics.flush()
    assert await store.metrics.latest(name="tinystore_commits_total", since="1h") == []


@pytest.mark.skipif(not CORE, reason="the core in this process: not built here")
@pytest.mark.parametrize(("asked", "measured"), [(True, True), ({"system": False}, False)])
async def test_self_metrics_measures_the_machine_unless_system_is_false(
    asked: bool | tinystore.SelfMetrics, measured: bool, directory: Path
) -> None:
    store = await tinystore.open(directory, embedded=True, self_metrics=asked)
    await store.metrics.flush()
    memory = await store.metrics.latest(name="tinystore_system_memory_bytes", since="1h")
    assert len(memory) == (1 if measured else 0)
    await store.close()
