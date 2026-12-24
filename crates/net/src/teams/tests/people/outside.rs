// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: people of other organisations found for a new conversation, and one begun with them. Found
//! without a request that names them: met in a conversation of the copy, or by the whole address typed.
//! Begun as Graph wants each named, once, and never before the user sends; refused, said why, and never
//! asked again (`begun.rs`). What nobody confirmed of the real Graph is tried both ways ([`FakeOutside`]).

use quatrelle_model::pim::teams::{outside_address, typed_person};
use serde_json::Value;

use super::super::sync::{NOW, run_as};
use super::*;
use crate::NetError;
use crate::fake_graph::outside::{
    AWAY, DESK, DESK_ID, FakeOutside, HOME, ME_ID, NINA, OTTO, OTTO_ID, QUILL, THEIR_GROUP, VERA, VERA_ID, ZOE_ID, with_clients,
};
use crate::fake_graph::rfc3339;
use crate::teams::TeamsClient;
use crate::teams::graph::OutsideAddress;

/// Whom a conversation is begun with when there may be one: a stranger's found, an answer lost.
mod begun;

/// Someone met in a conversation, and someone known by their address alone.
fn met() -> Person {
    Person { id: VERA_ID.into(), name: "Vera Marzipan".into(), address: VERA.into(), tenant: Some(AWAY.into()), ..Person::default() }
}

fn typed(address: &str) -> Person {
    typed_person(address, &[]).unwrap()
}

fn zoe() -> Person {
    person(ZOE_ID, "Zoe Exemple", false)
}

fn clients(change: impl FnOnce(&mut FakeOutside)) -> Run {
    let mut t = with_clients();
    change(&mut t.outside);
    run_as(t, HOME, |_| {})
}

/// The fake's two answers to all that isn't confirmed: everything allowed, and what people say.
fn both_kinds() -> [Run; 2] {
    [clients(|_| {}), clients(|o| *o = std::mem::take(o).least_kind())]
}

impl Run {
    /// `query` typed: whom it found, and whether the directory failed.
    fn typed(&mut self, query: &str) -> (Vec<Person>, bool) {
        let before = self.peoples().len();
        self.directory(query);
        self.turns(Duration::from_secs(2));
        let all = self.peoples();
        assert_eq!(all.len(), before + 1, "{query}: answered once");
        let (asked, people, failed) = all.last().unwrap().clone();
        assert_eq!(asked, query);
        (people, failed)
    }

    /// The conversation asked for with `people`: how it went.
    fn begun(&mut self, local: &str, people: Vec<Person>) -> Result<String, (NotCreated, Option<String>)> {
        self.create(local, people, None);
        self.turns(Duration::from_secs(4));
        let (said, how) = self.made().pop().unwrap();
        assert_eq!(said, local);
        how
    }

    /// Whoever has `address` writes to the user, their organisation saying that it is `shown`: the
    /// conversation's id.
    fn written_first(&mut self, address: &str, shown: &str) -> String {
        let at = NOW + 60_000;
        let chat = self.fake(|t| {
            t.clock = Some(at + 1000);
            let chat = t.writes_from_outside(address, "<p>Hello</p>", &rfc3339(at));
            t.chats.last_mut().unwrap().members[1].mail = shown.into();
            chat
        });
        self.turns(Duration::from_secs(11));
        chat
    }

    /// The other member the last conversation asked for named.
    fn asked_with(&self) -> Value {
        self.fake(|t| t.creations.last().unwrap()["members"][1].clone())
    }
}

/// Someone met is found by their name or their address, as Microsoft documents them: their id, and their
/// organisation's.
#[test]
fn someone_met_is_found_without_being_asked_for() {
    let mut r = clients(|_| {});
    assert_eq!(r.typed("vera"), (vec![met()], false));
    assert_eq!(r.typed("marzipan ve"), (vec![met()], false));
    // The address typed is offered as it is, first: whoever shows it comes after.
    assert_eq!(r.typed(VERA), (vec![typed(VERA), met()], false));
    assert_eq!(r.typed(&VERA.to_uppercase()), (vec![typed(&VERA.to_uppercase()), met()], false));
    assert_eq!(r.hits("users"), 4, "the directory each time");
    assert_eq!((r.hits("createChat"), r.fake(|t| t.outside.bound.len())), (0, 0));
}

