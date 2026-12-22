// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sync cut at every write (the power gone, the process killed), then the account started
//! again: whatever was kept, a message listed always stands for itself on the server, never for
//! another one its number was given to.

use super::*;
use crate::fakes::{fake_ews, fake_graph, fake_jmap};
use crate::worker::{Auth, MemoryCredentials, Pool};

mod earlier;

/// The folders beside the Inbox.
const OTHERS: [&str; 4] = ["Plans", "Budget", "Travel", "Notes"];

enum Fake {
    Ews(fake_ews::Server),
    Graph(fake_graph::Server),
    Jmap(fake_jmap::Server),
}

struct Rig {
    fake: Fake,
    acc: AccountConfig,
    secret: &'static str,
    store: Store,
    pool: Pool,
    /// The messages delivered so far.
    sent: u32,
}

fn mail(n: u32) -> Vec<u8> {
    format!("From: zoe@example.org\r\nTo: me@example.com\r\nSubject: Note {n}\r\nMessage-ID: <n{n}@example.org>\r\n\r\nNote {n}.\r\n").into_bytes()
}

fn subject_of(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).lines().find_map(|l| l.strip_prefix("Subject: ").map(str::to_string)).unwrap_or_default()
}

impl Rig {
    fn new(kind: &str) -> Rig {
        let acc = AccountConfig { id: "a1".into(), email: "me@example.com".into(), ..Default::default() };
        let (fake, acc, secret) = match kind {
            "ews" => {
                let mut d = fake_ews::Data::default();
                d.folder("Inbox", None, Some("inbox"), "IPF.Note");
                OTHERS.iter().for_each(|n| drop(d.folder(n, None, None, "IPF.Note")));
                let server = fake_ews::serve(d);
                let username = format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER);
                let acc = AccountConfig { username, ews: Some(server.url.clone()), ..acc };
                (Fake::Ews(server), acc, fake_ews::PASSWORD)
            }
            "graph" => {
                let mut d = fake_graph::Data::default();
                d.folder("Inbox", None, Some("inbox"));
                OTHERS.iter().for_each(|n| drop(d.folder(n, None, None)));
                let server = fake_graph::serve(d);
                let acc = AccountConfig { graph: Some(server.base.clone()), ..acc };
                (Fake::Graph(server), acc, fake_graph::TOKEN)
            }
            _ => {
                let mut d = fake_jmap::Data::default();
                d.mailbox("Inbox", None, Some("inbox"));
                OTHERS.iter().for_each(|n| drop(d.mailbox(n, None, None)));
                let server = fake_jmap::serve(d);
                let acc = AccountConfig { email: fake_jmap::USER.into(), username: fake_jmap::USER.into(), jmap: Some(server.base.clone()), ..acc };
                (Fake::Jmap(server), acc, fake_jmap::PASSWORD)
            }
        };
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        Rig { fake, acc, secret, store, pool, sent: 0 }
    }
    /// `n` messages more in each folder, the newest last.
    fn deliver(&mut self, n: u32) {
        for name in std::iter::once("Inbox").chain(OTHERS) {
            for _ in 0..n {
                self.sent += 1;
                let (raw, at) = (mail(self.sent), format!("2026-05-01T{:02}:{:02}:00Z", self.sent / 60, self.sent % 60));
                match &self.fake {
                    Fake::Ews(s) => {
                        let mut d = s.data.lock().unwrap();
                        let id = d.by_name(name).unwrap().id.clone();
                        d.deliver(&id, &raw, false, &at);
                    }
                    Fake::Graph(s) => {
                        let mut d = s.data.lock().unwrap();
                        let id = d.by_name(name).unwrap().id.clone();
                        d.deliver(&id, &raw, false, &at);
                    }
                    Fake::Jmap(s) => {
                        let mut d = s.data.lock().unwrap();
                        let id = d.by_name(name).unwrap().id.clone();
                        d.deliver(&id, &raw, &[], &at);
                    }
                }
            }
        }
    }

    /// The subject of the server's message `id`; none when it isn't there.
    fn subject(&self, id: &str) -> Option<String> {
        match &self.fake {
            Fake::Ews(s) => s.data.lock().unwrap().items.iter().find(|i| i.id == id).map(|i| subject_of(&i.raw)),
            Fake::Graph(s) => s.data.lock().unwrap().message(id).map(|m| subject_of(&m.raw)),
            Fake::Jmap(s) => {
                let d = s.data.lock().unwrap();
                d.email(id).and_then(|e| d.blobs.get(&e.blob)).map(|raw| subject_of(raw))
            }
        }
    }

    /// The account started (again), on `readers` connections beside the main one.
    fn start(&self, readers: usize) -> Worker {
        let opts = SyncOptions { parallel: readers, prefetch: 2, ..Default::default() };
        let mut w = Worker::new(self.acc.clone(), Auth::held(self.secret, None), self.store.clone(), self.pool.sink.clone(), opts);
        w.connect().unwrap();
        w
    }

    /// A full sync's mail, as [`Worker::sync_all`] reads it (the calendars and contacts after it
    /// number nothing, and most of its time is theirs).
    fn full_sync(&self, w: &mut Worker) {
        let (_tx, rx) = mpsc::channel();
        if !w.relist() {
            return;
        }
        let mut paths = sync_order(&w.folders, |_| true);
        if w.opts.parallel > 0 {
            paths = w.sync_parallel(paths, &rx, &mut false);
        }
        for path in paths {
            w.sync_one(&path);
        }
        w.prune_jmap_numbers();
    }

    /// Each message listed whose source here is another one's.
    fn wrong_sources(&self, w: &Worker) -> Vec<String> {
        self.wrong(w).0.into_iter().filter(|e| e.contains(", opens ")).collect()
    }

    /// Each message listed that stands for another one on the server, or whose number another
    /// folder's list has too; and how many are listed in all.
    fn wrong(&self, w: &Worker) -> (Vec<String>, usize) {
        let (mut wrong, mut all) = (Vec::new(), std::collections::HashMap::new());
        let mut listed = 0;
        for f in &w.folders {
            for m in self.store.load_folder("a1", &f.path).unwrap().messages {
                listed += 1;
                let there = w.jstate.id(m.key.uid).and_then(|id| self.subject(&id));
                if there.as_ref().is_some_and(|s| *s != m.subject) {
                    wrong.push(format!("{} #{} shows {:?}, is {there:?}", f.path, m.key.uid, m.subject));
                }
                if let Some(raw) = self.store.read_body(&m.key).filter(|raw| subject_of(raw) != m.subject) {
                    wrong.push(format!("{} #{} shows {:?}, opens {:?}", f.path, m.key.uid, m.subject, subject_of(&raw)));
                }
                if let Some(other) = all.insert(m.key.uid, f.path.clone()) {
                    wrong.push(format!("#{} is in {other} and in {}", m.key.uid, f.path));
                }
            }
        }
        (wrong, listed)
    }
}

