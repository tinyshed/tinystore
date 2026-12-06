"""Numbers that move over time, as docs/guides/metrics/README.md has them.

Series by their name and labels, written whole by ingest and read back by
range, in buckets and as their newest samples; what a store holds of them;
and a program's instruments, whose totals the store keeps. A series' samples
travel as two columns, an int64 time and a float64 value a sample, so that
every value's bits come back as they were written::

    requests = store.metrics.counter("http_requests_total", help="Requests served.")
    requests.labels(route="/notes", status=200).inc()
    traffic = await store.metrics.aggregate(name="http_requests_total", since="24h", every="1h", op="increase")
"""

from __future__ import annotations

import struct
import sys
from array import array
from collections.abc import AsyncIterator, Awaitable, Callable, Mapping, Sequence
from dataclasses import dataclass, field
from datetime import date as _date
from datetime import datetime
from typing import TYPE_CHECKING, Any, Literal, TypedDict, Unpack, cast

from ._connection import download, piece_of
from ._fields import refuse_unknown
from ._session import ConnectionLostError
from ._time import moment as _moment
from ._time import ms, spelled_keep, unix_ms
from ._wire.protocol import (
    Empty,
    MetricsAggregateAsked,
    MetricsAggregates,
    MetricsCompareAsked,
    MetricsCompared,
    MetricsComparedGroups,
    MetricsDamages,
    MetricsDeleted,
    MetricsDescription,
    MetricsExposition,
    MetricsIngest,
    MetricsIngestUpload,
    MetricsLatest,
    MetricsNameAsked,
    MetricsNamePage,
    MetricsPageAsked,
    MetricsPiece,
    MetricsPlan,
    MetricsQuery,
    MetricsRead,
    MetricsReplace,
    MetricsSeriesNamed,
    MetricsTextPage,
    MetricsUpload,
    methods,
)
from .errors import InvalidError, OutcomeUnknownError
from .instruments import (
    Counter,
    Gauge,
    Histogram,
    Instruments,
    LabelValue,
    Timer,
    Timing,
    exponential_buckets,
    label_text,
    labels_of,
)

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable

    from ._connection import Connection, Link
    from ._session import Stream
    from ._time import Calendar, Duration

__all__ = [
    "Aggregate",
    "AggregateBucket",
    "AggregatePage",
    "AggregateQuery",
    "Counter",
    "Description",
    "Exceeds",
    "Gauge",
    "Histogram",
    "LabelPage",
    "Metrics",
    "MetricsDamage",
    "NameInfo",
    "NamePage",
    "Plan",
    "Point",
    "Series",
    "SeriesPage",
    "SeriesQuery",
    "Timer",
    "Timing",
    "ValuePage",
    "exponential_buckets",
]

SeriesKind = Literal["gauge", "counter", "histogram"]
"""What a series' samples are: a histogram is the _bucket series of one written elsewhere."""

Condition = LabelValue | Sequence[LabelValue] | Mapping[str, Any]
"""What a label's value must be: a value, one of a list, {"not": …} (or the label absent), or {"prefix": "api-"}."""

Op = Literal[
    "count",
    "sum",
    "avg",
    "min",
    "max",
    "increase",
    "rate",
    "delta",
    "first",
    "last",
    "p50",
    "p75",
    "p90",
    "p95",
    "p99",
    "p99.9",
]
"""What a bucket answers: count … last, or a percentile, p and a rank; rate is a second's increase."""

Time = datetime | int
"""A sample's time: an aware datetime, or unix milliseconds."""


class SeriesQuery(TypedDict, total=False):
    """The series a call finds and its range; a condition given as None is InvalidError, never left out."""

    name: str
    """the series of this name; a timer's name, the series it writes"""
    where: Mapping[str, Condition]
    since: Duration
    """the span before now the range covers; or from_ and to"""
    from_: datetime
    """the range's start, included"""
    to: datetime
    """the range's end, excluded; now, a sample taken now in the range, unless given"""
    limit: int
    """a page of read or aggregate, this many samples or buckets at most, 100,000 at most; without it, the whole"""
    after: str
    """the page after the one whose next this is, read with the same query and limit"""


