// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge sent from the Outbox: a few messages a round, each once whatever stops on the way,
//! none forgotten unsaid; one the server refuses, or puts off, doesn't hold back the others; and
//! other mail, sent or received, doesn't wait for its end.

use quatrelle_store::{Batch, GOING, Mailing};

use super::*;

/// What a server answers to a recipient, by how many it was given before (`None`: taken).
type Answers = Box<dyn Fn(usize, &str) -> Option<&'static str> + Send>;

/// An SMTP server on localhost: whom each message it took was for, in order.
fn server(answers: Answers) -> (u16, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let took: Arc<Mutex<Vec<String>>> = Arc::default();
    let t = took.clone();
    let answers = Arc::new(Mutex::new((answers, 0usize)));
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(s) = s else { return };
            let (t, answers) = (t.clone(), answers.clone());
            std::thread::spawn(move || {
                let mut w = s.try_clone().unwrap();
                let mut r = BufReader::new(s);
                let _ = w.write_all(b"220 test ESMTP\r\n");
                let (mut line, mut data, mut to) = (String::new(), false, String::new());
                while r.read_line(&mut line).unwrap_or(0) > 0 {
                    let cmd = line.trim_end().to_string();
                    let upper = cmd.to_ascii_uppercase();
                    let answer = if data && cmd == "." {
                        data = false;
                        t.lock().unwrap().push(std::mem::take(&mut to));
                        "250 queued\r\n".to_string()
                    } else if data {
                        String::new()
                    } else if upper.starts_with("EHLO") {
                        "250-test\r\n250 AUTH PLAIN\r\n".into()
                    } else if upper.starts_with("AUTH") {
                        "235 ok\r\n".into()
                    } else if upper.starts_with("RCPT TO:<") {
                        to = cmd.get(9..).unwrap_or_default().split('>').next().unwrap_or_default().to_string();
                        let mut a = answers.lock().unwrap();
                        let n = a.1;
                        a.1 += 1;
                        format!("{}\r\n", (a.0)(n, &to).unwrap_or("250 ok"))
                    } else if upper == "DATA" {
                        data = true;
                        "354 go\r\n".into()
                    } else if upper == "QUIT" {
                        let _ = w.write_all(b"221 bye\r\n");
                        break;
                    } else {
                        "250 ok\r\n".into()
                    };
                    let _ = w.write_all(answer.as_bytes());
                    line.clear();
                }
            });
        }
    });
    (port, took)
}

fn person(n: u64) -> String {
    format!("p{n}@studio.example")
}

const MERGE: u64 = 1000;

/// A merge of `of` messages in the Outbox, as the engine puts it there: numbered from 1.
fn enter(store: &Store, of: u64) {
    let mailing = Mailing { id: MERGE, of: of as usize, messages: (1..=of).collect(), ..Default::default() };
    store.outbox_mailing_begin("a1", &mailing).unwrap();
    let messages: Vec<(OutboxItem, Vec<u8>)> = (1..=of)
        .map(|id| {
            let raw = format!("From: me@studio.example\r\nTo: {}\r\nSubject: Hello\r\nMessage-ID: <m{id}@studio.example>\r\n\r\nhi\r\n", person(id));
            let item = OutboxItem {
                id,
                from: "me@studio.example".into(),
                recipients: vec![person(id)],
                sent_folder: Some("Sent".into()),
                queued: 1,
                batch: Some(Batch { id: MERGE, of: of as usize }),
                ..Default::default()
            };
            (item, raw.into_bytes())
        })
        .collect();
    store.outbox_mailing_add("a1", &messages).unwrap();
    assert!(store.outbox_mailing_release("a1", MERGE).unwrap());
}

struct Rig {
    store: Store,
    pool: Pool,
    imap: u16,
    smtp: u16,
    took: Arc<Mutex<Vec<String>>>,
    st: Arc<Mutex<crate::fake::State>>,
}

fn rig(of: u64, answers: Answers) -> Rig {
    let st = crate::fake::State::new();
    let imap = crate::fake::serve_tcp(&st);
    let (smtp, took) = server(answers);
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    enter(&store, of);
    Rig { store, pool, imap, smtp, took, st }
}

impl Rig {
    fn worker(&self) -> Worker {
        worker(&self.pool, &self.store, self.imap, self.smtp)
    }

    fn took(&self) -> Vec<String> {
        self.took.lock().unwrap().clone()
    }

