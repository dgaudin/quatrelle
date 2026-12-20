// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Closing the process to the other programs of the account as Quatrelle starts, and wiping the
//! key that seals secrets when it ends before `main` would.

use quatrelle_shield::{Measure, Report};

/// Closes the process, once `--version` and `--help` are answered. Under Linux and FreeBSD the
/// desktop portal is woken first: it learns which application the session bus connection is while
/// it can still look at the process. The report goes to the log once the log is open.
pub(crate) fn close_the_process() -> Report {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let prime = crate::desktop::appearance::portal::prime;
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let prime = || true;
    close_with(prime, quatrelle_shield::harden)
}

/// Ends the process now (`std::process::exit`), the key that seals secrets wiped first: `run`
/// wipes it once eframe's teardown is over, which an exit skips. Never called before that
/// teardown otherwise: a worker asking for a secret after the wipe waits for the end, holding
/// what it holds (the Kerberos tickets' lock), which the teardown would wait on in turn.
pub(crate) fn exit_now(code: i32) -> ! {
    quatrelle_shield::wipe_keys_at_exit();
    std::process::exit(code)
}

/// `prime` first, then `harden`; the report gets a `portal primed` measure under Linux and FreeBSD.
fn close_with(prime: impl FnOnce() -> bool, harden: impl FnOnce() -> Report) -> Report {
    let primed = prime();
    let mut report = harden();
    if cfg!(any(target_os = "linux", target_os = "freebsd")) {
        let outcome = if primed { Ok(()) } else { Err("the portal didn't answer, or there is no session bus".to_string()) };
        report.measures.push(Measure { name: "portal primed", outcome });
    }
    report
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// The portal is woken before the process is closed: closed first, it could no more be looked at.
    #[test]
    fn the_portal_is_primed_before_the_process_closes() {
        let order = RefCell::new(Vec::new());
        let report = close_with(
            || {
                order.borrow_mut().push("prime");
                true
            },
            || {
                order.borrow_mut().push("harden");
                Report { measures: Vec::new() }
            },
        );
        assert_eq!(*order.borrow(), ["prime", "harden"]);
        let primed = report.measures.iter().any(|m| m.name == "portal primed" && m.outcome.is_ok());
        assert_eq!(primed, cfg!(any(target_os = "linux", target_os = "freebsd")));
    }

    /// The process is ended only by [`exit_now`], which wipes the key first: no call of
    /// `process::exit` anywhere else in the app.
    #[test]
    fn every_exit_wipes_the_key_first() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let here = src.join("desktop").join("start").join("protect.rs");
        let exit = ["process", "exit("].join("::");
        let (mut folders, mut found, mut read) = (vec![src], Vec::new(), 0);
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("the sources").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && path != here {
                    read += 1;
                    if std::fs::read_to_string(&path).expect("a source").contains(&exit) {
                        found.push(path.display().to_string());
                    }
                }
            }
        }
        assert!(read > 50, "the sources weren't found: {read} files read");
        assert!(found.is_empty(), "the process ended without the key wiped: {found:?}");
    }
}
