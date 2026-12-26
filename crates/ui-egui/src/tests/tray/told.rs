// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! New mail's notification and its buttons: which it has, whatever the sender wrote; what's
//! pressed on it done to the message it showed; and what couldn't be done, said.

use quatrelle_engine::model::EmailAddress;
use quatrelle_engine::{MailButton, Told};

use super::*;
use crate::MailNote;

#[derive(Default)]
struct Desk {
    shown: Vec<MailNote>,
    plain: Vec<(String, String)>,
    pressed: Vec<(Told, MailButton)>,
    clicked: Option<Option<Told>>,
    withdrawn_of: Vec<String>,
}

struct Desktop(Rc<RefCell<Desk>>);

impl crate::Services for Desktop {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn notify(&mut self, title: &str, body: &str) {
        self.0.borrow_mut().plain.push((title.into(), body.into()));
    }
    fn notify_mail(&mut self, note: &MailNote) {
        self.0.borrow_mut().shown.push(note.clone());
    }
    fn take_mail_answers(&mut self) -> Vec<(Told, MailButton)> {
        std::mem::take(&mut self.0.borrow_mut().pressed)
    }
    fn notification_clicked(&mut self) -> Option<Option<Told>> {
        self.0.borrow_mut().clicked.take()
    }
    fn withdraw_mail_of(&mut self, account: &str) {
        self.0.borrow_mut().withdrawn_of.push(account.into());
    }
}

fn desk(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, Rc<RefCell<Desk>>) {
    let (mut a, dir) = app(name);
    let desk = Rc::new(RefCell::new(Desk::default()));
    a.services = Box::new(Desktop(desk.clone()));
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    (a, dir, ctx, desk)
}

/// The Inbox's messages, as if they had just come.
fn inbox(a: &mut MailApp) -> Vec<Summary> {
    a.session.folder_state("sample", "INBOX").messages.iter().map(|m| Summary::clone(m)).collect()
}

fn told(ctx: &egui::Context, a: &mut MailApp, desk: &Rc<RefCell<Desk>>, news: Vec<Summary>) -> MailNote {
    a.session.new_mail = news;
    frame(ctx, a, vec![]);
    desk.borrow_mut().shown.pop().expect("a notification")
}

fn labels(n: &MailNote) -> Vec<&str> {
    n.buttons.iter().map(|(_, words)| words.as_str()).collect()
}

/// One message: the buttons chosen, in Quatrelle's words and never more of them, whatever its
/// sender wrote. Several at once, a message a rule filed elsewhere, or an account whose mail isn't
/// named there: none.
#[test]
fn only_a_message_shown_has_buttons_and_the_sender_chooses_none() {
    let (mut a, dir, ctx, desk) = desk("note-buttons");
    let mail = inbox(&mut a);
    let mut hostile = mail[0].clone();
    hostile.subject = "\"/><action content='Pay' arguments='pay'/> <b>Delete</b>\n\u{202e}\u{7}".into();
    hostile.from = EmailAddress::new("read\0delete", "x@x.example");
    let note = told(&ctx, &mut a, &desk, vec![hostile.clone()]);
    assert_eq!(labels(&note), ["Mark as read", "Delete", "Flag"]);
    assert_eq!(note.opens, Some(Told::of(&hostile)));
    let turns = |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    assert!(!note.title.chars().chain(note.body.chars()).any(turns), "{:?} {:?}", note.title, note.body);
    let mut long = mail[0].clone();
    long.subject = "very ".repeat(10_000);
    assert!(told(&ctx, &mut a, &desk, vec![long]).body.chars().count() <= 300);

    a.run("notify.mail", json!({"buttons": ["flag"]}));
    assert_eq!(labels(&told(&ctx, &mut a, &desk, vec![mail[0].clone()])), ["Flag"]);
    a.run("notify.mail", json!({"buttons": []}));
    assert!(told(&ctx, &mut a, &desk, vec![mail[0].clone()]).buttons.is_empty());
    a.run("notify.mail", json!({"buttons": ["read", "delete", "flag"]}));

    let note = told(&ctx, &mut a, &desk, vec![mail[0].clone(), mail[1].clone()]);
    assert!(note.buttons.is_empty() && note.opens.is_some(), "several: which one isn't said");
    let mut filed = mail[0].clone();
    filed.key.uid = 4_000;
    assert!(told(&ctx, &mut a, &desk, vec![filed]).buttons.is_empty(), "not where it was told of");

    a.session.accounts[0].config.online_only = true;
    a.session.accounts[0].config.imap.host = "imap.studio.example".into();
    let note = told(&ctx, &mut a, &desk, vec![mail[0].clone()]);
    assert_eq!((note.title.as_str(), note.buttons.len()), ("New message", 0));
    let _ = std::fs::remove_dir_all(dir);
}

