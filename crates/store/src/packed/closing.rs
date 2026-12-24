// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A data file another Quatrelle has open, as this one starts: its window closed a moment ago, the threads of
//! its accounts finishing what they write. It's waited for, the time that takes at most, rather than said to be
//! open in another copy.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use redb::{Database, DatabaseError};

/// Until when a data file already open is waited for.
static UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// From now on and `within`, another Quatrelle may be closing.
pub(crate) fn may_be_closing(within: Duration) {
    *UNTIL.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now().checked_add(within);
}

/// The data file at `path` opened, waited for while another Quatrelle may be closing.
pub(super) fn open(path: &Path) -> std::result::Result<Database, DatabaseError> {
    loop {
        match super::open_file(path) {
            Err(DatabaseError::DatabaseAlreadyOpen) => {
                let until = *UNTIL.lock().unwrap_or_else(PoisonError::into_inner);
                if until.is_none_or(|until| Instant::now() >= until) {
                    return Err(DatabaseError::DatabaseAlreadyOpen);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            r => return r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quatrelle started again just as it was closed: the data files the first is about to let go of open once
    /// it has. One it keeps is said to be open in another copy, as before.
    #[test]
    fn a_data_file_being_let_go_of_is_waited_for() {
        let dir = std::env::temp_dir().join(format!("quatrelle-closing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a1.qdata");
        let first = open(&path).unwrap();
        assert!(matches!(open(&path), Err(DatabaseError::DatabaseAlreadyOpen)), "not waited for unless asked");
        may_be_closing(Duration::from_secs(20));
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(first);
        });
        let second = open(&path).expect("let go of, it opens");
        closing.join().unwrap();
        may_be_closing(Duration::from_millis(100));
        assert!(matches!(open(&path), Err(DatabaseError::DatabaseAlreadyOpen)), "one kept open isn't waited for for ever");
        drop(second);
        let _ = std::fs::remove_dir_all(dir);
    }
}
