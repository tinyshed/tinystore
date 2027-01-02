"""Search as docs/guides/search/README.md has it, through each way a store is reached.

Documents set by id and found by their words, a vector, or both, kept to what
a where passes, an index read again beside itself, a table's index, and an
index dropped.
"""

from __future__ import annotations

import struct
from array import array
from dataclasses import dataclass, field
from typing import Any

import pytest

import tinystore
from tinystore import Hybrid, Vectors, search


@dataclass
class Article:
    title: str
    body: str


@dataclass
class Product:
    title: str
    category: str | None = None
    price: int | None = None
    tags: list[str] = field(default_factory=list[str])


def ids(result: tinystore.Result[Any]) -> list[str]:
    return [hit.id for hit in result.hits]


async def test_documents_set_by_id_are_found_by_any_of_their_words_the_best_first(store: tinystore.Store) -> None:
    articles = store.index("articles", Article, fields={"title": 2, "body": 1})
    await articles.set("a", Article("Sourdough bread", "flour, water and salt"))
    await articles.set_many([("b", Article("Rye", "bread from rye flour")), ("c", Article("Butter", "milk and cream"))])
    result = await articles.search("bread salt")
    assert ids(result) == ["a", "b"]
    assert result.hits[0].value == Article("Sourdough bread", "flour, water and salt")
    assert len((await articles.search(text="flour", limit=1, offset=1)).hits) == 1
    assert (await articles.search("Sourdouhg")).corrected == "sourdough"
    assert await articles.get("c") == Article("Butter", "milk and cream")
    assert await articles.delete("c")
    assert await articles.get("c") is None
    assert not await articles.delete("c")


@dataclass
class Course:
    name: str


# contract: SRCH-11
async def test_a_word_typed_halfway_finds_the_words_it_begins_with_prefix_and_nothing_without(
    store: tinystore.Store,
) -> None:
    courses = store.index("courses", Course, fields={"name": 1})
    names = [
        "Cryptographic methods of information security",
        "Cryptanalysis",
        "Cryptography",
        "Foundations of cryptography",
    ]
    await courses.set_many([(str(n), Course(name)) for n, name in enumerate(names, start=1)])
    assert ids(await courses.search("crypt")) == []
    assert ids(await courses.search("crypt", prefix=True)) == ["2", "3", "4", "1"]
    assert ids(await courses.search("cryptograph", prefix=True)) == ["3", "4", "1"]
    assert ids(await courses.search("crypt ", prefix=True)) == []


# contract: SRCH-32
async def test_an_english_word_held_in_another_form_alone_is_found_by_it_marked_and_not_corrected(
    store: tinystore.Store,
) -> None:
    shop = store.index("shop", Course, fields={"name": 1})
    await shop.set_many([("1", Course("green pears")), ("2", Course("a box"))])
    found = await shop.search("pear", matches=True)
    assert (ids(found), found.corrected) == (["1"], None)
    assert [(match.start, match.end, match.word) for match in found.hits[0].matches or []] == [(6, 11, "pear")]
    assert ids(await shop.search("boxes")) == ["2"]


# contract: SRCH-12
async def test_a_word_typed_with_the_other_layout_on_is_read_as_its_keys_type_there_and_corrected_says_so(
    store: tinystore.Store,
) -> None:
    courses = store.index("catalogue", Course, fields={"name": 1}, layouts=["ru", "en"])
    names = [
        "Криптографические методы защиты информации",
        "Линейная алгебра",
        "Python для анализа данных",
        "Инженерная графика",
    ]
    await courses.set_many([(str(n), Course(name)) for n, name in enumerate(names, start=1)])

    async def found(text: str) -> tuple[list[str], str | None]:
        result = await courses.search(text, prefix=True)
        return ids(result), result.corrected

    assert await found("rhbgnj") == (["1"], "крипто")
    assert await found("kby fku") == (["2"], "kby алг")
    assert await found("by; uhfa") == (["4"], "by; граф")
    assert await found("знерщт") == (["3"], "python")
    assert await found("python") == (["3"], None)


