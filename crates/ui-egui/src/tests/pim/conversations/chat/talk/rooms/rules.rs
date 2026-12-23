// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the window of a conversation's settings: what it shows of a conversation and in which
//! order, what a click asks, that nothing is shown changed before the server's answer, a refusal on
//! its line, guests let in after a question only, and a password that stays in no field. With
//! `QUATRELLE_FRAME_PNG` set to a folder, it is painted there: light, dark, the question, Arabic.

use egui::Shape;
use quatrelle_engine::model::pim::talk::{ENTER_SAID, LATER_SAID, OpenTo, PARCEL_SAID, RULE_PASSWORD_REFUSED, RULE_SAID, RuleError};
use quatrelle_engine::model::pim::teams::ChatKind;

use super::super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::i18n::Lang;
use crate::panes::talk::rules::RulesForm;
use crate::panes::talk::{file_why_text, rule_text, rules, why_text};

const EXPIRE: &str = "Messages expire after";
const GUESTS: &str = "Guests can join with the link";
const SECRET: &str = "rain-9471-roof";

/// The window over the app, for `r1` on a server that has every setting, and what it asked for.
struct Win {
    a: MailApp,
    dir: std::path::PathBuf,
    jobs: Shared<Job>,
    ctx: egui::Context,
    time: f64,
}

impl Win {
    fn of(name: &str, change: impl FnOnce(&mut TalkRoom)) -> Win {
        let (mut a, dir, jobs) = capable(name);
        let mut r = TalkRoom { participant_type: 1, description: "Before noon".into(), ..room("r1", "Agenda", 300) };
        change(&mut r);
        rooms(&mut a, "sample", vec![r, room("r2", "Budget", 200)], vec![]);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let window = rules::open(&a.session, &r1()).expect("the window");
        a.act(window);
        let mut w = Win { a, dir, jobs, ctx, time: 100.0 };
        w.settle();
        w.jobs.borrow_mut().clear();
        w
    }

    fn frame_after(&mut self, after: f64, events: Vec<Event>) -> egui::FullOutput {
        self.time += after;
        let size = egui::vec2(SIZE.0 as f32, SIZE.1 as f32);
        let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        let input = RawInput { screen_rect: screen, time: Some(self.time), events, ..Default::default() };
        let a = &mut self.a;
        let mut out = self.ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        out
    }

    fn settle(&mut self) -> egui::FullOutput {
        for _ in 0..12 {
            self.frame_after(0.05, vec![]);
        }
        self.frame_after(0.05, vec![])
    }

