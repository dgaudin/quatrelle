// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of Webex's chat in the engine: whether it runs, whose copy is kept, which events are obeyed,
//! and what its commands take.

use quatrelle_model::WebexError;
use quatrelle_model::pim::teams::{ChatKind, ChatSetting, Member, NotifyLevel, NotifyOf, Sender};
use quatrelle_model::pim::webex::{Event as Said, Job as Asked, Mark, WebexChatSettings};
use serde_json::json;

use super::*;
use crate::tests::{done, sample_session};
use crate::{ChatNotify, ChatService};

mod reading;
mod writing;

/// The account's own person, by the id Webex gives them.
pub(crate) fn me() -> WebexMe {
    WebexMe { id: "UEVPUExFL2FuYQ".into(), name: "Ana Exemple".into(), address: "ana@studio.example".into(), org: "T1JHL3N0dWRpbw".into() }
}

pub(crate) fn karim() -> WebexMe {
    WebexMe { id: "UEVPUExFL2thcmlt".into(), name: "Karim Exemple".into(), address: "karim@fabrikam.example".into(), org: "T1JHL2ZhYnJpa2Ft".into() }
}

/// The full path of a file called `name`, on whichever system the tests run: `/tmp/…` isn't one on
/// Windows.
pub(crate) fn at(name: &str) -> String {
    if cfg!(windows) { format!(r"C:\tmp\{name}") } else { format!("/tmp/{name}") }
}

/// What was asked of the Webex worker, and of the meetings' thread.
pub(crate) fn asked(s: &mut Session) -> Vec<Asked> {
    s.take_jobs().into_iter().filter_map(|j| if let Job::WebexChat { job } = j { Some(job) } else { None }).collect()
}

/// A session whose chat is on, allowed to [`me`], and running.
pub(crate) fn running(name: &str) -> Session {
    let mut s = sample_session(name);
    s.prefs.webex_client_id = "C1".into();
    s.prefs.webex_chat.on = true;
    s.apply(signed_in(Some(me())));
    asked(&mut s);
    s
}

pub(crate) fn signed_in(me: Option<WebexMe>) -> Event {
    Event::WebexSignedIn { user: me.as_ref().map(|m| m.address.clone()), me, error: None }
}

/// The worker says this, of the start going.
pub(crate) fn says(s: &mut Session, event: Said) {
    let run = s.webex_chats.run;
    s.apply(Event::WebexChat { run, event });
}

/// A row of the list.
pub(crate) fn row(id: &str, name: &str) -> ChatRow {
    ChatRow {
        id: id.into(),
        name: name.into(),
        kind: ChatKind::Group,
        last_line: String::new(),
        last_external: false,
        at: Some(1_793_000_000_000),
        unread: 0,
        hidden: false,
        left: false,
        unreadable: false,
        external: false,
        members: 0,
        person: None,
        call: false,
        unchecked: false,
        federated: false,
        source: None,
        favorite: false,
        archived: false,
        muted: false,
        link: None,
        ..Default::default()
    }
}

fn start(run: u64, client_id: &str, me: WebexMe) -> Asked {
    Asked::Start { run, client_id: client_id.into(), me }
}

/// The start going.
fn run_of(s: &Session) -> u64 {
    s.webex_chats.run
}

/// Off, as it is at first: nothing is asked, not a permission either, whatever is signed in.
#[test]
fn switched_off_nothing_is_asked() {
    let mut s = sample_session("webex-chat-off");
    s.prefs.webex_client_id = "C1".into();
    assert_eq!(s.prefs.webex_chat, WebexChatSettings::default());
    s.run("webex.signIn", &json!({})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::WebexSignIn { chat: false, .. })));
    s.apply(signed_in(None));
    s.webex_start();
    assert_eq!((asked(&mut s), s.webex_unavailable().is_some()), (vec![], true));
    s.module = Module::Webex;
    s.webex_fallback();
    assert_eq!(s.module, Module::Mail);
    for (command, params) in
        [("webex.open", json!({"chat": null})), ("webex.send", json!({"chat": "R", "text": "x"})), ("webex.people", json!({"query": "an"}))]
    {
        assert!(matches!(s.run(command, &params), Err(CmdError::Disabled(_))), "{command}");
    }
    assert!(matches!(s.run("view.module", &json!({"name": "webex"})), Err(CmdError::Disabled(_))));
    assert_eq!(asked(&mut s), []);
    done(s);
}

