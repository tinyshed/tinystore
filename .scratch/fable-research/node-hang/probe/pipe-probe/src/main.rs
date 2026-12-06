//! A probe, never committed: writes to its stdout pipe as `tinystore serve`
//! does, answers of `answer` bytes in rooms of `room` bytes, one answer per
//! byte 'r' read on stdin, and counts every write that took nothing or less
//! than it was given, trying a zero again until bytes go.
//!
//!   pipe-probe <answer> <room> <nt|std> <spin|sleep>
//!
//! On stdin's end it prints a summary to stderr.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::windows::io::{AsHandle, AsRawHandle};
use std::sync::mpsc;
use std::time::{Duration, Instant};

type Handle = *mut c_void;

#[repr(C)]
struct IoStatusBlock {
    status: isize,
    information: usize,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
struct PipeInformation {
    read_mode: u32,
    completion_mode: u32,
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
struct PipeLocalInformation {
    named_pipe_type: u32,
    named_pipe_configuration: u32,
    maximum_instances: u32,
    current_instances: u32,
    inbound_quota: u32,
    read_data_available: u32,
    outbound_quota: u32,
    write_quota_available: u32,
    named_pipe_state: u32,
    named_pipe_end: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileType(h: Handle) -> u32;
    fn GetLastError() -> u32;
    fn GetNamedPipeInfo(h: Handle, flags: *mut u32, out: *mut u32, inb: *mut u32, max: *mut u32) -> i32;
    fn GetNamedPipeHandleStateW(
        h: Handle,
        state: *mut u32,
        instances: *mut u32,
        collect: *mut u32,
        timeout: *mut u32,
        user: *mut u16,
        user_len: u32,
    ) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationFile(h: Handle, iosb: *mut IoStatusBlock, info: *mut c_void, len: u32, class: u32) -> i32;
    fn NtWriteFile(
        h: Handle,
        event: Handle,
        apc: *mut c_void,
        apc_context: *mut c_void,
        iosb: *mut IoStatusBlock,
        buffer: *const u8,
        len: u32,
        offset: *mut i64,
        key: *mut u32,
    ) -> i32;
}

const FILE_MODE_INFORMATION: u32 = 16;
const FILE_PIPE_INFORMATION: u32 = 23;
const FILE_PIPE_LOCAL_INFORMATION: u32 = 24;
const STATUS_PENDING: i32 = 0x103;
/// What the IOSB holds before the call: a status and a count no call returns.
const SENTINEL_STATUS: isize = 0x7777_0000;
const SENTINEL_INFORMATION: usize = 0xDEAD_BEEF;

fn query<T: Default>(h: Handle, class: u32) -> Result<T, i32> {
    let mut info = T::default();
    let mut iosb = IoStatusBlock { status: 0, information: 0 };
    let status = unsafe {
        NtQueryInformationFile(h, &mut iosb, (&raw mut info).cast(), size_of::<T>() as u32, class)
    };
    if status < 0 { Err(status) } else { Ok(info) }
}

fn mode(h: Handle) -> Result<u32, i32> {
    query::<u32>(h, FILE_MODE_INFORMATION)
}

fn local(h: Handle) -> Result<PipeLocalInformation, i32> {
    query(h, FILE_PIPE_LOCAL_INFORMATION)
}

fn describe(h: Handle) -> String {
    let kind = unsafe { GetFileType(h) };
    let (mut flags, mut out, mut inb, mut max) = (0, 0, 0, 0);
    let info = unsafe { GetNamedPipeInfo(h, &mut flags, &mut out, &mut inb, &mut max) };
    let info = if info != 0 {
        format!("flags={flags:#x} out={out} in={inb} max={max}")
    } else {
        format!("GetNamedPipeInfo failed {}", unsafe { GetLastError() })
    };
    let mut state = 0;
    let got = unsafe {
        GetNamedPipeHandleStateW(h, &mut state, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0)
    };
    let state = if got != 0 { format!("state={state:#x}") } else { format!("GetNamedPipeHandleStateW failed {}", unsafe { GetLastError() }) };
    let file_mode = match mode(h) {
        Ok(m) => format!("FileMode={m:#x} (sync_alert={} sync_nonalert={})", m & 0x10 != 0, m & 0x20 != 0),
        Err(s) => format!("FileMode failed {s:#x}"),
    };
    let pipe = match query::<PipeInformation>(h, FILE_PIPE_INFORMATION) {
        Ok(p) => format!("{p:?}"),
        Err(s) => format!("FilePipeInformation failed {s:#x}"),
    };
    let local = match local(h) {
        Ok(l) => format!("{l:?}"),
        Err(s) => format!("FilePipeLocalInformation failed {s:#x}"),
    };
    format!("type={kind} {info} {state} {file_mode} {pipe} {local}")
}

/// One write: (NTSTATUS returned, IOSB status, IOSB information).
fn nt_write(h: Handle, bytes: &[u8]) -> (i32, isize, usize) {
    let mut iosb = IoStatusBlock { status: SENTINEL_STATUS, information: SENTINEL_INFORMATION };
    let status = unsafe {
        NtWriteFile(h, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut iosb, bytes.as_ptr(), bytes.len() as u32, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (status, iosb.status, iosb.information)
}

#[derive(Default)]
struct Counts {
    writes: u64,
    full: u64,
    short: u64,
    short_samples: Vec<String>,
    zeros: u64,
    zero_samples: Vec<String>,
    tries_max: u64,
    wait_max: Duration,
    wait_total: Duration,
    tries_hist: [u64; 8],
    odd_status: u64,
    odd_samples: Vec<String>,
    iosb_unwritten: u64,
}

/// Where a write sits: the answer, its room, the answer's bytes before the room.
#[derive(Clone, Copy)]
struct At {
    round: u64,
    room: usize,
    sent: usize,
}

/// Writes `bytes` whole with `write` called by hand, counting what each call took.
fn write_counted(h: usize, file: &mut std::fs::File, bytes: &[u8], counts: &mut Counts, nt: bool, spin: bool, at: At) {
    let h = h as Handle;
    let At { round: rounds, room: room_index, sent } = at;
    let len = bytes.len();
    let mut written = 0;
    while written < len {
        counts.writes += 1;
        let asked = len - written;
        let taken = if nt {
            let (status, iosb_status, info) = nt_write(h, &bytes[written..]);
            if info == SENTINEL_INFORMATION || iosb_status == SENTINEL_STATUS {
                counts.iosb_unwritten += 1;
            }
            if status != 0 {
                counts.odd_status += 1;
                if counts.odd_samples.len() < 10 {
                    counts.odd_samples.push(format!("round {rounds} room {room_index} asked {asked}: status {status:#x} iosb {iosb_status:#x}/{info:#x}"));
                }
            }
            if status < 0 || status == STATUS_PENDING {
                let _ = writeln!(std::io::stderr(), "probe {}: write failed {status:#x} iosb {iosb_status:#x}/{info:#x}", std::process::id());
                std::process::exit(3);
            }
            if info == SENTINEL_INFORMATION { 0 } else { info }
        } else {
            match file.write(&bytes[written..]) {
                Ok(n) => n,
                Err(e) => {
                    let _ = writeln!(std::io::stderr(), "probe {}: write failed {e:?}", std::process::id());
                    std::process::exit(3);
                }
            }
        };
        if taken == asked {
            counts.full += 1;
            written += taken;
            continue;
        }
        if taken > 0 {
            counts.short += 1;
            if counts.short_samples.len() < 10 {
                counts.short_samples.push(format!("round {rounds} room {room_index} asked {asked} took {taken} at {:?}", local(h).ok().map(|l| (l.write_quota_available, l.read_data_available))));
            }
            written += taken;
            continue;
        }
        // nothing taken: try again until bytes go
        counts.zeros += 1;
        let state = local(h).ok();
        let zero_at = Instant::now();
        let mut tries = 0u64;
        let mut pause = Duration::from_micros(50);
        let took = loop {
            tries += 1;
            if spin {
                std::thread::yield_now();
            } else {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(10));
            }
            counts.writes += 1;
            let n = if nt {
                let (status, _, info) = nt_write(h, &bytes[written..]);
                if status < 0 {
                    let _ = writeln!(std::io::stderr(), "probe {}: retry failed {status:#x}", std::process::id());
                    std::process::exit(3);
                }
                if info == SENTINEL_INFORMATION { 0 } else { info }
            } else {
                file.write(&bytes[written..]).unwrap()
            };
            if n > 0 {
                break n;
            }
            if zero_at.elapsed() > Duration::from_secs(20) {
                let _ = writeln!(std::io::stderr(), "probe {}: a zero never went, {tries} tries", std::process::id());
                std::process::exit(4);
            }
        };
        let waited = zero_at.elapsed();
        counts.tries_max = counts.tries_max.max(tries);
        counts.wait_max = counts.wait_max.max(waited);
        counts.wait_total += waited;
        counts.tries_hist[(64 - tries.leading_zeros() as usize).min(7)] += 1;
        if counts.zero_samples.len() < 12 {
            let after = local(h).ok();
            counts.zero_samples.push(format!(
                "round {rounds} room {room_index} of answer at {sent}+{written}, asked {asked}, then {took} after {tries} tries in {waited:?}; quota/avail/state at zero {:?}, after {:?}",
                state.map(|l| (l.write_quota_available, l.read_data_available, l.named_pipe_state)),
                after.map(|l| (l.write_quota_available, l.read_data_available)),
            ));
        }
        written += took;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let answer: usize = args.get(1).map_or(3_000_069, |a| a.parse().unwrap());
    let room: usize = args.get(2).map_or(256 << 10, |a| a.parse().unwrap());
    let nt = args.get(3).is_none_or(|a| a == "nt");
    let spin = args.get(4).is_none_or(|a| a == "spin");
    let small = std::env::var("PROBE_SMALL").is_ok_and(|v| v == "1");
    let threads = std::env::var("PROBE_THREADS").is_ok_and(|v| v == "spawn");

    let stdout = std::io::stdout().as_handle().try_clone_to_owned().unwrap();
    let mut file = std::fs::File::from(stdout);
    let h = file.as_raw_handle() as usize;
    let began = Instant::now();
    let _ = writeln!(std::io::stderr(), "probe {} start (small {small}, threads {threads}): {}", std::process::id(), describe(h as Handle));

    // stdin is read on a thread of its own, as tokio's stdin does
    let (tx, rx) = mpsc::channel::<u8>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'r' && tx.send(b).is_err() {
                            return;
                        }
                    }
                }
            }
        }
    });

    let mut counts = Counts::default();
    let mut global: u64 = 0;
    let mut chunk = vec![0u8; room];
    let mut rounds = 0u64;
    while rx.recv().is_ok() {
        rounds += 1;
        let mut sent = 0;
        let mut room_index = 0;
        while sent < answer {
            let len = room.min(answer - sent);
            for (i, b) in chunk[..len].iter_mut().enumerate() {
                *b = ((global + i as u64) % 251) as u8;
            }
            let pieces: Vec<&[u8]> = if small && len > 16 { vec![&chunk[..16], &chunk[16..len]] } else { vec![&chunk[..len]] };
            let at = At { round: rounds, room: room_index, sent };
            for piece in pieces {
                if threads {
                    std::thread::scope(|scope| {
                        scope.spawn(|| write_counted(h, &mut file, piece, &mut counts, nt, spin, at));
                    });
                } else {
                    write_counted(h, &mut file, piece, &mut counts, nt, spin, at);
                }
            }
            global += len as u64;
            sent += len;
            room_index += 1;
        }
    }
    let h = h as Handle;
    let _ = writeln!(
        std::io::stderr(),
        "probe {} done after {rounds} answers in {:?}: writes {} full {} short {} zeros {} (tries max {} hist(log2) {:?}, wait max {:?} mean {:?}) odd statuses {} iosb unwritten {}",
        std::process::id(),
        began.elapsed(),
        counts.writes,
        counts.full,
        counts.short,
        counts.zeros,
        counts.tries_max,
        counts.tries_hist,
        counts.wait_max,
        if counts.zeros > 0 { counts.wait_total / counts.zeros as u32 } else { Duration::ZERO },
        counts.odd_status,
        counts.iosb_unwritten,
    );
    for s in counts.zero_samples.iter().chain(&counts.short_samples).chain(&counts.odd_samples) {
        let _ = writeln!(std::io::stderr(), "probe {}:   {s}", std::process::id());
    }
    let _ = writeln!(std::io::stderr(), "probe {} end: {}", std::process::id(), describe(h));
}
