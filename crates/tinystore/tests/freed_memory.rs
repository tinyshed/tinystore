//! What a call frees stays with the process for the next one. In a process of
//! its own, since any large block freed beside it would do the same.

#![cfg(all(feature = "store", target_os = "linux", target_env = "gnu"))]

use tinystore::{Options, Store};

/// The page faults this thread met so far, from the tenth field of its
/// `stat`: the fields are counted from the end of the name, which may hold
/// spaces.
fn page_faults() -> u64 {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
    let (_, after_name) = stat.rsplit_once(')').unwrap();
    after_name.split_whitespace().nth(7).unwrap().parse().unwrap()
}

#[test]
fn memory_a_call_freed_is_not_asked_of_the_system_again() {
    let dir = tempfile::tempdir().unwrap();
    let _store = Store::open(dir.path(), Options { background: false, ..Options::default() }).unwrap();
    // 640 KiB, 160 pages, in blocks too small for glibc to map each on its own
    let call = || drop(std::hint::black_box((0..10).map(|_| vec![1_u8; 64 << 10]).collect::<Vec<_>>()));
    call();
    let before = page_faults();
    for _ in 0..100 {
        call();
    }
    let met = page_faults() - before;
    assert!(met < 160, "a hundred calls met {met} page faults, where the first alone meets 160");
}