    fn texts(&mut self) -> Vec<(String, egui::Rect)> {
        fn flat(s: Shape, out: &mut Vec<Shape>) {
            match s {
                Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        let mut shapes = Vec::new();
        self.settle().shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
        texts_of(&shapes)
    }

    fn sees(&mut self, text: &str) -> bool {
        self.texts().iter().any(|(t, _)| t == text)
    }

    fn press_at(&mut self, at: egui::Pos2, after: f64) {
        let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame_after(after, vec![Event::PointerMoved(at)]);
        self.frame_after(0.01, vec![press(true)]);
        self.frame_after(0.01, vec![press(false)]);
    }

    /// The last drawn: a list's choices are over the window, which has the same words.
    fn click_on(&mut self, text: &str) {
        let at = self.texts().iter().rev().find(|(t, _)| t == text).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("{text:?} on screen"));
        self.press_at(at, 1.0);
    }

    /// The control a screen reader hears as `name`.
    fn control(&mut self, name: &str) -> egui::Pos2 {
        self.settle();
        named_at(&self.ctx, &mut self.a, name)
    }

    /// Clicks into the box under `label` (named by it, not itself of that name).
    fn click_in_box(&mut self, label: &str) {
        let under = rect_of(&self.texts(), label).unwrap_or_else(|| panic!("{label:?} on screen")).left_bottom();
        self.press_at(under + egui::vec2(60.0, 18.0), 1.0);
    }

    fn switch(&mut self, name: &str) {
        let at = self.control(name);
        self.press_at(at, 1.0);
    }

    /// The changes asked of the server since the last time.
    fn asked(&mut self) -> Vec<(u64, talk::RoomRule)> {
        self.frame_after(0.05, vec![]);
        let jobs = std::mem::take(&mut *self.jobs.borrow_mut());
        let rule = |j| if let Job::Talk { job: talk::Job::Rule { ask, rule, .. } } = j { Some((ask, rule)) } else { None };
        jobs.into_iter().filter_map(rule).collect()
    }

    fn one(&mut self) -> (u64, talk::RoomRule) {
        let mut all = self.asked();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    fn answer(&mut self, ask: u64, result: Result<TalkRoom, RuleError>) {
        let result = result.map(Box::new);
        self.a.session.apply(talk_event(talk::Event::RuleDone { account: "sample".into(), room: "r1".into(), ask, result }));
    }

    fn room(&self) -> TalkRoom {
        self.a.session.talk_chats.room(&r1()).cloned().expect("listed")
    }

    fn form(&mut self) -> &mut RulesForm {
        match &mut self.a.ui.dialog {
            Some(Dialog::TalkRules(f)) => f,
            other => panic!("the window is there: {other:?}"),
        }
    }

    fn press(&mut self, k: Key) {
        self.frame_after(0.05, vec![key(k, Modifiers::NONE)]);
        self.frame_after(0.05, vec![]);
    }
}

impl Drop for Win {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_menu_offers_it_to_who_moderates() {
    let (a, dir, _) = capable("talk-rules-offered");
    assert!(menu(&a).contains(&ChatActionId::Settings) && menu(&a).contains(&ChatActionId::Rename));
    assert!(rules::open(&a.session, &r1()).is_some());
    assert!(rules::open(&a.session, &row_id("sample", "r2")).is_none(), "the user is only in it");
    let _ = std::fs::remove_dir_all(dir);
}

/// How long messages last is the first line, with what it is set to: nothing to look for.
#[test]
fn how_long_messages_last_is_seen_first() {
    let mut w = Win::of("talk-rules-first", |r| r.expire_after = 86_400);
    let seen = w.texts();
    let top = |text: &str| rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}")).top();
    let title = top("Settings of “Agenda”");
    let first = top(EXPIRE);
    assert!(title < first && first - title < 60.0, "right under the title");
    assert!((top("1 day") - first).abs() < 8.0, "what it is, on its line");
    let others = [
        "Name",
        "Description",
        GUESTS,
        "Open to",
        "Read-only: no one can write or call",
        "Waiting room: only moderators come in",
        "Who can write @all",
    ];
    assert!(others.iter().all(|o| top(o) > first), "{seen:?}");
    // Every line is in sight at once, and what the conversation hasn't isn't there.
    assert!(others.iter().all(|o| top(o) < 740.0));
    assert!(rect_of(&seen, "Password: none").is_none() && rect_of(&seen, "Password: set").is_none());
}

#[test]
fn a_choice_is_asked_at_a_click_and_shown_once_agreed() {
    let mut w = Win::of("talk-rules-choice", |_| {});
    w.click_on("Never");
    w.click_on("1 week");
    let (ask, rule) = w.one();
    assert_eq!(rule, talk::RoomRule::Expire(604_800));
    assert!(w.sees("Never") && !w.sees("1 week"), "not before the server says so");
    // Meanwhile the other lines wait: a click on one asks nothing.
    w.switch("Read-only: no one can write or call");
    assert!(w.asked().is_empty());
    let now = TalkRoom { expire_after: 604_800, ..w.room() };
    w.answer(ask, Ok(now));
    assert!(w.sees("1 week") && !w.sees("Never"));

    for (list, pick, rule) in [
        ("Participants only", "Users of this server", talk::RoomRule::OpenTo(OpenTo::Users)),
        ("Everyone", "Moderators only", talk::RoomRule::MentionAll(talk::MentionAll::Moderators)),
    ] {
        w.click_on(list);
        assert!(!w.sees("Users of this server and guest accounts"), "nothing says whether there are any");
        w.click_on(pick);
        let (ask, asked) = w.one();
        assert_eq!(asked, rule);
        let same = w.room();
        w.answer(ask, Ok(same));
    }
    w.switch("Read-only: no one can write or call");
    assert_eq!(w.one().1, talk::RoomRule::ReadOnly(true));
}

/// Refused, it is said under its own line, and what was there stays.
#[test]
fn a_refusal_is_said_on_its_line() {
    let mut w = Win::of("talk-rules-refusal", |_| {});
    w.switch("Read-only: no one can write or call");
    let (ask, _) = w.one();
    w.answer(ask, Err(RuleError::Forced));
    let seen = w.texts();
    let top = |text: &str| rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}")).top();
    let said = top("Set by the server's administrator");
    assert!(said > top("Read-only: no one can write or call") && said < top("Waiting room: only moderators come in"));
    assert!(!w.room().read_only);
    // Refused before it went (no network): on its line too.
    w.a.session.apply(talk_event(talk::Event::Status { account: "sample".into(), status: teams::Status::Offline }));
    w.switch("Waiting room: only moderators come in");
    assert!(w.asked().is_empty());
    let seen = w.texts();
    let top = |text: &str| rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}")).top();
    let said = top("Nextcloud can't be reached right now");
    assert!(said > top("Waiting room: only moderators come in") && said < top("Who can write @all"));
}

