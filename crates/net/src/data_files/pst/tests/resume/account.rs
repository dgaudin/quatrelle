// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: an import and the session of the account it goes in, both with its contacts, calendar, notes and tasks:
//! what each does is kept, the import cut short or not.

use std::cell::RefCell;

use quatrelle_engine::Session;
use quatrelle_model::Event;
use quatrelle_model::dates::Clock;
use serde_json::json;

use super::*;

const NOW: i64 = 1_790_000_000;
/// The file's contacts, calendar items and note.
const FILE: [&str; 6] = ["Ana Exemple", "Ask about the poster", "Ben Okoro", "Cy Tran", "Mix review", "Screening"];

fn session(store: &Store) -> Session {
    let mut s = Session::open(Some(store.clone()), Clock::new(NOW, 0));
    s.take_jobs();
    s
}

/// The account of the data file `file`, its import asked for and not begun.
fn opened(s: &mut Session, file: &Path) -> String {
    let id = s.run("account.importPst", &json!({"path": file.to_string_lossy()})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    id
}

/// The import's end told, as the pool tells it.
fn ended(s: &mut Session, id: &str, done: Imported) {
    s.apply(Event::Folders { account: id.into(), folders: done.folders });
    s.apply(Event::Imported {
        account: id.into(),
        messages: done.messages,
        skipped: done.skipped,
        total: done.total,
        folder: String::new(),
        stopped: done.stopped,
        done: true,
        error: done.last_save,
    });
}

/// Everything in the account, by name, sorted: contacts, calendar items, notes and tasks.
fn names(s: &Session, id: &str) -> Vec<String> {
    let p = &s.pim[id];
    let mut all: Vec<String> = p.cards.iter().map(|c| c.card.name.clone()).collect();
    all.extend(p.events.iter().map(|e| e.event.summary.clone()));
    all.extend(p.notes.iter().map(|n| n.note.text.clone()));
    all.extend(p.tasks.iter().map(|t| t.task.subject.clone()));
    all.sort();
    all
}

fn and(names: &[&str], more: &[&str]) -> Vec<String> {
    let mut all: Vec<String> = names.iter().chain(more).map(|n| n.to_string()).collect();
    all.sort();
    all
}

fn uid_of(s: &Session, id: &str, name: &str) -> String {
    let p = &s.pim[id];
    let card = p.cards.iter().find(|c| c.card.name == name).map(|c| c.card.uid.clone());
    card.or_else(|| p.events.iter().find(|e| e.event.summary == name).map(|e| e.event.uid.clone())).unwrap_or_else(|| panic!("no {name}"))
}

fn contact(s: &mut Session, id: &str, name: &str) {
    s.run("contact.create", &json!({"account": id, "name": name})).unwrap();
}

fn event(s: &mut Session, id: &str, summary: &str) {
    s.run("event.create", &json!({"account": id, "summary": summary, "start": "2026-10-01T09:00", "end": "2026-10-01T10:00"})).unwrap();
}

/// Contacts, appointments, a note and a task added, changed and deleted in the account while its import goes on, a
/// first one or one gone on with: all of it is as it was left, with all the file has, now and after a restart.
#[test]
fn what_changes_in_the_account_while_its_import_runs_stays() {
    let (file, whole, _) = &*WHOLE;
    for first in [None, Some(5), Some(29)] {
        let store = Store::memory();
        let mut s = session(&store);
        let id = opened(&mut s, file);
        for name in ["Kept", "Old", "Gone"] {
            contact(&mut s, &id, name);
            event(&mut s, &id, &format!("{name} event"));
        }
        if first.is_some() {
            let done = run(file, &store, &id, first, false).unwrap();
            ended(&mut s, &id, done);
            s.run("account.resumeImport", &json!({"account": id})).unwrap();
        }
        // One the first run brought in, changed.
        let renamed = names(&s, &id).contains(&"Ben Okoro".to_string());
        let s = RefCell::new(s);
        let asked = Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            if asked.get() == 1 {
                let s = &mut *s.borrow_mut();
                contact(s, &id, "New");
                event(s, &id, "New event");
                s.run("note.create", &json!({"account": id, "text": "New note"})).unwrap();
                s.run("task.create", &json!({"account": id, "subject": "New task"})).unwrap();
                let (old, gone) = (uid_of(s, &id, "Old"), uid_of(s, &id, "Gone"));
                s.run("contact.update", &json!({"uid": old, "name": "Changed"})).unwrap();
                s.run("contact.delete", &json!({"uid": gone})).unwrap();
                let (old, gone) = (uid_of(s, &id, "Old event"), uid_of(s, &id, "Gone event"));
                s.run("event.update", &json!({"uid": old, "summary": "Changed event"})).unwrap();
                s.run("event.delete", &json!({"uid": gone})).unwrap();
                if renamed {
                    let ben = uid_of(s, &id, "Ben Okoro");
                    s.run("contact.update", &json!({"uid": ben, "name": "Ben"})).unwrap();
                }
            }
            false
        };
        let done = import_run(file, &store, &id, Run { stop: Some(&stop), resume: first.is_some(), allow_changed: false }, &mut |_| {}).unwrap();
        assert_eq!((done.contacts, done.events, done.notes, done.messages), (whole.contacts, whole.events, whole.notes, whole.messages), "{first:?}");
        let mut s = s.into_inner();
        ended(&mut s, &id, done);
        let file_has = FILE.map(|n| if renamed && n == "Ben Okoro" { "Ben" } else { n });
        let expected = and(&file_has, &["Kept", "Changed", "New", "Kept event", "Changed event", "New event", "New note", "New task"]);
        assert_eq!(names(&s, &id), expected, "{first:?}");
        assert_eq!(names(&session(&store), &id), expected, "{first:?}: after a restart");
        assert_eq!(store.load_account_doc::<Pim>(&id, IMPORT_PIM_DOC).unwrap(), Pim::default(), "taken in");
    }
}

