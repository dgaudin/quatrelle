// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: who voted for what in a poll, where its server says it: their names under each answer
//! of the card, and the window with all of them.

use egui::accesskit::Role;
use quatrelle_engine::model::pim::talk::{POLL_GONE, POLL_NAMES};

use super::*;

/// [`voted`], ended.
fn ended() -> TalkPoll {
    TalkPoll { closed: true, ..voted() }
}

/// `n` people who chose Tuesday, called `P 0`, `P 1`…
fn people(n: usize) -> Vec<(u32, Sender)> {
    (0..n).map(|i| (1, person(&format!("p{i}"), &format!("P {i}")))).collect()
}

/// Those who voted in the pictures, for the first answer and the second; in `arabic`, some by
/// Arabic names.
pub(super) fn crowd(arabic: bool) -> Vec<(u32, Sender)> {
    let first = ["Bruno Modèle", "Chloé Essai", "Dario Fittizio", "Élise Fictive"];
    let mut second = vec!["Farid Exemple", "Greta Muster", "Hugo Modèle", "Inés Ejemplo", "Jonas Beispiel", "Karin Voorbeeld", "Léo Fictif"];
    if arabic {
        second.splice(0..2, ["ليلى مثال", "سامي نموذج"]);
    }
    let people = first.iter().map(|n| (0, *n)).chain(second.into_iter().map(|n| (1, n)));
    let mut all: Vec<_> = people.map(|(n, name)| (n, person(&name.to_lowercase().replace(' ', "."), name))).collect();
    all.insert(5, (1, person("ana", "Ana Exemple")));
    all.insert(8, (1, Sender::Guest { id: "g".into(), name: "Zoé".into() }));
    all
}

#[track_caller]
fn at(seen: &[(String, egui::Rect)], text: &str) -> egui::Rect {
    rect_of(seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}"))
}

/// The names are under the answer they chose, the user first and as "You", a guest marked as one,
/// those who aren't named counted; nothing is hidden behind a hover.
#[test]
fn who_voted_is_named_under_each_answer() {
    let mut s = Seen::new("talk-poll-names", Some(ended()));
    let seen = s.settle();
    let (monday, tuesday) = (at(&seen, "Bruno Modèle and 1 other"), at(&seen, "You, Zoé (guest) and 3 others"));
    assert!(monday.top() > at(&seen, "Monday").bottom() && monday.bottom() < at(&seen, "Tuesday").top(), "{seen:?}");
    assert!(tuesday.top() > at(&seen, "Tuesday").bottom() && tuesday.bottom() < at(&seen, "Friday").top(), "{seen:?}");
    // Each of those who voted is named: nobody is counted.
    s.known(Some(TalkPoll { votes: Some(vec![1, 2, 0]), voters: Some(3), ..ended() }));
    assert!(s.shows("Bruno Modèle") && s.shows("You, Zoé (guest)"));
    // The user's vote is theirs where the server's names leave it out, and a name said twice of
    // them isn't somebody else's.
    let twice = vec![(1, person("ANA", "Somebody")), (1, person("bob", "Bruno Modèle"))];
    s.known(Some(TalkPoll { votes: Some(vec![0, 2, 0]), details: twice, ..ended() }));
    assert!(s.shows("You, Bruno Modèle"));
    s.known(Some(TalkPoll { votes: Some(vec![0, 2, 0]), details: vec![(1, person("bob", "Bruno Modèle"))], ..ended() }));
    assert!(s.shows("You, Bruno Modèle"));
}

