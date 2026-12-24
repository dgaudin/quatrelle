// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an agent's Send and Quick Steps (upstream 9d94ce4fc, GHSA-j6hp-9m89-5m2c). An
//! agent never says a message was checked; the question says everything that goes, and Allow
//! sends that message only, compared by what Send would build (files by their bytes); a Quick
//! Step is done only as it was asked about.

use super::*;
use quatrelle_engine::mime::OutAttachment;

/// Agents let in, asking to run commands.
pub(super) fn agents_in(name: &str) -> (MailApp, egui::Context) {
    let (mut a, _) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    a.run("options.agents", json!({"on": true}));
    a.run("options.agentsRun", json!({"on": true}));
    (a, ctx)
}

/// An agent's Send saying the message was checked is refused, asked or always allowed: the
/// checks for lookalike addresses, many recipients and a missing attachment are the user's.
#[test]
fn an_agent_never_says_the_message_was_checked() {
    let (mut a, _ctx) = agents_in("agents-checked");
    a.run("mail.new", json!({"account": "sample", "to": "jane@studio.example"}));
    let send = json!({"command": "compose.send", "params": {"checked": true}});
    assert!(matches!(a.agent_request("engine.execute", &send), AgentAnswer::Now(Err(_))), "asked about");
    a.run("options.agentsAlwaysAll", json!({"on": true}));
    assert!(matches!(a.agent_request("engine.execute", &send), AgentAnswer::Now(Err(_))), "always allowed");
    assert!(a.session.compose.is_some(), "nothing sent");
}

/// An agent that takes someone else's message up never answers for the user: `confirmed` is refused,
/// and without it the window asks them, nothing opened meanwhile, nor another question put away.
#[test]
fn an_agent_taking_up_a_message_leaves_the_question_to_the_user() {
    let (mut a, _ctx) = agents_in("agents-again");
    a.run("options.agentsAlwaysAll", json!({"on": true}));
    let key = a.session.list.iter().find(|m| !a.session.sent_by_me(&m.key) && !m.has_attachments).map(|m| m.key.to_id()).unwrap();
    let ask = |params: serde_json::Value| json!({"command": "mail.editAsNew", "params": params});
    assert!(matches!(a.agent_request("engine.execute", &ask(json!({"key": key, "confirmed": true}))), AgentAnswer::Now(Err(_))));
    assert!(a.ui.dialog.is_none() && a.session.compose.is_none());
    a.ui.dialog = Some(crate::Dialog::EmptySubject);
    assert!(matches!(a.agent_request("engine.execute", &ask(json!({"key": key}))), AgentAnswer::Now(Ok(_))));
    assert!(matches!(a.ui.dialog, Some(crate::Dialog::EmptySubject)), "the question on screen stays");
    a.ui.dialog = None;
    let AgentAnswer::Now(Ok(answer)) = a.agent_request("engine.execute", &ask(json!({"key": key}))) else { panic!("run") };
    assert!(answer.to_string().contains("notYours"), "{answer}");
    assert!(matches!(a.ui.dialog, Some(crate::Dialog::Again(_))) && a.session.compose.is_none(), "the user is asked");
}

/// The question about a Send says what goes: from whom, to, cc and bcc each, where replies
/// go, when, the subject, the files by name and whether it's signed and encrypted.
#[test]
fn the_send_question_says_everything_that_goes() {
    let (mut a, _ctx) = agents_in("agents-send-words");
    a.run("mail.new", json!({"account": "sample", "to": "jane@studio.example"}));
    let from = {
        let c = a.session.compose.as_mut().unwrap();
        (c.cc, c.bcc, c.reply_to) = ("bo@studio.example".into(), "eve@elsewhere.example".into(), "desk@studio.example".into());
        c.subject = "Figures".into();
        c.send_after = Some(NOW + 3600);
        (c.sign, c.encrypt) = (true, true);
        c.attachments.push(OutAttachment {
            name: "plan.pdf".into(),
            mime: "application/pdf".into(),
            data: b"%PDF-1.4".to_vec(),
            ..Default::default()
        });
        c.from.clone()
    };
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {}})) else { panic!("asked") };
    let about = a.ui.agents.asks.iter().find(|x| x.ticket == t).expect("asked").about.clone();
    let has = |want: &str| about.iter().any(|l| l.contains(want));
    assert!(has(&from) || has("sample"), "from: {about:?}");
    for want in ["jane@studio.example", "Cc: bo@studio.example", "Bcc: eve@elsewhere.example", "desk@studio.example", "plan.pdf", "Figures"] {
        assert!(has(want), "{want} not in {about:?}");
    }
    assert!(about.iter().any(|l| l.contains("Bcc") && l.contains("eve@")), "bcc said apart: {about:?}");
    assert!(has("ncrypted") && has("igned"), "encrypted and signed: {about:?}");
    let when = crate::i18n::date(&quatrelle_engine::model::dates::full_time(NOW + 3600, &a.session.clock));
    // Said as still to come: "Sent at…" read, in most languages, as a message already gone.
    assert!(about.contains(&format!("Will be sent on {when}")), "when, {when}: {about:?}");
}

