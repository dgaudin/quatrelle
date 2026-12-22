// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: polls in a Talk conversation: the card (asked for once on screen, voted in, its
//! results), the window that makes one, the question before one is ended. The polls are made up
//! here and given to the window as the engine would; what the window asks for is read from its
//! actions. With `QUATRELLE_FRAME_PNG` set to a folder, the pictures are painted there: light,
//! dark, right to left and very long.

use quatrelle_engine::PollMaking;
use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::talk::{NewPoll, POLL_CUT, POLL_ENDED, POLL_MAYBE, POLL_NO_VOTE, POLL_SAID, TalkPoll, VOICE_KEPT};

use super::*;
use crate::panes::talk::poll::{self, EndPoll, PollForm};
use crate::{Action, Dialog};

const PANE: egui::Vec2 = egui::vec2(760.0, 700.0);

fn person(id: &str, name: &str) -> Sender {
    Sender::User { id: id.into(), name: name.into(), identity_type: None, tenant_id: None }
}

/// "Which day?", three answers, one to choose, nobody having voted.
fn day() -> TalkPoll {
    TalkPoll {
        id: 7,
        question: "Which day for the roof?".into(),
        options: vec!["Monday".into(), "Tuesday".into(), "Friday".into()],
        author: person("bob", "Bruno Modèle"),
        max_votes: 1,
        ..TalkPoll::default()
    }
}

/// [`day`] once seven have voted, the user for Tuesday.
fn voted() -> TalkPoll {
    let details =
        vec![(0, person("bob", "Bruno Modèle")), (1, person("ana", "Ana Exemple")), (1, Sender::Guest { id: "g".into(), name: "Zoé".into() })];
    TalkPoll { votes: Some(vec![2, 5, 0]), voters: Some(7), mine: vec![1], details, ..day() }
}

/// The account's server says whether it has polls.
fn has_polls(a: &mut MailApp, polls: bool) {
    let caps = NextcloudCaps { talk: true, chat: true, polls, ..Default::default() };
    a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
}

/// Conversation `r1`, a group's the user moderates, the only one listed.
fn moderated() -> TalkRoom {
    TalkRoom { kind: ChatKind::Group, participant_type: 2, ..room("r1", "Agenda", 100) }
}

/// The open conversation drawn alone, and what it asks for.
struct Seen {
    a: MailApp,
    dir: std::path::PathBuf,
    ctx: egui::Context,
    acts: Vec<(String, serde_json::Value)>,
    dialogs: Vec<(String, String)>,
    time: f64,
    size: egui::Vec2,
}

impl Seen {
    /// Conversation `r1`, moderated by the user on a server with polls, open with a message that is
    /// poll 7.
    fn new(name: &str, known: Option<TalkPoll>) -> Seen {
        let (mut a, dir, _) = talk_app(name);
        has_polls(&mut a, true);
        rooms(&mut a, "sample", vec![moderated()], vec![]);
        open(&mut a, "r1");
        let ask = Attachment::Poll { id: "7".into(), question: "Which day\u{202E}\nfor the roof?".into() };
        messages(&mut a, "r1", vec![ChatMessage { attachments: vec![ask], ..from("r1", 5, person("bob", "Bruno Modèle"), "") }]);
        let mut s = Seen { a, dir, ctx: egui::Context::default(), acts: vec![], dialogs: vec![], time: 0.0, size: PANE };
        s.known(known);
        s.settle();
        s
    }

    fn known(&mut self, poll: Option<TalkPoll>) {
        self.a.session.talk_chats.polls.known = poll.into_iter().map(|p| (p.id, p)).collect();
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, egui::Rect)> {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut acts = Vec::new();
        let (session, state) = (&self.a.session, &mut self.a.ui);
        let mut out = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| crate::panes::talk::chat(session, state, ui, &mut acts));
        });
        out.textures_delta.clear();
        for a in acts {
            match a {
                Action::Run(id, p) => self.acts.push((id.to_string(), p)),
                Action::Dialog(Dialog::TalkEndPoll(f)) => self.dialogs.push((f.chat, f.poll)),
                _ => {}
            }
        }
        let mut shapes = Vec::new();
        for s in out.shapes {
            flat(s.shape, &mut shapes);
        }
        texts_of(&shapes)
    }

    fn settle(&mut self) -> Vec<(String, egui::Rect)> {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn shows(&mut self, text: &str) -> bool {
        self.settle().iter().any(|(t, _)| t == text)
    }

    fn click(&mut self, text: &str) {
        let seen = self.settle();
        let at = rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}")).center();
        let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        // Long after the last click: never a double one.
        self.time += 2.0;
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.frame(vec![Event::PointerMoved(egui::pos2(2.0, 2.0))]);
    }

    /// What was asked as `id` since the last time: their params.
    fn asked(&mut self, id: &str) -> Vec<serde_json::Value> {
        let (these, rest) = std::mem::take(&mut self.acts).into_iter().partition(|(i, _)| i == id);
        self.acts = rest;
        let these: Vec<(String, serde_json::Value)> = these;
        these.into_iter().map(|(_, p)| p).collect()
    }

    fn vote_of(&mut self) -> Vec<serde_json::Value> {
        self.asked("talk.vote").into_iter().map(|p| p["options"].clone()).collect()
    }
}