class AggregateQuery(SeriesQuery, total=False):
    """An aggregate: a query cut into buckets of every, each one exact value of op, by groups."""

    every: Duration
    """the buckets' span, counted from 1970 in UTC; the range is one bucket without it"""
    calendar: Calendar
    """buckets of a calendar in time_zone, in place of every: "day" begins each at a local midnight"""
    time_zone: str
    """the IANA zone a calendar's buckets are in, such as Europe/Moscow or UTC"""
    op: Op | str
    by: Sequence[str]
    """the labels a group keeps; without by and without, every series of a name is one group"""
    without: Sequence[str]
    """the labels a group leaves out, keeping every other; [] keeps every series apart"""
    estimate: bool
    """a timer's percentile also gives a point between its bounds, interpolated: an estimate"""
    skip_nan: bool
    """a NaN sample counts in no bucket, which says how many it passed over in skipped; an infinity is still refused"""
    fill: bool
    """every bucket of the range retention keeps, an empty one with samples 0 and no value; with since or from_,
    and a page's limit counts the empty ones too"""


@dataclass(slots=True)
class Series:
    """A series: what ingest writes, and what a read gives back.

    Ingest takes its samples as (time, value) pairs, or as times and values
    columns, a time an aware datetime or unix milliseconds. A read gives
    ``times``, unix milliseconds in an ``array('q')``, and ``values``, an
    ``array('d')`` whose bytes keep every value's bits: -0 and a NaN's
    payload survive.
    """

    name: str
    kind: SeriesKind
    labels: Mapping[str, LabelValue] = field(default_factory=dict[str, LabelValue])
    samples: Sequence[tuple[Time, float]] | None = None
    times: Sequence[Time] | None = None
    values: Sequence[float] | None = None
    keep: Duration | None = None
    """how long the name's samples stay: its own, kept in the file; unless given, what it keeps already"""
    more: bool = False
    """a page cut the series here: the page its next reads begins with the rest of it"""


@dataclass(frozen=True, slots=True)
class AggregateBucket:
    """A bucket of an aggregate.

    A bucket of count … last has its value; a percentile's is a gauge's sample
    at the rank, or a timer's bucket of its spread that holds it, from lower
    to upper, and with estimate asked a point between them.
    """

    at: datetime
    """where it begins"""
    samples: int
    """how many samples it comes from; a timer's, how many durations"""
    resets: int
    partial: bool
    """its value comes from less than its span: the range, the clock or retention cut it"""
    gap: bool
    """its first step began before the bucket before it: a whole bucket between had no samples"""
    value: float | None = None
    lower: float | None = None
    upper: float | None = None
    """infinity past the last bound"""
    estimate: float | None = None
    skipped: int = 0
    """the NaN samples it passed over, with skip_nan"""
    date: _date | None = None
    """a calendar's bucket's local date: a week's Monday, a month's first; none for every"""


@dataclass(frozen=True, slots=True)
class Aggregate:
    name: str
    labels: dict[str, str]
    """the labels by kept or without left"""
    buckets: list[AggregateBucket]
    """a bucket without samples is left out, and so is one of NaN alone, unless the query gave fill"""
    more: bool = False
    """a page cut the group here: the page its next reads begins with the rest of its buckets"""


@dataclass(frozen=True, slots=True)
class SeriesPage:
    """One page of a read: its series, and next while there is more.

    ``async for`` over it gives its series, then those of each page after it,
    one page held at a time. Without limit it is the whole answer.
    """

    series: list[Series]
    next: str | None
    """where the page after it begins; none on the last"""
    _read_on: Callable[[str], Awaitable[SeriesPage]] = field(repr=False, compare=False)

    async def __aiter__(self) -> AsyncIterator[Series]:
        page = self
        while True:
            for series in page.series:
                yield series
            if page.next is None:
                return
            page = await page._read_on(page.next)


@dataclass(frozen=True, slots=True)
class AggregatePage:
    """One page of an aggregate: its groups, and next while there is more, walked as a SeriesPage is.

    A page ends between two whole buckets. ``async for`` gives a group a page
    cut once, whole, its parts joined, holding its buckets until the page that
    ends it.
    """

    groups: list[Aggregate]
    next: str | None
    """where the page after it begins; none on the last"""
    _read_on: Callable[[str], Awaitable[AggregatePage]] = field(repr=False, compare=False)

    async def __aiter__(self) -> AsyncIterator[Aggregate]:
        page = self
        held: Aggregate | None = None
        while True:
            for part in page.groups:
                group = (
                    part if held is None else Aggregate(held.name, held.labels, held.buckets + part.buckets, part.more)
                )
                held = None
                if group.more:
                    held = group
                    continue
                yield group
            if page.next is None:
                # a cut part with nothing after it: the pages ended under it
                if held is not None:
                    yield held
                return
            page = await page._read_on(page.next)


@dataclass(frozen=True, slots=True)
class Point:
    """A series' newest sample in the range."""

    name: str
    labels: dict[str, str]
    at: datetime
    value: float


