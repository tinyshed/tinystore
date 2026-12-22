use serde_json::{Value, json};

use super::*;
use crate::config::declaration::{Declaration, Keys};

const VECTORS: &str = include_str!("../../../../testdata/config/env.json");

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

// contract: CFG-08
#[test]
fn a_settings_variable_is_its_prefix_and_its_path_in_upper_snake_case_as_every_language_spells_it() {
    for name in vectors()["names"].as_array().unwrap() {
        let (prefix, path, want) = (name[0].as_str().unwrap(), name[1].as_str().unwrap(), name[2].as_str().unwrap());
        assert_eq!(prefixed(prefix, path), want, "{prefix} {path}");
    }
}

// contract: CFG-08
#[test]
fn a_dotenv_file_reads_as_every_language_reads_it() {
    for case in vectors()["dotenv"].as_array().unwrap() {
        let (name, text) = (&case["name"], case["text"].as_str().unwrap());
        match case.get("refused") {
            Some(line) => {
                let refused = dotenv(text).unwrap_err();
                assert!(refused.starts_with(&format!("line {line}:")), "{name}: {refused}");
            }
            None => {
                let read: serde_json::Map<String, Value> =
                    dotenv(text).unwrap().into_iter().map(|(name, value)| (name, Value::String(value))).collect();
                assert_eq!(Value::Object(read), case["want"], "{name}");
            }
        }
    }
}

// contract: CFG-06
#[test]
fn a_dotenv_line_that_does_not_read_is_named_by_its_number_and_never_quoted() {
    let run_over = "APP_TOKENS={\"sms\":\n  {\"token\":\"s3cr3t\"}}\n";
    assert_eq!(dotenv(run_over), Err("line 2: not NAME=value".to_owned()));
    let pasted = "postgres://user:s3cr3t@host/db?sslmode=require\n";
    assert_eq!(dotenv(pasted), Err("line 1: what stands before its = is no variable's name".to_owned()));
}

