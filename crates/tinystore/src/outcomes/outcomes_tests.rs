//! The decisions both engines share, on a shelf of a map.

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;

use super::*;
use crate::ErrorKind;
use crate::sync::lock;

/// Each key's answer, and what it is made from.
type KeptByKey = HashMap<&'static str, (i32, Option<Input>)>;

/// Answers by key, each with what it is made from; an answer of another input
/// is old, as a file's is.
#[derive(Clone)]
struct Map {
    runs: Arc<Runs<&'static str, &'static str>>,
    kept: Arc<Mutex<KeptByKey>>,
    now: Arc<Mutex<i64>>,
    key: &'static str,
    input: Option<Input>,
}

impl Map {
    fn new() -> Map {
        let (runs, kept, now) = (Runs::new(made_from_it), Arc::default(), Arc::default());
        Map { runs, kept, now, key: "a", input: None }
    }

    fn of(&self, key: &'static str, input: Option<i32>) -> Map {
        Map { key, input: input.map(|input| Input::of(&input).unwrap()), ..self.clone() }
    }

    fn keep(&self, answer: i32) {
        lock(&self.kept).insert(self.key, (answer, self.input));
    }

    fn asking(&self) -> Asking {
        Asking::here(self.input)
    }

    /// The run of the key, which nothing holds and nothing kept.
    fn mine(&self, asking: &Asking) -> MineOf<Map> {
        match settle(self, asking).unwrap().0 {
            Step::Yours(mine) => mine,
            _ => panic!("the key is free"),
        }
    }

    /// A claim that waits, and what its waiter is called with.
    fn waiting(&self, asking: &Asking) -> (Option<Queued<&'static str, &'static str>>, Ended) {
        let (told, ended) = mpsc::channel();
        let step = claim(self, asking, Box::new(move |end| drop(told.send(end)))).unwrap();
        let Step::Wait(queued) = step else { panic!("the key is another's, or its set full") };
        (queued, ended)
    }
}

type Ended = mpsc::Receiver<End<&'static str, &'static str>>;

fn made_from_it(asked: Option<Input>, made_from: Option<Input>) -> bool {
    asked.is_none() || asked == made_from
}

impl Shelf for Map {
    type Path = &'static str;
    type Told = &'static str;
    type Answer = i32;

    fn runs(&self) -> &Arc<Runs<&'static str, &'static str>> {
        &self.runs
    }

    fn key(&self) -> Result<(i64, &'static str)> {
        Ok((1, self.key))
    }

    fn now(&self) -> i64 {
        *lock(&self.now)
    }

    fn look(&self) -> Result<Look<i32>> {
        Ok(match lock(&self.kept).get(self.key) {
            Some((answer, made_from)) if made_from_it(self.input, *made_from) => Look::Good(*answer),
            Some((answer, _)) => Look::Old(*answer),
            None => Look::Nothing,
        })
    }

    fn failure(&self, _: bool) -> Result<Option<Error>> {
        Ok(None)
    }

    fn shown(&self) -> String {
        format!("map {}", self.key)
    }
}

fn bound(concurrency: usize, max_waiting: usize) -> Asking {
    Asking { bound: Some(Bound { concurrency, max_waiting: Some(max_waiting) }), ..Asking::default() }
}

// contract: BLOB-44
#[test]
fn a_set_s_runs_past_its_bound_wait_their_turn_and_past_that_are_refused() {
    let map = Map::new();
    let asking = bound(1, 2);
    let first = map.of("a", None).mine(&asking);
    let (second, second_ended) = map.of("b", None).waiting(&asking);
    let (third, third_ended) = map.of("c", None).waiting(&asking);
    assert_eq!(map.runs.turns(1), 2);

    let refused = claim(&map.of("d", None), &asking, Box::new(|_| {})).err().unwrap();
    assert_eq!((refused.kind(), refused.fact("bound")), (ErrorKind::Limit, Some("2")), "{refused}");
    let (joined, joined_ended) = map.of("b", None).waiting(&asking);
    assert!(joined.is_none(), "a caller of a key that waits its turn adds no run");

    drop(second);
    assert!(matches!(joined_ended.recv().unwrap(), End::Again), "its caller gone, those that joined look again");
    assert_eq!(map.runs.turns(1), 1);
    drop(first);
    assert!(second_ended.try_recv().is_ok_and(|end| matches!(end, End::Again)));
    let End::Yours(turn) = third_ended.recv().unwrap() else { panic!("its turn came") };
    drop(third);
    assert_eq!(map.runs.under_way(), (1, 0), "a turn that came stays its run's");
    drop(turn);
    assert_eq!(map.runs.under_way(), (0, 0));
}