/// Guests are let in after a question only; a double click on the switch isn't a yes, Esc is a no.
#[test]
fn guests_are_let_in_after_a_question() {
    const WARNING: &str = "Anyone with the link will be able to join, with no account.";
    let mut w = Win::of("talk-rules-guests", |_| {});
    w.switch(GUESTS);
    assert!(w.asked().is_empty() && w.sees(WARNING));
    w.press(Key::Escape);
    assert!(!w.sees(WARNING) && w.sees(EXPIRE) && w.asked().is_empty(), "back to the lines");
    // Its yes as it appears isn't taken.
    let yes = {
        w.switch(GUESTS);
        w.texts();
        w.control("Open to guests")
    };
    w.press(Key::Escape);
    w.form().opening = true;
    w.frame_after(0.01, vec![]);
    w.press_at(yes, 0.05);
    assert!(w.asked().is_empty());
    w.settle();
    let at = w.control("Open to guests");
    w.press_at(at, 1.0);
    let (ask, rule) = w.one();
    assert_eq!(rule, talk::RoomRule::Guests { on: true, password: None });
    assert!(!w.sees(WARNING) && w.room().kind == ChatKind::Group, "nothing is shown open yet");
    let open = TalkRoom { kind: ChatKind::Public, ..w.room() };
    w.answer(ask, Ok(open));
    assert!(w.sees("Password: none"));
    // Closed at a click.
    w.switch(GUESTS);
    assert_eq!(w.one().1, talk::RoomRule::Guests { on: false, password: None });
}

/// A password is typed, sent, and left in no field, no memory of the window's, whatever comes back.
#[test]
fn a_password_stays_nowhere() {
    let mut w = Win::of("talk-rules-password", |_| {});
    let mut caps = w.a.session.nextcloud.accounts.get("sample").and_then(|n| n.caps.clone()).expect("checked");
    caps.force_passwords = true;
    w.a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
    w.switch(GUESTS);
    assert!(w.sees("This server wants a password here"));
    let yes = w.control("Open to guests");
    w.press_at(yes, 1.0);
    assert!(w.asked().is_empty(), "not without one");
    w.click_in_box("Password");
    w.frame_after(0.05, vec![Event::Text(SECRET.into())]);
    assert!(!w.texts().iter().any(|(t, _)| t.contains(SECRET)), "typed as dots");
    let yes = w.control("Open to guests");
    w.press_at(yes, 1.0);
    let (ask, rule) = w.one();
    assert_eq!(rule, talk::RoomRule::Guests { on: true, password: Some(SECRET.into()) });
    assert!(w.form().password.is_none() && !format!("{:?}", w.form()).contains(SECRET));
    w.answer(ask, Err(RuleError::PasswordRefused { words: "Ten characters at least".into() }));
    assert!(w.sees("The server refused this password: “Ten characters at least”"));
    assert!(w.room().kind == ChatKind::Group && w.form().password.is_none());

    // On its own line, once guests can join: changed, never taken off where the server wants one.
    let open = TalkRoom { kind: ChatKind::Public, has_password: true, ..w.room() };
    rooms(&mut w.a, "sample", vec![open], vec![]);
    assert!(w.sees("Password: set") && !w.sees("Take off"));
    w.click_on("Change…");
    w.settle();
    w.frame_after(0.05, vec![Event::Text(SECRET.into())]);
    w.click_on("Set");
    assert_eq!(w.one().1, talk::RoomRule::Password(Some(SECRET.into())));
    assert!(w.form().password.is_none());
}

