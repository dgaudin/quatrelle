// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Closing the process under Linux, FreeBSD and macOS: one system call for each measure, its
//! failure told by `errno`.
//!
//! * Linux, `not dumpable`: `prctl(PR_SET_DUMPABLE, 0)`. A program of the account can't attach to
//!   the process (`ptrace`) nor open `/proc/<pid>/mem` any more: it would need `CAP_SYS_PTRACE`,
//!   root's. The kernel makes no core dump of it. It holds for every thread of the process, and goes
//!   back to 1 in a program the process starts (`execve`): ffmpeg, the browser and the other tools
//!   aren't touched.
//! * FreeBSD, `trace disabled`: `procctl(P_PID, <the process>, PROC_TRACE_CTL,
//!   PROC_TRACE_CTL_DISABLE)`, the same effect, also undone by `execve`.
//! * macOS, `no core`: `setrlimit(RLIMIT_CORE, 0)`, and `deny attach`: `ptrace(PT_DENY_ATTACH)`, no
//!   debugger from now on. A process already being debugged exits there instead (`ENOTSUP`); only a
//!   release build takes the measures. The real protection is the hardened runtime of an app signed
//!   without `get-task-allow`, for the day there's a macOS release.

use super::Measure;

#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "macos"))]
use std::io;

#[cfg(target_os = "linux")]
pub(super) fn measures() -> Vec<Measure> {
    vec![not_dumpable()]
}

#[cfg(target_os = "freebsd")]
pub(super) fn measures() -> Vec<Measure> {
    vec![trace_disabled()]
}

#[cfg(target_os = "macos")]
pub(super) fn measures() -> Vec<Measure> {
    vec![no_core(), deny_attach()]
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "macos")))]
pub(super) fn measures() -> Vec<Measure> {
    vec![super::nothing_on_this_system()]
}

/// A system call's result: taken on 0, otherwise failed with `errno`, read at once.
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "macos"))]
fn outcome(code: libc::c_int) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(io::Error::last_os_error().to_string()) }
}

#[cfg(target_os = "linux")]
fn not_dumpable() -> Measure {
    let zero: libc::c_ulong = 0;
    // SAFETY: `PR_SET_DUMPABLE` changes a flag of the process and reads no memory of it. The C
    // wrapper is variadic and reads four `unsigned long` after the option (glibc and musl alike):
    // all four are given, as `c_ulong`, the first one the new value, 0. It returns 0, or -1 with
    // `errno` set.
    let done = unsafe { libc::prctl(libc::PR_SET_DUMPABLE, zero, zero, zero, zero) };
    Measure { name: "not dumpable", outcome: outcome(done) }
}

/// This process, for `procctl`: its own number, which names it on every FreeBSD, rather than 0
/// for "the calling process".
#[cfg(target_os = "freebsd")]
fn this_process() -> libc::id_t {
    libc::id_t::from(std::process::id())
}

#[cfg(target_os = "freebsd")]
fn trace_disabled() -> Measure {
    let mut disable: libc::c_int = libc::PROC_TRACE_CTL_DISABLE;
    // SAFETY: for `PROC_TRACE_CTL`, `procctl` reads one `int` through `data`: `disable` is an
    // `int` on this stack, alive for the whole call, and not kept after it. `P_PID` with this
    // process's own number changes only this process. It returns 0, or -1 with `errno` set.
    let done = unsafe { libc::procctl(libc::P_PID, this_process(), libc::PROC_TRACE_CTL, (&raw mut disable).cast()) };
    Measure { name: "trace disabled", outcome: outcome(done) }
}

/// Whether this process can be traced (FreeBSD's `PROC_TRACE_STATUS`): -1 if tracing is disabled,
/// 0 if it isn't and nothing traces it, otherwise the tracer's process number.
#[cfg(all(test, target_os = "freebsd"))]
pub(crate) fn trace_status() -> Result<libc::c_int, String> {
    let mut status: libc::c_int = 0;
    // SAFETY: for `PROC_TRACE_STATUS`, `procctl` writes one `int` through `data`: `status` is an
    // `int` on this stack, alive for the whole call, and not kept after it. It returns 0, or -1
    // with `errno` set.
    let done = unsafe { libc::procctl(libc::P_PID, this_process(), libc::PROC_TRACE_STATUS, (&raw mut status).cast()) };
    outcome(done).map(|()| status)
}

#[cfg(target_os = "macos")]
fn no_core() -> Measure {
    // The hard limit too: nothing in the process can raise it again.
    let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `setrlimit` reads one `rlimit` through its pointer: `none` lives on this stack for
    // the whole call, and isn't kept after it. It returns 0, or -1 with `errno` set.
    let done = unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const none) };
    Measure { name: "no core", outcome: outcome(done) }
}

#[cfg(target_os = "macos")]
fn deny_attach() -> Measure {
    // SAFETY: `PT_DENY_ATTACH` sets a flag of the calling process; its other arguments are
    // ignored (0, null, 0), and no memory is read or written through them. It returns 0, or -1
    // with `errno` set.
    let done = unsafe { libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0) };
    Measure { name: "deny attach", outcome: outcome(done) }
}
