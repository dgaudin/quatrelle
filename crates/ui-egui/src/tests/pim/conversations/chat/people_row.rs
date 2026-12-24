// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: "To:" by itself (`panes/conversations/people_row.rs`), over a directory of another
//! kind than Teams': what it lists has a tag of its own and a key that isn't a person's id.

use super::*;
use crate::conversations::people_row::{Answer, Found, PeopleRow};

/// What a directory of people and groups gives.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    kind: &'static str,
    id: &'static str,
    name: &'static str,
    detail: &'static str,
}

impl From<&Entry> for Found {
    fn from(e: &Entry) -> Found {
        let tag = (e.kind == "group").then_some("Group");
        Found { key: format!("{}:{}", e.kind, e.id), name: e.name.into(), detail: e.detail.into(), tag, note: None }
    }
}

const PERSON: Entry = Entry { kind: "user", id: "studio", name: "Studio Exemple", detail: "studio" };
const GROUP: Entry = Entry { kind: "group", id: "studio", name: "Studio", detail: "12 people" };

/// "To:" and its list alone in a window: what the directory has, and the clock (in seconds).
struct Row {
    ctx: egui::Context,
    time: f64,
    row: PeopleRow<Entry>,
    /// The text last looked up, and what it gave (none while it's waited for).
    looked: Option<(String, Option<Vec<Entry>>)>,
}