@dataclass(frozen=True, slots=True)
class Exceeds:
    limit: str
    """store memory, which the call's answer whole would pass"""
    wanted: int
    """the bytes the answer would hold"""
    bound: int
    """the store's memory"""


@dataclass(frozen=True, slots=True)
class Compared:
    """What compare found; a value it could not give is None, never zero."""

    value: float | None
    """op over the newest window; None when it holds no sample"""
    usual: float | None
    """the median over the windows before that hold samples; None when none does"""
    ratio: float | None
    """value / usual; None when either is None or usual is 0"""
    samples: int
    """the samples of the newest window"""
    windows: int
    """the windows the usual stands on"""


@dataclass(frozen=True, slots=True)
class ComparedGroup:
    """What compare_groups found of one group: its name and labels, and what compare finds."""

    name: str
    labels: dict[str, str]
    """the labels by kept or without left"""
    value: float | None
    usual: float | None
    ratio: float | None
    samples: int
    windows: int


@dataclass(frozen=True, slots=True)
class ComparePage:
    """One page of compare_groups: its groups, and next while there is more, walked as a SeriesPage is."""

    groups: list[ComparedGroup]
    next: str | None
    """where the page after it begins; none on the last"""
    _read_on: Callable[[str], Awaitable[ComparePage]] = field(repr=False, compare=False)

    async def __aiter__(self) -> AsyncIterator[ComparedGroup]:
        page = self
        while True:
            for group in page.groups:
                yield group
            if page.next is None:
                return
            page = await page._read_on(page.next)


@dataclass(frozen=True, slots=True)
class Plan:
    """What a read or an aggregate would read, and the store's memory when its answer whole would pass it."""

    series: int
    bytes: int
    decoded: int
    exceeds: Exceeds | None


@dataclass(frozen=True, slots=True)
class NameInfo:
    """A name the store holds samples of."""

    name: str
    kind: SeriesKind
    series_count: int
    unit: str
    help: str
    keep: str
    retained_from: datetime
    """its oldest sample, or where its keep begins while it holds samples from before"""
    newest: datetime


@dataclass(frozen=True, slots=True)
class NamePage:
    names: list[NameInfo]
    next: str | None
    """where the next page starts; none on the last"""


@dataclass(frozen=True, slots=True)
class LabelPage:
    labels: list[str]
    next: str | None


@dataclass(frozen=True, slots=True)
class ValuePage:
    values: list[str]
    next: str | None


@dataclass(frozen=True, slots=True)
class Description:
    """A name's unit and help; both empty when nothing described it."""

    unit: str
    help: str


@dataclass(frozen=True, slots=True)
class MetricsDamage:
    """A series whose bytes no longer read, which delete removes."""

    name: str
    labels: dict[str, str]
    error: str


