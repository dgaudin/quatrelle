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
//!
//! A closed helper can still be signalled and stopped: what the task manager and an update need.
//!
//! The helper is always killed and waited for, even when an assertion fails: no process is left
//! behind. If the test process itself dies, the helper's input ends, and so does the helper.
//!
//! `harden_always` is only ever called in a helper: closed, the test process couldn't read its own
//! memory any more (`/proc/self/mem`), as the copy probe does.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::FileExt;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::harden::harden_always;

/// The variable that makes the test [`helper`] a helper: `closed` or `open`.
const PROBE: &str = "QUATRELLE_SHIELD_PROBE";
/// What the helper says once it's ready, then its process number.
const READY: &str = "shield probe ready: ";
/// How long the helper has to get ready.
const WAIT: Duration = Duration::from_secs(30);
/// Linux's capability to read any process (root has it).
const CAP_SYS_PTRACE: u32 = 19;

/// Not a test of its own: the helper the probes start. Without the variable, it does nothing.
#[test]
fn helper() {
    let Ok(mode) = std::env::var(PROBE) else { return };
    match mode.as_str() {
        "closed" => {
            let report = harden_always();
            println!("{report:?}");
            // Where no program outside can look, the helper checks itself.
            #[cfg(target_os = "macos")]
            assert!(report.all_taken(), "not every measure was taken: {report:?}");
            #[cfg(target_os = "freebsd")]
            assert_eq!(crate::harden::trace_status(), Ok(-1), "tracing isn't disabled: {report:?}");
        }
        "open" => {
            #[cfg(target_os = "freebsd")]
            assert_ne!(crate::harden::trace_status(), Ok(-1), "an open helper can't be traced");
        }
        other => panic!("{PROBE}={other}: neither closed nor open"),
    }
    // On a line of its own: the test harness may have started one.
    println!("\n{READY}{}", std::process::id());
    io::stdout().flush().expect("the helper's output");
    // Until the probe has looked and closes the helper's input, or dies.
    io::stdin().read_to_end(&mut Vec::new()).expect("the helper's input");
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

    /// Whether a program of the account can still send it a signal (`kill -0`): what stops it,
    /// and what waits for its end.
    fn can_be_signalled(&self) -> bool {
        Command::new("sh").args(["-c", "kill -0 \"$1\"", "sh"]).arg(self.pid().to_string()).status().is_ok_and(|status| status.success())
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
