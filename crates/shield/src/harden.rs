// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Closing the process to the other programs of the account: [`harden`].
//!
//! Called at the very start of `main`, before the keychain is read and before the first thread.
//! Each measure is tried, and none is fatal: a measure that fails is in the [`Report`], which the
//! application writes to its log once the log is open, and it goes on.
//!
//! A debug build skips them all and says so, for gdb, lldb, strace and Visual Studio's debugger to
//! work during development. A release build always takes them: nothing (no variable, no option)
//! turns them off, since a spy would use it first.

/// What one measure did: its name, and whether it was taken (or why not).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measure {
    pub name: &'static str,
    pub outcome: Result<(), String>,
}

/// The measures [`harden`] took, each taken or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub measures: Vec<Measure>,
}

impl Report {
    /// One line in the log for each measure: `info` if it was taken, `warn` if it failed.
    pub fn log(&self) {
        if self.measures.is_empty() {
            log::warn!("shield: no measure closes the process");
        }
        for measure in &self.measures {
            match &measure.outcome {
                Ok(()) => log::info!("shield: {}: ok", measure.name),
                Err(why) => log::warn!("shield: {}: failed ({why})", measure.name),
            }
        }
    }

    /// Whether every measure was taken; never for a report without any.
    pub fn all_taken(&self) -> bool {
        !self.measures.is_empty() && self.measures.iter().all(|measure| measure.outcome.is_ok())
    }
}

/// Closes the process to the other programs of the account, as far as the system allows. In a
/// debug build: a single measure, skipped.
#[must_use = "the report goes to the log, once it's open"]
pub fn harden() -> Report {
    if cfg!(debug_assertions) {
        return Report { measures: vec![Measure { name: "harden", outcome: Err("skipped: debug build".to_string()) }] };
    }
    harden_always()
}

/// What [`harden`] does in a release build, also in a debug one: for the probes, which call it
/// only in a helper process (closed, the test process couldn't read its own memory any more).
pub(crate) fn harden_always() -> Report {
    Report { measures: measures() }
}

#[cfg(unix)]
mod unix;

#[cfg(unix)]
use unix::measures;
#[cfg(all(test, target_os = "freebsd"))]
pub(crate) use unix::trace_status;

/// Windows comes next (its own module): for now, nothing closes the process.
#[cfg(windows)]
fn measures() -> Vec<Measure> {
    vec![Measure { name: "harden", outcome: Err("not yet under Windows".to_string()) }]
}

#[cfg(not(any(unix, windows)))]
fn measures() -> Vec<Measure> {
    vec![nothing_on_this_system()]
}

/// The measure of a system where nothing closes the process.
#[cfg(not(any(windows, target_os = "linux", target_os = "freebsd", target_os = "macos")))]
fn nothing_on_this_system() -> Measure {
    Measure { name: "harden", outcome: Err("nothing closes the process on this system".to_string()) }
}
