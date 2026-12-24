// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what the question about an agent's Webex command says, in words: the space and how many are
//! in it, the person with their address, the message, the files, the text whole, that everyone is told.
//! Every command that asks is here, and one that isn't fails. What can't be named can't be allowed, and
//! what changed since it was asked is asked again. The tests set the settings its switch would.

use std::collections::BTreeSet;

use quatrelle_engine::WebexStarting;
use quatrelle_engine::mime::teams_text;
use quatrelle_engine::model::pim::teams::{Attachment, ChatKind, ChatMessage, ChatRow, Member, OutState, Sender, Status, Unsent};
use quatrelle_engine::model::pim::webex::{AppLink, Job as Asked, WebexMe, app_link};
use quatrelle_engine::model::{Job, WebexFields};

use super::sending::agents_in;
use super::talk::{asks, question, waiting};
use super::*;

const ROOF: &str = "Uk9PTTE";
const KARIM: &str = "UEVPUExFL2thcmlt";
const DIRECT: &str = "Uk9PTTM";

fn me() -> WebexMe {
    WebexMe { id: "UEVPUExFL2FuYQ".into(), name: "Ana Exemple".into(), address: "ana@studio.example".into(), org: "T1JH".into() }
}

fn message(id: &str, who: &str, words: &str) -> ChatMessage {
    let sender = Sender::User { id: who.into(), name: "A name of theirs".into(), identity_type: None, tenant_id: None };
    ChatMessage { id: id.into(), chat: ROOF.into(), sender, body: teams_text(words), ..ChatMessage::default() }
}

fn row(id: &str, name: &str) -> ChatRow {
    serde_json::from_value(json!({
        "id": id, "name": name, "kind": {"kind": "group"}, "last_line": "", "last_external": false, "at": null, "unread": 0,
        "hidden": false, "left": false, "unreadable": false, "external": false, "members": 0, "person": null, "call": false
    }))
    .unwrap()
}

/// Agents let in over a Webex with a space open, a conversation of two, a message going out not
/// confirmed, and a meeting: the local id of the message.
fn webex(name: &str) -> (MailApp, String) {
    let (mut a, _ctx) = agents_in(name);
    let s = &mut a.session;
    s.prefs.webex_client_id = "C1".into();
    s.prefs.webex_chat.on = true;
    s.apply(MailEvent::WebexSignedIn { user: Some(me().address), me: Some(me()), error: None });
    let c = &mut s.webex_chats;
    c.status = Status::UpToDate;
    let direct = ChatRow { kind: ChatKind::OneOnOne, person: Some(KARIM.into()), external: true, ..row(DIRECT, "Karim Exemple") };
    c.rows = vec![ChatRow { members: 3, ..row(ROOF, "Roof\u{202E}") }, ChatRow { link: app_link(AppLink::Im, "karim@fabrikam.example"), ..direct }];
    c.open = Some(ROOF.into());
    // Of the user's organisation, in the open space.
    let org = Some(me().org);
    let member = |id: &str, name: &str, address: &str| Member {
        user_id: id.into(),
        name: name.into(),
        address: address.into(),
        tenant_id: org.clone(),
        ..Member::default()
    };
    c.members = [member(&me().id, "Ana Exemple", &me().address), member(KARIM, "Karim Exemple", "karim@fabrikam.example")].into_iter().collect();
    let plan = Attachment::Shared {
        id: "RklMRQ".into(),
        name: "plan.pdf".into(),
        path: Some("https://api.example.com/v1/contents/RklMRQ".into()),
        link: None,
        size: None,
        mime: None,
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    };
    let shared = ChatMessage { attachments: vec![plan], ..message("TTQ", KARIM, "The plan") };
    c.window = [message("TTE", &me().id, "Who comes?"), message("TTI", KARIM, "I do"), shared].into();
    let fields = WebexFields { title: "Roof review".into(), start: NOW, end: NOW + 3600, ..WebexFields::default() };
    s.webex.sent.insert("meet1".into(), fields);
    let sent = s.run("webex.send", &json!({"chat": ROOF, "text": "On my way"})).unwrap();
    let local = sent["locals"][0].as_str().unwrap().to_string();
    s.webex_chats.outgoing[0].state = OutState::NotSent { reason: Unsent::Unconfirmed, code: None };
    let run =
        s.take_jobs().into_iter().find_map(|j| if let Job::WebexChat { job: Asked::Start { run, .. } } = j { Some(run) } else { None }).unwrap();
    let outgoing = vec![quatrelle_engine::model::pim::teams::Outgoing { seq: 1, ..s.webex_chats.outgoing[0].clone() }];
    s.apply(MailEvent::WebexChat { run, event: quatrelle_engine::model::pim::webex::Event::Outbox { outgoing, firsts: vec![] } });
    (a, local)
}