/// Switched on, the next sign-in asks for its permissions; once given, the worker starts for who signed
/// in.
#[test]
fn switched_on_and_allowed_it_starts() {
    let mut s = sample_session("webex-chat-on");
    s.prefs.webex_client_id = "C1".into();
    let said = s.run("webex.chat", &json!({"on": true})).unwrap();
    assert_eq!((said, asked(&mut s)), (json!({"on": true, "allowed": false}), vec![]), "nothing before its permissions");
    s.run("webex.signIn", &json!({})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::WebexSignIn { chat: true, .. })));
    s.apply(signed_in(Some(me())));
    let run = run_of(&s);
    assert_eq!((asked(&mut s), s.webex_unavailable()), (vec![start(run, "C1", me())], None));
    // The meetings' sign-in is the same, as before.
    assert!(s.prefs.webex_signed_in && s.prefs.webex_user == "ana@studio.example");
    s.run("view.module", &json!({"name": "webex"})).unwrap();
    assert_eq!(s.module, Module::Webex);
    done(s);
}

/// An administrator's no: the sign-in there was stays, the meetings' and the chat's.
#[test]
fn a_sign_in_refused_changes_nothing() {
    let mut s = running("webex-chat-refused");
    s.webex.signing_in = true;
    let error = WebexError::NotAllowed { code: "policy_denied".into() };
    s.apply(Event::WebexSignedIn { user: None, me: None, error: Some(error.clone()) });
    assert_eq!((s.webex.signing_in, s.webex.sign_in_error.clone()), (false, Some(error)));
    assert!(s.prefs.webex_signed_in && s.prefs.webex_chat.allowed && s.prefs.webex_chat.me == me());
    assert_eq!((asked(&mut s), s.webex_unavailable()), (vec![], None));
    done(s);
}

/// The copy is one person's: another's sign-in, or a sign-out, deletes it.
#[test]
fn a_copy_goes_with_its_person() {
    let mut s = running("webex-chat-person");
    // The same one again: the worker is told, for it may have been waiting on the sign-in.
    let before = run_of(&s);
    s.apply(signed_in(Some(me())));
    assert!(run_of(&s) != before);
    assert_eq!(asked(&mut s), [start(run_of(&s), "C1", me())]);
    s.apply(signed_in(Some(karim())));
    assert_eq!(asked(&mut s), [Asked::Stop { me: me(), forget: true }, start(run_of(&s), "C1", karim())]);
    s.run("webex.signOut", &json!({})).unwrap();
    assert_eq!(asked(&mut s), [Asked::Stop { me: karim(), forget: true }]);
    assert_eq!(s.prefs.webex_chat, WebexChatSettings { on: true, ..Default::default() }, "still on, with no one");
    done(s);
}

/// A sign-in without the chat's permissions (refused, or the chat was off then) stops it; the copy stays
/// for the same person, and goes for another.
#[test]
fn a_sign_in_for_the_meetings_alone_stops_the_chat() {
    let mut s = running("webex-chat-meetings");
    let meetings = |address: &str| Event::WebexSignedIn { user: Some(address.into()), me: None, error: None };
    s.apply(meetings("Ana@Studio.example"));
    assert_eq!(asked(&mut s), [Asked::Stop { me: me(), forget: false }]);
    assert_eq!((s.webex_unavailable().is_some(), s.prefs.webex_chat.me.clone()), (true, me()));
    s.apply(meetings("karim@fabrikam.example"));
    assert_eq!(asked(&mut s), [Asked::Stop { me: me(), forget: true }]);
    assert!(!s.prefs.webex_chat.me.usable());
    done(s);
}

/// Switched off: the copy stays, or goes when that is asked; switched on again, no new sign-in.
#[test]
fn switched_off_the_copy_stays_unless_told() {
    let mut s = running("webex-chat-switch");
    s.module = Module::Webex;
    s.run("webex.chat", &json!({"on": false})).unwrap();
    assert_eq!((asked(&mut s), s.module), (vec![Asked::Stop { me: me(), forget: false }], Module::Mail));
    s.run("webex.chat", &json!({"on": true})).unwrap();
    assert_eq!(asked(&mut s), [start(run_of(&s), "C1", me())]);
    s.run("webex.chat", &json!({"on": false, "deleteCopy": true})).unwrap();
    assert_eq!(asked(&mut s), [Asked::Stop { me: me(), forget: true }]);
    // Off already, the copy can still be deleted.
    s.run("webex.chat", &json!({"on": false, "deleteCopy": true})).unwrap();
    assert_eq!(asked(&mut s), [Asked::Stop { me: me(), forget: true }]);
    assert!(s.prefs.webex_signed_in, "the meetings never knew");
    done(s);
}

