//! Sets of files whose bytes lie in a bucket: the calls as on this disk, the
//! object there before its row, the objects no row names gone, through
//! crashes and a bucket that fails.

use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::time::Duration;

use super::fake::{FakeS3, Fault, follow};
use super::*;
use crate::ErrorKind;
use crate::blobs::fixture::{Fixture, HOUR, bytes, fixture};
use crate::blobs::{Files, WhenFull, maintain};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn spaces(f: &Fixture, bucket: &FakeS3) -> Files {
    f.store.files("spaces").s3(bucket.options()).open().unwrap()
}

fn read(files: &Files, path: &str) -> Vec<u8> {
    files.get(path).unwrap().unwrap().read_all().unwrap()
}

/// The objects the bucket has are those the rows name, and no upload is left.
fn assert_settled(f: &Fixture, bucket: &FakeS3, files: usize) {
    maintain(&f.store).unwrap();
    let named = "select key from _tinystore_blobs_contents where key is not null order by key";
    let named: Vec<String> = f
        .blobs()
        .file
        .read(|c| {
            Ok(c.prepare(named).unwrap().query_map([], |row| row.get(0)).unwrap().map(|key| key.unwrap()).collect())
        })
        .unwrap();
    assert_eq!(bucket.keys(), named);
    assert_eq!((named.len(), bucket.uploads(), f.rows("leaving")), (files, 0, 0));
}

// contract: BLOB-31
#[test]
fn a_set_in_a_bucket_is_written_read_and_listed_as_one_on_this_disk() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = spaces(&f, &bucket);
    let small = files.key("42/a.txt").content_type("text/plain").put(b"small").unwrap();
    let big = bytes(300 << 10);
    files.put("42/big", &big).unwrap();
    files.put("42/empty", b"").unwrap();
    assert_eq!(
        (read(&files, "42/a.txt"), read(&files, "42/big"), read(&files, "42/empty")),
        (b"small".to_vec(), big.clone(), Vec::new())
    );
    assert_eq!(small.etag, f.files("disk").put("a", b"small").unwrap().etag, "the ETag is the bytes' SHA-256");
    let mut file = files.get("42/big").unwrap().unwrap();
    file.seek(SeekFrom::Start(200_000)).unwrap();
    let mut part = [0; 1000];
    file.read_exact(&mut part).unwrap();
    assert_eq!(part, big[200_000..201_000]);
    assert_eq!(
        (f.objects().len(), f.uploads().len(), f.rows("bodies")),
        (0, 0, 1),
        "only the other set's bytes are here"
    );
    bucket.asked();
    files.copy("42/big", "42/copy").unwrap();
    files.rename("42/copy", "43/copy").unwrap();
    assert_eq!(files.folder("42").list().page().unwrap().items.len(), 3);
    assert_eq!(files.folder("42").usage().unwrap().size, 5 + (300 << 10));
    files.folder("42").clear().unwrap();
    assert_eq!(bucket.asked(), "", "rows alone");
    assert_eq!(read(&files, "43/copy"), big);
    f.clock.advance(8 * DAY);
    assert_settled(&f, &bucket, 1);
}

// contract: BLOB-32
#[test]
fn an_object_stays_for_its_keep_once_no_file_names_it() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = f.store.files("spaces").s3(bucket.options().keep(2 * HOUR)).open().unwrap();
    files.put("a", bytes(100)).unwrap();
    files.put("a", bytes(200)).unwrap();
    files.key("b").ttl(HOUR).put(b"1").unwrap();
    maintain(&f.store).unwrap();
    assert_eq!(bucket.keys().len(), 3);
    f.clock.advance(2 * HOUR);
    assert_eq!(maintain(&f.store).unwrap().left, 1);
    assert_eq!(bucket.keys().len(), 2, "b's was let go two hours ago at its expiry's removal, a moment ago");
    f.clock.advance(2 * HOUR);
    assert_settled(&f, &bucket, 1);
}