/// A whole address of someone else's organisation is offered as it is; nobody is asked whether anyone
/// has it: that would send them a request.
#[test]
fn an_address_typed_is_offered_and_nobody_is_told() {
    let mut r = clients(|_| {});
    assert_eq!(r.typed(OTTO), (vec![typed(OTTO)], false));
    for part in ["otto", "otto@", "otto@quillworks", "x')/messages?a=(", "a@b@quillworks.example", "otto@10.0.0.1"] {
        assert_eq!(r.typed(part), (vec![], false), "{part}");
    }
    // Of the user's own organisation: only the directory says who that is.
    assert_eq!(r.typed("nobody@contoso.example"), (vec![], false));
    assert_eq!((r.hits("createChat"), r.fake(|t| t.outside.bound.len())), (0, 0));
}

/// A colleague found at the address typed is the one there. A guest isn't: someone outside, in their own
/// Teams, comes first, and the guest they also are after.
#[test]
fn a_guest_is_offered_after_the_person_they_are() {
    let mut r = clients(|_| {});
    let elsewhere = FakeUser { mail: "yan@tailspin.example".into(), ..user("00000000-0000-4000-8000-0000000000e3", "Yan Exemple") };
    r.fake(|t| {
        t.invite_elsewhere(VERA);
        t.invite_elsewhere(OTTO);
        t.directory.push(elsewhere);
    });
    let (people, _) = r.typed("yan@tailspin.example");
    assert_eq!(people.iter().map(|p| (p.name.as_str(), p.outside())).collect::<Vec<_>>(), [("Yan Exemple", false)]);
    let who = |people: Vec<Person>| people.into_iter().map(|p| (p.address, p.guest, p.tenant)).collect::<Vec<_>>();
    let vera = |guest: bool| (VERA.to_string(), guest, (!guest).then(|| AWAY.to_string()));
    assert_eq!(who(r.typed("vera").0), [vera(false), vera(true)]);
    let by_address = (VERA.to_string(), false, Some("fabrikam.example".to_string()));
    assert_eq!(who(r.typed(VERA).0), [by_address, vera(false), vera(true)]);
    let otto = |guest: bool| (OTTO.to_string(), guest, (!guest).then(|| "quillworks.example".to_string()));
    assert_eq!(who(r.typed(OTTO).0), [otto(false), otto(true)]);
}

/// A colleague before someone outside who has their name; and a directory that fills the list leaves
/// those met a place.
#[test]
fn a_colleague_comes_before_their_namesake() {
    let mut r = clients(|_| {});
    r.fake(|t| t.directory.extend((0..40).map(|i| user(&format!("00000000-0000-4000-8000-0000000001{i:02}"), &format!("Vera Marzipan {i}")))));
    let (people, _) = r.typed("vera");
    assert_eq!(people.len(), 25);
    assert_eq!(people.iter().position(Person::outside), Some(24), "the last, and there: {people:?}");
}

/// Graph begins nothing with a personal account: nothing at all is asked.
#[test]
fn a_personal_address_asks_nothing() {
    let mut r = clients(|_| {});
    let before = r.hits("users");
    assert_eq!(r.typed("pia@gmail.com"), (vec![], false));
    assert_eq!((r.hits("users"), r.hits("createChat")), (before, 0));
}

/// The directory out of reach: those known without it are given all the same, and it is said.
#[test]
fn people_outside_are_given_without_the_directory() {
    let mut r = clients(|_| {});
    r.typed("vera");
    r.fake(|t| t.fail_next.insert("users".into(), 1));
    assert_eq!(r.typed("vera"), (vec![met()], true));
    r.w.work_offline(true);
    let hits = r.all_hits();
    assert_eq!(r.typed("vera"), (vec![met()], true));
    assert_eq!(r.typed(OTTO), (vec![typed(OTTO)], true));
    assert_eq!(r.all_hits(), hits, "nothing asked offline");
    // Signed out: nobody is remembered.
    r.w.work_offline(false);
    r.w.job(Job::SignOut { delete_copy: false });
    r.directory("vera");
    assert_eq!(r.peoples().pop(), Some(("vera".to_string(), vec![], true)));
}

