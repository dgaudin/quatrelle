// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Delay Delivery on an Exchange account: made in the server's Outbox by EWS, submitted through
//! MAPI over HTTP, on the fake server answering as Exchange and as grommunio
//! (`fake_ews/route/mapi.rs`). First what goes well, then a probe for each way it can go wrong:
//! whatever the server says, one message goes, once, never before its time.

use super::*;
use crate::exchange::mapi::submit::Step;
use crate::fakes::fake_ews::Grommunio;
use crate::fakes::fake_ews::mapi::{Damage, MapiScript};
use crate::fakes::fake_oidc::{CLIENT, Knobs, start};

/// Both ways the fake answers.
const DIALECTS: [&str; 2] = ["Exchange", "grommunio"];

fn rig(dialect: &str, script: MapiScript) -> Rig {
    Rig::ews(|d| {
        if dialect == "grommunio" {
            d.grommunio = Grommunio::all();
        }
        d.mapi.script = script;
    })
}

/// An account's worker and its Outbox, a message 7 in it to go in an hour.
struct Scene {
    rig: Rig,
    store: Store,
    pool: Pool,
    w: Worker,
    at: i64,
}

fn scene(rig: Rig) -> Scene {
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let w = connected(&rig, &store, &pool);
    Scene { rig, store, pool, w, at }
}

impl Scene {
    fn data(&self) -> std::sync::MutexGuard<'_, fake_ews::Data> {
        match &self.rig.fake {
            Fake::Ews(s) => s.data.lock().unwrap(),
            Fake::Graph(_) => panic!("an Exchange rig"),
        }
    }

    /// The server has it, submitted, and nothing is left here; at its time it goes, once, a copy
    /// in Sent Items; nothing the client asked was wrong.
    fn held_and_goes_once(mut self, what: &str) {
        assert!(self.store.outbox("a1").is_empty(), "{what}: left here: {:?}", self.store.outbox("a1"));
        assert_eq!((self.rig.held(), self.rig.sent()), (vec![self.at], 0), "{what}");
        assert_eq!(self.rig.in_folder("outbox").len(), 1, "{what}");
        let events = said(&self.pool);
        assert!(events.iter().any(|e| matches!(e, Event::ServerHolds { id: 7, at, .. } if *at == self.at)), "{what}: {events:?}");
        assert!(!events.iter().any(|e| matches!(e, Event::SendFailed { .. } | Event::Sent { .. })), "{what}: {events:?}");
        assert_eq!(self.data().mapi.wrongs, Vec::<String>::new(), "{what}");
        self.rig.clock(self.at - 60);
        self.w.flush_outbox();
        assert!(self.w.relist());
        assert_eq!(self.rig.sent(), 0, "{what}: sent before its time");
        self.rig.clock(self.at + 1);
        assert!(self.w.relist());
        self.w.flush_outbox();
        assert_eq!(self.rig.sent(), 1, "{what}");
        assert!(self.rig.in_folder("outbox").is_empty(), "{what}");
    }

    /// It waits here for its time, nothing of it on the server.
    fn kept_here(&self, what: &str) {
        let kept = self.store.outbox("a1");
        assert!(kept.len() == 1 && kept[0].error == Some(format!("kept here: {TIME_NOT_KEPT}")), "{what}: {kept:?}");
        assert!(self.rig.in_folder("outbox").is_empty() && self.rig.in_folder("drafts").is_empty(), "{what}: left on the server");
        assert!(self.rig.held().is_empty() && self.rig.sent() == 0, "{what}: the server has it");
        let events = said(&self.pool);
        assert!(events.iter().any(|e| matches!(e, Event::Queued { id: 7, error, .. } if error == TIME_NOT_KEPT)), "{what}: {events:?}");
        assert!(!events.iter().any(|e| matches!(e, Event::ServerHolds { .. } | Event::SendFailed { .. })), "{what}: {events:?}");
    }

    /// Its time come, it goes from here, once.
    fn goes_from_here_once(&mut self, what: &str) {
        time_passes(&self.store, 7);
        self.w.flush_outbox();
        assert!(self.store.outbox("a1").iter().all(|i| i.id != 7), "{what}: {:?}", self.store.outbox("a1"));
        self.rig.clock(self.at + 2 * HOUR);
        assert!(self.w.relist());
        self.w.flush_outbox();
        assert_eq!(self.rig.sent(), 1, "{what}");
    }

    /// The refusal is remembered: the next message waits here, nothing asked of MAPI nor made.
    fn refusal_is_remembered(&mut self, what: &str) {
        assert!(self.w.mapi.is_refused(), "{what}");
        let asked = |s: &Scene| {
            let d = s.data();
            (d.mapi.hits, d.deferred.times.len())
        };
        let before = asked(self);
        queue(&self.store, &self.rig.acc, 8, self.at + HOUR);
        self.w.flush_outbox();
        assert_eq!(asked(self), before, "{what}: asked again");
        let kept = self.store.outbox("a1");
        assert!(kept.len() == 2 && kept.iter().all(|i| i.error.as_deref().is_some_and(|e| e.starts_with("kept here:"))), "{what}: {kept:?}");
    }
}

