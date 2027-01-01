//! Each era's messages as the specification writes them, a client that
//! speaks both, and the requests each era refuses.

use std::sync::mpsc;

use serde_json::{Value, json};

use crate::mcp::fixture::{Running, answers, call, modern, request};
use crate::mcp::{self, Server, Tool};
use crate::testing::{PATIENCE, holds_within};

/// The server of the specification's examples, with a tool that writes.
fn weather() -> Server {
    let takes =
        json!({ "type": "object", "properties": { "location": { "type": "string" } }, "required": ["location"] });
    mcp::server("ExampleServer", "1.0.0")
        .instructions("This server provides weather.")
        .tool(Tool::reads(
            "get_weather",
            "Get current weather information for a location",
            takes,
            |given, _| match given["location"].as_str() {
                Some(location) => Ok(json!(format!("Current weather in {location}: 72°F"))),
                None => Err("get_weather takes location".into()),
            },
        ))
        .tool(Tool::writes("station_add", "Adds a station.", json!({ "type": "object" }), |_, _| Ok(json!({}))))
}

/// What the server answers to one message.
fn answered(message: Value) -> Value {
    let mut read = answers(weather(), &[message]);
    assert_eq!(read.len(), 1, "{read:?}");
    read.remove(0)
}

fn refused(message: Value) -> (i64, String) {
    let answer = answered(message);
    assert!(answer.get("result").is_none(), "{answer}");
    (answer["error"]["code"].as_i64().unwrap(), answer["error"]["message"].as_str().unwrap().to_owned())
}

/// `message` with `version` named in its `_meta`.
fn of_version(mut message: Value, version: &str) -> Value {
    message["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(version);
    message
}

/// `message` without `key` in its `_meta`.
fn without(mut message: Value, key: &str) -> Value {
    message["params"]["_meta"].as_object_mut().unwrap().remove(key).expect("the message held it");
    message
}

fn by_example_server() -> Value {
    json!({ "io.modelcontextprotocol/serverInfo": { "name": "ExampleServer", "version": "1.0.0" } })
}

// contract: MCP-11
#[test]
fn server_discover_answers_the_versions_a_request_may_name_and_who_the_server_is() {
    let discover = json!({
        "jsonrpc": "2.0",
        "id": "discover-1",
        "method": "server/discover",
        "params": {
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": { "name": "ExampleClient", "version": "1.0.0" },
                "io.modelcontextprotocol/clientCapabilities": {}
            }
        }
    });
    assert_eq!(
        answered(discover),
        json!({
            "jsonrpc": "2.0",
            "id": "discover-1",
            "result": {
                "resultType": "complete",
                "supportedVersions": ["2026-07-28"],
                "capabilities": { "tools": {} },
                "_meta": by_example_server(),
                "instructions": "This server provides weather. Nothing here writes.",
                "ttlMs": 0,
                "cacheScope": "private"
            }
        })
    );
}

// contract: MCP-02
// contract: MCP-11
#[test]
fn a_modern_client_lists_and_calls_with_no_handshake_and_each_result_says_it_is_complete() {
    let read = answers(
        weather(),
        &[
            modern(1, "tools/list", json!({})),
            modern(2, "tools/call", json!({ "name": "get_weather", "arguments": { "location": "New York" } })),
            modern(3, "tools/call", json!({ "name": "get_weather" })),
            modern(4, "tools/call", json!({ "name": "station_add" })),
        ],
    );
    let listed = &read[0]["result"];
    assert_eq!(
        (&listed["resultType"], &listed["ttlMs"], &listed["cacheScope"], &listed["_meta"]),
        (&json!("complete"), &json!(0), &json!("private"), &by_example_server())
    );
    assert_eq!(listed["tools"].as_array().unwrap().len(), 1, "a tool that writes is not offered: {listed}");
    assert_eq!(listed["tools"][0]["annotations"], json!({ "readOnlyHint": true, "openWorldHint": false }));
    assert_eq!(
        read[1]["result"],
        json!({
            "resultType": "complete",
            "content": [{ "type": "text", "text": "\"Current weather in New York: 72°F\"" }],
            "_meta": by_example_server(),
        }),
        "a call's result is not one to keep"
    );
    for (failed, why) in [(&read[2], "get_weather takes location"), (&read[3], "was not started with --write")] {
        let result = &failed["result"];
        assert_eq!((&result["resultType"], &result["isError"]), (&json!("complete"), &json!(true)), "{failed}");
        assert!(result["content"][0]["text"].as_str().unwrap().contains(why), "{failed}");
    }
}

// contract: MCP-12
#[test]
fn a_version_the_server_does_not_speak_is_refused_with_those_it_does() {
    for (method, version) in [
        ("tools/list", "1900-01-01"),
        ("tools/call", "2027-01-01"),
        ("server/discover", "1900-01-01"),
        ("server/discover", "2025-11-25"), // agreed in initialize, never in _meta
        ("initialize", "1900-01-01"),
    ] {
        assert_eq!(
            answered(of_version(modern(1, method, json!({})), version)),
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": {
                    "code": -32022,
                    "message": "Unsupported protocol version",
                    "data": { "supported": ["2026-07-28"], "requested": version }
                }
            }),
            "{method} at {version}"
        );
    }
}

