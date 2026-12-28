// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a conversation drawn twice in a frame, its own place and beside it, with a [`Reading`]
//! each (Teams' and Talk's). Both are of the same chat, one message is in both, and both are drawn
//! from the same `Ui`: only the place each names tells them apart. egui finds no id used twice,
//! what is written in one box isn't in the other, and one scrolled leaves the other where it is.

use std::collections::VecDeque;

use quatrelle_engine::ChatMembers;
use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::talk::{TalkPoll, row_id};
use quatrelle_engine::model::pim::teams::Quote;

use super::*;
use crate::conversations::{ChatView, Reader, Reading, add_files, draft};
use crate::panes::conversations::{TeamsAct, show_chat};

const SIZE: egui::Vec2 = egui::vec2(1400.0, 700.0);
/// The words of the message both have.
const SHARED: &str = "Shared words";
const BOX: &str = "Write a message";

/// Which of the two: the conversation in its own place (the left half), or what is beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Own,
    Beside,
}

impl Side {
    fn half(self) -> egui::Rect {
        let half = egui::vec2(SIZE.x / 2.0, SIZE.y);
        egui::Rect::from_min_size(egui::pos2(if self == Side::Own { 0.0 } else { half.x }, 0.0), half)
    }

    fn other(self) -> Side {
        if self == Side::Own { Side::Beside } else { Side::Own }
    }
}

/// What a frame drew: its texts, its controls by their accessible names, and those of them chosen.
struct Drawn {
    texts: Vec<(String, egui::Rect)>,
    controls: Vec<(String, egui::Rect)>,
    chosen: Vec<(String, egui::Rect)>,
}

/// The items named `label` on `side`.
fn on(items: &[(String, egui::Rect)], side: Side, label: &str) -> Vec<egui::Rect> {
    items.iter().filter(|(t, r)| t == label && side.half().contains(r.center())).map(|(_, r)| *r).collect()
}

struct Two {
    a: MailApp,
    dir: std::path::PathBuf,
    ctx: egui::Context,
    time: f64,
    talk: bool,
    chat: String,
    /// What is read beside the conversation, and the messages it has.
    beside: Reading,
    replies: VecDeque<ChatMessage>,
    acts: Vec<Action>,
    /// What egui said of ids used twice, all the frames.
    clashes: Vec<String>,
}

/// Both services, each with its own conversation drawn twice.
fn both(name: &str) -> [Two; 2] {
    [Two::new(name, false), Two::new(name, true)]
}

