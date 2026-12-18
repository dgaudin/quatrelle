// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Closing the process to the other programs of the account as Quatrelle starts.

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
}
