"""Numbers that move over time, as docs/guides/metrics/README.md has them.

Written by tools/write_sync.py from metrics.py: change that, and run it again.
"""

from __future__ import annotations

from typing import TYPE_CHECKING

from ..metrics import (
    Aggregate,
    AggregateBucket,
    Compared,
    ComparedGroup,
    Condition,
    Description,
    Exceeds,
    MetricsDamage,
    NameInfo,
    Plan,
    Point,
    Series,
    SeriesQuery,
)
from ..metrics import AggregatePage as _AggregatePage
from ..metrics import ComparePage as _ComparePage
from ..metrics import Metrics as _Metrics
from ..metrics import SeriesPage as _SeriesPage
from ._bridge import Handle

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator, Mapping, Sequence
    from datetime import datetime
    from typing import Literal, Unpack

    from .._page import Page
    from .._time import Duration
    from ..instruments import Counter, Gauge, Histogram, LabelValue, Timer
    from ..metrics import AggregateQuery, Op, Time

__all__ = [
    "Aggregate",
    "AggregateBucket",
    "AggregatePage",
    "ComparePage",
    "Compared",
    "ComparedGroup",
    "Condition",
    "Description",
    "Exceeds",
    "Metrics",
    "MetricsDamage",
    "NameInfo",
    "Plan",
    "Point",
    "Series",
    "SeriesPage",
    "SeriesQuery",
]


class SeriesPage(Handle, of=_SeriesPage):
    """One page of a read: its series, and next while there is more.

    ``for`` over it gives its series, then those of each page after it,
    one page held at a time. Without limit it is the whole answer.
    """

    @property
    def items(self) -> list[Series]:
        return self._it.items

    @property
    def next(self) -> str | None:
        """where the page after it begins; none on the last"""
        return self._it.next

    def __iter__(self) -> Iterator[Series]:
        return self._bridge.walk(self._it, ahead=True)


class AggregatePage(Handle, of=_AggregatePage):
    """One page of an aggregate: its groups, and next while there is more, walked as a SeriesPage is.

    A page ends between two whole buckets. ``for`` gives a group a page
    cut once, whole, its parts joined, holding its buckets until the page that
    ends it.
    """

    @property
    def items(self) -> list[Aggregate]:
        return self._it.items

    @property
    def next(self) -> str | None:
        """where the page after it begins; none on the last"""
        return self._it.next

    def __iter__(self) -> Iterator[Aggregate]:
        return self._bridge.walk(self._it, ahead=True)


class ComparePage(Handle, of=_ComparePage):
    """One page of compare_groups: its groups, and next while there is more, walked as a SeriesPage is."""

    @property
    def items(self) -> list[ComparedGroup]:
        return self._it.items

    @property
    def next(self) -> str | None:
        """where the page after it begins; none on the last"""
        return self._it.next

    def __iter__(self) -> Iterator[ComparedGroup]:
        return self._bridge.walk(self._it, ahead=True)


