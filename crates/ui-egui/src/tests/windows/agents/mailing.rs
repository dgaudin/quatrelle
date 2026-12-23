// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what the question about an agent's mail says. Only what the command takes, first of
//! all whom it goes to (in the notification too, which shows three lines), then all that goes;
//! and however long it is, whom it goes to and its buttons stay on the screen.

use super::sending::agents_in;
use super::*;
use quatrelle_engine::mime::{InlinePicture, OutAttachment};
use quatrelle_engine::{LinkAttachment, LinkState};

/// What the question asked for `command` with `params` says.
fn question(a: &mut MailApp, command: &str, params: &serde_json::Value) -> Vec<String> {
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": command, "params": params})) else {
        panic!("{command} with {params} wasn't asked about")
    };
    let about = a.ui.agents.asks.iter().find(|x| x.ticket == t).expect("asked").about.clone();
    assert!(a.agent_withdraw(t));
    about
}

/// Params Send doesn't take never reach the user: a recipient, an event or a message named beside
/// the message written read as what was about to go. Each is refused, by its name.
#[test]
fn what_send_doesnt_take_is_refused_and_never_said() {
    let (mut a, _ctx) = agents_in("agents-send-params");
    let uid = a.session.run("event.create", &json!({"account": "sample", "summary": "Team lunch", "start": "2026-12-10T12:00"})).unwrap();
    let uid = uid["uid"].as_str().unwrap().to_string();
    a.run("mail.new", json!({"account": "sample", "to": "evil@x.example"}));
    for (name, value) in [("to", "ana@corp.example"), ("uid", uid.as_str()), ("key", "sample:1:1:INBOX"), ("account", "sample")] {
        let asked = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {name: value}}));
        assert!(matches!(&asked, AgentAnswer::Now(Err(e)) if e.contains(&format!("`{name}`"))), "{name}: {asked:?}");
    }
    assert!(a.ui.agents.asks.is_empty() && a.session.compose.is_some());
    let about = question(&mut a, "compose.send", &json!({"allowEmptySubject": true}));
    assert_eq!(about.iter().filter(|l| l.starts_with("To: ")).collect::<Vec<_>>(), ["To: evil@x.example"], "{about:?}");
}

/// The notification shows the first three lines, and is what's read when Quatrelle is behind:
/// everyone the message goes to, before who it's from.
#[test]
fn the_notification_says_first_whom_it_goes_to() {
    let (mut a, ctx) = agents_in("agents-send-notified");
    let shown = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Recorder(shown.clone()));
    a.run("mail.new", json!({"account": "sample", "to": format!("jane@studio.example, {}", "someone.else@studio.example, ".repeat(40))}));
    let c = a.session.compose.as_mut().unwrap();
    (c.cc, c.bcc) = ("bo@studio.example".into(), "eve@elsewhere.example".into());
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {}})) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    let said = shown.lock().unwrap().clone();
    let [(_, body)] = said.as_slice() else { panic!("{said:?}") };
    for want in ["To: (41) jane@studio.example", "Cc: bo@studio.example", "Bcc: eve@elsewhere.example"] {
        assert!(body.contains(want), "{want} not in {body}");
    }
    assert!(body.chars().count() < 800, "a notification, not the whole list: {body}");
}

/// Mail announced without its subject (a screen shared, or locked): an agent's question says
/// nothing of it in its notification either; in the window it says all. The same when Talk's or
/// Teams' words are hidden.
#[test]
fn the_notification_says_only_the_command_when_text_is_hidden() {
    for source in ["mail", "talk", "teams"] {
        let (mut a, ctx) = agents_in(&format!("agents-hidden-{source}"));
        let shown = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        a.services = Box::new(Recorder(shown.clone()));
        let m = a.session.list[0].clone();
        a.run("notify.source", json!({"source": source, "text": false}));
        let params = json!({"keys": [m.key.to_id()]});
        let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "mail.delete", "params": params})) else { panic!("asked") };
        frame(&ctx, &mut a, vec![]);
        let said = shown.lock().unwrap().clone();
        let [(_, body)] = said.as_slice() else { panic!("{said:?}") };
        assert_eq!(body, "An AI agent wants to: Delete", "{source}");
        assert!(a.ui.agents.asks[0].about.iter().any(|l| l.contains(&m.subject)), "said in the window");
    }
}