/// At the next start the worker goes on with what is kept; a token refused meanwhile keeps the chat
/// there, and it says so itself.
#[test]
fn it_goes_on_at_the_next_start() {
    let mut s = running("webex-chat-start");
    s.webex_chats = WebexChats::default();
    s.prefs.webex_signed_in = false;
    s.webex_start();
    assert_eq!(asked(&mut s), [start(run_of(&s), "C1", me())]);
    s.webex_start();
    assert_eq!(asked(&mut s), [], "once");
    // Another integration: the same person's worker is told.
    s.run("webex.settings", &json!({"clientId": "C2"})).unwrap();
    assert_eq!(asked(&mut s), [start(run_of(&s), "C2", me())]);
    s.run("webex.settings", &json!({"clientId": ""})).unwrap();
    assert_eq!(asked(&mut s), [Asked::Stop { me: me(), forget: false }]);
    done(s);
}

/// What a worker that is ending still says, or one started before, changes nothing.
#[test]
fn an_event_of_another_start_changes_nothing() {
    let mut s = running("webex-chat-runs");
    let run = run_of(&s);
    let offline = Said::Status { status: Status::Offline, again: Some(1_793_000_030) };
    for other in [0, run.wrapping_sub(1), run.wrapping_add(1)] {
        s.apply(Event::WebexChat { run: other, event: offline.clone() });
        assert_eq!((s.webex_chats.status.clone(), s.webex_chats.again), (Status::default(), None), "{other}");
    }
    says(&mut s, offline.clone());
    assert_eq!((s.webex_chats.status.clone(), s.webex_chats.again), (Status::Offline, Some(1_793_000_030)));
    // Stopped, nobody is obeyed, whatever the number.
    s.run("webex.chat", &json!({"on": false})).unwrap();
    for run in [run, 0] {
        s.apply(Event::WebexChat { run, event: offline.clone() });
        assert_eq!(s.webex_chats.status, Status::default());
    }
    done(s);
}

