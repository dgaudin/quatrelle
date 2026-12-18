// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The process probe under Windows: a closed helper can't be opened to read or write its memory,
//! nor any of its threads to be taken over; it can still be seen, waited for and stopped; and a
//! thread born after `harden` is closed by the sweep, also in a process with the debug privilege
//! on. The witness, left open, is opened.
//!
//! The probe first turns the debug privilege off in its own token: a program of the account has it
//! off (an administrator's too, until they turn it on), and while it's on, no access list holds. An
//! ssh session's token has it on: the probe says so when it turns it off.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER};
use windows_sys::Win32::System::Threading::{
    PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, PROCESS_VM_OPERATION,
    PROCESS_VM_READ, PROCESS_VM_WRITE, PROCESS_WRITE_DAC, THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME, THREAD_WRITE_DAC,
};

use super::Helper;
use crate::Report;
use crate::harden::probe::{self, SWEEP_EVERY, open_process, open_thread, threads_of};

/// What the closed helper says when every measure was taken.
const ALL_TAKEN: &str = "shield probe: every measure taken";
/// What it says when Windows keeps its extension points refused.
const REFUSED: &str = "shield probe: extension points refused";
/// What the late helper says before the threads born after `harden`.
const LATE: &str = "shield probe: born late:";
/// What the debug helper says when its token doesn't hold the debug privilege.
const NOT_HELD: &str = "shield probe: no debug privilege to turn on";
/// The exit code the probe stops a closed helper with.
const STOPPED: u32 = 77;
/// How long a stopped helper has to end.
const END: Duration = Duration::from_secs(10);

/// The rights on a closed process that nobody but SYSTEM has: its memory read, written or
/// mapped, a thread started in it, its handles copied, its access list written.
const PROCESS_REFUSED: [(u32, &str); 6] = [
    (PROCESS_VM_READ, "PROCESS_VM_READ"),
    (PROCESS_VM_WRITE, "PROCESS_VM_WRITE"),
    (PROCESS_VM_OPERATION, "PROCESS_VM_OPERATION"),
    (PROCESS_CREATE_THREAD, "PROCESS_CREATE_THREAD"),
    (PROCESS_DUP_HANDLE, "PROCESS_DUP_HANDLE"),
    (PROCESS_WRITE_DAC, "WRITE_DAC"),
];

/// The rights on a closed thread that nobody but SYSTEM has: what takes it over.
const THREAD_REFUSED: [(u32, &str); 4] = [
    (THREAD_SET_CONTEXT, "THREAD_SET_CONTEXT"),
    (THREAD_GET_CONTEXT, "THREAD_GET_CONTEXT"),
    (THREAD_SUSPEND_RESUME, "THREAD_SUSPEND_RESUME"),
    (THREAD_WRITE_DAC, "WRITE_DAC"),
];

/// In the closed helper: what it sees of itself, one line each.
pub(super) fn say_how_closed(report: &Report) {
    if report.all_taken() {
        println!("\n{ALL_TAKEN}");
    }
    match probe::extension_points_refused() {
        Ok(true) => println!("\n{REFUSED}"),
        other => println!("\nshield probe: extension points: {other:?}"),
    }
}

/// In the late helper: a thread born after `harden`, which waits for ever; the helper says its
/// number (and any other thread born meanwhile).
pub(super) fn bear_a_thread() {
    let pid = std::process::id();
    let before = threads_of(pid).expect("the helper's threads");
    let (born, started) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = born.send(());
        loop {
            std::thread::park();
        }
    });
    started.recv().expect("the late thread started");
    let after = threads_of(pid).expect("the helper's threads");
    let late: Vec<String> = after.into_iter().filter(|id| !before.contains(id)).map(|id| id.to_string()).collect();
    println!("\n{LATE} {}", late.join(" "));
}

/// In the debug helper: the debug privilege turned on before `harden`, as a program started from
/// an administrator's debugger, or over ssh, has it.
pub(super) fn turn_on_the_debug_privilege() {
    if probe::set_debug_privilege(true).expect("the debug privilege turned on").is_none() {
        println!("\n{NOT_HELD}");
    }
}

/// The probe as a program of the account: the debug privilege off in its token, once for all the
/// probes.
fn as_a_program_of_the_account() {
    static DONE: OnceLock<()> = OnceLock::new();
    DONE.get_or_init(|| match probe::set_debug_privilege(false) {
        Ok(Some(true)) => {
            eprintln!("the debug privilege was on in this test's token (an ssh session's is): turned off, as a program of the account has it")
        }
        Ok(_) => {}
        Err(why) => panic!("the debug privilege couldn't be turned off: {why}"),
    });
}

/// Whether the helper said `line`.
fn said(helper: &Helper, line: &str) -> bool {
    helper.said.iter().any(|said| said.trim() == line)
}

