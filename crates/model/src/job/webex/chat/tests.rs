// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the types of Webex's chat: what is written of them is read back, and what an id, an address
//! and a link may be.

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::*;
use crate::pim::talk::PreviewAnswer;
use crate::pim::teams::{
    ChatMessage, ChatRow, ChatSetting, FileOutcome, FileWhy, LocalChat, News, NotCreated, NotifyLevel, OutKind, Outgoing, Part, Person, Status,
    ThreadMark,
};

fn round<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(v: T) {
    let text = serde_json::to_string(&v).unwrap();
    assert_eq!(serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
}

fn me() -> WebexMe {
    WebexMe { id: "UEVPUExF".into(), name: "Ana Exemple".into(), address: "ana@studio.example".into(), org: "T1JH".into() }
}

fn text() -> NewText {
    NewText { mentions: vec![Mention { id: 0, text: "Everyone".into(), user_id: Some(assumed::EVERYONE.into()) }], ..NewText::default() }
}

fn row(id: &str) -> ChatRow {
    let kind = ChatKind::Group;
    ChatRow {
        id: id.into(),
        name: "Roof".into(),
        kind,
        last_line: "The plan".into(),
        last_external: true,
        at: Some(5),
        unread: 2,
        hidden: false,
        left: false,
        unreadable: false,
        external: true,
        members: 5,
        person: None,
        call: false,
        unchecked: false,
        federated: false,
        source: None,
        favorite: true,
        archived: false,
        muted: false,
        link: None,
        ..Default::default()
    }
}

#[test]
fn every_job_is_read_back_as_it_was_written() {
    let chat = || "Uk9PTQ".to_string();
    let local = || "webex-1".to_string();
    let message = || "TUVTU0FHRQ".to_string();
    let jobs = [
        Job::Start { run: u64::MAX, client_id: "C1".into(), me: me() },
        Job::Stop { me: me(), forget: true },
        Job::Open { chat: Some(chat()), focused: true },
        Job::Open { chat: None, focused: false },
        Job::Older { chat: chat(), before: i64::MAX },
        Job::Mark { chat: chat(), mark: Mark::All },
        Job::Mark { chat: chat(), mark: Mark::Unread },
        Job::Mark { chat: chat(), mark: Mark::UpTo(message()) },
        Job::Keep { chat: chat(), setting: ChatSetting::Favorite(true) },
        Job::Keep { chat: chat(), setting: ChatSetting::Notify(NotifyLevel::Mentions) },
        Job::Keep { chat: chat(), setting: ChatSetting::MuteUntil(9) },
        Job::Send { chat: chat(), local: local(), text: text(), reply_to: Some(message()), file: Some(Part::File { path: "/tmp/plan.pdf".into() }) },
        Job::Send { chat: chat(), local: local(), text: text(), reply_to: None, file: None },
        Job::Edit { chat: chat(), local: local(), message: message(), created: 5, text: text() },
        Job::Delete { chat: chat(), local: local(), message: message(), created: 5 },
        Job::Retry { local: local() },
        Job::Discard { local: local() },
        Job::People { ask: 7, query: "an".into() },
        Job::StartDirect { local: local(), to: DirectTo::Person("UEVPUExF".into()), text: text() },
        Job::StartDirect { local: local(), to: DirectTo::Address("bruno@studio.example".into()), text: text() },
        Job::File { chat: chat(), message: message(), attachment: "Q09OVEVOVA".into(), to: Some("/tmp/plan.pdf".into()), unscanned: false },
        Job::File { chat: chat(), message: message(), attachment: "Q09OVEVOVA".into(), to: None, unscanned: true },
        Job::Preview { chat: chat(), message: message(), attachment: "Q09OVEVOVA".into() },
    ];
    for job in jobs {
        // As it travels: in the pool's own job.
        round(crate::Job::WebexChat { job: job.clone() });
        round(job);
    }
    round(crate::Job::WebexSignIn { client_id: "C1".into(), chat: true });
    let before: crate::Job = serde_json::from_str(r#"{"job":"webexSignIn","client_id":"C1"}"#).unwrap();
    assert_eq!(before, crate::Job::WebexSignIn { client_id: "C1".into(), chat: false });
}

#[test]
fn every_event_is_read_back_as_it_was_written() {
    let chat = || "Uk9PTQ".to_string();
    let message = ChatMessage { id: "TUVTU0FHRQ".into(), chat: chat(), ..ChatMessage::default() };
    let member = Member { user_id: "UEVPUExF".into(), name: "Ana Exemple".into(), tenant_id: Some("T1JH".into()), ..Member::default() };
    let news = News {
        chat: chat(),
        message: message.id.clone(),
        sender: "Karim Exemple".into(),
        external: true,
        app: false,
        mentions_me: true,
        chat_name: Some("Roof".into()),
        direct: false,
        hidden: false,
        text: "The plan".into(),
        at: 5,
        ..Default::default()
    };
    let out = Outgoing {
        seq: 3,
        local: "webex-1".into(),
        chat: chat(),
        what: OutKind::Edit { message: message.id.clone(), created: 5 },
        ..Outgoing::default()
    };
    let person =
        Person { id: "UEVPUExF".into(), name: "Ana Exemple".into(), address: "ana@studio.example".into(), guest: false, ..Default::default() };
    let preview = |answer| Event::Preview { chat: chat(), attachment: "Q09OVEVOVA".into(), answer };
    let file = |outcome| Event::File { chat: chat(), message: "TUVTU0FHRQ".into(), attachment: "Q09OVEVOVA".into(), outcome };
    let mut events = vec![
        Event::Status { status: Status::Offline, again: Some(1_793_000_000) },
        Event::Status { status: Status::UpToDate, again: None },
        Event::Chats { rows: vec![row("Uk9PTQ")], whole: true },
        Event::Kept { chats: vec![LocalChat { chat: chat(), favorite: true, level: NotifyLevel::Mentions, ..LocalChat::default() }] },
        Event::Gone { chat: chat() },
        preview(PreviewAnswer::Bytes { bytes: vec![1, 2] }),
        preview(PreviewAnswer::Refused),
        preview(PreviewAnswer::Later),
        Event::Messages { chat: chat(), messages: vec![message.clone()], fresh: true, older: true },
        Event::Changed { chat: chat(), messages: vec![message] },
        Event::Outbox {
            outgoing: vec![out],
            firsts: vec![super::First { local: "webex-1".into(), name: "Bruno".into(), address: "bruno@studio.example".into() }],
        },
        Event::News { news: vec![news] },
        Event::People { ask: 7, people: vec![person], failed: false },
        Event::Started { local: "webex-1".into(), result: Ok(chat()) },
        file(FileOutcome::Saved { path: "/tmp/plan.pdf".into() }),
    ];
    for may_write in [MayWrite::Yes, MayWrite::Moderators, MayWrite::ReadOnly, MayWrite::Unreadable] {
        events.push(Event::Opened { chat: chat(), members: vec![member.clone()], may_write });
    }
    for why in [NotCreated::Offline, NotCreated::Refused, NotCreated::TooMany, NotCreated::Unconfirmed] {
        events.push(Event::Started { local: "webex-1".into(), result: Err(why) });
    }
    for why in [FileWhy::Scanning, FileWhy::Infected, FileWhy::Unscanned] {
        events.push(file(FileOutcome::Failed { why, code: Some("HTTP 423".into()) }));
    }
    for event in events {
        round(crate::Event::WebexChat { run: 2, event: event.clone() });
        round(event);
    }
    round(crate::Event::WebexSignedIn { user: Some("ana@studio.example".into()), me: Some(me()), error: None });
    let before: crate::Event = serde_json::from_str(r#"{"event":"webexSignedIn","user":"ana@studio.example","error":null}"#).unwrap();
    assert!(matches!(before, crate::Event::WebexSignedIn { me: None, .. }));
}

/// The settings are read back with what is missing at first, and nothing of them is on by itself.
#[test]
fn the_settings_begin_off() {
    let first = WebexChatSettings::default();
    assert!(!first.on && !first.allowed && !first.me.usable() && first.is_default());
    round(WebexChatSettings { on: true, allowed: true, noted: true, waiting: 2, me: me() });
    assert_eq!(serde_json::from_str::<WebexChatSettings>(r#"{"on":true,"later":5}"#).unwrap(), WebexChatSettings { on: true, ..first });
    round(Space { id: "Uk9PTQ".into(), kind: ChatKind::Group, title: Some("Roof".into()), announcements: true, activity: 5, ..Space::default() });
}

/// An id goes in an address and in a record's name: nothing that could mean another place.
#[test]
fn an_id_holds_nothing_but_letters_digits_and_three_signs() {
    for id in ["Y2lzY29zcGFyazovL3VzL1JPT00vMQ", "a", "a-b_c==", &"x".repeat(MAX_WEBEX_ID)] {
        assert!(webex_id_ok(id), "{id}");
    }
    for id in ["", "a/b", "/", "..", ".", "a b", "a\n", "a%2f", "a?b", "a&b", "é", "a\0", &"x".repeat(MAX_WEBEX_ID + 1)] {
        assert!(!webex_id_ok(id), "{id:?}");
    }
}

#[test]
fn a_link_to_the_application_is_made_of_a_plain_address_alone() {
    let im = |a: &str| app_link(AppLink::Im, a);
    assert_eq!(im("ana@studio.example").as_deref(), Some("webexteams://im?email=ana@studio.example"));
    assert_eq!(app_link(AppLink::Call, "ana@studio.example").as_deref(), Some("webexteams://meet?sip=ana@studio.example"));
    assert_eq!(im("ana+roof@studio.example").as_deref(), Some("webexteams://im?email=ana%2Broof@studio.example"));
    assert_eq!(im("o'neil@studio.example").as_deref(), Some("webexteams://im?email=o%27neil@studio.example"));
    let long = format!("ana@{}.example", "a".repeat(240));
    let hostile = [
        "",
        "ana",
        "@studio.example",
        "ana@",
        "ana@studio",
        "a@b&sip=c",
        "a@studio.example&sip=c",
        "a b@studio.example",
        " ana@studio.example",
        "ana@studio.example\n",
        "ana@studio.example\r\nx",
        "ana@studio.example#x",
        "ana@studio.example?x",
        "ana@bruno@studio.example",
        "ana@studio..example",
        "ana@-studio.example",
        "ana@.studio.example",
        "ana%26@studio.example",
        "ana\u{202E}@studio.example",
        "anà@studio.example",
        "ana@studio.example/x",
        "\"ana\"@studio.example",
        &long,
    ];
    for address in hostile {
        assert_eq!((im(address), app_link(AppLink::Call, address)), (None, None), "{address:?}");
        assert!(!webex_address_ok(address), "{address:?}");
        assert!(!app_link_ok(&format!("webexteams://im?email={address}")), "{address:?}");
    }
}

/// Checked again where it is opened: only what is made here passes, to the letter.
#[test]
fn only_a_link_made_here_is_opened() {
    for address in ["ana@studio.example", "ana+roof@studio.example", "o'neil@studio.example"] {
        for to in [AppLink::Im, AppLink::Call] {
            let link = app_link(to, address).unwrap();
            assert!(app_link_ok(&link), "{address}");
            assert_eq!(app_address(&link).as_deref(), Some(address));
        }
    }
    let others = [
        "",
        "https://studio.example",
        "webexteams://im?email=",
        "webexteams://im?email=a@b&sip=c",
        "webexteams://im?space=Uk9PTQ",
        "webexteams://im?email=ana+roof@studio.example",
        "webexteams://im?email=ana%2broof@studio.example",
        "WEBEXTEAMS://im?email=ana@studio.example",
        "webexteams://meet?sip=ana@studio.example&email=x",
        "file:///etc/passwd",
        "webexteams://im?email=ana@studio.example\n",
    ];
    for link in others {
        assert!(!app_link_ok(link), "{link:?}");
    }
}

/// An answer to an answer goes to the first message.
#[test]
fn an_answer_goes_to_the_first_of_its_thread() {
    let of = |root: Option<&str>| ChatMessage {
        id: "M2".into(),
        thread: root.map(|r| ThreadMark { root: r.into(), ..ThreadMark::default() }),
        ..ChatMessage::default()
    };
    assert_eq!(assumed::reply_parent(&of(None)), "M2");
    assert_eq!(assumed::reply_parent(&of(Some("M1"))), "M1");
    assert_eq!(assumed::reply_parent(&of(Some(""))), "M2");
}

#[test]
fn a_member_whose_organisation_isnt_said_is_external() {
    let of = |org: Option<&str>| Member { tenant_id: org.map(str::to_string), ..Member::default() };
    assert!(is_internal(&of(Some("T1JH")), "T1JH"));
    for (theirs, mine) in [(None, "T1JH"), (Some("other"), "T1JH"), (Some("t1jh"), "T1JH"), (Some(""), ""), (None, "")] {
        assert!(!is_internal(&of(theirs), mine), "{theirs:?} {mine:?}");
    }
}

/// An image is shown by what Webex says of it: its type, or its name when the type says nothing, and a
/// size within the bound. Hostile: another kind under an image's name, no size, no address.
#[test]
fn only_an_image_of_a_known_size_is_shown() {
    let file = |name: &str, mime: Option<&str>, size: Option<u64>, path: Option<&str>| Attachment::Shared {
        id: "F1".into(),
        name: name.into(),
        path: path.map(str::to_string),
        link: None,
        size,
        mime: mime.map(str::to_string),
        preview: None,
        audio: false,
        voice: false,
        no_save: false,
    };
    let at = Some("https://api.example.com/v1/contents/F1");
    for (name, mime) in
        [("a.PNG", None), ("a.jpg", Some("application/octet-stream")), ("a.jpeg", None), ("a.gif", None), ("a.webp", None), ("a", Some("image/png"))]
    {
        assert!(shows_picture(&file(name, mime, Some(5), at)), "{name} {mime:?}");
    }
    for (name, mime) in [("a.pdf", None), ("a.svg", None), ("png", None), ("", None), ("a.png", Some("image/svg+xml")), ("a.exe", Some("text/plain"))]
    {
        assert!(!shows_picture(&file(name, mime, Some(5), at)), "{name} {mime:?}");
    }
    assert!(shows_picture(&file("a.png", None, Some(WEBEX_PICTURE_MAX), at)));
    for (size, path) in [(None, at), (Some(0), at), (Some(WEBEX_PICTURE_MAX + 1), at), (Some(5), None), (Some(5), Some(""))] {
        assert!(!shows_picture(&file("a.png", None, size, path)), "{size:?} {path:?}");
    }
}
