// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a received message that mentions the account's own address (`@…` as a
//! mailto link in its HTML) is marked once its source came, the mark is kept with the folder on
//! disk, and the Mentioned filter keeps exactly those messages.

use super::*;
use crate::mime;

/// Mentions the account (riley@studio.example), as a mention is written.
const MENTION: &str = "From: Zoe Park <zoe@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nSubject: Rentrée\r\n\
Date: Fri, 16 Oct 2026 09:00:00 +0000\r\nMessage-ID: <mention1@x>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<p>Salut <a href=\"mailto:riley@studio.example\">@Riley</a>, à jeudi !</p>\r\n";
/// Plain HTML, no mention.
const PLAIN: &str = "From: Zoe Park <zoe@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nSubject: Ordinaire\r\n\
Date: Fri, 16 Oct 2026 09:10:00 +0000\r\nMessage-ID: <plain1@x>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<p>Salut Riley, à jeudi !</p>\r\n";
/// Mentions someone else.
const OTHER: &str = "From: Zoe Park <zoe@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nSubject: Pour Zoe\r\n\
Date: Fri, 16 Oct 2026 09:20:00 +0000\r\nMessage-ID: <other1@x>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<p><a href=\"mailto:zoe@studio.example\">@Zoe</a> will be there.</p>\r\n";

/// Outlook's mention of the account, exactly as Outlook writes it.
const OUTLOOK: &str = "From: Zoe Park <zoe@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nSubject: Revue\r\n\
Date: Fri, 16 Oct 2026 09:30:00 +0000\r\nMessage-ID: <outlook1@x>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<html><body><p class=\"MsoNormal\">Bonjour <a id=\"OWAAM556BB82FE06D407F83EF8A9FF198E830\" href=\"mailto:riley@studio.example\">\
<span style=\"font-family:&quot;Aptos&quot;,sans-serif;text-decoration:none\">@Riley Moreno</span></a>, tu relis ?</p></body></html>\r\n";
/// A reply quoting the account's own message, its signature linked to its address.
const QUOTED_SIGNATURE: &str = "From: Zoe Park <zoe@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nSubject: RE: Plan\r\n\
Date: Fri, 16 Oct 2026 09:40:00 +0000\r\nMessage-ID: <reply1@x>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<div>Merci !</div><hr><div id=\"divRplyFwdMsg\"><b>De :</b> Riley Moreno<br><b>Envoyé :</b> jeudi</div>\
<div>Voici le plan.<br>Riley Moreno<br><a href=\"mailto:riley@studio.example\">riley@studio.example</a></div>\r\n";
/// A forward whose quoted message mentions the account: the mention is the quoted one's.
const QUOTED_MENTION: &str = "From: Zoe Park <zoe@studio.example>\r\nTo: Riley Moreno <riley@studio.example>\r\nSubject: TR: Revue\r\n\
Date: Fri, 16 Oct 2026 09:50:00 +0000\r\nMessage-ID: <quoted1@x>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<div>Pour info.</div><blockquote type=\"cite\"><a id=\"OWAAM556BB82FE06D407F83EF8A9FF198E830\" href=\"mailto:riley@studio.example\">\
<span>@Riley Moreno</span></a>, tu relis ?</blockquote>\r\n";

/// A message put in the sample Inbox, its source on disk; its key.
fn deliver(store: &Store, uid: u32, raw: &[u8]) -> MessageKey {
    let mut fs = store.load_folder("sample", "INBOX").unwrap();
    let key = MessageKey { account: "sample".into(), folder: "INBOX".into(), validity: fs.validity, uid };
    store.write_body(&key, raw).unwrap();
    fs.messages.insert(0, mime::summary_from_full(raw, key.clone(), Default::default(), raw.len() as u32, NOW));
    store.save_folder("sample", "INBOX", &fs).unwrap();
    key
}

