"""Search, as docs/guides/search/README.md has it.

Written by tools/write_sync.py from search.py: change that, and run it again.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING, Any

from ..search import (
    _UNSET,  # pyright: ignore[reportPrivateUsage]
    Doc,
    Group,
    Hit,
    Hybrid,
    IndexInfo,
    IndexStatus,
    ManyGroup,
    ManyResult,
    Mark,
    Match,
    Merged,
    Result,
    Snippet,
    Total,
    Vectors,
    and_,
    or_,
)
from ..search import Among as _Among
from ..search import Searchable as _Searchable
from ..search import SearchIndex as _SearchIndex
from ..search import TableIndex as _TableIndex
from ._bridge import Handle, stands_for

if TYPE_CHECKING:
    from collections.abc import Mapping, Sequence
    from typing import Literal

    from .._wire.codec import Key
    from ..search import Aliases, Vector, Where

__all__ = [
    "Among",
    "Doc",
    "Group",
    "Hit",
    "Hybrid",
    "IndexInfo",
    "IndexStatus",
    "ManyGroup",
    "ManyResult",
    "Mark",
    "Match",
    "Merged",
    "Result",
    "SearchIndex",
    "Searchable",
    "Snippet",
    "TableIndex",
    "Total",
    "Vectors",
    "and_",
    "or_",
]


@dataclass(frozen=True, slots=True)
class Among:
    """An index a search among several asks, and its search as a search of it alone says it.

    ``boost`` is what its hits weigh in ``merged``, a positive number; ``limit``
    10 unless said and ``offset`` the hits passed before the first answered,
    together 1000 at most, and the group's ``more`` says whether the index
    has more, its next page at ``offset + limit``; ``where``, ``prefix``,
    ``matches`` and ``snippet`` as a search of the index alone takes them.
    """

    index: SearchIndex[Any] | TableIndex[Any]
    boost: float | None = None
    where: Where | None = None
    limit: int | None = None
    offset: int | None = None
    prefix: bool | Literal["every"] = False
    matches: bool = False
    snippet: Mapping[str, Any] | None = None


stands_for(Among, _Among)


class Searchable[T](Handle, of=_Searchable):
    """What every index answers: its searches, and where it stands."""

    @property
    def name(self) -> str:
        return self._it.name

    def search(
        self,
        text: str = "",
        *,
        vector: Vector | None = None,
        where: Where | None = None,
        hybrid: Hybrid | None = None,
        min_similarity: float | None = None,
        prefix: bool | Literal["every"] = False,
        matches: bool = False,
        snippet: Mapping[str, Any] | None = None,
        total: bool = False,
        limit: int | None = None,
        offset: int | None = None,
    ) -> Result[T]:
        """The best ten, or limit, by text's words, by a vector, or by both, kept to what where passes.

        Both at once scale each half's best hundred and sum them at the
        index's vector weight. Of equal scores the one set first comes first.
        With prefix, the last word is read as the start of a word too, as a
        search box types: "crypt" finds "cryptography" as well, at half its
        field's weight; a word a space follows is whole, and so is one of a
        single letter. With prefix="every", every word of two letters or more
        is read so, the first eight, as people shorten each word of a name:
        "лин алг" finds "Линейная алгебра"; a document that holds a word for
        each word of the text comes first, its score raised above the rest.
        With matches, each hit says where the search's words matched it, as a
        search box shows them in bold: ranges of code points of each field's
        text, a word found as written, by its stem, in another form or once
        corrected whole, and a word a prefix began by the letters typed. With snippet,
        {"field": "plain", "around": 60}, each hit's snippet of that field:
        its own text from around characters before the field's first match to
        around after it, 1 to 1000 and 80 unless said, cut where a word
        starts and ends, … where text was cut; a hit that matched elsewhere,
        or by its vector alone, gets the field's first 2 × around characters.
        With min_similarity,
        the least cosine a document's vector has with the search's for the
        vector to find it: a search by its vector alone leaves out the hits
        under it, and one by words too adds nothing for them to the sum.
        With total, the result counts the documents it finds as well, under
        its where and whatever its limit and offset: exactly up to 10,000,
        and past it 10,000 with at_least; it reads every posting of its
        words, which a search alone skips most of; invalid beside a vector.
        """
        return self._bridge.wait(
            self._it.search,
            text,
            vector=vector,
            where=where,
            hybrid=hybrid,
            min_similarity=min_similarity,
            prefix=prefix,
            matches=matches,
            snippet=snippet,
            total=total,
            limit=limit,
            offset=offset,
        )

    def status(self) -> IndexStatus:
        """Where the index stands; a search never waits, and answers by the settings it serves."""
        return self._bridge.wait(self._it.status)

    def ready(self) -> None:
        """Waits until the index serves the settings it was opened with; a rebuild that failed raises why."""
        return self._bridge.wait(self._it.ready)


class SearchIndex[T](Searchable[T], of=_SearchIndex):
    """Documents of one type by id, found again by their words, vectors or both: ``store.index(name, Article)``."""

    def set(self, id: Key, value: T, *, vector: Vector | None = _UNSET, aliases: Aliases | None = None) -> None:
        """Sets the document id to value, replacing it whole; the next search sees it.

        On an index with vectors a set gives its vector, or None for a
        document only its words find. Its aliases, ``{"кмзи": "name"}``,
        find it as a match of the field each stands for and mark that
        field's text; a set without them leaves the document none.
        """
        return self._bridge.wait(self._it.set, id, value, vector=vector, aliases=aliases)

    def set_many(self, documents: Sequence[tuple[Key, T] | tuple[Key, T, Vector | None] | Doc[T]]) -> None:
        """Sets every document in one commit, all of them or none: (id, value), (id, value, vector) or a Doc.

        A call holds 1,000 documents at most, ``bounds.SET_MANY_DOCUMENTS``, and
        16 MiB of JSON, ``bounds.SET_MANY_BYTES``. Past either it raises a
        ``LimitError`` that names the bound.
        """
        return self._bridge.wait(self._it.set_many, documents)

    def delete(self, id: Key) -> bool:
        """Deletes the document id; says whether there was one."""
        return self._bridge.wait(self._it.delete, id)

    def get(self, id: Key) -> T | None:
        """The document id, or None."""
        return self._bridge.wait(self._it.get, id)


class TableIndex[T](Searchable[T], of=_TableIndex):
    """A table's rows found again by their words, vectors or both, each hit's value its row as ``db.all`` reads it.

    The table owns the rows, and every change of one reaches the index in the
    commit that makes it.
    """