/// Every param is checked before anything is asked: a wrong one is refused as such, a right one is asked
/// of the worker, or answered by what there is.
#[test]
fn a_commands_params_are_checked_first() {
    let mut s = running("webex-chat-params");
    s.webex_chats.rows = vec![row("Uk9PTTE", "Roof"), row("Uk9PTTI", "Garden")];
    s.run("webex.open", &json!({"chat": "Uk9PTTE"})).unwrap();
    assert_eq!(asked(&mut s), [Asked::Open { chat: Some("Uk9PTTE".into()), focused: true }]);
    let now = s.clock.now;
    let wrong = [
        ("webex.chat", json!({})),
        ("webex.chat", json!({"on": "yes"})),
        ("webex.chat", json!({"on": true, "deleteCopy": true})),
        ("webex.open", json!({})),
        ("webex.open", json!({"chat": "../x"})),
        ("webex.open", json!({"chat": "Uk9PTTM"})),
        ("webex.older", json!({"chat": "Uk9PTTI"})),
        ("webex.filter", json!({"filter": "archived"})),
        ("webex.actions", json!({"chat": "Uk9PTTM"})),
        ("webex.actions", json!({"message": "a/b"})),
        ("webex.setRead", json!({"chat": "Uk9PTTE"})),
        ("webex.setRead", json!({"chat": "Uk9PTTE", "read": false, "message": "TQ"})),
        ("webex.setRead", json!({"chat": "Uk9PTTE", "read": true, "message": "a b"})),
        ("webex.setFavorite", json!({"chat": "Uk9PTTE", "on": 1})),
        ("webex.setNotify", json!({"chat": "Uk9PTTE", "level": "loud"})),
        ("webex.mute", json!({"chat": "Uk9PTTE", "until": now})),
        ("webex.send", json!({"chat": "Uk9PTTE", "text": " "})),
        ("webex.send", json!({"chat": "Uk9PTTM", "text": "x"})),
        ("webex.send", json!({"chat": "Uk9PTTE", "text": "é", "bold": [[0, 1]]})),
        ("webex.send", json!({"chat": "Uk9PTTE", "text": "x", "replyTo": "a/b"})),
        ("webex.send", json!({"chat": "Uk9PTTE", "text": "x", "files": at("a")})),
        ("webex.edit", json!({"chat": "Uk9PTTI", "message": "TQ", "text": "x"})),
        ("webex.edit", json!({"chat": "Uk9PTTE", "message": "TQ", "text": ""})),
        ("webex.delete", json!({"chat": "Uk9PTTE", "message": ".."})),
        ("webex.retry", json!({"local": ""})),
        ("webex.discard", json!({"local": "x".repeat(65)})),
        ("webex.retry", json!({"local": "webex-1"})),
        ("webex.discard", json!({"local": "webex-1"})),
        ("webex.people", json!({"query": "x".repeat(65)})),
        ("webex.people", json!({"query": "a\nb"})),
        ("webex.startWith", json!({"text": "x"})),
        ("webex.startWith", json!({"person": "UA", "address": "a@studio.example", "text": "x"})),
        ("webex.startWith", json!({"address": "a@b&sip=c", "text": "x"})),
        ("webex.startWith", json!({"person": "UEVPUExF", "text": "x"})),
        ("webex.startWith", json!({"address": "bruno@studio.example", "text": ""})),
        ("webex.download", json!({"message": "TQ", "attachment": "Rg", "to": "plan.pdf"})),
        ("webex.download", json!({"message": "TQ", "attachment": "../x"})),
        ("webex.openInWebex", json!({})),
        ("webex.call", json!({"chat": "Uk9PTTM"})),
    ];
    for (command, params) in wrong {
        assert!(matches!(s.run(command, &params), Err(CmdError::Params(_))), "{command} {params}");
    }
    let reading = [
        ("webex.older", json!({"chat": "Uk9PTTE"})),
        ("webex.setRead", json!({"chat": "Uk9PTTI", "read": true, "message": "TQ"})),
        ("webex.setFavorite", json!({"chat": "Uk9PTTI", "on": true})),
        ("webex.setNotify", json!({"chat": "Uk9PTTI", "level": "mentions"})),
        ("webex.mute", json!({"chat": "Uk9PTTI", "until": 0})),
        ("webex.mute", json!({"chat": "Uk9PTTI", "until": now + 60})),
    ];
    assert_eq!(asked(&mut s), [], "a wrong one asks nothing");
    for (command, params) in reading {
        assert!(s.run(command, &params).is_ok(), "{command} {params}");
    }
    let garden = || "Uk9PTTI".to_string();
    let keep = |setting| Asked::Keep { chat: garden(), setting };
    let asked_for = [
        Asked::Mark { chat: garden(), mark: Mark::UpTo("TQ".into()) },
        keep(ChatSetting::Favorite(true)),
        keep(ChatSetting::Notify(NotifyLevel::Mentions)),
        keep(ChatSetting::MuteUntil(0)),
        keep(ChatSetting::MuteUntil(now + 60)),
    ];
    assert_eq!(asked(&mut s), asked_for, "nothing older is asked of an empty window");
    let right = [
        ("webex.send", json!({"chat": "Uk9PTTE", "text": "x", "mentions": [[0, 1, "all"]]})),
        ("webex.send", json!({"chat": "Uk9PTTE", "text": "", "files": [at("plan.pdf")]})),
        ("webex.edit", json!({"chat": "Uk9PTTE", "message": "TQ", "text": "x"})),
        ("webex.delete", json!({"chat": "Uk9PTTE", "message": "TQ"})),
        ("webex.people", json!({"query": "an"})),
        ("webex.startWith", json!({"address": " bruno@studio.example ", "text": "x"})),
        ("webex.download", json!({"message": "TQ", "attachment": "Rg", "to": at("plan.pdf"), "unscanned": true})),
        ("webex.openInWebex", json!({"chat": "Uk9PTTE"})),
        ("webex.call", json!({"chat": "Uk9PTTE"})),
    ];
    for (command, params) in right {
        let said = s.run(command, &params);
        assert!(!matches!(said, Err(CmdError::Params(_))), "{command} {params}: {said:?}");
    }
    // What there is nothing of (a message, a person's address) asks nothing all the same.
    let kinds = asked(&mut s);
    assert!(matches!(kinds[..], [Asked::Send { .. }, Asked::Send { .. }, Asked::People { .. }, Asked::StartDirect { .. }]), "{kinds:?}");
    done(s);
}