class Metrics:
    """A store's metrics: series by name and labels, their reads and aggregates, and the program's instruments."""

    def __init__(self, link: Link, instruments: Instruments) -> None:
        self._link = link
        self._instruments = instruments

    async def ingest(self, series: Series | Sequence[Series]) -> None:
        """Writes series and their samples in one write, every one or none: a refused series names itself.

        One call takes 100,000 samples, as one exporter's text does; one past a message goes up in pieces.
        """
        given = [series] if isinstance(series, Series) else list(series)
        body = MetricsIngest.encode(series=[_new_series(each) for each in given])

        async def attempt(connection: Connection) -> None:
            agreed = connection.session.agreed
            if agreed is not None and len(body) <= agreed.max_body:
                await connection.session.call(methods["metrics.ingest"], body)
                return
            asked = MetricsIngestUpload.encode(size=len(body))
            stream = await connection.session.open(methods["metrics.upload"], asked, False)
            await _uploaded(stream, body, piece_of(connection))

        await self._link.run("write", attempt)

    async def replace(self, series: Series, *, from_: datetime, to: datetime) -> None:
        """Replaces a gauge's samples from ``from_`` to ``to``, ``to`` excluded, with the series' own.

        Whether the store had packed them or not: a time given takes its value, a time not there
        before is added, and a time the series does not give goes. One write: a read sees the range
        as it was or as it is now, never half, and the same samples sent again write nothing. A
        counter's or a histogram's is an InvalidError::

            # the last three days read again from the shop's database, a refund taken off yesterday
            samples = [(day(3), 1000), (day(2), 1000), (day(1), 900)]
            corrected = Series(name="revenue", kind="gauge", labels={"shop": "msk"}, samples=samples)
            await store.metrics.replace(corrected, from_=day(3), to=day(0))
        """
        body = MetricsReplace.encode(
            {
                "series": _new_series(series),
                "from": unix_ms(from_, "a replace's from_"),
                "to": unix_ms(to, "a replace's to"),
            }
        )
        await self._link.run("write", lambda c: c.session.call(methods["metrics.replace"], body))

    async def ingest_prometheus(
        self,
        text: str | bytes,
        *,
        labels: Mapping[str, LabelValue] | None = None,
        at: Time | None = None,
        keep: Duration | None = None,
    ) -> None:
        """Reads the text an exporter serves, in Prometheus' format or OpenMetrics', and writes its series.

        Every one or none: a counter as a counter, a histogram's _bucket series as histogram. ``labels``
        go beside every series' own, ``at`` is the time of a sample the text gives none, the store's
        clock unless given, and ``keep`` how long every name of the text keeps its samples. A line it
        cannot read is an InvalidError naming the line::

            text = httpx.get("http://web-1:9100/metrics").text
            await store.metrics.ingest_prometheus(text, labels={"instance": "web-1"})
        """
        given = {
            "labels": {label: label_text(label, value) for label, value in (labels or {}).items()},
            "at": None if at is None else _stamp("text", at),
            "keep": None if keep is None else ms(keep, "metrics: keep"),
        }
        data = text.encode() if isinstance(text, str) else bytes(text)

        async def attempt(connection: Connection) -> None:
            body = _one_message(connection, data, given)
            if body is not None:
                await connection.session.call(methods["metrics.ingestPrometheus"], body)
                return
            asked = MetricsUpload.encode(given, size=len(data))
            stream = await connection.session.open(methods["metrics.uploadPrometheus"], asked, False)
            await _uploaded(stream, data, piece_of(connection))

        await self._link.run("write", attempt)

    async def read(self, **query: Unpack[SeriesQuery]) -> SeriesPage:
        """The samples of each series the query finds, in its range, any number of them, read a few MB at a time.

        Without limit the whole answer, held of the store's memory while it is built, 32 bytes a sample: past
        it a LimitError naming store memory, never a smaller answer. With limit, a page, which may hold fewer
        samples than limit and still have next; the pages read more than the store's memory holds.
        """
        _checked("read", query, _QUERY_FIELDS)
        await self._counted(query)
        parts = [
            MetricsRead.decode(part)
            for part in await self._download("metrics.read", MetricsQuery.encode(_query_of(query)))
        ]
        series: list[Series] = []
        more = False
        for piece in (each for part in parts for each in part.get("series", [])):
            times, values = _times_of(piece.get("times", b"")), _values_of(piece.get("values", b""))
            if more and series:
                cast("array[int]", series[-1].times).extend(times)
                cast("array[float]", series[-1].values).extend(values)
            else:
                kind = piece.get("kind", "gauge")
                series.append(Series(piece.get("name", ""), kind, dict(piece.get("labels", {})), None, times, values))
            more = piece.get("more", False)
            series[-1].more = more

        async def read_on(after: str) -> SeriesPage:
            return await self.read(**{**query, "after": after})

        return SeriesPage(series, parts[-1].get("next") if parts else None, read_on)

    async def latest(self, **query: Unpack[SeriesQuery]) -> list[Point]:
        """The newest sample of each series the query finds, when it has one in the range.

        However many series: the store's memory alone refuses them, a LimitError naming store memory.
        """
        _checked("latest", query, _QUERY_FIELDS)
        await self._counted(query)
        parts = await self._download("metrics.latest", MetricsQuery.encode(_query_of(query)))
        return [
            Point(
                each.get("name", ""), dict(each.get("labels", {})), _moment(each.get("at", 0)), each.get("value", 0.0)
            )
            for part in parts
            for each in MetricsLatest.decode(part).get("series", [])
        ]

    async def aggregate(self, **query: Unpack[AggregateQuery]) -> AggregatePage:
        """The buckets of each group of the series the query finds, each one exact value of op, rounded once.

        With limit, a page, which ends between two whole buckets of a group.
        """
        _checked("aggregate", query, _AGGREGATE_FIELDS)
        await self._counted(query)
        if "op" not in query:
            raise InvalidError(
                "an aggregate takes an op: count, sum, avg, min, max, increase, rate, delta, first, last, p95"
            )
        asked = MetricsAggregateAsked.encode(_aggregate_of(query))
        parts = [MetricsAggregates.decode(part) for part in await self._download("metrics.aggregate", asked)]
        groups: list[Aggregate] = []
        more = False
        for piece in (each for part in parts for each in part.get("groups", [])):
            buckets = [_bucket_of(bucket) for bucket in piece.get("buckets", [])]
            if more and groups:
                buckets = groups.pop().buckets + buckets
            more = piece.get("more", False)
            groups.append(Aggregate(piece.get("name", ""), dict(piece.get("labels", {})), buckets, more))

        async def read_on(after: str) -> AggregatePage:
            return await self.aggregate(**{**query, "after": after})

        return AggregatePage(groups, parts[-1].get("next") if parts else None, read_on)

    async def explain(self, **query: Unpack[AggregateQuery]) -> Plan:
        """What a read, or an aggregate when given its op, would read; it decodes no sample.

        exceeds names store memory when the call's answer whole would hold more than it: the call would raise a
        LimitError, and its pages answer.
        """
        _checked("explain", query, _AGGREGATE_FIELDS)
        asked = _aggregate_of(query) if "op" in query else {"query": _query_of(query)}
        plan = MetricsPlan.decode(await self._read("metrics.explain", MetricsAggregateAsked.encode(asked)))
        exceeds = plan.get("exceeds")
        return Plan(
            plan.get("series", 0),
            plan.get("bytes", 0),
            plan.get("decoded", 0),
            None
            if exceeds is None
            else Exceeds(exceeds.get("limit", ""), exceeds.get("wanted", 0), exceeds.get("bound", 0)),
        )

    async def compare(
        self,
        name: str,
        *,
        op: Op | str,
        window: Duration,
        against: Duration,
        where: Mapping[str, Condition] | None = None,
        same_hour: bool = False,
        estimate: bool = False,
        skip_nan: bool = False,
    ) -> Compared:
        """op over the newest window, [now - window, now], against the median of the windows before it.

        The windows before reach back over against: the same hours of each earlier day with same_hour, a day
        24 hours in no time zone, or every window before otherwise, 1000 at most. A window without a sample
        counts in no median, and a timer's percentile compares only with estimate.
        """
        asked = MetricsCompareAsked.encode(
            query=_query_of({"name": name, "where": where or {}}),
            op=op,
            window=ms(window, "compare's window"),
            against=ms(against, "compare's against"),
            same_hour=same_hour,
            estimate=estimate,
            skip_nan=skip_nan,
        )
        got = MetricsCompared.decode(await self._read("metrics.compare", asked))
        return Compared(
            got.get("value"), got.get("usual"), got.get("ratio"), got.get("samples", 0), got.get("windows", 0)
        )

    async def compare_groups(
        self,
        name: str,
        *,
        op: Op | str,
        window: Duration,
        against: Duration,
        where: Mapping[str, Condition] | None = None,
        by: Sequence[str] | None = None,
        without: Sequence[str] | None = None,
        same_hour: bool = False,
        estimate: bool = False,
        skip_nan: bool = False,
        limit: int | None = None,
        after: str | None = None,
    ) -> ComparePage:
        """What compare finds, for each group of the series apart, as an aggregate groups them by labels.

        Without limit every group, held of the store's memory, or a LimitError naming store memory; with limit
        a page of that many groups at most and next while there is more. A group has any number of series, for
        every op, and each window is read on its own under one clock.
        """
        query: dict[str, Any] = {"name": name, "where": where or {}}
        if limit is not None:
            query["limit"] = limit
        if after is not None:
            query["after"] = after
        asked = MetricsCompareAsked.encode(
            query=_query_of(query),
            op=op,
            window=ms(window, "compare's window"),
            against=ms(against, "compare's against"),
            same_hour=same_hour,
            estimate=estimate,
            skip_nan=skip_nan,
            by=None if by is None else list(by),
            without=None if without is None else list(without),
        )
        parts = [MetricsComparedGroups.decode(part) for part in await self._download("metrics.compareGroups", asked)]
        groups = [
            ComparedGroup(
                each.get("name", ""),
                dict(each.get("labels", {})),
                each.get("value"),
                each.get("usual"),
                each.get("ratio"),
                each.get("samples", 0),
                each.get("windows", 0),
            )
            for part in parts
            for each in part.get("groups", [])
        ]

        async def read_on(next_page: str) -> ComparePage:
            return await self.compare_groups(
                name,
                op=op,
                window=window,
                against=against,
                where=where,
                by=by,
                without=without,
                same_hour=same_hour,
                estimate=estimate,
                skip_nan=skip_nan,
                limit=limit,
                after=next_page,
            )

        return ComparePage(groups, parts[-1].get("next") if parts else None, read_on)

    async def names(self, *, prefix: str | None = None, limit: int | None = None, after: str | None = None) -> NamePage:
        """A page of the names the store holds samples of, in the byte order of their text."""
        asked = MetricsPageAsked.encode(prefix=prefix, limit=limit, after=after)
        page = MetricsNamePage.decode(await self._read("metrics.names", asked))
        names = [
            NameInfo(
                each.get("name", ""),
                each.get("kind", "gauge"),
                each.get("series_count", 0),
                each.get("unit", ""),
                each.get("help", ""),
                spelled_keep(each.get("keep", 0)),
                _moment(each.get("retained_from", 0)),
                _moment(each.get("newest", 0)),
            )
            for each in page.get("names", [])
        ]
        return NamePage(names, page.get("next"))

    async def label_names(
        self, name: str, *, prefix: str | None = None, limit: int | None = None, after: str | None = None
    ) -> LabelPage:
        """A page of a name's label names, but the store's own."""
        asked = MetricsPageAsked.encode(name=name, prefix=prefix, limit=limit, after=after)
        page = MetricsTextPage.decode(await self._read("metrics.labelNames", asked))
        return LabelPage(list(page.get("texts", [])), page.get("next"))

    async def label_values(
        self, name: str, label: str, *, prefix: str | None = None, limit: int | None = None, after: str | None = None
    ) -> ValuePage:
        """A page of the values a label of a name's series holds."""
        asked = MetricsPageAsked.encode(name=name, label=label, prefix=prefix, limit=limit, after=after)
        page = MetricsTextPage.decode(await self._read("metrics.labelValues", asked))
        return ValuePage(list(page.get("texts", [])), page.get("next"))

    async def describe(self, name: str, *, unit: str = "", help: str = "") -> None:
        """Sets a name's unit and help in place of what it had: what is not given is removed.

        They belong to the name, so a delete of its series leaves them.
        """
        body = MetricsDescription.encode(name=name, unit=unit, help=help)
        await self._link.run("write", lambda c: c.session.call(methods["metrics.describe"], body))

    async def description(self, name: str) -> Description:
        """A name's unit and help; both empty when nothing described it."""
        answer = MetricsDescription.decode(await self._read("metrics.description", MetricsNameAsked.encode(name=name)))
        return Description(answer.get("unit", ""), answer.get("help", ""))

    async def delete(self, *, name: str, labels: Mapping[str, LabelValue]) -> bool:
        """Removes the one series of exactly this name and these labels, whether its samples still read or not.

        True when the store held it; ``labels={}`` is the series without labels.
        """
        texts = {label: label_text(label, value) for label, value in labels.items()}
        body = MetricsSeriesNamed.encode(name=name, labels=texts)
        answer = await self._link.run("write", lambda c: c.session.call(methods["metrics.delete"], body))
        return MetricsDeleted.decode(answer).get("found", False)

    async def damaged(self) -> list[MetricsDamage]:
        """The series whose bytes no longer read, 1000 at most, each with what broke; deleting them shows the next."""
        answer = MetricsDamages.decode(await self._read("metrics.damaged", Empty.encode()))
        return [
            MetricsDamage(each.get("name", ""), dict(each.get("labels", {})), each.get("error", ""))
            for each in answer.get("damages", [])
        ]

    async def flush(self) -> None:
        """Sends what every instrument changed and has the store write its totals now, as it does every 15 seconds."""
        if await self._instruments.flush():
            return
        await self._link.run("write", lambda c: c.session.call(methods["metrics.flush"], Empty.encode()))

    def counter(
        self,
        name: str,
        *,
        unit: str | None = None,
        help: str | None = None,
        keep: Duration | None = None,
        max_series: int | None = None,
    ) -> Counter:
        """A total that only goes up, which the store keeps: processes counting into one series count into one total.

        ``max_series`` is the sets of labels it holds at once, 1 to 2000, 2000 unless given: a new one past them
        counts into its series of ``__overflow``, said once in TinyStore's lines.
        """
        declared = self._instruments.declare(name, "counter", unit=unit, help_=help, keep=keep, max_series=max_series)
        return Counter(self._instruments, declared, {})

    def gauge(
        self,
        name: str,
        *,
        unit: str | None = None,
        help: str | None = None,
        keep: Duration | None = None,
        max_series: int | None = None,
    ) -> Gauge:
        """A value that goes up and down: a queue's length, a temperature."""
        declared = self._instruments.declare(name, "gauge", unit=unit, help_=help, keep=keep, max_series=max_series)
        return Gauge(self._instruments, declared, {})

    def gauge_func(
        self,
        name: str,
        read: Callable[[], float | Awaitable[float]],
        *,
        labels: Mapping[str, LabelValue] | None = None,
        unit: str | None = None,
        help: str | None = None,
        keep: Duration | None = None,
    ) -> None:
        """A gauge whose value read gives every 15 seconds, of the set of labels given.

        Another set of the name takes a function of its own. It may be async,
        is never called again while a call of it runs, and an error or an
        answer that is not a number writes nothing that time, said once while
        it repeats::

            store.metrics.gauge_func("queue_depth", emails.depth, labels={"queue": "emails"})
        """
        self._instruments.reader(name, labels_of(labels or {}, False), read, unit=unit, help_=help, keep=keep)

    def timer(
        self,
        name: str,
        *,
        buckets: Sequence[float] | Literal["exponential"] | None = None,
        help: str | None = None,
        keep: Duration | None = None,
        max_series: int | None = None,
    ) -> Timer:
        """How many things took how long: their count, sum and longest in milliseconds, and their spread."""
        declared = self._instruments.declare(
            name, "timer", help_=help, keep=keep, buckets=buckets, max_series=max_series
        )
        return Timer(self._instruments, declared, {})

    def histogram(
        self,
        name: str,
        *,
        buckets: Sequence[float] | Literal["exponential"] | None = None,
        unit: str | None = None,
        help: str | None = None,
        keep: Duration | None = None,
        max_series: int | None = None,
    ) -> Histogram:
        """A timer of numbers that are not durations: a response's size in bytes."""
        declared = self._instruments.declare(
            name, "histogram", unit=unit, help_=help, keep=keep, buckets=buckets, max_series=max_series
        )
        return Histogram(self._instruments, declared, {})

    async def _counted(self, query: Mapping[str, object]) -> None:
        """What the instruments changed sent and applied before a read's first page, which the totals then hold.

        A page after it keeps the first page's clock, which what came since lies past.
        """
        if query.get("after") is None:
            await self._instruments.sent()

    async def _read(self, method: str, body: bytes) -> bytes:
        return await self._link.run("read", lambda c: c.session.call(methods[method], body))

    async def _download(self, method: str, body: bytes) -> list[bytes]:
        got = await self._link.run("read", lambda c: download(c, methods[method], body))
        return [got.trailer] if not got.items else [*got.items, got.trailer]


