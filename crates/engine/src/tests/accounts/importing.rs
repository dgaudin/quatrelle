// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a data file's import followed, stopped and gone on with.

use super::data_files::inbox_of;
use super::*;
use quatrelle_model::{IMPORT_DOC, IMPORT_FILE_CHANGED, IMPORT_NO_JOURNAL, ImportJournal};

fn progress(s: &mut Session, id: &str, messages: usize, total: Option<usize>, folder: &str) {
    s.apply(Event::Imported { account: id.into(), messages, skipped: 0, total, folder: folder.into(), stopped: false, done: false, error: None });
}

fn ended(s: &mut Session, id: &str, messages: usize, total: Option<usize>, stopped: bool, error: Option<&str>) {
    s.apply(Event::Imported {
        account: id.into(),
        messages,
        skipped: 0,
        total,
        folder: String::new(),
        stopped,
        done: true,
        error: error.map(str::to_string),
    });
}

/// What an import stopped after `done` messages leaves in the cache.
fn journal(store: &Store, id: &str, done: usize, total: Option<usize>) {
    let j = ImportJournal { path: "C:/Mail/big.pst".into(), total, messages: done, ..Default::default() };
    store.save_account_doc(id, IMPORT_DOC, &j).unwrap();
}

fn open_import(s: &mut Session, name: &str) -> String {
    let id = s.run("account.importPst", &json!({"path": format!("C:/Mail/{name}.pst")})).unwrap()["account"].as_str().unwrap().to_string();
    inbox_of(s, &id);
    s.take_jobs();
    id
}