#[test]
fn a_received_mention_is_marked_once_and_kept_by_the_filter() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let mentioned = deliver(&store, 9001, MENTION.as_bytes());
    let plain = deliver(&store, 9002, PLAIN.as_bytes());
    let other = deliver(&store, 9003, OTHER.as_bytes());
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    assert!(s.list.iter().all(|m| !m.mentioned), "nothing marked before the source came");
    for key in [&mentioned, &plain, &other] {
        let raw = store.read_body(key).unwrap();
        s.apply(Event::Body { key: key.clone(), raw });
    }
    let marked = |s: &Session, key: &MessageKey| s.summary(key).is_some_and(|m| m.mentioned);
    assert!(marked(&s, &mentioned), "the mention of me is marked");
    assert!(!marked(&s, &plain));
    assert!(!marked(&s, &other), "a mention of someone else isn't mine");
    // The list's entry has it too.
    assert!(s.list.iter().find(|m| m.key.uid == 9001).is_some_and(|m| m.mentioned));
    // The mark is kept with the folder on disk: a session opened again reads it, and the
    // source coming again doesn't change anything.
    let raw = store.read_body(&mentioned).unwrap();
    s.apply(Event::Body { key: mentioned.clone(), raw });
    assert!(marked(&s, &mentioned));
    drop(s);
    let st = store.load_folder("sample", "INBOX").unwrap();
    assert!(st.messages.iter().find(|m| m.key.uid == 9001).is_some_and(|m| m.mentioned));
    assert!(st.messages.iter().find(|m| m.key.uid == 9002).is_some_and(|m| !m.mentioned));
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    assert!(s.list.iter().find(|m| m.key.uid == 9001).is_some_and(|m| m.mentioned), "read back from disk");
    // The Mentioned filter keeps exactly it.
    s.run("list.filter", &json!({"value": "mentioned"})).unwrap();
    let subjects: Vec<&str> = s.list.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, ["Rentrée"], "{subjects:?}");
    // All again: everything is listed, the mark still on the mention.
    s.run("list.filter", &json!({"value": "all"})).unwrap();
    assert_eq!(s.list.iter().filter(|m| m.mentioned).count(), 1);
    done(s);
}

#[test]
fn only_a_mention_of_mine_outside_the_quote_marks_a_message() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let outlook = deliver(&store, 9011, OUTLOOK.as_bytes());
    let signature = deliver(&store, 9012, QUOTED_SIGNATURE.as_bytes());
    let quoted = deliver(&store, 9013, QUOTED_MENTION.as_bytes());
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    for key in [&outlook, &signature, &quoted] {
        let raw = store.read_body(key).unwrap();
        s.apply(Event::Body { key: key.clone(), raw });
    }
    let marked = |s: &Session, key: &MessageKey| s.summary(key).is_some_and(|m| m.mentioned);
    assert!(marked(&s, &outlook), "Outlook's mention of me");
    assert!(!marked(&s, &signature), "a reply quoting my signature doesn't mention me");
    assert!(!marked(&s, &quoted), "a mention in the quoted text is the quoted message's");
    done(s);
}

/// The source came while its folder's list wasn't in memory (let go to keep the cache small, as
/// a big mailbox's are while another folder is on screen, or never read, as with
/// `quatrelle-cli source`): the folder is read from the disk for it, and the mark kept there.
/// Before, the mark was lost for good, the source being read once.
#[test]
fn a_mention_whose_folder_isnt_open_is_still_marked() {
    let store = Store::memory();
    sample::seed_if_empty(&store, NOW).unwrap();
    let mut fs = store.load_folder("sample", "Archive").unwrap();
    let key = MessageKey { account: "sample".into(), folder: "Archive".into(), validity: fs.validity, uid: 9021 };
    store.write_body(&key, OUTLOOK.as_bytes()).unwrap();
    fs.messages.insert(0, mime::summary_from_full(OUTLOOK.as_bytes(), key.clone(), Default::default(), OUTLOOK.len() as u32, NOW));
    store.save_folder("sample", "Archive", &fs).unwrap();
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    // Every list but the one on screen let go.
    s.set_cache_limit(0);
    s.apply(Event::Body { key: key.clone(), raw: OUTLOOK.as_bytes().to_vec() });
    let st = store.load_folder("sample", "Archive").unwrap();
    assert!(st.messages.iter().find(|m| m.key.uid == 9021).is_some_and(|m| m.mentioned), "kept on disk");
    s.run("folder.open", &json!({"account": "sample", "folder": "Archive"})).unwrap();
    s.run("list.filter", &json!({"value": "mentioned"})).unwrap();
    let subjects: Vec<&str> = s.list.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, ["Revue"], "{subjects:?}");
    done(s);
}