// contract: BLOB-32
#[test]
fn a_write_the_bucket_fails_writes_no_row_and_leaves_no_object() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = spaces(&f, &bucket);
    files.put("a", b"first").unwrap();
    // one try lost, one refused for now, and the third answered
    bucket.fail("PUT", Fault::Cut);
    bucket.fail("PUT", Fault::Status(503));
    files.put("a", b"second").unwrap();
    for fault in [Fault::Cut, Fault::Status(503), Fault::Unanswered] {
        for _ in 0..3 {
            bucket.fail("PUT", fault);
        }
        let failed = files.put("a", b"third").unwrap_err();
        assert_eq!(failed.kind(), ErrorKind::Unavailable, "{failed}");
        assert!(!failed.to_string().contains("127.0.0.1"), "no address is in an error: {failed}");
    }
    assert_eq!(read(&files, "a"), b"second");
    assert_eq!(f.uploads().len(), 0);
    f.clock.advance(8 * DAY);
    assert_settled(&f, &bucket, 1);
}

// contract: BLOB-32
#[test]
fn an_object_a_crash_left_before_its_commit_goes_after_a_day() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = spaces(&f, &bucket);
    files.put("a", b"kept").unwrap();
    let there = files.bucket().unwrap().unwrap();
    let blobs = f.blobs();
    // the object written, and the process gone before the commit that names it
    let sha256 = <sha2::Sha256 as sha2::Digest>::digest(b"lost");
    let coming = blobs.send(&there, (Body::Bytes(b"lost"), 4, &sha256)).unwrap();
    let key = coming.stays();
    drop((files, there, blobs));
    let f = f.reopen();
    let files = spaces(&f, &bucket);
    maintain(&f.store).unwrap();
    assert!(bucket.keys().contains(&key), "it may still be on its way");
    f.clock.advance(DAY);
    assert_settled(&f, &bucket, 1);
    assert_eq!(read(&files, "a"), b"kept");
}

// contract: BLOB-32
#[test]
fn a_bucket_that_is_down_keeps_its_deletes_until_it_answers() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = f.store.files("spaces").s3(bucket.options().keep(Duration::ZERO)).open().unwrap();
    for n in 0..3 {
        files.put(&n.to_string(), b"1").unwrap();
    }
    files.clear().unwrap();
    bucket.fail("DELETE", Fault::Status(503));
    assert_eq!(maintain(&f.store).unwrap().left, 0, "a bucket that does not answer ends the turn");
    assert_eq!((bucket.keys().len(), f.rows("leaving")), (3, 3));
    f.clock.advance(HOUR);
    bucket.fail("DELETE", Fault::Unanswered);
    assert_eq!(maintain(&f.store).unwrap().left, 0);
    // the delete done whose answer was lost is made again, and finds nothing
    f.clock.advance(HOUR);
    assert_eq!(maintain(&f.store).unwrap().left, 3);
    assert_settled(&f, &bucket, 0);
}

// contract: BLOB-34
#[test]
fn a_store_beside_the_one_that_owns_the_prefix_deletes_nothing_until_it_adopts_it() {
    let (ours, theirs, bucket) = (fixture(), fixture(), FakeS3::start());
    let options = || bucket.options().keep(Duration::ZERO);
    let files = ours.store.files("spaces").s3(options()).open().unwrap();
    files.put("a", b"ours").unwrap();
    let copy = theirs.store.files("spaces").s3(options()).open().unwrap();
    copy.put("b", b"theirs").unwrap();
    copy.delete("b").unwrap();
    assert_eq!(maintain(&theirs.store).unwrap().left, 0);
    assert_eq!(bucket.keys().len(), 2);
    drop(copy);
    let theirs = theirs.reopen();
    let _copy = theirs.store.files("spaces").s3(options().adopt()).open().unwrap();
    assert_eq!(maintain(&theirs.store).unwrap().left, 1);
    assert_eq!(read(&files, "a"), b"ours");
}

// contract: SQL-90
#[cfg(feature = "sql")]
#[test]
fn a_fork_reads_the_objects_of_its_database_and_deletes_none_though_it_adopts_the_prefix() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = |db: &crate::sql::Database| {
        db.files("spaces").s3(bucket.options().keep(Duration::ZERO).adopt()).open().unwrap()
    };
    let app = f.store.database("app").open().unwrap();
    files(&app).put("a", b"ours").unwrap();
    let trial = app.fork("trial").open().unwrap();
    assert_eq!(read(&files(&trial), "a"), b"ours");
    files(&trial).delete("a").unwrap();
    let of = |db: &crate::sql::Database| crate::blobs::engine::Blobs::in_file(db.shared()).unwrap();
    assert_eq!(of(&trial).leave_buckets(), 0);
    assert_eq!(read(&files(&app), "a"), b"ours");
    files(&app).delete("a").unwrap();
    assert_eq!(of(&app).leave_buckets(), 1, "the database itself lets it go");
}

