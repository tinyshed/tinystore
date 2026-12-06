//! A count from its rows: that it finds what a list finds, whatever the rows
//! are, and what it reads of them.

use std::time::{Duration, SystemTime};

use serde_json::json;

use super::super::block;
use super::super::events::Events;
use super::super::fixture::{DAY, Fixture, SECOND, blocks, fixture, released, write_as};
use super::super::maintain::maintain;
use super::super::read::List;
use crate::ErrorKind;
use crate::records::{NewEvent, Not};
use crate::sqlite::sql_error;

const HOUR: Duration = Duration::from_secs(60 * 60);
/// The events of a block of small events: a block's most.
const BLOCK: u64 = 1024;

/// `events` of `stream` a second apart, the last three hours ago, each with
/// a `user` of three; and the time of the first.
fn append(fixture: &Fixture, stream: &Events, events: u64) -> SystemTime {
    let base = fixture.now() - 3 * HOUR - SECOND * events as u32;
    let event = |n: u64| NewEvent::new("line").at(base + SECOND * n as u32).fields(&json!({ "user": n % 3 }));
    stream.append_all((0..events).map(event)).unwrap();
    base
}

/// A stream of `packed` blocks of [`BLOCK`] events each, and the time of
/// its first event.
fn packed(fixture: &Fixture, packed: u64) -> (Events, SystemTime) {
    let api = fixture.events("api");
    let base = append(fixture, &api, packed * BLOCK);
    fixture.pass(HOUR);
    maintain(&fixture.store).unwrap();
    assert_eq!((fixture.rows("blocks"), fixture.rows("heads")), (packed as i64, 0));
    (api, base)
}

/// Every pair of `edges` as a range, both ends in it.
fn ranges(edges: &[SystemTime]) -> impl Iterator<Item = (SystemTime, SystemTime)> + '_ {
    edges.iter().enumerate().flat_map(|(at, from)| edges[at..].iter().map(move |to| (*from, *to)))
}

/// That a count of `list` over each range finds the events a list of it
/// gives, and what the counts read together: rows from their counts, rows
/// read.
fn counts_as_listed(list: &List, edges: &[SystemTime]) -> (usize, usize) {
    let (mut kept, mut read) = (0, 0);
    for (from, to) in ranges(edges) {
        let ranged = list.clone().from(from).to(to);
        let listed = ranged.clone().all().map(Result::unwrap).count() as u64;
        let (counted, cost) = ranged.count_by_rows().unwrap();
        assert_eq!((counted, ranged.count().unwrap()), (listed, listed), "from {from:?} to {to:?}");
        kept += cost.kept;
        read += cost.read;
    }
    (kept, read)
}

/// Times around each of a stream's block edges, a second either side, and
/// one before its first event and after its last.
fn edges_of(base: SystemTime, packed: u64) -> Vec<SystemTime> {
    let around = |block: u64| [-1_i64, 0, 1].map(move |shift| (block * BLOCK) as i64 + shift);
    let mut seconds: Vec<i64> = (0..=packed).flat_map(around).collect();
    seconds.extend([-3600, (packed * BLOCK) as i64 + 3600]);
    seconds.sort_unstable();
    let at = |second: &i64| {
        if *second < 0 { base - SECOND * second.unsigned_abs() as u32 } else { base + SECOND * *second as u32 }
    };
    seconds.iter().map(at).collect()
}

// contract: REC-24
#[test]
fn a_count_of_a_range_reads_no_row_the_range_holds_whole_whatever_the_stream_holds() {
    let mut read_of_a_cut = Vec::new();
    for held in [4, 16] {
        let fixture = fixture();
        let (api, base) = packed(&fixture, held);
        let (found, cost) = api.list().count_by_rows().unwrap();
        assert_eq!(found, held * BLOCK);
        assert_eq!((cost.kept, cost.read, cost.bytes), (held as usize, 0, 0), "every row whole in its range");

        // from the middle of the second block to where the fourth begins
        let cut = api.list().from(base + SECOND * 1500).to(base + SECOND * 3072);
        let (found, cost) = cut.count_by_rows().unwrap();
        assert_eq!(found, 3072 - 1500, "a range ends before its `to`");
        assert_eq!((cost.kept, cost.read), (1, 1), "the row the range cuts is read, its times alone");
        read_of_a_cut.push(cost.bytes);
    }
    assert_eq!(read_of_a_cut[0], read_of_a_cut[1], "what a count reads is its range's, not its stream's");
}