# contract: SRCH-13
async def test_prefix_every_reads_each_word_as_a_start_a_document_holding_one_for_each_first(
    store: tinystore.Store,
) -> None:
    courses = store.index("shortened", Course, fields={"name": 1})
    names = ["Линейная алгебра", "Алгоритмизация и программирование", "Проектирование технологических линий"]
    await courses.set_many([(str(n), Course(name)) for n, name in enumerate(names, start=1)])
    assert ids(await courses.search("лин алг", prefix="every")) == ["1", "3", "2"]
    assert ids(await courses.search("алг лин", prefix="every")) == ["1", "3", "2"]
    assert ids(await courses.search("лин алгебра", prefix="every")) == ["1", "3"]
    assert ids(await courses.search("линейная алг", prefix="every")) == ["1", "2"]
    assert ids(await courses.search("лин алг", prefix=True)) == ["3", "1", "2"]


@dataclass
class Listed:
    name: str
    short: str
    tags: list[str] = field(default_factory=list[str])


# contract: SRCH-14
async def test_a_hit_says_where_it_matched_in_code_points_that_slice_its_own_strings(
    store: tinystore.Store,
) -> None:
    catalog = store.index("catalog", Listed, fields={"name": 2, "short": 1, "tags": 1})
    await catalog.set_many(
        [
            ("1", Listed("Линейная алгебра и аналитическая геометрия", "ЛААГ")),
            ("2", Listed("Криптографические методы защиты информации", "КМЗИ")),
            ("3", Listed("🦀 Ёлка", "", ["ёлки", "пальмы"])),
        ]
    )

    def sliced(value: Listed, match: tinystore.Match) -> str:
        text = value.tags[match.item or 0] if match.field == "tags" else getattr(value, match.field)
        return text[match.start : match.end]

    async def shown(text: str) -> list[tuple[str, str, str, str]]:
        result = await catalog.search(text, prefix=True, matches=True)
        return [(hit.id, m.field, sliced(hit.value, m), m.word) for hit in result.hits for m in hit.matches or []]

    assert await shown("алгебре") == [("1", "name", "алгебра", "алгебре")]
    assert await shown("крипто") == [("2", "name", "Крипто", "крипто")]
    assert await shown("криптографичесике методы") == [
        ("2", "name", "Криптографические", "криптографичесике"),
        ("2", "name", "методы", "методы"),
    ]
    # the crab before Ёлка is one code point, where UTF-16 counts two
    tree = (await catalog.search("елка", matches=True)).hits[0]
    assert tree.matches == [
        tinystore.Match("name", 2, 6, "елка"),
        tinystore.Match("tags", 0, 4, "елка", item=0),
    ]
    assert (await catalog.search("елка")).hits[0].matches is None


# contract: SRCH-23
async def test_a_short_form_finds_its_phrase_and_the_phrase_its_short_form(store: tinystore.Store) -> None:
    synonyms = {"кмзи": "криптографические методы защиты информации", "ml": "machine learning"}
    catalog = store.index("abbreviated", Course, fields={"name": 4}, synonyms=synonyms)
    await catalog.set("c-1", Course("Криптографические методы защиты информации"))
    await catalog.set("c-2", Course("Экзамен по КМЗИ"))
    assert sorted(hit.id for hit in (await catalog.search("кмзи")).hits) == ["c-1", "c-2"]
    result = await catalog.search("защиты информации", matches=True)
    exam = next(hit for hit in result.hits if hit.id == "c-2")
    assert exam.matches is not None
    assert exam.value.name[exam.matches[0].start : exam.matches[0].end] == "КМЗИ"
    with pytest.raises(tinystore.InvalidError):
        await store.index("refused", Course, synonyms={"machine learning": "ml"}).search("ml")


# contract: SRCH-30, SRCH-31
async def test_a_documents_aliases_find_it_alone_as_a_match_of_their_field(store: tinystore.Store) -> None:
    courses = store.index("aliased", Course, fields={"name": 1})
    kmzi = "Криптографические методы защиты информации"
    await courses.set("1", Course(kmzi), aliases={"кмзи": "name"})
    await courses.set_many(
        [
            search.Doc("2", Course("Теория принятия решений"), aliases={"тп": "name"}),
            search.Doc("3", Course("Технологии программирования"), aliases={"тп": "name"}),
            ("4", Course("Теория вероятностей")),
        ]
    )
    assert sorted(hit.id for hit in (await courses.search("тп")).hits) == ["2", "3"]
    hit = (await courses.search("КМЗИ", matches=True)).hits[0]
    assert hit.matches == [tinystore.Match("name", 0, len(kmzi), "КМЗИ")]
    await courses.set("2", Course("Теория принятия решений"))
    assert [hit.id for hit in (await courses.search("тп")).hits] == ["3"]
    with pytest.raises(tinystore.InvalidError):
        await courses.set("5", Course(kmzi), aliases={"кмзи": "title"})


