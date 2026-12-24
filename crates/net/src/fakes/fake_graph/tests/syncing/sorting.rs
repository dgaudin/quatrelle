// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Categories, Focused and Other over the fake Graph server: read with the mail and its changes,
//! written without losing what another device put on, and what a server refuses or leaves out.

use quatrelle_model::{Flags, MessageKey, OTHER, Op, Summary, keyword_for};

use super::*;
use crate::graph::{Client, apply_remote, list_folders, master_categories, sync_folder};
use crate::jmap::State;

/// An Inbox of two messages ("one" and "two"), listed by a client over a cache of its own.
struct Box365 {
    server: Server,
    store: Store,
    c: Client,
    st: State,
    ids: [String; 2],
}

fn mailbox(categories: &[&str]) -> Box365 {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let ids = ["one", "two"].map(|s| {
        let raw = format!("From: a@x.example\r\nSubject: {s}\r\nMessage-ID: <{s}@x>\r\n\r\nx\r\n");
        d.deliver(&inbox, raw.as_bytes(), false, "2024-05-01T09:00:00Z")
    });
    d.messages[0].categories = categories.iter().map(|c| c.to_string()).collect();
    let server = serve(d);
    let c = Client::connect(&server.base, TOKEN).unwrap();
    let mut st = State::on_its_own();
    list_folders(&c, &mut st, "a1", &[]).unwrap();
    Box365 { server, store: Store::memory(), c, st, ids }
}

impl Box365 {
    fn sync(&mut self) {
        let opts = crate::sync::SyncOptions { prefetch: 0, ..Default::default() };
        sync_folder(&self.c, &mut self.st, &self.store, "a1", "INBOX", &opts).unwrap();
    }

    fn msg(&self, subject: &str) -> Summary {
        self.store.load_folder("a1", "INBOX").unwrap().messages.into_iter().find(|m| m.subject == subject).unwrap()
    }

    fn data(&self) -> std::sync::MutexGuard<'_, Data> {
        self.server.data.lock().unwrap()
    }

    /// The categories "one" has on the server.
    fn there(&self) -> Vec<String> {
        self.data().message(&self.ids[0]).unwrap().categories.clone()
    }

    fn apply(&self, op: Op) -> crate::Result<()> {
        apply_remote(&self.c, &self.st, &op)
    }

    /// The list as a version that didn't read categories left it: "one" carrying `keywords` put on
    /// here, and a delta link that says neither categories nor Other.
    fn as_before(&mut self, keywords: &[&str]) {
        self.sync();
        let mut fs = self.store.load_folder("a1", "INBOX").unwrap();
        for m in &mut fs.messages {
            let mine = if m.subject == "one" { keywords.iter().map(|k| k.to_string()).collect() } else { Vec::new() };
            m.flags = Flags { keywords: mine, ..Default::default() };
        }
        self.store.save_folder("a1", "INBOX", &fs).unwrap();
        let id = self.st.mailbox("INBOX").unwrap().to_string();
        let old = self.c.get(&format!("/me/mailFolders/{id}/messages/delta?$select=id,isRead")).unwrap();
        self.st.deltas.insert(id, old["@odata.deltaLink"].as_str().unwrap().to_string());
        self.st.delta_sorts.clear();
    }
}

fn set(key: &MessageKey, name: &str, on: bool) -> Op {
    Op::SetKeyword { keys: vec![key.clone()], keyword: keyword_for(name), on, name: Some(name.into()) }
}

/// Read as the folder is listed, then as Outlook changes them; taken off there, off here.
#[test]
fn categories_and_other_come_with_the_mail_and_its_changes() {
    let mut b = mailbox(&["Work", "Été"]);
    b.sync();
    let f = b.msg("one").flags;
    assert!(f.server_says("Work") && f.has("work") && f.has(&keyword_for("Été")) && !f.has(OTHER), "{f:?}");
    {
        let mut d = b.data();
        d.messages[0].categories = vec!["Clients".into()];
        d.messages[0].other = true;
        d.calls.clear();
    }
    b.sync();
    let f = b.msg("one").flags;
    assert_eq!((f.keywords.clone(), f.server_categories.clone()), (vec![OTHER.to_string(), "clients".into()], Some(vec!["clients".into()])));
    assert!(!b.data().calls.iter().any(|c| c.contains("/messages?")), "by its changes alone");
    b.data().messages[0].other = false;
    b.sync();
    assert!(!b.msg("one").flags.has(OTHER));
}

/// The first sync after the update: the folder is listed once more, what was put on here stays
/// with what the mailbox has, and nothing is sent. Once said by the mailbox, one it no longer
/// says goes; one it never said still stays.
#[test]
fn categories_kept_here_before_are_neither_lost_nor_sent() {
    let mut b = mailbox(&["Work"]);
    b.as_before(&["plans", "$Pinned"]);
    b.sync();
    let f = b.msg("one").flags;
    assert!(f.has("work") && f.has("plans") && f.pinned(), "{f:?}");
    assert!(f.server_says("Work") && !f.server_says("Plans"), "{f:?}");
    assert!(b.msg("two").flags.server_categories.is_some(), "said to have none");
    assert!(!b.data().calls.iter().any(|c| c.starts_with("PATCH")), "nothing written");
    // Listed once, not at each sync.
    b.data().calls.clear();
    b.sync();
    assert!(!b.data().calls.iter().any(|c| c.contains("/messages?")));
    b.data().messages[0].categories.clear();
    b.sync();
    let f = b.msg("one").flags;
    assert!(!f.has("work") && f.has("plans") && f.pinned(), "{f:?}");
}