#[test]
fn a_run_past_its_time_gives_its_key_and_its_place_to_the_next() {
    let map = Map::new();
    let asking = Asking { lasts: Some(10), ..bound(1, 9) };
    let hung = map.of("a", None).mine(&asking);
    let (_queued, other) = map.of("b", None).waiting(&asking);
    let (_, joined) = map.of("a", None).waiting(&asking);
    *lock(&map.now) = 9;
    map.runs.end_over(9);
    assert!(other.try_recv().is_err() && joined.try_recv().is_err(), "its time is not over");
    *lock(&map.now) = 10;
    map.runs.end_over(10);
    assert!(matches!(joined.recv().unwrap(), End::Again));
    let End::Yours(other) = other.recv().unwrap() else { panic!("the place is free") };
    assert!(!map.runs.is_held_by(&(1, "a"), hung.number(), 10));
    let (_queued, _) = map.of("a", None).waiting(&asking);
    drop(hung);
    assert_eq!(map.runs.turns(1), 1, "the hung function's end frees no place a second time");
    drop(other);
}

#[test]
fn what_a_run_tells_reaches_those_it_answers_and_the_others_look_again() {
    let map = Map::new();
    let mut mine = map.of("a", Some(1)).mine(&map.of("a", Some(1)).asking());
    let (_, same) = map.of("a", Some(1)).waiting(&map.of("a", Some(1)).asking());
    let (_, any) = map.waiting(&map.asking());
    let (_, other) = map.of("a", Some(2)).waiting(&map.of("a", Some(2)).asking());
    mine.tell("told");
    drop(mine);
    assert!(matches!(same.recv().unwrap(), End::Told(told) if *told == "told"));
    assert!(matches!(any.recv().unwrap(), End::Told(_)));
    assert!(matches!(other.recv().unwrap(), End::Again), "made from another input");
}

#[test]
fn an_old_answer_is_served_at_once_with_one_run_behind_it_while_there_is_room() {
    let map = Map::new();
    map.of("a", Some(1)).keep(7);
    let now = map.of("a", Some(2));
    let (Step::Old(7, Some(behind)), false) = settle(&now, &now.asking()).unwrap() else { panic!("old") };
    let (Step::Old(7, None), false) = settle(&now, &now.asking()).unwrap() else { panic!("one run at a time") };
    now.keep(8);
    drop(behind);
    assert!(matches!(settle(&now, &now.asking()).unwrap(), (Step::Kept(8), false)));

    let _busy = map.of("b", None).mine(&bound(1, 9));
    let later = map.of("a", Some(3));
    let asking = Asking { bound: bound(1, 9).bound, ..later.asking() };
    assert!(matches!(settle(&later, &asking).unwrap(), (Step::Old(8, None), false)), "no room now, and no wait");
}

#[test]
fn a_call_inside_its_key_s_run_is_refused_and_one_on_another_thread_waits() {
    let map = Map::new();
    let mine = map.mine(&map.asking());
    let inside = mine.inside(|| settle(&map, &map.asking()).err().unwrap());
    assert_eq!(inside.kind(), ErrorKind::Invalid, "{inside}");
    thread::scope(|scope| {
        let waiting = scope.spawn(|| matches!(settle(&map, &map.asking()).unwrap(), (Step::Kept(3), true)));
        while map.runs.under_way() != (1, 1) {
            thread::yield_now();
        }
        map.keep(3);
        drop(mine);
        assert!(waiting.join().unwrap());
    });
}