#[test]
fn a_file_past_64_mib_goes_in_parts_and_a_part_lost_is_sent_again() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = spaces(&f, &bucket);
    let body = bytes((64 << 20) + 5);
    files.put("film", b"short").unwrap(); // the prefix is ours from here on
    bucket.asked();
    let mut upload = files.upload("film").unwrap();
    for piece in body.chunks(1 << 20) {
        upload.write_all(piece).unwrap();
    }
    bucket.fail("PUT", Fault::Cut);
    upload.commit().unwrap();
    assert_eq!(bucket.asked(), "POST PUT PUT PUT PUT PUT PUT POST", "five parts, one of them twice");
    assert_eq!(read(&files, "film"), body);
    for _ in 0..3 {
        bucket.fail("PUT", Fault::Status(500));
    }
    assert_eq!(files.put("film", &body).unwrap_err().kind(), ErrorKind::Unavailable);
    assert_eq!(bucket.uploads(), 0, "the upload in parts was ended");
    f.clock.advance(8 * DAY);
    assert_settled(&f, &bucket, 1);
}

#[test]
fn a_read_cut_half_way_goes_on_from_where_it_was() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = spaces(&f, &bucket);
    let body = bytes(1 << 20);
    files.put("a", &body).unwrap();
    bucket.fail("GET", Fault::HalfABody);
    assert_eq!(read(&files, "a"), body);
    let key = bucket.keys().remove(0);
    bucket.remove(&key);
    let missing = files.get("a").unwrap().unwrap().read_all().unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::Corrupt, "{missing}");
}

#[test]
fn a_clock_that_differs_from_the_buckets_is_learnt_from_its_refusal() {
    let (f, bucket) = (fixture(), FakeS3::start());
    bucket.run_ahead(HOUR);
    let files = spaces(&f, &bucket);
    files.put("a", b"1").unwrap();
    bucket.asked();
    files.put("a", b"2").unwrap();
    assert_eq!(bucket.asked(), "PUT", "signed by its clock at once");
}

// contract: BLOB-31, BLOB-33
#[test]
fn a_browser_puts_a_slots_bytes_and_its_link_changes_nothing_once_they_landed() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = f.store.files("spaces").s3(bucket.options()).max_size(100).when_full(WhenFull::Refuse).open().unwrap();
    let slot = files.key("a.pdf").content_type("application/pdf").reserve(5, HOUR).unwrap();
    let link = slot.link().unwrap();
    assert!(!slot.check().unwrap());
    assert_eq!(slot.commit().unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(follow("PUT", &link, b"longer than five").0, 403, "its length is signed");
    assert_eq!(follow("PUT", &link, b"bytes").0, 200);
    // a copy that fails under a status that says it did not is made again
    bucket.fail("PUT", Fault::ErrorInside);
    let info = slot.commit().unwrap(); // which checks first
    assert_eq!((info.size, read(&files, "a.pdf")), (5, b"bytes".to_vec()));
    assert_eq!(follow("PUT", &link, b"other").0, 200, "the link lives until the hold would end");
    assert_eq!(read(&files, "a.pdf"), b"bytes");
    assert_eq!(files.head("a.pdf").unwrap().unwrap().etag, info.etag);
    f.clock.advance(3 * HOUR);
    assert_settled(&f, &bucket, 1);
}

#[test]
fn a_files_link_reads_it_under_its_type_and_name() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let files = spaces(&f, &bucket);
    files.key("a.pdf").content_type("application/pdf").put(b"pdf").unwrap();
    let link = files.link("a.pdf", HOUR).unwrap().unwrap();
    let (status, body, head) = follow("GET", &link, b"");
    assert_eq!((status, body.as_slice()), (200, &b"pdf"[..]));
    assert!(head.contains("content-type: application/pdf") && head.contains("content-disposition: inline"), "{head}");
    let link = files.key("a.pdf").download("Счёт \"1\".pdf").link(HOUR).unwrap().unwrap();
    let (_, _, head) = follow("GET", &link, b"");
    assert!(head.contains("attachment; filename=\"____ _1_.pdf\"; filename*=UTF-8''%D0%A1"), "{head}");
    assert!(files.link("none", HOUR).unwrap().is_none());
    assert_eq!(files.link("a.pdf", 8 * DAY).unwrap_err().kind(), ErrorKind::Invalid);
    assert_eq!(f.files("disk").link("a", HOUR).unwrap_err().kind(), ErrorKind::Invalid);
}

