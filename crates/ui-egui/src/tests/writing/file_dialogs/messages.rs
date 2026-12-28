// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Save as, for messages: an email or an Outlook message file (`.msg`), each asked for by its own
//! entry, and what's said of those the network layer makes, once they're there or not.

use quatrelle_engine::model::Job;

use super::*;

#[derive(Default)]
struct Line {
    jobs: Vec<Job>,
    events: Vec<MailEvent>,
}

/// A network layer that keeps what it's asked, and says what the test has it say.
struct Net(Rc<RefCell<Line>>);

impl crate::Backend for Net {
    fn submit(&mut self, job: Job) {
        self.0.borrow_mut().jobs.push(job);
    }
    fn poll(&mut self) -> Vec<MailEvent> {
        std::mem::take(&mut self.0.borrow_mut().events)
    }
}

struct Asked {
    a: MailApp,
    dir: PathBuf,
    ctx: egui::Context,
    desk: Rc<RefCell<Desk>>,
    net: Rc<RefCell<Line>>,
}

fn asked(name: &str) -> Asked {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let (desk, net) = (Rc::new(RefCell::new(Desk::default())), Rc::new(RefCell::new(Line::default())));
    (a.services, a.backend) = (Box::new(Dialogs(desk.clone())), Box::new(Net(net.clone())));
    let key = a.session.list[0].key.clone();
    a.session.open_message(&key);
    frame(&ctx, &mut a, vec![]);
    Asked { a, dir, ctx, desk, net }
}

impl Asked {
    /// `act`, its dialog answered `path`; the files the network layer is asked for, and its number.
    fn save(&mut self, act: Action, path: PathBuf) -> Option<(u64, Vec<quatrelle_engine::model::MsgFile>)> {
        self.a.act(act);
        self.desk.borrow_mut().answer = Some(vec![path]);
        self.a.session.notices.clear();
        frame(&self.ctx, &mut self.a, vec![]);
        frame(&self.ctx, &mut self.a, vec![]);
        let jobs = std::mem::take(&mut self.net.borrow_mut().jobs);
        jobs.into_iter().find_map(|j| if let Job::SaveMsg { ask, files, .. } = j { Some((ask, files)) } else { None })
    }

    fn told(&mut self, ask: u64, saved: Vec<String>, failed: Vec<String>) -> Vec<(String, bool)> {
        self.net.borrow_mut().events.push(MailEvent::MsgSaved { ask, saved, failed });
        frame(&self.ctx, &mut self.a, vec![]);
        self.said()
    }

    fn said(&self) -> Vec<(String, bool)> {
        self.a.session.notices.iter().map(|n| (n.text.clone(), n.error)).collect()
    }
}

/// The message read: an `.eml` is there at once, as before; a `.msg`, whose window is asked for
/// that type alone, is said saved once it is, never before, and why it isn't.
#[test]
fn a_msg_is_said_saved_once_it_is() {
    let mut x = asked("save-as-type");
    let eml = x.dir.join("m.eml");
    assert!(x.save(Action::SaveMessage, eml.clone()).is_none());
    assert!(matches!(x.desk.borrow().asked.last(), Some(FileAsk::Save(n)) if n.ends_with(".eml")));
    assert_eq!((std::fs::read(&eml).ok(), x.said()), (x.a.session.message_source().ok(), vec![(format!("Saved {}", eml.display()), false)]));

    let msg = x.dir.join("m.msg");
    let (ask, files) = x.save(Action::SaveMessageAsMsg, msg.clone()).unwrap();
    assert!(matches!(x.desk.borrow().asked.last(), Some(FileAsk::Save(n)) if n.ends_with(".msg")));
    assert_eq!((files.len(), x.said().len(), msg.exists()), (1, 0, false), "nothing said yet");
    let there = msg.to_string_lossy().into_owned();
    assert_eq!(x.told(ask, vec![there.clone()], Vec::new()), [(format!("Saved {there}"), false)]);
    // One selected in the list, whatever name the user gives it.
    let (ask, files) = x.save(Action::SaveSelectedAsMsg, x.dir.join("plans")).unwrap();
    assert!(matches!(x.desk.borrow().asked.last(), Some(FileAsk::Save(n)) if n.ends_with(".msg")));
    assert!(files[0].path.ends_with("plans"));
    assert_eq!(x.told(ask, Vec::new(), vec![format!("{there}: no room")]), [(format!("{there}: no room"), true)]);
    let _ = std::fs::remove_dir_all(x.dir);
}

/// Several, as `.msg` files in a folder: those there and those that aren't are both said. Closing
/// waits for them (the app, a moment at most), then the next start says what wasn't finished.
#[test]
fn several_are_said_and_closing_waits() {
    let mut x = asked("save-as-several");
    x.a.session.selection = x.a.session.list[..3].iter().map(|m| m.key.clone()).collect();
    let (ask, files) = x.save(Action::SaveSelectedAsMsg, x.dir.clone()).unwrap();
    assert_eq!((x.desk.borrow().asked.last(), files.len()), (Some(&FileAsk::Folder), 3));
    let said = x.told(ask, vec!["a".into(), "b".into()], vec!["the message isn't downloaded".into()]);
    assert_eq!(said, [(format!("Saved 2 messages in {}", x.dir.display()), false), ("the message isn't downloaded".into(), true)]);

    let (ask, _) = x.save(Action::SaveSelectedAsMsg, x.dir.clone()).unwrap();
    assert!(x.a.printing_closing());
    assert_eq!(x.a.unsaved_pdfs(), [x.dir.to_string_lossy()]);
    x.net.borrow_mut().events.push(MailEvent::MsgSaved { ask, saved: vec!["a".into()], failed: Vec::new() });
    assert!(!x.a.printing_closing());
    assert!(x.a.unsaved_pdfs().is_empty());
    x.a.session.notices.clear();
    x.a.tell_unsaved_pdfs(vec!["/home/a/mail".into()]);
    assert_eq!(x.said(), [("/home/a/mail: Quatrelle closed before everything was saved there".to_string(), true)]);
    let _ = std::fs::remove_dir_all(x.dir);
}

/// An AI agent that asked for a `.msg` is answered once it's there, with where, or with why not.
#[test]
fn an_agent_is_answered_once_the_file_is_there() {
    let mut x = asked("save-as-agent");
    (x.a.session.prefs.agents, x.a.session.prefs.agents_run) = (true, true);
    for (saved, failed) in [(vec!["/tmp/plans.msg".to_string()], Vec::new()), (Vec::new(), vec!["no room".to_string()])] {
        let ticket = match x.a.agent_request("engine.execute", &json!({"command": "message.saveAs", "params": {"path": "/tmp/plans.msg"}})) {
            crate::AgentAnswer::Asking(ticket) => ticket,
            now => panic!("not at once: {now:?}"),
        };
        x.a.agent_decide(ticket, true, false);
        frame(&x.ctx, &mut x.a, vec![]);
        frame(&x.ctx, &mut x.a, vec![]);
        assert!(x.a.agent_decisions().is_empty(), "answered before it was saved");
        let ask = x.a.session.msgs.pending[0].ask;
        x.told(ask, saved.clone(), failed.clone());
        frame(&x.ctx, &mut x.a, vec![]);
        let answers = x.a.agent_decisions();
        let expected = if failed.is_empty() { Ok(json!({"saved": saved, "missing": 0, "failed": []})) } else { Err("no room".to_string()) };
        assert_eq!(answers, [(ticket, expected)]);
    }
    let _ = std::fs::remove_dir_all(x.dir);
}
