// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the people of a Talk conversation, in their window.

use super::*;
use crate::dialogs::Dialog;
use crate::panes::talk::members::{MembersForm, open as asked};

/// The window opens for a conversation listed, by its name on one line, and for no other.
#[test]
fn the_window_is_of_a_listed_conversation() {
    let (mut a, dir, _) = talk_app("talk-members-window");
    rooms(&mut a, "sample", vec![room("r1", "Roof\u{202E}\nquote", 100)], vec![]);
    assert!(asked(&a.session, "nope@sample").is_none());
    let Some(crate::Action::Dialog(Dialog::TalkMembers(f))) = asked(&a.session, &row_id("sample", "r1")) else { panic!("no window") };
    assert_eq!((f.chat.as_str(), f.name.as_str()), (row_id("sample", "r1").as_str(), "Roof quote"));
    a.ui.dialog = Some(Dialog::TalkMembers(f));
    let seen = texts(&egui::Context::default(), &mut a);
    assert!(seen.iter().any(|(t, _)| t == "People in “Roof quote”"), "{seen:?}");
    assert!(seen.iter().any(|(t, _)| t == "Only moderators add or remove people"), "{seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the window holds of someone to add goes when the user can't: nothing is added by a window
/// left open.
#[test]
fn nobody_is_left_to_add_where_the_user_does_not_moderate() {
    let (mut a, dir, _) = talk_app("talk-members-lost");
    let mut f = MembersForm { chat: "r1@sample".into(), confirming: Some(7), ..MembersForm::default() };
    f.people.to = "bru".into();
    a.ui.dialog = Some(Dialog::TalkMembers(Box::new(f)));
    let _ = texts(&egui::Context::default(), &mut a);
    let Some(Dialog::TalkMembers(f)) = &a.ui.dialog else { panic!("the window stays") };
    assert!(f.people.to.is_empty() && f.confirming.is_none());
    let _ = std::fs::remove_dir_all(dir);
}