@dataclass
class Page:
    title: str
    plain: str


# contract: SRCH-22
async def test_a_hits_snippet_is_cut_around_its_first_match_its_marks_in_code_points(store: tinystore.Store) -> None:
    pages = store.index("pages", Page, fields={"title": 2, "plain": 1})
    plain = "🦀 In the first term we read sets. Then linear algebra took three weeks of the term."
    await pages.set("p-1", Page("Notes", plain))
    result = await pages.search("algebra", snippet={"field": "plain", "around": 12})
    hit = result.hits[0]
    assert hit.snippet == tinystore.Snippet("…Then linear algebra took three…", [tinystore.Mark(13, 20)])
    assert hit.matches is None
    whole = (await pages.search("algebra", snippet={"field": "plain"})).hits[0].snippet
    assert whole is not None
    assert (whole.text, whole.marks) == (plain, [tinystore.Mark(46, 53)])
    with pytest.raises(tinystore.InvalidError):
        await pages.search("algebra", snippet={"field": "body"})
    for around in ("12", 1.5, True):
        with pytest.raises(tinystore.InvalidError, match="around"):
            await pages.search("algebra", snippet={"field": "plain", "around": around})


def test_a_hit_is_built_by_place_as_before_snippets_its_snippet_last() -> None:
    hit = tinystore.Hit("a", None, 1.0, None, 0.5, 0.25)
    assert (hit.text_score, hit.similarity, hit.snippet) == (0.5, 0.25, None)


@dataclass
class Offered:
    title: str


@dataclass
class SpacePage:
    title: str
    plain: str
    space_id: int


# contract: SRCH-25, SRCH-26, SRCH-27
async def test_one_question_of_several_indexes_answers_a_group_an_index_and_every_hit_merged_by_rank(
    store: tinystore.Store,
) -> None:
    courses = store.index("box_courses", Offered, fields={"title": 1})
    pages = store.index("box_pages", SpacePage, fields={"title": 2, "plain": 1}, filters=["space_id"])
    people = store.index("box_people", fields={"name": 1})
    await courses.set_many([("c-1", Offered("Linear algebra")), ("c-2", Offered("Algebra of logic"))])
    await pages.set_many(
        [
            ("p-1", SpacePage("Notes", "In the term we read linear algebra.", 7)),
            ("p-2", SpacePage("Algebra", "Another space.", 8)),
        ]
    )
    await people.set("u-1", {"name": "Ada"})
    found = await store.search(
        "algebra",
        among=[
            search.Among(courses, boost=2, limit=1),
            search.Among(pages, where={"space_id": 7}, limit=5, snippet={"field": "plain", "around": 12}),
            search.Among(people, limit=5),
        ],
    )
    assert [group.index for group in found.groups] == ["box_courses", "box_pages", "box_people"]
    first, second, third = found.groups
    assert (len(first.hits), first.more) == (1, True)
    assert isinstance(first.hits[0].value, Offered), "each group's hits of its index's type"
    assert [hit.id for hit in second.hits] == ["p-1"]
    assert second.hits[0].snippet is not None
    assert second.hits[0].snippet.text == "…read linear algebra."
    assert third.hits == [] and third.error is None
    assert [(merged.index, merged.hit.id) for merged in found.merged] == [
        ("box_courses", first.hits[0].id),
        ("box_pages", "p-1"),
    ]
    assert found.merged[0].hit is first.hits[0], "the hit its group holds, not a copy"
    await store.drop_index("box_people")
    failed = await store.search("algebra", among=[search.Among(courses), search.Among(people)])
    assert isinstance(failed.groups[1].error, tinystore.InvalidError)
    assert "index box_people" in str(failed.groups[1].error)
    assert sorted(merged.hit.id for merged in failed.merged) == ["c-1", "c-2"]
    with pytest.raises(tinystore.InvalidError):
        await store.search("algebra", among=[])