    fn said(&self) -> Vec<Event> {
        let mut said = Vec::new();
        while let Some(e) = self.pool.wait(Duration::from_millis(100)) {
            said.push(e);
        }
        said
    }

    /// Rounds until nothing is left that may go now.
    fn all_rounds(&self, w: &mut Worker) -> usize {
        w.flush_outbox();
        let mut rounds = 1;
        while w.merges.left {
            w.merge_round();
            rounds += 1;
            assert!(rounds < 1000, "it never ends");
        }
        rounds
    }
}

fn people(ids: impl IntoIterator<Item = u64>) -> Vec<String> {
    ids.into_iter().map(person).collect()
}

/// A few a round; each once; its copies filed, and Sent Items read once they're all gone rather
/// than for each.
#[test]
fn a_merge_goes_a_few_messages_a_round() {
    let r = rig(12, Box::new(|_, _| None));
    let mut w = r.worker();
    w.flush_outbox();
    assert_eq!((r.took(), w.merges.left), (people(1..=5), true));
    assert_eq!(r.all_rounds(&mut w), 2);
    assert_eq!(r.took(), people(1..=12));
    assert!(r.store.outbox("a1").is_empty());
    assert_eq!(in_sent(&r.st), 12);
    let said = r.said();
    assert_eq!(said.iter().filter(|e| matches!(e, Event::Sent { .. })).count(), 12);
    let read = said.iter().filter(|e| matches!(e, Event::Status { status: SyncStatus::Syncing { folder }, .. } if folder == "Sent")).count();
    assert!((1..=2).contains(&read), "Sent Items read {read} times");
}

/// Quatrelle closed after two of five: as it starts again three go, five in all, none twice.
#[test]
fn closed_part_way_the_rest_go_once() {
    let r = rig(5, Box::new(|n, _| (n == 2).then_some("421 closing")));
    r.worker().flush_outbox();
    assert_eq!(r.took(), people([1, 2]));
    assert_eq!(r.store.outbox("a1").len(), 3);
    let mut again = r.worker();
    r.all_rounds(&mut again);
    let mut all = r.took();
    all.sort();
    assert_eq!(all, people(1..=5));
    r.all_rounds(&mut r.worker());
    assert_eq!(r.took().len(), 5);
}

/// Killed as one was being handed to the server, which may have it: it isn't sent again by itself,
/// that's said, and the others go.
#[test]
fn killed_as_one_was_going_it_isnt_sent_again() {
    let r = rig(5, Box::new(|_, _| None));
    assert!(r.store.outbox_mailing_go("a1", 3).unwrap());
    r.all_rounds(&mut r.worker());
    r.all_rounds(&mut r.worker());
    assert_eq!(r.took(), people([1, 2, 4, 5]));
    let left = r.store.outbox("a1");
    assert_eq!(left.iter().map(|i| i.id).collect::<Vec<_>>(), [3]);
    assert!(left[0].error.as_deref().is_some_and(|e| e.starts_with("unconfirmed:") && e != GOING), "{left:?}");
    let said = r.said();
    assert_eq!(said.iter().filter(|e| matches!(e, Event::SendFailed { id: 3, unconfirmed: true, .. })).count(), 1, "{said:?}");
}

/// What's going is written down before it goes: the mark is there while the server is asked, and
/// nothing goes when it can't be written.
#[test]
fn a_message_is_marked_before_it_goes() {
    let seen: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let store_there: Arc<Mutex<Option<Store>>> = Arc::default();
    let (s, there) = (seen.clone(), store_there.clone());
    let r = rig(
        3,
        Box::new(move |n, _| {
            let store = there.lock().unwrap().clone().unwrap();
            s.lock().unwrap().push(store.outbox_item("a1", n as u64 + 1).and_then(|i| i.error));
            None
        }),
    );
    *store_there.lock().unwrap() = Some(r.store.clone());
    r.store.fail(None, Some("outbox/1.json|outbox/2.json|outbox/3.json"));
    r.worker().flush_outbox();
    assert!(r.took().is_empty(), "nothing goes unmarked");
    assert!(r.said().iter().any(|e| matches!(e, Event::MailingWaits { mailing: MERGE, again: true, .. })));
    r.store.fail(None, None);
    r.all_rounds(&mut r.worker());
    assert_eq!(*seen.lock().unwrap(), vec![Some(GOING.to_string()); 3]);
    assert_eq!(r.took().len(), 3);
}