/// The longest a password can be, in letters of four bytes, is typed where it was from the first: a
/// buffer that grew would leave what was typed behind it.
#[test]
fn the_longest_password_is_typed_without_being_moved() {
    let longest = "\u{1D49C}".repeat(talk::ROOM_PASSWORD);
    let mut w = Win::of("talk-rules-password-long", |_| {});
    let typed = |w: &mut Win| {
        let place = |w: &mut Win| w.form().password.as_ref().map(|p| (p.0.as_ptr(), p.0.capacity())).expect("asked");
        let before = place(w);
        w.frame_after(0.05, vec![Event::Text(longest.clone())]);
        assert_eq!(w.form().password.as_ref().unwrap().0.len(), longest.len());
        assert_eq!(place(w), before);
    };
    w.switch(GUESTS);
    w.settle();
    typed(&mut w);
    w.press(Key::Escape);
    let open = TalkRoom { kind: ChatKind::Public, has_password: true, ..w.room() };
    rooms(&mut w.a, "sample", vec![open], vec![]);
    w.click_on("Change…");
    w.settle();
    typed(&mut w);
}

#[test]
fn a_password_is_taken_off_where_it_can_be() {
    let mut w = Win::of("talk-rules-off", |r| (r.kind, r.has_password) = (ChatKind::Public, true));
    w.click_on("Take off");
    assert_eq!(w.one().1, talk::RoomRule::Password(None));
}

/// The waiting room, until it is taken off or a time to come.
#[test]
fn the_waiting_room_ends_at_a_time_to_come() {
    let mut w = Win::of("talk-rules-lobby", |_| {});
    w.switch("Waiting room: only moderators come in");
    let (ask, rule) = w.one();
    assert_eq!(rule, talk::RoomRule::Lobby { on: true, until: 0 });
    let on = TalkRoom { lobby: true, ..w.room() };
    w.answer(ask, Ok(on));
    assert!(w.sees("until it is taken off"));
    w.click_on("Change…");
    w.settle();
    w.form().until = Some(("2020-01-01".into(), "08:00".into()));
    assert!(w.sees("Pick a time in the future."));
    w.click_on("Set");
    assert!(w.asked().is_empty(), "a time that is past isn't asked");
    w.form().until = Some(("2027-03-01".into(), "08h30".into()));
    w.click_on("Set");
    let (ask, rule) = w.one();
    let clock = w.a.session.clock;
    let at = clock.utc(quatrelle_engine::model::dates::days_from_civil(2027, 3, 1) * 86_400 + (8 * 60 + 30) * 60);
    assert_eq!(rule, talk::RoomRule::Lobby { on: true, until: at });
    let ends = TalkRoom { lobby: true, lobby_until: at, ..w.room() };
    w.answer(ask, Ok(ends));
    assert!(w.texts().iter().any(|(t, _)| t.starts_with("until ") && t.contains("2027")), "{:?}", w.texts());
    // Esc lets go of what is typed first, then closes.
    w.click_on("Change…");
    w.press(Key::Escape);
    assert!(w.form().until.is_none());
    w.press(Key::Escape);
    assert!(w.a.ui.dialog.is_none());
}

/// The name and the description are changed from here as from their menu.
#[test]
fn the_name_is_changed_here_too() {
    let mut w = Win::of("talk-rules-name", |_| {});
    w.click_in_box("Name");
    w.press(Key::End);
    w.frame_after(0.05, vec![Event::Text(" 2027".into())]);
    w.press(Key::Enter);
    let jobs: Vec<Job> = w.jobs.borrow().clone();
    let named = |j: &Job| matches!(j, Job::Talk { job: talk::Job::Setting { setting: teams::ChatSetting::Name(n), .. } } if n == "Agenda 2027");
    assert!(jobs.iter().any(named), "{jobs:?}");
    assert!(w.sees("Settings of “Agenda 2027”"));
}

/// What can't be changed says why; a right lost while it is open greys everything.
#[test]
fn what_is_fixed_says_why() {
    let mut w = Win::of("talk-rules-fixed", |r| (r.attributes, r.bound) = (2, Some(talk::Bound::Event)));
    assert!(w.sees("Its name follows the calendar") && w.sees("Kept as it is: this conversation is protected"));
    w.switch(GUESTS);
    assert!(w.asked().is_empty() && !w.form().opening);
    let user = TalkRoom { participant_type: 3, ..w.room() };
    rooms(&mut w.a, "sample", vec![user], vec![]);
    let seen = w.texts();
    assert_eq!(seen.iter().filter(|(t, _)| t == "Only a moderator can change this").count(), 1, "said once: {seen:?}");
    w.switch("Read-only: no one can write or call");
    assert!(w.asked().is_empty());
    // The conversation gone, nothing is left to change.
    w.a.session.apply(talk_event(talk::Event::Gone { account: "sample".into(), room: "r1".into() }));
    assert!(w.sees("This conversation is no longer there") && !w.sees(EXPIRE));
}