/// The state read back: which links say categories is kept, and a version before, which doesn't
/// know of it, writes a state that has its folders listed once more.
#[test]
fn which_links_say_categories_is_kept_with_them() {
    let mut b = mailbox(&[]);
    b.sync();
    let id = b.st.mailbox("INBOX").unwrap().to_string();
    let mut v = serde_json::to_value(&b.st).unwrap();
    assert!(serde_json::from_value::<State>(v.clone()).unwrap().delta_sorts.contains(&id));
    v.as_object_mut().unwrap().remove("delta_sorts");
    let before: State = serde_json::from_value(v).unwrap();
    assert!(before.deltas.contains_key(&id) && before.delta_sorts.is_empty());
    b.st.drop_delta(&id);
    assert!(b.st.delta_sorts.is_empty());
}

/// Put on and taken off here: what another device put on since the last sync stays, one put on
/// between the reading and the writing too, and a change made twice comes out the same.
#[test]
fn a_category_changed_here_leaves_the_others() {
    let mut b = mailbox(&["Work"]);
    b.sync();
    let key = b.msg("one").key;
    b.data().messages[0].categories.push("From the phone".into());
    b.apply(set(&key, "Plans", true)).unwrap();
    assert_eq!(b.there(), ["Work", "From the phone", "Plans"]);
    b.apply(set(&key, "plans", true)).unwrap();
    assert_eq!(b.there(), ["Work", "From the phone", "Plans"], "made again");
    b.data().sorting.meanwhile = Some("Just now".into());
    b.apply(set(&key, "WORK", false)).unwrap();
    assert_eq!(b.there(), ["From the phone", "Plans", "Just now"]);
    // A name of theirs no list here would show is left as it is.
    b.data().messages[0].categories.push("a\u{202e}b".into());
    b.apply(set(&key, "Plans", false)).unwrap();
    assert_eq!(b.there(), ["From the phone", "Just now", "a\u{202e}b"]);
    // A pin, or a keyword that is no category, isn't the mailbox's.
    b.data().calls.clear();
    b.apply(Op::SetKeyword { keys: vec![key], keyword: "$Pinned".into(), on: true, name: None }).unwrap();
    assert!(b.data().calls.is_empty());
}

/// A server that doesn't say which categories a message has: they aren't written over, those kept
/// here stay, and the change is refused in words. One refused leaves the other message changed.
#[test]
fn categories_not_said_are_not_written_over() {
    let mut b = mailbox(&["Work"]);
    b.sync();
    let (one, two) = (b.msg("one").key, b.msg("two").key);
    b.data().sorting.unsaid = true;
    let e = b.apply(set(&one, "Plans", true)).unwrap_err();
    assert!(e.to_string().contains(crate::graph::CATEGORIES_UNSAID), "{e}");
    assert_eq!(b.there(), ["Work"]);
    b.data().messages[0].read = true;
    b.sync();
    let f = b.msg("one").flags;
    assert!(f.seen && f.has("work") && f.server_says("Work"), "{f:?}");
    b.data().sorting.unsaid = false;
    let both = Op::SetKeyword { keys: vec![one, two], keyword: "plans".into(), on: true, name: Some("Plans".into()) };
    let refused = format!("PATCH /me/messages/{}", b.ids[0]);
    b.data().forbid.push(refused);
    assert!(b.apply(both).is_err());
    let d = b.data();
    assert_eq!((d.messages[0].categories.len(), d.messages[1].categories.clone()), (1, vec!["Plans".to_string()]));
}

/// To Other and back, one message; a sender always, once per address however often it's asked;
/// an address that is none, and a refusal, are said.
#[test]
fn focused_and_other_are_written() {
    let mut b = mailbox(&["Work"]);
    b.sync();
    let keys = vec![b.msg("one").key];
    let to = |on: bool, sender: Option<&str>| Op::SetKeyword { keys: keys.clone(), keyword: OTHER.into(), on, name: sender.map(Into::into) };
    b.apply(to(true, None)).unwrap();
    assert!(b.data().messages[0].other && !b.data().messages[1].other);
    assert!(b.data().sorting.overrides.is_empty() && b.there() == ["Work"]);
    b.sync();
    assert!(b.msg("one").flags.has(OTHER));
    b.apply(to(false, Some("a@x.example"))).unwrap();
    b.apply(to(false, Some("a@x.example"))).unwrap();
    assert!(!b.data().messages[0].other);
    assert_eq!(b.data().sorting.overrides, [("a@x.example".to_string(), "focused".to_string())]);
    assert!(b.apply(to(true, Some("x\r\nevil"))).is_err());
    assert_eq!(b.data().sorting.posted, 2, "never asked");
    b.data().forbid.push("POST /me/inferenceClassification".into());
    assert!(b.apply(to(true, Some("b@x.example"))).unwrap_err().to_string().contains("403"));
}

/// The mailbox's list with its colours, hostile names left out; refused, the names the Inbox's
/// mail carries, no more permission being asked for.
#[test]
fn the_category_list_or_the_names_in_use() {
    let b = mailbox(&["Work", "a\nb", "work"]);
    b.data().sorting.master = [("Red", "preset0"), ("Plain", "none"), ("red", "preset3"), ("x\u{2066}y", "preset1"), ("", "preset1")]
        .map(|(n, c)| (n.into(), c.into()))
        .to_vec();
    let color = quatrelle_model::organize::outlook_color(0);
    assert_eq!(master_categories(&b.c).unwrap(), [("Red".to_string(), color), ("Plain".to_string(), None)]);
    b.data().sorting.master = (0..2000).map(|i| (format!("c{i}"), "preset1".into())).collect();
    assert_eq!(master_categories(&b.c).unwrap().len(), 500);
    b.data().forbid.push("GET /me/outlook/masterCategories".into());
    assert_eq!(master_categories(&b.c).unwrap(), [("Work".to_string(), None)]);
}