/// A sync cut after each of its writes in turn, `known` messages a folder synced before it, then
/// started again: each folder read alone first, as opened, then all of them.
fn cut_everywhere(kind: &str, readers: usize, known: u32) {
    let mut found = Vec::new();
    let mut cuts = 0;
    for cut in 0..400 {
        let mut rig = Rig::new(kind);
        if known > 0 {
            rig.deliver(known);
            let mut w = rig.start(readers);
            rig.full_sync(&mut w);
            assert_eq!(rig.wrong(&w), (Vec::new(), rig.sent as usize), "{kind}: the sync before");
        }
        rig.deliver(3);
        let mut w = rig.start(readers);
        rig.store.cut_after(Some(cut));
        rig.full_sync(&mut w);
        let whole = !rig.store.is_cut();
        drop(w);
        rig.store.cut_after(None);
        // Mail that came meanwhile: the messages aren't met again in the order they were.
        rig.deliver(1);
        let mut w = rig.start(readers);
        let mut said = |step: &str, w: &Worker| {
            found.extend(rig.wrong(w).0.into_iter().map(|e| format!("cut after {cut}, {step}: {e}")));
        };
        said("started", &w);
        w.relist();
        for f in w.folders.clone().iter().rev() {
            w.sync_one(&f.path);
            said(&f.path, &w);
        }
        rig.full_sync(&mut w);
        said("synced", &w);
        assert_eq!(rig.wrong(&w).1, rig.sent as usize, "{kind}, {readers} readers, cut after {cut}: every message listed, once");
        cuts += 1;
        if whole {
            break;
        }
    }
    assert!(cuts > 10 && cuts < 400, "{cuts} cuts");
    assert!(found.is_empty(), "{kind}, {readers} readers, {cuts} cuts, {} wrong:\n{}", found.len(), found[..found.len().min(12)].join("\n"));
}