// contract: CFG-06
#[test]
fn an_env_prints_the_names_of_its_variables_and_never_their_text() {
    let variables = [("APP_TOKENS", r#"{"sms":{"token":"s3cr3t"}}"#), ("DATABASE_URL", "postgres://u:s3cr3t@host")];
    let env = Env::prefix("APP").var("db.url", "DATABASE_URL").files([".env.local"]).from(variables);
    let printed = format!("{env:?}");
    for name in ["APP_TOKENS", "DATABASE_URL", ".env.local"] {
        assert!(printed.contains(name), "{name}: {printed}");
    }
    assert!(!printed.contains("s3cr3t"), "{printed}");
    let builder = crate::config::load("app", json!({ "tokens": {} })).env(env);
    assert!(!format!("{builder:?}").contains("s3cr3t"), "{builder:?}");
}

fn declaration(value: Value) -> Declaration {
    Declaration::of_marked(&value).unwrap()
}

#[test]
fn a_variable_reads_as_its_settings_kind_and_one_that_does_not_is_named() {
    let declared = declaration(json!({ "port": 8080, "origins": ["localhost"], "debug": false, "name": "x" }));
    let env = Env::prefix("APP").from([
        ("APP_PORT", " 9000 "),
        ("APP_ORIGINS", "a.com, b.com"),
        ("APP_DEBUG", "TRUE"),
        ("APP_NAME", " spaced "),
    ]);
    let read = read(&env, &declared, &Keys::new(), &Choices::new()).unwrap();
    let given: Vec<(String, Value)> = read.given.into_iter().map(|(path, value, _)| (path, value)).collect();
    assert_eq!(
        given,
        [
            ("debug".to_owned(), json!(true)),
            ("name".to_owned(), json!(" spaced ")),
            ("origins".to_owned(), json!(["a.com", "b.com"])),
            ("port".to_owned(), json!(9000)),
        ]
    );
    let refused = read_refused(&Env::prefix("APP").from([("APP_PORT", "eighty"), ("APP_DEBUG", "yes")]), &declared);
    assert_eq!(refused, [r#"APP_DEBUG: "yes" is not true or false"#, r#"APP_PORT: "eighty" is not a number"#]);
}

fn read_refused(env: &Env, declared: &Declaration) -> Vec<String> {
    let mut refused = read(env, declared, &Keys::new(), &Choices::new()).unwrap_err();
    refused.sort();
    refused
}

// contract: CFG-03
#[test]
fn a_name_given_a_setting_replaces_its_prefixed_one_and_two_settings_never_share_one() {
    let declared = declaration(json!({ "port": 8080, "db": { "url": "" }, "dbUrl": "" }));
    let env = Env::prefix("APP").var("port", "PORT").var("db.url", "DATABASE_URL").from([
        ("PORT", "3000"),
        ("APP_PORT", "1"),
        ("DATABASE_URL", "postgres://x"),
    ]);
    let read = read(&env, &declared, &Keys::new(), &Choices::new()).unwrap();
    let shown: Vec<String> = read.given.iter().map(|(_, _, from)| from.to_string()).collect();
    assert_eq!(shown, ["DATABASE_URL", "PORT"]);
    let unused: Vec<String> = read.unused.iter().map(ToString::to_string).collect();
    assert_eq!(
        unused,
        ["APP_PORT: a variable with the prefix that names no setting"],
        "a prefixed variable no setting reads is said"
    );
    let clash = read_refused(&Env::prefix("APP"), &declared);
    assert_eq!(clash, ["APP_DB_URL would give both db.url and dbUrl"]);
    let typo = read_refused(&Env::prefix("APP").var("db.ulr", "X"), &declaration(json!({ "db": { "url": "" } })));
    assert_eq!(typo, ["a variable is named for db.ulr, which is no setting; did you mean db.url?"]);
}

#[test]
fn name_file_gives_its_files_text_without_its_last_newline_and_both_set_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("db");
    std::fs::write(&secret, "postgres://x\r\n").unwrap();
    let declared = declaration(json!({ "db": { "url": "" } }));
    let path = secret.display().to_string();
    let read =
        read(&Env::prefix("APP").from([("APP_DB_URL_FILE", path.as_str())]), &declared, &Keys::new(), &Choices::new())
            .unwrap();
    let (_, value, from) = &read.given[0];
    let named = Origin::Env { variable: "APP_DB_URL_FILE".to_owned(), dotenv: None, file: Some(path.clone()) };
    assert_eq!((value, from), (&json!("postgres://x"), &named));
    let both = Env::prefix("APP").from([("APP_DB_URL_FILE", path.as_str()), ("APP_DB_URL", "y")]);
    assert_eq!(read_refused(&both, &declared), ["APP_DB_URL and APP_DB_URL_FILE are both set"]);
}

// contract: CFG-03
#[test]
fn a_dotenv_files_variables_count_where_the_process_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(".env");
    std::fs::write(&file, "APP_PORT=1\nAPP_NAME=from-file\nAPP_PROT=2\n").unwrap();
    let declared = declaration(json!({ "port": 8080, "name": "" }));
    let env = Env::prefix("APP").files([file.clone(), dir.path().join("absent.env")]).from([("APP_PORT", "2")]);
    let read = read(&env, &declared, &Keys::new(), &Choices::new()).unwrap();
    let given: Vec<(&str, &Value, &Origin)> =
        read.given.iter().map(|(path, value, from)| (path.as_str(), value, from)).collect();
    let shown = file.display().to_string();
    let from_file = Origin::Env { variable: "APP_NAME".to_owned(), dotenv: Some(shown), file: None };
    let from_process = Origin::Env { variable: "APP_PORT".to_owned(), dotenv: None, file: None };
    assert_eq!(given, [("name", &json!("from-file"), &from_file), ("port", &json!(2), &from_process)]);
    let unused: Vec<String> = read.unused.iter().map(ToString::to_string).collect();
    assert_eq!(unused, ["APP_PROT: a variable with the prefix that names no setting; did you mean APP_PORT?"]);
}

fn unused_of(env: &Env, declared: &Declaration) -> Vec<String> {
    read(env, declared, &Keys::new(), &Choices::new()).unwrap().unused.iter().map(ToString::to_string).collect()
}

// contract: CFG-11
#[test]
fn a_variable_of_an_entry_no_layer_made_is_said_with_a_prefix_and_with_none() {
    let clients = json!({ "kind": "object", "entries": {
        "token": { "kind": "text", "default": null, "secret": true },
        "accessToken": { "kind": "text", "default": null, "secret": true },
        "rps": { "kind": "integer", "default": 5 },
    } });
    let declared = crate::config::data::declaration(&json!({ "clients": clients })).unwrap();
    let said = |name: &str, with: &str, map: &str| {
        format!(
            "{name}: a variable{with} that names no setting: no layer made the entry SHOP; give it in a file, or in \
             {map} as JSON"
        )
    };
    let bare = Env::prefix("").from([
        ("CLIENTS_SHOP_ACCESS_TOKEN", "s3cret"),
        ("CLIENTS_SHOP_TOKEN_FILE", "token.txt"),
        ("CLIENTS_VERSION", "2"),
        ("PATH", "/bin"),
    ]);
    let names = ["CLIENTS_SHOP_ACCESS_TOKEN", "CLIENTS_SHOP_TOKEN_FILE"];
    assert_eq!(unused_of(&bare, &declared), names.map(|name| said(name, "", "CLIENTS")), "and no other program's");
    let prefixed = Env::prefix("APP").from([("APP_CLIENTS_SHOP_TOKEN", "s3cret")]);
    let expected = said("APP_CLIENTS_SHOP_TOKEN", " with the prefix", "APP_CLIENTS");
    assert_eq!(unused_of(&prefixed, &declared), [expected]);
    let made = Env::prefix("").from([("CLIENTS", r#"{"shop":{}}"#), ("CLIENTS_SHOP_TOKEN", "s3cret")]);
    assert!(unused_of(&made, &declared).is_empty());
}

// contract: CFG-03
#[test]
fn with_no_prefix_a_name_one_letter_from_a_setting_nothing_gives_is_said_and_no_other() {
    let declared = declaration(json!({ "port": 8080, "host": "localhost", "db": "" }));
    let env = Env::prefix("").from([("PROT", "9000"), ("PATH", "/bin"), ("HOME", "/root"), ("DBS", "x")]);
    assert_eq!(unused_of(&env, &declared), ["PROT: a variable that names no setting; did you mean PORT?"]);
    let given = Env::prefix("").from([("PROT", "9000"), ("PORT", "9001")]);
    assert!(unused_of(&given, &declared).is_empty(), "PORT is given: PROT is another program's");
}

// contract: CFG-17
#[test]
fn a_variable_set_to_nothing_is_absent_when_the_environment_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(".env");
    std::fs::write(&file, "PORT=9000\nDEBUG=\n").unwrap();
    let declared = declaration(json!({ "port": 8080, "debug": false, "host": "localhost", "token": "" }));
    let nothing = [("PORT", ""), ("HOST", ""), ("TOKEN_FILE", ""), ("OTHER", "")];
    let env = Env::prefix("").files([file]).from(nothing);
    let refused = read_refused(&env, &declared);
    assert!(refused.contains(&r#"PORT: "" is not a number"#.to_owned()), "a setting's text otherwise: {refused:?}");
    let read = read(&env.empty(Empty::Unset), &declared, &Keys::new(), &Choices::new()).unwrap();
    let given: Vec<(&str, &Value)> = read.given.iter().map(|(path, value, _)| (path.as_str(), value)).collect();
    assert_eq!(given, [("port", &json!(9000))], "the .env file's stands where the process's is nothing");
    assert_eq!(read.emptied, ["DEBUG", "HOST", "PORT", "TOKEN_FILE"], "and no other program's is noted");
}

// contract: CFG-03
#[test]
fn an_unknown_variable_is_refused_when_the_environment_says_so() {
    let declared = declaration(json!({ "port": 8080 }));
    let env = Env::prefix("APP").from([("APP_PROT", "9000")]).unknown(Unknown::Refuse);
    let said = "APP_PROT: a variable with the prefix that names no setting; did you mean APP_PORT?";
    assert_eq!(read_refused(&env, &declared), [said]);
}

#[test]
fn a_settings_name_file_variable_that_another_setting_reads_is_refused() {
    let declared = declaration(json!({ "db": "", "dbFile": "" }));
    let refused = read_refused(&Env::prefix("APP"), &declared);
    assert_eq!(refused, ["APP_DB_FILE would give both db and dbFile"]);
}