/// `check` on each of `cases`, a few at a time: most of a scene is waiting (a sign-in, silence).
fn each<T: Sync>(cases: &[T], check: impl Fn(&T) + Sync) {
    for some in cases.chunks(6) {
        std::thread::scope(|threads| some.iter().for_each(|case| drop(threads.spawn(|| check(case)))));
    }
}

/// Probe 1: Exchange and grommunio hold it, send it at its time, once, and file it.
#[test]
fn the_server_holds_it_and_sends_it_at_its_time() {
    for dialect in DIALECTS {
        // As plain as can be; then masked though asked not to, slow, on more cookies than its own.
        for script in [MapiScript::default(), MapiScript { masked: true, pending: 3, cookies: 10, ..Default::default() }] {
            let mut s = scene(rig(dialect, script));
            assert!(s.rig.acc.server_holds_delayed());
            s.w.flush_outbox();
            let asked = s.data().mapi.asked.clone();
            assert_eq!(asked, ["Connect", "Execute FE", "Execute 44 44", "Execute 03", "Execute 0A 0C 32 01", "Disconnect"], "{dialect}");
            assert_eq!(s.rig.times(), [utc(s.at)], "{dialect}");
            let waiting = quatrelle_mime::parse(&s.rig.in_folder("outbox")[0]).unwrap();
            assert_eq!(waiting.date, s.at, "{dialect}: dated when it goes");
            assert!(waiting.bcc.iter().any(|a| a.email == "max@studio.example"), "{dialect}: the Bcc lost");
            let data = match &s.rig.fake {
                Fake::Ews(f) => f.data.clone(),
                Fake::Graph(_) => panic!("an Exchange rig"),
            };
            s.held_and_goes_once(dialect);
            let d = data.lock().unwrap();
            let sent = d.folders.iter().find(|f| f.known.as_deref() == Some("sentitems")).unwrap().id.clone();
            assert_eq!(d.items.iter().filter(|i| i.folder == sent).count(), 1, "{dialect}: its copy in Sent Items");
        }
    }
}

/// Probe 2: the address Autodiscover says is on another host: nothing goes there, and MAPI is
/// asked where EWS is.
#[test]
fn another_host_named_by_autodiscover_is_never_asked() {
    let other = fake_ews::serve(ews_data());
    let base = other.url.split("/EWS").next().unwrap().to_string();
    let mut s = scene(rig("Exchange", MapiScript { said_host: Some(base), ..Default::default() }));
    s.w.flush_outbox();
    {
        let d = other.data.lock().unwrap();
        assert!(d.hosts.is_empty() && d.mapi.hits == 0 && d.authorizations.is_empty(), "asked: {:?}", d.hosts);
    }
    assert!(s.data().mapi.hits > 0);
    s.held_and_goes_once("another host");
}

