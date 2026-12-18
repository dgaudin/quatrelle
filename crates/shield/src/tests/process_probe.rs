// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The process probe: a closed process can't be read by another program of the account. A probe
//! starts its own test executable again, as a helper (`QUATRELLE_SHIELD_PROBE` says it's one, and
//! whether it closes itself), which says it's ready and waits for its input to end. The probe then
//! tries to read the helper's memory by its process number, as a spy of the account would:
//! * Linux: opening `/proc/<pid>/mem` is refused. The witness, the same helper left open, is read:
//!   a probe that couldn't read anything would prove nothing.
//! * FreeBSD: the helper checks itself that tracing is disabled (`PROC_TRACE_STATUS` is -1).
//! * macOS: the helper checks that every measure was taken.
//! * Windows: `OpenProcess(PROCESS_VM_READ)` is refused, and so is `OpenThread(THREAD_SET_CONTEXT)`
//!   on each of the helper's threads; the witness, left open, is opened. The helper says whether
//!   every measure was taken and whether Windows keeps its extension points refused, which only it
//!   can see. A thread born after `harden` is closed by the sweep.
//!
//! A closed helper can still be signalled (Unix), seen and waited for (Windows), and stopped: what
//! the Task Manager and an update need.
//!
//! The helper is always killed and waited for, even when an assertion fails: no process is left
//! behind. If the test process itself dies, the helper's input ends, and so does the helper.
//!
//! `harden_always` is only ever called in a helper: closed, the test process couldn't read its own
//! memory any more (`/proc/self/mem`), as the copy probe does.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::harden::harden_always;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

/// The variable that makes the test [`helper`] a helper: `closed` or `open`, or under Windows
/// `late` (closed, then a thread born after `harden`).
const PROBE: &str = "QUATRELLE_SHIELD_PROBE";
/// What the helper says once it's ready, then its process number.
const READY: &str = "shield probe ready: ";
/// How long the helper has to get ready.
const WAIT: Duration = Duration::from_secs(30);

/// Not a test of its own: the helper the probes start. Without the variable, it does nothing.
#[test]
fn helper() {
    let Ok(mode) = std::env::var(PROBE) else { return };
    match mode.as_str() {
        "closed" => close(),
        #[cfg(windows)]
        "late" => {
            close();
            windows::bear_a_thread();
        }
        #[cfg(windows)]
        "debug" => {
            windows::turn_on_the_debug_privilege();
            close();
        }
        "open" => {
            #[cfg(target_os = "freebsd")]
            assert_ne!(crate::harden::trace_status(), Ok(-1), "an open helper can't be traced");
        }
        other => panic!("{PROBE}={other}: not a mode of the helper"),
    }
    // On a line of its own: the test harness may have started one.
    println!("\n{READY}{}", std::process::id());
    io::stdout().flush().expect("the helper's output");
    // Until the probe has looked and closes the helper's input, or dies.
    io::stdin().read_to_end(&mut Vec::new()).expect("the helper's input");
}

/// The helper closes itself, and says how.
fn close() {
    let report = harden_always();
    println!("{report:?}");
    // Where no program outside can look, the helper checks itself (macOS, FreeBSD), or says what
    // it sees, for the probe to judge once it has looked itself (Windows).
    #[cfg(target_os = "macos")]
    assert!(report.all_taken(), "not every measure was taken: {report:?}");
    #[cfg(target_os = "freebsd")]
    assert_eq!(crate::harden::trace_status(), Ok(-1), "tracing isn't disabled: {report:?}");
    #[cfg(windows)]
    windows::say_how_closed(&report);
}

/// A helper a probe started: killed and waited for when dropped, however the probe ends.
struct Helper {
    child: Child,
    input: Option<ChildStdin>,
    /// What it said, its output and its errors, line by line.
    lines: Receiver<String>,
    /// What it said before it was ready.
    said: Vec<String>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        // Its input closed, the helper ends by itself; killed, it ends anyway.
        drop(self.input.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    /// Starts a helper, `closed` or `open`, and waits until it's ready.
    fn start(mode: &str) -> Helper {
        let exe = std::env::current_exe().expect("the test executable");
        let child = Command::new(exe)
            .args(["--exact", "tests::process_probe::helper", "--test-threads=1", "--nocapture"])
            .env(PROBE, mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the helper starts");
        let (tell, lines) = mpsc::channel();
        // The guard first: from here on, the helper is killed whatever happens.
        let mut helper = Helper { child, input: None, lines, said: Vec::new() };
        helper.input = helper.child.stdin.take();
        if let Some(out) = helper.child.stdout.take() {
            forward(out, tell.clone());
        }
        if let Some(err) = helper.child.stderr.take() {
            forward(err, tell);
        }
        let deadline = Instant::now() + WAIT;
        loop {
            match helper.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(line) => {
                    if let Some((_, pid)) = line.split_once(READY) {
                        assert_eq!(pid.trim().parse::<u32>().ok(), Some(helper.pid()), "another process is ready: {line}");
                        return helper;
                    }
                    helper.said.push(line);
                }
                Err(RecvTimeoutError::Timeout) => panic!("the {mode} helper wasn't ready within {WAIT:?}; it said {:#?}", helper.said),
                Err(RecvTimeoutError::Disconnected) => panic!("the {mode} helper ended before it was ready; it said {:#?}", helper.said),
            }
        }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Kills the helper, and waits for its end.
    fn stop(&mut self) -> io::Result<ExitStatus> {
        self.child.kill()?;
        self.child.wait()
    }
}

/// Sends what `from` says to `to`, line by line, until it ends.
fn forward(from: impl Read + Send + 'static, to: Sender<String>) {
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines() {
            let Ok(line) = line else { break };
            if to.send(line).is_err() {
                break;
            }
        }
    });
}
