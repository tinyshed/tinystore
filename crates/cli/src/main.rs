//! The tinystore command: the one command a person types. `serve` gives a
//! store's directory to other processes and machines over the wire protocol;
//! `status`, `logs`, `alerts`, `console`, `kv`, `sql`, `schema`, `search` and `mcp` read a store
//! beside whoever holds it; `migrate` and `search drop` change one nothing
//! holds, and `sql --write` one nothing holds or through its server;
//! `rehearse` tries a database's migrations on a copy; `kv`,
//! `jobs`, `files`, `channels`, `config`, `metrics` and `events` write
//! through the server that holds one, or a sidecar they start, and `lock` holds a key of
//! one while a command runs; `stop` ends a server and `token`
//! makes its tokens; `types` prints a program's row types from its
//! migrations and checks its statements; `agents` points AGENTS.md at the
//! installed package's skill; `backup` and `restore` keep a store; `node` and
//! `witness` run the nodes of a network. `help` lists them all, and
//! docs/guides/cli/README.md is their guide.

/// `print!` for what a command answers on stdout. It gives the command's
/// `Done`, so that `?` ends the command quietly once the reader has gone, as
/// `| head` does when it has its lines, where `print!` panics.
macro_rules! out {
    ($($arg:tt)*) => {
        $crate::asked::out(format_args!($($arg)*))
    };
}

/// `println!` as `out!` is `print!`.
macro_rules! outln {
    () => {
        $crate::asked::out(format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::asked::out(format_args!("{}\n", format_args!($($arg)*)))
    };
}

mod agents;
mod alerts;
mod args;
mod asked;
mod backup;
mod banner;
mod bucket;
mod channels;
mod client;
mod complete;
mod config;
mod connection;
mod console;
mod console_reading;
mod events;
mod exported;
mod files;
mod following;
mod frames_out;
mod help;
mod http;
mod jobs;
mod kv;
mod lines;
mod lock;
mod logs;
mod mcp;
mod mcp_writes;
mod metrics;
mod migrate;
mod names;
mod node;
mod node_config;
mod on_disk;
#[cfg(windows)]
mod own_handles;
#[cfg(windows)]
mod pipe_server;
mod reach;
mod rehearse;
mod remote;
mod search;
mod serve;
mod sql;
mod status;
mod stop;
mod token;
mod types;
mod window;
mod witness;

use std::process::ExitCode;

/// What follows a refusal when a person may have misspelt a command or a flag.
pub(crate) use tinystore::mcp::given::meant;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("status") => status::run(rest),
        Some("logs") => logs::run(rest),
        Some("alerts") => alerts::run(rest),
        Some("console") => console::run(rest),
        Some("kv") => kv::run(rest),
        Some("jobs") => jobs::run(rest),
        Some("files") => files::run(rest),
        Some("channels") => channels::run(rest),
        Some("lock") => lock::run(rest),
        Some("config") => config::run(rest),
        Some("metrics") => metrics::run(rest),
        Some("events") => events::run(rest),
        Some("sql") => sql::run(rest),
        Some("search") => search::run(rest),
        Some("serve") => serve::run(rest),
        Some("stop") => stop::run(rest),
        Some("backup") => backup::backup(rest),
        Some("restore") => backup::restore(rest),
        Some("verify") => backup::verify(rest),
        Some("mcp") => mcp::run(rest),
        Some("token") => token::run(rest),
        Some("node") => node::run(rest),
        Some("witness") => witness::run(rest),
        Some("migrate") => migrate::run(rest),
        Some("rehearse") => rehearse::run(rest),
        Some("schema") => sql::schema(rest),
        Some("types") => types::run(rest),
        Some("agents") => agents::run(rest),
        Some("completion") => complete::completion(rest),
        Some("__complete") => complete::run(rest),
        Some("version" | "--version" | "-V") => asked::exit("", outln!("tinystore {}", env!("CARGO_PKG_VERSION"))),
        None => asked::exit("", help::print()),
        Some("help" | "--help" | "-h") if rest.is_empty() => asked::exit("help", help::print()),
        Some("help" | "--help" | "-h") if rest == ["--all"] => asked::exit("help", help::print_all()),
        Some("help") if rest.contains(&"--all".to_owned()) && rest.contains(&"--json".to_owned()) => {
            asked::exit("help", out!("{}", help::json_text()))
        }
        Some("help") => {
            let name = rest.join(" ");
            match help::command(&name).or_else(|| help::command(&rest[0])) {
                Some(command) => asked::exit("help", help::print_command(command)),
                None if rest[0] == "node" => node::run(&["--help".to_owned()]),
                None if help::is_group(&rest[0]) => asked::exit("help", help::print_group(&rest[0])),
                None => asked::end(
                    "help",
                    asked::wrong(format!("no command {name}{}", meant(&rest[0], &help::first_words()))),
                ),
            }
        }
        Some(other) => {
            let refused = asked::wrong(format!("no command {other}{}", meant(other, &help::first_words())));
            asked::end("", refused)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // contract: CLI-02
    #[test]
    fn a_misspelt_command_is_told_its_nearest_and_a_word_far_from_any_none() {
        let commands = help::first_words();
        assert_eq!(meant("bakup", &commands), "; did you mean backup?");
        assert_eq!(meant("serv", &commands), "; did you mean serve?");
        assert_eq!(meant("deploy", &commands), "");
    }
}
