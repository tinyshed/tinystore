//! `tinystore alerts`: where the program's alerts stand, read beside whoever
//! holds the store.
//!
//! ```text
//! lms-slow    firing   since 14:05:00   checked 12s ago   for 5m → notices
//! disk-low    clear                     checked 12s ago   → notices   its last check failed: disk: timed out
//! old-rule    firing   since 19 Dec     checked 3d ago    → notices   no program checks it, due 3d ago
//! ```

use std::path::Path;
use std::process::ExitCode;

use nu_ansi_term::{Color, Style};
use serde_json::Value;
use tinystore::Store;
use tinystore::jobs::{AlertState, Standing};
use tinystore::mcp::jobs::{alert_json, alerts, fires, unchecked};

use crate::asked::{self, Asked, Done, Refused, wrong};
use crate::lines::{Terminal, paint};
use crate::{help, window};

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::ALERTS, args, show)
}

fn show(asked: Asked) -> Done {
    let (dir, rest) = asked.dir_or_here(0)?;
    if !rest.is_empty() {
        return Err(wrong(format!("one directory, not {} too", rest.join(" "))));
    }
    asked::existing(&dir)?;
    let standing = of(&dir)?;
    if asked.has("--json") {
        return outln!("{}", Value::Array(standing.iter().map(alert_json).collect()));
    }
    if standing.is_empty() {
        return outln!("no alert is kept in {}: a program opens one with store.alert", dir.display());
    }
    out!("{}", rows(&standing, Terminal::of_stdout().colours()))
}

/// The alerts of the store in `dir`, by name.
pub(crate) fn of(dir: &Path) -> Result<Vec<Standing>, asked::Refused> {
    let store = Store::open_beside(dir).map_err(Refused::from)?;
    alerts(&store).map_err(Refused::from)
}

/// What `status` says of the alerts in a line: which fire, how many checks
/// fail and how many no program runs; none for a store that keeps none.
pub(crate) fn summed(standing: &[Standing]) -> Option<String> {
    if standing.is_empty() {
        return None;
    }
    let firing: Vec<&str> = standing.iter().filter(|alert| fires(alert)).map(|alert| alert.name.as_str()).collect();
    let mut said = vec![match firing.len() {
        0 => "none fires".to_owned(),
        count => format!("{count} firing: {}", firing.join(", ")),
    }];
    let left = standing.iter().filter(|alert| unchecked(alert)).count();
    let failing = standing.iter().filter(|alert| alert.status.error.is_some() && !unchecked(alert)).count();
    if failing > 0 {
        said.push(format!("{failing} whose check fails"));
    }
    if left > 0 {
        said.push(format!("{left} no program checks"));
    }
    Some(said.join(" · "))
}

/// A line an alert, their columns lined up.
fn rows(standing: &[Standing], colours: bool) -> String {
    let columns: Vec<[String; 4]> = standing.iter().map(columns_of).collect();
    let widths: [usize; 4] =
        std::array::from_fn(|at| columns.iter().map(|row| row[at].chars().count()).max().unwrap_or(0));
    let mut text = String::new();
    for (alert, [name, state, since, checked]) in standing.iter().zip(&columns) {
        let padded = |text: &str, at: usize| format!("{text:<width$}", width = widths[at]);
        let style = match alert.status.state {
            _ if unchecked(alert) => Style::new().dimmed(),
            AlertState::Firing => Color::Red.bold(),
            AlertState::Pending => Color::Yellow.normal(),
            _ => Color::Green.normal(),
        };
        let mut row = format!("{}  {}", padded(name, 0), paint(colours, style, padded(state, 1)));
        if widths[2] > 0 {
            row.push_str(&format!("  {}", padded(since, 2)));
        }
        row.push_str(&format!("  {}  {}", padded(checked, 3), told_of(alert)));
        if let Some(why) = trouble_of(alert) {
            row.push_str(&format!("  {}", paint(colours, Color::Red.normal(), &why)));
        }
        text.push_str(row.trim_end());
        text.push('\n');
    }
    text
}

fn columns_of(alert: &Standing) -> [String; 4] {
    let status = &alert.status;
    [
        alert.name.clone(),
        status.state.as_str().to_owned(),
        status.since.map_or_else(String::new, |since| {
            // the second a check began in tells enough of a condition checked by the minute
            format!("since {}", window::clock(window::whole_second(since), !window::today(since)))
        }),
        status.checked_at.map_or_else(|| "not checked yet".to_owned(), |at| format!("checked {}", window::ago(at))),
    ]
}

/// How long the condition holds before the alert tells its queue, and which.
fn told_of(alert: &Standing) -> String {
    match alert.held_for.is_zero() {
        true => format!("→ {}", alert.notify),
        false => format!("for {} → {}", window::span_text(alert.held_for), alert.notify),
    }
}

fn trouble_of(alert: &Standing) -> Option<String> {
    if unchecked(alert) {
        return Some(format!("no program checks it, due {}", window::ago(alert.status.next)));
    }
    alert.status.error.as_ref().map(|error| format!("its last check failed: {}", error.lines().next().unwrap_or(error)))
}
