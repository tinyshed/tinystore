//! Whether both programs read one kv.db. `write` puts values of every kind into
//! it under the program's own name and changes what the other one left; `dump`
//! prints all of it, so that the two prints can be compared. The Blood has the
//! same two, in `swap_kv.blood`: keep them in step.

use std::fmt::Debug;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tinystore::kv::{Bucket, Bytes, Counters, Once, Quota, RateLimit, Value};
use tinystore::{Result, Store};

const HOUR: Duration = Duration::from_secs(3600);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Note {
    user: i64,
    title: String,
    score: f64,
    tags: Vec<String>,
    reply: Option<String>,
}

pub fn write(store: &Store, who: &str) -> Result<()> {
    write_numbers(store, who)?;
    write_texts(store, who)?;
    write_expiring(store, who)?;
    clear_a_big_branch(store, who)?;
    counters(store)?.add("shared", 5)?;
    counters(store)?.under(who).add("own", -3)?;
    quota(store)?.allow_n("ann", 3)?;
    rate(store)?.allow_n("ann", 2)?;
    once(store)?.run("shared", || Ok::<_, tinystore::Error>(format!("done by {who}")))?;
    once(store)?.run(who, || Ok::<_, tinystore::Error>(String::from("mine")))?;
    Ok(())
}

fn write_numbers(store: &Store, who: &str) -> Result<()> {
    let ints = store.bucket::<i64>("ints").open()?.under(who);
    for (key, value) in [("least", i64::MIN), ("most", i64::MAX), ("minus", -1), ("zero", 0)] {
        ints.set(key, &value)?;
    }
    store.bucket::<bool>("bools").open()?.set(who, &true)?;
    store.bucket::<u64>("wholes").open()?.set(who, &u64::MAX)?;
    let floats = store.bucket::<f64>("floats").open()?.under(who);
    for (key, value) in [("minus-zero", -0.0), ("nan", f64::NAN), ("tenth", 0.1), ("huge", 1e300)] {
        floats.set(key, &value)?;
    }
    store.bucket::<f32>("halves").open()?.set(who, &0.1)
}

fn write_texts(store: &Store, who: &str) -> Result<()> {
    let texts = store.bucket::<String>("texts").open()?;
    texts.set(who, &format!("héllo ☃ from {who}"))?;
    texts.set("shared", &format!("last written by {who}"))?;
    texts.set("a/b \"quoted\" ключ", &String::new())?;
    texts.under(who).under("deep").set("key", &String::from("two owners down"))?;
    texts.set("gone", &String::from("soon"))?;
    texts.delete("gone")?;

    let bytes = store.bucket::<Bytes>("bytes").open()?;
    for size in [0, 1, 510, 511, 512, 513, 70_000] {
        bytes.under(who).set(format!("{size}"), &Bytes(vec![7; size]))?;
    }
    // big, small, big again over whatever the other program left
    for size in [70_000, 3, 9_000] {
        bytes.set("flip", &Bytes(vec![9; size]))?;
    }

    let note = Note {
        user: 42,
        title: String::from("tab\t quote\" slash\\ ☃"),
        score: 0.1,
        tags: vec![String::from("a"), String::from("b")],
        reply: None,
    };
    let notes = store.bucket::<Note>("notes").open()?;
    notes.under(who).set("tenth", &note)?;
    for (key, score) in [("whole", 1.0), ("huge", 1e300), ("tiny", 5e-324), ("third", 1.0 / 3.0)] {
        notes.under(who).set(key, &Note { score, reply: Some(String::from("yes")), ..note.clone() })?;
    }
    Ok(())
}

fn write_expiring(store: &Store, who: &str) -> Result<()> {
    store.bucket::<i64>("ttl").ttl(HOUR).open()?.set(who, &1)?;
    store.bucket::<i64>("idle").idle(HOUR).open()?.set(who, &1)?;
    let short = store.bucket::<i64>("short").ttl(Duration::from_millis(1)).open()?;
    short.set(who, &1)?;
    std::thread::sleep(Duration::from_millis(5));
    Ok(())
}

/// More keys than a clear deletes itself, so that it leaves a mark.
fn clear_a_big_branch(store: &Store, who: &str) -> Result<()> {
    let many = store.bucket::<i64>("many").open()?.under(who);
    for number in 0..10_050 {
        many.set(format!("{number}"), &number)?;
    }
    many.clear()?;
    many.set("7", &77)
}