impl Drop for Seen {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
    match s {
        egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
        s => out.push(s),
    }
}

/// Until the poll comes its card is its question, on one line, and says it waits; it is asked for
/// once, and again only a while after the engine has forgotten it.
#[test]
fn a_poll_on_screen_is_asked_for_once() {
    let mut s = Seen::new("talk-poll-asked", None);
    let seen = s.settle();
    assert!(rect_of(&seen, "Which day for the roof?").is_some() && rect_of(&seen, "Loading…").is_some(), "{seen:?}");
    let asked = s.asked("talk.poll");
    assert_eq!(asked, [json!({"chat": row_id("sample", "r1"), "poll": "7"})]);
    s.a.session.talk_chats.polls.asked.insert(7);
    s.time += 100.0;
    s.settle();
    assert!(s.asked("talk.poll").is_empty(), "while its answer is waited for");
    // The conversation opened again: the engine has forgotten its polls.
    s.a.session.talk_chats.polls.asked.clear();
    s.settle();
    assert_eq!(s.asked("talk.poll").len(), 1);
    // Refused by the engine: not at each frame.
    s.time += 5.0;
    s.settle();
    assert!(s.asked("talk.poll").is_empty());
}

/// A poll that can't be read, or is no longer on the server, is its question alone; nothing is
/// asked.
#[test]
fn a_poll_that_cant_be_read_is_its_question() {
    let mut s = Seen::new("talk-poll-unread", None);
    s.asked("talk.poll");
    s.a.session.talk_chats.polls.gone.insert(7);
    s.time += 100.0;
    assert!(s.shows("Which day for the roof?") && !s.shows("Loading…"));
    assert!(s.asked("talk.poll").is_empty(), "gone");
    s.a.session.talk_chats.polls.gone.clear();
    // Polls the server hasn't.
    has_polls(&mut s.a, false);
    s.time += 100.0;
    assert!(s.shows("Which day for the roof?") && !s.shows("Loading…"));
    assert!(s.asked("talk.poll").is_empty(), "polls can't be used");
}

/// "End poll" is on the card of whoever the engine lets end it, and of nobody else: a moderator or
/// its author, where something can be written.
#[test]
fn only_who_may_end_a_poll_is_offered_to() {
    let mut s = Seen::new("talk-poll-may-end", Some(voted()));
    assert!(s.shows("End poll"), "a moderator");
    let mut as_it_is = |r: TalkRoom, author: &str, wanted: bool, why: &str| {
        rooms(&mut s.a, "sample", vec![r], vec![]);
        s.known(Some(TalkPoll { author: person(author, "Someone"), ..voted() }));
        assert_eq!(s.shows("End poll"), wanted, "{why}");
    };
    let user = || TalkRoom { participant_type: 3, ..moderated() };
    as_it_is(user(), "bob", false, "another's poll, in a conversation another moderates");
    as_it_is(user(), "ana", true, "its author");
    as_it_is(TalkRoom { read_only: true, ..moderated() }, "ana", false, "read-only");
    as_it_is(TalkRoom { lobby: true, ..user() }, "ana", false, "a waiting room");
    as_it_is(moderated(), "bob", true, "a moderator again");
    has_polls(&mut s.a, false);
    assert!(!s.shows("End poll"), "a server without polls");
}

/// Where the engine says no poll can be made, the paperclip picks files and nothing else, and the
/// window's "Create" does nothing.
#[test]
fn a_poll_is_offered_only_where_one_can_be_made() {
    let mut s = Seen::new("talk-poll-may-make", None);
    let chat = row_id("sample", "r1");
    let offered = |s: &Seen| s.a.session.talk_can_poll(&chat);
    assert!(offered(&s));
    let refused = [
        ("of two", TalkRoom { kind: ChatKind::OneOnOne, peer: Some("bob".into()), ..moderated() }),
        ("the notes to oneself", TalkRoom { kind: ChatKind::NoteToSelf, ..moderated() }),
        ("read-only", TalkRoom { read_only: true, ..moderated() }),
        ("a waiting room", TalkRoom { lobby: true, participant_type: 3, ..moderated() }),
    ];
    for (why, r) in refused {
        rooms(&mut s.a, "sample", vec![r], vec![]);
        assert_eq!(clip_offers(&mut s.a), None, "{why}");
    }
    rooms(&mut s.a, "sample", vec![moderated()], vec![]);
    assert!(clip_offers(&mut s.a).is_some());
    has_polls(&mut s.a, false);
    assert_eq!(clip_offers(&mut s.a), None, "a server without polls");
    let mut m = Making::over(s);
    m.fill("Which day?", &["Monday", "Tuesday"]);
    m.click("Create");
    assert!(m.sent().is_empty(), "the window open, the server without polls since");
}