#[test]
fn a_closed_process_cant_be_read() {
    as_a_program_of_the_account();
    let helper = Helper::start("closed");
    let pid = helper.pid();
    for (right, name) in PROCESS_REFUSED {
        match open_process(right, pid) {
            Err(ERROR_ACCESS_DENIED) => {}
            Err(e) => panic!("opening a closed helper for {name} failed, but not as refused: Windows error {e}"),
            Ok(_) => panic!("a closed helper was opened for {name}; it said {:#?}", helper.said),
        }
    }
    let threads = threads_of(pid).expect("the helper's threads");
    let mut refused = 0usize;
    for thread in threads {
        for (right, name) in THREAD_REFUSED {
            match open_thread(right, thread) {
                Err(ERROR_ACCESS_DENIED) => refused += 1,
                // Ended since the snapshot.
                Err(ERROR_INVALID_PARAMETER) => {}
                Err(e) => panic!("opening thread {thread} of a closed helper for {name} failed, but not as refused: Windows error {e}"),
                Ok(_) => panic!("thread {thread} of a closed helper was opened for {name}; it said {:#?}", helper.said),
            }
        }
    }
    assert!(refused > 0, "no thread of the closed helper was found: {:#?}", helper.said);
    // What only the helper could see.
    assert!(said(&helper, ALL_TAKEN), "not every measure was taken: {:#?}", helper.said);
    assert!(said(&helper, REFUSED), "the extension points aren't refused: {:#?}", helper.said);
}

#[test]
fn a_closed_process_can_still_be_waited_for_and_stopped() {
    as_a_program_of_the_account();
    let mut helper = Helper::start("closed");
    let process = open_process(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, helper.pid()).unwrap_or_else(|e| {
        panic!("a closed helper couldn't be opened to be seen, waited for and stopped: Windows error {e}; it said {:#?}", helper.said)
    });
    assert_eq!(process.wait(Duration::ZERO), Ok(false), "a closed helper ended before it was stopped: {:#?}", helper.said);
    process.terminate(STOPPED).unwrap_or_else(|e| panic!("a closed helper couldn't be stopped: Windows error {e}"));
    assert_eq!(process.wait(END), Ok(true), "a stopped helper wasn't seen to end within {END:?}");
    let end = helper.child.wait().expect("the helper's end");
    assert_eq!(end.code().and_then(|code| u32::try_from(code).ok()), Some(STOPPED), "the helper ended otherwise than stopped: {end:?}");
}

/// A thread born after `harden` opens until the sweep's next pass, at most [`SWEEP_EVERY`] later,
/// then refuses.
#[test]
fn a_thread_born_later_is_closed_by_the_sweep() {
    as_a_program_of_the_account();
    let helper = Helper::start("late");
    let late: Vec<u32> = helper
        .said
        .iter()
        .find_map(|line| line.trim().strip_prefix(LATE))
        .map(|ids| ids.split_whitespace().filter_map(|id| id.parse().ok()).collect())
        .unwrap_or_default();
    assert!(!late.is_empty(), "the helper said no thread was born after harden: {:#?}", helper.said);
    let deadline = Instant::now() + SWEEP_EVERY + Duration::from_secs(5);
    for thread in late {
        let mut open_at_first = false;
        loop {
            match open_thread(THREAD_SET_CONTEXT, thread) {
                Err(ERROR_ACCESS_DENIED) => break,
                Ok(_) if Instant::now() < deadline => {
                    open_at_first = true;
                    std::thread::sleep(Duration::from_millis(250));
                }
                Ok(_) => panic!("thread {thread}, born after harden, was still open {:?} after it", SWEEP_EVERY + Duration::from_secs(5)),
                Err(e) => panic!("opening thread {thread}, born after harden, failed, but not as refused: Windows error {e}"),
            }
        }
        if !open_at_first {
            eprintln!("thread {thread}, born after harden, was closed already when the probe first looked");
        }
    }
}

/// With the debug privilege on, every thread opens to `WRITE_DAC`, a closed one too: the sweep still
/// tells a closed thread from a new one, and every measure is taken.
#[test]
fn the_sweep_holds_in_a_process_with_the_debug_privilege_on() {
    let helper = Helper::start("debug");
    if said(&helper, NOT_HELD) {
        eprintln!("this account holds no debug privilege: nothing to probe");
        return;
    }
    assert!(said(&helper, ALL_TAKEN), "not every measure was taken with the debug privilege on: {:#?}", helper.said);
}

/// The witness: the probe can open a helper that isn't closed, to read its memory, and its threads.
#[test]
fn an_open_process_can_be_read() {
    as_a_program_of_the_account();
    let mut helper = Helper::start("open");
    let pid = helper.pid();
    if let Err(e) = open_process(PROCESS_VM_READ, pid) {
        panic!("an open helper couldn't be opened to read its memory (Windows error {e}): the closed probe would prove nothing");
    }
    let threads = threads_of(pid).expect("the helper's threads");
    assert!(
        threads.iter().any(|&thread| open_thread(THREAD_SET_CONTEXT, thread).is_ok()),
        "no thread of an open helper opened for THREAD_SET_CONTEXT"
    );
    let end = helper.stop().expect("an open helper can be stopped");
    assert!(!end.success(), "an open helper ended before it was stopped: {end:?}");
}