fn webex_jobs(a: &mut MailApp) -> Vec<Asked> {
    a.session.take_jobs().into_iter().filter_map(|j| if let Job::WebexChat { job } = j { Some(job) } else { None }).collect()
}

const SPACE: &str = "Conversation: “Roof” (Uk9PTTE) · Participants: 3";
const TWO: &str = "Conversation: “Karim Exemple” (karim@fabrikam.example)";
const OUTSIDE: &str = "This person is outside your organization";
const MINE: &str = "Message from “Ana Exemple” (ana@studio.example): “Who comes?”";
const UNCONFIRMED: &str = "Not confirmed: it may be in Webex";
const COPY: &str = "The copy of your messages kept on this computer is deleted too, with your favorites and what you have read.";
const LOST: &str = "1 message not sent yet will be lost";

/// Every command of Webex's that asks: params that name what is there, and what the question says.
fn every_question(local: &str) -> Vec<(&'static str, serde_json::Value, Vec<&'static str>)> {
    vec![
        ("webex.settings", json!({"clientId": "C2"}), vec!["App (client) ID: C2"]),
        ("webex.chat", json!({"on": false, "deleteCopy": true}), vec!["Stop using Webex messaging", COPY, LOST]),
        ("webex.signIn", json!({}), vec!["Use Webex messaging", "Open in browser"]),
        ("webex.signOut", json!({}), vec!["Sign out of Webex", COPY, LOST]),
        ("webex.createMeeting", json!({"summary": "Site visit", "start": "2026-12-10T12:00"}), vec!["Event: “Site visit”, "]),
        (
            "webex.updateMeeting",
            json!({"id": "meet1", "summary": "Moved", "start": "2026-12-10"}),
            vec!["Event: “Roof review”, ", "Event: “Moved”, "],
        ),
        ("webex.deleteMeeting", json!({"id": "meet1", "quiet": true}), vec!["Event: “Roof review”, ", "No one is notified"]),
        ("webex.setRead", json!({"chat": ROOF, "read": false}), vec![SPACE, "Mark as unread"]),
        ("webex.setFavorite", json!({"chat": ROOF, "on": true}), vec![SPACE, "Add to Favorites"]),
        ("webex.setNotify", json!({"chat": ROOF, "level": "mentions"}), vec![SPACE, "Notifications: Mentions only"]),
        ("webex.mute", json!({"chat": ROOF, "until": NOW + 3600}), vec![SPACE, "Mute: until "]),
        (
            "webex.send",
            json!({"chat": ROOF, "text": "Come, all\nand Bruno", "mentions": [[6, 9, "all"], [14, 19, KARIM]], "replyTo": "TTI"}),
            vec![
                SPACE,
                "In answer to “Karim Exemple” (karim@fabrikam.example): “I do”",
                "Come, @all\nand @Bruno (karim@fabrikam.example)",
                "Everyone in this space is notified",
            ],
        ),
        ("webex.edit", json!({"chat": ROOF, "message": "TTE", "text": "Nobody?"}), vec![SPACE, MINE, "Nobody?"]),
        ("webex.delete", json!({"chat": ROOF, "message": "TTE"}), vec![SPACE, MINE, "It will be deleted for everyone in this conversation."]),
        ("webex.retry", json!({"local": local}), vec![SPACE, "On my way", UNCONFIRMED]),
        ("webex.discard", json!({"local": local}), vec![SPACE, "On my way", UNCONFIRMED]),
        ("webex.startWith", json!({"address": "bruno@studio.example", "text": "Hello"}), vec!["E-mail: bruno@studio.example", "Hello"]),
        (
            "webex.download",
            json!({"message": "TTQ", "attachment": "RklMRQ", "unscanned": true}),
            vec![SPACE, "File: plan.pdf", "Open with the system's app", "Your organization's antivirus couldn't check this file"],
        ),
        ("webex.openInWebex", json!({"chat": DIRECT}), vec![TWO, OUTSIDE, "Open in Webex"]),
        ("webex.call", json!({"chat": DIRECT}), vec![TWO, OUTSIDE, "Call in Webex"]),
    ]
}