pub fn dump(store: &Store) -> Result<()> {
    for owner in ["", "rust", "blood"] {
        dump_bucket(&store.bucket::<i64>("ints").open()?, "ints", owner, |value| value.to_string())?;
        dump_bucket(&store.bucket::<bool>("bools").open()?, "bools", owner, |value| value.to_string())?;
        dump_bucket(&store.bucket::<u64>("wholes").open()?, "wholes", owner, |value| value.to_string())?;
        dump_bucket(&store.bucket::<f64>("floats").open()?, "floats", owner, |value| value.to_bits().to_string())?;
        dump_bucket(&store.bucket::<f32>("halves").open()?, "halves", owner, |value| value.to_bits().to_string())?;
        dump_bucket(&store.bucket::<String>("texts").open()?, "texts", owner, String::clone)?;
        dump_bucket(&store.bucket::<Bytes>("bytes").open()?, "bytes", owner, bytes_shown)?;
        dump_bucket(&store.bucket::<Note>("notes").open()?, "notes", owner, note_shown)?;
        dump_bucket(&store.bucket::<i64>("ttl").ttl(HOUR).open()?, "ttl", owner, |value| value.to_string())?;
        dump_bucket(&store.bucket::<i64>("short").open()?, "short", owner, |value| value.to_string())?;
        dump_bucket(&store.bucket::<i64>("many").open()?, "many", owner, |value| value.to_string())?;
        println!("counter own {owner}: {}", counters(store)?.under(owner_or_nobody(owner)).get("own")?);
        println!("once {owner}: {}", once(store)?.get(owner_or_nobody(owner))?.unwrap_or_default());
    }
    let deep = store.bucket::<String>("texts").open()?;
    for owner in ["rust", "blood"] {
        println!("deep {owner}: {}", deep.under(owner).under("deep").get("key")?.unwrap_or_default());
    }
    println!("counter shared: {}", counters(store)?.get("shared")?);
    println!("once shared: {}", once(store)?.get("shared")?.unwrap_or_default());
    let stands = quota(store)?.peek("ann")?;
    println!("quota: {} left", stands.left);
    for window in &stands.windows {
        println!("quota {}: {} of {}, resets {}", window.name, window.used, window.limit, millis(window.resets_at));
    }
    println!("rate: {} left", rate(store)?.peek("ann")?.left);
    Ok(())
}

fn owner_or_nobody(owner: &str) -> &str {
    if owner.is_empty() { "nobody" } else { owner }
}

fn dump_bucket<V: Value + Debug>(bucket: &Bucket<V>, name: &str, owner: &str, show: impl Fn(&V) -> String) -> Result<()> {
    let branch = if owner.is_empty() { bucket.clone() } else { bucket.under(owner) };
    println!("{name} {owner}: {} keys", branch.count()?);
    for entry in branch.all() {
        let entry = entry?;
        println!("{name} {owner} {}: {}, expires {}", entry.key, show(&entry.value), millis(entry.expires_at));
    }
    Ok(())
}

fn bytes_shown(bytes: &Bytes) -> String {
    let sum: u64 = bytes.0.iter().map(|byte| u64::from(*byte)).sum();
    format!("{} bytes adding up to {sum}", bytes.0.len())
}

fn note_shown(note: &Note) -> String {
    let reply = note.reply.as_deref().unwrap_or("-");
    format!("{} {} {} {} {reply}", note.user, note.title, note.score.to_bits(), note.tags.join("+"))
}

fn millis(time: Option<SystemTime>) -> i64 {
    time.map_or(0, |time| time.duration_since(UNIX_EPOCH).expect("after 1970").as_millis() as i64)
}

fn counters(store: &Store) -> Result<Counters> {
    store.counters("hits").open()
}

fn quota(store: &Store) -> Result<Quota> {
    store.quota("ai").window("session", 100, 5 * HOUR).window("weekly", 300, 168 * HOUR).open()
}

fn rate(store: &Store) -> Result<RateLimit> {
    store.rate_limit("api").rate(5, HOUR).open()
}

fn once(store: &Store) -> Result<Once<String>> {
    store.once::<String>("charges").open()
}