// contract: REC-06
#[test]
fn a_count_from_rows_finds_what_a_list_finds_packed_waiting_and_late() {
    let fixture = fixture();
    let (api, base) = packed(&fixture, 3);
    // head rows: two appends that wait, and one behind the stream's newest
    api.append_all((0..5).map(|n| NewEvent::new("waits").at(base + SECOND * (3 * BLOCK as u32 + 10 + n)))).unwrap();
    api.append("now", &()).unwrap();
    api.append_all([NewEvent::new("late").at(base + SECOND * 100)]).unwrap();
    assert_eq!(fixture.rows("heads"), 3);

    let mut edges = edges_of(base, 3);
    edges.extend([base + SECOND * 100, base + SECOND * (3 * BLOCK as u32 + 12), fixture.now()]);
    edges.sort_unstable();
    let (kept, read) = counts_as_listed(&api.list(), &edges);
    assert!(kept > 0 && read > 0, "rows whole in a range and rows a range cuts: {kept}, {read}");
    assert_eq!(api.list().count().unwrap(), 3 * BLOCK + 7);

    let all = fixture.store.all_events().unwrap();
    fixture.events("web").append("seen", &()).unwrap();
    assert_eq!(all.list().count().unwrap(), 3 * BLOCK + 8, "every stream's");
    assert_eq!(all.list().streams(["web", "nowhere"]).count().unwrap(), 1, "the streams named alone");
}

// contract: REC-06, REC-20
#[test]
fn a_count_reads_the_rows_of_a_segment_a_delete_left_holes_in() {
    let fixture = fixture();
    let (api, base) = packed(&fixture, 3);
    let gone = api.list().filter("user", &1).delete().unwrap();
    assert_eq!(gone, BLOCK, "a third of them");
    let (found, cost) = api.list().count_by_rows().unwrap();
    assert_eq!(found, 2 * BLOCK);
    assert_eq!(cost.kept, 0, "a block's own count goes on counting its holes, so none answers");
    counts_as_listed(&api.list(), &edges_of(base, 3));
}

// contract: REC-06
#[test]
fn a_count_reads_the_row_its_streams_keep_cuts() {
    let fixture = fixture();
    let short = fixture.store.events("short").keep(DAY).open().unwrap();
    let long = fixture.events("long");
    let base = fixture.now() - 4 * HOUR;
    for stream in [&short, &long] {
        stream.append_all((0..2 * BLOCK).map(|n| NewEvent::new("line").at(base + SECOND * n as u32))).unwrap();
    }
    fixture.pass(HOUR);
    maintain(&fixture.store).unwrap();
    // a day and 1500 seconds after its first event, short keeps what came from 1500 seconds in
    fixture.pass(DAY + SECOND * 1500 - 5 * HOUR);
    let kept_of_short = 2 * BLOCK - 1500;
    let (found, cost) = short.list().count_by_rows().unwrap();
    assert_eq!((found, cost.read), (kept_of_short, 1), "the block its keep cuts is read");
    assert_eq!(long.list().count().unwrap(), 2 * BLOCK);
    let all = fixture.store.all_events().unwrap();
    assert_eq!(all.list().count().unwrap(), kept_of_short + 2 * BLOCK, "each stream by its own keep");
    let edges = [base, base + SECOND * 1499, base + SECOND * 1500, base + SECOND * 1501, fixture.now()];
    counts_as_listed(&all.list(), &edges);
    counts_as_listed(&short.list(), &edges);
}

// contract: REC-06, NOT-12
#[test]
fn a_count_from_rows_finds_what_a_list_finds_in_blocks_of_every_version() {
    let released = released();
    assert!(blocks(&released).iter().all(|(_, _, body, _)| body[0] == block::VERSION_2));
    let all = released.store.all_events().unwrap();
    let start = released.now() - 6 * HOUR;
    let edges: Vec<SystemTime> = (0..=24).map(|quarter| start + Duration::from_secs(900) * quarter).collect();
    let (kept, _) = counts_as_listed(&all.list(), &edges);
    assert!(kept > 0, "what v0.1.0 packed answers from its rows too");
    counts_as_listed(&released.events("api").list(), &edges);

    let fixture = fixture();
    let (api, base) = packed(&fixture, 2);
    for version in [block::VERSION_3, block::VERSION_4] {
        write_as(&fixture, 1, version);
        assert!(blocks(&fixture).iter().all(|(_, _, body, _)| body[0] == version));
        counts_as_listed(&api.list(), &edges_of(base, 2));
    }
}

// contract: REC-06
#[test]
fn a_count_over_a_row_a_read_met_damaged_fails_as_the_list_does() {
    let fixture = fixture();
    let (api, _) = packed(&fixture, 3);
    let zero = "update blocks set body = zeroblob(length(body))
        where id = (select id from blocks order by first_at limit 1 offset 1)";
    let zeroed = move |tx: &crate::sqlite::Tx<'_>| {
        tx.execute(zero, []).map(drop).map_err(|error| sql_error("zero a block", error))
    };
    fixture.records().file.write(0, zeroed).unwrap();
    let listed = api.list().all().find_map(Result::err).expect("a list over it fails");
    assert_eq!(listed.kind(), ErrorKind::Corrupt, "{listed}");
    let counted = api.list().count().unwrap_err();
    assert_eq!(counted.kind(), ErrorKind::Corrupt, "{counted}");
    assert!(counted.to_string().contains("segment 1 of api"), "named as a drop names it: {counted}");
    assert_eq!(api.list().filter("user", Not(7)).count().unwrap_err().kind(), ErrorKind::Corrupt);
}