/// Each command of Webex's that asks says, in words, where, to whom and what. A new one with no place
/// here fails.
#[test]
fn every_webex_question_says_who_what_and_where() {
    let (mut a, local) = webex("agents-webex-every");
    let table = every_question(&local);
    let asked: BTreeSet<&str> = a.session.registry().all().iter().filter(|c| c.id.starts_with("webex.") && c.asks.is_some()).map(|c| c.id).collect();
    assert_eq!(asked, table.iter().map(|(id, ..)| *id).collect(), "every command that asks, each once");
    for (command, params, wanted) in table {
        let (said, can) = question(&mut a, command, &params);
        assert!(can, "{command}: {said:?}");
        for w in wanted {
            let ends = w.ends_with(' ');
            assert!(said.iter().any(|l| l == w || (ends && l.starts_with(w))), "{command}: {w:?} in {said:?}");
        }
        assert!(!said.iter().any(|l| l.contains('\u{202E}') || l.contains("A name of theirs")), "{command}: {said:?}");
        let others = matches!(command, "webex.settings" | "webex.download" | "webex.openInWebex" | "webex.call");
        let kept_here = matches!(command, "webex.setRead" | "webex.setFavorite" | "webex.setNotify" | "webex.mute");
        assert!(others || kept_here || said.iter().any(|l| l == "Account: ana@studio.example"), "{command}: {said:?}");
    }
    assert_eq!(webex_jobs(&mut a), [], "asked about, nothing done");
}

/// A space, a person, a message that isn't there: said so, and allowing it does nothing.
#[test]
fn what_webex_hasnt_cant_be_allowed() {
    let (mut a, _) = webex("agents-webex-unknown");
    for (command, params) in [
        ("webex.send", json!({"chat": "Uk9PTTk", "text": "x"})),
        ("webex.send", json!({"chat": ROOF, "text": "Bruno", "mentions": [[0, 5, "S29tZW9uZQ"]]})),
        ("webex.edit", json!({"chat": ROOF, "message": "TTk", "text": "x"})),
        ("webex.startWith", json!({"person": "S29tZW9uZQ", "text": "x"})),
        ("webex.retry", json!({"local": "webex-9"})),
    ] {
        let t = asks(&mut a, command, &params);
        assert!(waiting(&a, t).unnamed && waiting(&a, t).about.iter().any(|l| l.starts_with("Not found: ")), "{command}");
        a.agent_decide(t, true, false);
        assert!(a.agent_decisions().is_empty() && webex_jobs(&mut a).is_empty(), "{command}: not run");
        assert!(a.agent_withdraw(t));
    }
    assert_eq!(a.session.webex_chats.starting, None::<WebexStarting>);
}

