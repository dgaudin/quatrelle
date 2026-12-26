// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Junk Email's levels and its safe recipients.

use quatrelle_model::{EmailAddress, MessageKind};

use super::*;

const LIST: &str = "films@lists.example.org";

/// Someone unknown, writing to the sample's user alone; changed by `with`.
fn arrive(s: &mut Session, folder: &str, subject: &str, with: impl FnOnce(&mut Summary)) {
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder("sample", folder).unwrap();
    let mut m = store.load_folder("sample", "INBOX").unwrap().messages[0].clone();
    // Never one used before: a server gives each number once, even that of a message gone.
    static UID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(5000);
    let uid = UID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    m.key = quatrelle_model::MessageKey { folder: folder.into(), uid, validity: st.validity, ..m.key };
    m.from = EmailAddress::new("Someone", "someone@unknown.example");
    m.to = vec![EmailAddress::new("", s.account("sample").unwrap().config.email.clone())];
    m.cc.clear();
    m.subject = subject.into();
    m.message_id = format!("{subject}@level.example").replace(' ', ".");
    m.in_reply_to.clear();
    m.references.clear();
    m.flags = Default::default();
    (m.bulk, m.marked_junk, m.kind) = (false, false, MessageKind::default());
    m.date = NOW;
    m.received = NOW;
    with(&mut m);
    st.messages.insert(0, m);
    store.save_folder("sample", folder, &st).unwrap();
    s.apply(Event::FolderChanged { account: "sample".into(), folder: folder.into() });
}

fn junk_path(s: &Session) -> String {
    s.account("sample").and_then(|a| a.folder(FolderRole::Junk)).map(|f| f.path.clone()).unwrap()
}

fn has(s: &mut Session, folder: &str, subject: &str) -> bool {
    s.folder_state("sample", folder).messages.iter().any(|m| m.subject == subject)
}

fn filed(s: &mut Session, subject: &str) -> bool {
    let junk = junk_path(s);
    let (in_junk, in_inbox) = (has(s, &junk, subject), has(s, "INBOX", subject));
    assert!(in_junk != in_inbox, "{subject}: in one of them");
    in_junk
}

/// Mail of every sort, and what of it went to Junk.
fn sorted(s: &mut Session, level: &str) -> Vec<&'static str> {
    s.run("junk.level", &json!({"level": level})).unwrap();
    s.take_new_mail();
    let name = |what: &str| format!("{level} {what}");
    let own = s.account("sample").unwrap().config.email.clone();
    arrive(s, "INBOX", &name("plain"), |_| {});
    arrive(s, "INBOX", &name("marked"), |m| m.marked_junk = true);
    arrive(s, "INBOX", &name("bulk"), |m| m.bulk = true);
    arrive(s, "INBOX", &name("not to me"), |m| m.to = vec![EmailAddress::new("", "undisclosed@unknown.example")]);
    // Nobody the user knows, whatever else it looks like.
    arrive(s, "INBOX", &name("known"), |m| {
        m.from = EmailAddress::new("Known", "known@friends.example");
        (m.bulk, m.marked_junk) = (true, true);
    });
    arrive(s, "INBOX", &name("own"), |m| m.from = EmailAddress::new("", own));
    arrive(s, "INBOX", &name("safe"), |m| {
        m.from = EmailAddress::new("", "news@shop.example");
        m.marked_junk = true;
    });
    arrive(s, "INBOX", &name("list"), |m| {
        m.cc = vec![EmailAddress::new("", LIST.to_uppercase())];
        m.marked_junk = true;
    });
    arrive(s, "INBOX", &name("bounce"), |m| {
        m.kind = MessageKind::NotDelivered;
        (m.bulk, m.marked_junk) = (true, true);
    });
    arrive(s, "INBOX", &name("old"), |m| {
        (m.date, m.received) = (NOW - 200_000, NOW - 200_000);
        m.marked_junk = true;
    });
    let all = ["plain", "marked", "bulk", "not to me", "known", "own", "safe", "list", "bounce", "old"];
    let gone: Vec<&str> = all.into_iter().filter(|w| filed(s, &name(w))).collect();
    let told: Vec<String> = s.take_new_mail().into_iter().map(|m| m.subject).collect();
    assert!(gone.iter().all(|w| !told.contains(&name(w))), "what is filed isn't announced: {told:?}");
    gone
}

fn session(tag: &str) -> Session {
    let mut s = sample_session(tag);
    s.run("contact.create", &json!({"name": "Known", "emails": ["known@friends.example"]})).unwrap();
    s.run("junk.edit", &json!({"list": "safe", "entry": "@shop.example"})).unwrap();
    s.run("junk.edit", &json!({"list": "recipients", "entry": LIST})).unwrap();
    s.keep_senders();
    s
}