macro_rules! cut_everywhere {
    ($($name:ident: $kind:literal, $readers:literal readers, $known:literal known;)*) => {
        $(#[test]
        fn $name() {
            cut_everywhere($kind, $readers, $known);
        })*
    };
}

cut_everywhere! {
    a_first_exchange_sync_cut_anywhere: "ews", 0 readers, 0 known;
    an_exchange_sync_cut_anywhere: "ews", 0 readers, 2 known;
    a_first_exchange_sync_on_several_connections_cut_anywhere: "ews", 3 readers, 0 known;
    an_exchange_sync_on_several_connections_cut_anywhere: "ews", 3 readers, 2 known;
    a_first_graph_sync_cut_anywhere: "graph", 0 readers, 0 known;
    a_graph_sync_cut_anywhere: "graph", 0 readers, 2 known;
    a_first_graph_sync_on_several_connections_cut_anywhere: "graph", 3 readers, 0 known;
    a_graph_sync_on_several_connections_cut_anywhere: "graph", 3 readers, 2 known;
    a_first_jmap_sync_cut_anywhere: "jmap", 0 readers, 0 known;
    a_jmap_sync_cut_anywhere: "jmap", 0 readers, 2 known;
    a_jmap_sync_on_several_connections_cut_anywhere: "jmap", 3 readers, 2 known;
}

impl Rig {
    /// The Inbox's message of that subject, as listed.
    fn listed(&self, subject: &str) -> quatrelle_model::Summary {
        let list = self.store.load_folder("a1", "INBOX").unwrap();
        list.messages.into_iter().find(|m| m.subject == subject).unwrap()
    }

    /// The folder (by name) each of the server's messages is in, by subject.
    fn places(&self) -> std::collections::BTreeMap<String, String> {
        match &self.fake {
            Fake::Ews(s) => {
                let d = s.data.lock().unwrap();
                let name = |id: &str| d.folders.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default();
                d.items.iter().map(|i| (subject_of(&i.raw), name(&i.folder))).collect()
            }
            Fake::Graph(s) => {
                let d = s.data.lock().unwrap();
                let name = |id: &str| d.folders.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default();
                d.messages.iter().map(|m| (subject_of(&m.raw), name(&m.folder))).collect()
            }
            Fake::Jmap(s) => {
                let d = s.data.lock().unwrap();
                let name = |id: &str| d.mailboxes.iter().find(|f| f.id == id).map(|f| f.name.clone()).unwrap_or_default();
                let of = |e: &fake_jmap::Em| e.mailboxes.iter().next().map(|m| name(m)).unwrap_or_default();
                d.emails.iter().map(|e| (subject_of(&d.blobs[&e.blob]), of(e))).collect()
            }
        }
    }