/// Probe 3: whatever is refused before the submission: it waits here, nothing left on the
/// server, the refusal remembered, and it goes from here at its time.
#[test]
fn refused_before_the_submission_it_waits_here() {
    let none = MapiScript::default;
    let cases = [
        ("not advertised", MapiScript { unadvertised: true, ..none() }),
        ("no /mapi/", MapiScript { missing: true, ..none() }),
        ("401", MapiScript { refuses_sign_in: true, ..none() }),
        ("403", MapiScript { status: Some((403, 9)), ..none() }),
        ("302", MapiScript { status: Some((302, 9)), ..none() }),
        ("500", MapiScript { status: Some((500, 9)), ..none() }),
        ("code 16", MapiScript { code: Some(("Execute", 16, false)), ..none() }),
        ("late code 16", MapiScript { code: Some(("Connect", 16, true)), ..none() }),
        ("compressed", MapiScript { compressed: true, ..none() }),
        ("ecWrongServer", MapiScript { wrong_server: true, ..none() }),
        ("logon refused", MapiScript { refused: Some((0xFE, 0x8007_0005)), ..none() }),
        ("ids refused", MapiScript { refused: Some((0x44, 0x8004_010F)), ..none() }),
        ("opening refused", MapiScript { refused: Some((0x03, 0x8007_0005)), ..none() }),
        ("submission refused", MapiScript { refused: Some((0x32, 0x8004_0102)), ..none() }),
    ];
    for dialect in DIALECTS {
        each(&cases, |(case, script)| {
            let what = format!("{dialect}, {case}");
            let mut s = scene(rig(dialect, script.clone()));
            s.w.flush_outbox();
            s.kept_here(&what);
            s.refusal_is_remembered(&what);
            s.goes_from_here_once(&what);
        });
    }
}

/// The same with an account signed in with a token: refused by MAPI, it's renewed once, then the
/// message waits here; EWS goes on. Taken, the server holds it.
#[test]
fn a_token_refused_by_mapi_is_renewed_once() {
    for refused in [true, false] {
        let oidc = start(Knobs::default());
        let rig = Rig::ews(|d| {
            d.bearer = true;
            d.grommunio = Grommunio { auth: fake_ews::GromAuth::Oidc, ..Grommunio::all() };
            d.mapi.script.refuses_sign_in = refused;
        });
        let acc = AccountConfig {
            email: "ana@example.org".into(),
            username: "ana@example.org".into(),
            oauth: Some("oidc".into()),
            oidc_issuer: Some(format!("{}/realms/demo", oidc.base)),
            oidc_client_id: Some(CLIENT.into()),
            ..rig.acc.clone()
        };
        let mut open = |url: &str| -> std::result::Result<(), String> {
            let u = url.to_string();
            std::thread::spawn(move || {
                let _ = crate::http::get(&u, 64 * 1024);
            });
            Ok(())
        };
        let signed = crate::oauth::oidc::oidc_sign_in(&acc, &mut open, Duration::from_secs(10)).unwrap();
        let refresh = crate::oauth::clear(&signed.tokens.refresh.unwrap());
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let at = now() + HOUR;
        queue(&store, &acc, 7, at);
        let mut w = worker(acc, refresh.as_str(), &store, &pool);
        w.connect().unwrap();
        assert!(w.relist());
        let tokens = || oidc.seen().iter().filter(|l| *l == "POST /realms/demo/token").count();
        let before = tokens();
        w.flush_outbox();
        let kept = store.outbox("a1");
        if refused {
            assert_eq!(tokens() - before, 1, "renewed once");
            assert!(kept.len() == 1 && kept[0].error == Some(format!("kept here: {TIME_NOT_KEPT}")), "{kept:?}");
            assert!(w.mapi.is_refused() && rig.held().is_empty() && rig.in_folder("outbox").is_empty());
            time_passes(&store, 7);
            w.flush_outbox();
            assert_eq!(rig.sent(), 1);
        } else {
            assert!(kept.is_empty(), "{kept:?}");
            assert_eq!((rig.held(), rig.sent()), (vec![at], 0));
        }
    }
}

/// Busy (503), it's tried again at the next round; never answering, it waits here after three.
#[test]
fn busy_it_is_tried_again_a_few_times() {
    let mut s = scene(rig("Exchange", MapiScript { status: Some((503, 1)), ..Default::default() }));
    s.w.flush_outbox();
    let kept = s.store.outbox("a1");
    assert!(kept.len() == 1 && kept[0].error.as_deref().is_some_and(|e| e.contains("HTTP 503")), "{kept:?}");
    s.w.flush_outbox();
    s.held_and_goes_once("busy once");
    let mut s = scene(rig("Exchange", MapiScript { status: Some((503, 99)), ..Default::default() }));
    for _ in 0..3 {
        s.w.flush_outbox();
    }
    s.kept_here("always busy");
    s.goes_from_here_once("always busy");
}

