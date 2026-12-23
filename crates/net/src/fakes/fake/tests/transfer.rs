// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail copied within an account, and copied or moved between two, over the fake servers: what
//! these tests share. A [`Peer`] is an account of one kind with its server, an Inbox and a
//! folder "Work", asked the same things whatever its protocol.

use super::*;
use crate::fakes::{fake_ews, fake_graph, fake_jmap};
use quatrelle_model::Summary;
use quatrelle_model::job::transfer;

mod by_rule;
mod copy_op;
mod cuts;
mod deposit;
mod followed;
mod graph_large;
mod graph_left;
mod graph_protected;
mod hostile;
mod kept;
mod limits;
mod new_folder;
mod pairs;
mod read;
mod session;
mod undoing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Imap,
    Jmap,
    Ews,
    Graph,
    Local,
}

const ALL: [Kind; 5] = [Kind::Imap, Kind::Jmap, Kind::Ews, Kind::Graph, Kind::Local];
const SERVERS: [Kind; 4] = [Kind::Imap, Kind::Jmap, Kind::Ews, Kind::Graph];

enum Server {
    Imap(Arc<Mutex<State>>, u16),
    Jmap(fake_jmap::Server),
    Ews(fake_ews::Server),
    Graph(fake_graph::Server),
    Local,
}

/// A message as an account holds it.
#[derive(Clone, Debug)]
struct Held {
    raw: Vec<u8>,
    seen: bool,
    flagged: bool,
    received: i64,
}

struct Peer {
    id: String,
    kind: Kind,
    server: Server,
}

/// When every message of these tests came in, unless said: 14 October 2026, 09:30 UTC.
const CAME: &str = "2026-10-14T09:30:00Z";

fn mail(subject: &str, id: &str) -> Vec<u8> {
    format!(
        "From: Zoe Park <zoe@studio.example>\r\nTo: me@studio.example\r\nSubject: {subject}\r\nMessage-ID: <{id}@studio.example>\r\n\
         Date: Wed, 14 Oct 2026 09:30:00 +0000\r\n\r\nHello about {subject}.\r\n"
    )
    .into_bytes()
}

impl Peer {
    fn new(kind: Kind, id: &str) -> Peer {
        let server = match kind {
            Kind::Imap => {
                let st = State::new();
                let boxes = &mut st.lock().unwrap().boxes;
                boxes.push(Mailbox { name: "Work".into(), attr: "", validity: 700, uid_next: 1, msgs: Vec::new(), expunged: Vec::new() });
                let port = serve_tcp(&st);
                Server::Imap(st.clone(), port)
            }
            Kind::Jmap => {
                let mut d = fake_jmap::Data::default();
                d.mailbox("Inbox", None, Some("inbox"));
                d.mailbox("Work", None, None);
                Server::Jmap(fake_jmap::serve(d))
            }
            Kind::Ews => {
                let mut d = fake_ews::Data::default();
                d.folder("Inbox", None, Some("inbox"), "IPF.Note");
                d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
                d.folder("Work", None, None, "IPF.Note");
                Server::Ews(fake_ews::serve(d))
            }
            Kind::Graph => {
                let mut d = fake_graph::Data::default();
                d.folder("Inbox", None, Some("inbox"));
                d.folder("Deleted Items", None, Some("deleteditems"));
                d.folder("Work", None, None);
                Server::Graph(fake_graph::serve(d))
            }
            Kind::Local => Server::Local,
        };
        Peer { id: id.into(), kind, server }
    }