/// Where "Create a poll…" is once the paperclip of the whole window is clicked; none when it isn't
/// offered.
fn clip_offers(a: &mut MailApp) -> Option<egui::Pos2> {
    let (ctx, size) = (egui::Context::default(), egui::vec2(1280.0, 800.0));
    ctx.enable_accesskit();
    for _ in 0..4 {
        frame(&ctx, a, vec![]);
    }
    let mut out = ctx.run_ui(RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() }, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let clip = nodes.iter().find(|(_, n)| n.label() == Some("Attach a file")).and_then(|(_, n)| n.bounds())?;
    let at = egui::pos2(((clip.x0 + clip.x1) / 2.0) as f32, ((clip.y0 + clip.y1) / 2.0) as f32);
    click_at(&ctx, a, at, 1, size);
    settled_text_at(&ctx, a, "Create a poll…", size)
}

/// One answer: a click chooses it in place of the other, and nothing goes out before "Vote"; the
/// first and the last answers are numbers 0 and 2.
#[test]
fn a_vote_goes_out_on_vote_with_the_answers_place() {
    let mut s = Seen::new("talk-poll-vote", Some(day()));
    assert!(s.shows("One answer"));
    s.click("Vote");
    assert!(s.vote_of().is_empty(), "nothing chosen: nothing to send");
    s.click("Monday");
    s.click("Friday");
    assert!(s.vote_of().is_empty(), "choosing sends nothing");
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([2])]);
    s.click("Monday");
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([0])]);
}

/// Several answers: each click adds or takes one, no more than the poll lets be chosen.
#[test]
fn several_answers_are_chosen_up_to_the_polls_most() {
    let mut s = Seen::new("talk-poll-several", Some(TalkPoll { max_votes: 0, ..day() }));
    assert!(s.shows("Several answers allowed"));
    for a in ["Friday", "Monday", "Tuesday", "Tuesday"] {
        s.click(a);
    }
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([0, 2])]);
    s.known(Some(TalkPoll { max_votes: 2, ..day() }));
    assert!(s.shows("At most 2 answers"));
    s.click("Tuesday");
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([0, 2])], "a third isn't taken");
    s.click("Monday");
    s.click("Tuesday");
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([1, 2])], "one let go makes room");
}

/// What is being chosen is the user's: somebody else's vote, which reads the poll again, and a
/// refusal leave it; an answer the poll no longer has isn't sent.
#[test]
fn what_is_being_chosen_survives_anothers_vote_and_a_refusal() {
    let mut s = Seen::new("talk-poll-choice", Some(day()));
    s.click("Friday");
    s.known(Some(TalkPoll { voters: Some(3), ..day() }));
    assert!(s.shows("3 voters · One answer"));
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([2])]);
    s.a.session.talk_chats.polls.changing.insert(7, 1);
    assert!(s.shows("Sending…"));
    s.click("Monday");
    s.click("Vote");
    assert!(s.vote_of().is_empty(), "one at a time");
    s.a.session.talk_chats.polls.changing.clear();
    s.a.session.talk_chats.polls.refused.insert(7, POLL_NO_VOTE.into());
    assert!(s.shows(POLL_NO_VOTE));
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([2])], "kept through the refusal");
    s.a.session.talk_chats.polls.refused.insert(7, "<b>a server's words</b>".into());
    let seen = s.settle();
    assert!(!seen.iter().any(|(t, _)| t.contains("server's words")), "{seen:?}");
    s.known(Some(TalkPoll { options: vec!["Monday".into(), "Tuesday".into()], ..day() }));
    s.click("Vote");
    assert!(s.vote_of().is_empty(), "the answer chosen is no longer there");
}

/// Once voted: the counts and shares of the voters, the user's vote ticked; it is changed or taken
/// back only on a button of its own.
#[test]
fn a_vote_is_changed_and_taken_back_on_purpose() {
    let mut s = Seen::new("talk-poll-results", Some(voted()));
    let seen = s.settle();
    for wanted in ["2", "29%", "5", "71%", "0", "0%", "7 voters", "Change my vote"] {
        assert!(rect_of(&seen, wanted).is_some(), "{wanted:?} in {seen:?}");
    }
    assert!(rect_of(&seen, "Vote").is_none() && rect_of(&seen, "Take my vote back").is_none());
    s.click("Monday");
    assert!(s.vote_of().is_empty(), "a result isn't a button");
    s.click("Change my vote");
    s.click("Vote");
    assert!(s.vote_of().is_empty(), "the same vote isn't sent again");
    s.click("Monday");
    s.click("Cancel");
    assert!(s.shows("Change my vote"));
    s.click("Change my vote");
    s.click("Vote");
    assert!(s.vote_of().is_empty(), "what was cancelled is forgotten");
    s.click("Monday");
    s.click("Vote");
    assert_eq!(s.vote_of(), [json!([0])]);
    // The server has it: the results again.
    s.known(Some(TalkPoll { mine: vec![0], votes: Some(vec![3, 4, 0]), ..voted() }));
    assert!(s.shows("Change my vote") && !s.shows("Take my vote back"));
    s.click("Change my vote");
    s.click("Take my vote back");
    assert_eq!(s.vote_of(), [json!([])]);
    s.known(Some(day()));
    assert!(s.shows("Vote") && !s.shows("Cancel"));
}