impl Two {
    fn new(name: &str, talk: bool) -> Two {
        let bob = || user("u-bruno", "Bruno Modèle");
        let line = |id: i64, text: String| said(&id.to_string(), bob(), NOW - 9000 + id, para(vec![words(&text)]));
        // The shared one, the last of both: its reactions, a picture kept with it (Teams), a poll and
        // a quote (Talk).
        let shared = |own: ChatMessage| ChatMessage {
            reactions: vec![Reaction { emoji: "\u{1F44D}".into(), users: vec!["u-ana".into()], count: 1, ..Default::default() }],
            attachments: if talk {
                vec![Attachment::Poll { id: "7".into(), question: "Which day?".into() }]
            } else {
                vec![Attachment::Hosted { id: "h1".into() }]
            },
            quoted: talk.then(|| Quote { id: "3".into(), sender: bob(), line: "Quoted line".into(), ..Default::default() }),
            replyable: true,
            ..own
        };
        let mut own: Vec<ChatMessage> = (1..=40).map(|i| line(i, format!("Line {i}"))).collect();
        own.push(shared(line(41, SHARED.into())));
        let mut replies: VecDeque<ChatMessage> = (101..=140).map(|i| line(i, format!("Reply {i}"))).collect();
        replies.push_back(shared(line(41, SHARED.into())));
        let (a, dir, chat) = if talk {
            let (mut a, dir, _) = talk::talk_app(&format!("{name}-talk"));
            let caps = NextcloudCaps {
                talk: true,
                chat: true,
                reactions: true,
                polls: true,
                edit_messages: true,
                delete_messages: true,
                ..Default::default()
            };
            a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
            talk::rooms(&mut a, "sample", vec![talk::room("r1", "Agenda", 100)], vec![]);
            talk::open(&mut a, "r1");
            talk::messages(&mut a, "r1", own.into_iter().map(|m| ChatMessage { chat: "r1".into(), ..m }).collect());
            replies.iter_mut().for_each(|m| m.chat = "r1".into());
            let poll = TalkPoll {
                id: 7,
                question: "Which day?".into(),
                options: vec!["Monday".into(), "Friday".into()],
                max_votes: 1,
                ..Default::default()
            };
            a.session.talk_chats.polls.known = [(7, poll)].into_iter().collect();
            (a, dir, row_id("sample", "r1"))
        } else {
            let (a, dir, _) = chat_app(&format!("{name}-teams"), group_row(), TEAMS_LINK, own);
            (a, dir, CHAT.to_string())
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.options_mut(|o| o.warn_on_id_clash = true);
        let beside = Reading { place: "beside".into(), ..Default::default() };
        Two { a, dir, ctx, time: 0.0, talk, chat, beside, replies, acts: vec![], clashes: vec![] }
    }

    /// The conversation drawn at `side` of `ui`, as the module draws it.
    fn draw(&mut self, side: Side, ui: &mut egui::Ui) {
        let half = side.half();
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(half));
        ui.set_clip_rect(half);
        let (s, members) = (&self.a.session, ChatMembers::default());
        let mut view = if self.talk { ChatView::of_talk(s) } else { ChatView::of_teams(s) };
        let Some(row) = view.row_of(s, &self.chat) else { panic!("the conversation is listed") };
        let reader = if self.talk {
            Reader { me: "ana", tenant: "", members: &members, teams_link: None }
        } else {
            Reader { me: ME, tenant: TENANT_ID, members: s.teams.members(), teams_link: s.teams.teams_link() }
        };
        if side == Side::Beside {
            view.window = &self.replies;
            std::mem::swap(&mut self.a.ui.conversations.reading, &mut self.beside);
        }
        show_chat(s, &mut self.a.ui, &mut ui, view, row, &reader, |_, _, _| {}, &mut self.acts);
        if side == Side::Beside {
            std::mem::swap(&mut self.a.ui.conversations.reading, &mut self.beside);
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Drawn {
        self.time += 0.05;
        let input =
            RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), time: Some(self.time), events, ..Default::default() };
        let ctx = self.ctx.clone();
        let mut out = ctx.run_ui(input, |ui| {
            for side in [Side::Own, Side::Beside] {
                self.draw(side, ui);
            }
        });
        out.textures_delta.clear();
        fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
            match s {
                egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        let mut shapes = Vec::new();
        out.shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
        let texts = texts_of(&shapes);
        self.clashes.extend(texts.iter().map(|(t, _)| t).filter(|t| t.contains(" use of ") && t.contains(" ID ")).cloned());
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        let place = |b: egui::accesskit::Rect| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
        let named = |n: &egui::accesskit::Node| Some((n.label()?.to_string(), place(n.bounds()?)));
        let is_on = |n: &egui::accesskit::Node| n.toggled() == Some(egui::accesskit::Toggled::True);
        Drawn {
            texts,
            controls: nodes.iter().filter_map(|(_, n)| named(n)).collect(),
            chosen: nodes.iter().filter(|(_, n)| is_on(n)).filter_map(|(_, n)| named(n)).collect(),
        }
    }

    fn settle(&mut self) -> Drawn {
        for _ in 0..8 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    /// A click at `at`, then a frame for what it did.
    fn click(&mut self, at: egui::Pos2, button: egui::PointerButton) -> Drawn {
        let press = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
            self.frame(events);
        }
        self.frame(vec![])
    }

    /// The box of `side` given the keyboard by a click, and `text` typed in it.
    fn write(&mut self, side: Side, text: &str) {
        let drawn = self.settle();
        let hint = on(&drawn.texts, side, BOX).first().copied().unwrap_or_else(|| panic!("the box of {side:?}: {:?}", drawn.texts));
        self.click(hint.center(), egui::PointerButton::Primary);
        self.frame(vec![Event::Text(text.into())]);
        self.frame(vec![]);
    }

    /// What the box of `side` holds.
    fn written(&self, side: Side) -> String {
        self.a.ui.conversations.drafts.get(&self.key(side)).map(|d| d.text.clone()).unwrap_or_default()
    }

    fn key(&self, side: Side) -> String {
        self.reading(side).key(&self.chat)
    }

    fn reading(&self, side: Side) -> &Reading {
        if side == Side::Own { &self.a.ui.conversations.reading } else { &self.beside }
    }

    /// Where the messages of `side` are scrolled to.
    fn scrolled(&self, side: Side) -> f32 {
        self.reading(side).chat_view.as_ref().map(|v| v.offset).expect("drawn")
    }
}

/// The two full of what a conversation has (words, files and a quote over the box, reactions, a
/// picture or a poll), the pointer on the message both have, its bar, the menu of its ⋯ open while
/// the pointer goes to the other's, the menu of the secondary click: egui finds no id used twice in
/// any frame, and a bar and a menu are on the side they were asked for on alone. With the same place,
/// it does find some.
#[test]
fn two_conversations_in_a_frame_share_no_id() {
    for mut w in both("twice-ids") {
        w.settle();
        w.write(Side::Own, "mine");
        w.write(Side::Beside, "theirs");
        for side in [Side::Own, Side::Beside] {
            let file = w.dir.join(format!("{side:?}.txt"));
            std::fs::write(&file, "words").unwrap();
            let key = w.key(side);
            add_files(draft(&mut w.a.ui.conversations, &key), vec![file]);
            if w.talk {
                let quoted = Some((w.chat.clone(), "41".to_string()));
                if side == Side::Own { w.a.ui.conversations.reading.replying = quoted } else { w.beside.replying = quoted }
            }
        }
        let drawn = w.settle();
        for side in [Side::Own, Side::Beside] {
            let (texts, talk) = (&drawn.texts, w.talk);
            assert!(!on(texts, side, SHARED).is_empty() && !on(texts, side, &format!("{side:?}.txt")).is_empty(), "{side:?}: {texts:?}");
            assert_eq!(
                (!on(texts, side, "Replying to Bruno Modèle").is_empty(), !on(texts, side, "Monday").is_empty()),
                (talk, talk),
                "{side:?}: {texts:?}"
            );
        }
        for side in [Side::Own, Side::Beside] {
            // The message itself, over its quote at the box.
            let shared =
                |d: &Drawn, side| on(&d.texts, side, SHARED).into_iter().min_by(|a, b| a.top().total_cmp(&b.top())).expect("the message").center();
            w.frame(vec![Event::PointerMoved(shared(&drawn, side))]);
            let bar = w.frame(vec![]);
            assert!(on(&bar.controls, side.other(), "Copy").is_empty(), "one bar, on {side:?}");
            let more = on(&bar.controls, side, "More actions")[0].center();
            let menu = w.click(more, egui::PointerButton::Primary);
            assert_eq!(on(&menu.controls, side, "Copy the text").len(), 1, "{side:?}'s menu: {:?}", menu.controls);
            w.frame(vec![Event::PointerMoved(shared(&menu, side.other()))]);
            let bar = w.frame(vec![]);
            assert_eq!(on(&bar.controls, side.other(), "Copy").len(), 1, "the other's bar once the pointer is there: {:?}", bar.controls);
            w.frame(vec![key(Key::Escape, Modifiers::NONE)]);
            w.settle();
            let menu = w.click(shared(&menu, side), egui::PointerButton::Secondary);
            let here = |side| on(&menu.controls, side, "Copy the text").len();
            assert_eq!((here(side), here(side.other())), (1, 0), "a menu where it was asked for, on {side:?}: {:?}", menu.controls);
            w.frame(vec![key(Key::Escape, Modifiers::NONE)]);
            w.settle();
        }
        assert_eq!(w.clashes, Vec::<String>::new(), "Talk: {}", w.talk);
        // What the test sees when a place is taken twice.
        w.beside.place.clear();
        w.settle();
        assert!(!w.clashes.is_empty(), "two at the same place are told apart by nothing");
        let _ = std::fs::remove_dir_all(w.dir);
    }
}

/// What is typed in one box is in it alone, Enter sends that one's words with that one's quote and
/// leaves the other's; the paperclip asks for files for the box it is in. Nor is the answer chosen in
/// a poll they both show, until it is voted.
#[test]
fn what_is_written_in_one_is_not_in_the_other() {
    for mut w in both("twice-boxes") {
        let send = if w.talk { "talk.send" } else { "teams.send" };
        w.settle();
        w.write(Side::Own, "for everyone");
        w.write(Side::Beside, "beside");
        assert_eq!((w.written(Side::Own).as_str(), w.written(Side::Beside).as_str()), ("for everyone", "beside"));
        if w.talk {
            w.beside.replying = Some((w.chat.clone(), "41".into()));
        }
        w.acts.clear();
        w.frame(vec![key(Key::Enter, Modifiers::NONE)]);
        w.frame(vec![]);
        let sent: Vec<_> = w.acts.iter().filter_map(|a| if let Action::Run(id, p) = a { (*id == send).then(|| p.clone()) } else { None }).collect();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!((sent[0]["text"].as_str(), sent[0]["replyTo"].as_str()), (Some("beside"), w.talk.then_some("41")));
        assert_eq!((w.written(Side::Own).as_str(), w.written(Side::Beside).as_str()), ("for everyone", ""), "the other's words stay");
        // The keyboard is still there: what is typed next too.
        w.frame(vec![Event::Text("again".into())]);
        w.frame(vec![]);
        assert_eq!((w.written(Side::Own).as_str(), w.written(Side::Beside).as_str()), ("for everyone", "again"));
        if !w.talk {
            for side in [Side::Own, Side::Beside] {
                w.acts.clear();
                let clip = on(&w.settle().controls, side, "Attach a file")[0].center();
                w.click(clip, egui::PointerButton::Primary);
                let asked: Vec<_> =
                    w.acts.iter().filter_map(|a| if let Action::Teams(TeamsAct::Attach { chat }) = a { Some(chat.clone()) } else { None }).collect();
                assert_eq!(asked, [w.key(side)], "{side:?}");
            }
            assert_ne!(w.key(Side::Own), w.key(Side::Beside));
        } else {
            let monday = on(&w.settle().controls, Side::Own, "Monday")[0].center();
            let drawn = w.click(monday, egui::PointerButton::Primary);
            let chosen = |side| on(&drawn.chosen, side, "Monday").len();
            assert_eq!((chosen(Side::Own), chosen(Side::Beside)), (1, 0), "{:?}", drawn.chosen);
        }
        assert_eq!(w.clashes, Vec::<String>::new());
        let _ = std::fs::remove_dir_all(w.dir);
    }
}

/// Both start at their newest message; the wheel turned over one moves it alone: the other's texts
/// are drawn where they were.
#[test]
fn one_scrolled_leaves_the_other_where_it_is() {
    for mut w in both("twice-scroll") {
        w.settle();
        for side in [Side::Own, Side::Beside] {
            let before = w.settle();
            assert!(!on(&before.texts, side, SHARED).is_empty(), "{side:?} at its newest");
            let (was, others) = (w.scrolled(side), w.scrolled(side.other()));
            let over = egui::pos2(side.half().center().x, 250.0);
            let wheel = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 300.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: Modifiers::NONE,
            };
            w.frame(vec![Event::PointerMoved(over)]);
            w.frame(vec![wheel]);
            let after = w.settle();
            assert!(w.scrolled(side) < was - 100.0, "{side:?} moved: {was} → {}", w.scrolled(side));
            assert_eq!(w.scrolled(side.other()), others, "not the other");
            let of = |d: &Drawn| -> Vec<(String, egui::Rect)> {
                d.texts.iter().filter(|(_, r)| side.other().half().contains(r.center())).cloned().collect()
            };
            assert_eq!(of(&before), of(&after), "drawn where it was");
            assert_ne!(on(&before.texts, side, SHARED), on(&after.texts, side, SHARED), "the one scrolled did move");
        }
        assert_eq!(w.clashes, Vec::<String>::new());
        let _ = std::fs::remove_dir_all(w.dir);
    }
}