    fn account(&self) -> AccountConfig {
        let base = AccountConfig { id: self.id.clone(), name: self.id.clone(), email: "me@studio.example".into(), ..Default::default() };
        match &self.server {
            Server::Imap(_, port) => AccountConfig {
                username: "me@studio.example".into(),
                imap: ServerConfig { host: "127.0.0.1".into(), port: *port, security: Security::None },
                smtp: ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None },
                ..base
            },
            Server::Jmap(s) => AccountConfig { username: fake_jmap::USER.into(), jmap: Some(s.base.clone()), ..base },
            Server::Ews(s) => AccountConfig {
                email: "riley@contoso.example".into(),
                username: format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER),
                ews: Some(s.url.clone()),
                ..base
            },
            Server::Graph(s) => {
                AccountConfig { email: "me@contoso.example".into(), username: "me@contoso.example".into(), graph: Some(s.base.clone()), ..base }
            }
            Server::Local => base,
        }
    }

    fn secret(&self) -> Option<Secret> {
        match self.kind {
            Kind::Imap | Kind::Jmap | Kind::Ews => Some(Secret::from("pw")),
            Kind::Graph => Some(Secret::from(fake_graph::TOKEN)),
            Kind::Local => None,
        }
    }

    /// A message put in one of its folders by another client.
    fn deliver(&self, store: &Store, folder: &str, raw: &[u8], seen: bool) {
        match &self.server {
            Server::Imap(st, _) => {
                let mut st = st.lock().unwrap();
                let uid = st.add_raw(folder, raw.to_vec());
                if let Some(m) = st.mailbox(folder).and_then(|b| b.msgs.iter_mut().find(|m| m.uid == uid)).filter(|_| seen) {
                    m.flags.push("\\Seen".into());
                }
            }
            Server::Jmap(s) => {
                let mut d = s.data.lock().unwrap();
                let at = d.mailboxes.iter().find(|m| m.name.eq_ignore_ascii_case(folder)).map(|m| m.id.clone()).unwrap();
                d.deliver(&at, raw, if seen { &["$seen"] } else { &[] }, CAME);
            }
            Server::Ews(s) => {
                let mut d = s.data.lock().unwrap();
                let at = d.folders.iter().find(|f| f.name.eq_ignore_ascii_case(folder)).map(|f| f.id.clone()).unwrap();
                d.deliver(&at, raw, seen, CAME);
            }
            Server::Graph(s) => {
                let mut d = s.data.lock().unwrap();
                let at = d.folders.iter().find(|f| f.name.eq_ignore_ascii_case(folder)).map(|f| f.id.clone()).unwrap();
                d.deliver(&at, raw, seen, CAME);
            }
            Server::Local => {
                let mut st = store.load_folder(&self.id, folder).unwrap();
                st.validity = st.validity.max(1);
                let uid = st.uid_next.max(1);
                st.uid_next = uid + 1;
                let key = MessageKey { account: self.id.clone(), folder: folder.into(), validity: st.validity, uid };
                store.write_body(&key, raw).unwrap();
                let flags = quatrelle_model::Flags { seen, ..Default::default() };
                let received = quatrelle_jmap::utc_date(CAME).unwrap();
                st.messages.push(quatrelle_mime::summary_from_header(raw, key, flags, u32::try_from(raw.len()).unwrap(), received));
                store.save_folder(&self.id, folder, &st).unwrap();
            }
        }
    }

    /// The messages one of its folders holds, on its server (or here), in the order they came.
    fn held(&self, store: &Store, folder: &str) -> Vec<Held> {
        let when = |s: &str| quatrelle_jmap::utc_date(s).unwrap_or(0);
        match &self.server {
            Server::Imap(st, _) => {
                let mut st = st.lock().unwrap();
                let has = |m: &Msg, f: &str| m.flags.iter().any(|x| x == f);
                let msgs = st.mailbox(folder).map(|b| &b.msgs).unwrap();
                msgs.iter().map(|m| Held { raw: m.raw.clone(), seen: has(m, "\\Seen"), flagged: has(m, "\\Flagged"), received: m.received }).collect()
            }
            Server::Jmap(s) => {
                let d = s.data.lock().unwrap();
                let at = d.mailboxes.iter().find(|m| m.name.eq_ignore_ascii_case(folder)).map(|m| m.id.clone()).unwrap();
                d.emails
                    .iter()
                    .filter(|e| e.mailboxes.contains(&at))
                    .map(|e| Held {
                        raw: d.blobs[&e.blob].clone(),
                        seen: e.keywords.contains("$seen"),
                        flagged: e.keywords.contains("$flagged"),
                        received: when(&e.received),
                    })
                    .collect()
            }
            Server::Ews(s) => {
                let d = s.data.lock().unwrap();
                let at = d.folders.iter().find(|f| f.name.eq_ignore_ascii_case(folder)).map(|f| f.id.clone()).unwrap();
                let here = d.items.iter().filter(|i| i.folder == at);
                here.map(|i| Held { raw: i.raw.clone(), seen: i.read, flagged: i.flagged, received: when(&i.received) }).collect()
            }
            Server::Graph(s) => {
                let d = s.data.lock().unwrap();
                let at = d.folders.iter().find(|f| f.name.eq_ignore_ascii_case(folder)).map(|f| f.id.clone()).unwrap();
                let here = d.messages.iter().filter(|m| m.folder == at);
                here.map(|m| Held { raw: m.raw.clone(), seen: m.read, flagged: m.flagged, received: when(&m.received) }).collect()
            }
            Server::Local => {
                let mut list = store.load_folder(&self.id, folder).unwrap().messages;
                list.sort_by_key(|m| m.key.uid);
                let raw = |m: &Summary| store.load_body(&m.key).unwrap().unwrap_or_default();
                list.iter().map(|m| Held { raw: raw(m), seen: m.flags.seen, flagged: m.flags.flagged, received: m.date }).collect()
            }
        }
    }

    /// The next message brought from another account is filed on its server, and the connection
    /// cut before the answer.
    fn cut_after_deposit(&self) {
        match &self.server {
            Server::Imap(st, _) => st.lock().unwrap().cut_after = Some("APPEND".into()),
            _ => self.cut_after_filing(),
        }
    }

    /// The same, once `n` more have been filed and answered.
    fn cut_after_skipping(&self, n: usize) {
        match &self.server {
            Server::Imap(st, _) => st.lock().unwrap().cut_skips = n,
            Server::Jmap(s) => s.data.lock().unwrap().cut_skips = n,
            Server::Ews(s) => s.data.lock().unwrap().between.cut_skips = n,
            Server::Graph(s) => s.data.lock().unwrap().cut_skips = n,
            Server::Local => {}
        }
        self.cut_after_deposit();
    }

    /// Once `n` more messages are filed, its mailbox is full.
    fn full_after(&self, n: usize) {
        match &self.server {
            Server::Imap(st, _) => st.lock().unwrap().quota_after = Some(n),
            Server::Jmap(s) => s.data.lock().unwrap().quota_after = Some(n),
            Server::Ews(s) => s.data.lock().unwrap().between.quota_after = Some(n),
            Server::Graph(s) => s.data.lock().unwrap().quota_after = Some(n),
            Server::Local => {}
        }
    }

    /// It says each message is filed, and keeps none.
    fn keeps_nothing(&self) {
        match &self.server {
            Server::Imap(st, _) => st.lock().unwrap().drop_appends = 100,
            Server::Jmap(s) => s.data.lock().unwrap().imports_lost = 100,
            Server::Ews(s) => s.data.lock().unwrap().between.creates_dropped = true,
            Server::Graph(_) | Server::Local => {}
        }
    }

    /// The next message filed or copied on its server is, and the connection cut before the
    /// answer.
    fn cut_after_filing(&self) {
        match &self.server {
            Server::Imap(st, _) => st.lock().unwrap().cut_after = Some("UID COPY".into()),
            Server::Jmap(s) => s.data.lock().unwrap().imports_cut = 1,
            Server::Ews(s) => s.data.lock().unwrap().between.creates_cut = 1,
            Server::Graph(s) => s.data.lock().unwrap().files_cut = 1,
            Server::Local => {}
        }
    }
}