/// A conversation of two only says how long its messages last.
#[test]
fn a_conversation_of_two_has_one_line() {
    let mut w = Win::of("talk-rules-two", |r| r.kind = ChatKind::OneOnOne);
    assert!(w.sees(EXPIRE));
    for no in ["Name", GUESTS, "Open to", "Read-only: no one can write or call", "Who can write @all"] {
        assert!(!w.sees(no), "{no}");
    }
}

/// Painted into `QUATRELLE_FRAME_PNG` when set: in every look, nothing runs out of the window.
#[test]
fn the_window_light_dark_and_arabic() {
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let (mut a, dir, _) = capable("talk-rules-frame");
    // The refusal last: it stays on its line.
    for (name, lang, dark) in [
        ("light", "fr", false),
        ("dark", "fr", true),
        ("question", "fr", false),
        ("german", "de", false),
        ("arabic", "ar", false),
        ("refused", "en", true),
    ] {
        (a.ui.dark, a.ui.language) = (Some(dark), lang.into());
        let kind = if name == "question" { ChatKind::Group } else { ChatKind::Public };
        let r = TalkRoom {
            participant_type: 1,
            kind,
            has_password: true,
            lobby: true,
            lobby_until: NOW + 86_400,
            expire_after: 604_800,
            description: "Le devis, les photos et les dates du chantier.".into(),
            ..room("r1", "Chantier Nord", 300)
        };
        rooms(&mut a, "sample", vec![r, room("r2", "Budget", 200)], vec![]);
        let (ctx, mut tex) = (egui::Context::default(), Textures::default());
        if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").filter(|_| lang == "ar").and_then(|p| std::fs::read(p).ok()) {
            crate::theme::install_fonts_with(&ctx, None, None, Vec::new(), Some(font));
            a.ui.fonts_ready = true;
        }
        let window = rules::open(&a.session, &r1()).expect("the window");
        a.act(window);
        for _ in 0..3 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        if let Some(Dialog::TalkRules(f)) = a.ui.dialog.as_mut() {
            f.opening = name == "question";
        }
        if name == "refused" {
            let asked = a.session.run("talk.configure", &json!({"chat": r1(), "expiration": 3_600})).expect("asked");
            let (ask, result) = (asked["ask"].as_u64().expect("an ask"), Err(RuleError::Forced));
            a.session.apply(talk_event(talk::Event::RuleDone { account: "sample".into(), room: "r1".into(), ask, result }));
        }
        for _ in 0..30 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-a5-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let seen = texts_of(&shapes);
        assert!(seen.iter().any(|(t, r)| t.contains("Chantier Nord") && r.left() > 300.0), "{name}: {seen:?}");
        a.ui.fonts_ready = false;
    }
    crate::i18n::set_current(Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn how_long_messages_last_is_said_in_words() {
    for (secs, said) in [
        (0, "Never"),
        (3_600, "1 hour"),
        (28_800, "8 hours"),
        (86_400, "1 day"),
        (604_800, "1 week"),
        (2_419_200, "4 weeks"),
        (259_200, "3 days"),
        (7_200, "2 hours"),
        (90, "2 minutes"),
    ] {
        assert_eq!(rules::lasting(secs), said, "{secs}");
    }
}

/// Every sentence the model has for what Talk refuses is said as it is, in the language shown, and
/// the only words of a server's are those about a password, between quotes.
#[test]
fn every_refusal_is_said_in_the_language_shown() {
    let french = Lang::from_code("fr").unwrap();
    crate::i18n::set_current(french);
    for why in PARCEL_SAID.into_iter().chain(LATER_SAID).chain(RULE_SAID).chain(ENTER_SAID).filter(|w| *w != RULE_PASSWORD_REFUSED) {
        assert_ne!(why_text(why), why, "{why}");
        assert_ne!(why_text(why), why_text("anything else"), "{why}");
    }
    for why in PARCEL_SAID {
        assert_eq!(file_why_text(why), why_text(why), "{why}");
    }
    let refused = |words: &str| rule_text(&RuleError::PasswordRefused { words: words.into() });
    assert_eq!(refused("Trop court"), "Le serveur a refusé ce mot de passe\u{a0}: «\u{a0}Trop court\u{a0}»");
    assert_eq!(refused(""), rule_text(&RuleError::Refused { status: 400 }), "without a word of the server's");
    assert_ne!(why_text(RULE_PASSWORD_REFUSED), crate::i18n::t(RULE_PASSWORD_REFUSED), "never with its place left empty");
    crate::i18n::set_current(Lang::EN);
}