fn copy_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (from, to) = (e.path(), to.join(e.file_name()));
        if from.is_dir() {
            copy_all(&from, &to);
        } else {
            std::fs::copy(&from, &to).unwrap();
        }
    }
}

/// An import of 600 contacts and more, the account in use, cut short: the folder made for it, the data file, the
/// account, and a copy of the cache as it was just after a contact was added there, the import's journal having
/// noted its contacts, others still to come.
fn cut_short(name: &str) -> (PathBuf, PathBuf, String, PathBuf) {
    let (dir, file) = mailbox_with(name, 600);
    let store = Store::open(dir.join("cache")).unwrap();
    let mut s = session(&store);
    let id = opened(&mut s, &file);
    contact(&mut s, &id, "Before");
    let s = RefCell::new(s);
    let cut = dir.join("cut");
    let stop = || {
        if !cut.exists() && journal(&store, &id).ids() >= 600 {
            contact(&mut s.borrow_mut(), &id, "Meanwhile");
            copy_all(&dir.join("cache"), &cut);
        }
        false
    };
    import_run(&file, &store, &id, Run { stop: Some(&stop), resume: false, allow_changed: false }, &mut |_| {}).unwrap();
    assert!(cut.exists(), "cut once its contacts were noted, others still to come");
    (dir, file, id, cut)
}

