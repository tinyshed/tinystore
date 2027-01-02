//! The `tinystore` command as a program and a shell run it, a module a command.
//!
//! One binary holds them all: each file of `tests/` would be an executable of
//! its own, the whole library linked into it again with its symbols, and
//! sixteen of them took 3.9 GiB of `target/` where one takes 2.1. A new file
//! is a module here, never a neighbour of this directory. One command's tests
//! alone: `cargo test -p tinystore-cli --test cli kv::`.

mod agents;
mod alerts;
mod backup;
mod channels;
mod closed_pipe;
mod colours;
mod config;
mod console;
mod events;
mod files;
mod held;
mod jobs;
mod kv;
mod lock;
mod mcp;
mod metrics;
mod migrate;
mod pages;
mod schema;
mod serve;
mod sql;
mod types;
