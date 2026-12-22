// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a Teams conversation's and a message's menus, the band of pinned messages, the Home
//! tab and Options › Teams. The right-click on a row opens the menu of that row without opening it
//! or reading anything; a private reply to someone no chat of two is listed with opens the new
//! conversation's pane with the quote and sends nothing; the ribbon has Hide and Open in Teams,
//! and Leave only while its permission is given; the Hidden view lists the hidden chats and their
//! menu shows them again; the band goes to the message; Options says why Leave is missing and
//! asks for the permission. With `QUATRELLE_FRAME_PNG` set to a folder, the menus are painted
//! there, light and dark.

use quatrelle_engine::model::pim::teams::{self, PinnedMessage};

use super::super::{TEAMS_LINK, chat_app, group_row, para, said, user, words};
use super::*;

const ANA_ID: &str = "00000000-0000-0000-0000-00000000000b";
const OTHER: &str = "19:other@thread.v2";

/// A Teams job of any kind that sends or makes something.
fn teams_changes(jobs: &Shared<Job>) -> usize {
    jobs.borrow().iter().filter(|j| matches!(j, Job::Teams { job: teams::Job::Op { .. } | teams::Job::Create { .. } })).count()
}

fn teams_jobs(jobs: &Shared<Job>) -> usize {
    jobs.borrow().iter().filter(|j| matches!(j, Job::Teams { .. })).count()
}

/// The group chat open with a message of Ana's, a second chat with 2 unread, and the window on
/// Conversations.
pub(super) fn teams_room(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>, egui::Context) {
    let hello = said("m1", user(ANA_ID, "Ana Exemple"), 1_000, para(vec![words("Hello there")]));
    let (mut a, dir, jobs) = chat_app(name, group_row(), TEAMS_LINK, vec![hello]);
    let other = teams::ChatRow { name: "Budget talk".into(), ..row(OTHER, 2) };
    a.session.teams_apply(teams::Event::Chats { rows: vec![group_row(), other] });
    (a, dir, jobs, egui::Context::default())
}

/// A secondary click on a row opens its menu where it is: the chat isn't opened, nothing is read
/// and no request goes out.
#[test]
fn a_teams_right_click_marks_nothing_read() {
    let (mut a, dir, jobs, ctx) = teams_room("teams-menu-right-click");
    assert!(here(&ctx, &mut a, "Budget talk"));
    let before = teams_jobs(&jobs);
    right_click(&ctx, &mut a, "Budget talk", "Hide");
    for wanted in ["Mark as read", "Rename…", "Hide", "Leave the conversation…"] {
        assert!(here(&ctx, &mut a, wanted), "{wanted:?} in the menu");
    }
    assert_eq!(a.session.teams.open.as_deref(), Some(CHAT), "the chat isn't opened");
    assert_eq!(a.session.teams.row(OTHER).map(|r| r.unread), Some(2), "nothing was read");
    assert_eq!(teams_jobs(&jobs), before, "no request went out");
    let _ = std::fs::remove_dir_all(dir);
}

/// A private reply to Ana, with whom no chat of two is listed: the new conversation's pane opens
/// with her picked and the quote in its box; nothing is sent or made.
#[test]
fn a_teams_private_reply_opens_the_new_chat_panel_and_sends_nothing() {
    let (mut a, dir, jobs, ctx) = teams_room("teams-menu-private");
    right_click(&ctx, &mut a, "Hello there", "Reply privately");
    let before = teams_changes(&jobs);
    let at = settled_text_at(&ctx, &mut a, "Reply privately", size()).expect("the entry");
    click(&ctx, &mut a, at);
    let pane = a.ui.conversations.new_chat.as_ref().expect("the new conversation's pane");
    assert_eq!(pane.picked.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect::<Vec<_>>(), [(ANA_ID, "Ana Exemple")]);
    let boxed = a.ui.conversations.drafts.get(crate::conversations::NEW).map(|d| d.text.clone()).unwrap_or_default();
    assert!(boxed.contains("Hello there"), "the quote is in the box: {boxed:?}");
    assert_eq!(teams_changes(&jobs), before, "nothing was sent or made");
    let _ = std::fs::remove_dir_all(dir);
}

