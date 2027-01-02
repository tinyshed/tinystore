//! `tinystore schema`: a database's statements, and the logs it keeps, which
//! are the store's own tables and not among them.

use std::process::Command;

use tinystore::{Options, Store};

const BINARY: &str = env!("CARGO_BIN_EXE_tinystore");

#[test]
fn schema_names_the_logs_a_database_keeps_beside_its_statements() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), Options::default()).unwrap();
    let orders = [("0001_orders.sql", "create table orders (id integer primary key)")];
    let db = store.database("app").migrations(orders).open().unwrap();
    db.log::<i64>("edits").open().unwrap();
    db.changes("orders").keep(std::time::Duration::from_secs(7 * 86_400)).open().unwrap();
    let schema = |more: &[&str]| {
        let out = Command::new(BINARY).arg("schema").arg(dir.path()).arg("app").args(more).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let shown = "CREATE TABLE orders (id integer primary key);\n\n-- log edits, every entry kept\n\n\
        -- changes of orders, kept 7d\n";
    assert_eq!(schema(&[]), shown);
    let json: serde_json::Value = serde_json::from_str(&schema(&["--json"])).unwrap();
    assert_eq!(json[1], serde_json::json!({ "type": "log", "name": "edits", "keep": null }));
    assert_eq!(json[2], serde_json::json!({ "type": "changes", "name": "orders", "keep": "7d" }));
    store.close().unwrap();
}