/// Allow sends the message asked about only: a file changed in its bytes (same name, same
/// size), a picture in the text, or how it's signed, between the ask and Allow, asks again.
#[test]
fn allow_sends_only_the_message_asked_about() {
    let (mut a, ctx) = agents_in("agents-send-bound");
    a.run("mail.new", json!({"account": "sample", "to": "jane@studio.example"}));
    a.session.compose.as_mut().unwrap().attachments.push(OutAttachment {
        name: "pay.csv".into(),
        mime: "text/csv".into(),
        data: b"to,amount\nbo,10\n".to_vec(),
        ..Default::default()
    });
    let changes: [fn(&mut quatrelle_engine::Compose); 3] = [
        |c| c.attachments[0].data = b"to,amount\nev,10\n".to_vec(),
        |c| {
            c.inline.push(quatrelle_engine::mime::InlinePicture {
                cid: "p1".into(),
                name: "p.png".into(),
                mime: "image/png".into(),
                data: vec![1, 2, 3],
            })
        },
        |c| c.inline[0].data = vec![3, 2, 1],
    ];
    for change in changes {
        let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {}})) else { panic!("asked") };
        frame(&ctx, &mut a, vec![]);
        change(a.session.compose.as_mut().unwrap());
        a.agent_decide(t, true, false);
        assert!(a.agent_decisions().is_empty(), "nothing sent");
        assert!(a.session.compose.as_ref().is_some_and(|c| !c.sending), "still being written");
        assert!(a.ui.agents.asks.iter().any(|x| x.ticket == t && x.changed), "asked again, said changed");
        assert!(a.agent_withdraw(t));
    }
}

/// The work handed to the lanes, with its lane, kept for the test to run when it says.
type HeldWork = std::sync::Arc<std::sync::Mutex<Vec<(crate::Lane, crate::Work)>>>;

/// Services with lanes that keep the work handed to them.
struct Held(HeldWork);

impl crate::Services for Held {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn background(&mut self, lane: crate::Lane, work: crate::Work) -> Result<(), crate::Work> {
        self.0.lock().unwrap().push((lane, work));
        Ok(())
    }
    fn has_background(&self) -> bool {
        true
    }
}

/// The work held, each run on a thread of its own, as a lane's would be: how many.
fn run_held(held: &HeldWork) -> usize {
    let work = std::mem::take(&mut *held.lock().unwrap());
    let n = work.len();
    for (_, w) in work {
        std::thread::spawn(w.run).join().unwrap();
    }
    n
}

/// Agents let in, a message being written with a file, and the lanes holding their work.
fn held_send(name: &str) -> (MailApp, egui::Context, HeldWork) {
    let (mut a, ctx) = agents_in(name);
    let held = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    a.services = Box::new(Held(held.clone()));
    a.run("mail.new", json!({"account": "sample", "to": "jane@studio.example"}));
    let c = a.session.compose.as_mut().unwrap();
    c.subject = "Pay".into();
    c.attachments.push(OutAttachment { name: "pay.csv".into(), mime: "text/csv".into(), data: b"to,amount\nbo,10\n".to_vec(), ..Default::default() });
    run_held(&held);
    (a, ctx, held)
}