/// The message's menu: another's message has the private reply, the pin, the unread mark and the
/// forward and the reminder kept here; the user's own has Edit and Delete and no private reply.
#[test]
fn a_teams_message_menu_offers_what_is_possible() {
    let (mut a, dir, _, ctx) = teams_room("teams-menu-message");
    right_click(&ctx, &mut a, "Hello there", "Reply privately");
    for wanted in ["React", "Copy the text", "Forward…", "Pin", "Remind me", "Mark unread from here"] {
        assert!(here(&ctx, &mut a, wanted), "{wanted:?} in the menu of another's message");
    }
    for absent in ["Edit", "Delete…", "Reply"] {
        assert!(!here(&ctx, &mut a, absent), "{absent:?} isn't for another's message in Teams");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Copying a message's text puts it on the clipboard and opens nothing.
#[test]
fn copying_a_teams_text_opens_nothing() {
    let (mut a, dir, _, ctx) = teams_room("teams-menu-copy");
    right_click(&ctx, &mut a, "Hello there", "Copy the text");
    let at = settled_text_at(&ctx, &mut a, "Copy the text", size()).expect("the entry");
    let copied = click(&ctx, &mut a, at);
    assert_eq!(copied, ["Hello there"]);
    assert!(a.session.open_urls.is_empty(), "nothing opened: {:?}", a.session.open_urls);
    let _ = std::fs::remove_dir_all(dir);
}

/// The Teams Home tab has Hide and Open in Teams for the open chat, and no Leave while its
/// permission is missing; Hide hides it.
#[test]
fn the_teams_ribbon_has_hide_and_open_in_teams() {
    let (mut a, dir, _, ctx) = teams_room("teams-menu-ribbon");
    a.ui.tab = crate::RibbonTab::Home;
    let drawn = |a: &mut MailApp| -> Vec<String> {
        let all = super::super::settled_at(&ctx, a, (SIZE.0, SIZE.1));
        let ribbon = a.ui.ribbon_rect.unwrap_or(egui::Rect::NOTHING);
        all.into_iter().filter(|(_, r)| ribbon.contains_rect(*r)).map(|(t, _)| t).collect()
    };
    let on = drawn(&mut a);
    for wanted in ["Hide", "Open in Teams", "Leave the conversation…", "Rename…"] {
        assert!(on.iter().any(|t| t == wanted), "{wanted:?} on the ribbon: {on:?}");
    }
    a.session.teams.leave_missing = true;
    let on = drawn(&mut a);
    assert!(!on.iter().any(|t| t == "Leave the conversation…"), "no Leave while its permission is missing: {on:?}");
    let at = settled_text_at(&ctx, &mut a, "Hide", size()).expect("the button");
    click(&ctx, &mut a, at);
    assert!(a.session.teams.row(CHAT).is_some_and(|r| r.hidden), "the open chat is hidden");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Hidden view lists the hidden chats, which the others' view leaves out; their menu shows
/// them again.
#[test]
fn the_hidden_view_shows_the_hidden_and_the_menu_shows_them_again() {
    let (mut a, dir, _, ctx) = teams_room("teams-menu-hidden");
    a.session.run("teams.hide", &json!({"chat": OTHER, "on": true})).unwrap();
    assert!(!here(&ctx, &mut a, "Budget talk"), "left out of the list");
    a.session.run("teams.filter", &json!({"filter": "hidden"})).unwrap();
    assert!(here(&ctx, &mut a, "Budget talk"), "listed under Hidden");
    assert!(here(&ctx, &mut a, "Hidden"), "the list says which view it is");
    right_click(&ctx, &mut a, "Budget talk", "Show again");
    let at = settled_text_at(&ctx, &mut a, "Show again", size()).expect("the entry");
    click(&ctx, &mut a, at);
    assert!(a.session.teams.row(OTHER).is_some_and(|r| !r.hidden), "shown again");
    let _ = std::fs::remove_dir_all(dir);
}

/// The ribbon's Filter offers Hidden too.
#[test]
fn the_ribbon_filter_has_hidden() {
    let (mut a, dir, _, ctx) = teams_room("teams-menu-filter");
    a.ui.tab = crate::RibbonTab::Home;
    let at = settled_text_at(&ctx, &mut a, "Filter", size()).expect("the button");
    click(&ctx, &mut a, at);
    let at = settled_text_at(&ctx, &mut a, "Hidden", size()).expect("the entry");
    click(&ctx, &mut a, at);
    assert_eq!(a.session.teams.filter.code(), "hidden");
    let _ = std::fs::remove_dir_all(dir);
}

/// The band of pinned messages is drawn for Teams too; a click goes to the message.
#[test]
fn the_teams_pinned_band_renders() {
    let (mut a, dir, jobs, ctx) = teams_room("teams-menu-pinned");
    let pinned =
        |id: &str, excerpt: &str| PinnedMessage { id: id.into(), author: "Ana Exemple".into(), excerpt: excerpt.into(), at: 1, expires: None };
    a.session.teams_apply(teams::Event::Pinned { chat: CHAT.into(), messages: vec![pinned("m9", "Budget is due"), pinned("m1", "Hello there")] });
    assert!(here(&ctx, &mut a, "Ana Exemple: Budget is due"), "the latest pinned message");
    assert!(here(&ctx, &mut a, "Pinned: 2"), "and how many");
    jobs.borrow_mut().clear();
    let at = settled_text_at(&ctx, &mut a, "Ana Exemple: Budget is due", size()).expect("the band");
    click(&ctx, &mut a, at);
    let went = jobs.borrow().iter().any(|j| matches!(j, Job::Teams { job: teams::Job::Find { message, .. } } if message == "m9"));
    assert!(went, "a click asks for the message: {:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// Options › Teams says why Leave is missing and asks for the permission.
#[test]
fn options_say_why_leaving_is_missing_and_ask_for_it() {
    let (mut a, dir, jobs, ctx) = teams_room("teams-menu-options");
    a.ui.backstage = Some(crate::backstage::Backstage::at(crate::backstage::Page::Options, "teams"));
    assert!(settled_text_at(&ctx, &mut a, "Allow leaving conversations", size()).is_none(), "nothing to say while it's given");
    a.session.teams.leave_missing = true;
    assert!(settled_text_at(&ctx, &mut a, "Teams hasn't given the permission to leave a conversation", size()).is_some(), "why");
    jobs.borrow_mut().clear();
    let at = settled_text_at(&ctx, &mut a, "Allow leaving conversations", size()).expect("its button");
    click(&ctx, &mut a, at);
    let asked = jobs.borrow().iter().any(|j| matches!(j, Job::Teams { job: teams::Job::SignIn { leave: true, .. } }));
    assert!(asked, "the sign-in asks for it: {:?}", jobs.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// The chat's menu and the message's, painted light and dark.
#[test]
fn teams_menus_render() {
    let (mut a, dir, _, ctx) = teams_room("teams-menu-render");
    let mut tex = Textures::default();
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        a.ui.dark = Some(dark);
        for (on, shows, wanted, file) in [
            ("Budget talk", "Hide", vec!["Mark as read", "Rename…", "Hide", "Leave the conversation…"], "teams-chat-menu"),
            ("Hello there", "Reply privately", vec!["React", "Copy the text", "Forward…", "Pin", "Mark unread from here"], "teams-message-menu"),
        ] {
            egui::Popup::close_all(&ctx);
            right_click(&ctx, &mut a, on, shows);
            let png = pictures.as_ref().map(|d| d.join(format!("{file}-{theme}.png")));
            let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
            let drawn = texts_of(&shapes);
            for w in wanted {
                assert!(drawn.iter().any(|(t, _)| t == w), "{w:?} in the {theme} {file}: {drawn:?}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