/// The server asks to wait at the third: those that went don't go again, the round ends and says
/// so once; then the others go, those not tried yet first.
#[test]
fn asked_to_wait_the_rest_go_later() {
    let r = rig(5, Box::new(|n, _| (n == 2).then_some("451 4.3.2 try again later")));
    let mut w = r.worker();
    w.flush_outbox();
    assert_eq!((r.took(), w.merges.left), (people([1, 2]), false));
    let said = r.said();
    assert_eq!(
        said.iter().filter(|e| matches!(e, Event::MailingWaits { mailing: MERGE, again: true, error, .. } if error.contains("4.3.2"))).count(),
        1
    );
    assert!(!said.iter().any(|e| matches!(e, Event::Queued { .. } | Event::SendFailed { .. })), "{said:?}");
    r.all_rounds(&mut w);
    assert_eq!(r.took(), people([1, 2, 4, 5, 3]));
    assert!(r.store.outbox("a1").is_empty());
}

/// An address the server always puts off (its domain can't be found just now) doesn't hold back
/// the others.
#[test]
fn one_always_put_off_holds_back_no_one() {
    let r = rig(4, Box::new(|_, to| (to == "p1@studio.example").then_some("450 4.1.2 domain not found")));
    let mut w = r.worker();
    for _ in 0..4 {
        r.all_rounds(&mut w);
    }
    assert_eq!(r.took(), people([2, 3, 4]));
    assert_eq!(r.store.outbox("a1").iter().map(|i| i.id).collect::<Vec<_>>(), [1], "still there, with why");
}

/// One address refused: the others go, it stays with why.
#[test]
fn one_refused_the_others_go() {
    let r = rig(7, Box::new(|_, to| (to == "p2@studio.example").then_some("550 5.1.1 no such user")));
    r.all_rounds(&mut r.worker());
    assert_eq!(r.took(), people([1, 3, 4, 5, 6, 7]));
    let left = r.store.outbox("a1");
    assert_eq!(left.len(), 1);
    assert!(left[0].error.as_deref().is_some_and(|e| e.starts_with("refused:") && e.contains("no such user")), "{left:?}");
    let refused: Vec<u64> =
        r.said().iter().filter_map(|e| if let Event::SendFailed { id, unconfirmed: false, .. } = e { Some(*id) } else { None }).collect();
    assert_eq!(refused, [2]);
}

/// Everything refused in the same words (the day's quota is spent): the rest wait rather than be
/// refused one by one, and go once the server takes mail again. Addresses it doesn't know, one
/// after another, are each their own.
#[test]
fn a_server_refusing_everything_makes_the_rest_wait() {
    let spent = Arc::new(AtomicBool::new(true));
    let s = spent.clone();
    let r = rig(20, Box::new(move |_, _| s.load(Ordering::SeqCst).then_some("550 5.7.0 sending quota exceeded")));
    let mut w = r.worker();
    r.all_rounds(&mut w);
    r.all_rounds(&mut w);
    let refused = |r: &Rig| r.store.outbox("a1").iter().filter(|i| i.error.as_deref().is_some_and(|e| e.starts_with("refused:"))).count();
    assert_eq!((refused(&r), r.store.outbox("a1").len(), r.took().len()), (2, 20, 0));
    spent.store(false, Ordering::SeqCst);
    r.all_rounds(&mut w);
    assert_eq!((refused(&r), r.store.outbox("a1").len(), r.took().len()), (2, 2, 18));

    let r = rig(8, Box::new(|n, _| (n < 6).then_some("550 5.1.1 user unknown")));
    r.all_rounds(&mut r.worker());
    assert_eq!((refused(&r), r.took().len()), (6, 2));
}

/// Stopped by the user between two rounds: nothing more goes, and nothing of it is left.
#[test]
fn stopped_nothing_more_goes() {
    let r = rig(42, Box::new(|_, _| None));
    let mut w = r.worker();
    w.flush_outbox();
    assert_eq!(r.store.outbox_mailing_stop("a1", MERGE, |_| false).unwrap(), 37);
    r.all_rounds(&mut w);
    r.all_rounds(&mut r.worker());
    assert_eq!(r.took(), people(1..=5));
    let left = r.store.account_files("a1", "outbox").unwrap();
    assert!(left.iter().all(|f| f.ends_with(".mailing")), "{left:?}");
}