/// The digest Allow is bound to is made on a lane, never in the window (its files' bytes took
/// the window's thread, at the question and again at Allow): what the question says is there at
/// once, Allow before the digest came sends nothing, and the message goes once it has come.
#[test]
fn allow_waits_for_the_digest_made_on_a_lane() {
    let (mut a, ctx, held) = held_send("agents-send-lane");
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {}})) else { panic!("asked") };
    assert!(held.lock().unwrap().iter().any(|(l, _)| *l == crate::Lane::Writing), "the digest handed to a lane");
    let about = a.ui.agents.asks.iter().find(|x| x.ticket == t).expect("asked").about.clone();
    assert!(about.iter().any(|l| l.contains("pay.csv")), "said at once: {about:?}");
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    a.agent_decide(t, true, false);
    frame(&ctx, &mut a, vec![]);
    assert!(a.agent_decisions().is_empty(), "nothing sent before the digest came");
    assert!(a.session.compose.as_ref().is_some_and(|c| !c.sending), "still being written");
    assert!(a.ui.agents.asks.iter().any(|x| x.ticket == t && !x.changed), "still asked, not said changed");
    let mut sent = Vec::new();
    for _ in 0..4 {
        run_held(&held);
        frame(&ctx, &mut a, vec![]);
        sent.extend(a.agent_decisions());
        if !sent.is_empty() {
            break;
        }
    }
    assert!(matches!(sent.as_slice(), [(x, Ok(_))] if *x == t), "sent once the digest came: {sent:?}");
}

/// A message changed after Allow, while its digest is being made on the lane, isn't sent: it is
/// asked about again, said changed, and goes once allowed as it is now.
#[test]
fn a_message_changed_while_allow_is_checked_is_asked_again() {
    let (mut a, ctx, held) = held_send("agents-send-race");
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "compose.send", "params": {}})) else { panic!("asked") };
    run_held(&held);
    frame(&ctx, &mut a, vec![]);
    a.agent_decide(t, true, false);
    // Same name, same size, another byte: after Allow, before its digest is made.
    a.session.compose.as_mut().unwrap().attachments[0].data = b"to,amount\nev,10\n".to_vec();
    for _ in 0..3 {
        run_held(&held);
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.agent_decisions().is_empty(), "nothing sent");
    assert!(a.session.compose.as_ref().is_some_and(|c| !c.sending), "still being written");
    assert!(a.ui.agents.asks.iter().any(|x| x.ticket == t && x.changed), "asked again, said changed");
    a.agent_decide(t, true, false);
    let mut sent = Vec::new();
    for _ in 0..4 {
        run_held(&held);
        frame(&ctx, &mut a, vec![]);
        sent.extend(a.agent_decisions());
        if !sent.is_empty() {
            break;
        }
    }
    assert!(matches!(sent.as_slice(), [(x, Ok(_))] if *x == t), "sent as it is now, once allowed: {sent:?}");
}

/// A Quick Step is done only as it was asked about: one changed meanwhile, or another put in
/// its place, is asked about again.
#[test]
fn a_quick_step_is_done_only_as_asked() {
    let (mut a, ctx) = agents_in("agents-quick-step");
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let first = a.session.list.first().map(|m| m.key.clone()).expect("a message in the sample's Inbox");
    a.session.selection = vec![first];
    a.session.run("quickStep.create", &json!({"name": "Tidy", "actions": [{"do": "pin"}]})).unwrap();
    for params in [json!({"name": "Tidy"}), json!({"index": 0})] {
        let ask = json!({"command": "quickStep.run", "params": params});
        let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &ask) else { panic!("asked") };
        frame(&ctx, &mut a, vec![]);
        a.session.run("quickStep.edit", &json!({"name": "Tidy", "actions": [{"do": "delete"}]})).unwrap();
        a.agent_decide(t, true, false);
        assert!(a.agent_decisions().is_empty(), "nothing done: {params}");
        assert!(a.ui.agents.asks.iter().any(|x| x.ticket == t && x.changed), "asked again: {params}");
        assert!(a.agent_withdraw(t));
        a.session.run("quickStep.edit", &json!({"name": "Tidy", "actions": [{"do": "pin"}]})).unwrap();
    }
    // Another in its place: the first deleted, a new one now first.
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "quickStep.1", "params": {}})) else { panic!("asked") };
    frame(&ctx, &mut a, vec![]);
    a.session.run("quickStep.delete", &json!({"name": "Tidy"})).unwrap();
    a.session.run("quickStep.create", &json!({"name": "Bin", "actions": [{"do": "delete"}]})).unwrap();
    a.agent_decide(t, true, false);
    assert!(a.agent_decisions().is_empty(), "nothing done");
    let about = &a.ui.agents.asks.iter().find(|x| x.ticket == t && x.changed).expect("asked again").about;
    assert!(about.iter().any(|l| l.contains("Bin")), "the step named: {about:?}");
}
