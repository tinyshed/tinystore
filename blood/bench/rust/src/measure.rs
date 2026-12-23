//! Timing a scene and printing its line.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Times {
    scene: String,
    began: Instant,
    calls: Mutex<Vec<u32>>,
}

/// What only some scenes say.
#[derive(Default)]
pub struct More {
    pub check: u64,
    pub file_bytes: u64,
}

impl Times {
    pub fn start(scene: &str) -> Times {
        Times { scene: scene.to_owned(), began: Instant::now(), calls: Mutex::default() }
    }

    /// Runs `call` `count` times on this thread, each one timed.
    pub fn repeat(&self, count: usize, mut call: impl FnMut(usize)) {
        let mut calls = Vec::with_capacity(count);
        for i in 0..count {
            let began = Instant::now();
            call(i);
            calls.push(began.elapsed().as_nanos() as u32);
        }
        self.calls.lock().unwrap().extend(calls);
    }

    /// Runs `call` again and again until `span` has passed.
    pub fn repeat_for(&self, span: Duration, mut call: impl FnMut()) {
        let mut calls = Vec::new();
        let ends = self.began + span;
        while Instant::now() < ends {
            let began = Instant::now();
            call();
            calls.push(began.elapsed().as_nanos() as u32);
        }
        self.calls.lock().unwrap().extend(calls);
    }

    /// `ops` is how many things were done, which may be many a call.
    pub fn print(self, ops: Option<usize>, more: More) {
        let seconds = self.began.elapsed().as_secs_f64();
        let mut calls = self.calls.into_inner().unwrap();
        calls.sort_unstable();
        let at = |share: f64| calls.get((calls.len() as f64 * share) as usize).map_or(0.0, |ns| f64::from(*ns) / 1000.0);
        let ops = ops.unwrap_or(calls.len());
        println!(
            "{{\"scene\":\"{}\",\"ops\":{ops},\"seconds\":{seconds:.4},\"per_second\":{:.0},\"p50_us\":{:.1},\
             \"p99_us\":{:.1},\"peak_kb\":{},\"rss_kb\":{},\"file_bytes\":{},\"check\":{}}}",
            self.scene,
            ops as f64 / seconds,
            at(0.5),
            at(0.99),
            status("VmHWM:"),
            status("VmRSS:"),
            more.file_bytes,
            more.check,
        );
    }
}

fn status(field: &str) -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|line| line.starts_with(field)).unwrap_or_default();
    line.split_whitespace().nth(1).and_then(|kb| kb.parse().ok()).unwrap_or(0)
}

/// A database and its WAL together.
pub fn file_bytes(dir: &Path, name: &str) -> u64 {
    let size = |name: String| std::fs::metadata(dir.join(name)).map_or(0, |found| found.len());
    size(name.to_owned()) + size(format!("{name}-wal"))
}