/// These accounts online, their mail listed and none downloaded ahead.
fn online(store: &Store, peers: &[&Peer]) -> crate::worker::Pool {
    online_within(store, peers, quatrelle_jmap::SyncOptions::default().window)
}

/// [`online`], the newest `window` messages of each folder kept.
fn online_within(store: &Store, peers: &[&Peer], window: usize) -> crate::worker::Pool {
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.opts.prefetch = 0;
    pool.opts.window = window;
    store.save_accounts(&peers.iter().map(|p| p.account()).collect::<Vec<_>>()).unwrap();
    for p in peers.iter().filter(|p| p.kind != Kind::Local) {
        pool.submit(Job::Start { account: p.account(), password: p.secret() });
        until(&pool, "online", |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if *account == p.id));
    }
    pool
}

/// The keys of an account's folder as the cache has it, the first come first.
fn keys(store: &Store, account: &str, folder: &str) -> Vec<MessageKey> {
    let mut v: Vec<MessageKey> = store.load_folder(account, folder).unwrap().messages.into_iter().map(|m| m.key).collect();
    v.sort_by_key(|k| k.uid);
    v
}

/// A transfer of these messages of `from`, written as the session does.
fn lot_of(store: &Store, from: &str, keys: &[MessageKey], to: &AccountConfig, folder: &str, copy: bool) -> transfer::TransferLot {
    let mut entries = Vec::new();
    for k in keys {
        let list = store.load_folder(from, &k.folder).unwrap();
        entries.push(transfer::TransferEntry::waiting(list.messages.iter().find(|m| m.key == *k).unwrap()));
    }
    let lot = transfer::TransferLot {
        lot: 1,
        source: from.into(),
        to_account: to.id.clone(),
        to_folder: folder.into(),
        target_server: transfer::target_server(to),
        copy,
        entries,
        ..Default::default()
    };
    store.add_transfer_lot(&lot).unwrap();
    lot
}

