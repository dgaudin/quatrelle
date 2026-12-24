// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a sent message's copy goes, and its delivery receipt, on IMAP with SMTP, POP and JMAP.

use quatrelle_model::job::{COPY_IN_SENT, SENT_WITHOUT_RECEIPT};
use quatrelle_model::{Security, ServerConfig};

use super::super::read_errors::{imap_account, worker};
use super::*;
use crate::fakes::{fake, fake_jmap};
use crate::smtp::tests::{Heard, scripted_heard};

const RAW: &[u8] = b"From: me@studio.example\r\nTo: zoe@studio.example\r\nSubject: Copy please\r\nMessage-ID: <c@studio.example>\r\n\r\nhi\r\n";

fn answers(command: &str) -> &'static str {
    match command.split(' ').next().unwrap_or_default() {
        "EHLO" => "250-scripted.example\r\n250 AUTH PLAIN\r\n",
        "AUTH" => "235 2.7.0 welcome\r\n",
        "MAIL" | "RCPT" | "." => "250 2.0.0 fine\r\n",
        "DATA" => "354 go on\r\n",
        "QUIT" => "221 2.0.0 closing\r\n",
        _ => "",
    }
}

fn said(pool: &Pool) -> Vec<Event> {
    std::iter::from_fn(|| pool.wait(Duration::from_millis(150))).collect()
}

fn notices(events: &[Event]) -> Vec<String> {
    events.iter().filter_map(|e| if let Event::Notice { message, .. } = e { Some(message.clone()) } else { None }).collect()
}

/// An IMAP account and its SMTP server, which offers no delivery receipts.
struct Imap {
    st: Arc<Mutex<fake::State>>,
    heard: Heard,
    store: Store,
    pool: Pool,
    w: Worker,
}

fn imap() -> Imap {
    let st = fake::State::new();
    let (port, heard) = scripted_heard(answers);
    let mut acc = imap_account(fake::serve_tcp(&st));
    acc.smtp = ServerConfig { host: "127.0.0.1".into(), port, security: Security::None };
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = worker(acc, "pw", &store, &pool);
    w.connect().unwrap();
    assert!(w.relist());
    Imap { st, heard, store, pool, w }
}

impl Imap {
    fn send(&mut self, options: SendOptions) -> Vec<Event> {
        let sent = options.copy.folder().map_or_else(|| "Sent".to_string(), str::to_string);
        self.w.send(1, RAW, "me@studio.example", &["zoe@studio.example".to_string()], Some(sent), options);
        said(&self.pool)
    }

    /// Each folder with the message in it.
    fn copies(&self) -> Vec<String> {
        let has = |b: &fake::Mailbox| b.msgs.iter().any(|m| String::from_utf8_lossy(&m.raw).contains("Subject: Copy please"));
        self.st.lock().unwrap().boxes.iter().filter(|b| has(b)).map(|b| b.name.clone()).collect()
    }
}

fn copy(copy: SentCopy) -> SendOptions {
    SendOptions { copy, ..Default::default() }
}

#[test]
fn imap_puts_the_copy_where_its_wanted() {
    let mut a = imap();
    let events = a.send(copy(SentCopy::None));
    assert_eq!((a.heard.messages(), a.copies()), (1, vec![]));
    assert_eq!(notices(&events), Vec::<String>::new());
    let events = a.send(copy(SentCopy::Folder("Archive".into())));
    assert_eq!((a.heard.messages(), a.copies()), (2, vec!["Archive".to_string()]));
    assert_eq!(notices(&events), Vec::<String>::new());
}

/// The folder chosen is gone: the message has gone, once, its copy is in Sent, and that's said.
#[test]
fn imap_falls_back_on_sent_and_says_so() {
    let mut a = imap();
    let events = a.send(copy(SentCopy::Folder("Nowhere".into())));
    assert_eq!((a.heard.messages(), a.copies()), (1, vec!["Sent".to_string()]));
    assert_eq!(notices(&events), [COPY_IN_SENT]);
}

