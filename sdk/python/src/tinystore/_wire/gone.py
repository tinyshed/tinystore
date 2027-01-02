"""The public names that left, by who had them.

Written by crates/protocol from protocol/gone.catalogue; `just protocol` writes it again.
"""

# ruff: noqa: E501
# fmt: off
from __future__ import annotations

from typing import NamedTuple


class Gone(NamedTuple):
    """The release that no longer has a name, and what to write now."""

    since: str
    fix: str


gone: dict[str, dict[str, Gone]] = {
    "AggregatePage": {
        "groups": Gone("0.16.0", "Read `page.items`."),
    },
    "ComparePage": {
        "groups": Gone("0.16.0", "Read `page.items`."),
    },
    "EventPage": {
        "events": Gone("0.16.0", "Read `page.items`."),
    },
    "FilePage": {
        "files": Gone("0.16.0", "Read `page.items`."),
    },
    "JobPage": {
        "jobs": Gone("0.16.0", "Read `page.items`."),
    },
    "LabelPage": {
        "labels": Gone("0.16.0", "Read `page.items`."),
    },
    "NamePage": {
        "names": Gone("0.16.0", "Read `page.items`."),
    },
    "Page": {
        "entries": Gone("0.16.0", "Read `page.items`."),
    },
    "RowPage": {
        "rows": Gone("0.16.0", "Read `page.items`."),
    },
    "SeriesPage": {
        "series": Gone("0.16.0", "Read `page.items`."),
    },
    "ValuePage": {
        "values": Gone("0.16.0", "Read `page.items`."),
    },
    "bounds": {
        "AGGREGATE_ROWS": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "COUNT_BYTES": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "SESSIONS": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "SESSION_BYTES": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "FILTER_ROWS": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "ROWS_BYTES": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "QUERY_SERIES": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "QUERY_BYTES": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "QUERY_SAMPLES": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
        "QUERY_ANSWER": Gone("0.14.0", "Take the cut out: no bound of its own holds such a call, only the store's memory."),
    },
    "tinystore": {
        "FilePage": Gone("0.16.0", "Write `tinystore.Page[tinystore.FileInfo]`."),
        "JobPage": Gone("0.16.0", "Write `tinystore.Page[tinystore.Job[T]]`."),
        "EventPage": Gone("0.16.0", "Write `tinystore.Page[tinystore.Event]`."),
        "RowPage": Gone("0.16.0", "Write `tinystore.Page[T]`, T the row's type."),
        "NamePage": Gone("0.16.0", "Write `tinystore.Page[tinystore.NameInfo]`."),
    },
}