// contract: BLOB-31
#[test]
fn a_bucket_in_the_host_takes_every_request_and_link_signed_for_that_host() {
    let (f, bucket) = (fixture(), FakeS3::start());
    for (set, addressing, host, address) in [
        ("by-path", Addressing::Path, "localhost", format!("{}/app/prod/by-path/", bucket.endpoint())),
        (
            "by-host",
            Addressing::Virtual,
            "app.localhost",
            format!("{}/prod/by-host/", bucket.endpoint().replace("//", "//app.")),
        ),
    ] {
        let options = bucket.named().addressing(addressing).keep(Duration::ZERO);
        let files = f.store.files(set).s3(options).open().unwrap();
        files.put("42/a b+ф.txt", b"small").unwrap();
        files.put("film", bytes((64 << 20) + 5)).unwrap();
        assert_eq!(read(&files, "42/a b+ф.txt"), b"small");
        let link = files.link("42/a b+ф.txt", HOUR).unwrap().unwrap();
        assert!(link.starts_with(&address), "{link}");
        assert_eq!(follow("GET", &link, b"").1, b"small");
        let slot = files.key("slot").reserve(5, HOUR).unwrap();
        let link = slot.link().unwrap();
        assert!(link.starts_with(&address), "{link}");
        assert_eq!(follow("PUT", &link, b"bytes").0, 200);
        slot.commit().unwrap();
        assert_eq!(read(&files, "slot"), b"bytes");
        files.delete("film").unwrap();
        assert_eq!(maintain(&f.store).unwrap().left, 1);
        assert_eq!(bucket.hosts(), [host]);
        // the same object by its other address: the signature is of the host and the path it was made for
        let (here, there) =
            (format!("//{host}:"), if host == "localhost" { "//app.localhost:" } else { "//localhost:" });
        let moved = if host == "localhost" { link.replace("/app/", "/") } else { link.replace("/prod/", "/app/prod/") };
        assert_eq!(follow("GET", &moved.replace(&here, there), b"").0, 403);
        bucket.hosts();
    }
}

// contract: BLOB-35
#[test]
fn a_set_addressed_another_way_goes_on_in_its_bucket() {
    let (f, bucket) = (fixture(), FakeS3::start());
    let open = |f: &Fixture, addressing| {
        f.store.files("spaces").s3(bucket.named().addressing(addressing).keep(HOUR)).open().unwrap()
    };
    let files = open(&f, Addressing::Path);
    files.put("a", b"kept").unwrap();
    files.put("b", b"gone").unwrap();
    files.delete("b").unwrap();
    // at once, beside the handle open before, and after a restart
    assert_eq!(read(&open(&f, Addressing::Virtual), "a"), b"kept");
    drop(files);
    let f = f.reopen();
    let files = open(&f, Addressing::Virtual);
    bucket.hosts();
    assert_eq!(read(&files, "a"), b"kept");
    files.put("c", b"more").unwrap();
    f.clock.advance(2 * HOUR);
    assert_settled(&f, &bucket, 2);
    assert_eq!(bucket.hosts(), ["app.localhost"], "b left the bucket by its new address, the prefix still ours");
    assert_eq!(read(&open(&f, Addressing::Path), "c"), b"more");
}

// contract: BLOB-35
#[cfg(feature = "backup")]
#[test]
fn a_restored_set_finds_its_objects_by_either_address() {
    let (f, bucket, elsewhere) = (fixture(), FakeS3::start(), tempfile::tempdir().unwrap());
    f.store.files("spaces").s3(bucket.named()).open().unwrap().put("a", b"kept").unwrap();
    let (archive, dir) = (elsewhere.path().join("store.zip"), elsewhere.path().join("store"));
    f.store.backup().write(&archive).unwrap();
    crate::backup::restore(&archive, &dir).unwrap();
    let restored = crate::Store::open(&dir, crate::Options { background: false, ..Default::default() }).unwrap();
    let files = restored.files("spaces").s3(bucket.named().addressing(Addressing::Virtual)).open().unwrap();
    assert_eq!(read(&files, "a"), b"kept");
    restored.close().unwrap();
}