/// An anonymous poll says neither counts nor names before its end, and says when they come.
#[test]
fn an_anonymous_poll_says_when_its_results_come() {
    let quiet = TalkPoll { anonymous: true, mine: vec![1], ..day() };
    let mut s = Seen::new("talk-poll-anonymous", Some(quiet.clone()));
    let seen = s.settle();
    assert!(rect_of(&seen, "Results are shown when the poll ends").is_some() && rect_of(&seen, "Anonymous").is_some(), "{seen:?}");
    assert!(!seen.iter().any(|(t, _)| t.ends_with('%')), "{seen:?}");
    s.known(Some(TalkPoll { closed: true, votes: Some(vec![1, 1, 0]), voters: Some(1), ..quiet }));
    assert!(s.shows("Poll ended · 1 voter · Anonymous") && s.shows("100%"));
    assert!(!s.shows("Results are shown when the poll ends"));
}

/// No vote in a poll that was cut (it would replace a choice that isn't shown), in one that has
/// ended, nor where nothing can be written.
#[test]
fn no_vote_in_a_poll_cut_ended_or_read_only() {
    let mut s = Seen::new("talk-poll-no-vote", Some(TalkPoll { cut: true, ..day() }));
    assert!(s.shows(POLL_CUT) && !s.shows("Vote"));
    s.known(Some(TalkPoll { cut: true, ..voted() }));
    assert!(!s.shows("Change my vote"));
    s.known(Some(TalkPoll { closed: true, ..voted() }));
    assert!(s.shows("Poll ended · 7 voters") && !s.shows("Change my vote") && !s.shows("End poll"));
    s.known(Some(day()));
    assert!(s.shows("Vote"));
    s.a.session.talk_chats.read_only = true;
    assert!(s.shows("Monday") && !s.shows("Vote"));
}

/// The strangers' texts stay on the card, whatever they hold and however narrow the pane.
#[test]
fn a_strangers_texts_stay_on_the_card() {
    let long = "x\u{202E}\u{2066}\n\u{7}".to_string() + &"Wednesday-afternoon-after-the-second-meeting ".repeat(11);
    let hostile = TalkPoll {
        question: "?".repeat(900),
        options: vec![long, "W".repeat(500), String::new()],
        votes: Some(vec![u32::MAX, 3]),
        voters: Some(u32::MAX),
        mine: vec![0, 9],
        details: (0..200).map(|i| (i % 5, Sender::Guest { id: i.to_string(), name: "\u{202E}Z\n".repeat(100) })).collect(),
        max_votes: 0,
        ..day()
    };
    let mut s = Seen::new("talk-poll-hostile", Some(hostile.clone()));
    for (width, poll) in [(760.0, hostile.clone()), (400.0, hostile.clone()), (400.0, TalkPoll { mine: vec![], ..hostile })] {
        s.size = egui::vec2(width, 700.0);
        s.known(Some(poll));
        let seen = s.settle();
        assert!(!seen.iter().any(|(t, _)| t.contains(['\u{202E}', '\u{2066}', '\u{7}'])), "{seen:?}");
        for (t, r) in seen.iter().filter(|(t, _)| t.starts_with("???") || t.starts_with("WWW") || t.starts_with('x') || t.ends_with('%')) {
            assert!(r.left() >= 0.0 && r.right() <= width, "{t:?} at {r:?} in {width}");
            assert!(r.height() < 100.0, "{t:?} is cut: {r:?}");
        }
    }
}

