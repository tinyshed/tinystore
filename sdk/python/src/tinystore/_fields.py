"""The keys of a dict of options, or of a query's keyword arguments, checked against those the call knows.

One the SDK does not know would go nowhere: ``names`` on a metrics query
reached the store as no condition at all, and ``if_versoin`` on a delete
deleted whatever was there. So they are checked before anything is sent.
"""

from __future__ import annotations

from difflib import get_close_matches
from typing import TYPE_CHECKING, Any

from .errors import mistake

if TYPE_CHECKING:
    from collections.abc import Collection, Mapping


def refuse_unknown(what: str, given: Mapping[Any, object], known: Collection[str], said: str = "option") -> None:
    """Refuses a key of ``given`` that ``known`` does not hold, naming it and the nearest known one.

    Where none is near it says what there is. ``said`` is what the call calls
    them, a query's its fields.
    """
    for key in given:
        if key in known:
            continue
        near = get_close_matches(str(key), sorted(known), n=1)
        hint = f"did you mean `{near[0]}`?" if near else f"it takes {', '.join(sorted(known))}"
        raise mistake("option/unknown", f"{what}: no {said} `{key}`; {hint}")


def keys_of(of: Any) -> frozenset[str]:
    """The keys a TypedDict declares, which its types and ``refuse_unknown`` then share."""
    return of.__required_keys__ | of.__optional_keys__