#[test]
fn a_bucket_that_cannot_stand_in_the_host_is_refused_at_the_open() {
    let f = fixture();
    let open = |endpoint: &str, bucket: &str, addressing| {
        let bucket = S3::new(endpoint, bucket).keys("AK", "SK").addressing(addressing);
        f.store.files("refused").s3(bucket).open()
    };
    let long = "a".repeat(64);
    for (endpoint, bucket, why) in [
        ("https://s3.example.com", "app.files", "certificate"),
        ("https://s3.example.com", "App", "lower-case"),
        ("https://s3.example.com", "app_files", "lower-case"),
        ("https://s3.example.com", "-app", "lower-case"),
        ("https://s3.example.com", &long, "lower-case"),
        ("http://s3.example.com", "app..files", "lower-case"),
        ("http://127.0.0.1:9000", "app", "IP address"),
        ("https://[::1]:9000", "app", "IP address"),
    ] {
        let refused = open(endpoint, bucket, Addressing::Virtual).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Invalid);
        assert!(refused.to_string().contains(why), "{refused}");
        assert_eq!(refused.reason(), Some("blobs/bucket-host"));
    }
    let checked =
        |endpoint, bucket| S3::new(endpoint, bucket).keys("AK", "SK").addressing(Addressing::Virtual).checked();
    assert_eq!(checked("http://s3.example.com", "app.files").unwrap().address(), "http://app.files.s3.example.com");
    assert_eq!(
        checked("https://s3.example.com:8443/", "app-1").unwrap().address(),
        "https://app-1.s3.example.com:8443"
    );
}

#[test]
fn a_set_keeps_its_bucket_and_never_its_keys() {
    let (f, bucket) = (fixture(), FakeS3::start());
    f.files("disk").put("a", b"here").unwrap();
    let moved = f.store.files("disk").s3(bucket.options()).open().unwrap_err();
    assert_eq!(moved.kind(), ErrorKind::Conflict, "{moved}");
    let files = spaces(&f, &bucket);
    files.put("a", b"there").unwrap();
    let other = f.store.files("spaces").s3(bucket.options().prefix("other")).open().unwrap_err();
    assert_eq!(other.kind(), ErrorKind::Conflict, "{other}");
    let shown = format!("{:?}", bucket.options());
    assert!(shown.contains("[secret]") && !shown.contains("a+secret"), "{shown}");
    drop(files);
    let f = f.reopen();
    // its rows are read without the keys, its bytes are not
    let files = f.files("spaces");
    assert_eq!(files.head("a").unwrap().unwrap().size, 5);
    for refused in
        [files.get("a").and_then(|file| file.unwrap().read_all()).unwrap_err(), files.put("b", b"1").unwrap_err()]
    {
        assert_eq!(refused.kind(), ErrorKind::Invalid, "{refused}");
    }
    for entry in ["blobs/blobs.db", "blobs/blobs.db-wal"] {
        let bytes = std::fs::read(f.dir.path().join(entry)).unwrap_or_default();
        let secret = b"a+secret/of the tests";
        assert!(!bytes.windows(secret.len()).any(|window| window == secret), "{entry} holds the secret");
    }
    spaces(&f, &bucket);
    assert_eq!(read(&files, "a"), b"there", "a handle opened before reads once the process has the keys");
}

// contract: BLOB-31
#[test]
#[cfg(feature = "sql")]
fn a_transaction_commits_a_slot_in_a_bucket_and_makes_no_request() {
    use crate::Result;
    let (f, bucket) = (fixture(), FakeS3::start());
    let db = f.store.database("app").open().unwrap();
    let files = db.files("spaces").s3(bucket.options()).open().unwrap();
    let put = db.tx(|tx| tx.with(&files).put("a", b"1").map(drop));
    assert_eq!(put.unwrap_err().kind(), ErrorKind::Invalid);
    let slot = files.key("a").reserve(4, HOUR).unwrap();
    assert_eq!(follow("PUT", &slot.link().unwrap(), b"body").0, 200);
    let unchecked = db.tx(|tx| tx.with(&slot).commit().map(drop));
    assert_eq!(unchecked.unwrap_err().kind(), ErrorKind::Invalid);
    assert!(slot.check().unwrap());
    let around =
        db.tx(|_| -> Result<()> { f.store.files("beside").s3(bucket.options()).open()?.put("a", b"1").map(drop) });
    assert_eq!(around.unwrap_err().kind(), ErrorKind::Invalid, "it would hold the writer while the bucket answers");
    bucket.asked();
    db.tx(|tx| tx.with(&slot).commit().map(drop)).unwrap();
    assert_eq!(bucket.asked(), "");
    assert_eq!(read(&files, "a"), b"body");
}
