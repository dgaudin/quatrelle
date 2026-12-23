// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the ticks under the user's own messages in a Talk room. With a server that says how
//! far the others have read (`chat-read-status`), a message of the user's own carries one tick
//! (sent), two once its number is within what the others have read; the others' messages carry
//! none, and a mark never goes back. Without the capability, none at all.

use super::*;

fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
    match s {
        egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
        s => out.push(s),
    }
}

/// `chat-read-last`, of a later Talk, has no say in it: it is there when the other isn't.
fn capable(a: &mut MailApp, read_status: bool) {
    let caps = NextcloudCaps { talk: true, chat: true, chat_read_status: read_status, chat_read_last: !read_status, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

fn marked(a: &mut MailApp, at: i64) {
    let room = TalkRoom { last_common_read: at, ..room("r1", "Agenda", 300) };
    rooms(a, "sample", vec![room], vec![]);
}

/// How many ticks are drawn: a tick is a line of three points, 1.5 wide.
pub(super) fn ticks(ctx: &egui::Context, a: &mut MailApp) -> usize {
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
    let mut shapes = Vec::new();
    for s in frame_shapes(ctx, a, vec![], egui::vec2(SIZE.0 as f32, SIZE.1 as f32)) {
        flat(s, &mut shapes);
    }
    shapes
        .iter()
        .filter(|s| matches!(s, egui::Shape::Path(p) if p.points.len() == 3 && p.stroke.width == egui::epaint::PathStroke::new(1.5, egui::Color32::BLACK).width))
        .count()
}

fn room_with_messages(name: &str) -> (MailApp, std::path::PathBuf) {
    let (mut a, dir, _) = talk_app(name);
    capable(&mut a, true);
    marked(&mut a, 0);
    open(&mut a, "r1");
    let user = |id: &str, name: &str| Sender::User { id: id.into(), name: name.into(), identity_type: None, tenant_id: None };
    let all = vec![from("r1", 4, user("bob", "Bob"), "Hello"), from("r1", 5, user("ana", "Ana"), "Hi"), from("r1", 6, user("ana", "Ana"), "Again")];
    messages(&mut a, "r1", all);
    (a, dir)
}

#[test]
fn own_messages_carry_a_tick_and_two_once_read() {
    let (mut a, dir) = room_with_messages("talk-ticks");
    let ctx = egui::Context::default();
    assert_eq!(ticks(&ctx, &mut a), 2, "one each for the user's two messages, none for Bob's");
    marked(&mut a, 5);
    assert_eq!(ticks(&ctx, &mut a), 3, "the first is read: two ticks, the second one");
    marked(&mut a, 6);
    assert_eq!(ticks(&ctx, &mut a), 4);
    marked(&mut a, 2);
    assert_eq!(ticks(&ctx, &mut a), 4, "a mark never goes back");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn without_the_capability_there_are_no_ticks() {
    let (mut a, dir) = room_with_messages("talk-no-ticks");
    marked(&mut a, 5);
    capable(&mut a, false);
    let ctx = egui::Context::default();
    assert_eq!(ticks(&ctx, &mut a), 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// The two words under the ticks are said in every language, as ticks: not as the folder's "Sent"
/// or the permission's "Read".
#[test]
fn the_ticks_are_said_in_every_language() {
    for lang in crate::i18n::Lang::all().skip(1) {
        crate::i18n::set_current(lang);
        for word in ["Sent", "Read"] {
            assert_ne!(crate::i18n::tc("tick", word), word, "{}", lang.code());
        }
    }
    let fr = crate::i18n::Lang::from_code("fr").unwrap();
    crate::i18n::set_current(fr);
    assert_eq!((crate::i18n::tc("tick", "Sent"), crate::i18n::tc("tick", "Read")), ("Envoyé", "Lu"));
    crate::i18n::set_current(crate::i18n::Lang::EN);
}