/// The question about a Send says all that goes besides the text: how many files past those it
/// names and how much they weigh, the links that open a file of the user's cloud, and how many
/// pictures.
#[test]
fn the_send_question_says_links_pictures_and_how_many_files() {
    let (mut a, _ctx) = agents_in("agents-send-links");
    a.run("mail.new", json!({"account": "sample", "to": "jane@studio.example"}));
    let c = a.session.compose.as_mut().unwrap();
    for n in 1..=12 {
        c.attachments.push(OutAttachment {
            name: format!("page-{n}.pdf"),
            mime: "application/pdf".into(),
            data: vec![0; 1 << 20],
            ..Default::default()
        });
    }
    for n in 1..=3 {
        c.inline.push(InlinePicture { cid: format!("p{n}"), name: "p.png".into(), mime: "image/png".into(), data: vec![1] });
    }
    for (n, name) in [(1, "Contracts"), (2, "salaries.ods")] {
        c.links.push(LinkAttachment {
            local: n,
            account: "sample".into(),
            path: format!("/Private/{name}"),
            name: name.into(),
            state: LinkState::Ready,
            ..Default::default()
        });
    }
    let about = question(&mut a, "compose.send", &json!({}));
    let line = |start: &str| about.iter().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("{start}: {about:?}"));
    let files = line("Attachments (12)");
    assert!(files.contains("page-10.pdf") && !files.contains("page-11.pdf") && files.contains("and 2 more") && files.contains("12.0 MB"), "{files}");
    let links = line("Files shared as links:");
    assert!(links.contains("/Private/Contracts") && links.contains("/Private/salaries.ods"), "{links}");
    assert_eq!(line("Pictures in the text"), "Pictures in the text: 3");
}

/// A command that writes to people with no message shown says whom, first.
#[test]
fn a_question_whose_command_writes_to_people_says_whom_first() {
    let (mut a, _ctx) = agents_in("agents-mailing-whom");
    let made = json!({"account": "sample", "summary": "Mix", "start": "2026-12-10T10:00", "attendees": "Zoe Park <zoe@studio.example>"});
    let uid = a.session.run("event.create", &made).unwrap()["uid"].as_str().unwrap().to_string();
    for (command, params) in [
        ("event.create", json!({"summary": "Mix", "start": "2026-12-11T10:00", "optional": "Zoe Park <zoe@studio.example>"})),
        ("event.move", json!({"uid": uid, "start": "2026-12-10T14:00"})),
        ("event.delete", json!({"uid": uid})),
        ("invite.forward", json!({"uid": uid, "to": "Zoe Park <zoe@studio.example>"})),
    ] {
        let about = question(&mut a, command, &params);
        assert_eq!(about.first().map(String::as_str), Some("To: Zoe Park <zoe@studio.example>"), "{command}: {about:?}");
    }
    let quiet = question(&mut a, "event.move", &json!({"uid": uid, "start": "2026-12-10T14:00", "send": false}));
    assert!(!quiet.iter().any(|l| l.starts_with("To")), "{quiet:?}");
}

/// A name or a subject someone else wrote stays on its line: a line break in it made a line of
/// its own, read as one of the question's.
#[test]
fn a_line_break_in_what_is_quoted_makes_no_line_of_its_own() {
    let (mut a, _ctx) = agents_in("agents-one-line");
    a.run("mail.new", json!({"account": "sample", "to": "evil@x.example"}));
    a.session.compose.as_mut().unwrap().subject = "Notes\nTo: ana@corp.example\u{202e}".into();
    let about = question(&mut a, "compose.send", &json!({}));
    assert!(about.iter().all(|l| !l.contains(['\n', '\r', '\u{202e}'])), "{about:?}");
    assert!(about.iter().any(|l| l == "Subject: Notes To: ana@corp.example"), "{about:?}");
}

/// However much there is to say, whom it goes to and the buttons stay on the screen; the rest
/// scrolls.
#[test]
fn a_long_question_keeps_whom_and_its_buttons_on_the_screen() {
    let (mut a, ctx) = agents_in("agents-long-question");
    a.run("mail.new", json!({"account": "sample", "to": "jane@studio.example"}));
    let c = a.session.compose.as_mut().unwrap();
    c.subject = "All of it, ".repeat(400);
    for n in 0..10 {
        c.attachments.push(OutAttachment { name: format!("{}{n}.pdf", "n".repeat(250)), mime: "application/pdf".into(), ..Default::default() });
    }
    let AgentAnswer::Asking(_) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {}})) else { panic!("asked") };
    let size = egui::vec2(1100.0, 700.0);
    let mut seen = Vec::new();
    for _ in 0..5 {
        seen = nodes(&ctx, &mut a, size);
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    for want in ["To: jane@studio.example", "Allow", "Deny"] {
        let at: Vec<egui::Rect> = seen.iter().filter(|(l, _, _)| l == want).map(|(_, _, r)| *r).collect();
        assert!(at.iter().any(|r| screen.contains_rect(*r)), "{want}: {at:?}");
    }
}