/// Stopped while one is being handed over, which the server then puts off: it doesn't go later.
#[test]
fn stopped_as_one_was_put_off_it_never_goes() {
    let store_there: Arc<Mutex<Option<Store>>> = Arc::default();
    let there = store_there.clone();
    let r = rig(
        5,
        Box::new(move |n, _| {
            if n != 1 {
                return None;
            }
            let store = there.lock().unwrap().clone().unwrap();
            let maybe = |i: &OutboxItem| i.error.as_deref().is_some_and(|e| e.starts_with("unconfirmed"));
            assert_eq!(store.outbox_mailing_stop("a1", MERGE, maybe).unwrap(), 3);
            Some("451 4.3.2 try again later")
        }),
    );
    *store_there.lock().unwrap() = Some(r.store.clone());
    let mut w = r.worker();
    r.all_rounds(&mut w);
    r.all_rounds(&mut w);
    assert_eq!(r.took(), people([1]));
    assert!(r.store.outbox("a1").is_empty());
    assert_eq!(r.store.outbox_mailing("a1", MERGE).unwrap().taken_out, 4);
}

/// Mail waiting in the Outbox from before goes ahead of a merge, whenever it was put there.
#[test]
fn ordinary_mail_in_the_outbox_goes_first() {
    let r = rig(12, Box::new(|_, _| None));
    let mut w = r.worker();
    w.flush_outbox();
    queue(&r.store, 5000, "ana@contoso.example", "Lunch");
    r.all_rounds(&mut w);
    assert_eq!(r.took().iter().position(|t| t == "ana@contoso.example"), Some(5), "{:?}", r.took());
    assert_eq!(r.took().len(), 13);
}

/// A server with no delivery receipts: said once, for the whole merge.
#[test]
fn no_receipts_is_said_once() {
    let r = rig(9, Box::new(|_, _| None));
    for i in r.store.outbox("a1") {
        let asks = |i: &mut OutboxItem| {
            i.options.delivery_receipt = true;
            true
        };
        r.store.outbox_change("a1", i.id, asks).unwrap();
    }
    r.all_rounds(&mut r.worker());
    assert_eq!(r.took().len(), 9);
    let said = r.said();
    let notices = said.iter().filter(|e| matches!(e, Event::Notice { message, .. } if message == quatrelle_model::job::SENT_WITHOUT_RECEIPT)).count();
    assert_eq!(notices, 1, "{said:?}");
}

/// Two hundred messages going from an account that runs: a message sent meanwhile goes before
/// their end, and new mail is read before it too.
#[test]
fn other_mail_doesnt_wait_for_the_end_of_a_merge() {
    // Slow enough for the merge to outlast the rest.
    let slow: Answers = Box::new(|_, to| {
        if to.starts_with('p') {
            std::thread::sleep(Duration::from_millis(15));
        }
        None
    });
    let mut r = rig(200, slow);
    let acc = r.worker().acc;
    r.pool.submit(Job::Start { account: acc, password: Some(quatrelle_model::job::Secret::from("pw")) });
    let end = Instant::now() + Duration::from_secs(60);
    let (mut sent, mut asked, mut came_at, mut ordinary_at) = (0, false, None, None);
    while sent < 201 {
        assert!(Instant::now() < end, "{sent} sent");
        let Some(e) = r.pool.wait(Duration::from_millis(200)) else { continue };
        match e {
            Event::Sent { id, .. } => {
                sent += 1;
                if id == 9000 {
                    ordinary_at = Some(sent);
                }
            }
            Event::FolderSynced { folder, .. } | Event::FolderChanged { folder, .. } if folder == "INBOX" => {
                let there = r.store.load_folder("a1", "INBOX").unwrap();
                if there.messages.iter().any(|m| m.subject == "News") {
                    came_at = came_at.or(Some(sent));
                }
            }
            _ => {}
        }
        if sent >= 10 && !asked {
            asked = true;
            r.st.lock().unwrap().add("INBOX", "News", &[]);
            let raw = b"From: me@studio.example\r\nTo: ana@contoso.example\r\nSubject: Lunch\r\nMessage-ID: <lunch@x>\r\n\r\nhi\r\n".to_vec();
            r.pool.submit(Job::Send {
                account: "a1".into(),
                id: 9000,
                raw,
                from: "me@studio.example".into(),
                recipients: vec!["ana@contoso.example".into()],
                sent_folder: Some("Sent".into()),
                options: Default::default(),
            });
        }
    }
    assert!(ordinary_at.is_some_and(|n| n < 100), "sent as message {ordinary_at:?} of 201");
    assert!(came_at.is_some_and(|n| n < 200), "read after {came_at:?} of 201");
    let mut all = r.took();
    all.sort();
    all.dedup();
    assert_eq!((all.len(), r.took().len()), (201, 201));
}
