//! `tinystore mcp`: the library's MCP server on stdin and stdout, with
//! `status`, the store's tools that read it beside the program or server
//! that holds it, and the tools that write that `--write` names. Each call
//! opens the store again, so it sees what was committed since the last.
//!
//! ```text
//! claude mcp add tinystore -- tinystore mcp ./data
//! claude mcp add tinystore -- tinystore mcp ./data --write kv_set,jobs_add
//! ```

use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};
use tinystore::ErrorKind;
use tinystore::mcp::{self, Server, Tool};

use crate::asked::{self, Asked, Done, wrong};
use crate::help;

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::MCP, args, serve)
}

fn serve(asked: Asked) -> Done {
    let (dir, rest) = asked.dir_or_here(0)?;
    if !rest.is_empty() {
        return Err(wrong(format!("one directory, not {} too", rest.join(" "))));
    }
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    match server(&dir, asked.value("--write")).serve() {
        Ok(()) => Ok(()),
        // an allow list that names no tool that writes: the flag is wrong
        Err(error) if error.kind() == ErrorKind::Invalid => Err(wrong(error.what())),
        Err(error) => Err(error.into()),
    }
}

/// The server of the store in `dir`: what it holds, the tools that read it,
/// and those that write which `write` names.
fn server(dir: &Path, write: Option<&str>) -> Server {
    let reads = "its status, logs, kv values, jobs, SQL databases and search indexes";
    mcp::server("tinystore", env!("CARGO_PKG_VERSION"))
        .instructions(&format!("Read the TinyStore store in {}: {reads}.", dir.display()))
        .tool(status(dir))
        .tool(sql_preview(dir))
        .tools(mcp::read_tools_in(dir))
        .tools(crate::mcp_writes::tools(dir))
        .allow(write)
}

/// What the store holds, read from its directory and its server, which no
/// tool of the library reads: a program asks its own store.
fn status(dir: &Path) -> Tool {
    let dir = dir.to_owned();
    let does = "What the store holds: its files and their sizes, the server that serves it, and how its node stands.";
    let takes = json!({ "type": "object", "properties": {}, "required": [] });
    Tool::reads("status", does, takes, move |_, _| {
        Ok(crate::status::json_of(&dir).map_err(|refused| refused.to_string())?)
    })
}

/// What a statement would change, which a person or an agent looks at before
/// `sql_exec` is allowed: it runs and is rolled back, and so reads.
fn sql_preview(dir: &Path) -> Tool {
    let dir = dir.to_owned();
    let does = "Every row an SQL statement that writes would change on one of the application's databases, as \
                {table, key, op, before, after}: it runs and is rolled back, so nothing is written.";
    let text = |description: &str| json!({ "type": "string", "description": description });
    let takes = json!({
        "type": "object",
        "properties": { "database": text("the database, as app"), "statement": text("one statement that writes") },
        "required": ["database", "statement"],
    });
    Tool::reads("sql_preview", does, takes, move |given, _| {
        let needed =
            |key: &str| given.get(key).and_then(Value::as_str).ok_or_else(|| format!("it takes {key}, as text"));
        let (database, statement) = (needed("database")?, needed("statement")?);
        let changes = crate::sql::previewed(&dir, "mcp", database, statement).map_err(|refused| refused.to_string())?;
        if changes.len() > MOST_CHANGES {
            let found = changes.len();
            return Err(format!("{found} rows would change, past the {MOST_CHANGES} a call answers: narrow it").into());
        }
        Ok(json!({ "changes": changes.iter().map(mcp::sql::change_json).collect::<Vec<_>>() }))
    })
}

