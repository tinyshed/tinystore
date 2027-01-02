//! `tinystore stop`: asks the server of a directory to stop, as a client's
//! `server.stop` does, and waits until it has let go: its clients told to
//! leave, the streams running finished, `SERVE` removed and the store closed,
//! so that the directory can be opened or removed.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use crate::asked::{self, Asked, Done, Refused, failed, wrong};
use crate::{client, help};

/// How long `stop` waits for the server to let go: as long as a closing
/// server waits for its clients, and a little more.
const LETTING_GO: Duration = Duration::from_secs(15);

pub(crate) fn run(args: &[String]) -> ExitCode {
    asked::run(&help::STOP, args, stop)
}

fn stop(asked: Asked) -> Done {
    let (dir, rest) = asked.dir_needed("stop")?;
    if !rest.is_empty() {
        return Err(wrong(format!("one directory, not {} too", rest.join(" "))));
    }
    let started = Instant::now();
    let Some(found) = client::found(&dir).map_err(Refused::from)? else {
        return Err(failed(format!("no server serves {}: it has no server/SERVE", dir.display())));
    };
    if found.embedded {
        let (dir, pid) = (dir.display(), found.pid);
        return Err(failed(format!("a program holds {dir} embedded, pid {pid}; it stops when that program closes it")));
    }
    let connection = found
        .connect()
        .map_err(|why| failed(format!("server/SERVE names a server that does not answer, pid {}: {why}", found.pid)))?;
    connection.stop().map_err(Refused::from)?;
    if !let_go(&dir) {
        return Err(failed(format!(
            "the server agreed to stop but still holds {} after {} s",
            dir.display(),
            LETTING_GO.as_secs()
        )));
    }
    outln!("● {}  stopped in {:.1}s · pid {}", dir.display(), started.elapsed().as_secs_f64(), found.pid)?;
    Ok(())
}

/// Waits until `SERVE` is gone, which a server removes before it closes its
/// store, then until nothing holds the store's files.
fn let_go(dir: &Path) -> bool {
    let deadline = Instant::now() + LETTING_GO;
    while dir.join("server").join("SERVE").exists() || !files_free(dir) {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Whether the store's `LOCK` is free and, on Windows, the log the server's
/// process has open until it exits, since Windows removes no directory with a
/// file open in it.
fn files_free(dir: &Path) -> bool {
    let free = |file: &str| match std::fs::OpenOptions::new().read(true).write(true).open(dir.join(file)) {
        Ok(lock) => lock.try_lock().is_ok(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    free("LOCK") && log_closed(&dir.join("server").join("serve.log"))
}

#[cfg(windows)]
fn log_closed(log: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    // opened to share with nobody: refused while any process has it open
    match std::fs::OpenOptions::new().read(true).share_mode(0).open(log) {
        Ok(_) => true,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

#[cfg(not(windows))]
fn log_closed(_log: &Path) -> bool {
    true
}
