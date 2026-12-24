// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: what an agent's command would do, as the question says it.

use quatrelle_model::pim::talk::TalkSource;
use quatrelle_model::pim::teams::NotifyLevel;

use super::*;
use crate::{AgentTalk, AgentTalkDoes as Does, AgentTalkField as Field, AgentTalkSaid as Says};

fn about(s: &Session, command: &str, params: Value) -> AgentTalk {
    s.agent_talk(command, &params).unwrap_or_else(|| panic!("{command} says nothing"))
}

fn roof() -> Says {
    Says::Room { name: "Roof".into(), id: ROOF.into(), people: Some(3) }
}

fn direct() -> Says {
    Says::Room { name: "Karim Exemple".into(), id: "karim@fabrikam.example".into(), people: None }
}

fn account() -> Says {
    Says::Account("ana@studio.example".into())
}

fn text(t: &str) -> Says {
    Says::Text(t.into())
}

fn field(f: Field, v: &str) -> Says {
    Says::Field(f, v.into())
}

fn does(what: Does) -> Says {
    Says::Does(what)
}

fn from(id: &str, name: &str, line: &str, answered: bool) -> Says {
    Says::Message { line: line.into(), source: TalkSource::User, name: name.into(), id: id.into(), answered }
}

/// Params with which each command says what it would do.
fn every(s: &mut Session) -> Vec<(&'static str, Value)> {
    run(s, "webex.send", json!({"chat": ROOF, "text": "Déjà parti"})).unwrap();
    let local = s.webex_chats.outgoing[0].local.clone();
    let meeting = json!({"id": "meet1", "summary": "Toit", "start": "2026-12-28T10:00"});
    let was = quatrelle_model::WebexFields { title: "Toiture".into(), start: 1_793_000_000, ..Default::default() };
    s.webex.sent.insert("meet1".into(), was);
    vec![
        ("webex.chat", json!({"on": false, "deleteCopy": true})),
        ("webex.signIn", json!({})),
        ("webex.signOut", json!({})),
        ("webex.createMeeting", json!({"summary": "Toit", "start": "2026-12-28T10:00"})),
        ("webex.updateMeeting", meeting),
        ("webex.deleteMeeting", json!({"id": "meet1", "quiet": true})),
        ("webex.setRead", json!({"chat": ROOF, "read": true, "message": THEIRS})),
        ("webex.setFavorite", json!({"chat": ROOF, "on": true})),
        ("webex.setNotify", json!({"chat": ROOF, "level": "mentions"})),
        ("webex.mute", json!({"chat": ROOF, "until": 0})),
        ("webex.send", json!({"chat": ROOF, "text": "Oui"})),
        ("webex.edit", json!({"chat": ROOF, "message": MINE, "text": "Oui"})),
        ("webex.delete", json!({"chat": ROOF, "message": MINE})),
        ("webex.retry", json!({"local": local})),
        ("webex.discard", json!({"local": local})),
        ("webex.startWith", json!({"address": "bruno@studio.example", "text": "Bonjour"})),
        ("webex.download", json!({"message": SHARED, "attachment": FILE})),
        ("webex.openInWebex", json!({"chat": DIRECT})),
        ("webex.call", json!({"chat": DIRECT})),
    ]
}

/// Every command that always asks has its sentence, and with nothing it can find has nothing to allow.
#[test]
fn every_command_that_asks_is_said() {
    let mut s = writing("webex-write-asked-every");
    let given = every(&mut s);
    let all: Vec<&'static str> = s.registry().all().iter().filter(|c| c.id.starts_with("webex.") && c.asks.is_some()).map(|c| c.id).collect();
    assert!(all.len() > 15, "{all:?}");
    for id in all.into_iter().filter(|id| *id != "webex.settings") {
        let (_, params) = given.iter().find(|(c, _)| *c == id).unwrap_or_else(|| panic!("{id} has no sentence here"));
        let said = about(&s, id, params.clone());
        assert!(said.named() && !said.said.is_empty(), "{id}: {said:?}");
        assert!(params.as_object().unwrap().keys().all(|k| said.params.contains(&k.as_str())), "{id}: {said:?}");
        if !matches!(id, "webex.signIn" | "webex.signOut") {
            assert!(!about(&s, id, json!({})).named(), "{id} with nothing");
        }
    }
    done(s);
}