/// The changed rows a call answers, as `sql_query` answers rows.
const MOST_CHANGES: usize = 200;

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use tinystore::{Options, Store};

    use super::*;

    /// What `tinystore mcp` on `dir` answers to `message`, if anything.
    fn answered(dir: &Path, message: &Value) -> Option<Value> {
        let mut output = Vec::new();
        server(dir, None).serve_on(Cursor::new(format!("{message}\n")), &mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        output.lines().next().map(|line| serde_json::from_str(line).unwrap())
    }

    fn asked(dir: &Path, message: Value) -> Value {
        answered(dir, &message).unwrap()
    }

    #[test]
    fn an_agent_lists_the_tools_and_reads_a_value_beside_the_program_that_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
        store.bucket::<serde_json::Value>("sessions").open().unwrap().set("42", &json!({ "user": 42 })).unwrap();
        let started = asked(dir.path(), json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }));
        assert_eq!(started["result"]["serverInfo"]["name"], "tinystore");
        assert!(answered(dir.path(), &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let listed = asked(dir.path(), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 9);
        let called = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "kv_get", "arguments": { "bucket": "sessions", "key": "42" } } });
        let got = asked(dir.path(), called);
        let text = got["result"]["content"][0]["text"].as_str().unwrap();
        let value: Value = serde_json::from_str(text).unwrap();
        assert_eq!(value["value"], json!({ "user": 42 }), "{text}");
        let missing = json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": { "name": "kv_get", "arguments": { "bucket": "sessions", "key": "7" } } });
        assert_eq!(asked(dir.path(), missing)["result"]["isError"], true);
    }

    // contract: SQL-66
    #[test]
    fn an_agent_sees_what_a_statement_would_change_before_it_may_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
        let db = store.database("app").open().unwrap();
        db.exec("create table tasks (id integer primary key, status text)").unwrap();
        db.exec("insert into tasks values (1, 'open'), (2, 'done')").unwrap();
        store.close().unwrap();
        let preview = |statement: &str| {
            let called = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "sql_preview",
                "arguments": { "database": "app", "statement": statement } } });
            asked(dir.path(), called)["result"].clone()
        };
        for _ in 0..2 {
            let got = preview("update tasks set status = 'done'");
            let value: Value = serde_json::from_str(got["content"][0]["text"].as_str().unwrap()).unwrap();
            let change = json!({ "table": "tasks", "key": 1, "op": "update",
                "before": { "status": "open" }, "after": { "status": "done" } });
            assert_eq!(value["changes"], json!([change]), "the first wrote nothing");
        }
        assert_eq!(preview("update nowhere set status = 1")["isError"], true);
    }

    // contract: MCP-11
    #[test]
    fn an_agent_of_2026_07_28_reads_a_value_with_no_handshake() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
        store.bucket::<String>("flags").open().unwrap().set("beta", &"on".to_owned()).unwrap();
        let modern = |method: &str, mut params: Value| {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
            asked(dir.path(), message)["result"].clone()
        };
        let found = modern("server/discover", json!({}));
        assert_eq!(found["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "tinystore", "{found}");
        let given = json!({ "name": "kv_get", "arguments": { "bucket": "flags", "key": "beta" } });
        let got = modern("tools/call", given);
        assert_eq!(got["resultType"], "complete", "{got}");
        let value: Value = serde_json::from_str(got["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(value["value"], "on");
    }

    #[test]
    fn a_bucket_and_a_queue_a_program_opened_from_its_database_are_read_with_that_database() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
        let db = store.database("plants").open().unwrap();
        db.bucket::<String>("drafts").open().unwrap().set("fern", &"water weekly".to_owned()).unwrap();
        let queue = db.queue::<Value>("reminders").open().unwrap();
        queue.id("fern-1").delay(std::time::Duration::from_secs(3600)).add(&json!({ "plant": "fern" })).unwrap();
        let called = |id: i64, name: &str, arguments: Value| {
            let message = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": name, "arguments": arguments } });
            asked(dir.path(), message)["result"].clone()
        };

        let without = called(1, "kv_get", json!({ "bucket": "drafts", "key": "fern" }));
        let why = without["content"][0]["text"].as_str().unwrap();
        assert!(without["isError"] == true && why.contains("read with its database, one of plants"), "{why}");
        let without = called(2, "jobs_list", json!({ "queue": "reminders" }));
        let why = without["content"][0]["text"].as_str().unwrap();
        assert!(why.contains("holds no jobs.db") && why.contains("one of plants"), "{why}");

        let got = called(3, "kv_get", json!({ "bucket": "drafts", "key": "fern", "database": "plants" }));
        let value: Value = serde_json::from_str(got["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(value["value"], "water weekly");
        let listed = called(4, "jobs_list", json!({ "queue": "reminders", "database": "plants" }));
        let jobs: Value = serde_json::from_str(listed["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!((jobs[0]["id"].as_str(), jobs[0]["state"].as_str()), (Some("fern-1"), Some("scheduled")));
    }
}