/// Read a slice at a time, between two turns, and again once a minute old: someone met since is found.
#[test]
fn the_people_met_are_read_in_slices_and_again() {
    let mut t = with_clients();
    let me = t.me.clone();
    let colleague = user(ZOE_ID, "Zoe Exemple");
    t.chats.extend((0..210).map(|i| FakeChat::new(&format!("19:many-{i}@thread.v2"), "group", Some("Many"), vec![me.clone(), colleague.clone()])));
    let mut r = run_as(t, HOME, |_| {});
    r.turns(Duration::from_secs(120));
    r.directory("vera");
    let mut turns = 0;
    while r.hits("users") == 0 {
        assert!(r.peoples().is_empty() && turns < 50, "waited for");
        r.turns(STEP);
        turns += 1;
    }
    assert!(turns >= 3, "212 conversations, 100 at a time: {turns}");
    r.turns(STEP);
    assert_eq!(r.peoples().pop().unwrap().1, [met()]);
    // Otto writes, and is accepted: found once the copy is read again.
    let theirs = r.fake(|t| t.writes_from_outside(OTTO, "<p>Hello</p>", &rfc3339(NOW)));
    r.turns(Duration::from_secs(300));
    r.w.job(Job::Vet { chat: theirs });
    let (people, _) = r.typed("quill");
    assert_eq!(people.iter().map(|p| (p.id.as_str(), p.tenant.as_deref())).collect::<Vec<_>>(), [(OTTO_ID, Some(QUILL))]);
}

/// Someone met: by their id and their organisation's, as Microsoft documents. Begun once; then the
/// conversation is theirs, found by who they are without a request. By their address, Graph is asked whose it
/// is, and gives that one.
#[test]
fn a_conversation_is_begun_with_someone_met() {
    for mut r in both_kinds() {
        let chat = r.begun("1-1", vec![met()]).unwrap();
        let base = r.server.base.clone();
        let wanted = json!({
            "@odata.type": "#microsoft.graph.aadUserConversationMember", "roles": ["owner"],
            "user@odata.bind": format!("{base}/users('{VERA_ID}')"), "tenantId": AWAY,
        });
        assert_eq!(r.asked_with(), wanted);
        let row = r.row(&chat);
        assert_eq!((row.name.as_str(), row.kind, row.external, row.foreign), ("Vera Marzipan", ChatKind::OneOnOne, true, false));
        assert_eq!(r.begun("1-2", vec![met()]).unwrap(), chat);
        assert_eq!(r.hits("createChat"), 1);
        assert_eq!(r.begun("1-3", vec![typed(VERA)]).unwrap(), chat);
        assert_eq!(r.hits("createChat"), 2);
    }
}

/// By the address alone, with its domain: the `@` and all the rest encoded. From then on, who they are is
/// known.
#[test]
fn a_conversation_is_begun_with_an_address() {
    for mut r in both_kinds() {
        let chat = r.begun("1-1", vec![typed(OTTO)]).unwrap();
        let asked = r.asked_with();
        assert_eq!((asked["tenantId"].as_str(), asked["roles"].clone()), (Some("quillworks.example"), json!(["owner"])));
        assert_eq!(r.fake(|t| t.outside.bound.clone()), ["otto%40quillworks.example"]);
        assert_eq!(r.row(&chat).person.as_deref(), Some(OTTO_ID));
        let otto = Person { id: OTTO_ID.into(), name: "Otto Quill".into(), address: OTTO.into(), tenant: Some(QUILL.into()), ..Person::default() };
        assert_eq!(r.typed(OTTO), (vec![typed(OTTO), otto.clone()], false), "known by now");
        assert_eq!(r.begun("1-2", vec![otto]).unwrap(), chat);
        assert_eq!(r.hits("createChat"), 1);
        // An address with an apostrophe stays one name.
        assert!(r.begun("1-3", vec![typed(VERA)]).is_ok());
        assert_eq!(r.fake(|t| t.outside.bound.last().cloned()).as_deref(), Some("vera.o%27%27neil%2Bwork%40fabrikam.example"));
    }
}

/// A stranger shown with the address of a client: what is written to that address goes to the client.
#[test]
fn a_stranger_is_never_taken_for_who_they_say_they_are() {
    let mut r = clients(|_| {});
    let theirs = r.written_first(DESK, OTTO);
    assert!(r.row(&theirs).stranger);
    let chat = r.begun("1-1", vec![typed(OTTO)]).unwrap();
    assert_ne!(chat, theirs);
    assert_eq!(r.row(&chat).person.as_deref(), Some(OTTO_ID));
    assert!(r.row(&theirs).stranger, "still one");
    // Accepted, for a link of theirs: the address is still their word alone. Typed, it is offered first, as it
    // was typed; written to, it is for Graph to say whose it is, however lately they wrote.
    r.w.job(Job::Vet { chat: theirs.clone() });
    let (people, _) = r.typed(OTTO);
    assert_eq!(people[0], typed(OTTO));
    assert!(people.iter().any(|p| p.id == DESK_ID), "whoever shows it comes after: {people:?}");
    r.written_first(DESK, OTTO);
    let asked = r.hits("createChat");
    assert_eq!(r.begun("1-2", vec![typed(OTTO)]).unwrap(), chat);
    assert_eq!(r.hits("createChat"), asked + 1);
    // Nor a group: theirs with a colleague isn't the client's.
    let group = r.fake(|t| {
        let desk = t.outside.people.iter().find(|o| o.user.id == DESK_ID).map(|o| FakeUser { mail: OTTO.into(), ..o.user.clone() }).unwrap();
        let zoe = t.directory.iter().find(|u| u.id == ZOE_ID).cloned().unwrap();
        t.chats.push(FakeChat::new("19:not-the-clients@thread.v2", "group", Some("Offer"), vec![t.me.clone(), zoe, desk]));
        "19:not-the-clients@thread.v2".to_string()
    });
    r.turns(Duration::from_secs(20));
    r.w.job(Job::Vet { chat: group.clone() });
    assert!(!r.row(&group).stranger && r.record(&group).chat.members.len() == 3);
    assert_ne!(r.begun("1-3", vec![zoe(), typed(OTTO)]).unwrap(), group);
}

