// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail taken out of Junk Email, wherever that was done, isn't put back there by the level; and
//! what a level waits for before it files the mail of an account.

use quatrelle_model::{EmailAddress, Folder, MessageKey, SyncStatus};
use quatrelle_store::FolderState;

use super::*;

/// A computer with the account `level` files junk for: Inbox, Junk, Sent (read once) and Films.
struct Pc {
    s: Session,
    id: String,
}

fn stranger(n: u32) -> Summary {
    Summary {
        from: EmailAddress::new("Someone", "someone@unknown.example"),
        to: vec![EmailAddress::new("", "riley@contoso.example")],
        subject: format!("Offer {n}"),
        message_id: format!("<offer{n}@unknown.example>"),
        date: NOW,
        received: NOW,
        ..Default::default()
    }
}

impl Pc {
    fn new(level: &str) -> Pc {
        let mut pc = Pc::before_sent(level);
        pc.sent_read();
        pc
    }

    /// Its Sent Items not read yet.
    fn before_sent(level: &str) -> Pc {
        let mut s = Session::open(Some(Store::memory()), quatrelle_model::dates::Clock::new(NOW, 0));
        let add = json!({"email": "riley@contoso.example", "ews": "mail.contoso.example", "username": "CONTOSO\\riley", "password": "pw"});
        let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
        let f = |path: &str, role, total| Folder { account: id.clone(), path: path.into(), role, selectable: true, total, ..Default::default() };
        let folders =
            vec![f("INBOX", FolderRole::Inbox, 1), f("Junk", FolderRole::Junk, 0), f("Sent", FolderRole::Sent, 1), f("Films", FolderRole::Other, 0)];
        s.store.as_ref().unwrap().save_folders(&id, &folders).unwrap();
        s.apply(Event::Folders { account: id.clone(), folders });
        s.apply(Event::Status { account: id.clone(), status: SyncStatus::Syncing { folder: "INBOX".into() } });
        s.run("junk.level", &json!({"level": level})).unwrap();
        let mut pc = Pc { s, id };
        pc.put("INBOX", 1, Summary { from: EmailAddress::new("", "first@unknown.example"), ..stranger(0) });
        pc.people_known();
        pc
    }

    /// The new mail read into the address book and the people gathered, as the window's frames do.
    fn people_known(&mut self) {
        self.s.contacts_step(usize::MAX);
        self.s.keep_senders_quietly();
    }

    fn sent_read(&mut self) {
        let to = vec![EmailAddress::new("Pat", "pat@friends.example")];
        self.put("Sent", 1, Summary { from: EmailAddress::new("", "riley@contoso.example"), to, ..stranger(999) });
        self.people_known();
    }

    /// The server has this message there now, under this number, and it's synced here.
    fn put(&mut self, folder: &str, uid: u32, m: Summary) {
        self.take(folder, &m.message_id);
        let store = self.s.store.clone().unwrap();
        let mut st: FolderState = store.load_folder(&self.id, folder).unwrap();
        st.validity = 1;
        let key = MessageKey { account: self.id.clone(), folder: folder.into(), validity: 1, uid };
        st.messages.insert(0, Summary { key, ..m });
        store.save_folder(&self.id, folder, &st).unwrap();
        self.s.apply(Event::FolderChanged { account: self.id.clone(), folder: folder.into() });
    }

    /// The server hasn't it there any more.
    fn take(&mut self, folder: &str, message_id: &str) {
        let store = self.s.store.clone().unwrap();
        let mut st: FolderState = store.load_folder(&self.id, folder).unwrap();
        st.validity = 1;
        st.messages.retain(|m| m.message_id != message_id);
        store.save_folder(&self.id, folder, &st).unwrap();
        self.s.apply(Event::FolderChanged { account: self.id.clone(), folder: folder.into() });
    }

    /// Where the server was asked to move mail to since the last time.
    fn moved_to(&mut self) -> Vec<String> {
        let jobs = self.s.take_jobs().into_iter();
        jobs.filter_map(|j| if let Job::Apply { op: Op::Move { to, .. }, .. } = j { Some(to) } else { None }).collect()
    }

