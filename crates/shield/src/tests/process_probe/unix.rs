// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The process probe under Unix: a closed helper's memory can't be opened through `/proc` (Linux),
//! the witness's can; and either can still be signalled and stopped.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;

use super::Helper;

/// Linux's capability to read any process (root has it).
const CAP_SYS_PTRACE: u32 = 19;

impl Helper {
    /// Whether a program of the account can still send it a signal (`kill -0`): what stops it,
    /// and what waits for its end.
    fn can_be_signalled(&self) -> bool {
        Command::new("sh").args(["-c", "kill -0 \"$1\"", "sh"]).arg(self.pid().to_string()).status().is_ok_and(|status| status.success())
    }
}

/// Opens the helper's memory, as a spy of the account would (Linux).
fn open_memory(pid: u32) -> io::Result<File> {
    File::open(format!("/proc/{pid}/mem"))
}

/// Reads a few bytes of the helper's first readable zone through its memory: how many.
fn read_some(pid: u32, mem: &File) -> io::Result<usize> {
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps"))?;
    let start = maps
        .lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            let (range, perms) = (fields.next()?, fields.next()?);
            let name = fields.nth(3).unwrap_or("");
            if !perms.starts_with('r') || name.starts_with("[vvar") || name == "[vsyscall]" {
                return None;
            }
            u64::from_str_radix(range.split_once('-')?.0, 16).ok()
        })
        .ok_or_else(|| io::Error::other("the helper has no readable zone"))?;
    mem.read_at(&mut [0u8; 16], start)
}

/// Yama's `ptrace_scope`, 0 without Yama. From 2, not even an open process can be read by the
/// account.
fn ptrace_scope() -> u8 {
    std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope").ok().and_then(|scope| scope.trim().parse().ok()).unwrap_or(0)
}

/// Whether this process may read any process (`CAP_SYS_PTRACE`: root): then a closed helper
/// proves nothing.
fn reads_any_process() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let caps = status.lines().find_map(|line| line.strip_prefix("CapEff:")).and_then(|caps| u64::from_str_radix(caps.trim(), 16).ok());
    caps.is_some_and(|caps| caps & (1 << CAP_SYS_PTRACE) != 0)
}

#[test]
fn a_closed_process_cant_be_read() {
    let mut helper = Helper::start("closed");
    if cfg!(target_os = "linux") {
        let pid = helper.pid();
        match open_memory(pid) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
            Err(e) => panic!("opening a closed helper's memory failed, but not as refused: {e}"),
            Ok(_) if reads_any_process() => eprintln!("this test may read any process (CAP_SYS_PTRACE): the probe proves nothing here"),
            Ok(mem) => panic!("a closed helper's memory was opened (reading it: {:?}); it said {:#?}", read_some(pid, &mem), helper.said),
        }
    }
    assert!(helper.can_be_signalled(), "a closed helper can't be signalled any more: {:#?}", helper.said);
    let end = helper.stop().expect("a closed helper can be stopped");
    assert_eq!(end.signal(), Some(libc::SIGKILL), "a closed helper ended before it was stopped: {end:?}");
}

/// The witness: the probe can read a helper that isn't closed.
#[test]
fn an_open_process_can_be_read() {
    let mut helper = Helper::start("open");
    if cfg!(target_os = "linux") {
        let pid = helper.pid();
        let scope = ptrace_scope();
        match open_memory(pid) {
            Ok(mem) => {
                let read = read_some(pid, &mem);
                assert!(matches!(read, Ok(n) if n > 0), "an open helper's memory was opened but not read: {read:?}");
            }
            Err(e) if scope >= 2 => {
                eprintln!("ptrace_scope is {scope}: even an open process can't be read by the account ({e}), so the witness proves nothing here")
            }
            Err(e) => panic!("an open helper's memory couldn't be opened ({e}; ptrace_scope {scope}): the closed probe would prove nothing"),
        }
    }
    assert!(helper.can_be_signalled(), "an open helper can't be signalled");
    let end = helper.stop().expect("an open helper can be stopped");
    assert_eq!(end.signal(), Some(libc::SIGKILL), "an open helper ended before it was stopped: {end:?}");
}
