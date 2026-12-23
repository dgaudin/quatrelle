// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: who read the user's own last message in a Talk room. In a conversation of two, the
//! other person's picture ("Read by …") under the last of the user's messages they read, and it
//! goes down as they read on; in a group, "Read by everyone". Under one message only, and never
//! before the server's answers prove that someone else is counted in its mark.

use super::*;

const EVERYONE: &str = "Read by everyone";

/// The room as the server lists it, the others having read up to `at`.
fn listed(a: &mut MailApp, kind: ChatKind, at: i64, counted: Option<bool>) {
    proved(a, kind, at, counted, if counted == Some(true) { at } else { 0 });
}

/// The same, what is proved to be their reading going up to `to` only.
fn proved(a: &mut MailApp, kind: ChatKind, at: i64, counted: Option<bool>, to: i64) {
    let room = TalkRoom { kind, last_common_read: at, others_counted: counted, read_by_others: to, ..room("r1", "Ana Exemple", 300) };
    rooms(a, "sample", vec![room], vec![]);
}

fn by(id: i64, who: &str) -> ChatMessage {
    from("r1", id, Sender::User { id: who.into(), name: who.into(), identity_type: None, tenant_id: None }, &format!("Message {id}"))
}

/// A room open with the user's messages 5, 6 and 8, and the other's 4 and 7.
fn opened(name: &str, kind: ChatKind) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, _) = talk_app(name);
    let caps = NextcloudCaps { talk: true, chat: true, chat_read_status: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    listed(&mut a, kind, 0, None);
    open(&mut a, "r1");
    messages(&mut a, "r1", vec![by(4, "bob"), by(5, "ana"), by(6, "ana"), by(7, "bob"), by(8, "ana")]);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    (a, dir, ctx)
}

/// Where what is named `label` is, top and bottom.
fn at(ctx: &egui::Context, a: &mut MailApp, label: &str) -> Vec<(f64, f64)> {
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let named = nodes.iter().filter(|(_, n)| n.label().or(n.value()) == Some(label));
    let mut places: Vec<(f64, f64)> = named.filter_map(|(_, n)| n.bounds()).map(|b| (b.y0, b.y1)).collect();
    // A label and the text in it are two nodes at one place.
    places.dedup();
    places
}

/// The one mark there is stands under message `above` and over message `below`.
fn stands(ctx: &egui::Context, a: &mut MailApp, label: &str, above: i64, below: Option<i64>) {
    let mark = at(ctx, a, label);
    assert_eq!(mark.len(), 1, "under one message only: {mark:?}");
    let drawn = texts(ctx, a);
    let top = |id: i64| f64::from(rect_of(&drawn, &format!("Message {id}")).unwrap_or_else(|| panic!("message {id}")).top());
    assert!(mark[0].0 > top(above), "under message {above}");
    if let Some(below) = below {
        assert!(mark[0].1 < top(below), "over message {below}");
    }
}

#[test]
fn the_others_picture_stands_under_the_last_message_they_read_and_goes_down() {
    let (mut a, dir, ctx) = opened("talk-read-by", ChatKind::OneOnOne);
    let said = "Read by Ana Exemple";
    listed(&mut a, ChatKind::OneOnOne, 4, Some(true));
    assert!(at(&ctx, &mut a, said).is_empty(), "none of the user's is read");
    listed(&mut a, ChatKind::OneOnOne, 7, Some(true));
    stands(&ctx, &mut a, said, 6, Some(7));
    listed(&mut a, ChatKind::OneOnOne, 8, Some(true));
    stands(&ctx, &mut a, said, 8, None);
    assert!(at(&ctx, &mut a, EVERYONE).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_group_says_read_by_everyone_once() {
    let (mut a, dir, ctx) = opened("talk-read-all", ChatKind::Group);
    listed(&mut a, ChatKind::Group, 5, Some(true));
    stands(&ctx, &mut a, EVERYONE, 5, Some(6));
    listed(&mut a, ChatKind::Group, 8, Some(true));
    stands(&ctx, &mut a, EVERYONE, 8, None);
    let _ = std::fs::remove_dir_all(dir);
}

/// The mark went on to the user's own reading: it may be theirs alone. Who read is said under the last
/// message proved to be read, not under the last.
#[test]
fn nobody_is_named_past_what_is_proved() {
    for (name, kind, said) in [("talk-read-to", ChatKind::OneOnOne, "Read by Ana Exemple"), ("talk-read-to-all", ChatKind::Group, EVERYONE)] {
        let (mut a, dir, ctx) = opened(name, kind.clone());
        proved(&mut a, kind.clone(), 8, Some(true), 7);
        stands(&ctx, &mut a, said, 6, Some(7));
        proved(&mut a, kind.clone(), 8, Some(true), 4);
        assert!(at(&ctx, &mut a, said).is_empty(), "none of the user's is proved to be read");
        proved(&mut a, kind, 8, Some(false), 7);
        assert!(at(&ctx, &mut a, said).is_empty(), "nobody else is counted by now");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Talk's mark counts only those who share how far they read, the user among them. Until its
/// answers prove someone else is counted, nobody is said to have read; once they prove nobody
/// is, the ticks go too: they would say the user's own reading.
#[test]
fn nobody_is_said_to_have_read_before_it_is_proven() {
    for kind in [ChatKind::OneOnOne, ChatKind::Group] {
        let (mut a, dir, ctx) = opened("talk-read-unknown", kind.clone());
        for counted in [None, Some(false)] {
            listed(&mut a, kind.clone(), 8, counted);
            assert!(at(&ctx, &mut a, "Read by Ana Exemple").is_empty(), "{kind:?} {counted:?}");
            assert!(at(&ctx, &mut a, EVERYONE).is_empty(), "{kind:?} {counted:?}");
        }
        assert_eq!(super::ticks::ticks(&ctx, &mut a), 0, "nobody else shares it: no ticks");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A window that stops before the newest messages, the mark past it: which of the user's messages
/// was read last isn't in it.
#[test]
fn a_window_of_old_messages_does_not_say_its_last_was_the_last_read() {
    let (mut a, dir, ctx) = opened("talk-read-old", ChatKind::Group);
    listed(&mut a, ChatKind::Group, 50, Some(true));
    a.session.talk_chats.newer_left_out = true;
    assert!(at(&ctx, &mut a, EVERYONE).is_empty());
    listed(&mut a, ChatKind::Group, 50, Some(true));
    a.session.talk_chats.newer_left_out = false;
    assert_eq!(at(&ctx, &mut a, EVERYONE).len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// The user or the server keeps it to themselves: nothing, as for the ticks.
#[test]
fn without_the_capability_nobody_is_said_to_have_read() {
    let (mut a, dir, ctx) = opened("talk-read-off", ChatKind::OneOnOne);
    listed(&mut a, ChatKind::OneOnOne, 8, Some(true));
    let caps = NextcloudCaps { talk: true, chat: true, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    assert!(at(&ctx, &mut a, "Read by Ana Exemple").is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