    /// Selects the message in its folder.
    fn choose(&mut self, folder: &str, subject: &str) {
        self.s.run("folder.open", &json!({"account": self.id, "folder": folder})).unwrap();
        let key = key_of(&self.s, subject);
        self.s.run("list.select", &key).unwrap();
    }
}

#[test]
fn mail_taken_out_of_junk_here_stays_out() {
    let mut pc = Pc::new("lists");
    pc.moved_to();
    pc.put("INBOX", 10, stranger(1));
    assert_eq!(pc.moved_to(), ["Junk"], "filed once");
    pc.take("INBOX", &stranger(1).message_id);
    pc.put("Junk", 1, stranger(1));
    pc.choose("Junk", "Offer 1");
    pc.s.run("mail.notJunk", &json!({})).unwrap();
    assert_eq!(pc.moved_to(), ["INBOX"]);
    pc.take("Junk", &stranger(1).message_id);
    pc.put("INBOX", 11, stranger(1));
    assert_eq!(pc.moved_to(), [""; 0], "the user took it out: it stays");
    // Dragged there from any other folder: the user wants it there.
    pc.put("Films", 1, stranger(2));
    pc.choose("Films", "Offer 2");
    pc.s.run("mail.move", &json!({"folder": "INBOX"})).unwrap();
    pc.moved_to();
    pc.take("Films", &stranger(2).message_id);
    pc.put("INBOX", 12, stranger(2));
    assert_eq!(pc.moved_to(), [""; 0]);
    // Another message is looked at, one that borrows a Message-ID too.
    pc.put("INBOX", 13, stranger(3));
    pc.put("INBOX", 14, Summary { subject: "Another offer".into(), ..stranger(1) });
    assert_eq!(pc.moved_to(), ["Junk", "Junk"]);
}

/// Taken out on a phone or in a webmail: this computer only sees it leave Junk and come to the
/// Inbox. It was the server's filter that put it there, or another computer; also after a restart,
/// and when the mail was in Junk before the level was chosen.
#[test]
fn mail_taken_out_of_junk_elsewhere_stays_out() {
    let mut pc = Pc::new("none");
    pc.put("Junk", 1, stranger(1));
    pc.s.run("junk.level", &json!({"level": "lists"})).unwrap();
    pc.put("Junk", 2, stranger(2));
    pc.moved_to();
    for n in [1, 2] {
        pc.take("Junk", &stranger(n).message_id);
        pc.put("INBOX", 20 + n, stranger(n));
    }
    assert_eq!(pc.moved_to(), [""; 0]);
    pc.put("Junk", 3, stranger(3));
    pc.take("Junk", &stranger(3).message_id);
    pc.put("Junk", 4, stranger(6));
    let store = pc.s.store.clone();
    pc.s = Session::open(store, quatrelle_model::dates::Clock::new(NOW + 60, 0));
    // The settings come once it's open, as the window reads them.
    pc.s.prefs.junk_level = crate::JunkLevel::Lists;
    pc.s.junk_level_chosen();
    pc.people_known();
    pc.s.take_jobs();
    pc.put("INBOX", 30, stranger(3));
    pc.take("Junk", &stranger(6).message_id);
    pc.put("INBOX", 33, stranger(6));
    assert_eq!(pc.moved_to(), [""; 0], "remembered over a restart");
    // Read elsewhere before it came here: someone looked at it, and left it there.
    let mut read = stranger(4);
    read.flags.seen = true;
    pc.put("INBOX", 34, read);
    assert_eq!(pc.moved_to(), [""; 0]);
    pc.put("INBOX", 35, stranger(5));
    assert_eq!(pc.moved_to(), ["Junk"], "the level is still on");
}

/// One computer files what the other, where its list is a safe recipient, takes out: once each.
#[test]
fn two_computers_do_not_send_a_message_to_and_fro() {
    let (mut files, mut frees) = (Pc::new("lists"), Pc::new("high"));
    frees.s.run("junk.edit", &json!({"list": "recipients", "entry": "films@lists.example.org"})).unwrap();
    let m = Summary { cc: vec![EmailAddress::new("", "films@lists.example.org")], ..stranger(1) };
    files.moved_to();
    frees.moved_to();
    let mut moves = 0;
    let mut at = "INBOX".to_string();
    for uid in 100..110 {
        let from = if at == "INBOX" { "Junk" } else { "INBOX" };
        let mut to = Vec::new();
        for pc in [&mut files, &mut frees] {
            pc.take(from, &m.message_id);
            pc.put(&at, uid, m.clone());
            to.extend(pc.moved_to());
        }
        let Some(next) = to.pop() else { break };
        at = next;
        moves += 1;
    }
    assert_eq!((moves, at.as_str()), (2, "INBOX"), "filed, taken out, and left there");
}