/// Probe 4: the answer to the submission lost. Seen submitted on the server, it's the server's.
/// Not submitted, or the server not saying: taken back from there, and it goes from here. One
/// goes, whatever happened.
#[test]
fn an_answer_lost_never_makes_two() {
    for dialect in DIALECTS {
        let mut s = scene(rig(dialect, MapiScript { lost: 1, ..Default::default() }));
        s.w.flush_outbox();
        assert_eq!(s.data().mapi.submitted.len(), 1);
        s.held_and_goes_once(dialect);
        for (case, script) in [
            ("flag hidden", MapiScript { lost: 1, hides_submitted: true, ..Default::default() }),
            ("never submitted", MapiScript { dropped: 1, ..Default::default() }),
        ] {
            let what = format!("{dialect}, {case}");
            let mut s = scene(rig(dialect, script));
            s.w.flush_outbox();
            assert!(s.rig.in_folder("outbox").is_empty(), "{what}: left on the server");
            assert_eq!(s.rig.sent(), 0, "{what}");
            let kept = s.store.outbox("a1");
            assert!(kept.len() == 1 && kept[0].error == Some(format!("kept here: {TIME_NOT_KEPT}")), "{what}: {kept:?}");
            s.goes_from_here_once(&what);
        }
    }
}

/// An answer that says it was submitted though something before failed, or one that can't be
/// read: the message on the server tells, submitted.
#[test]
fn an_unclear_answer_is_settled_on_the_server() {
    use Damage::*;
    let scripts = [(0x0A, 0x8007_0005), (0x0C, 0x8004_0109)].map(|r| MapiScript { refused: Some(r), ..Default::default() });
    let damaged = [RopSize, Handles, TooLong, Pending, Half, OtherRop].map(|d| MapiScript { damage: Some((d, 0x32)), ..Default::default() });
    let cases: Vec<MapiScript> = scripts.into_iter().chain(damaged).collect();
    each(&cases, |script| {
        let what = format!("{:?} {:?}", script.refused, script.damage);
        let mut s = scene(rig("grommunio", script.clone()));
        s.w.flush_outbox();
        assert_eq!(s.data().mapi.submitted.len(), 1, "{what}");
        s.held_and_goes_once(&what);
    });
}

/// Probe 5: Quatrelle stopped between the message made on the server and its submission: the
/// copy there is never taken for one the server holds.
#[test]
fn a_copy_never_submitted_is_taken_back() {
    for (case, mark, passed) in
        [("handed over again", None, false), ("maybe the server's", Some("unconfirmed: cut"), false), ("its time passed", None, true)]
    {
        let mut s = scene(rig("Exchange", MapiScript::default()));
        let raw = quatrelle_mime::with_date(&message(&s.rig.acc, 7), s.at);
        let c = crate::ews::Client::connect(s.rig.acc.ews.as_deref().unwrap(), &s.rig.acc.username, s.rig.secret, &s.rig.acc.email).unwrap();
        crate::ews::make_in_outbox(&c, &raw, &["zoe@studio.example".into()], false, s.at, &mut None).unwrap();
        assert_eq!(s.rig.in_folder("outbox").len(), 1);
        let mut item = s.store.outbox("a1").remove(0);
        item.error = mark.map(str::to_string);
        s.store.outbox_update("a1", &item).unwrap();
        if passed {
            s.goes_from_here_once(case);
            assert!(s.rig.in_folder("outbox").is_empty(), "{case}: left on the server");
        } else {
            s.w.flush_outbox();
            if mark.is_some() {
                s.kept_here(case);
                s.goes_from_here_once(case);
            } else {
                s.held_and_goes_once(case);
            }
        }
    }
}

/// Probe 6: hostile answers before the submission: errors, the message waiting here, no panic.
#[test]
fn hostile_answers_leave_it_here() {
    use Damage::*;
    let mut cases = vec![
        MapiScript { pending: 5000, ..Default::default() },
        MapiScript { cookies: 40, ..Default::default() },
        MapiScript { cookies: 5000, ..Default::default() },
    ];
    for rop in [0xFE, 0x44, 0x03] {
        cases.extend([RopSize, Handles, TooLong, Pending, Half, OtherRop].map(|d| MapiScript { damage: Some((d, rop)), ..Default::default() }));
    }
    each(&cases, |script| {
        let what = format!("pending {} cookies {} {:?}", script.pending, script.cookies, script.damage);
        let mut s = scene(rig("Exchange", script.clone()));
        s.w.flush_outbox();
        s.kept_here(&what);
        s.goes_from_here_once(&what);
    });
}