    /// The cache as an earlier version left it, two of the Inbox's numbers given to each other's
    /// message: nothing says how far numbers were given.
    fn damage(&self, a: &str, b: &str) {
        let (a, b) = (self.listed(a).key.uid, self.listed(b).key.uid);
        let raw = self.store.account_file("a1", "jmap.json").unwrap().unwrap();
        let mut kept: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        for n in kept["ids"].as_object_mut().unwrap().values_mut() {
            *n = match n.as_u64() {
                Some(x) if x == u64::from(a) => b.into(),
                Some(x) if x == u64::from(b) => a.into(),
                _ => continue,
            };
        }
        self.store.write_account_files("a1", &[("jmap.json".into(), serde_json::to_vec(&kept).unwrap())]).unwrap();
        self.store.remove_account_doc("a1", "numbers.json").unwrap();
    }

    /// A change made here, as the pool makes it: in the cache, and waiting for the server.
    fn change(&self, op: Op) {
        self.store.apply_op("a1", &op).unwrap();
        self.store.add_op("a1", op).unwrap();
    }
}

/// A cache an earlier version left with numbers that stand for other messages: a message moved,
/// deleted or opened is never the other one; the change is refused, saying so, and the folder
/// listed again, each message under a number of its own. A message whose number is right is
/// changed as ever.
#[test]
fn a_number_given_again_by_an_earlier_version_never_acts_on_the_other_message() {
    for kind in ["ews", "graph", "jmap"] {
        let mut rig = Rig::new(kind);
        rig.deliver(4);
        rig.full_sync(&mut rig.start(0));
        let before = rig.places();
        for what in ["move", "delete", "open", "waiting"] {
            rig.damage("Note 1", "Note 2");
            let shown = rig.listed("Note 1").key;
            rig.store.remove_body(&shown);
            let op = match what {
                "delete" => Op::Expunge { keys: vec![shown.clone()], tidy: false },
                _ => Op::Move { keys: vec![shown.clone()], to: "Plans".into() },
            };
            // Made before the update: what was listed isn't known any more.
            if what == "waiting" {
                rig.change(op.clone());
            }
            let mut w = rig.start(0);
            rig.pool.poll();
            match what {
                "open" => w.fetch(shown.clone()),
                "waiting" => w.replay(),
                _ => {
                    rig.change(op);
                    w.replay();
                }
            }
            let said = rig.pool.poll();
            assert_eq!(rig.places(), before, "{kind}, {what}: another message was changed");
            let refused = said.iter().any(|e| matches!(e, Event::OpFailed { .. } | Event::BodyFailed { .. }));
            assert!(refused, "{kind}, {what}: not said: {said:?}");
            assert_eq!(rig.store.read_body(&shown), None, "{kind}, {what}: the other message's source kept under it");
            rig.full_sync(&mut w);
            assert_eq!(rig.wrong(&w), (Vec::new(), rig.sent as usize), "{kind}, {what}: repaired");
        }
        // Right numbers from before: made.
        rig.damage("Note 1", "Note 2");
        let mut w = rig.start(0);
        rig.change(Op::Move { keys: vec![rig.listed("Note 3").key], to: "Plans".into() });
        w.replay();
        assert_eq!(rig.places()["Note 3"], "Plans", "{kind}");
    }
}

/// The message of that subject a search of the server finds.
fn searched(rig: &Rig, w: &mut Worker, subject: &str) -> Option<quatrelle_model::Summary> {
    rig.pool.poll();
    w.search(format!("\"{subject}\""), None);
    let found = rig.pool.poll().into_iter().find_map(|e| if let Event::Found { items, .. } = e { Some(items) } else { None });
    found?.into_iter().find(|m| m.subject == subject)
}

