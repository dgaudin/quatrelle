// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: commands against the sample mailbox and scripted network events.

use quatrelle_model::{Event, Flag, FolderRole, Job, Op, SyncStatus};
use quatrelle_store::Store;
use serde_json::{Value, json};

use crate::session::{ListFilter, Row, SearchScope, View};
use crate::{CmdError, Session, sample};
use quatrelle_model::{EmailAddress, MessageKey, Summary};

pub(crate) const NOW: i64 = 1_791_979_200;

/// The test folders' names given so far in this run, each with the test it's for (its thread's
/// name).
static TAKEN: std::sync::Mutex<std::collections::BTreeMap<String, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// A test's own folder, emptied. Each name for one test: two tests sharing a folder, side by side,
/// would wipe each other's store as they go. A test may take its own again (a loop of cases).
pub(crate) fn temp(name: &str) -> Store {
    let test = std::thread::current().name().unwrap_or_default().to_string();
    let owner = TAKEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(name.to_string()).or_insert_with(|| test.clone()).clone();
    assert_eq!(owner, test, "the test folder `{name}` is another test's already: give this one a name of its own");
    let dir = std::env::temp_dir().join(format!("quatrelle-engine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Store::open(dir).unwrap()
}

pub(crate) fn sample_session(name: &str) -> Session {
    let store = temp(name);
    assert!(sample::seed_if_empty(&store, NOW).unwrap());
    assert!(!sample::seed_if_empty(&store, NOW).unwrap());
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(s.take_jobs().is_empty(), "local accounts start no workers");
    s
}

pub(crate) fn done(s: Session) {
    if let Some(st) = &s.store {
        let _ = std::fs::remove_dir_all(st.root());
    }
}

fn key_of(s: &Session, subject: &str) -> Value {
    let m = s.list.iter().find(|m| m.subject == subject).unwrap_or_else(|| panic!("no {subject}"));
    json!({"key": m.key.to_id()})
}

/// The calendar carried by the newest message in a folder (as `METHOD`, and the text).
fn sent_calendar(s: &Session, folder: &str, subject: &str) -> (String, String) {
    let st = s.store.as_ref().unwrap().load_folder("sample", folder).unwrap();
    let m = st
        .messages
        .iter()
        .find(|m| m.subject == subject)
        .unwrap_or_else(|| panic!("no {subject}: {:?}", st.messages.iter().map(|m| &m.subject).collect::<Vec<_>>()));
    let cal = s.message_calendar(&m.key).unwrap();
    let raw = String::from_utf8_lossy(&s.store.as_ref().unwrap().read_body(&m.key).unwrap()).to_string();
    (cal.method.unwrap_or_default(), raw)
}

/// The start of 2026-10-16, local, as the sample's clock has it.
fn quatrelle_engine_day(s: &Session) -> i64 {
    crate::parse_local("2026-10-16", &s.clock).map(|(t, _)| t).unwrap()
}

mod accounts;
mod calendar;
mod files;
mod invites;
mod mail;
mod mailboxes;
mod organize;
mod people;
mod pim;
mod safety;
mod scheduling;
mod searching;
mod server_rules;
mod smime;
mod tasks;
mod writing;