# contract: SRCH-29
async def test_a_group_pages_past_a_hundred_by_its_offset(store: tinystore.Store) -> None:
    kinds = store.index("box_kinds", fields={"name": 1})
    notes = store.index("box_notes", fields={"name": 1})
    await kinds.set_many([(str(n), {"name": f"algebra {n}"}) for n in range(300)])
    await notes.set("1", {"name": "algebra notes"})
    alone = [hit.id for hit in (await kinds.search("algebra", limit=200)).hits]
    wide = (await store.search("algebra", among=[search.Among(kinds, limit=150)])).groups[0]
    assert [hit.id for hit in wide.hits] == alone[:150] and wide.more
    second = await store.search("algebra", among=[search.Among(kinds, limit=20, offset=20), search.Among(notes)])
    assert [hit.id for hit in second.groups[0].hits] == alone[20:40]
    assert second.merged[0].index == "box_notes", "the index's 21st hit weighs less than the other's first"
    last = (await store.search("algebra", among=[search.Among(kinds, limit=20, offset=290)])).groups[0]
    assert (len(last.hits), last.more) == (10, False)
    with pytest.raises(tinystore.LimitError):
        await store.search("algebra", among=[search.Among(kinds, offset=995)])
    with pytest.raises(TypeError, match="offsets"):
        search.Among(kinds, offsets=20)  # pyright: ignore[reportCallIssue]


async def test_a_hit_keeps_each_half_of_its_score_and_a_floor_keeps_a_far_vector_out_of_the_sum(
    store: tinystore.Store,
) -> None:
    opinions = store.index("opinions", Product, fields=["title"], vectors=Vectors(dimensions=3))
    await opinions.set("dota", Product("dota is dead"), vector=[1, 0, 0])
    await opinions.set("rain", Product("loves the rain"), vector=[0, 1, 0])
    await opinions.set("patch", Product("the new dota patch"), vector=[0, 0, 1])
    far = [-1, -1, -1]
    summed = await opinions.search("dota", vector=far)
    rain = next(hit for hit in summed.hits if hit.id == "rain")
    assert (rain.score, rain.text_score) == (0.5, None)
    assert rain.similarity == pytest.approx(-(3**-0.5))
    floored = await opinions.search("dota", vector=far, min_similarity=0.58)
    assert ids(floored) == ["dota", "patch"]
    assert all(hit.text_score is not None and hit.similarity is not None for hit in floored.hits)
    with pytest.raises(tinystore.InvalidError, match="rerank"):
        await opinions.search("dota", vector=far, min_similarity=0.58, hybrid=Hybrid(rerank=True))


async def test_a_vector_finds_the_nearest_by_its_cosine_and_with_words_both_are_summed_or_reranked(
    store: tinystore.Store,
) -> None:
    shoes = store.index(
        "shoes", Product, fields=["title"], filters=["category", "price", "tags"], vectors=Vectors(dimensions=3)
    )
    await shoes.set("a", Product("red shoes", "shoes", 50, ["sale"]), vector=[1, 0, 0])
    await shoes.set("b", Product("blue shoes", "boots", 150), vector=array("f", [0, 1, 0]))
    await shoes.set("c", Product("red hat"), vector=None)
    assert ids(await shoes.search(vector=[1, 0, 0])) == ["a", "b"]
    reranked = await shoes.search("red", vector=[0, 1, 0], hybrid=Hybrid(rerank=True))
    assert ids(reranked) == ["a", "c"]
    assert reranked.hits[1].score == -1
    cheap = await shoes.search("shoes", where={"category": ["shoes", "boots"], "price": {"lt": 100}})
    assert ids(cheap) == ["a"]
    assert ids(await shoes.search("red", where={"category": None})) == ["c"]
    either = await shoes.search("shoes", where=search.or_({"tags": "sale"}, {"price": {"gte": 100}}))
    assert ids(either) == ["a", "b"]
    with pytest.raises(tinystore.InvalidError):
        await shoes.set("d", Product("no vector said"))
    with pytest.raises(tinystore.InvalidError, match="a where of price: no option `above`; it takes gt, gte, lt, lte"):
        await shoes.search("red", where={"price": {"above": 1}})