#[test]
fn what_is_remembered_is_bounded_and_goes_with_the_account() {
    let mut pc = Pc::new("lists");
    let store = pc.s.store.clone().unwrap();
    let kept = |id: &str| store.load_account_doc::<serde_json::Value>(id, "junked.json").unwrap()["seen"].as_object().map_or(0, |o| o.len());
    let key = |uid| MessageKey { account: pc.id.clone(), folder: "Junk".into(), validity: 1, uid };
    let messages = (1..=6000).map(|n| Summary { key: key(n), ..stranger(n) }).collect();
    store.save_folder(&pc.id, "Junk", &FolderState { validity: 1, messages, ..Default::default() }).unwrap();
    pc.s.apply(Event::FolderChanged { account: pc.id.clone(), folder: "Junk".into() });
    assert_eq!(kept(&pc.id), 5000);
    // The one seen last is among them; a month later, only what's seen then is.
    pc.s.clock.now += 40 * 86_400;
    pc.put("Junk", 7000, Summary { date: NOW + 40 * 86_400, received: NOW + 40 * 86_400, ..stranger(7000) });
    assert_eq!(kept(&pc.id), 1);
    let id = pc.id.clone();
    pc.s.run("account.remove", &json!({"account": id})).unwrap();
    assert_eq!(kept(&id), 0);
}

/// The first sync of an account reads its Inbox before its Sent Items: who the user writes to
/// from it isn't known yet, so nothing of its mail is filed.
#[test]
fn an_account_whose_sent_items_were_not_read_has_no_junk_filed() {
    let mut pc = Pc::before_sent("lists");
    pc.moved_to();
    let pat = |n| Summary { from: EmailAddress::new("Pat", "pat@friends.example"), ..stranger(n) };
    pc.put("INBOX", 10, pat(1));
    pc.put("INBOX", 11, stranger(2));
    assert_eq!(pc.moved_to(), [""; 0], "who is known can't be told");
    pc.sent_read();
    pc.put("INBOX", 12, pat(3));
    assert_eq!(pc.moved_to(), [""; 0], "someone written to");
    pc.put("INBOX", 13, stranger(4));
    assert_eq!(pc.moved_to(), ["Junk"]);
}

/// The mailing list made safe is the one the message came through, not whoever else it was
/// written to; and only those the user was asked about are added.
#[test]
fn the_list_a_message_came_through_is_the_one_made_safe() {
    let mut pc = Pc::new("none");
    let to = |list_id: &str, others: &[&str]| Summary {
        to: ["riley@contoso.example"].iter().chain(others).map(|a| EmailAddress::new("", *a)).collect(),
        list_id: list_id.into(),
        ..stranger(1)
    };
    let mut added = |m: Summary, asked: serde_json::Value| {
        pc.put("INBOX", 10, m);
        pc.choose("INBOX", "Offer 1");
        pc.s.run("junk.neverBlockList", &asked).map(|v| v["added"].clone())
    };
    let both = ["sam@contoso.example", "films@lists.example.org"];
    assert_eq!(added(to("Films <films.lists.example.org>", &both), json!({})).unwrap(), json!(["films@lists.example.org"]));
    // The list's identifier of another domain than its address: by its name.
    assert_eq!(added(to("films.example.net", &both), json!({})).unwrap(), json!(["films@lists.example.org"]));
    // None said: the first, which the window names.
    assert_eq!(added(to("", &both), json!({"lists": ["sam@contoso.example"]})).unwrap(), json!(["sam@contoso.example"]));
    assert!(added(to("", &both), json!({"lists": ["other@example.org"]})).is_err(), "not the one asked about");
    assert!(matches!(added(to("", &both), json!({"lists": 3})), Err(CmdError::Params(_))));
}