/// Quatrelle gone while an import runs, just after a change made in the account: the 600 contacts the import's
/// journal notes are there at the next start, with that change, and going on brings the rest in, nothing twice.
/// With the journal as it was at the beginning too: none of them noted, all known as they come in again.
#[test]
fn an_import_cut_short_with_the_account_in_use_loses_nothing() {
    let (dir, file, id, cut) = cut_short("cut");
    for behind in [false, true] {
        let cache = dir.join(format!("cut-{behind}"));
        copy_all(&cut, &cache);
        let store = Store::open(&cache).unwrap();
        if behind {
            let mut j = journal(&store, &id);
            (j.folders, j.contacts, j.events, j.notes, j.messages) = (Vec::new(), 0, 0, 0, 0);
            store.save_account_doc(&id, IMPORT_DOC, &j).unwrap();
        }
        let mut s = session(&store);
        let people = |s: &Session| {
            let mut all: Vec<String> = s.pim[&id].cards.iter().map(|c| c.card.name.clone()).collect();
            all.sort();
            all
        };
        let mut expected: Vec<String> = (0..600).map(|n| format!("Person {n}")).collect();
        expected.extend(["Ana Exemple", "Ben Okoro", "Cy Tran", "Before", "Meanwhile"].map(str::to_string));
        expected.sort();
        assert_eq!(people(&s), expected, "{behind}: as it opens again");
        s.run("account.resumeImport", &json!({"account": id})).unwrap();
        let done = run(&file, &store, &id, None, true).unwrap();
        assert_eq!((done.contacts, done.events, done.notes, done.messages), (603, 2, 1, MAIL), "{behind}");
        ended(&mut s, &id, done);
        for s in [s, session(&store)] {
            assert_eq!(people(&s), expected, "{behind}");
            assert_eq!((s.pim[&id].events.len(), s.pim[&id].notes.len()), (2, 1), "{behind}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What an import had brought in damaged on the disk: said and set aside, the account opens with its own, and the
/// import can go on, or be made again.
#[test]
fn a_damaged_import_document_is_set_aside_and_said() {
    fn find(dir: &Path, name: &str) -> Option<PathBuf> {
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .find_map(|e| if e.path().is_dir() { find(&e.path(), name) } else { (e.file_name() == name).then(|| e.path()) })
    }
    let (dir, file, id, cut) = cut_short("damaged-pim");
    std::fs::write(find(&cut, IMPORT_PIM_DOC).unwrap(), b"{\"cards\":[{").unwrap();
    let store = Store::open(&cut).unwrap();
    let mut s = session(&store);
    assert_eq!(names(&s, &id), ["Before", "Meanwhile"]);
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("Open the file again")), "{:?}", s.notices);
    assert!(find(&cut, IMPORT_PIM_DOC).is_none() && find(&cut, "import-pim.json.bad").is_some(), "set aside");
    s.run("account.resumeImport", &json!({"account": id})).unwrap();
    let done = run(&file, &store, &id, None, true).unwrap();
    assert_eq!(done.messages, MAIL);
    ended(&mut s, &id, done);
    let again = opened(&mut s, &file);
    let done = run(&file, &store, &again, None, false).unwrap();
    ended(&mut s, &again, done);
    assert_eq!((s.pim[&again].cards.len(), s.pim[&again].events.len(), s.pim[&again].notes.len()), (603, 2, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// An import begun by 1.14, which wrote what it brought in among the account's own, under numbers given in order:
/// gone on with by this version, stopped (`noted` items) or cut before its journal was written (`written` by then),
/// with one added by the user after: everything once, and counted.
#[test]
fn an_import_begun_by_1_14_goes_on() {
    let (file, whole, _) = &*WHOLE;
    for noted in [0, 5, 23, 24, 25, 26, 27, 28, 29, 30] {
        for written in noted..=30 {
            let store = Store::memory();
            let mut s = session(&store);
            let id = opened(&mut s, file);
            // What came in by `noted`, then by `written`, with their ids now.
            let done = run(file, &store, &id, Some(noted), false).unwrap();
            let early = journal(&store, &id);
            ended(&mut s, &id, done);
            let before = s.pim.get(&id).cloned().unwrap_or_default();
            if early.unfinished() {
                s.run("account.resumeImport", &json!({"account": id})).unwrap();
            }
            let done = run(file, &store, &id, Some(written - noted), true).unwrap();
            ended(&mut s, &id, done);
            // As 1.14 left them: numbered as they came, in the account's own document, no counts in the journal.
            let mut pim = s.pim[&id].clone();
            drop(s);
            let mut next = before.cards.len() + before.events.len() + before.notes.len();
            let mut at = [0, before.cards.len(), before.cards.len() + before.events.len()];
            let mut number = |kind: usize, there: bool| {
                let n = if there { &mut at[kind] } else { &mut next };
                *n += 1;
                format!("pst-{id}-{}@quatrelle.invalid", *n - 1)
            };
            pim.cards.iter_mut().for_each(|c| c.card.uid = number(0, before.cards.iter().any(|b| b.card.uid == c.card.uid)));
            pim.events.iter_mut().for_each(|e| {
                if e.event.uid.starts_with("pst-") {
                    e.event.uid = number(1, before.events.iter().any(|b| b.event.uid == e.event.uid));
                }
            });
            pim.notes.iter_mut().for_each(|n| n.note.uid = number(2, before.notes.iter().any(|b| b.note.uid == n.note.uid)));
            store.save_account_doc(&id, PIM_DOC, &pim).unwrap();
            let kept = before.cards.len() + before.events.len() + before.notes.len();
            let journal = ImportJournal { contacts: 0, events: 0, notes: 0, tasks: 0, pim_next: kept, pim_events: before.events.len(), ..early };
            store.save_account_doc(&id, IMPORT_DOC, &journal).unwrap();

            let mut s = session(&store);
            contact(&mut s, &id, "Mine");
            if journal.unfinished() {
                s.run("account.resumeImport", &json!({"account": id})).unwrap();
            }
            let done = run(file, &store, &id, None, true).unwrap();
            let counted = (done.contacts, done.events, done.notes, done.messages);
            assert_eq!(counted, (whole.contacts, whole.events, whole.notes, whole.messages), "{noted} noted, {written} written");
            ended(&mut s, &id, done);
            assert_eq!(names(&s, &id), and(&FILE, &["Mine"]), "{noted} noted, {written} written");
            assert_eq!(names(&session(&store), &id), and(&FILE, &["Mine"]), "{noted} noted, {written} written");
        }
    }
}