_QUERY_FIELDS = SeriesQuery.__required_keys__ | SeriesQuery.__optional_keys__
_AGGREGATE_FIELDS = AggregateQuery.__required_keys__ | AggregateQuery.__optional_keys__


def _checked(call: str, query: Mapping[str, object], known: frozenset[str]) -> None:
    """Refuses a field a call's query does not take, naming it: an aggregate's on a read as an aggregate's."""
    for key, value in query.items():
        if value is not None and key not in known and key in _AGGREGATE_FIELDS:
            raise InvalidError(f"metrics {call}: `{key}` is an aggregate's, which {call} is not")
    refuse_unknown(f"metrics {call}", query, known)


def _query_of(query: Mapping[str, Any]) -> dict[str, Any]:
    """A query as the wire carries it; a condition given as None is refused, never left out."""
    if "since" in query and "from_" in query:
        raise InvalidError("a query starts since a span before now or from a time, not both")
    since, from_, to = query.get("since"), query.get("from_"), query.get("to")
    where = cast("Mapping[str, Condition | None]", query.get("where") or {})
    return {
        "name": query.get("name"),
        "where": {label: _condition_of(label, condition) for label, condition in where.items()},
        "since": None if since is None else ms(since, "a query's since"),
        "from": None if from_ is None else unix_ms(from_, "a query's from_"),
        "to": None if to is None else unix_ms(to, "a query's to"),
        "limit": query.get("limit"),
        "after": query.get("after"),
    }