/// A message: where, how many, the answered one, the files by their paths, the words whole with whom they
/// mention, and that everyone is told.
#[test]
fn a_message_is_said_whole() {
    let mut s = writing("webex-write-asked-send");
    let words = "Bruno et tous, venez";
    let params = json!({"chat": ROOF, "text": words, "mentions": [[0, 5, karim().id], [9, 13, "all"]], "replyTo": THEIRS, "files": [at("plan.pdf")]});
    let expected = [
        roof(),
        // The open space's own members say it, before its row does.
        does(Does::OutsidersHere),
        from("karim@fabrikam.example", "Karim Exemple", "Moi", true),
        // Whoever the words name, the address says who is told.
        text("@Bruno (karim@fabrikam.example) et @tous, venez"),
        does(Does::TellsEveryone),
        account(),
        // Last: ten long paths would push what matters more out of sight.
        field(Field::File, &at("plan.pdf")),
    ];
    assert_eq!(about(&s, "webex.send", params.clone()).said, expected);
    // Its looks aren't said: the params stay in sight.
    let bold = about(&s, "webex.send", json!({"chat": ROOF, "text": "Oui", "bold": [[0, 3]]}));
    assert!(bold.named() && !bold.params.contains(&"bold"));
    s.webex_show(None);
    s.webex_chats.rows.iter_mut().for_each(|r| r.external = true);
    assert_eq!(about(&s, "webex.send", json!({"chat": ROOF, "text": "Oui"})).said[1], does(Does::OutsidersHere));
    assert_eq!(about(&s, "webex.send", json!({"chat": DIRECT, "text": "Oui"})).said, [direct(), does(Does::Outsider), text("Oui"), account()]);
    done(s);
}

/// A name in a message is its writer's word: who wrote is said as the members say.
#[test]
fn who_wrote_is_said_by_the_members() {
    let mut s = writing("webex-write-asked-names");
    if let Sender::User { name, .. } = &mut s.webex_chats.window[1].sender {
        *name = "Ana Exemple".into();
    }
    let read = |s: &Session| about(s, "webex.setRead", json!({"chat": ROOF, "read": true, "message": THEIRS})).said;
    assert_eq!(read(&s), [roof(), does(Does::OutsidersHere), does(Does::Read(true)), from("karim@fabrikam.example", "Karim Exemple", "Moi", false)]);
    s.webex_chats.members = Default::default();
    assert_eq!(read(&s)[2], from(&karim().id, "", "Moi", false));
    done(s);
}

