use crate::pipe::Capability;
use crate::pipe::fixture::Client;
#[cfg(feature = "sql")]
use crate::wire::codec::Cell;
use crate::wire::protocol::{
    Empty, Handle, SearchAmong, SearchCut, SearchDeleted, SearchDocument, SearchDropped, SearchField, SearchFound,
    SearchGot, SearchKey, SearchListed, SearchManyFound, SearchManyQuery, SearchName, SearchOpen, SearchQuery,
    SearchSet, SearchSetMany, SearchStatus, method,
};
#[cfg(feature = "sql")]
use crate::wire::protocol::{SearchStatement, SearchTotal, SqlDone, SqlMigration, SqlOpen, SqlStatement};
use crate::{Options, Store};

fn open(client: &mut Client, name: &str) -> u64 {
    let asked = SearchOpen {
        name: name.to_owned(),
        fields: vec![SearchField { path: "title".to_owned(), weight: 2.0 }],
        filters: vec!["category".to_owned(), "price".to_owned()],
        dimensions: Some(3),
        ..SearchOpen::default()
    };
    client.call::<Handle>(method::SEARCH_OPEN, &asked).unwrap().handle
}

fn bytes(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn set(client: &mut Client, handle: u64, (id, value): (&str, &str), vector: &[f32]) {
    let asked = SearchSet {
        handle,
        id: id.to_owned(),
        value: value.to_owned(),
        vector: Some(bytes(vector)),
        ..SearchSet::default()
    };
    client.call::<Empty>(method::SEARCH_SET, &asked).unwrap();
}

fn query(handle: u64, text: &str) -> SearchQuery {
    SearchQuery { handle, text: text.to_owned(), ..SearchQuery::default() }
}

fn ids(found: &SearchFound) -> Vec<&str> {
    found.hits.iter().map(|hit| hit.id.as_str()).collect()
}

#[test]
fn an_index_sets_reads_searches_and_deletes_documents_over_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client, "products");
    set(&mut client, handle, ("a", r#"{"title":"red shoes","category":"shoes","price":50}"#), &[1.0, 0.0, 0.0]);
    set(&mut client, handle, ("b", r#"{"title":"blue shoes","category":"boots","price":150}"#), &[0.0, 1.0, 0.0]);
    let many = SearchSetMany {
        handle,
        documents: vec![SearchDocument {
            id: "c".to_owned(),
            value: r#"{"title":"red hat"}"#.to_owned(),
            no_vector: true,
            ..SearchDocument::default()
        }],
    };
    client.call::<Empty>(method::SEARCH_SET_MANY, &many).unwrap();
    let found: SearchFound = client.call(method::SEARCH_SEARCH, &query(handle, "red")).unwrap();
    assert_eq!(ids(&found), ["a", "c"], "of equal scores, the document set first");
    assert_eq!(found.hits[0].value, r#"{"category":"shoes","price":50,"title":"red shoes"}"#);
    let by_vector = SearchQuery { vector: Some(bytes(&[0.0, 1.0, 0.0])), limit: Some(1), ..query(handle, "") };
    assert_eq!(ids(&client.call(method::SEARCH_SEARCH, &by_vector).unwrap()), ["b"]);
    let filtered = SearchQuery {
        r#where: Some(r#"[{"or":[{"eq":["category","boots"]},{"range":["price",{"lt":100}]}]}]"#.to_owned()),
        ..query(handle, "shoes")
    };
    assert_eq!(ids(&client.call(method::SEARCH_SEARCH, &filtered).unwrap()), ["a", "b"]);
    let halfway = query(handle, "sho");
    assert!(ids(&client.call(method::SEARCH_SEARCH, &halfway).unwrap()).is_empty());
    let typed = SearchQuery { prefix: true, ..halfway };
    assert_eq!(ids(&client.call(method::SEARCH_SEARCH, &typed).unwrap()), ["a", "b"]);
    // `re` begins `red`, and only a holds a word each begins
    let both = SearchQuery { prefix_every: true, ..query(handle, "sho re") };
    assert_eq!(ids(&client.call(method::SEARCH_SEARCH, &both).unwrap()), ["a", "b", "c"]);
    let last = SearchQuery { prefix: true, ..query(handle, "re sho") };
    assert_eq!(ids(&client.call(method::SEARCH_SEARCH, &last).unwrap()), ["a", "b"]);
    let got: SearchGot = client.call(method::SEARCH_GET, &SearchKey { handle, id: "c".to_owned() }).unwrap();
    assert!(got.found && got.value.as_deref() == Some(r#"{"title":"red hat"}"#));
    let deleted: SearchDeleted = client.call(method::SEARCH_DELETE, &SearchKey { handle, id: "c".to_owned() }).unwrap();
    assert!(deleted.deleted);
    let status: SearchStatus = client.call(method::SEARCH_STATUS, &Handle { handle }).unwrap();
    assert_eq!(status.state, "ready");
}

// contract: SRCH-15
#[test]
fn a_hit_says_each_half_of_its_score_and_a_floor_keeps_a_far_vector_out_of_the_sum() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client, "notes");
    set(&mut client, handle, ("dota", r#"{"title":"dota is dead"}"#), &[1.0, 0.0, 0.0]);
    set(&mut client, handle, ("rain", r#"{"title":"loves the rain"}"#), &[0.0, 1.0, 0.0]);
    let far = SearchQuery { vector: Some(bytes(&[-1.0, -1.0, -1.0])), ..query(handle, "dota") };
    let summed: SearchFound = client.call(method::SEARCH_SEARCH, &far).unwrap();
    let thousandths = |cosine: f64| (cosine * 1000.0).round() as i64;
    let halves: Vec<_> =
        summed.hits.iter().map(|hit| (hit.text_score.is_some(), hit.similarity.map(thousandths))).collect();
    assert_eq!(ids(&summed), ["dota", "rain"]);
    assert_eq!(halves, [(true, Some(-577)), (false, Some(-577))], "rain shares no word, and its vector is far");
    let floored = SearchQuery { min_similarity: Some(0.58), ..far };
    assert_eq!(ids(&client.call(method::SEARCH_SEARCH, &floored).unwrap()), ["dota"]);
    let refused = SearchQuery { rerank: true, ..floored };
    assert_eq!(client.call::<SearchFound>(method::SEARCH_SEARCH, &refused).unwrap_err().code, "invalid");
}

// contract: SRCH-14
#[test]
fn a_hit_s_matches_count_in_the_unit_its_client_slices_strings_in() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client, "notes");
    // an emoji outside the BMP before the match: 4 bytes, 2 units of UTF-16, 1 code point
    set(&mut client, handle, ("a", r#"{"title":"🦀 Ёлка"}"#), &[1.0, 0.0, 0.0]);
    let mut matched = |unit: &str| {
        let asked = SearchQuery { matches: Some(unit.to_owned()), ..query(handle, "елка") };
        let found: SearchFound = client.call(method::SEARCH_SEARCH, &asked).unwrap();
        let only = found.hits[0].matches.clone().unwrap();
        assert_eq!(
            (only.len(), only[0].field.as_str(), only[0].item, only[0].word.as_str()),
            (1, "title", None, "елка")
        );
        (only[0].start, only[0].end)
    };
    assert_eq!([matched("utf8"), matched("utf16"), matched("chars")], [(5, 13), (3, 7), (2, 6)]);
    let plain: SearchFound = client.call(method::SEARCH_SEARCH, &query(handle, "елка")).unwrap();
    assert_eq!(plain.hits[0].matches, None, "none unless the query asks");
    let furlongs = SearchQuery { matches: Some("bytes".to_owned()), ..query(handle, "елка") };
    let refused = client.call::<SearchFound>(method::SEARCH_SEARCH, &furlongs).unwrap_err();
    assert_eq!(refused.code, "invalid");
    assert!(refused.message.contains("utf8, utf16 or chars"), "{}", refused.message);
}

// contract: SRCH-22
#[test]
fn a_hit_s_snippet_is_cut_around_its_first_match_its_marks_counted_as_its_client_slices() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client, "notes");
    set(&mut client, handle, ("a", r#"{"title":"🦀 one two Ёлка three four five"}"#), &[1.0, 0.0, 0.0]);
    let mut cut = |unit: &str, around: Option<u64>| {
        let snippet = Some(SearchCut { field: "title".to_owned(), around, unit: unit.to_owned() });
        let found =
            client.call::<SearchFound>(method::SEARCH_SEARCH, &SearchQuery { snippet, ..query(handle, "елка") });
        let hit = found.unwrap().hits.remove(0);
        assert_eq!(hit.matches, None, "a snippet lists no matches unless the query asks");
        let snippet = hit.snippet.unwrap();
        (snippet.text, snippet.marks.iter().map(|mark| (mark.start, mark.end)).collect::<Vec<_>>())
    };
    let piece = "…two Ёлка three…".to_owned();
    assert_eq!(cut("utf16", Some(6)), (piece.clone(), vec![(5, 9)]));
    assert_eq!(cut("utf8", Some(6)), (piece.clone(), vec![(7, 15)]));
    assert_eq!(cut("chars", Some(6)).1, [(5, 9)]);
    assert_eq!(cut("utf16", None).0, "🦀 one two Ёлка three four five", "80 characters unless asked");
    let unknown = SearchCut { field: "body".to_owned(), around: None, unit: "utf16".to_owned() };
    let asked = SearchQuery { snippet: Some(unknown), ..query(handle, "елка") };
    let refused = client.call::<SearchFound>(method::SEARCH_SEARCH, &asked).unwrap_err();
    assert_eq!(refused.code, "invalid");
    assert!(refused.message.contains("\"body\""), "{}", refused.message);
    let wide = SearchCut { field: "title".to_owned(), around: Some(1001), unit: "utf16".to_owned() };
    let asked = SearchQuery { snippet: Some(wide), ..query(handle, "елка") };
    assert_eq!(client.call::<SearchFound>(method::SEARCH_SEARCH, &asked).unwrap_err().code, "invalid");
    let counted = |unit: &str| Some(SearchCut { field: "title".to_owned(), around: None, unit: unit.to_owned() });
    let both =
        |unit: &str| SearchQuery {
            matches: Some("utf8".to_owned()), snippet: counted(unit), ..query(handle, "елка")
        };
    let refused = client.call::<SearchFound>(method::SEARCH_SEARCH, &both("utf16")).unwrap_err();
    assert_eq!(refused.code, "invalid");
    assert!(refused.message.contains("\"utf8\"") && refused.message.contains("\"utf16\""), "{}", refused.message);
    assert!(client.call::<SearchFound>(method::SEARCH_SEARCH, &both("utf8")).is_ok(), "one unit for both");
}

#[test]
fn an_index_opened_with_layouts_reads_a_word_typed_with_the_other_on_over_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let layouts = vec!["ru".to_owned(), "en".to_owned()];
    let asked = SearchOpen { name: "courses".to_owned(), layouts, ..SearchOpen::default() };
    let handle = client.call::<Handle>(method::SEARCH_OPEN, &asked).unwrap().handle;
    let course = r#""Криптография""#.to_owned();
    let asked_set = SearchSet { handle, id: "1".to_owned(), value: course, ..SearchSet::default() };
    client.call::<Empty>(method::SEARCH_SET, &asked_set).unwrap();
    let typed = SearchQuery { prefix: true, ..query(handle, "rhbgnj") };
    let found: SearchFound = client.call(method::SEARCH_SEARCH, &typed).unwrap();
    assert_eq!((ids(&found), found.corrected.as_deref()), (vec!["1"], Some("крипто")));
    let unknown = SearchOpen { layouts: vec!["ru".to_owned(), "de".to_owned()], ..asked };
    assert_eq!(client.call::<Handle>(method::SEARCH_OPEN, &unknown).unwrap_err().code, "invalid");
}

// contract: SRCH-23
#[test]
fn an_index_opened_with_synonyms_finds_a_short_form_by_its_phrase_over_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let synonyms = [("кмзи".to_owned(), "криптографические методы защиты информации".to_owned())].into();
    let asked = SearchOpen { name: "courses".to_owned(), synonyms, ..SearchOpen::default() };
    let handle = client.call::<Handle>(method::SEARCH_OPEN, &asked).unwrap().handle;
    let course = r#""Криптографические методы защиты информации""#.to_owned();
    let asked_set = SearchSet { handle, id: "1".to_owned(), value: course, ..SearchSet::default() };
    client.call::<Empty>(method::SEARCH_SET, &asked_set).unwrap();
    let found: SearchFound = client.call(method::SEARCH_SEARCH, &query(handle, "КМЗИ")).unwrap();
    assert_eq!(ids(&found), ["1"]);
    let two_words = [("machine learning".to_owned(), "ml".to_owned())].into();
    let refused = SearchOpen { name: "other".to_owned(), synonyms: two_words, ..SearchOpen::default() };
    assert_eq!(client.call::<Handle>(method::SEARCH_OPEN, &refused).unwrap_err().code, "invalid");
}

// contract: SRCH-30
#[test]
fn a_documents_aliases_find_it_alone_and_mark_its_field_over_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let fields = vec![SearchField { path: "name".to_owned(), weight: 1.0 }];
    let asked = SearchOpen { name: "courses".to_owned(), fields, ..SearchOpen::default() };
    let handle = client.call::<Handle>(method::SEARCH_OPEN, &asked).unwrap().handle;
    let aliases = [("тп".to_owned(), "name".to_owned())].into();
    let value = r#"{"name":"Теория принятия решений"}"#.to_owned();
    let asked_set = SearchSet { handle, id: "1".to_owned(), value, aliases, ..SearchSet::default() };
    client.call::<Empty>(method::SEARCH_SET, &asked_set).unwrap();
    let document = |id: &str, name: &str, alias: &str| SearchDocument {
        id: id.to_owned(),
        value: format!(r#"{{"name":"{name}"}}"#),
        aliases: [(alias.to_owned(), "name".to_owned())].into(),
        ..SearchDocument::default()
    };
    let documents =
        vec![document("2", "Технологии программирования", "тп"), document("3", "Теория вероятностей", "тв")];
    client.call::<Empty>(method::SEARCH_SET_MANY, &SearchSetMany { handle, documents }).unwrap();
    let marked = SearchQuery { matches: Some("utf16".to_owned()), ..query(handle, "ТП") };
    let found: SearchFound = client.call(method::SEARCH_SEARCH, &marked).unwrap();
    let mut found_ids = ids(&found);
    found_ids.sort_unstable();
    assert_eq!(found_ids, ["1", "2"]);
    let first = &found.hits.iter().find(|hit| hit.id == "1").unwrap().matches.as_ref().unwrap()[0];
    assert_eq!((first.field.as_str(), first.start, first.end), ("name", 0, 23), "the name whole, in UTF-16 units");
    let unread = [("тп".to_owned(), "title".to_owned())].into();
    let refused =
        SearchSet { handle, id: "4".to_owned(), value: "{}".to_owned(), aliases: unread, ..SearchSet::default() };
    assert_eq!(client.call::<Empty>(method::SEARCH_SET, &refused).unwrap_err().code, "invalid");
}

#[test]
fn a_refusal_over_the_wire_names_what_failed() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client, "products");
    let unsaid = SearchSet { handle, id: "a".to_owned(), value: "{}".to_owned(), ..SearchSet::default() };
    let refused = client.call::<Empty>(method::SEARCH_SET, &unsaid).unwrap_err();
    assert_eq!(refused.code, "invalid");
    assert!(refused.message.contains("keeps vectors"), "{}", refused.message);
    let ragged = SearchSet { vector: Some(vec![0; 5]), ..unsaid };
    assert_eq!(client.call::<Empty>(method::SEARCH_SET, &ragged).unwrap_err().code, "invalid");
    let where_bad = SearchQuery { r#where: Some(r#"{"near":["price",1]}"#.to_owned()), ..query(handle, "x") };
    assert_eq!(client.call::<SearchFound>(method::SEARCH_SEARCH, &where_bad).unwrap_err().code, "invalid");
    assert_eq!(client.call::<SearchStatus>(method::SEARCH_STATUS, &Handle { handle: 99 }).unwrap_err().code, "invalid");
}

#[test]
fn a_read_connection_opens_an_index_only_as_it_is_and_writes_none() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let mut writer = Client::admitted(&store, Capability::Data);
    let handle = open(&mut writer, "products");
    set(&mut writer, handle, ("a", r#"{"title":"red shoes"}"#), &[1.0, 0.0, 0.0]);
    let mut reader = Client::admitted(&store, Capability::Read);
    let asked = SearchOpen { name: "products".to_owned(), ..SearchOpen::default() };
    let read = reader.call::<Handle>(method::SEARCH_OPEN, &asked).unwrap().handle;
    let found: SearchFound = reader.call(method::SEARCH_SEARCH, &query(read, "red")).unwrap();
    assert_eq!(ids(&found), ["a"], "its settings as they are, not the empty ones asked");
    let missing = SearchOpen { name: "nothing".to_owned(), ..SearchOpen::default() };
    assert_eq!(reader.call::<Handle>(method::SEARCH_OPEN, &missing).unwrap_err().code, "invalid");
    let write =
        SearchSet { handle: read, id: "b".to_owned(), value: "{}".to_owned(), no_vector: true, ..SearchSet::default() };
    assert_eq!(reader.call::<Empty>(method::SEARCH_SET, &write).unwrap_err().code, "permission");
}

#[test]
fn an_index_is_listed_and_dropped_over_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let handle = open(&mut client, "products");
    set(&mut client, handle, ("a", r#"{"title":"red shoes"}"#), &[1.0, 0.0, 0.0]);
    let listed: SearchListed = client.call(method::SEARCH_LIST, &Empty {}).unwrap();
    assert_eq!(listed.indexes.len(), 1);
    assert_eq!((listed.indexes[0].name.as_str(), listed.indexes[0].documents), ("products", 1));
    assert!(listed.indexes[0].opened.is_some());
    let dropped: SearchDropped =
        client.call(method::SEARCH_DROP_INDEX, &SearchName { name: "products".to_owned(), database: None }).unwrap();
    assert!(dropped.dropped);
    assert_eq!(client.call::<SearchFound>(method::SEARCH_SEARCH, &query(handle, "red")).unwrap_err().code, "invalid");
}

#[cfg(feature = "sql")]
#[test]
fn a_table_s_index_opens_in_its_database_and_its_hits_carry_their_rows() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    let mut client = Client::admitted(&store, Capability::Data);
    let articles =
        "create table articles (id integer primary key, title text not null, done integer not null default 0)";
    let migrations = Some(vec![SqlMigration { name: "0001_articles.sql".to_owned(), sql: articles.to_owned() }]);
    let open = SqlOpen { name: "app".to_owned(), migrations, durability: None, backup: None };
    let database = client.call::<Handle>(method::SQL_OPEN, &open).unwrap().handle;
    let asked = SearchOpen {
        name: "articles_search".to_owned(),
        fields: vec![SearchField { path: "title".to_owned(), weight: 1.0 }],
        filters: vec!["done".to_owned()],
        database: Some(database),
        table: Some("articles".to_owned()),
        ..SearchOpen::default()
    };
    let handle = client.call::<Handle>(method::SEARCH_OPEN, &asked).unwrap().handle;
    let insert = SqlStatement {
        handle: database,
        text: "insert into articles (id, title, done) values (7, 'rye bread', 1)".to_owned(),
        values: Vec::new(),
        now: None,
        history: None,
    };
    client.call::<SqlDone>(method::SQL_EXEC, &insert).unwrap();
    let filtered = SearchQuery { r#where: Some(r#"[{"eq":["done",true]}]"#.to_owned()), ..query(handle, "bread") };
    let found: SearchFound = client.call(method::SEARCH_SEARCH, &filtered).unwrap();
    assert_eq!(ids(&found), ["7"]);
    assert_eq!(found.columns.as_deref(), Some(&["id".to_owned(), "title".to_owned(), "done".to_owned()][..]));
    let row = [Cell::Int(7), Cell::Str("rye bread".to_owned()), Cell::Int(1)];
    assert_eq!(found.hits[0].row.as_deref(), Some(&row[..]));
    let picked = SearchStatement { text: "select ? union select ?".to_owned(), values: vec![Cell::Int(7), Cell::Nil] };
    let kept = SearchQuery {
        r#where: Some(r#"[{"in":["id",{"statement":0}]}]"#.to_owned()),
        statements: vec![picked],
        ..query(handle, "bread")
    };
    assert_eq!(ids(&client.call::<SearchFound>(method::SEARCH_SEARCH, &kept).unwrap()), ["7"]);
    let counted: SearchFound =
        client.call(method::SEARCH_SEARCH, &SearchQuery { total: true, ..kept.clone() }).unwrap();
    assert_eq!(counted.total, Some(SearchTotal { count: 1, at_least: false }));
    assert_eq!(client.call::<SearchFound>(method::SEARCH_SEARCH, &kept).unwrap().total, None, "unless asked");
    let unknown = SearchQuery { statements: Vec::new(), ..kept };
    let refused = client.call::<SearchFound>(method::SEARCH_SEARCH, &unknown).unwrap_err();
    assert!(refused.message.contains("statement 0, of 0"), "{}", refused.message);
    let matched: SearchFound =
        client.call(method::SEARCH_SEARCH, &SearchQuery { matches: Some("chars".to_owned()), ..filtered }).unwrap();
    let only = &matched.hits[0].matches.as_ref().unwrap()[0];
    assert_eq!((only.field.as_str(), only.start, only.end), ("title", 4, 9), "a column of the row");
    let set = SearchSet { handle, id: "8".to_owned(), value: "{}".to_owned(), no_vector: true, ..SearchSet::default() };
    let refused = client.call::<Empty>(method::SEARCH_SET, &set).unwrap_err();
    assert!(refused.message.contains("written to the table"), "{}", refused.message);
    let named = SearchName { name: "articles_search".to_owned(), database: Some(database) };
    assert!(client.call::<SearchDropped>(method::SEARCH_DROP_INDEX, &named).unwrap().dropped);
}

fn among(handle: u64, boost: Option<f64>, query: SearchQuery) -> SearchAmong {
    SearchAmong { query: SearchQuery { handle, ..query }, boost }
}

// contract: SRCH-26
#[test]
fn a_search_among_several_indexes_answers_each_group_and_best_by_its_groups_places() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let courses = open(&mut client, "courses");
    let pages = open(&mut client, "pages");
    set(&mut client, courses, ("c-1", r#"{"title":"algebra"}"#), &[1.0, 0.0, 0.0]);
    set(&mut client, courses, ("c-2", r#"{"title":"algebra of logic"}"#), &[1.0, 0.0, 0.0]);
    set(&mut client, pages, ("p-1", r#"{"title":"algebra notes","category":"mine"}"#), &[0.0, 1.0, 0.0]);
    set(&mut client, pages, ("p-2", r#"{"title":"algebra again","category":"theirs"}"#), &[0.0, 1.0, 0.0]);
    let mine = SearchQuery {
        r#where: Some(r#"[{"eq":["category","mine"]}]"#.to_owned()),
        snippet: Some(SearchCut { field: "title".to_owned(), around: Some(60), unit: "utf16".to_owned() }),
        ..SearchQuery::default()
    };
    let asked = SearchManyQuery {
        text: "algebra".to_owned(),
        among: vec![
            among(courses, Some(2.0), SearchQuery { limit: Some(1), ..SearchQuery::default() }),
            among(pages, None, mine),
        ],
    };
    let found: SearchManyFound = client.call(method::SEARCH_SEARCH_MANY, &asked).unwrap();
    let groups: Vec<(&str, usize, bool)> =
        found.groups.iter().map(|group| (group.index.as_str(), group.hits.len(), group.more)).collect();
    assert_eq!(groups, [("courses", 1, true), ("pages", 1, false)]);
    assert_eq!(found.groups[0].hits[0].id, "c-1");
    assert_eq!(found.groups[1].hits[0].value, r#"{"category":"mine","title":"algebra notes"}"#);
    assert!(found.groups[1].hits[0].snippet.is_some(), "each group with its own options");
    let merged: Vec<(u64, u64)> = found.merged.iter().map(|merged| (merged.group, merged.hit)).collect();
    assert_eq!(merged, [(0, 0), (1, 0)], "a group and a place in its hits, not a copy of the hit");
}

// contract: SRCH-29
#[test]
fn a_group_of_a_search_among_several_pages_by_its_offset() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let courses = open(&mut client, "courses");
    set(&mut client, courses, ("c-1", r#"{"title":"algebra"}"#), &[1.0, 0.0, 0.0]);
    set(&mut client, courses, ("c-2", r#"{"title":"algebra of logic"}"#), &[1.0, 0.0, 0.0]);
    let page = |offset: u64| SearchManyQuery {
        text: "algebra".to_owned(),
        among: vec![among(courses, None, SearchQuery { offset, limit: Some(1), ..SearchQuery::default() })],
    };
    let first: SearchManyFound = client.call(method::SEARCH_SEARCH_MANY, &page(0)).unwrap();
    let second: SearchManyFound = client.call(method::SEARCH_SEARCH_MANY, &page(1)).unwrap();
    assert_eq!((first.groups[0].hits[0].id.as_str(), first.groups[0].more), ("c-1", true));
    assert_eq!((second.groups[0].hits[0].id.as_str(), second.groups[0].more), ("c-2", false));
    let far = client.call::<SearchManyFound>(method::SEARCH_SEARCH_MANY, &page(1000)).unwrap_err();
    assert_eq!(far.code, "limit", "offset and limit together 1000 at most: {}", far.message);
}

// contract: SRCH-25
#[test]
fn a_search_among_several_indexes_says_the_one_that_failed_and_refuses_what_only_one_takes() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path());
    let courses = open(&mut client, "courses");
    set(&mut client, courses, ("c-1", r#"{"title":"algebra"}"#), &[1.0, 0.0, 0.0]);
    let unfiltered = SearchQuery { r#where: Some(r#"[{"eq":["nowhere",1]}]"#.to_owned()), ..SearchQuery::default() };
    let failing = SearchManyQuery {
        text: "algebra".to_owned(),
        among: vec![among(courses, None, unfiltered.clone()), among(courses, None, SearchQuery::default())],
    };
    let found: SearchManyFound = client.call(method::SEARCH_SEARCH_MANY, &failing).unwrap();
    let failure = found.groups[0].failure.as_ref().expect("the failed group says why");
    assert_eq!(failure.code, "invalid");
    assert!(failure.message.contains("index courses"), "{}", failure.message);
    assert!(found.groups[0].hits.is_empty() && found.groups[1].failure.is_none());
    let mut refused = |among: Vec<SearchAmong>| {
        let asked = SearchManyQuery { text: "algebra".to_owned(), among };
        let refused = client.call::<SearchManyFound>(method::SEARCH_SEARCH_MANY, &asked).unwrap_err();
        assert_eq!(refused.code, "invalid", "{}", refused.message);
        refused.message
    };
    assert!(refused(Vec::new()).contains("no index"));
    let every = (0..33).map(|_| among(courses, None, SearchQuery::default())).collect();
    assert!(refused(every).contains("33 indexes"));
    let own_text = SearchQuery { text: "logic".to_owned(), ..SearchQuery::default() };
    assert!(refused(vec![among(courses, None, own_text)]).contains("one text"));
    let counted = SearchQuery { total: true, ..SearchQuery::default() };
    assert!(refused(vec![among(courses, None, counted)]).contains("a total"));
    let by_vector = SearchQuery { vector: Some(bytes(&[1.0, 0.0, 0.0])), ..SearchQuery::default() };
    assert!(refused(vec![among(courses, None, by_vector)]).contains("vector"));
    assert!(refused(vec![among(courses, Some(-1.0), SearchQuery::default())]).contains("boost"));
    assert!(refused(vec![among(99, None, SearchQuery::default())]).contains("no such handle"));
    let cut = SearchCut { field: "title".to_owned(), around: None, unit: "chars".to_owned() };
    let two_units = SearchQuery { matches: Some("utf16".to_owned()), snippet: Some(cut), ..SearchQuery::default() };
    assert!(refused(vec![among(courses, None, two_units)]).contains("one unit"));
    let every_failing = refused(vec![among(courses, None, unfiltered)]);
    assert!(every_failing.contains("index courses"), "every group failed: {every_failing}");
}