def _condition_of(label: str, condition: Condition | None) -> dict[str, Any]:
    if condition is None:
        raise InvalidError(f"where {label}: a condition given as None")
    if isinstance(condition, str | int | float | bool):
        return {"values": [label_text(label, condition)]}
    if isinstance(condition, Mapping):
        if "not" in condition:
            refused = condition["not"]
            values = cast("Sequence[LabelValue]", refused if isinstance(refused, list | tuple) else [refused])
            return {"values": [label_text(label, value) for value in values], "not": True}
        if "prefix" in condition:
            return {"prefix": str(condition["prefix"])}
        raise InvalidError(f'where {label}: a value, a list, {{"not": …}} or {{"prefix": …}}')
    return {"values": [label_text(label, value) for value in condition]}


def _aggregate_of(query: Mapping[str, Any]) -> dict[str, Any]:
    every, by, without = query.get("every"), query.get("by"), query.get("without")
    return {
        "query": _query_of(query),
        "every": None if every is None else ms(every, "an aggregate's every"),
        "calendar": query.get("calendar"),
        "time_zone": query.get("time_zone"),
        "op": query.get("op"),
        "by": None if by is None else list(by),
        "without": None if without is None else list(without),
        "estimate": query.get("estimate", False),
        "skip_nan": query.get("skip_nan", False),
        "fill": query.get("fill", False),
    }