/// Changes, files, what goes out, a new conversation, the settings.
#[test]
fn the_others_are_said() {
    let mut s = writing("webex-write-asked-others");
    let mine = || from("ana@studio.example", "Ana Exemple", "Qui vient ?", false);
    let edit = json!({"chat": ROOF, "message": MINE, "text": "Oui"});
    assert_eq!(about(&s, "webex.edit", edit).said, [roof(), does(Does::OutsidersHere), mine(), text("Oui"), account()]);
    let delete = json!({"chat": ROOF, "message": MINE});
    assert_eq!(about(&s, "webex.delete", delete).said, [roof(), does(Does::OutsidersHere), mine(), does(Does::DeletesMessage), account()]);
    let get = |more: Value| {
        let mut p = json!({"message": SHARED, "attachment": FILE});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let plan = || from("ana@studio.example", "Ana Exemple", "Le plan", false);
    let file = || field(Field::File, "plan.pdf");
    assert_eq!(about(&s, "webex.download", get(json!({}))).said, [roof(), does(Does::OutsidersHere), plan(), file(), does(Does::OpensFile)]);
    let to = get(json!({"to": at("p.pdf"), "unscanned": true}));
    assert_eq!(
        about(&s, "webex.download", to).said,
        [roof(), does(Does::OutsidersHere), plan(), file(), field(Field::SaveTo, &at("p.pdf")), does(Does::Unchecked)]
    );
    assert_eq!(about(&s, "webex.call", json!({"chat": DIRECT})).said, [direct(), does(Does::Outsider), does(Does::CallsInWebex)]);

    run(&mut s, "webex.send", json!({"chat": ROOF, "text": "tous", "mentions": [[0, 4, "all"]]})).unwrap();
    let o = s.webex_chats.outgoing[0].clone();
    outbox(&mut s, vec![listed(&o, not_sent(Unsent::Unconfirmed))]);
    let local = json!({"local": o.local});
    let again = [roof(), does(Does::OutsidersHere), text("tous"), does(Does::TellsEveryone), does(Does::MayBeInWebex), account()];
    assert_eq!(about(&s, "webex.retry", local.clone()).said, again);
    assert_eq!(about(&s, "webex.discard", local).said, [roof(), does(Does::OutsidersHere), text("tous"), does(Does::MayBeInWebex), account()]);

    let file = quatrelle_model::pim::teams::OutPart { name: "plan.pdf".into(), size: 0, picture: false, sent: 0 };
    outbox(&mut s, vec![Outgoing { parts: vec![file], ..listed(&o, not_sent(Unsent::Unconfirmed)) }]);
    let with_file = about(&s, "webex.retry", json!({"local": o.local})).said;
    assert_eq!(with_file.last(), Some(&field(Field::File, "plan.pdf")), "after what matters more");

    let who = |source, name: &str, id: &str| Says::Who { source, name: name.into(), id: id.into() };
    let start = |s: &Session, to: Value| {
        let mut p = to;
        p["text"] = json!("Bonjour");
        about(s, "webex.startWith", p).said
    };
    let bruno = || json!({"address": "bruno@studio.example"});
    assert_eq!(start(&s, bruno()), [who(TalkSource::Email, "", "bruno@studio.example"), text("Bonjour"), account()]);
    let guest = Person { id: BRUNO.into(), name: "Bruno Exemple".into(), address: "bruno@studio.example".into(), guest: true, ..Default::default() };
    s.webex_chats.starts.remember(&[guest]);
    let known = [who(TalkSource::User, "Bruno Exemple", "bruno@studio.example"), does(Does::Outsider), text("Bonjour"), account()];
    assert_eq!((start(&s, bruno()), start(&s, json!({"person": BRUNO}))), (known.to_vec(), known.to_vec()));
    assert_eq!(start(&s, json!({"person": karim().id})), [direct(), does(Does::Outsider), text("Bonjour"), account()]);

    assert_eq!(
        about(&s, "webex.setNotify", json!({"chat": ROOF, "level": "never"})).said,
        [roof(), does(Does::OutsidersHere), does(Does::Notify(NotifyLevel::Never))]
    );
    assert_eq!(
        about(&s, "webex.mute", json!({"chat": ROOF, "until": 1_793_000_000})).said,
        [roof(), does(Does::OutsidersHere), Says::MutedUntil(1_793_000_000)]
    );
    let out = [account(), does(Does::SignsOut), does(Does::CopyDeleted), does(Does::Loses(1))];
    assert_eq!(about(&s, "webex.signOut", json!({})).said, out);
    let off = [does(Does::UseWebex(false)), account(), does(Does::CopyDeleted), does(Does::Loses(1))];
    assert_eq!(about(&s, "webex.chat", json!({"on": false, "deleteCopy": true})).said, off);
    done(s);
}

/// A space, a person, a message, a file that isn't here: said so, which leaves nothing to allow.
#[test]
fn what_isnt_found_cant_be_allowed() {
    let mut s = writing("webex-write-asked-unknown");
    let wrong = [
        ("webex.send", json!({"chat": "Uk9PTTk", "text": "x"})),
        ("webex.send", json!({"chat": ROOF, "text": "x", "replyTo": "TTk"})),
        ("webex.send", json!({"chat": GARDEN, "text": "x", "replyTo": THEIRS})),
        ("webex.send", json!({"chat": ROOF, "text": "Bruno", "mentions": [[0, 5, "S29tZW9uZQ"]]})),
        ("webex.send", json!({"chat": ROOF, "text": "x".repeat(8_000)})),
        ("webex.send", json!({"chat": ROOF, "text": "x", "files": at("a")})),
        ("webex.edit", json!({"chat": GARDEN, "message": MINE, "text": "x"})),
        ("webex.edit", json!({"chat": ROOF, "message": "TTk", "text": "x"})),
        ("webex.delete", json!({"chat": ROOF, "message": "TTk"})),
        ("webex.retry", json!({"local": "webex-1"})),
        ("webex.discard", json!({"local": "webex-1"})),
        ("webex.startWith", json!({"person": BRUNO, "text": "x"})),
        ("webex.startWith", json!({"person": me().id, "text": "x"})),
        ("webex.startWith", json!({"address": "a@b&sip=c", "text": "x"})),
        ("webex.startWith", json!({"address": "bruno@studio.example", "person": BRUNO, "text": "x"})),
        ("webex.startWith", json!({"address": "bruno@studio.example", "text": "Bruno", "mentions": [[0, 5, BRUNO]]})),
        ("webex.download", json!({"message": SHARED, "attachment": "T3RoZXI"})),
        ("webex.download", json!({"message": "TTk", "attachment": FILE})),
        ("webex.call", json!({"chat": ROOF})),
        ("webex.setRead", json!({"chat": ROOF, "read": true, "message": "TTk"})),
        ("webex.setNotify", json!({"chat": ROOF, "level": "loud"})),
        ("webex.updateMeeting", json!({"id": "meet9", "summary": "Toit", "start": "2026-12-28"})),
        ("webex.deleteMeeting", json!({"ask": 9})),
    ];
    for (command, params) in wrong {
        let said = about(&s, command, params.clone());
        assert!(!said.named(), "{command} {params}: {said:?}");
    }
    s.webex_show(None);
    assert!(!about(&s, "webex.download", json!({"message": SHARED, "attachment": FILE})).named());
    done(s);
}

/// A space whose members were never read says nothing of who is in it: whatever an agent would do there
/// can't be allowed, and that is said; of someone alone, their address is known or it can't be either.
#[test]
fn a_space_whose_members_arent_known_cant_be_allowed() {
    let mut s = writing("webex-write-asked-members");
    let old = ChatRow { kind: ChatKind::OneOnOne, ..row("Uk9PTTQ", "Ana Exemple") };
    // Its address known by a message of theirs, and nothing of their organisation.
    let by_a_message = ChatRow { link: app_link(AppLink::Im, "lea@studio.example"), unchecked: true, id: "Uk9PTTU".into(), ..old.clone() };
    says(&mut s, Said::Chats { rows: vec![old, by_a_message], whole: false });
    for (command, params) in [
        ("webex.send", json!({"chat": "Uk9PTTQ", "text": "Oui"})),
        ("webex.send", json!({"chat": "Uk9PTTU", "text": "Oui"})),
        ("webex.send", json!({"chat": GARDEN, "text": "Oui"})),
        ("webex.setRead", json!({"chat": GARDEN, "read": true})),
        ("webex.setFavorite", json!({"chat": "Uk9PTTQ", "on": true})),
        ("webex.mute", json!({"chat": GARDEN, "until": 0})),
    ] {
        let said = about(&s, command, params.clone());
        assert!(!said.named() && said.said.contains(&Says::MembersUnread { allowed: false }), "{command} {params}: {said:?}");
    }
    // Opened once, they are: the space itself is as its members say, before its row does.
    s.webex_show(Some("Uk9PTTQ".into()));
    let member = |who: &WebexMe| Member {
        user_id: who.id.clone(),
        name: who.name.clone(),
        address: who.address.clone(),
        tenant_id: Some(who.org.clone()),
        ..Member::default()
    };
    says(&mut s, Said::Opened { chat: "Uk9PTTQ".into(), members: vec![member(&me()), member(&karim())], may_write: MayWrite::Yes });
    let said = about(&s, "webex.send", json!({"chat": "Uk9PTTQ", "text": "Oui"}));
    let named = Says::Room { name: "Ana Exemple".into(), id: "karim@fabrikam.example".into(), people: None };
    assert_eq!((said.named(), said.said), (true, vec![named, does(Does::Outsider), text("Oui"), account()]));
    // Its members read without an address: never by the name alone.
    s.webex_show(None);
    s.webex_chats.rows.iter_mut().filter(|r| r.id == "Uk9PTTQ").for_each(|r| r.members = 2);
    assert!(!about(&s, "webex.send", json!({"chat": "Uk9PTTQ", "text": "Oui"})).named());
    done(s);
}

/// Past the members a space is asked for, nobody knows who else is there: it is said.
#[test]
fn the_members_past_those_read_are_said() {
    let mut s = writing("webex-write-asked-many");
    let most = quatrelle_model::pim::webex::MAX_SPACE_MEMBERS;
    s.webex_chats.rows.iter_mut().filter(|r| r.id == ROOF).for_each(|r| r.members = u32::try_from(most).unwrap());
    let said = |s: &Session| about(s, "webex.send", json!({"chat": ROOF, "text": "Oui"})).said;
    // Someone from outside is among those read: that says more.
    assert_eq!(said(&s)[1], does(Does::OutsidersHere));
    s.webex_show(None);
    assert_eq!(said(&s)[1], does(Does::MoreMembers(most)), "{:?}", said(&s));
    done(s);
}

/// An agent allowed to open a space, or its older messages, is asked about it the first time: it is
/// named, and may be allowed before its members are known, since opening it is what reads them.
#[test]
fn a_space_opened_is_named() {
    let s = writing("webex-write-asked-open");
    for command in ["webex.open", "webex.older", "webex.actions"] {
        let said = about(&s, command, json!({"chat": ROOF}));
        assert_eq!(
            (said.said.clone(), said.named(), said.params.clone()),
            (vec![roof(), does(Does::OutsidersHere)], true, vec!["chat"]),
            "{command}"
        );
        let garden = about(&s, command, json!({"chat": GARDEN}));
        let named = Says::Room { name: "Garden".into(), id: GARDEN.into(), people: None };
        assert_eq!((garden.said.clone(), garden.named()), (vec![named, Says::MembersUnread { allowed: true }], true), "{command}");
        assert!(s.registry().get(command).unwrap().asks.is_none(), "{command}: not always asked");
    }
    assert_eq!(s.agent_talk("webex.open", &json!({"chat": null})), None);
    assert!(s.registry().get("view.module").unwrap().label.contains("Webex"));
    done(s);
}

/// The space, the message or the words changed between the question and the answer: it isn't the same.
#[test]
fn what_changed_is_asked_again() {
    let mut s = writing("webex-write-asked-changed");
    let long = format!("{} fin", "mot ".repeat(100));
    s.webex_chats.window[0].body = teams_text(&long);
    let params = json!({"chat": ROOF, "message": MINE});
    let first = about(&s, "webex.delete", params.clone());
    assert_eq!(first, about(&s, "webex.delete", params.clone()));
    // Past what is said of it.
    s.webex_chats.window[0].body = teams_text(&format!("{long} autre"));
    let second = about(&s, "webex.delete", params.clone());
    assert!(first.said == second.said && first.stamp != second.stamp);
    s.webex_chats.rows.iter_mut().for_each(|r| r.members += 1);
    assert_ne!(second.said, about(&s, "webex.delete", params).said);
    done(s);
}

/// Whatever the params are, saying them neither fails nor does anything.
#[test]
fn junk_is_only_said() {
    let mut s = writing("webex-write-asked-junk");
    let ids: Vec<&'static str> = s.registry().all().iter().filter(|c| c.id.starts_with("webex.")).map(|c| c.id).collect();
    let junk =
        [json!(null), json!([]), json!("x"), json!(-1), json!({"a": 1}), json!([[5, 1, ""]]), json!("\u{202e}\n".repeat(9_000)), json!(i64::MIN)];
    for id in ids {
        s.agent_talk(id, &json!(null));
        for x in &junk {
            let mut p = serde_json::Map::new();
            for k in ["chat", "text", "message", "mentions", "bold", "files", "replyTo", "local", "person", "address", "attachment", "to", "until"] {
                p.insert(k.into(), x.clone());
            }
            for k in ["on", "read", "level", "id", "ask", "summary", "start", "unscanned", "quiet"] {
                p.insert(k.into(), x.clone());
            }
            s.agent_talk(id, &Value::Object(p));
        }
    }
    assert_eq!((asked(&mut s), states(&s)), (vec![], vec![]));
    done(s);
}