/// However many they are and whatever they are called, the names take one line of the card, which
/// stays as wide as without them.
#[test]
fn the_names_never_widen_the_card() {
    let mut s = Seen::new("talk-poll-names-wide", None);
    let long = |n: u32, i: usize| (n, person(&format!("l{i}"), &format!("\u{202E}Maximilienne\n-Alexandrine {}", "Exemple-Modèle ".repeat(9))));
    let many = || people(300).into_iter().chain((0..3).map(|i| long(0, i))).chain([long(2, 9)]).collect();
    for width in [760.0, 400.0, 330.0] {
        s.size.x = width;
        let base = TalkPoll { votes: Some(vec![3, 300, 1]), voters: Some(304), mine: vec![], closed: true, ..day() };
        s.known(Some(base.clone()));
        let bare = s.settle();
        s.known(Some(TalkPoll { details: many(), ..base }));
        let seen = s.settle();
        for text in ["Monday", "300", "99%"] {
            assert_eq!(at(&seen, text).x_range(), at(&bare, text).x_range(), "{text:?} in {width}");
        }
        let names: Vec<_> = seen.iter().filter(|(t, _)| t.starts_with("P 0") || t.starts_with("Maxi")).collect();
        assert_eq!(names.len(), 3, "{seen:?}");
        for (t, r) in &names {
            assert!(r.left() >= at(&seen, "Monday").left() - 0.5 && r.right() <= at(&seen, "99%").right() + 0.5, "{t:?} at {r:?} in {width}");
            assert!(r.height() < 20.0 && !t.contains('\u{202E}'), "{t:?} on one line: {r:?}");
        }
        assert!(names[0].0.ends_with("… and 2 others") && names[2].0.ends_with('…'), "{names:?}");
        let (first, rest) = names[1].0.split_once(" and ").unwrap();
        let left: usize = rest.trim_end_matches(" others").parse().unwrap();
        assert_eq!(first.split(", ").count() + left, 300, "each is named or counted: {names:?}");
    }
}

/// An anonymous poll, one whose names are still to come, one nobody voted in: nothing is said of
/// names, nor promised.
#[test]
fn without_names_nothing_is_said_of_them() {
    let mut s = Seen::new("talk-poll-nameless", None);
    let bare = |p: TalkPoll| TalkPoll { details: vec![], ..p };
    for poll in [day(), bare(voted()), bare(ended()), TalkPoll { anonymous: true, ..bare(ended()) }] {
        s.known(Some(poll));
        let seen = s.settle();
        assert!(at(&seen, "Tuesday").is_positive());
        assert!(!seen.iter().any(|(t, _)| t == "Who voted" || t.contains("other") || t.contains("You")), "{seen:?}");
    }
}

/// "Who voted" opens the window of this poll, for anyone and also where one still votes, but not
/// in the place of a vote being changed.
#[test]
fn the_button_opens_the_window() {
    let mut s = Seen::new("talk-poll-who", Some(ended()));
    rooms(&mut s.a, "sample", vec![TalkRoom { participant_type: 3, ..moderated() }], vec![]);
    let wanted = [VotersForm { chat: row_id("sample", "r1"), poll: 7 }];
    s.click("Who voted");
    assert_eq!(std::mem::take(&mut s.voters), wanted);
    s.known(Some(TalkPoll { mine: vec![], ..voted() }));
    assert!(s.shows("Vote"));
    s.click("Who voted");
    assert_eq!(std::mem::take(&mut s.voters), wanted);
    s.known(Some(voted()));
    s.click("Who voted");
    assert_eq!(s.voters, wanted);
    s.click("Change my vote");
    assert!(!s.shows("Who voted"));
    assert!(s.acts.iter().all(|(id, _)| id == "talk.poll"), "nothing is asked: {:?}", s.acts);
}

/// In words that take more room than the card has, the buttons go on as many rows as they need,
/// all of them on the card.
#[test]
fn the_buttons_stay_on_the_card() {
    let mut s = Seen::new("talk-poll-buttons", Some(voted()));
    crate::i18n::set_current(crate::i18n::Lang::from_code("fr").unwrap());
    let seen = s.settle();
    let [change, who, end] = ["Changer mon vote", "Qui a voté", "Clore le sondage"].map(|t| at(&seen, t));
    let share = seen.iter().find(|(t, _)| t.starts_with("71")).expect("a share").1;
    let (left, right) = (at(&seen, "Monday").left(), share.right());
    crate::i18n::set_current(crate::i18n::Lang::EN);
    for r in [change, who, end] {
        assert!(r.left() > left && r.right() < right, "{seen:?}");
    }
    assert!((change.center().y - who.center().y).abs() < 2.0 && who.left() > change.right() && end.top() > who.bottom(), "{seen:?}");
}