def _bucket_of(bucket: dict[str, Any]) -> AggregateBucket:
    lower = bucket.get("lower")
    return AggregateBucket(
        at=_moment(bucket.get("at", 0)),
        samples=bucket.get("samples", 0),
        resets=bucket.get("resets", 0),
        partial=bucket.get("partial", False),
        gap=bucket.get("gap", False),
        value=bucket.get("value"),
        lower=lower,
        upper=None if lower is None else bucket.get("upper", float("inf")),
        estimate=bucket.get("estimate"),
        skipped=bucket.get("skipped", 0),
        date=None if (day := bucket.get("date")) is None else _date.fromisoformat(day),
    )


def _new_series(given: Series) -> dict[str, Any]:
    """A series to write, its samples as the two columns the wire carries."""
    labels = {label: label_text(label, value) for label, value in given.labels.items()}
    times, values = _columns_of(given)
    stamps = [_stamp(given.name, at) for at in times]
    return {
        "name": given.name,
        "kind": given.kind,
        "labels": labels,
        "times": struct.pack(f"<{len(stamps)}q", *stamps),
        "values": _value_bytes(values),
        "keep": None if given.keep is None else ms(given.keep, f"metrics {given.name}: keep"),
    }


def _columns_of(given: Series) -> tuple[Sequence[Time], Sequence[float]]:
    if given.samples is not None:
        if given.times is not None or given.values is not None:
            raise InvalidError(f"metrics {given.name}: samples, or times and values, not both")
        return [at for at, _ in given.samples], [value for _, value in given.samples]
    if given.times is None or given.values is None or len(given.times) != len(given.values):
        raise InvalidError(f"metrics {given.name}: samples, or times and values as long as each other")
    return given.times, given.values