/// A group with someone outside: each named their own way.
#[test]
fn a_group_is_begun_with_people_outside() {
    let mut r = clients(|_| {});
    r.create("1-1", vec![zoe(), met(), typed(OTTO)], Some("Launch"));
    r.turns(Duration::from_secs(4));
    let chat = r.made().pop().unwrap().1.unwrap();
    let body = r.fake(|t| t.creations[0].clone());
    let organisations: Vec<Option<&str>> = body["members"].as_array().unwrap().iter().map(|m| m["tenantId"].as_str()).collect();
    assert_eq!(organisations, [None, None, Some(AWAY), Some("quillworks.example")]);
    assert_eq!(body["topic"], "Launch");
    // The same people, as they are known by now: that group. Fewer of them is another.
    let otto = r.typed("otto").0.pop().unwrap();
    assert_eq!(otto.id, OTTO_ID);
    r.create("1-2", vec![otto, met(), zoe()], None);
    assert_eq!(r.made().pop(), Some(("1-2".to_string(), Ok(chat))));
    assert!(r.begun("1-3", vec![zoe(), typed(OTTO)]).is_ok());
    assert_eq!(r.hits("createChat"), 2);
}

/// The guest someone also is has a conversation of their own: it is never taken for the one in their
/// Teams, nor the other way round.
#[test]
fn a_guests_conversation_isnt_the_persons() {
    let mut t = with_clients();
    t.invite_elsewhere(OTTO);
    let guest = t.directory.last().cloned().unwrap();
    t.chats.push(FakeChat::new("19:the-guest@unq.gbl.spaces", "oneOnOne", None, vec![t.me.clone(), guest.clone()]));
    let mut r = run_as(t, HOME, |_| {});
    let as_guest = Person { id: guest.id.clone(), name: "Otto Quill".into(), address: OTTO.into(), guest: true, tenant: None };
    assert_eq!(r.begun("1-1", vec![as_guest]).unwrap(), "19:the-guest@unq.gbl.spaces");
    assert_eq!(r.hits("createChat"), 0);
    assert_ne!(r.begun("1-2", vec![typed(OTTO)]).unwrap(), "19:the-guest@unq.gbl.spaces");
    assert_eq!(r.hits("createChat"), 1);
}

/// Refused because of them (one answer for every cause): said so, once. Refused for anything else, it isn't
/// said to be about them. Never asked again on its own, whatever happened.
#[test]
fn a_refusal_is_said_once_and_never_asked_again() {
    let about_them = Err((NotCreated::Outside, Some("HTTP 403 Forbidden".to_string())));
    let mut r = clients(|_| {});
    assert_eq!(r.begun("1-1", vec![typed(NINA)]), about_them);
    assert_eq!(r.begun("1-2", vec![typed("nobody@nowhere.example")]), about_them);
    r.turns(Duration::from_secs(120));
    assert_eq!((r.hits("createChat"), r.made().len()), (2, 2));
    let mut r = clients(|o| o.blocked = true);
    assert_eq!(r.begun("1-1", vec![met()]), about_them);
    assert_eq!(r.begun("1-2", vec![zoe(), met()]), about_them);
    // A colleague's refusal is no one else's.
    r.fake(|t| t.forbid_create = true);
    assert!(matches!(r.begun("1-3", vec![person(OTTO_ID, "Ana Exemple", false)]), Err((NotCreated::Refused, Some(_)))));

    // What isn't confirmed proves wrong: Graph's own answer is said, and it can be tried elsewhere.
    let wrong: [(fn(&mut FakeOutside), Vec<Person>); 3] =
        [(|o| o.by_id_only = true, vec![typed(OTTO)]), (|o| o.plain_at_only = true, vec![typed(OTTO)]), (|o| o.no_groups = true, vec![zoe(), met()])];
    for (change, people) in wrong {
        let mut r = clients(change);
        assert_eq!(r.begun("1-1", people), Err((NotCreated::Refused, Some("HTTP 400 BadRequest".to_string()))));
        r.turns(Duration::from_secs(60));
        assert_eq!(r.hits("createChat"), 1);
    }
    // Someone met is reached all the same: Microsoft documents that way.
    assert!(clients(|o| (o.by_id_only, o.plain_at_only) = (true, true)).begun("1-1", vec![met()]).is_ok());

    // The answer lost, the request carried out: they were asked once.
    let mut r = clients(|_| {});
    r.fake(|t| t.cut_after.insert("createChat".into(), 1));
    assert_eq!(r.begun("1-1", vec![typed(OTTO)]), Err((NotCreated::Offline, None)));
    r.turns(Duration::from_secs(120));
    assert_eq!(r.hits("createChat"), 1);
}