/// The words of the message, the space's name or who is in it changed between the question and Allow: it
/// is asked again, as things are now, and runs then.
#[test]
fn what_changed_in_webex_is_asked_again() {
    type Change = fn(&mut MailApp);
    let cases: [(&str, serde_json::Value, Change, &str); 4] = [
        (
            "webex.delete",
            json!({"chat": ROOF, "message": "TTE"}),
            |a| a.session.webex_chats.window[0].body = teams_text("Everybody comes"),
            "“Everybody comes”",
        ),
        ("webex.send", json!({"chat": ROOF, "text": "4,000"}), |a| a.session.webex_chats.rows[0].name = "Customers".into(), "“Customers”"),
        ("webex.send", json!({"chat": ROOF, "text": "4,000"}), |a| a.session.webex_chats.rows[0].members = 90, "Participants: 90"),
        (
            "webex.edit",
            json!({"chat": ROOF, "message": "TTE", "text": "x"}),
            |a| a.session.webex_chats.rows[0].external = true,
            "Someone in this conversation is outside your organisation",
        ),
    ];
    for (n, (command, params, change, now)) in cases.into_iter().enumerate() {
        let (mut a, _) = webex(&format!("agents-webex-changed-{n}"));
        let t = asks(&mut a, command, &params);
        change(&mut a);
        a.agent_decide(t, true, false);
        assert!(webex_jobs(&mut a).is_empty() && a.agent_decisions().is_empty(), "{command}: asked again, not run");
        let ask = waiting(&a, t);
        assert!(ask.changed && ask.about.iter().any(|l| l.contains(now)), "{command}: {now:?} in {:?}", ask.about);
        a.agent_decide(t, true, false);
        assert!(matches!(a.agent_decisions().as_slice(), [(_, Ok(_))]), "{command}: as it is now");
        assert_eq!(webex_jobs(&mut a).len(), 1, "{command}");
    }
}

/// A space whose members were never read: the question says so and what to do, and has nothing to allow.
/// What only opens it may be allowed. Past the members a space is asked for, that is said too.
#[test]
fn unknown_members_are_said_in_words() {
    let (mut a, _) = webex("agents-webex-members");
    let garden = "Uk9PTTI";
    a.session.webex_chats.rows.push(row(garden, "Garden"));
    let (said, can) = question(&mut a, "webex.send", &json!({"chat": garden, "text": "Hello"}));
    let first =
        "The members of this conversation aren't known yet, so this can't be allowed: open it once in Quatrelle, then let the agent ask again";
    assert!(!can && said.iter().any(|l| l == first), "{said:?}");
    let (said, can) = question(&mut a, "webex.open", &json!({"chat": garden}));
    let maybe = "The members of this conversation aren't known yet: some may be outside your organisation";
    assert!(can && said.iter().any(|l| l == maybe), "{said:?}");
    a.session.webex_chats.rows[0].members = 500;
    a.session.webex_chats.open = None;
    let (said, can) = question(&mut a, "webex.send", &json!({"chat": ROOF, "text": "Hello"}));
    assert!(can && said.iter().any(|l| l == "Only 500 members are known: others may be outside your organisation"), "{said:?}");
}

/// The messaging switched off and its copy kept: what isn't in it is lost all the same.
#[test]
fn what_isnt_in_the_copy_is_said_to_be_lost() {
    let (mut a, _) = webex("agents-webex-not-kept");
    let refused = OutState::NotSent { reason: Unsent::Refused, code: None };
    let outgoing = vec![quatrelle_engine::model::pim::teams::Outgoing { seq: 0, state: refused, ..a.session.webex_chats.outgoing[0].clone() }];
    // Started again, to know what its worker is called.
    a.session.run("webex.chat", &json!({"on": false})).unwrap();
    a.session.run("webex.chat", &json!({"on": true})).unwrap();
    let start = |j| if let Job::WebexChat { job: Asked::Start { run, .. } } = j { Some(run) } else { None };
    let run = a.session.take_jobs().into_iter().find_map(start).unwrap();
    a.session.apply(MailEvent::WebexChat { run, event: quatrelle_engine::model::pim::webex::Event::Outbox { outgoing, firsts: vec![] } });
    let (said, _) = question(&mut a, "webex.chat", &json!({"on": false}));
    assert!(said.iter().any(|l| l.starts_with("1 message not sent isn't in the copy: ")), "{said:?}");
}