/// Who voted for what is named on hover, a guest marked as one, at most twenty and without what
/// could turn the line around.
#[test]
fn who_voted_is_named_on_hover() {
    let mut s = Seen::new("talk-poll-who", Some(voted()));
    let hover = |s: &mut Seen| {
        let seen = s.settle();
        let at = rect_of(&seen, "71%").unwrap_or_else(|| panic!("{seen:?}"));
        s.frame(vec![Event::PointerMoved(at.right_center() + egui::vec2(9.0, 0.0))]);
        for _ in 0..40 {
            s.frame(vec![]);
        }
        let seen = s.frame(vec![]);
        s.frame(vec![Event::PointerMoved(egui::pos2(2.0, 2.0))]);
        seen
    };
    let seen = hover(&mut s);
    assert!(rect_of(&seen, "Ana Exemple, Zoé (guest)").is_some(), "{seen:?}");
    let many = (0..60).map(|i| (1, person(&i.to_string(), &format!("P\u{202E}\n{i}")))).collect();
    s.known(Some(TalkPoll { details: many, ..voted() }));
    let seen = hover(&mut s);
    let named = seen.iter().find(|(t, _)| t.starts_with("P 0, P 1")).unwrap_or_else(|| panic!("{seen:?}"));
    assert!(named.0.ends_with("P 19, …") && !named.0.contains('\u{202E}'), "{}", named.0);
}

/// "End poll" asks first; the question names the poll, a click as it appears (the second of a
/// double one) isn't its yes, and a poll ended meanwhile isn't ended again.
#[test]
fn a_poll_is_ended_only_after_a_yes() {
    let mut s = Seen::new("talk-poll-end", Some(voted()));
    s.click("End poll");
    assert!(s.asked("talk.closePoll").is_empty(), "asked first");
    let chat = row_id("sample", "r1");
    assert_eq!(std::mem::take(&mut s.dialogs), [(chat.clone(), "7".to_string())]);
    let ctx = egui::Context::default();
    let asks = || {
        let Action::Dialog(Dialog::TalkEndPoll(f)) = poll::ask_end(&chat, "7") else { panic!("the question") };
        f
    };
    let (mut f, mut time) = (asks(), 10.0);
    let mut run = |s: &Seen, f: &mut EndPoll, after: f64, events: Vec<Event>| {
        let (mut acts, mut stays) = (Vec::new(), true);
        let t = s.a.ui.tokens;
        time += after;
        let shapes = shapes_at(&ctx, Some(time), events, |ui| stays = poll::draw_end(ui, f, &s.a.session, &t, &mut acts));
        (stays, acts, texts_of(&shapes))
    };
    run(&s, &mut f, 0.0, vec![]);
    let (stays, acts, seen) = run(&s, &mut f, 0.01, vec![]);
    assert!(stays && acts.is_empty());
    assert!(rect_of(&seen, "Which day for the roof?").is_some() && rect_of(&seen, "End this poll? Nobody will be able to vote any more.").is_some());
    let yes = seen.iter().rfind(|(t, _)| t == "End poll").map(|(_, r)| r.center()).unwrap();
    for e in click(yes) {
        let (stays, acts, _) = run(&s, &mut f, 0.02, vec![e]);
        assert!(stays && acts.is_empty(), "too soon to be meant");
    }
    let (stays, acts, _) = run(&s, &mut f, 0.02, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(!stays && acts.is_empty(), "Enter is the safe answer");
    let mut f = asks();
    run(&s, &mut f, 1.0, vec![]);
    run(&s, &mut f, 1.0, vec![]);
    let mut asked = Vec::new();
    for e in click(yes) {
        asked.extend(run(&s, &mut f, 0.02, vec![e]).1);
    }
    assert!(matches!(asked.as_slice(), [Action::Run("talk.closePoll", p)] if *p == json!({"chat": chat, "poll": "7"})));
    s.known(Some(TalkPoll { closed: true, ..voted() }));
    let (_, _, seen) = run(&s, &mut f, 1.0, vec![]);
    assert!(rect_of(&seen, POLL_ENDED).is_some(), "{seen:?}");
    let mut asked = Vec::new();
    for e in click(yes) {
        asked.extend(run(&s, &mut f, 0.02, vec![e]).1);
    }
    assert!(asked.is_empty());
}

fn click(at: egui::Pos2) -> [Event; 3] {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    [Event::PointerMoved(at), press(true), press(false)]
}

fn shapes_of(ctx: &egui::Context, events: Vec<Event>, draw: impl FnMut(&mut egui::Ui)) -> Vec<egui::Shape> {
    shapes_at(ctx, None, events, draw)
}

fn shapes_at(ctx: &egui::Context, time: Option<f64>, events: Vec<Event>, mut draw: impl FnMut(&mut egui::Ui)) -> Vec<egui::Shape> {
    let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 1000.0)));
    let input = RawInput { screen_rect, time, events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| ui.vertical(|ui| draw(ui)));
    });
    out.textures_delta.clear();
    let mut shapes = Vec::new();
    for s in out.shapes {
        flat(s.shape, &mut shapes);
    }
    shapes
}

/// The window "Create a poll" drawn alone over a session.
struct Making {
    s: Seen,
    ctx: egui::Context,
    form: PollForm,
    acts: Vec<Action>,
}

impl Making {
    fn new(name: &str) -> Making {
        Making::over(Seen::new(name, None))
    }