#[test]
fn stop_and_resume_are_enabled_only_when_they_apply() {
    let store = temp("import-enabled");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let enabled = |s: &Session, id: &str| s.registry().get(id).is_some_and(|c| (c.enabled)(s).is_none());
    assert!(!enabled(&s, "account.stopImport") && !enabled(&s, "account.resumeImport"), "no import: nothing to stop or go on with");
    let id = s.run("account.importPst", &json!({"path": "C:/Mail/big.pst"})).unwrap()["account"].as_str().unwrap().to_string();
    assert!(enabled(&s, "account.stopImport") && !enabled(&s, "account.resumeImport"), "running: stop only");
    assert!(s.run("account.resumeImport", &json!({"account": id})).is_err());
    progress(&mut s, &id, 400, Some(3000), "INBOX/Caf&AOk-");
    let state = s.import_of(&id).unwrap();
    assert_eq!((state.done, state.total, state.folder.as_str()), (400, Some(3000), "Café"));
    s.take_jobs();
    s.run("account.stopImport", &json!({})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::StopImport { account }] if *account == id));
    assert!(!enabled(&s, "account.stopImport"), "already stopping");
    assert!(s.import_of(&id).unwrap().stopping);
    journal(&store, &id, 450, Some(3000));
    ended(&mut s, &id, 450, Some(3000), true, None);
    assert!(s.import_of(&id).is_none() && s.account(&id).is_some());
    assert!(!enabled(&s, "account.stopImport") && enabled(&s, "account.resumeImport"), "stopped: go on only");
    assert!(
        s.notices.last().is_some_and(
            |n| !n.error && n.text == "big.pst: import stopped, 450 of 3000 messages are here. Right-click the account to go on with it."
        )
    );
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn an_import_without_a_total_says_so_in_its_notice() {
    let store = temp("import-no-total");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = open_import(&mut s, "plain");
    journal(&store, &id, 12, None);
    ended(&mut s, &id, 12, None, true, None);
    assert!(s.notices.last().is_some_and(|n| n.text == "plain.pst: import stopped, 12 messages are here. Right-click the account to go on with it."));
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn an_unfinished_import_is_marked_after_a_restart_and_never_started_by_itself() {
    let store = temp("import-restart");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = open_import(&mut s, "big");
    journal(&store, &id, 200, Some(900));
    drop(s);
    let mut again = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let left = again.unfinished_import(&id).unwrap().clone();
    assert_eq!((left.path.as_str(), left.done, left.total), ("C:/Mail/big.pst", 200, Some(900)));
    assert!(again.import_of(&id).is_none());
    assert!(!again.take_jobs().iter().any(|j| matches!(j, Job::ImportPst { .. } | Job::ResumeImport { .. })), "only a click goes on with it");
    again.run("account.resumeImport", &json!({"account": id})).unwrap();
    assert!(matches!(again.take_jobs().as_slice(), [Job::ResumeImport { path, allow_changed: false, .. }] if path == "C:/Mail/big.pst"));
    let state = again.import_of(&id).unwrap();
    assert_eq!((state.done, state.total), (200, Some(900)), "the bar goes on from where it was");
    assert!(again.unfinished_import(&id).is_none(), "running, so not offered again");
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn a_stopped_account_stays_even_with_nothing_in_when_its_resume_fails() {
    let store = temp("import-stays");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = open_import(&mut s, "empty");
    journal(&store, &id, 0, Some(50));
    ended(&mut s, &id, 0, Some(50), true, None);
    assert!(s.account(&id).is_some(), "stopped at 0 messages: the account stays");
    // The file changed: the question is raised, nothing is said as an error, the account stays.
    s.run("account.resumeImport", &json!({"account": id, "path": "D:/Mail/moved.pst"})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::ResumeImport { path, .. }] if path == "D:/Mail/moved.pst"));
    ended(&mut s, &id, 0, None, false, Some(IMPORT_FILE_CHANGED));
    assert!(s.account(&id).is_some());
    assert_eq!(s.ask_import, vec![id.clone()]);
    assert!(s.unfinished_import(&id).is_some(), "still to go on with");
    // Yes: it goes on, bringing in what is new.
    s.ask_import.clear();
    s.run("account.resumeImport", &json!({"account": id, "allowChanged": true})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::ResumeImport { allow_changed: true, .. }]));
    // Any other failure of a resume keeps the account too.
    ended(&mut s, &id, 0, None, false, Some("No such file"));
    assert!(s.account(&id).is_some());
    assert!(s.notices.last().is_some_and(|n| n.error && n.text.contains("No such file")));
    assert!(s.ask_import.is_empty());
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn an_import_with_no_journal_to_go_on_with_is_said() {
    let store = temp("import-no-journal");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = open_import(&mut s, "lost");
    journal(&store, &id, 5, None);
    ended(&mut s, &id, 5, None, true, None);
    s.run("account.resumeImport", &json!({"account": id})).unwrap();
    // The journal went (damaged, set aside) before the resume read it.
    store.remove_account_doc(&id, IMPORT_DOC).unwrap();
    ended(&mut s, &id, 5, None, false, Some(IMPORT_NO_JOURNAL));
    assert!(s.account(&id).is_some());
    assert!(s.notices.last().is_some_and(|n| n.error && n.text.contains("Open the file again")));
    assert!(s.unfinished_import(&id).is_none(), "it can only be started over");
    assert!(s.run("account.resumeImport", &json!({"account": id})).is_err());
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn a_first_import_that_fails_with_no_journal_still_goes() {
    let store = temp("import-first-fails");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = open_import(&mut s, "broken");
    ended(&mut s, &id, 0, None, false, Some("not a data file"));
    assert!(s.account(&id).is_none());
    let _ = std::fs::remove_dir_all(store.root());
}

/// What an import brought in, as it leaves it: contacts under these names.
fn brought(store: &Store, id: &str, names: &[&str]) {
    let card = |n: &&str| quatrelle_model::pim::StoredCard {
        book: quatrelle_model::pim::LOCAL.into(),
        card: quatrelle_model::vcard::Card { uid: format!("pst-{n}"), name: n.to_string(), ..Default::default() },
        ..Default::default()
    };
    let pim = quatrelle_model::pim::Pim { cards: names.iter().map(card).collect(), ..Default::default() };
    store.save_account_doc(id, quatrelle_model::IMPORT_PIM_DOC, &pim).unwrap();
}

fn people(s: &Session, id: &str) -> Vec<String> {
    let mut all: Vec<String> = s.pim[id].cards.iter().map(|c| c.card.name.clone()).collect();
    all.sort();
    all
}

/// An account whose contacts can't be read as Quatrelle starts: what its import left isn't joined to nothing, it
/// waits on the disk for a start that reads them. The disk refusing to save the two together, the import's stays
/// too until it's done; then what was deleted since doesn't come back.
#[test]
fn what_an_import_left_waits_until_the_accounts_own_is_read_and_saved() {
    let store = Store::failing();
    let open = || Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let mut s = open();
    let id = open_import(&mut s, "waits");
    s.run("contact.create", &json!({"account": id, "name": "Mine"})).unwrap();
    drop(s);
    brought(&store, &id, &["Ana", "Ben"]);
    let own = format!("{id}/{}", quatrelle_model::pim::PIM_DOC);
    let left = |store: &Store| store.load_account_doc::<quatrelle_model::pim::Pim>(&id, quatrelle_model::IMPORT_PIM_DOC).unwrap().cards.len();
    store.fail(Some(&own), None);
    let mut s = open();
    s.run("contact.create", &json!({"account": id, "name": "Not kept"})).unwrap();
    assert_eq!(people(&s, &id), ["Not kept"]);
    drop(s);
    store.fail(None, Some(&own));
    assert_eq!(left(&store), 2, "left where it is");
    let mut s = open();
    assert_eq!(people(&s, &id), ["Ana", "Ben", "Mine"], "shown, though not saved");
    assert_eq!(left(&store), 2);
    store.fail(None, None);
    s.run("contact.delete", &json!({"uid": "pst-Ben"})).unwrap();
    assert_eq!(left(&store), 0, "saved with the account's: no longer needed");
    drop(s);
    assert_eq!(people(&open(), &id), ["Ana", "Mine"]);
    // A session that only reads shows them, and writes nothing.
    brought(&store, &id, &["Cy"]);
    assert_eq!(people(&Session::open_reading(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0)), &id), ["Ana", "Cy", "Mine"]);
    assert_eq!(left(&store), 1);
}

