// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: mail an earlier version indexed, whose text is read otherwise now, is read again
//! behind the search. What was found before is found at once meanwhile, and what the new reading
//! gives as it's gone through, kept for the next run.

use quatrelle_mime::INDEX_RULE;
use quatrelle_model::search::{FolderIndex, summary_sum, summary_text};
use quatrelle_model::{Folder, MessageKey, Summary};

use super::*;

/// An offer said in its HTML alone, its text part blank; one whose long word is cut in two at a
/// line's end (`delsp`); one read the same by both rules; and one whose source is gone.
fn sources() -> Vec<(&'static str, Option<String>, &'static str)> {
    let head =
        |subject: &str, kind: &str| format!("From: shop@example.com\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\nContent-Type: {kind}\r\n\r\n");
    let offer = head("Offer", "multipart/alternative; boundary=b")
        + "--b\r\nContent-Type: text/plain\r\n\r\n \r\n--b\r\nContent-Type: text/html\r\n\r\n<p>Pineapple season</p>\r\n--b--\r\n";
    let cut = head("Trip", "text/plain; format=flowed; delsp=yes") + "The inter \r\nnational desk\r\n";
    let plain = head("Plain", "text/plain") + "An apricot\r\n";
    vec![
        ("Offer", Some(offer), ""),
        ("Trip", Some(cut), "The inter\r\nnational desk"),
        ("Plain", Some(plain), "An apricot"),
        ("Gone", None, "A quince"),
    ]
}

/// A mailbox whose Inbox an earlier version indexed: its kept index has the words it read then.
fn indexed_before(name: &str) -> Store {
    let store = temp(name);
    store.save_accounts(&[quatrelle_model::AccountConfig { id: "a1".into(), email: "me@studio.example".into(), ..Default::default() }]).unwrap();
    let inbox = Folder { account: "a1".into(), path: "INBOX".into(), role: FolderRole::Inbox, selectable: true, ..Default::default() };
    store.save_folders("a1", &[inbox]).unwrap();
    let mut messages = Vec::new();
    for (i, (subject, raw, _)) in sources().into_iter().enumerate() {
        let uid = u32::try_from(i).unwrap() + 1;
        let key = MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid };
        store.write_body(&key, raw.as_deref().unwrap_or("Subject: Gone\r\n\r\nA quince\r\n").as_bytes()).unwrap();
        messages.push(Summary { key, subject: subject.into(), date: NOW - i64::from(uid), ..Default::default() });
    }
    store.save_folder("a1", "INBOX", &quatrelle_store::FolderState { validity: 1, messages: messages.clone(), ..Default::default() }).unwrap();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("search.run", &json!({"query": "apricot"})).unwrap();
    let stamp = kept(&store).stamp;
    let mut old = FolderIndex::new(stamp);
    for (m, (_, raw, words)) in messages.iter().zip(sources()) {
        let doc = old.push(m.key.clone(), 1);
        old.sums.push(summary_sum(m));
        old.index.add(doc, &summary_text(m));
        old.index.add(doc, words);
        if raw.is_none() {
            store.remove_body(&m.key);
        }
    }
    store.save_search_index("a1", "INBOX", &old.to_bytes()).unwrap();
    store
}

fn kept(store: &Store) -> FolderIndex {
    FolderIndex::from_bytes("a1", "INBOX", &store.load_search_index("a1", "INBOX").expect("kept")).expect("read back")
}

/// A session of the window's, its search lane played between two calls.
fn window(store: &Store) -> Session {
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.defer_index_reading(true);
    s
}

/// What a search finds, by subject, the lane giving back the kept indexes alone.
fn find(s: &mut Session, q: &str) -> Vec<String> {
    s.run("search.run", &json!({"query": q, "index": 100})).unwrap();
    settle(s);
    s.list.iter().map(|m| m.subject.clone()).collect()
}

fn settle(s: &mut Session) {
    for _ in 0..100 {
        if let Some(work) = s.take_index_work() {
            work.run();
        }
        if !s.search_pending {
            return;
        }
        s.run("search.more", &json!({"index": 100})).unwrap();
    }
    panic!("the search never ends");
}

#[test]
fn mail_indexed_before_is_read_again_behind_the_search() {
    let store = indexed_before("reread");
    let mut s = window(&store);
    let read = store.reads();
    // At once, what was found before; and what the earlier reading missed is still missed.
    assert_eq!(find(&mut s, "apricot"), ["Plain"]);
    assert_eq!(find(&mut s, "quince"), ["Gone"]);
    assert_eq!(find(&mut s, "pineapple"), [""; 0]);
    assert_eq!(store.reads(), read, "no message read for them");
    // The search's done: the lane reads them again, and the search on screen shows what comes.
    let work = s.take_reread_work().expect("texts to read again");
    assert!(s.take_reread_work().is_none(), "one at a time");
    work.run();
    assert!(s.take_reread_work().is_none(), "gone through");
    assert!(s.search_pending, "words to add");
    settle(&mut s);
    assert_eq!(s.list.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["Offer"]);
    assert_eq!(find(&mut s, "international"), ["Trip"]);
    assert_eq!((find(&mut s, "apricot"), find(&mut s, "quince")), (vec!["Plain".to_string()], vec!["Gone".to_string()]), "what was found is");
    // Kept so: the next run finds them with nothing read, and has only the one gone to look for.
    let after = kept(&store);
    assert_eq!(after.read_by, [INDEX_RULE, INDEX_RULE, INDEX_RULE, 1]);
    let read = store.reads();
    let mut s = window(&store);
    assert_eq!((find(&mut s, "pineapple"), find(&mut s, "international")), (vec!["Offer".to_string()], vec!["Trip".to_string()]));
    assert_eq!(store.reads(), read);
    done(s);
}

/// With no search on screen, the words join the index a few a frame. A search that wants the
/// lane, or an index let go of, ends the work with the message it's at, the rest for later.
#[test]
fn it_gives_way_and_goes_on_where_it_was() {
    let store = indexed_before("reread-way");
    let mut s = window(&store);
    assert_eq!(find(&mut s, "apricot"), ["Plain"]);
    let work = s.take_reread_work().unwrap();
    // The scope changed before it ran: another index, which asks for its folders.
    s.run("search.run", &json!({"query": "pineapple", "scope": "all", "index": 100})).unwrap();
    work.run();
    assert_eq!(kept(&store).read_before(INDEX_RULE).count(), 4, "nothing was read");
    settle(&mut s);
    assert_eq!(s.list.len(), 0);
    s.run("search.clear", &json!({})).unwrap();
    s.take_reread_work().expect("noted again").run();
    assert!(s.take_reread_work().is_none());
    assert!(!s.search_pending, "no search on screen");
    let read = store.reads();
    assert_eq!((find(&mut s, "pineapple"), find(&mut s, "international")), (vec!["Offer".to_string()], vec!["Trip".to_string()]));
    assert_eq!(store.reads(), read, "from the index");
    // Without a lane (the command line), nothing is read again, and the search is as it was.
    let store = indexed_before("reread-no-lane");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("search.run", &json!({"query": "apricot"})).unwrap();
    assert!(s.list.len() == 1 && s.take_reread_work().is_none());
    done(s);
}