    fn over(s: Seen) -> Making {
        let Action::Dialog(Dialog::TalkPoll(form)) = poll::open(&row_id("sample", "r1")) else { panic!("the window") };
        Making { s, ctx: egui::Context::default(), form: *form, acts: vec![] }
    }

    /// A frame: whether the window stays, and its texts.
    fn frame(&mut self, events: Vec<Event>) -> (bool, Vec<(String, egui::Rect)>) {
        let (t, session, form, acts) = (self.s.a.ui.tokens, &self.s.a.session, &mut self.form, &mut self.acts);
        let mut stays = true;
        let shapes = shapes_of(&self.ctx, events, |ui| stays = poll::draw(ui, form, session, &t, acts));
        (stays, texts_of(&shapes))
    }

    fn click(&mut self, text: &str) {
        self.frame(vec![]);
        let (_, seen) = self.frame(vec![]);
        let at = rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}")).center();
        for e in click(at) {
            self.frame(vec![e]);
        }
    }

    fn fill(&mut self, question: &str, options: &[&str]) {
        self.form.poll = NewPoll { question: question.into(), options: options.iter().map(|o| o.to_string()).collect(), ..self.form.poll.clone() };
    }

    fn sent(&mut self) -> Vec<serde_json::Value> {
        std::mem::take(&mut self.acts).into_iter().filter_map(|a| if let Action::Run("talk.createPoll", p) = a { Some(p) } else { None }).collect()
    }
}

/// "Create" waits for a question and two different answers, sends them trimmed once, and the
/// window closes when the server has made this poll: not on how an earlier one went.
#[test]
fn the_window_creates_a_poll_and_closes_once_it_is_made() {
    let mut m = Making::new("talk-poll-create");
    m.s.a.session.talk_chats.polls.making = Some(PollMaking::Made);
    assert!(m.frame(vec![]).0, "an earlier poll's");
    m.click("Create");
    assert!(m.sent().is_empty(), "nothing filled in");
    m.fill(" Which day? ", &["Monday", "Monday "]);
    let (_, seen) = m.frame(vec![]);
    assert!(rect_of(&seen, "Two answers are the same").is_some(), "{seen:?}");
    m.click("Create");
    assert!(m.sent().is_empty());
    m.fill(" Which day? ", &["Monday", " Tuesday", ""]);
    m.click("Anonymous poll");
    m.click("Several answers allowed");
    m.s.a.session.talk_chats.polls.making = None;
    let (_, seen) = m.frame(vec![]);
    let at = rect_of(&seen, "Create").unwrap().center();
    for e in click(at) {
        m.frame(vec![e]);
        // As the engine does when it takes the command.
        if m.form.making {
            m.s.a.session.talk_chats.polls.making = Some(PollMaking::Waiting { ask: 1 });
        }
    }
    let chat = row_id("sample", "r1");
    let asked = json!({"chat": chat, "question": "Which day?", "options": ["Monday", "Tuesday"], "anonymous": true, "multiple": true});
    assert_eq!(m.sent(), [asked]);
    m.click("Create");
    assert!(m.sent().is_empty() && m.frame(vec![]).0, "it waits, and isn't sent twice");
    m.s.a.session.talk_chats.polls.making = Some(PollMaking::Made);
    assert!(!m.frame(vec![]).0, "made: it closes");
}

/// A poll refused, or whose answer was lost, stays in the window as it was typed, with why; nothing
/// is sent again on its own.
#[test]
fn a_poll_not_made_stays_in_the_window() {
    let mut m = Making::new("talk-poll-refused");
    m.fill("Which day?", &["Monday", "Tuesday"]);
    let typed = m.form.poll.clone();
    m.form.making = true;
    m.s.a.session.talk_chats.polls.making = Some(PollMaking::Failed { why: POLL_MAYBE.into() });
    let (stays, seen) = m.frame(vec![]);
    assert!(stays && rect_of(&seen, POLL_MAYBE).is_some(), "{seen:?}");
    assert_eq!(m.form.poll, typed);
    for _ in 0..5 {
        assert!(m.frame(vec![]).0);
    }
    assert!(m.sent().is_empty());
    m.click("Create");
    assert_eq!(m.sent().len(), 1, "the user's to try again");
}

/// The command refused as it was asked: the window says it and takes "Create" again.
#[test]
fn a_command_refused_is_said_in_the_window() {
    let mut s = Seen::new("talk-poll-command", None);
    // Offline: a poll is made now or never.
    s.a.session.apply(talk_event(talk::Event::Status { account: "sample".into(), status: Status::Offline }));
    let (a, chat) = (&mut s.a, row_id("sample", "r1"));
    let poll = NewPoll { question: "Which day?".into(), options: vec!["a".into(), "b".into()], ..NewPoll::default() };
    a.ui.dialog = Some(Dialog::TalkPoll(Box::new(PollForm { chat, poll: poll.clone(), ..PollForm::default() })));
    // An earlier poll's, which mustn't close this one's window.
    a.session.talk_chats.polls.making = Some(PollMaking::Made);
    let (ctx, size) = (egui::Context::default(), egui::vec2(1280.0, 800.0));
    let at = settled_text_at(&ctx, a, "Create", size).expect("Create");
    click_at(&ctx, a, at, 1, size);
    let Some(Dialog::TalkPoll(f)) = &a.ui.dialog else { panic!("the window went with what was typed") };
    assert!(f.error.is_some() && !f.making && f.poll == poll, "{f:?}");
}