/// The folders an import has listed on the disk so far, which the window isn't told of before its end, stay in
/// the list as a change made in the account counts its folders again; and one made in the account as the import
/// ends, after the import read the list and before the window took it, stays too.
#[test]
fn folders_listed_on_the_disk_stay_whatever_the_window_was_told() {
    let store = temp("import-folders");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = open_import(&mut s, "folders");
    let folder = |p: &str| quatrelle_model::Folder { account: id.clone(), path: p.into(), selectable: true, ..Default::default() };
    let on_disk = || store.load_folders(&id).unwrap().into_iter().map(|f| f.path).collect::<Vec<_>>();
    // Of an earlier run, two folders and a message: moved from one to the other, the import running.
    s.apply(Event::Folders { account: id.clone(), folders: vec![folder("INBOX"), folder("Work")] });
    let key = MessageKey { account: id.clone(), folder: "INBOX".into(), validity: 1, uid: 1 };
    let message = Summary { key: key.clone(), subject: "Plans".into(), ..Default::default() };
    store
        .save_folder(&id, "INBOX", &quatrelle_store::FolderState { validity: 1, uid_next: 2, messages: vec![message], ..Default::default() })
        .unwrap();
    s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
    store.save_folders(&id, &[folder("INBOX"), folder("Work"), folder("Projects")]).unwrap();
    s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
    s.run("mail.move", &json!({"keys": [key.to_id()], "folder": "Work"})).unwrap();
    assert_eq!(on_disk(), ["INBOX", "Work", "Projects"]);
    assert_eq!(store.load_folders(&id).unwrap()[1].total, 1, "counted");
    // Read by the import as it ended, then one made here.
    let told = store.load_folders(&id).unwrap();
    store.save_folders(&id, &[told.clone(), vec![folder("Clients")]].concat()).unwrap();
    s.apply(Event::Folders { account: id.clone(), folders: told });
    ended(&mut s, &id, 1, None, false, None);
    let shown: Vec<&str> = s.account(&id).unwrap().folders.iter().map(|f| f.path.as_str()).collect();
    assert!(["INBOX", "Projects", "Clients"].iter().all(|p| shown.contains(p)), "{shown:?}");
    let _ = std::fs::remove_dir_all(store.root());
}
