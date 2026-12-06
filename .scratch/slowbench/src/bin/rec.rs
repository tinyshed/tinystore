//! Times counts of a records stream of the PolyLMS dump.
use std::time::{Duration, Instant};

use tinystore::records::Aggregate;
use tinystore::{Options, Store};

fn time<T: std::fmt::Debug>(label: &str, run: impl Fn() -> tinystore::Result<T>) {
    let _ = run();
    let mut took: Vec<f64> = (0..5)
        .map(|_| {
            let started = Instant::now();
            let _ = run();
            started.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    let shown = match run() {
        Ok(answer) => format!("{answer:?}").chars().take(40).collect::<String>(),
        Err(error) => format!("ERROR {error}"),
    };
    println!("{label:44} {:8.1} ms  {shown}", took[2]);
}

fn main() -> tinystore::Result<()> {
    let dir = std::env::args().nth(1).unwrap();
    let store = Store::open(&dir, Options { background: false, ..Options::default() })?;
    let api = store.events("api").open()?;
    let span = Duration::from_secs(30 * 86_400);
    time("count", || api.list().since(span).count());
    time("count names=[nothing]", || api.list().since(span).names(["no-such-name"]).count());
    time("count min_level error", || api.list().since(span).min_level(tinystore::records::Level::ERROR).count());
    time("count search timeout", || api.list().since(span).search("timeout").count());
    time("aggregate, one row", || api.list().since(span).aggregate(&Aggregate::new()).map(|rows| rows.len()));
    time("aggregate by level", || {
        api.list().since(span).aggregate(&Aggregate::new().by(["level"])).map(|rows| rows.len())
    });
    time("aggregate every 1h", || {
        api.list().since(span).aggregate(&Aggregate::new().every(Duration::from_secs(3600))).map(|rows| rows.len())
    });
    time("aggregate every 1d", || {
        api.list().since(span).aggregate(&Aggregate::new().every(Duration::from_secs(86_400))).map(|rows| rows.len())
    });
    time("aggregate every 1h, activity 365d", || {
        let activity = store.events("activity").open()?;
        activity.list().since(Duration::from_secs(365 * 86_400)).aggregate(&Aggregate::new().every(Duration::from_secs(3600))).map(|rows| rows.len())
    });
    let hour = Duration::from_secs(3600);
    time("api: aggregate by status every 1h", || {
        api.list().since(span).aggregate(&Aggregate::new().by(["status"]).every(hour)).map(|rows| rows.len())
    });
    time("api: aggregate by path", || api.list().since(span).aggregate(&Aggregate::new().by(["path"])).map(|rows| rows.len()));
    time("api: aggregate stats ms by method", || {
        api.list().since(span).aggregate(&Aggregate::new().by(["method"]).stats(["ms"])).map(|rows| rows.len())
    });
    time("api: top path", || api.list().since(span).top("path").map(|top| top.len()));
    time("api: count min_level warn", || api.list().since(span).min_level(tinystore::records::Level::WARN).count());
    let activity = store.events("activity").open()?;
    let year = Duration::from_secs(365 * 86_400);
    time("activity: count", || activity.list().since(year).count());
    time("activity: by name", || activity.list().since(year).aggregate(&Aggregate::new().by(["name"])).map(|rows| rows.len()));
    time("activity: daily distinct userId", || {
        let days = Aggregate::new().calendar(tinystore::Calendar::Day, "Europe/Moscow").distinct(["userId"]);
        activity.list().since(year).aggregate(&days).map(|rows| rows.len())
    });
    time("activity: by courseId", || {
        activity.list().since(year).aggregate(&Aggregate::new().by(["courseId"])).map(|rows| rows.len())
    });
    time("activity: top name", || activity.list().since(year).top("name").map(|top| top.len()));
    Ok(())
}