/// The window drawn alone.
struct Window {
    s: Seen,
    ctx: egui::Context,
    form: VotersForm,
    time: f64,
    nodes: Vec<(Role, String)>,
}

impl Window {
    fn new(name: &str, poll: TalkPoll) -> Window {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let form = VotersForm { chat: row_id("sample", "r1"), poll: 7 };
        Window { s: Seen::new(name, Some(poll)), ctx, form, time: 0.0, nodes: vec![] }
    }

    /// A frame: whether it stays open, and its texts in sight.
    fn frame(&mut self, events: Vec<Event>) -> (bool, Vec<(String, egui::Rect)>) {
        self.time += 0.05;
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 700.0)));
        let input = RawInput { screen_rect, time: Some(self.time), events, ..Default::default() };
        let (t, mut stays) = (self.s.a.ui.tokens, true);
        let mut out = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| stays = poll_voters::draw(ui, &self.form, &self.s.a.session, &t));
        });
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        self.nodes = nodes.iter().map(|(_, n)| (n.role(), n.label().or(n.value()).unwrap_or_default().to_string())).collect();
        let mut shapes = Vec::new();
        for s in out.shapes {
            let clip = s.clip_rect;
            let mut these = Vec::new();
            flat(s.shape, &mut these);
            shapes.extend(these.into_iter().filter(|s| s.visual_bounding_rect().intersects(clip)));
        }
        (stays, texts_of(&shapes))
    }

    fn key(&mut self, key: Key) -> Vec<(String, egui::Rect)> {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        for _ in 0..3 {
            self.frame(vec![]);
        }
        self.frame(vec![]).1
    }

    fn seen(&mut self) -> Vec<(String, egui::Rect)> {
        self.frame(vec![]);
        self.frame(vec![]).1
    }
}

/// Each answer with how many chose it, then a line for each of those who did, the user first, with
/// their initials; those the server doesn't name, counted. A screen reader has it all.
#[test]
fn the_window_lists_who_voted_for_each_answer() {
    let mut w = Window::new("talk-voters", ended());
    let seen = w.seen();
    let order = ["Who voted", "Which day for the roof?", "Monday", "Bruno Modèle", "1 other", "Tuesday", "You", "Zoé (guest)", "3 others", "Friday"];
    let tops: Vec<f32> = order.iter().map(|t| at(&seen, t).top()).collect();
    assert!(tops.is_sorted_by(|a, b| a < b), "{seen:?}");
    for (answer, votes) in [("Monday", "2 votes"), ("Tuesday", "5 votes"), ("Friday", "0 votes")] {
        assert!((at(&seen, answer).center().y - at(&seen, votes).center().y).abs() < 4.0, "{seen:?}");
    }
    for (initials, name) in [("BM", "Bruno Modèle"), ("AE", "You"), ("Z", "Zoé (guest)")] {
        assert!((at(&seen, initials).center().y - at(&seen, name).center().y).abs() < 4.0, "{initials} beside {name}");
    }
    for (role, text) in [
        (Role::Heading, "Monday, 2 votes"),
        (Role::Heading, "Tuesday, 5 votes"),
        (Role::Label, "You"),
        (Role::Label, "Zoé (guest)"),
        (Role::Label, "3 others"),
        (Role::Button, "Close"),
    ] {
        assert!(w.nodes.iter().any(|(r, t)| *r == role && t == text), "{role:?} {text:?} in {:?}", w.nodes);
    }
    // Tab goes from line to line.
    w.key(Key::Tab);
    let focus = w.ctx.memory(|m| m.focused());
    w.key(Key::Tab);
    assert!(focus.is_some() && w.ctx.memory(|m| m.focused()) != focus);
    w.s.known(Some(TalkPoll { votes: Some(vec![1, 0, 0]), mine: vec![], details: vec![(0, person("bob", ""))], ..ended() }));
    let seen = w.seen();
    assert!(rect_of(&seen, "1 vote").is_some() && rect_of(&seen, "bob").is_some(), "someone without a name has their id: {seen:?}");
}

