// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Webex's module: the rail's button (only once its messaging is on), what it opens, its list
//! and its open space, and that nothing of it is offered while it isn't all written. The tests set the
//! settings its switch would.

use quatrelle_engine::model::pim::teams::{ChatMessage, Sender};
use quatrelle_engine::model::pim::webex::{self, MayWrite, WebexMe, app_link};

use super::super::*;
use super::talk::texts;
use super::{para, said, words};
use crate::Action;

mod chat;
mod list;
mod new;
mod options;
mod writing;

/// Who is signed in.
pub(super) fn me() -> WebexMe {
    WebexMe { id: "UEVPUExFL2FuYQ".into(), name: "Ana Exemple".into(), address: "ana@studio.example".into(), org: "T1JHL3N0dWRpbw".into() }
}

/// The app in Webex, its messaging on and allowed, its jobs kept.
pub(super) fn webex_app(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir) = app(name);
    let (jobs, events) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(Vec::new())));
    a.backend = Box::new(Teams { jobs: jobs.clone(), events });
    a.session.prefs.webex_client_id = "C1".into();
    a.session.prefs.webex_chat.on = true;
    a.session.apply(MailEvent::WebexSignedIn { user: Some(me().address), me: Some(me()), error: None });
    a.session.webex_chats.status = Status::UpToDate;
    a.session.module = quatrelle_engine::Module::Webex;
    (a, dir, jobs)
}

/// A group's row.
pub(super) fn space(id: &str, name: &str, unread: u32) -> ChatRow {
    ChatRow { name: name.into(), members: 0, ..row(id, unread) }
}

/// A message of the open space from someone, by their id.
pub(super) fn from(id: &str, who: &str, name: &str, secs: i64, text: &str) -> ChatMessage {
    let sender = Sender::User { id: who.into(), name: name.into(), identity_type: None, tenant_id: None };
    ChatMessage { chat: "Uk9PTTE".into(), ..said(id, sender, NOW - 3000 + secs, para(vec![words(text)])) }
}

fn shown(all: &[(String, egui::Rect)], text: &str) -> bool {
    all.iter().any(|(t, _)| t == text)
}

/// The rail's button: only once the messaging is on; its unread messages over it; and, not allowed yet,
/// it leads to the Options rather than to an empty list.
#[test]
fn the_webex_button_shows_only_once_its_messaging_is_on() {
    let (mut a, dir) = app("webex-rail");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let in_rail = |a: &mut MailApp, label: &str| {
        for _ in 0..3 {
            frame(&ctx, a, vec![]);
        }
        labelled(&ctx, a).iter().any(|(l, x)| l == label && *x < 48.0)
    };
    // The meetings' sign-in alone changes nothing.
    a.session.apply(MailEvent::WebexSignedIn { user: Some(me().address), me: None, error: None });
    assert!(in_rail(&mut a, "Mail") && !in_rail(&mut a, "Webex"));
    a.session.prefs.webex_chat.on = true;
    assert!(in_rail(&mut a, "Webex"));
    // Not allowed: the module can't be shown, and a click on its button opens the Options.
    assert!(a.session.run("view.module", &json!({"name": "webex"})).is_err());
    let at = texts(&ctx, &mut a).into_iter().find(|(t, r)| t == "Webex" && r.left() < 48.0).expect("its name under its icon").1.center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, 800.0));
    assert!(a.ui.backstage.is_some() && a.session.module == quatrelle_engine::Module::Mail);
    a.ui.backstage = None;
    a.session.apply(MailEvent::WebexSignedIn { user: Some(me().address), me: Some(me()), error: None });
    a.session.webex_chats.rows = vec![space("Uk9PTTE", "Roof", 3)];
    assert!(in_rail(&mut a, "Webex, unread: 3"));
    a.act(Action::Run("view.module", json!({"name": "webex"})));
    assert_eq!(a.session.module, quatrelle_engine::Module::Webex);
    let _ = std::fs::remove_dir_all(dir);
}