/// One step, and what it came to.
fn step(pool: &mut crate::worker::Pool, job: transfer::Job) -> transfer::Event {
    let account = job.account().to_string();
    pool.submit(Job::Transfer { job });
    let said = until(pool, "a transfer's step", |e| matches!(e, Event::Transfer { .. }));
    let event = said.into_iter().find_map(|e| if let Event::Transfer { event } = e { Some(event) } else { None }).unwrap();
    let from = match &event {
        transfer::Event::Staged { account, .. }
        | transfer::Event::Filed { account, .. }
        | transfer::Event::Settled { account, .. }
        | transfer::Event::Found { account, .. }
        | transfer::Event::Checked { account, .. } => account,
    };
    assert_eq!(*from, account, "the step asked for");
    event
}

/// The step that files the next messages of the lot in the account `to`.
fn file(to: &Peer) -> transfer::Job {
    transfer::Job::File { account: to.id.clone(), from: "a1".into(), lot: 1, local: to.kind == Kind::Local }
}

/// What a whole transfer came to.
#[derive(Debug, Default)]
struct Outcome {
    filed: usize,
    kept: Vec<(MessageKey, String)>,
}

/// The transfer of `a1` to `to` played as the session does: read to the end, filed a step at a
/// time, the originals of what is filed deleted if it's moved, then the carnet settled.
fn drive(pool: &mut crate::worker::Pool, store: &Store, to: &Peer, copy: bool) -> Outcome {
    let mut done = Outcome::default();
    let here = store.load_accounts().unwrap().iter().any(|a| a.id == "a1" && a.is_local());
    // What an earlier run filed and didn't settle.
    let mut left: Vec<MessageKey> = Vec::new();
    for e in store.transfer_lot("a1", 1).unwrap().unwrap().entries {
        if matches!(e.state, transfer::TransferState::Filed { .. }) {
            left.push(e.key);
        }
    }
    loop {
        let transfer::Event::Staged { kept, more, halt, .. } = step(pool, transfer::Job::Read { account: "a1".into(), lot: 1 }) else {
            panic!("read")
        };
        assert_eq!(halt, None);
        settle(pool, store, here, copy, Vec::new(), &kept);
        done.kept.extend(kept);
        if !more {
            break;
        }
    }
    done.filed += left.len();
    settle(pool, store, here, copy, left, &[]);
    for _ in 0..20 {
        if store.transfer_lot("a1", 1).unwrap().is_none() {
            return done;
        }
        let transfer::Event::Filed { filed, kept, halt, .. } = step(pool, file(to)) else { panic!("filed") };
        done.filed += filed.len();
        settle(pool, store, here, copy, filed.into_iter().map(|(k, _)| k).collect(), &kept);
        done.kept.extend(kept);
        if let Some(transfer::Halt::Wait { .. }) = halt {
            until(pool, "online again", |e| matches!(e, Event::Status { account, status: SyncStatus::Online { .. } } if *account == to.id));
        }
    }
    panic!("the transfer never ended: {done:?}");
}

/// Messages filed or kept taken out of the carnet, the originals of those moved deleted first.
fn settle(pool: &mut crate::worker::Pool, store: &Store, here: bool, copy: bool, filed: Vec<MessageKey>, kept: &[(MessageKey, String)]) {
    if !copy && !filed.is_empty() {
        let op = Op::Expunge { keys: filed.clone(), tidy: false };
        if here {
            store.apply_op("a1", &op).unwrap();
        } else {
            pool.submit(Job::Apply { account: "a1".into(), op });
        }
    }
    let keys: Vec<MessageKey> = filed.into_iter().chain(kept.iter().map(|(k, _)| k.clone())).collect();
    if !keys.is_empty() {
        step(pool, transfer::Job::Settle { account: "a1".into(), lot: 1, keys });
    }
}

/// The sources set aside with an account.
fn set_aside(store: &Store, account: &str) -> usize {
    std::fs::read_dir(store.root().join(account).join("transfers").join("src")).map_or(0, |d| d.count())
}

/// The subjects of what a folder holds.
fn subjects(held: &[Held]) -> Vec<String> {
    let mut v: Vec<String> = held.iter().map(|m| quatrelle_mime::parse(&m.raw).unwrap().subject).collect();
    v.sort();
    v
}
