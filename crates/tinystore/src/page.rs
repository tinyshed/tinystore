/// One page of a list, whichever engine keeps what it lists: a bucket's
/// entries, files, jobs, runs, events, a table's rows, metrics' names.
///
/// ```
/// fn shown<T: std::fmt::Debug>(page: &tinystore::Page<T>) -> String {
///     let more = if page.next.is_some() { ", and more" } else { "" };
///     format!("{:?}{more}", page.items)
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Where the next page starts, the list's `after`; none on the last page.
    pub next: Option<String>,
}

#[cfg(all(
    test,
    feature = "kv",
    feature = "blobs",
    feature = "jobs",
    feature = "records",
    feature = "metrics",
    feature = "sql"
))]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::Page;
    use crate::jobs::{Filter, RunFilter};
    use crate::metrics::Series;
    use crate::sql::Direction;
    use crate::{Options, Result, Store};

    /// What a program writes once for the page of any list.
    fn shown<T>(page: Result<Page<T>>) -> (usize, bool) {
        let page = page.unwrap();
        (page.items.len(), page.next.is_some())
    }

    #[test]
    fn one_function_takes_the_page_of_every_list() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
        let notes = [("0001_notes.sql", "create table notes (id integer primary key) strict")];
        let db = store.database("app").migrations(notes).open().unwrap();
        let bucket = store.bucket::<u32>("paged").open().unwrap();
        let files = store.files("paged").open().unwrap();
        let queue = store.queue::<u32>("paged").keep_runs(Duration::from_secs(3600)).open().unwrap();
        let events = store.events("paged").open().unwrap();
        let stats = store.metrics().unwrap();
        for n in 0..2_u32 {
            bucket.set(n, &n).unwrap();
            files.put(&format!("{n}.txt"), "text").unwrap();
            queue.add(&n).unwrap();
            db.exec(crate::sql!("insert into notes (id) values (?)", n)).unwrap();
            let at = SystemTime::now();
            let series = Series::gauge(format!("cpu_{n}")).label("host", "a").label("zone", "b").sample(at, 1.0);
            stats.ingest(&[series]).unwrap();
        }
        let ids = db.table::<u32>("notes").select::<u32>("id").order_by("id", Direction::Asc);
        assert_eq!(shown(bucket.list(1, None)), (1, true));
        assert_eq!(shown(files.list().limit(1).page()), (1, true));
        assert_eq!(shown(queue.list(&Filter::default().limit(1))), (1, true));
        assert_eq!(shown(ids.list(1, None)), (1, true));
        assert_eq!(shown(stats.names().limit(1).page()), (1, true));
        assert_eq!(shown(stats.label_names("cpu_0").limit(1).page()), (1, true));
        assert_eq!(shown(stats.label_values("cpu_0", "host").page()), (1, false));
        assert_eq!(shown(queue.runs(&RunFilter::default())), (0, false));
        assert_eq!(shown(events.list().page()), (0, false));
    }
}