/// Its server offers no receipts: from its window, the message isn't sent and the user is asked;
/// from the Outbox, where no one is there to be asked, it goes without one, once, and that's said.
#[test]
fn a_receipt_that_cant_be_had_is_said_before_the_message_goes() {
    let mut a = imap();
    let options = SendOptions { delivery_receipt: true, ..Default::default() };
    let events = a.send(options.clone());
    assert_eq!((a.heard.messages(), a.copies()), (0, vec![]));
    assert!(events.iter().any(|e| matches!(e, Event::NoReceipts { id: 1, .. })), "{events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::Sent { .. } | Event::Queued { .. } | Event::SendFailed { .. })), "{events:?}");
    let item = OutboxItem {
        id: 2,
        from: "me@studio.example".into(),
        recipients: vec!["zoe@studio.example".into()],
        sent_folder: Some("Sent".into()),
        options,
        ..Default::default()
    };
    a.store.outbox_add("a1", &item, RAW).unwrap();
    a.w.flush_outbox();
    a.w.flush_outbox();
    let events = said(&a.pool);
    assert_eq!((a.heard.messages(), a.copies()), (1, vec!["Sent".to_string()]));
    assert_eq!(notices(&events), [SENT_WITHOUT_RECEIPT]);
}

/// A JMAP server that takes receipts, or not.
fn jmap(receipts: bool) -> (fake_jmap::Server, Pool, Worker) {
    let mut d = fake_jmap::Data::default();
    d.receipts = receipts;
    d.mailbox("Inbox", None, Some("inbox"));
    d.mailbox("Sent", None, Some("sent"));
    d.mailbox("Projects", None, None);
    let server = fake_jmap::serve(d);
    let user = fake_jmap::USER;
    let acc = AccountConfig { id: "a1".into(), email: user.into(), username: user.into(), jmap: Some(server.base.clone()), ..Default::default() };
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = worker(acc, fake_jmap::PASSWORD, &store, &pool);
    w.connect().unwrap();
    assert!(w.relist());
    (server, pool, w)
}

/// The names of the folders the server keeps a message in.
fn kept_in(server: &fake_jmap::Server) -> Vec<String> {
    let d = server.data.lock().unwrap();
    d.emails.iter().flat_map(|e| e.mailboxes.iter()).filter_map(|id| d.mailboxes.iter().find(|m| m.id == *id)).map(|m| m.name.clone()).collect()
}

#[test]
fn jmap_is_asked_for_the_receipt_and_told_where_the_copy_goes() {
    let to = ["zoe@studio.example".to_string()];
    let (server, pool, mut w) = jmap(true);
    w.send(1, RAW, fake_jmap::USER, &to, Some("Sent".into()), SendOptions { delivery_receipt: true, copy: SentCopy::Folder("Projects".into()) });
    assert_eq!(kept_in(&server), ["Projects"]);
    let envelope = server.data.lock().unwrap().envelopes.remove(0);
    assert_eq!(envelope["mailFrom"]["parameters"], serde_json::json!({"RET": "HDRS", "ENVID": "c@studio.example"}));
    assert_eq!(envelope["rcptTo"][0]["parameters"]["NOTIFY"], "SUCCESS,FAILURE,DELAY");
    // Nothing of it for a message that asks for nothing; no copy: gone with its submission.
    w.send(2, RAW, fake_jmap::USER, &to, Some("Sent".into()), copy(SentCopy::None));
    let envelope = server.data.lock().unwrap().envelopes.remove(0);
    assert!(envelope["mailFrom"].get("parameters").is_none() && envelope["rcptTo"][0].get("parameters").is_none(), "{envelope}");
    assert_eq!(kept_in(&server), ["Projects"]);
    // The folder chosen is gone: in Sent, said.
    said(&pool);
    w.send(3, RAW, fake_jmap::USER, &to, Some("Sent".into()), copy(SentCopy::Folder("Nowhere".into())));
    assert_eq!(kept_in(&server), ["Projects", "Sent"]);
    assert_eq!(notices(&said(&pool)), [COPY_IN_SENT]);
    assert_eq!(server.data.lock().unwrap().submissions.len(), 3);
}

/// A server that doesn't say it takes receipts is never given the message: nothing stored, nothing
/// submitted.
#[test]
fn jmap_without_receipts_says_so_before_sending() {
    let (server, pool, mut w) = jmap(false);
    let options = SendOptions { delivery_receipt: true, ..Default::default() };
    w.send(1, RAW, fake_jmap::USER, &["zoe@studio.example".to_string()], Some("Sent".into()), options);
    assert!(said(&pool).iter().any(|e| matches!(e, Event::NoReceipts { id: 1, .. })));
    assert!(server.data.lock().unwrap().submissions.is_empty() && kept_in(&server).is_empty());
}