/// Its list and its open space are the ones the other conversations are drawn with: a row opens its
/// space, one's own message is on the right, and a space closed to writing has no box.
#[test]
fn its_spaces_are_drawn_as_conversations() {
    let (mut a, dir, jobs) = webex_app("webex-drawn");
    let ctx = egui::Context::default();
    let seen = texts(&ctx, &mut a);
    assert!(shown(&seen, "No conversations yet") && shown(&seen, "Choose a conversation"), "{seen:?}");
    a.session.webex_chats.rows = vec![space("Uk9PTTE", "Roof", 0), space("Uk9PTTI", "Garden", 2)];
    let seen = texts(&ctx, &mut a);
    let at = seen.iter().find(|(t, _)| t == "Roof").unwrap_or_else(|| panic!("{seen:?}")).1.center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, 800.0));
    assert_eq!(a.session.webex_chats.open.as_deref(), Some("Uk9PTTE"));
    let asked = webex::Job::Open { chat: Some("Uk9PTTE".into()), focused: true };
    assert!(jobs.borrow().iter().any(|j| *j == Job::WebexChat { job: asked.clone() }), "{:?}", jobs.borrow());
    a.session.webex_chats.window =
        [from("TTE", "UEVPUExFL2thcmlt", "Karim Exemple", 1, "Here is the plan"), from("TTI", &me().id, "Ana Exemple", 2, "Thirty-five percent")]
            .into();
    let seen = texts(&ctx, &mut a);
    let of = |text: &str| seen.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text}: {seen:?}")).1;
    assert!(of("Thirty-five percent").left() > of("Here is the plan").right(), "mine on the right");
    assert!(shown(&seen, "Karim Exemple") && shown(&seen, "Write a message"));
    a.session.webex_chats.may_write = MayWrite::Moderators;
    assert!(!shown(&texts(&ctx, &mut a), "Write a message"), "no box where only moderators write");
    let _ = std::fs::remove_dir_all(dir);
}

/// Until it is all written, nothing in the window switches it on: not the Options, not a command.
#[test]
fn nothing_offers_it_until_it_is_written() {
    let (mut a, dir) = app("webex-not-offered");
    assert_eq!(a.session.run("webex.chat", &json!({"on": true})).is_err(), !webex::WRITTEN);
    a.session.prefs.webex_chat.on = false;
    a.act(Action::WebexOptions);
    let ctx = egui::Context::default();
    // Tall enough for the whole card, the last of its section.
    let size = egui::vec2(1280.0, 2400.0);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let seen = texts_of(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(shown(&seen, "Client secret"), "the Webex card is shown: {seen:?}");
    assert_eq!(shown(&seen, "Use Webex messaging"), webex::WRITTEN);
    let _ = std::fs::remove_dir_all(dir);
}

/// Keeps the addresses the window opens.
struct Opening(Rc<RefCell<Vec<String>>>);

impl crate::Services for Opening {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn open_url(&mut self, url: &str) -> Result<(), String> {
        self.0.borrow_mut().push(url.into());
        Ok(())
    }
}

/// Hostile: only a link made here from an address reaches the Webex application.
#[test]
fn only_its_own_links_open_the_webex_application() {
    let (mut a, dir) = app("webex-app-links");
    let opened = Rc::new(RefCell::new(Vec::new()));
    a.services = Box::new(Opening(opened.clone()));
    let links = [
        "webexteams://im?email=a@b&sip=c",
        "webexteams://im?space=Uk9PTQ",
        "https://studio.example",
        "file:///etc/passwd",
        "webexteams://im?email=ana@studio.example\n--x",
    ];
    for link in links {
        a.act(Action::OpenWebexApp(link.into()));
    }
    assert_eq!(*opened.borrow(), [""; 0]);
    let own = app_link(webex::AppLink::Call, "karim@fabrikam.example").unwrap();
    a.act(Action::OpenWebexApp(own.clone()));
    assert_eq!(*opened.borrow(), [own]);
    let _ = std::fs::remove_dir_all(dir);
}