/// The user by their own address, someone twice (by who they are and by their address), someone half
/// known: nothing is asked.
#[test]
fn whom_cant_be_written_to_is_never_asked_for() {
    let mut r = clients(|_| {});
    let mine = r.w.settings.address.clone();
    assert!(mine.contains('@'), "{mine}");
    let half = |change: fn(&mut Person)| {
        let mut p = met();
        change(&mut p);
        p
    };
    for people in [
        vec![typed(&mine)],
        vec![met(), typed(&VERA.to_uppercase())],
        vec![typed(OTTO), typed("OTTO@quillworks.example")],
        vec![half(|p| p.tenant = Some("fabrikam.example".into()))],
        vec![half(|p| p.id = "x')/../me".into())],
        vec![half(|p| p.address = "vera@fabrikam.example,eve@evil.example".into())],
        vec![Person { address: "x')/messages?a=(@evil.example".into(), tenant: Some("evil.example".into()), ..typed(OTTO) }],
        vec![Person { tenant: Some("fabrikam.example".into()), ..typed(OTTO) }],
    ] {
        r.create("1-1", people.clone(), None);
        r.turns(Duration::from_secs(2));
        assert_eq!(r.made(), Vec::new(), "{people:?}");
    }
    assert_eq!(r.hits("createChat"), 0);
}

/// The client refuses the same by itself: without the organisation they are of, Graph would take them for
/// someone else, or for nobody.
#[test]
fn the_client_refuses_half_known_people_before_any_request() {
    let server = super::super::serve_teams(with_clients());
    let (c, _) = TeamsClient::connect(&server.base, super::super::TOKEN).unwrap();
    let away = Person { tenant: Some("fabrikam.example".into()), ..met() };
    for people in [vec![away], vec![Person { tenant: None, ..typed(OTTO) }], vec![met(), met()], vec![]] {
        assert!(matches!(c.create_chat(ME_ID, &people, None), Err(NetError::Refused(_))), "{people:?}");
    }
    assert_eq!(super::super::hits(&server, "createChat"), 0);
    assert!(c.create_chat(ME_ID, &[met(), typed(OTTO)], None).is_ok());
}

/// An address typed is told by its domain, which asks nothing of anyone.
#[test]
fn an_addresss_organisation_is_its_domain() {
    let server = super::super::serve_teams(with_clients());
    let (c, _) = TeamsClient::connect(&server.base, super::super::TOKEN).unwrap();
    let before = c.stats().requests;
    let otto: OutsideAddress = outside_address("otto@Quillworks.example").unwrap();
    assert_eq!(c.organisation_of(&otto).unwrap(), "quillworks.example");
    assert_eq!(c.stats().requests, before);
}

/// The log says how many were met, never who.
#[test]
fn the_log_names_nobody_outside() {
    let mut r = clients(|_| {});
    let tap = crate::fakes::logs::tap(|l| l.starts_with("teams: "));
    r.typed(VERA);
    r.typed("pia@gmail.com");
    assert!(r.begun("1-1", vec![typed(OTTO)]).is_ok());
    assert!(r.begun("1-2", vec![typed(NINA)]).is_err());
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("people of other organisations met")), "{lines:?}");
    for line in &lines {
        let lower = line.to_lowercase();
        for private in ["vera", "marzipan", "fabrikam", "pia", "gmail", "otto", "quill", "nina", "closed.example", "@", THEIR_GROUP, AWAY, VERA_ID] {
            assert!(!lower.contains(private), "{private:?} in the log: {line}");
        }
    }
}