def _one_message(connection: Connection, text: bytes, given: Mapping[str, Any]) -> bytes | None:
    """A text's one message, when it fits the body the connection agreed; a longer text goes in pieces."""
    agreed = connection.session.agreed
    most = agreed.max_body if agreed is not None else 0
    if len(text) > most:
        return None
    body = MetricsExposition.encode(given, text=text)
    return body if len(body) <= most else None


async def _uploaded(stream: Stream, text: bytes, piece: int) -> None:
    """Sends an upload's pieces as DATA within the stream's credit, the last ending them, and waits for its write.

    A text's or an ingest's. A connection lost before that last DATA left
    nothing written, so the upload goes again on the next one; lost after it,
    whether it was written is unknown.
    """
    ending = False
    view = memoryview(text)
    try:
        at = 0
        while not ending:
            ending = at + piece >= len(text)
            await stream.send(MetricsPiece.encode(bytes=view[at : at + piece] or None), ending)
            at += piece
        # the RESPONSE that began it, then the answer to its last piece
        await stream.next()
        await stream.next()
    except ConnectionLostError as err:
        if not ending:
            # the store let go of what came and wrote nothing, so the whole text goes again
            raise ConnectionLostError(str(err), sent=False) from err
        stream.cancel()
        raise OutcomeUnknownError(f"the connection was lost as the upload was written: {err}") from err
    except BaseException:
        stream.cancel()
        raise


def _stamp(name: str, at: Time) -> int:
    if isinstance(at, datetime):
        return unix_ms(at, f"metrics {name}: a sample's time")
    if isinstance(at, bool) or not isinstance(at, int):  # pyright: ignore[reportUnnecessaryIsInstance]
        raise InvalidError(f"metrics {name}: a sample's time {at!r}, where an aware datetime or unix milliseconds is")
    return at


def _value_bytes(values: Sequence[float]) -> bytes:
    """The values' bytes as they are, a NaN's payload with them: an array('d') is copied, a list packed."""
    if isinstance(values, array) and values.typecode == "d":
        if sys.byteorder == "little":
            return values.tobytes()
        swapped = array("d", values)
        swapped.byteswap()
        return swapped.tobytes()
    return struct.pack(f"<{len(values)}d", *values)


def _times_of(data: bytes) -> array[int]:
    """A column of int64 times, unix milliseconds."""
    times = array("q")
    times.frombytes(data)
    if sys.byteorder != "little":
        times.byteswap()
    return times


def _values_of(data: bytes) -> array[float]:
    """A column of float64 values, its bytes taken as they came, so that each value's bits stay."""
    values = array("d")
    values.frombytes(data)
    if sys.byteorder != "little":
        values.byteswap()
    return values