/// Answers are added up to twenty, taken out down to two, each cross its own row's.
#[test]
fn answers_are_added_and_taken_out() {
    let mut m = Making::new("talk-poll-answers");
    m.fill("Which day?", &["a", "b"]);
    m.click("Add an answer");
    assert_eq!(m.form.poll.options, ["a", "b", ""]);
    m.frame(vec![]);
    m.frame(vec![Event::Text("c".into())]);
    assert_eq!(m.form.poll.options, ["a", "b", "c"], "the one added has the keyboard");
    let (_, seen) = m.frame(vec![]);
    // The cross is at the end of its row.
    let row = rect_of(&seen, "Answer 2").unwrap().center();
    let add = rect_of(&seen, "Question").unwrap().left();
    for e in click(egui::pos2(add + 560.0 - 11.0, row.y)) {
        m.frame(vec![e]);
    }
    assert_eq!(m.form.poll.options, ["a", "c"]);
    for e in click(egui::pos2(add + 560.0 - 11.0, row.y)) {
        m.frame(vec![e]);
    }
    assert_eq!(m.form.poll.options.len(), 2, "a poll has two answers at least");
    m.form.poll.options = (0..20).map(|n| n.to_string()).collect();
    m.click("Add an answer");
    assert_eq!(m.form.poll.options.len(), 20);
}

/// The paperclip offers both where a poll can be made, and the poll's entry opens the window.
#[test]
fn the_paperclips_menu_opens_the_window() {
    let (mut a, dir, _) = talk_app("talk-poll-menu");
    has_polls(&mut a, true);
    rooms(&mut a, "sample", vec![moderated()], vec![]);
    open(&mut a, "r1");
    let (ctx, size) = (egui::Context::default(), egui::vec2(1280.0, 800.0));
    ctx.enable_accesskit();
    for _ in 0..4 {
        frame(&ctx, &mut a, vec![]);
    }
    let mut out = ctx.run_ui(RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() }, |ui| a.ui(ui));
    out.textures_delta.clear();
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let clip = nodes.iter().find(|(_, n)| n.label() == Some("Attach a file")).and_then(|(_, n)| n.bounds()).expect("the paperclip");
    click_at(&ctx, &mut a, egui::pos2(((clip.x0 + clip.x1) / 2.0) as f32, ((clip.y0 + clip.y1) / 2.0) as f32), 1, size);
    let at = settled_text_at(&ctx, &mut a, "Create a poll…", size).expect("the menu");
    click_at(&ctx, &mut a, at, 1, size);
    let Some(Dialog::TalkPoll(f)) = &a.ui.dialog else { panic!("the window") };
    assert_eq!((f.chat.as_str(), f.poll.options.len()), (row_id("sample", "r1").as_str(), 2));
    let _ = std::fs::remove_dir_all(dir);
}

/// What the worker and the engine say of a poll is said in the interface's language; any other
/// word is never drawn.
#[test]
fn what_is_said_of_a_poll_is_translated() {
    for why in POLL_SAID.into_iter().chain([VOICE_KEPT]) {
        assert_eq!(crate::panes::talk::why_text(why), why);
    }
    assert_eq!(crate::panes::talk::why_text("a server's own words"), "Talk stopped: try again later");
}

/// Every state of the card in one conversation, the last a poll of the user's own; `arabic`: its
/// texts, else English ones.
fn gallery(a: &mut MailApp, arabic: bool) {
    let say = |en: &str, ar: &str| if arabic { ar.to_string() } else { en.to_string() };
    let days = vec![say("Monday", "الاثنين"), say("Tuesday", "الثلاثاء"), say("Friday, after the site visit", "الجمعة بعد زيارة الموقع 14:30")];
    let question = say("Which day for the roof?", "أي يوم للسقف؟");
    let base = |id: i64, p: TalkPoll| TalkPoll { id, question: question.clone(), options: days.clone(), ..p };
    let long = "The whole team meets in the large room on the second floor, then walks to the site together, rain or shine, with boots and helmets";
    let polls = vec![
        base(1, day()),
        base(2, TalkPoll { max_votes: 0, voters: Some(3), ..day() }),
        base(3, voted()),
        base(4, TalkPoll { anonymous: true, mine: vec![2], ..day() }),
        base(5, TalkPoll { closed: true, votes: Some(vec![12, 105, 0]), voters: Some(117), max_votes: 0, ..voted() }),
        TalkPoll {
            question: format!("{long}: does that suit everybody, and if not, what would?"),
            options: vec![format!("{long}. {long}"), "Pneumonoultramicroscopicsilicovolcanoconiosis".repeat(4), "No".into()],
            ..base(6, voted())
        },
        base(8, voted()),
    ];
    let list = polls.iter().map(|p| {
        let who = if p.id == 8 { person("ana", "Ana Exemple") } else { person("bob", "Bruno Modèle") };
        let ask = Attachment::Poll { id: p.id.to_string(), question: p.question.clone() };
        ChatMessage { attachments: vec![ask], ..from("r1", p.id, who, "") }
    });
    messages(a, "r1", list.collect());
    a.session.talk_chats.polls.known = polls.into_iter().map(|p| (p.id, p)).collect();
}