// contract: MCP-12
#[test]
fn a_modern_request_without_a_field_its_meta_must_hold_is_refused_as_invalid_params() {
    let (version, capabilities) =
        ("io.modelcontextprotocol/protocolVersion", "io.modelcontextprotocol/clientCapabilities");
    let list = modern(1, "tools/list", json!({}));
    let nameless = (-32602, format!("_meta must hold {version}, a string"));
    assert_eq!(refused(without(list.clone(), version)), nameless);
    assert_eq!(refused(request(1, "server/discover", json!({}))), nameless);
    assert_eq!(refused(json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover" })), nameless);
    assert_eq!(
        refused(without(list.clone(), capabilities)),
        (-32602, format!("_meta must hold {capabilities}, an object"))
    );
    let anonymous = answered(without(list, "io.modelcontextprotocol/clientInfo"));
    assert_eq!(anonymous["result"]["resultType"], "complete", "a client may leave out who it is: {anonymous}");
}

#[test]
fn a_modern_call_of_no_tool_or_of_a_wrong_shape_is_the_protocols_error() {
    let called = |params: Value| refused(modern(3, "tools/call", params));
    assert_eq!(called(json!({ "name": "invalid_tool_name" })), (-32602, "Unknown tool: invalid_tool_name".to_owned()));
    assert_eq!(called(json!({})), (-32602, "tools/call takes name, a string".to_owned()));
    assert_eq!(
        called(json!({ "name": "get_weather", "arguments": ["New York"] })),
        (-32602, "tools/call takes arguments, an object".to_owned())
    );
}

// contract: MCP-11
#[test]
fn each_era_answers_its_own_methods_and_none_of_the_others() {
    for gone in ["initialize", "ping", "logging/setLevel", "subscriptions/listen", "resources/list"] {
        assert_eq!(refused(modern(1, gone, json!({}))), (-32601, format!("no method {gone}")));
    }
    assert_eq!(refused(request(1, "subscriptions/listen", json!({}))).0, -32601);
}

// contract: MCP-13
#[test]
fn initialize_answers_the_version_asked_for_or_else_the_newest_agreed_that_way() {
    let agreed = |params: Value| answered(request(1, "initialize", params))["result"]["protocolVersion"].clone();
    for spoken in ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"] {
        assert_eq!(agreed(json!({ "protocolVersion": spoken })), spoken);
    }
    // 2026-07-28 has no initialize, so a client that opens with one cannot be speaking it
    for other in ["2026-07-28", "1.0.0", "2099-01-01"] {
        assert_eq!(agreed(json!({ "protocolVersion": other })), "2025-11-25", "asked for {other}");
    }
    assert_eq!(agreed(json!({})), "2025-11-25");
}

// contract: MCP-11
#[test]
fn a_client_that_speaks_both_gets_each_answer_in_the_era_it_asked_in() {
    let weather_in = |location: &str| json!({ "name": "get_weather", "arguments": { "location": location } });
    let read = answers(
        weather(),
        &[
            modern(1, "server/discover", json!({})),
            request(2, "initialize", json!({ "protocolVersion": "2025-11-25", "capabilities": {} })),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            modern(3, "tools/list", json!({})), // initialize binds no later request
            request(4, "tools/list", json!({ "_meta": { "progressToken": 7 } })),
            modern(5, "tools/call", weather_in("Oslo")),
            request(6, "tools/call", weather_in("Oslo")),
            request(7, "ping", json!({})),
        ],
    );
    let modern_answers: Vec<u64> = read
        .iter()
        .filter(|answer| answer["result"]["resultType"] == "complete")
        .map(|answer| answer["id"].as_u64().unwrap())
        .collect();
    assert_eq!(modern_answers, [1, 3, 5]);
    for legacy in [&read[1], &read[3], &read[5], &read[6]] {
        let result = legacy["result"].as_object().unwrap();
        let modern_fields = ["resultType", "_meta", "ttlMs", "cacheScope", "supportedVersions"];
        assert!(modern_fields.iter().all(|field| !result.contains_key(*field)), "{legacy}");
    }
    assert_eq!(read[1]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(read[2]["result"]["tools"], read[3]["result"]["tools"], "both are offered the same tools");
    assert_eq!(read[4]["result"]["content"], read[5]["result"]["content"]);
}

// contract: MCP-06
#[test]
fn a_modern_call_is_cancelled_by_its_id_and_gets_no_answer() {
    let ((started, starts), (told, tellings)) = (mpsc::channel(), mpsc::channel());
    let slow = Tool::reads("slow_read", "Reads until cancelled.", json!({ "type": "object" }), move |_, token| {
        started.send(()).unwrap();
        holds_within(PATIENCE, "the slow call's token cancelled", || token.is_cancelled());
        told.send(()).unwrap();
        Ok(json!("all of it"))
    });
    let mut server = Running::start(weather().tool(slow));
    let mut slow_call = modern(0, "tools/call", json!({ "name": "slow_read" }));
    slow_call["id"] = json!("123");
    server.send(&slow_call);
    starts.recv_timeout(PATIENCE).expect("the slow call started");

    server.send(&modern(2, "tools/list", json!({})));
    assert_eq!(server.next()["id"], 2, "a list waits for no call");
    server.send(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": "123", "reason": "User requested cancellation" }
    }));
    tellings.recv_timeout(PATIENCE).expect("the slow call's token was cancelled");
    server.send(&call(3, "get_weather", json!({ "location": "Oslo" })));
    assert_eq!(server.next()["id"], 3);
    assert_eq!(server.close(), Vec::<Value>::new(), "the cancelled call got no answer");
}

#[test]
fn a_batch_is_refused_rather_than_left_without_an_answer() {
    let (code, why) = refused(json!([request(1, "ping", json!({}))]));
    assert!(code == -32600 && why.contains("batch"), "{code} {why}");
}