/// Thousands of voters: only the lines in sight are drawn, and the keyboard goes to the last.
#[test]
fn a_window_of_thousands_draws_what_is_in_sight() {
    let poll = TalkPoll { votes: Some(vec![0, POLL_NAMES as u32, 0]), voters: None, mine: vec![], details: people(POLL_NAMES), ..ended() };
    let mut w = Window::new("talk-voters-many", poll);
    let seen = w.seen();
    let drawn = |w: &Window| w.nodes.iter().filter(|(_, t)| t.starts_with("P ")).count();
    assert!(rect_of(&seen, "P 0").is_some() && (3..40).contains(&drawn(&w)), "{}", drawn(&w));
    assert!(rect_of(&seen, "Close").is_some(), "in sight under the list");
    let below = w.key(Key::PageDown);
    assert!(rect_of(&below, "P 0").is_none() && rect_of(&below, "P 14").is_some(), "{below:?}");
    let last = w.key(Key::End);
    assert!(rect_of(&last, &format!("P {}", POLL_NAMES - 1)).is_some() && rect_of(&last, "Friday").is_some(), "{last:?}");
    assert!(drawn(&w) < 40);
    assert!(rect_of(&w.key(Key::Home), "P 0").is_some());
}

/// A poll no longer there, or another conversation's of the same number: said, never another
/// poll's names. A stranger's texts are on one line, without what could turn it around.
#[test]
fn the_window_shows_this_poll_or_says_it_is_gone() {
    let hostile = "\u{202E}\u{2066}Z\n\u{7}".to_string() + &"W".repeat(400);
    let options = vec![hostile.clone(), "Tuesday".into()];
    let mut w =
        Window::new("talk-voters-gone", TalkPoll { question: hostile.clone(), options, details: vec![(0, person("z", &hostile))], ..ended() });
    let seen = w.seen();
    for (t, r) in seen.iter().filter(|(t, _)| t.contains("WWW")) {
        assert!(!t.contains(['\u{202E}', '\u{2066}', '\u{7}']) && r.right() <= 760.0, "{t:?} at {r:?}");
    }
    assert_eq!(seen.iter().filter(|(t, _)| t.contains("WWW")).count(), 3, "{seen:?}");
    w.s.known(None);
    assert!(rect_of(&w.seen(), POLL_GONE).is_some());
    w.s.known(Some(ended()));
    assert!(rect_of(&w.seen(), "Monday").is_some());
    w.form.chat = row_id("sample", "r2");
    let seen = w.seen();
    assert!(rect_of(&seen, POLL_GONE).is_some() && rect_of(&seen, "Monday").is_none(), "{seen:?}");
}

/// Escape, Enter, Close and a click beside it put it away.
#[test]
fn the_window_is_put_away() {
    let mut s = Seen::new("talk-voters-away", Some(ended()));
    let (ctx, size) = (egui::Context::default(), egui::vec2(1280.0, 800.0));
    let form = VotersForm { chat: row_id("sample", "r1"), poll: 7 };
    let a = &mut s.a;
    for way in ["escape", "enter", "close", "beside"] {
        a.ui.dialog = Some(Dialog::TalkVoters(form.clone()));
        let close = settled_text_at(&ctx, a, "Close", size).expect("Close");
        assert!(a.ui.dialog.is_some());
        match way {
            "escape" => frame_sized(&ctx, a, vec![key(Key::Escape, Modifiers::NONE)], size),
            "enter" => frame_sized(&ctx, a, vec![key(Key::Enter, Modifiers::NONE)], size),
            "close" => click_at(&ctx, a, close, 1, size),
            _ => click_at(&ctx, a, egui::pos2(20.0, 400.0), 1, size),
        }
        frame_sized(&ctx, a, vec![], size);
        assert!(a.ui.dialog.is_none(), "{way}");
    }
}