async def test_a_field_added_to_an_index_that_holds_documents_is_read_beside_it_until_it_switches_in(
    store: tinystore.Store,
) -> None:
    notes = store.index("notes", Article, fields=["title"])
    await notes.set("n", Article("bread", "salt"))
    both = store.index("notes", Article, fields=["title", "body"])
    await both.ready()
    assert await both.status() == tinystore.IndexStatus("ready")
    assert ids(await both.search("salt")) == ["n"]
    manual = store.index("notes", fields=["title"], rebuild="manual")
    assert (await manual.status()).state == "ready"
    refused = store.index("notes", fields=["title", "body", "tags"], rebuild="manual")
    with pytest.raises(tinystore.InvalidError):
        await refused.status()
    reindexed = await store.reindex("notes", fields=["title", "body"], rebuild="manual")
    await reindexed.ready()


@dataclass
class Row:
    id: int
    title: str
    done: int
    embedding: bytes | None


async def test_a_tables_index_finds_its_rows_each_hit_its_row_and_follows_every_write_to_the_table(
    store: tinystore.Store,
) -> None:
    db = await store.database(
        "shop",
        migrations={
            "0001_articles.sql": "create table articles (id integer primary key, title text not null, "
            "done integer not null default 0, embedding blob)"
        },
    )
    await db.exec("insert into articles (id, title) values (1, 'Sourdough bread')")
    articles = db.search_index(
        "articles_search",
        Row,
        table="articles",
        fields=["title"],
        filters=["done"],
        vectors=Vectors(column="embedding", dimensions=3),
    )
    await articles.ready()
    assert ids(await articles.search("bread")) == ["1"]
    embedding = struct.pack("<3f", 1, 0, 0)
    await db.exec("insert into articles (id, title, done, embedding) values (2, 'Rye bread', 1, ?)", embedding)
    done = await articles.search("bread", where={"done": True})
    assert ids(done) == ["2"]
    assert done.hits[0].value.title == "Rye bread"
    assert ids(await articles.search(vector=[1, 0, 0])) == ["2"]
    with pytest.raises(tinystore.InvalidError):
        await db.exec("insert into articles (id, title, embedding) values (3, 'ragged', ?)", bytes(5))
    assert await db.scalar(int, "select count(*) from articles where id = 3") == 0
    assert await db.drop_search_index("articles_search")
    with pytest.raises(tinystore.InvalidError):
        await articles.search("bread")


@dataclass
class Staff:
    name: str
    role: str


# contract: SRCH-18
async def test_a_total_counts_what_a_search_finds_under_its_where_whatever_its_page(store: tinystore.Store) -> None:
    people = store.index("people_total", Staff, fields=["name"], filters=["role"])
    roles = ["teacher", "student", "student"]
    await people.set_many([(f"p{n}", Staff(f"Ivanov {n}", roles[n % 3])) for n in range(30)])
    found = await people.search("ivanov", where={"role": "teacher"}, limit=2, total=True)
    assert len(found.hits) == 2
    assert found.total == tinystore.Total(count=10, at_least=False)
    assert (await people.search("ivanov")).total is None


@dataclass
class Person:
    id: int
    name: str
    role: str


# contract: SRCH-17
async def test_a_tables_index_keeps_a_search_to_the_values_a_statement_of_its_database_gives(
    store: tinystore.Store,
) -> None:
    db = await store.database(
        "school",
        migrations={
            "0001_people.sql": "create table people (id integer primary key, name text not null, role text not null);"
            "create table members (course integer not null, person integer not null)"
        },
    )
    await db.exec("insert into people values (1, 'Ivanov', 'student'), (2, 'Ivanov', 'teacher'), (3, 'Ivanov', 'x')")
    await db.exec("insert into members values (7, 1), (7, 2), (8, 3)")
    people = db.search_index("people_search", Person, table="people", fields=["name"], filters=["role"])
    await people.ready()
    mine = tinystore.sql("select person from members where course = ?", 7)
    assert ids(await people.search("ivanov", where={"id": mine})) == ["1", "2"]
    roles = tinystore.sql("select role from people where id = ?", 1)
    assert ids(await people.search("ivanov", where={"id": mine, "role": roles})) == ["1"]
    notes = store.index("notes_statement", str)
    with pytest.raises(tinystore.InvalidError):
        await notes.search("x", where={"id": mine})
    assert await db.drop_search_index("people_search")


@dataclass
class Task:
    space: str
    n: int
    title: str