/// A panic in Quatrelle's own reading, before the submission and after it: the same rules.
#[test]
fn a_panic_never_loses_it_nor_makes_two() {
    let mut s = scene(rig("Exchange", MapiScript::default()));
    s.w.mapi.panics_at = Some(Step::Make);
    s.w.flush_outbox();
    s.kept_here("before");
    s.goes_from_here_once("before");
    let mut s = scene(rig("Exchange", MapiScript::default()));
    s.w.mapi.panics_at = Some(Step::Submit);
    s.w.flush_outbox();
    s.held_and_goes_once("after");
}

/// Probe 7: what the log says of it all: the step and the refusal, no secret.
#[test]
fn the_log_holds_no_secret() {
    let tap = crate::fakes::logs::tap(|l| l.contains("mapi") || l.starts_with("ews:") || l.starts_with("a1:"));
    let mut secrets: Vec<String> = vec![fake_ews::PASSWORD.into(), "/o=Contoso/ou=".into(), "MailboxId".into(), "NTLM TlRM".into()];
    let none = MapiScript::default;
    let mut hosts = Vec::new();
    for script in [
        none(),
        MapiScript { lost: 1, ..none() },
        MapiScript { lost: 1, hides_submitted: true, ..none() },
        MapiScript { refused: Some((0x32, 0x8004_0102)), ..none() },
        MapiScript { code: Some(("Execute", 16, false)), ..none() },
        MapiScript { refuses_sign_in: true, ..none() },
        MapiScript { cookies: 40, ..none() },
        MapiScript { damage: Some((Damage::Half, 0x03)), ..none() },
        MapiScript { wrong_server: true, ..none() },
    ] {
        let mut s = scene(rig("grommunio", script));
        s.w.flush_outbox();
        secrets.append(&mut s.data().mapi.given_out);
        hosts.push(s.rig.acc.ews.clone().unwrap());
    }
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.starts_with("mapi:") && l.contains("Submit") && l.contains("ROP 0x32 returned 0x80040102")), "{lines:#?}");
    assert!(lines.iter().any(|l| l.contains("X-ResponseCode 16")), "{lines:#?}");
    assert!(secrets.len() > 40);
    for l in &lines {
        for s in &secrets {
            assert!(!l.contains(s.as_str()), "{s:?} in the log: {l}");
        }
    }
}

/// Probe 8: deleted from the server's Outbox before its time, it never goes.
#[test]
fn deleted_there_before_its_time_it_never_goes() {
    for dialect in DIALECTS {
        // grommunio's way of moving to Deleted Items is another test's.
        let mut s = scene(Rig::ews(|d| {
            if dialect == "grommunio" {
                d.grommunio = Grommunio { trash_move_fails: false, ..Grommunio::all() };
            }
        }));
        s.w.flush_outbox();
        assert_eq!(s.rig.held(), [s.at], "{dialect}");
        let folders = s.store.load_folders("a1").unwrap();
        let path = |role: FolderRole| folders.iter().find(|f| f.role == role).unwrap().path.clone();
        s.w.sync_one(&path(FolderRole::Outbox));
        let cached = s.store.load_folder("a1", &path(FolderRole::Outbox)).unwrap();
        assert_eq!(cached.messages.len(), 1, "{dialect}: not shown in the server's Outbox");
        let (keys, to) = (vec![cached.messages[0].key.clone()], path(FolderRole::Trash));
        s.store.apply_op("a1", &Op::Move { keys: keys.clone(), to: to.clone() }).unwrap();
        s.store.add_op("a1", Op::Move { keys, to }).unwrap();
        s.w.replay();
        s.rig.clock(s.at + 60);
        assert!(s.w.relist());
        s.w.flush_outbox();
        assert_eq!((s.rig.sent(), s.rig.cancelled()), (0, 1), "{dialect}");
        assert!(s.store.outbox("a1").is_empty(), "{dialect}: it would go from here");
    }
}