/// Everything shown, without a sound, until it is changed; and Talk keeps following Teams.
#[test]
fn its_notifications_are_its_own() {
    let mut s = sample_session("webex-chat-notify");
    assert_eq!(s.prefs.chat_notify(ChatService::Webex), ChatNotify { show: true, of: NotifyOf::All, sound: false, text: true });
    let talk = s.prefs.chat_notify(ChatService::Talk);
    s.run("notify.source", &json!({"source": "webex", "of": "direct", "sound": true})).unwrap();
    assert_eq!(s.prefs.chat_notify(ChatService::Webex), ChatNotify { show: true, of: NotifyOf::Direct, sound: true, text: true });
    assert_eq!(s.prefs.chat_notify(ChatService::Talk), talk);
    s.run("teams.settings", &json!({"notify": false})).unwrap();
    assert!(s.prefs.chat_notify(ChatService::Webex).show);
    assert!(s.run("notify.source", &json!({"source": "webex", "ring": true})).is_err());
    let kept: crate::Prefs = serde_json::from_value(serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert_eq!(kept.chat_notify(ChatService::Webex), s.prefs.chat_notify(ChatService::Webex));
    done(s);
}

/// The settings written before the chat was there are read as they were, and one that never used it
/// writes nothing of it.
#[test]
fn the_settings_are_kept() {
    let mut s = running("webex-chat-kept");
    s.run("webex.localNoted", &json!({})).unwrap();
    let written = serde_json::to_value(&s.prefs).unwrap();
    let kept: crate::Prefs = serde_json::from_value(written).unwrap();
    assert_eq!(kept.webex_chat, WebexChatSettings { on: true, allowed: true, noted: true, waiting: 0, me: me() });
    let first = serde_json::to_value(crate::Prefs::default()).unwrap();
    assert!(first.get("webexChat").is_none() && first["notifying"].get("webex").is_none());
    done(s);
}

/// The user's own message can be edited and deleted; anyone else's, and one with a file, can't be
/// edited.
#[test]
fn only_ones_own_message_is_changed() {
    let mut s = running("webex-chat-own");
    s.webex_chats.rows = vec![row("Uk9PTTE", "Roof")];
    s.webex_show(Some("Uk9PTTE".into()));
    let from = |id: &str, who: &WebexMe| ChatMessage {
        id: id.into(),
        chat: "Uk9PTTE".into(),
        sender: Sender::User { id: who.id.clone(), name: who.name.clone(), identity_type: None, tenant_id: None },
        body: quatrelle_mime::teams_text("On garde la salle du bas ?"),
        ..ChatMessage::default()
    };
    s.webex_chats.window = [from("TTE", &me()), from("TTI", &karim())].into();
    let may = |s: &Session, id: &str| {
        let m = s.webex_chats.message(id).unwrap();
        (s.chat_editable(ChatService::Webex, m), s.chat_deletable(ChatService::Webex, m), s.chat_typed(ChatService::Webex, id).map(|t| t.text))
    };
    assert_eq!(may(&s, "TTE"), (true, true, Some("On garde la salle du bas ?".into())));
    assert_eq!(may(&s, "TTI"), (false, false, None));
    s.webex_chats.may_write = MayWrite::Moderators;
    assert_eq!(may(&s, "TTE"), (false, true, None));
    done(s);
}

/// Who is outside the organisation is said by the members, and by nothing while they aren't known.
#[test]
fn an_outsider_is_told_by_the_members() {
    let mut s = running("webex-chat-outsider");
    let from = |id: &str| ChatMessage {
        sender: Sender::User { id: id.into(), name: "Ana Exemple".into(), identity_type: None, tenant_id: None },
        ..ChatMessage::default()
    };
    let member = |who: &WebexMe, org: Option<&str>| Member { user_id: who.id.clone(), tenant_id: org.map(str::to_string), ..Member::default() };
    assert_eq!(s.webex_outsider(&from(&me().id)), None);
    s.webex_chats.members = [member(&me(), Some(&me().org)), member(&karim(), Some(&karim().org))].into_iter().collect();
    assert_eq!((s.webex_outsider(&from(&me().id)), s.webex_outsider(&from(&karim().id))), (Some(false), Some(true)));
    assert_eq!(s.webex_outsider(&from("S29tZW9uZQ")), Some(true), "no longer a member, under a colleague's name");
    s.webex_chats.members = [member(&me(), None)].into_iter().collect();
    assert_eq!(s.webex_outsider(&from(&me().id)), Some(true), "no organisation said");
    done(s);
}