# contract: SRCH-19
async def test_a_tables_index_keyed_by_two_columns_names_each_hit_by_their_values_together(
    store: tinystore.Store,
) -> None:
    db = await store.database(
        "tasks",
        migrations={
            "0001_tasks.sql": "create table tasks (space text not null, n integer not null, title text not null, "
            "primary key (space, n))"
        },
    )
    await db.exec("insert into tasks values ('NW', 6, 'login screen'), ('EU', 6, 'login screen')")
    tasks = db.search_index(
        "tasks_search", Task, table="tasks", key=("space", "n"), fields=["title"], filters=["space"]
    )
    await tasks.ready()
    found = await tasks.search("screen", where={"space": "NW"})
    assert ids(found) == ['["NW",6]']
    assert found.hits[0].value == Task("NW", 6, "login screen")
    assert await db.drop_search_index("tasks_search")


async def test_an_index_is_listed_and_dropped_with_every_document_it_holds(store: tinystore.Store) -> None:
    posts = store.index("posts", str)
    await posts.set("p", "hello")
    [post] = [index for index in await store.indexes() if index.name == "posts"]
    assert post.documents == 1
    assert post.opened is not None
    assert await store.drop_index("posts")
    assert not await store.drop_index("posts")
    with pytest.raises(tinystore.InvalidError):
        await posts.search("hello")


def test_a_where_is_written_as_the_wire_takes_it() -> None:
    assert search.where_json({"a": 1, "b": None, "c": ["x", "y"], "d": {"gte": 2}}) == (
        '[{"eq":["a",1]},{"missing":"b"},{"in":["c",["x","y"]]},{"range":["d",{"gte":2}]}]'
    )
    assert (
        search.where_json(search.or_({"a": 1}, {"b": True}))
        == '[{"or":[{"and":[{"eq":["a",1]}]},{"and":[{"eq":["b",true]}]}]}]'
    )
    with pytest.raises(tinystore.InvalidError):
        search.where_json({"a": float("nan")})
    statements: list[dict[str, Any]] = []
    assert search.where_json({"id": tinystore.sql("select ?", 1)}, statements) == '[{"in":["id",{"statement":0}]}]'
    assert statements == [{"text": "select ?", "values": [1]}]


async def test_a_search_among_indexes_of_a_table_is_refused_from_inside_its_databases_transaction(
    store: tinystore.Store,
) -> None:
    db = await store.database(
        "among_tx", migrations={"0001_notes.sql": "create table notes (id integer primary key, title text)"}
    )
    await db.exec("insert into notes (id, title) values (1, 'algebra notes')")
    notes = db.search_index("notes_search", table="notes", fields=["title"])
    await notes.ready()

    async def inside(tx: tinystore.SqlTx) -> None:
        with pytest.raises(tinystore.InvalidError, match="made around the database's transaction"):
            await notes.search("algebra")
        with pytest.raises(tinystore.InvalidError, match="made around the database's transaction"):
            await store.search("algebra", among=[search.Among(notes)])

    await db.tx(inside)
    found = await store.search("algebra", among=[search.Among(notes)])
    assert [hit.id for hit in found.groups[0].hits] == ["1"]


def test_the_types_of_a_search_among_indexes_are_exported() -> None:
    for name in ("Among", "ManyGroup", "ManyResult", "Merged"):
        assert getattr(tinystore, name) is getattr(search, name)
        assert name in tinystore.__all__


async def test_a_search_among_indexes_refuses_a_snippets_around_that_is_no_int(store: tinystore.Store) -> None:
    pages = store.index("around_pages", Page, fields={"plain": 1})
    for around in ("12", 1.5, True):
        snippet = {"field": "plain", "around": around}
        with pytest.raises(tinystore.InvalidError, match="around"):
            await store.search("algebra", among=[search.Among(pages, snippet=snippet)])


def test_a_merged_hit_the_groups_do_not_hold_is_the_servers_fault() -> None:
    hit = tinystore.Hit("c-1", None, 1.0)
    gone = search.ManyGroup("pages", [], error=tinystore.InvalidError("index pages: dropped"))
    groups = [search.ManyGroup("courses", [hit]), gone]
    merged = search._merged_of(groups, [{"group": 0, "hit": 0}])  # pyright: ignore[reportPrivateUsage]
    assert merged == [search.Merged("courses", 0, hit)]
    for named in ({"group": 0, "hit": 1}, {"group": 1, "hit": 0}, {"group": 2, "hit": 0}):
        with pytest.raises(tinystore.ProtocolError):
            search._merged_of(groups, [named])  # pyright: ignore[reportPrivateUsage]