#[test]
fn each_level_files_what_it_says_and_never_the_people_known() {
    let mut s = session("junk-levels");
    assert_eq!(s.prefs.junk_level, crate::JunkLevel::None, "nothing more than before, at first");
    assert_eq!(sorted(&mut s, "none"), [""; 0]);
    assert_eq!(sorted(&mut s, "low"), ["marked"]);
    assert_eq!(sorted(&mut s, "high"), ["marked", "bulk", "not to me"]);
    assert_eq!(sorted(&mut s, "lists"), ["plain", "marked", "bulk", "not to me"]);
    // Elsewhere than in the Inbox (a rule on the server put it there), nothing is looked at.
    s.run("folder.create", &json!({"account": "sample", "name": "Sorted"})).unwrap();
    arrive(&mut s, "Sorted", "first", |_| {});
    arrive(&mut s, "Sorted", "elsewhere", |m| m.marked_junk = true);
    assert!(has(&mut s, "Sorted", "elsewhere"));
    // Not a level: refused, the one chosen stays.
    assert!(matches!(s.run("junk.level", &json!({"level": "most"})), Err(CmdError::Params(_))));
    assert_eq!(s.run("junk.lists", &json!({})).unwrap()["level"], "lists");
    done(s);
}

/// As the app starts, the mail comes before the address book is read: it waits, and is filed then.
#[test]
fn mail_that_comes_before_the_address_book_is_read_waits_for_it() {
    let mut s = sample_session("junk-level-early");
    s.run("junk.level", &json!({"level": "low"})).unwrap();
    assert!(s.senders.is_none(), "nobody is known yet");
    arrive(&mut s, "INBOX", "early junk", |m| m.marked_junk = true);
    arrive(&mut s, "INBOX", "early mail", |_| {});
    assert!(!filed(&mut s, "early junk"), "nothing filed blindly");
    s.keep_senders();
    assert!(filed(&mut s, "early junk") && !filed(&mut s, "early mail"));
    assert_eq!(s.take_new_mail().into_iter().map(|m| m.subject).collect::<Vec<_>>(), ["early mail"]);
    done(s);
}

#[test]
fn a_mailing_list_written_to_is_a_safe_recipient() {
    let mut s = session("junk-recipients");
    s.run("junk.edit", &json!({"list": "recipients", "entry": LIST, "on": false})).unwrap();
    s.run("junk.level", &json!({"level": "high"})).unwrap();
    let to_list = |m: &mut Summary| {
        m.to.push(EmailAddress::new("Films", LIST));
        m.bulk = true;
    };
    arrive(&mut s, "INBOX", "first of the list", to_list);
    assert!(filed(&mut s, "first of the list"));
    // From Junk, the list is trusted: the user's own address is never taken for one.
    let junk = junk_path(&s);
    s.run("folder.open", &json!({"account": "sample", "folder": junk})).unwrap();
    let k = key_of(&s, "first of the list");
    s.run("list.select", &k).unwrap();
    assert_eq!(s.run("junk.neverBlockList", &json!({})).unwrap()["added"], json!([LIST]));
    assert!(!filed(&mut s, "first of the list"), "and its mail is back in the Inbox");
    arrive(&mut s, "INBOX", "second of the list", to_list);
    assert!(!filed(&mut s, "second of the list"));
    // The server's filter put one in Junk: it comes back; a blocked sender's doesn't.
    arrive(&mut s, &junk, "misfiled", to_list);
    assert!(!filed(&mut s, "misfiled"));
    s.run("junk.edit", &json!({"list": "blocked", "entry": "someone@unknown.example"})).unwrap();
    arrive(&mut s, "INBOX", "blocked in the list", to_list);
    assert!(filed(&mut s, "blocked in the list"));
    // Written to the user alone: there's no list to add.
    arrive(&mut s, "INBOX", "to me", |m| m.from = EmailAddress::new("", "known@friends.example"));
    s.run("folder.open", &json!({"account": "sample", "folder": "INBOX"})).unwrap();
    let k = key_of(&s, "to me");
    s.run("list.select", &k).unwrap();
    assert!(matches!(s.run("junk.neverBlockList", &json!({})), Err(CmdError::Failed(_))));
    assert_eq!(s.prefs.safe_recipients.len(), 1);
    done(s);
}

/// Settings of before, of a version to come, or damaged: read, at the level that files least.
#[test]
fn a_level_not_known_here_reads_as_the_default() {
    for (text, level) in [
        ("{}", crate::JunkLevel::None),
        (r#"{"junkLevel": "high"}"#, crate::JunkLevel::High),
        (r#"{"junkLevel": "learned"}"#, crate::JunkLevel::None),
        (r#"{"junkLevel": {"a": 1}}"#, crate::JunkLevel::None),
    ] {
        let p: crate::Prefs = serde_json::from_str(text).unwrap();
        assert_eq!(p.junk_level, level, "{text}");
    }
    let p = crate::Prefs { junk_level: crate::JunkLevel::Lists, ..Default::default() };
    assert_eq!(serde_json::from_str::<crate::Prefs>(&serde_json::to_string(&p).unwrap()).unwrap().junk_level, p.junk_level);
}