/// An account of the probe's own (riley@studio.example, the address the mentions name) and the
/// cache with two messages a sync downloaded ahead into its Inbox: written straight into the
/// cache, as Exchange's Cached Exchange Mode, IMAP, JMAP and Graph keep mail, never coming to
/// the window as a source. The first mentions the account, as Outlook writes it.
fn kept_ahead(name: &str) -> (Session, Store, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let account = s
        .run("account.add", &json!({"email": "riley@studio.example", "password": "pw", "ews": "https://mail.studio.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let store = s.store.clone().unwrap();
    let mut messages = Vec::new();
    for (uid, raw) in [(1, OUTLOOK), (2, PLAIN)] {
        let key = MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid };
        store.write_body(&key, raw.as_bytes()).unwrap();
        messages.push(mime::summary_from_full(raw.as_bytes(), key, Default::default(), raw.len() as u32, NOW));
    }
    store.save_folder(&account, "INBOX", &quatrelle_store::FolderState { validity: 1, uid_next: 3, messages, ..Default::default() }).unwrap();
    (s, store, account)
}

fn marked_on_disk(store: &Store, account: &str) -> Vec<u32> {
    let st = store.load_folder(account, "INBOX").unwrap();
    st.messages.iter().filter(|m| m.mentioned).map(|m| m.key.uid).collect()
}

/// Mail a sync downloads ahead is most of the mail: a mention in it is marked all the same,
/// read as the fraud watch reads what the cache gets, and with the fraud watch off as well.
/// Before, only a source that came to the window (a message opened) was looked at: on a
/// grommunio server, a mention downloaded ahead never showed its @.
#[test]
fn a_mention_a_sync_downloads_ahead_is_marked() {
    let (mut s, store, account) = kept_ahead("mention-ahead");
    s.run("security.watch.fraud", &json!({"on": false})).unwrap();
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    assert_eq!(marked_on_disk(&store, &account), [1], "the mention marked, kept on disk; the plain one not");
    let key = MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid: 1 };
    assert!(s.summary(&key).is_some_and(|m| m.mentioned), "and in the list in memory");
    done(s);
}

/// Where the window has a lane for the reading, the mention is read there (nothing parsed on the
/// window's thread) and marked at the next look.
#[test]
fn a_mention_downloaded_ahead_is_read_on_the_windows_lane() {
    let (mut s, store, account) = kept_ahead("mention-ahead-lane");
    s.defer_fraud_reading(true);
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    assert!(marked_on_disk(&store, &account).is_empty(), "nothing read on the window's thread");
    let work = s.take_fraud_work().expect("work for the lane");
    work.run();
    assert!(s.take_fraud_work().is_none(), "nothing left to read");
    assert_eq!(marked_on_disk(&store, &account), [1]);
}

/// The network side writes a folder's list from its own copy, read before the mark was made (a
/// sync that downloads new mail as it lists it, then saves its list): the mark was lost, on disk
/// and in memory. It is made again when the network side tells of the folder.
#[test]
fn a_mention_a_sync_writes_over_is_marked_again() {
    let (mut s, store, account) = kept_ahead("mention-written-over");
    let before = store.load_folder(&account, "INBOX").unwrap();
    s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
    assert_eq!(marked_on_disk(&store, &account), [1]);
    // The sync's copy, without the mark, written over it; then the sync tells of it.
    store.save_folder(&account, "INBOX", &before).unwrap();
    let change = quatrelle_model::ListChange { validity: 1, upserts: before.messages.clone(), removed: vec![], count: 0, print: 0 };
    s.apply(Event::FolderSynced { account: account.clone(), folder: "INBOX".into(), change: Box::new(change) });
    assert_eq!(marked_on_disk(&store, &account), [1], "marked again on disk");
    let key = MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid: 1 };
    assert!(s.summary(&key).is_some_and(|m| m.mentioned), "and in memory");
    done(s);
}

/// The mark is made on the list as the disk has it: a message filed in the folder since (a POP account's, by its
/// own thread), that the window wasn't told of yet, stays in it. The window's copy of the list, saved, took it out.
/// In a big folder, kept in pages, the mark is there once it's read again: only flags were kept beside the pages.
#[test]
fn a_mention_marked_leaves_the_rest_of_the_list_as_it_is_on_the_disk() {
    for before in [0u32, quatrelle_store::PAGE_MESSAGES as u32 + 10] {
        let (mut s, store, account) = kept_ahead("mention-disk");
        let add = |uids: std::ops::Range<u32>| {
            let mut st = store.load_folder(&account, "INBOX").unwrap();
            let key = |uid| MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid };
            st.messages.extend(uids.map(|uid| Summary { key: key(uid), subject: "Filed".into(), ..Default::default() }));
            store.save_folder(&account, "INBOX", &st).unwrap();
            st.messages.len()
        };
        add(3..4 + before);
        s.apply(Event::FolderChanged { account: account.clone(), folder: "INBOX".into() });
        // One more, not told yet; then the source of one comes.
        let all = add(20_000..20_001);
        let key = MessageKey { account: account.clone(), folder: "INBOX".into(), validity: 1, uid: 3 };
        s.apply(Event::Body { key: key.clone(), raw: OUTLOOK.as_bytes().to_vec() });
        assert!(s.summary(&key).is_some_and(|m| m.mentioned), "{before}: in the list in memory");
        let now = store.load_folder(&account, "INBOX").unwrap().messages;
        assert_eq!(now.len(), all, "{before}: what was filed meanwhile stays");
        let mut marked = marked_on_disk(&store, &account);
        marked.sort_unstable();
        assert_eq!(marked, [1, 3], "{before}: marked, on the disk");
        done(s);
    }
}