/// A message a search found under an earlier version was numbered, in no folder's list here. The
/// update made, the same search shows it again under that number: opened, moved or deleted, it's
/// the message shown, and nothing is refused. One a change waiting from before names, in no list
/// either, isn't known by it: what it was shown as then can't be told.
#[test]
fn a_message_found_before_the_update_is_opened_and_changed_after_it() {
    for (what, older) in [("open", false), ("move", false), ("delete", false), ("open", true), ("waiting", false)] {
        let mut rig = Rig::new("ews");
        rig.deliver(4);
        let started = |rig: &Rig| {
            let mut w = rig.start(0);
            w.opts = SyncOptions { window: 1, prefetch: 0, ..Default::default() };
            w.relist();
            w.sync_one("INBOX");
            w
        };
        let mut w = started(&rig);
        let found = searched(&rig, &mut w, "Note 1").expect("on the server");
        assert!(rig.store.load_folder("a1", "INBOX").unwrap().find(found.key.uid).is_none(), "in no list");
        drop(w);
        // As an earlier version left it: nothing says how far numbers were given.
        rig.store.remove_account_doc("a1", "numbers.json").unwrap();
        let delete = Op::Expunge { keys: vec![found.key.clone()], tidy: false };
        if what == "waiting" {
            rig.store.add_op("a1", delete.clone()).unwrap();
        }
        let mut w = started(&rig);
        let shown = if older {
            rig.pool.poll();
            w.older("INBOX", 0);
            let page = rig.pool.poll().into_iter().find_map(|e| if let Event::Older { items, .. } = e { Some(items) } else { None });
            page.unwrap_or_default().into_iter().find(|m| m.subject == "Note 1").expect("a page of older mail")
        } else {
            searched(&rig, &mut w, "Note 1").expect("found again")
        };
        assert_eq!(shown.key, found.key, "under the number it had");
        rig.pool.poll();
        match what {
            "open" if older => w.read_online_body(shown.key.clone()),
            "open" => w.fetch(shown.key.clone()),
            "move" => {
                rig.store.add_op("a1", Op::Move { keys: vec![shown.key.clone()], to: "Plans".into() }).unwrap();
                w.replay();
            }
            "delete" => {
                rig.store.add_op("a1", delete).unwrap();
                w.replay();
            }
            _ => w.replay(),
        }
        let said = rig.pool.poll();
        let refused = said.iter().any(|e| matches!(e, Event::OpFailed { .. } | Event::BodyFailed { .. }));
        assert_eq!(refused, what == "waiting", "{what}, older {older}: {said:?}");
        let place = rig.places().get("Note 1").cloned();
        match what {
            "open" => {
                let body = said.iter().find_map(|e| if let Event::Body { raw, .. } = e { Some(subject_of(raw)) } else { None });
                assert_eq!(body.as_deref(), Some("Note 1"), "older {older}");
            }
            "move" => assert_eq!(place.as_deref(), Some("Plans")),
            "delete" => assert_ne!(place.as_deref(), Some("Inbox")),
            _ => assert_eq!(place.as_deref(), Some("Inbox"), "left alone"),
        }
    }
}

/// What it costs, on a mailbox of 120 folders: the numbers set aside are a few small writes, and
/// the numbering itself isn't written more than it was.
#[test]
fn numbers_set_aside_cost_a_few_small_writes() {
    let mut d = fake_ews::Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let mut folders = vec![inbox];
    folders.extend((1..120).map(|i| d.folder(&format!("Folder {i}"), None, None, "IPF.Note")));
    let mut n = 0;
    for f in &folders {
        for _ in 0..20 {
            n += 1;
            d.deliver(f, &mail(n), false, "2026-05-01T09:00:00Z");
        }
    }
    let mut rig = Rig::new("ews");
    let server = fake_ews::serve(d);
    rig.acc.ews = Some(server.url.clone());
    rig.fake = Fake::Ews(server);
    let mut w = rig.start(3);
    rig.full_sync(&mut w);
    let written = rig.store.written();
    let (times, bytes) = written["numbers.json"];
    println!("numbers.json {times} times, {bytes} bytes; jmap.json {:?}; state.json {:?}", written["jmap.json"], written["state.json"]);
    assert_eq!(rig.wrong(&w), (Vec::new(), n as usize));
    assert!(times == 1 && bytes < 100, "{times} writes, {bytes} bytes");
    assert!(written["jmap.json"].0 <= 3, "{:?}", written["jmap.json"]);
}