impl Row {
    /// A frame `after` seconds after the last, given `events`: the texts asked to be looked up, and
    /// those drawn.
    fn frame(&mut self, after: f64, events: Vec<Event>) -> (Vec<String>, Vec<(String, egui::Rect)>) {
        self.time += after;
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 400.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (id, t) = (egui::Id::unique("people-row-test"), crate::theme::Tokens::light());
        let (row, looked) = (&mut self.row, &self.looked);
        let mut asked = Vec::new();
        let mut out = self.ctx.run_ui(input, |ui| {
            let answer = looked.as_ref().map(|(query, people)| Answer {
                query,
                people: people.as_deref().unwrap_or_default(),
                waiting: people.is_none(),
                failed: false,
            });
            asked.extend(row.line(id, answer.as_ref(), ui, &t));
            asked.extend(row.list(id, answer.as_ref(), ui, &t));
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
        if let Some(query) = asked.last() {
            self.looked = Some((query.clone(), None));
        }
        (asked, texts_of(&shapes))
    }

    /// `k` pressed, then a frame more: as [`Row::frame`], the texts drawn at the second.
    fn press(&mut self, k: Key) -> (Vec<String>, Vec<(String, egui::Rect)>) {
        let mut asked = self.frame(0.02, vec![key(k, Modifiers::NONE)]).0;
        let (more, texts) = self.frame(0.02, vec![]);
        asked.extend(more);
        (asked, texts)
    }
}

/// A text typed is looked up once, after the pause; ↓ and Enter pick the second found, a group
/// whose id is a person's too: its chip has its tag before its name, the field is emptied and the
/// people found are to be forgotten; it's listed no more, the person still is. Backspace in the
/// empty field takes the chip away.
#[test]
fn a_tagged_chip_is_picked_and_taken_away_from_the_keyboard() {
    let mut row = PeopleRow::default();
    row.focus = true;
    let mut w = Row { ctx: egui::Context::default(), time: 100.0, row, looked: None };
    w.frame(0.02, vec![]);
    assert_eq!(w.frame(0.02, vec![Event::Text("stu".into())]).0, Vec::<String>::new());
    assert_eq!(w.frame(0.2, vec![]).0, Vec::<String>::new(), "not before the pause is over");
    assert_eq!(w.frame(0.2, vec![]).0, ["stu"]);
    let (asked, texts) = w.frame(0.4, vec![]);
    assert!(asked.is_empty() && has_text(&texts, "Searching…"), "once, then waited for: {asked:?} {texts:?}");

    let found = Some(("stu".to_string(), Some(vec![PERSON, GROUP])));
    w.looked = found.clone();
    let texts = w.frame(0.02, vec![]).1;
    for drawn in ["Studio Exemple", "studio", "Group", "Studio", "12 people"] {
        assert!(has_text(&texts, drawn), "{drawn} listed: {texts:?}");
    }
    assert!(w.press(Key::ArrowDown).0.is_empty());
    assert_eq!(w.row.chosen, 1);
    let (asked, texts) = w.press(Key::Enter);
    assert_eq!(asked, [""], "the people found to be forgotten");
    assert_eq!((w.row.picked.as_slice(), w.row.to.as_str(), w.row.chosen), ([GROUP].as_slice(), "", 0));
    let (tag, name) = (rect_of(&texts, |t| t == "Group").expect("the tag"), rect_of(&texts, |t| t == "Studio").expect("the name"));
    assert!(tag.right() < name.left() && tag.y_range().contains(name.center().y), "the tag before the name: {tag:?} {name:?}");
    assert!(!has_text(&texts, "12 people"), "the chip has no detail, and nothing is listed: {texts:?}");

    // Typed again (the keyboard stayed in the field): the group picked is left out, not the person.
    w.frame(0.02, vec![Event::Text("stu".into())]);
    w.looked = found;
    let texts = w.frame(0.02, vec![]).1;
    assert!(has_text(&texts, "Studio Exemple") && !has_text(&texts, "12 people"), "{texts:?}");
    for left in ["st", "s", ""] {
        w.press(Key::Backspace);
        assert_eq!((w.row.to.as_str(), w.row.picked.len()), (left, 1), "the text's first");
    }
    let texts = w.press(Key::Backspace).1;
    assert!(w.row.picked.is_empty() && !has_text(&texts, "Group"), "then the chip: {texts:?}");
}

/// An answer that was there and is no more (forgotten with the account's server, another window's in
/// its place) is looked up again, once; not at each frame, nor when none ever came.
#[test]
fn an_answer_that_went_is_looked_up_again_once() {
    let mut row = PeopleRow::default();
    row.focus = true;
    let mut w = Row { ctx: egui::Context::default(), time: 100.0, row, looked: None };
    w.frame(0.02, vec![]);
    w.frame(0.02, vec![Event::Text("stu".into())]);
    assert_eq!(w.frame(0.5, vec![]).0, ["stu"]);
    w.looked = None;
    for _ in 0..5 {
        assert!(w.frame(0.5, vec![]).0.is_empty(), "it never came");
    }
    w.looked = Some(("stu".into(), Some(vec![PERSON])));
    w.frame(0.02, vec![]);
    w.looked = Some(("another".into(), Some(vec![GROUP])));
    assert_eq!(w.frame(0.02, vec![]).0, ["stu"]);
    assert_eq!(w.looked, Some(("stu".into(), None)));
    w.looked = None;
    w.frame(0.02, vec![]);
    w.looked = None;
    for _ in 0..5 {
        assert!(w.frame(0.5, vec![]).0.is_empty(), "once");
    }
}

/// The field is beside the chips while the line has room for it, in line with their names, and
/// starts a line of its own once it hasn't.
#[test]
fn the_field_stays_beside_the_chips() {
    let mut w = Row { ctx: egui::Context::default(), time: 100.0, row: PeopleRow::default(), looked: None };
    let drawn = |w: &mut Row| {
        w.frame(0.02, vec![]);
        let texts = w.frame(0.02, vec![]).1;
        let of = |what: &str| rect_of(&texts, |t| t == what).unwrap_or_else(|| panic!("{what:?} in {texts:?}"));
        (of("Studio Exemple"), of("A name or an address"), of("To:"))
    };
    w.row.picked = vec![PERSON];
    let (chip, field, to) = drawn(&mut w);
    assert!(field.left() > chip.right() && (field.center().y - chip.center().y).abs() < 3.0, "{chip:?} {field:?}");
    assert!((to.center().y - chip.center().y).abs() < 3.0, "{chip:?} {to:?}");
    let names = ["Ana Exemple", "Bruno Modèle", "Carl Exemple", "Dora Modèle"];
    w.row.picked.extend(names.into_iter().map(|name| Entry { kind: "user", id: name, name, detail: "" }));
    let (chip, field, _) = drawn(&mut w);
    assert!(field.top() > chip.bottom() && field.left() < chip.right(), "{chip:?} {field:?}");
}