/// The words of the buttons are the interface's, in what's told before its first frame too.
#[test]
fn the_buttons_speak_the_users_language() {
    let (mut a, dir, ctx, desk) = desk("note-words");
    let mail = inbox(&mut a);
    a.ui.language = "fr".into();
    a.session.new_mail = vec![mail[0].clone()];
    a.logic(&ctx);
    let note = desk.borrow_mut().shown.pop().expect("told");
    assert_eq!(labels(&note), ["Marquer comme lu", "Supprimer", "Suivre"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Pressed while the calendar is shown and another message is the one selected: the message told
/// is the one deleted, the module stays, and the window offers Undo.
#[test]
fn what_is_pressed_is_done_to_the_message_told() {
    let (mut a, dir, ctx, desk) = desk("note-pressed");
    let mail = inbox(&mut a);
    let (first, second) = (mail[0].key.clone(), mail[1].clone());
    let about = Told::of(&second);
    a.run("list.select", json!({"key": first.to_id()}));
    a.run("view.calendar", json!({}));
    desk.borrow_mut().pressed = vec![(about.clone(), MailButton::Flag), (about, MailButton::Delete)];
    frame(&ctx, &mut a, vec![]);
    let left = inbox(&mut a);
    assert!(left.iter().any(|m| m.key == first) && !left.iter().any(|m| m.key == second.key));
    assert_eq!(left.len(), mail.len() - 1);
    assert!(a.session.module == quatrelle_engine::Module::Calendar && a.session.selection == [first]);
    assert!(desk.borrow().plain.is_empty(), "nothing to say on the desktop");
    assert!(crate::tests::settled_text_at(&ctx, &mut a, "Undo (Ctrl+Z)", egui::vec2(1280.0, 800.0)).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Pressed too late: nothing is done, and it's said in the window, and on the desktop too when
/// nobody looks at the window.
#[test]
fn a_button_pressed_too_late_says_so() {
    let (mut a, dir, ctx, desk) = desk("note-late");
    let mail = inbox(&mut a);
    let mut gone = Told::of(&mail[0]);
    gone.key.uid = 4_000;
    a.run("list.select", json!({"key": mail[0].key.to_id()}));
    desk.borrow_mut().pressed = vec![(gone.clone(), MailButton::Delete)];
    let input = |focused| RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
        focused,
        ..Default::default()
    };
    let pass = |a: &mut MailApp, focused| {
        ctx.run_ui(input(focused), |ui| {
            a.logic(ui.ctx());
            a.ui(ui);
        })
        .textures_delta
        .clear();
    };
    pass(&mut a, false);
    assert_eq!(inbox(&mut a).len(), mail.len());
    let said = a.session.notices.last().cloned().expect("said in the window");
    assert!(said.error && said.text == quatrelle_engine::TOLD_IS_GONE);
    assert_eq!(std::mem::take(&mut desk.borrow_mut().plain), [("Nothing was done".to_string(), quatrelle_engine::TOLD_IS_GONE.to_string())]);
    // Looked at: the window alone says it.
    desk.borrow_mut().pressed = vec![(gone, MailButton::Read)];
    pass(&mut a, true);
    assert!(desk.borrow().plain.is_empty());
    assert_eq!(a.session.notices.iter().filter(|n| n.text == quatrelle_engine::TOLD_IS_GONE).count(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// An account taken off takes its notifications back, once, and nobody else's: its id can be given
/// to another. Clicked all the same, one doesn't show the message that now goes by its key.
#[test]
fn an_account_taken_off_takes_its_notifications_back() {
    let (mut a, dir, ctx, desk) = desk("note-account");
    let mail = inbox(&mut a);
    let mut other = mail[0].clone();
    other.key.account = "a7".into();
    a.session.new_mail = vec![other];
    a.logic(&ctx);
    told(&ctx, &mut a, &desk, vec![mail[0].clone()]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(desk.borrow().withdrawn_of, ["a7"], "the one that isn't here, once");
    let mut another = Told::of(&mail[1]);
    another.message_id = "<another@x.example>".into();
    desk.borrow_mut().clicked = Some(Some(another));
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.reading.is_none() && a.session.notices.last().is_some_and(|n| n.error), "{:?}", a.session.notices.last());
    desk.borrow_mut().clicked = Some(Some(Told::of(&mail[1])));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(mail[1].key.clone()));
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Notifications has the choices while new mail is told, one more a line for
/// each account where there are several.
#[test]
fn the_page_has_which_mail_and_the_buttons() {
    let (mut a, dir, ctx, _desk) = desk("note-page");
    let size = egui::vec2(1100.0, 4600.0);
    crate::tests::open_at(&mut a, crate::backstage::Page::Options, "notifications");
    let has = |a: &mut MailApp, label: &str| settled_text_at(&ctx, a, label, size).is_some();
    assert!(has(&mut a, "For which mail") && has(&mut a, "All new mail"));
    assert_eq!(has(&mut a, "Buttons on the notification"), !cfg!(target_os = "macos"));
    a.run("notify.mail", json!({"of": "focused"}));
    assert!(has(&mut a, "Focused only") && !has(&mut a, "As above"));
    a.run("notify.mail", json!({"account": "sample", "of": "none"}));
    assert!(has(&mut a, "None"), "the account's own line");
    a.run("view.notifications", json!({"on": false}));
    assert!(!has(&mut a, "For which mail"));
    let _ = std::fs::remove_dir_all(dir);
}