/// The card's states and the window, light, dark, and right to left (each painted when pictures
/// are asked for): what is drawn is the same light and dark, and in Arabic the marks and icons are
/// at the right of what they mark.
#[test]
fn the_cards_are_drawn_light_dark_and_right_to_left() {
    let folder = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let mut english = Vec::new();
    for (name, language, dark) in [("light", "en", false), ("dark", "en", true), ("arabic", "ar", false)] {
        let (mut a, dir, _) = talk_app(&format!("talk-poll-{name}"));
        has_polls(&mut a, true);
        rooms(&mut a, "sample", vec![moderated()], vec![]);
        open(&mut a, "r1");
        gallery(&mut a, language == "ar");
        a.ui.language = language.into();
        a.ui.dark = Some(dark);
        let (ctx, mut tex) = (egui::Context::default(), Textures::default());
        let size = (1100, 2050);
        frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        // The pictures' fonts (regular, bold, Arabic), when given: the built-in ones have no Arabic.
        if let Some(fonts) = std::env::var_os("QUATRELLE_FRAME_FONTS").filter(|_| folder.is_some()) {
            let [regular, bold, rtl] = ["regular.ttf", "bold.ttf", "rtl.ttf"].map(|f| std::fs::read(std::path::Path::new(&fonts).join(f)).ok());
            crate::theme::install_fonts_with(&ctx, regular, bold, Vec::new(), rtl);
        }
        for _ in 0..8 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size);
        }
        // An answer chosen in the first, two in the second.
        let shapes = frame_with_size(&ctx, &mut a, &mut tex, vec![], None, size).1;
        let answers = if language == "ar" { ["الاثنين", "الثلاثاء"] } else { ["Monday", "Tuesday"] };
        let nth = |text: &str, n: usize| texts_of(&shapes).iter().filter(|(t, _)| t == text).nth(n).map(|(_, r)| r.center());
        for at in [nth(answers[1], 0), nth(answers[0], 1), nth(answers[1], 1)].into_iter().flatten() {
            for e in click(at) {
                frame_with_size(&ctx, &mut a, &mut tex, vec![e], None, size);
            }
        }
        frame_with_size(&ctx, &mut a, &mut tex, vec![Event::PointerMoved(egui::pos2(2.0, 2.0))], None, size);
        let png = |what: &str| folder.as_ref().map(|d| d.join(format!("talk-poll-{what}-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png("cards"), size);
        let seen = texts_of(&shapes);
        let mut said: Vec<String> = seen.iter().map(|(t, _)| t.clone()).collect();
        said.sort();
        match name {
            "light" => english = said,
            "dark" => assert_eq!(said, english),
            _ => {
                let answer = seen.iter().filter(|(t, _)| t == "الاثنين").map(|(_, r)| *r).collect::<Vec<_>>();
                let count = seen.iter().find(|(t, _)| t == "2").map(|(_, r)| *r).expect("a count");
                assert!(answer.iter().any(|r| (r.center().y - count.center().y).abs() < 4.0 && r.left() > count.right()), "{answer:?} {count:?}");
            }
        }
        let poll = NewPoll {
            question: if language == "ar" { "أي يوم للسقف؟".into() } else { "Which day for the roof?".into() },
            options: vec!["Monday".into(), "Tuesday".into(), "Tuesday".into()],
            anonymous: true,
            multiple: false,
        };
        a.ui.dialog = Some(Dialog::TalkPoll(Box::new(PollForm { chat: row_id("sample", "r1"), poll, ..PollForm::default() })));
        for _ in 0..12 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, (1100, 700));
        }
        frame_with_size(&ctx, &mut a, &mut tex, vec![], png("window"), (1100, 700));
        let Action::Dialog(ends) = poll::ask_end(&row_id("sample", "r1"), "6") else { panic!("the question") };
        a.ui.dialog = Some(ends);
        for _ in 0..12 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, (1100, 700));
        }
        frame_with_size(&ctx, &mut a, &mut tex, vec![], png("end"), (1100, 700));
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}