class Metrics(Handle, of=_Metrics):
    """A store's metrics: series by name and labels, their reads and aggregates, and the program's instruments."""

    def ingest(self, series: Series | Sequence[Series]) -> None:
        """Writes series and their samples in one write, every one or none: a refused series names itself.

        One call takes 100,000 samples, as one exporter's text does; one past a message goes up in pieces.
        """
        return self._bridge.wait(self._it.ingest, series)

    def replace(self, series: Series, *, from_: datetime, to: datetime) -> None:
        """Replaces a gauge's samples from ``from_`` to ``to``, ``to`` excluded, with the series' own.

        Whether the store had packed them or not: a time given takes its value, a time not there
        before is added, and a time the series does not give goes. One write: a read sees the range
        as it was or as it is now, never half, and the same samples sent again write nothing. A
        counter's or a histogram's is an InvalidError::

            # the last three days read again from the shop's database, a refund taken off yesterday
            samples = [(day(3), 1000), (day(2), 1000), (day(1), 900)]
            corrected = Series(name="revenue", kind="gauge", labels={"shop": "msk"}, samples=samples)
            store.metrics.replace(corrected, from_=day(3), to=day(0))
        """
        return self._bridge.wait(self._it.replace, series, from_=from_, to=to)

    def ingest_prometheus(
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
            store.metrics.ingest_prometheus(text, labels={"instance": "web-1"})
        """
        return self._bridge.wait(self._it.ingest_prometheus, text, labels=labels, at=at, keep=keep)

    def read(self, **query: Unpack[SeriesQuery]) -> SeriesPage:
        """The samples of each series the query finds, in its range, any number of them, read a few MB at a time.

        Without limit the whole answer, held of the store's memory while it is built, 32 bytes a sample: past
        it a LimitError naming store memory, never a smaller answer. With limit, a page, which may hold fewer
        samples than limit and still have next; the pages read more than the store's memory holds.
        """
        return self._bridge.wrap(self._bridge.wait(self._it.read, **query))

    def latest(self, **query: Unpack[SeriesQuery]) -> list[Point]:
        """The newest sample of each series the query finds, when it has one in the range.

        However many series: the store's memory alone refuses them, a LimitError naming store memory.
        """
        return self._bridge.wait(self._it.latest, **query)

    def aggregate(self, **query: Unpack[AggregateQuery]) -> AggregatePage:
        """The buckets of each group of the series the query finds, each one exact value of op, rounded once.

        With limit, a page, which ends between two whole buckets of a group.
        """
        return self._bridge.wrap(self._bridge.wait(self._it.aggregate, **query))

    def explain(self, **query: Unpack[AggregateQuery]) -> Plan:
        """What a read, or an aggregate when given its op, would read; it decodes no sample.

        exceeds names store memory when the call's answer whole would hold more than it: the call would raise a
        LimitError, and its pages answer.
        """
        return self._bridge.wait(self._it.explain, **query)

    def compare(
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
        return self._bridge.wait(
            self._it.compare,
            name,
            op=op,
            window=window,
            against=against,
            where=where,
            same_hour=same_hour,
            estimate=estimate,
            skip_nan=skip_nan,
        )

    def compare_groups(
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
        return self._bridge.wrap(
            self._bridge.wait(
                self._it.compare_groups,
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
                after=after,
            )
        )

    def names(self, *, prefix: str | None = None, limit: int | None = None, after: str | None = None) -> Page[NameInfo]:
        """A page of the names the store holds samples of, in the byte order of their text."""
        return self._bridge.wait(self._it.names, prefix=prefix, limit=limit, after=after)

    def label_names(
        self, name: str, *, prefix: str | None = None, limit: int | None = None, after: str | None = None
    ) -> Page[str]:
        """A page of a name's label names, but the store's own."""
        return self._bridge.wait(self._it.label_names, name, prefix=prefix, limit=limit, after=after)

    def label_values(
        self, name: str, label: str, *, prefix: str | None = None, limit: int | None = None, after: str | None = None
    ) -> Page[str]:
        """A page of the values a label of a name's series holds."""
        return self._bridge.wait(self._it.label_values, name, label, prefix=prefix, limit=limit, after=after)

    def describe(self, name: str, *, unit: str = "", help: str = "") -> None:
        """Sets a name's unit and help in place of what it had: what is not given is removed.

        They belong to the name, so a delete of its series leaves them.
        """
        return self._bridge.wait(self._it.describe, name, unit=unit, help=help)

    def description(self, name: str) -> Description:
        """A name's unit and help; both empty when nothing described it."""
        return self._bridge.wait(self._it.description, name)

    def delete(self, *, name: str, labels: Mapping[str, LabelValue]) -> bool:
        """Removes the one series of exactly this name and these labels, whether its samples still read or not.

        True when the store held it; ``labels={}`` is the series without labels.
        """
        return self._bridge.wait(self._it.delete, name=name, labels=labels)

    def damaged(self) -> list[MetricsDamage]:
        """The series whose bytes no longer read, 1000 at most, each with what broke; deleting them shows the next."""
        return self._bridge.wait(self._it.damaged)

    def flush(self) -> None:
        """Sends what every instrument changed and has the store write its totals now, as it does every 15 seconds."""
        return self._bridge.wait(self._it.flush)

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
        return self._it.counter(name, unit=unit, help=help, keep=keep, max_series=max_series)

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
        return self._it.gauge(name, unit=unit, help=help, keep=keep, max_series=max_series)

    def gauge_func(
        self,
        name: str,
        read: Callable[[], float],
        *,
        labels: Mapping[str, LabelValue] | None = None,
        unit: str | None = None,
        help: str | None = None,
        keep: Duration | None = None,
    ) -> None:
        """A gauge whose value read gives every 15 seconds, of the set of labels given.

        Another set of the name takes a function of its own. It runs in a thread of its own, is never called
        again while a call of it runs, and an error or an
        answer that is not a number writes nothing that time, said once while
        it repeats::

            store.metrics.gauge_func("queue_depth", emails.depth, labels={"queue": "emails"})
        """
        return self._it.gauge_func(
            name,
            self._bridge.here(read, "Metrics.gauge_func: its read"),
            labels=labels,
            unit=unit,
            help=help,
            keep=keep,
        )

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
        return self._it.timer(name, buckets=buckets, help=help, keep=keep, max_series=max_series)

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
        return self._it.histogram(name, buckets=buckets, unit=unit, help=help, keep=keep, max_series=max_series)