/// Still in the server's Outbox a moment after its time, the user is told, once; gone, nothing.
#[test]
fn one_the_server_did_not_send_is_told() {
    use crate::worker::send::delayed::STILL_THERE;
    let mut s = scene(rig("Exchange", MapiScript::default()));
    s.w.flush_outbox();
    let outbox = s.store.load_folders("a1").unwrap().into_iter().find(|f| f.role == FolderRole::Outbox).unwrap().path;
    let told = |s: &Scene| said(&s.pool).iter().filter(|e| matches!(e, Event::Notice { message, .. } if message == STILL_THERE)).count();
    s.w.late_on_server();
    assert_eq!(told(&s), 0, "before its time");
    s.w.held_there[0].at = now() - 200;
    s.w.sync_one(&outbox);
    s.w.late_on_server();
    s.w.late_on_server();
    assert_eq!(told(&s), 1);
    // Sent meanwhile.
    let mut s = scene(rig("Exchange", MapiScript::default()));
    s.w.flush_outbox();
    s.w.held_there[0].at = now() - 200;
    s.rig.clock(s.at + 1);
    s.w.sync_one(&outbox);
    s.w.late_on_server();
    assert_eq!(told(&s), 0);
}

/// The server took it and didn't send it, Quatrelle closed when its time came: told at the next
/// start, once, whatever this computer has of its Outbox. Gone from there, nothing is; opened
/// again before its time, the server's Outbox is to be read after it.
#[test]
fn one_the_server_did_not_send_is_told_at_the_next_start() {
    use crate::worker::send::delayed::STILL_THERE;
    for rig in [Rig::ews(|_| {}), Rig::graph(|_| {})] {
        let what = rig.what();
        let mut s = scene(rig);
        s.w.flush_outbox();
        assert_eq!(s.rig.held(), [s.at], "{what}");
        said(&s.pool);
        let restart = |s: &Scene| connected(&s.rig, &s.store, &s.pool);
        let told = |s: &Scene| said(&s.pool).iter().filter(|e| matches!(e, Event::Notice { message, .. } if message == STILL_THERE)).count();
        let mut w = restart(&s);
        assert!(w.soon.len() == 1 && w.soon[0].0 > Instant::now() + Duration::from_secs(3000), "{what}: {:?}", w.soon);
        w.flush_outbox();
        assert_eq!((told(&s), w.held_there.len()), (0, 1), "{what}: before its time");
        // Closed; its time comes, and goes.
        w.held_there[0].at = now() - 200;
        w.save_held();
        drop(w);
        restart(&s).flush_outbox();
        assert_eq!(told(&s), 1, "{what}");
        restart(&s).flush_outbox();
        assert_eq!(told(&s), 0, "{what}: told again");
    }
    // Sent, Quatrelle closed.
    let mut s = scene(rig("Exchange", MapiScript::default()));
    s.w.flush_outbox();
    s.w.held_there[0].at = now() - 200;
    s.w.save_held();
    s.rig.clock(s.at + 1);
    said(&s.pool);
    let mut w = connected(&s.rig, &s.store, &s.pool);
    w.flush_outbox();
    assert!(w.held_there.is_empty());
    assert!(!said(&s.pool).iter().any(|e| matches!(e, Event::Notice { .. })));
}

/// A server that goes by `PidTagDeferredDeliveryTime` alone holds it until its time too.
#[test]
fn a_server_going_by_the_delivery_time_holds_it() {
    let mut s = scene(Rig::ews(|d| d.deferred.by_delivery_time = true));
    s.w.flush_outbox();
    assert_eq!(s.data().deferred.delivery.len(), 1, "not given");
    s.held_and_goes_once("by its delivery time");
}

/// `X-ClientInfo` names the client and its session: the same in all a session asks (the fake
/// server refuses another), another number in the next one, under the same GUID.
#[test]
fn the_client_and_its_session_are_named_the_same_throughout() {
    let mut s = scene(rig("Exchange", MapiScript::default()));
    s.w.flush_outbox();
    queue(&s.store, &s.rig.acc, 8, s.at);
    s.w.flush_outbox();
    let d = s.data();
    assert_eq!((d.mapi.submitted.len(), d.mapi.wrongs.clone()), (2, Vec::new()));
    let named: Vec<(&str, &str)> = d.mapi.clients.iter().filter_map(|c| c.split_once(':')).collect();
    assert!(named.len() == 2 && named[0].0 == named[1].0 && named[0].1 != named[1].1, "{named:?}");
}
