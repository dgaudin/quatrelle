// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the people of a Talk conversation, in their window: the list as the server says it,
//! people added and left out, someone taken out after a question, a moderator made; what a
//! hostile name or role can't do; and the way in from the participants' menu. The engine's state
//! is made by hand (what it does with its commands is its own tests'). With `QUATRELLE_FRAME_PNG`
//! set to a folder, the window is painted there: light, dark, with very long names, in Arabic.

use egui::Shape;
use quatrelle_engine::model::pim::talk::{Left, MEMBERS_HIDDEN, MemberError, TalkMember, TalkPerson, TalkPick, TalkRole, TalkSource, pick_of};
use quatrelle_engine::model::pim::teams::one_line;
use quatrelle_engine::{TalkFoundPeople, TalkMembers};

use super::super::super::super::list::follow_up::{Textures, frame_with_size};
use super::*;
use crate::Action;
use crate::conversations::NewTalk;
use crate::dialogs::Dialog;
use crate::panes::talk::members::{self, Foot, MembersForm, open as asked};

/// How wide the window is, inside.
const WIDE: f32 = 556.0;
/// The user's own `participantType` in the conversation.
const MODERATOR: u8 = 2;
const USER: u8 = 3;

fn person(attendee: i64, source: TalkSource, name: &str, role: Option<TalkRole>) -> TalkMember {
    TalkMember { attendee, source, id: format!("id-{attendee}"), name: name.into(), role, me: false }
}

/// A roof's quote discussed: an owner, the user, a colleague, a guest and a group.
fn roof() -> Vec<TalkMember> {
    vec![
        person(1, TalkSource::User, "Ana Exemple", Some(TalkRole::Owner)),
        TalkMember { me: true, ..person(2, TalkSource::User, "Bruno Modèle", Some(TalkRole::Moderator)) },
        person(3, TalkSource::User, "Carl Exemple", Some(TalkRole::User)),
        person(4, TalkSource::Guest, "Eve", Some(TalkRole::Guest)),
        person(5, TalkSource::Group, "Studio", Some(TalkRole::User)),
    ]
}

/// The window alone over nothing, and the clock (in seconds): what it asks is kept, not run.
struct Win {
    a: MailApp,
    dir: std::path::PathBuf,
    ctx: egui::Context,
    time: f64,
    ran: Vec<(&'static str, serde_json::Value)>,
    /// What the engine refuses the next ask with, said in the window as the app says it.
    refuses: Option<&'static str>,
}

impl Win {
    /// The window of conversation "Roof quote", where the user has `mine`, with `people`: opened,
    /// the list asked for and come.
    fn of(name: &str, mine: u8, people: Vec<TalkMember>) -> Win {
        let (mut a, dir, _) = talk_app(name);
        rooms(&mut a, "sample", vec![TalkRoom { participant_type: mine, ..room("r1", "Roof quote", 100) }], vec![]);
        let Some(Action::Dialog(d)) = asked(&a.session, &row_id("sample", "r1")) else { panic!("no window") };
        a.ui.dialog = Some(d);
        let mut w = Win { a, dir, ctx: egui::Context::default(), time: 100.0, ran: vec![], refuses: None };
        w.frame(vec![]);
        assert_eq!(w.take_ran(), [("talk.members", json!({"chat": w.chat()}))], "the list is asked for, once");
        w.a.session.talk_chats.groups.members = Some(TalkMembers { chat: w.chat(), people, ..Default::default() });
        w.settle();
        w
    }

    fn chat(&self) -> String {
        row_id("sample", "r1")
    }

    /// A frame, `after` seconds after the last: what was drawn. The window closes as the app closes it.
    fn frame_after(&mut self, after: f64, events: Vec<Event>) -> Vec<Shape> {
        self.time += after;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        let input = RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        let (a, ran, refuses) = (&mut self.a, &mut self.ran, &mut self.refuses);
        let t = crate::theme::Tokens::light();
        let mut out = self.ctx.run_ui(input, |ui| {
            let (Some(mut d), mut acts) = (a.ui.dialog.take(), Vec::new()) else { return };
            let stays = crate::dialogs::show(ui.ctx(), &mut d, &a.session, &mut a.ui.people, &mut a.ui.pictures, &t, &mut acts);
            for act in acts {
                let Action::Run(id, p) = act else { panic!("the window only asks for commands") };
                ran.push((id, p));
                if let Some(why) = refuses.take() {
                    d.set_error(why.into());
                }
            }
            a.ui.dialog = stays.then_some(d);
        });
        out.textures_delta.clear();
        fn flat(s: Shape, out: &mut Vec<Shape>) {
            match s {
                Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        let mut shapes = Vec::new();
        out.shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
        shapes
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<Shape> {
        self.frame_after(0.02, events)
    }

    /// What is drawn once nothing moves any more (menus and dialogs fade in).
    fn settle(&mut self) -> Vec<Shape> {
        for _ in 0..30 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn texts(&mut self) -> Vec<(String, egui::Rect)> {
        texts_of(&self.settle())
    }

    fn sees(&mut self, text: &str) -> bool {
        self.texts().iter().any(|(t, _)| t == text)
    }

    fn at(&mut self, text: &str) -> egui::Pos2 {
        let shapes = self.settle();
        text_at(&shapes, text).unwrap_or_else(|| panic!("{text:?} in {:?}", texts_of(&shapes)))
    }

    fn click(&mut self, at: egui::Pos2, button: egui::PointerButton) {
        let press = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        self.frame_after(1.0, vec![Event::PointerMoved(at)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
    }

    fn click_on(&mut self, text: &str) {
        let at = self.at(text);
        self.click(at, egui::PointerButton::Primary);
    }

    /// The ⋯ of the row that says `text`: where they all are, at the end of the row.
    fn dots(&mut self, text: &str) -> egui::Pos2 {
        let (y, title) = (self.at(text).y, self.texts().first().map(|(_, r)| r.left()).unwrap_or_default());
        egui::pos2(title + WIDE - 17.0, y)
    }

    /// The menu of the row that says `text` asked for from its ⋯; its entries.
    fn menu(&mut self, text: &str) -> Vec<&'static str> {
        let at = self.dots(text);
        self.click(at, egui::PointerButton::Primary);
        let seen = self.texts();
        ["Make a moderator", "Take back moderator rights", "Remove…"].into_iter().filter(|e| seen.iter().any(|(t, _)| t == e)).collect()
    }

    fn press(&mut self, k: Key) {
        self.frame(vec![key(k, Modifiers::NONE)]);
        self.frame(vec![]);
    }

    fn take_ran(&mut self) -> Vec<(&'static str, serde_json::Value)> {
        std::mem::take(&mut self.ran)
    }

    fn form(&mut self) -> &mut MembersForm {
        match &mut self.a.ui.dialog {
            Some(Dialog::TalkMembers(f)) => f,
            other => panic!("the window is there: {other:?}"),
        }
    }

    fn members(&mut self) -> &mut TalkMembers {
        self.a.session.talk_chats.groups.members.as_mut().expect("the list")
    }
}

impl Drop for Win {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pick(source: TalkSource, id: &str, name: &str) -> TalkPick {
    pick_of(source, id, name, "").expect("an entry")
}

/// The window opens for a conversation listed, by its name on one line, and for no other.
#[test]
fn the_window_is_of_a_listed_conversation() {
    let (mut a, dir, _) = talk_app("talk-members-window");
    rooms(&mut a, "sample", vec![room("r1", "Roof\u{202E}\nquote", 100)], vec![]);
    assert!(asked(&a.session, "nope@sample").is_none());
    let Some(Action::Dialog(Dialog::TalkMembers(f))) = asked(&a.session, &row_id("sample", "r1")) else { panic!("no window") };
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
    let mut f = MembersForm::default();
    (f.chat, f.confirming) = ("r1@sample".into(), Some(7));
    f.people.to = "bru".into();
    a.ui.dialog = Some(Dialog::TalkMembers(Box::new(f)));
    let seen = texts(&egui::Context::default(), &mut a);
    let Some(Dialog::TalkMembers(f)) = &a.ui.dialog else { panic!("the window stays") };
    assert!(f.people.to.is_empty() && f.confirming.is_none());
    assert!(seen.iter().any(|(t, _)| t == "This conversation is no longer there"), "not listed: {seen:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The list as the server ordered it: the roles in one column, what someone is before their name,
/// the user as "You"; a ⋯ for those the user can do something about, not for an owner nor
/// themself.
#[test]
fn a_moderator_sees_who_is_there_and_what_can_be_done() {
    let mut w = Win::of("talk-members-list", MODERATOR, roof());
    let seen = w.texts();
    let of = |text: &str| rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}"));
    let tops: Vec<f32> = ["Ana Exemple", "You", "Carl Exemple", "Eve", "Studio"].map(|n| of(n).top()).into();
    assert!(tops.is_sorted(), "{tops:?}");
    assert!((of("Owner").right() - of("Moderator").right()).abs() < 1.0, "the roles end in line");
    for (kind, name) in [("Guest", "Eve"), ("Group", "Studio")] {
        assert!(of(kind).right() < of(name).left() && of(kind).y_range().contains(of(name).center().y), "{kind} before {name}");
    }
    assert!(!seen.iter().any(|(t, _)| t == "Bruno Modèle" || t == "Only moderators add or remove people"), "{seen:?}");
    for (name, wanted) in [
        ("Ana Exemple", vec![]),
        ("You", vec![]),
        ("Carl Exemple", vec!["Make a moderator", "Remove…"]),
        ("Eve", vec!["Make a moderator", "Remove…"]),
        ("Studio", vec!["Remove…"]),
    ] {
        assert_eq!(w.menu(name), wanted, "{name}");
        if !wanted.is_empty() {
            w.press(Key::Escape);
        }
    }
    assert_eq!(w.take_ran(), [], "nothing was asked of anyone");
}

/// A participant is made a moderator, and one no longer is, by their number.
#[test]
fn a_moderator_is_made_and_unmade() {
    let mut w = Win::of("talk-members-role", MODERATOR, roof());
    w.menu("Carl Exemple");
    w.click_on("Make a moderator");
    assert_eq!(w.take_ran(), [("talk.setModerator", json!({"chat": w.chat(), "person": 3, "on": true}))]);
    // On its way: the row waits, without its menu; the others have theirs.
    w.members().changing.insert(3);
    assert_eq!(w.menu("Carl Exemple"), Vec::<&str>::new());
    assert_eq!(w.menu("Eve"), ["Make a moderator", "Remove…"]);
    w.press(Key::Escape);
    w.members().changing.clear();
    w.members().people[2].role = Some(TalkRole::Moderator);
    assert_eq!(w.menu("Carl Exemple"), ["Take back moderator rights", "Remove…"]);
    w.click_on("Take back moderator rights");
    assert_eq!(w.take_ran(), [("talk.setModerator", json!({"chat": w.chat(), "person": 3, "on": false}))]);
    w.members().refused = Some((3, MemberError::LastModerator));
    assert!(w.sees("Carl Exemple: The last moderator can't be removed"));
}

/// Taking someone out is asked, naming them and the conversation: Esc and Enter are a no, and so
/// is a click as the question appears (the second of a double one); Remove, pressed, is asked of
/// the server by their number. A group's question says that its people leave too.
#[test]
fn someone_is_taken_out_only_after_a_question() {
    let mut w = Win::of("talk-members-remove", MODERATOR, roof());
    for no in [Key::Escape, Key::Enter] {
        w.menu("Carl Exemple");
        w.click_on("Remove…");
        for said in ["Remove Carl Exemple from “Roof quote”?", "They will no longer see its messages."] {
            assert!(w.sees(said), "{said}");
        }
        w.press(no);
        assert!(w.sees("People in “Roof quote”"), "back to the list on {no:?}");
    }
    // Renamed meanwhile: asked by the name it has now.
    rooms(&mut w.a, "sample", vec![TalkRoom { participant_type: MODERATOR, ..room("r1", "Roof bill", 100) }], vec![]);
    w.menu("Studio");
    w.click_on("Remove…");
    assert!(w.sees("Remove Studio from “Roof bill”?") && w.sees("The people who are here only through this group leave with it."));
    let remove = w.at("Remove");
    w.press(Key::Escape);
    assert_eq!(w.take_ran(), [], "nobody was taken out");

    w.menu("Studio");
    w.click_on("Remove…");
    // The question is just there, laid out in no time, and the pointer where its yes is.
    for _ in 0..20 {
        w.frame_after(0.001, vec![]);
    }
    let press = |pressed| Event::PointerButton { pos: remove, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    w.frame(vec![Event::PointerMoved(remove)]);
    w.frame(vec![press(true)]);
    w.frame(vec![press(false)]);
    assert_eq!((w.take_ran(), w.form().confirming), (vec![], Some(5)), "too soon to be meant");
    w.click(remove, egui::PointerButton::Primary);
    assert_eq!(w.take_ran(), [("talk.removePerson", json!({"chat": w.chat(), "person": 5}))]);
    assert!(w.sees("People in “Roof bill”"));
    for (why, said) in [
        (MemberError::NotHere, "Studio: This person is no longer in the conversation"),
        (MemberError::Refused { status: 507 }, "Studio: Nextcloud answered with an error (507)"),
    ] {
        w.members().refused = Some((5, why));
        assert!(w.sees(said), "{said}");
    }
}

/// People are added as picked; those the server left out stay picked, each with why, and the
/// others go. What adding a group does is said before.
#[test]
fn those_not_added_stay_picked_with_why() {
    let mut w = Win::of("talk-members-add", MODERATOR, roof());
    let (dora, group, gus) =
        (pick(TalkSource::User, "dora", "Dora"), pick(TalkSource::Group, "roofing", "Roofing"), pick(TalkSource::Email, "gus@example.org", "Gus"));
    w.form().people.picked = vec![dora.clone(), group.clone(), gus.clone()];
    assert!(w.sees("Everyone in the group or team joins; people added to it later may join too"));
    assert!(w.sees("The server sends them an invitation; guests may then join with the link"));
    w.click_on("Add");
    let people = json!([{"source": "user", "id": "dora"}, {"source": "group", "id": "roofing"}, {"source": "email", "id": "gus@example.org"}]);
    assert_eq!(w.take_ran(), [("talk.addPeople", json!({"chat": w.chat(), "people": people}))]);
    // While they are added, Add is not pressed again.
    w.members().adding = true;
    assert!(w.sees("Adding…"));
    w.click_on("Add");
    assert_eq!(w.take_ran(), []);
    w.members().adding = false;
    w.members().not_added = vec![(dora.clone(), Left::Banned), (gus.clone(), Left::Refused { status: 400 })];
    w.members().opened = true;
    assert!(w.sees("Not added: Dora (banned from this conversation), Gus (refused (400))"));
    assert!(w.sees("Guests can now join this conversation with its link"));
    assert_eq!(w.form().people.picked, [dora, gus.clone()], "the group is in");
    // One taken away, its reason goes too.
    w.form().people.picked.remove(0);
    assert!(w.sees("Not added: Gus (refused (400))"));
    // An answer lost: once the list shows them, they were added.
    w.members().not_added = vec![(gus.clone(), Left::NoAnswer)];
    assert!(w.sees("Not added: Gus (no answer)"));
    w.members().people.push(TalkMember { id: gus.id.clone(), ..person(9, TalkSource::Email, "Gus", Some(TalkRole::Guest)) });
    w.settle();
    assert_eq!(w.form().people.picked, []);
    // Refused before anything was asked: everyone stays, and why is said.
    let ida = pick(TalkSource::User, "ida", "Ida");
    w.form().people.picked = vec![ida.clone()];
    w.refuses = Some("Why not");
    w.click_on("Add");
    assert!(w.sees("Why not"));
    assert_eq!(w.form().people.picked, [ida]);
}

/// The window closed, or minimized: what a change comes to is a notification, not lost in a window
/// nobody sees. Open on the conversation, it is said there, whoever asked for the change.
#[test]
fn what_a_change_came_to_is_said_wherever_the_user_is() {
    let refused = |a: &mut MailApp, person: i64| {
        let params = json!({"chat": row_id("sample", "r1"), "person": person, "on": true});
        let ask = a.session.run("talk.setModerator", &params).unwrap()["ask"].as_u64().unwrap();
        let error = Some(MemberError::NotModerator);
        a.session.apply(talk_event(talk::Event::MemberChanged { account: "sample".into(), room: "r1".into(), ask, error }));
        a.session.notices.iter().filter(|n| n.text == "This change was refused by the server: Roof quote").count()
    };
    let mut w = Win::of("talk-members-told", MODERATOR, roof());
    let ctx = egui::Context::default();
    w.a.logic(&ctx);
    assert_eq!(refused(&mut w.a, 3), 0, "the window says it");
    assert!(w.sees("Carl Exemple: Only moderators add or remove people"));
    let minimized = |a: &mut MailApp, yes: bool| {
        let mut input = RawInput::default();
        input.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(yes);
        ctx.run_ui(input, |ui| a.logic(ui.ctx())).textures_delta.clear();
    };
    minimized(&mut w.a, true);
    assert_eq!(refused(&mut w.a, 3), 1, "minimized");
    minimized(&mut w.a, false);
    assert_eq!(refused(&mut w.a, 4), 1, "back on the screen");
    w.a.ui.dialog = None;
    w.a.logic(&ctx);
    assert_eq!(refused(&mut w.a, 3), 2, "closed");
}

/// A name that only looks like a colleague's is told by the id, in the question about taking them
/// out and in the row's tip.
#[test]
fn the_question_and_the_tip_have_the_id() {
    let twins = vec![
        person(3, TalkSource::User, "Carl Exemple", Some(TalkRole::User)),
        person(4, TalkSource::User, "\u{421}arl Exemple", Some(TalkRole::User)),
    ];
    let mut w = Win::of("talk-members-twins", MODERATOR, twins);
    let at = w.at("\u{421}arl Exemple");
    w.frame(vec![Event::PointerMoved(at)]);
    assert!((0..60).any(|_| texts_of(&w.frame_after(0.1, vec![])).iter().any(|(t, _)| t == "\u{421}arl Exemple, id-4")), "the tip");
    w.menu("\u{421}arl Exemple");
    w.click_on("Remove…");
    assert!(w.sees("id-4"));
}

/// "To:" looks people up in the account's directory, those in the conversation left out by the
/// server; what it finds is listed in the place of the people; Esc empties it, then closes.
#[test]
fn people_are_looked_up_in_the_directory() {
    let mut w = Win::of("talk-members-find", MODERATOR, roof());
    w.form().error = Some("Refused before".into());
    w.frame(vec![Event::Text("dor".into())]);
    w.frame_after(0.5, vec![]);
    assert_eq!(w.form().error, None);
    assert_eq!(w.take_ran(), [("talk.people", json!({"account": "sample", "query": "dor", "chat": w.chat()}))]);
    let found = |chat: String| TalkFoundPeople {
        account: "sample".into(),
        query: "dor".into(),
        chat: Some(chat),
        people: vec![pick(TalkSource::User, "dora", "Dora"), pick(TalkSource::Group, "dormer", "Dormer")],
        ..Default::default()
    };
    // Another conversation's answer isn't this one's.
    w.a.session.talk_chats.groups.found = Some(found(row_id("sample", "r2")));
    assert!(w.sees("Searching…") && !w.sees("Dora"));
    // More than there is room for: the one chosen with ↓ is always in sight.
    let mut many = found(w.chat());
    many.people = (1..=25).map(|n| pick(TalkSource::User, &format!("u{n}"), &format!("Dorian {n:02}"))).collect();
    w.a.session.talk_chats.groups.found = Some(many);
    w.settle();
    for _ in 0..24 {
        w.press(Key::ArrowDown);
    }
    let (last, close) = (w.at("Dorian 25"), w.at("Close"));
    assert!(last.y < close.y - 20.0, "{last:?} {close:?}");
    w.a.session.talk_chats.groups.found = Some(found(w.chat()));
    assert!(w.sees("Dora") && w.sees("Dormer") && !w.sees("Carl Exemple"));
    w.press(Key::Escape);
    assert!(w.a.ui.dialog.is_some() && w.form().people.to.is_empty() && w.sees("Carl Exemple"));
    w.press(Key::Escape);
    assert!(w.a.ui.dialog.is_none(), "closed");
}

/// Who doesn't moderate sees the list alone: no "To:", no ⋯, no right-click menu; and nobody where
/// the server keeps the list for the moderators.
#[test]
fn who_does_not_moderate_only_reads() {
    let mut w = Win::of("talk-members-read-only", USER, roof());
    let seen = w.texts();
    for wanted in ["Only moderators add or remove people", "Carl Exemple", "Owner", "Studio", "Close"] {
        assert!(rect_of(&seen, wanted).is_some(), "{wanted:?} in {seen:?}");
    }
    assert!(!seen.iter().any(|(t, _)| t == "To:" || t == "Add"), "{seen:?}");
    assert_eq!(w.menu("Carl Exemple"), Vec::<&str>::new());
    let carl = w.at("Carl Exemple");
    w.click(carl, egui::PointerButton::Secondary);
    assert!(!w.sees("Remove…"));
    *w.members() = TalkMembers { chat: w.chat(), error: Some(MEMBERS_HIDDEN.into()), ..Default::default() };
    assert!(w.sees(MEMBERS_HIDDEN) && !w.sees("Only moderators add or remove people"));
    assert_eq!(w.take_ran(), []);
}

/// Hostile: the right to manage is lost while the window is open. With a menu open, a question
/// asked or people picked, nothing more is asked of the server, whatever is clicked.
#[test]
fn a_right_lost_meanwhile_takes_everything_away() {
    let mut w = Win::of("talk-members-demoted", MODERATOR, roof());
    let demoted = |w: &mut Win, mine: u8| {
        rooms(&mut w.a, "sample", vec![TalkRoom { participant_type: mine, ..room("r1", "Roof quote", 100) }], vec![]);
    };
    w.form().people.picked = vec![pick(TalkSource::User, "dora", "Dora")];
    let add = w.at("Add");
    w.menu("Carl Exemple");
    let remove = w.at("Remove…");
    demoted(&mut w, USER);
    w.click(remove, egui::PointerButton::Primary);
    w.click(add, egui::PointerButton::Primary);
    assert_eq!((w.take_ran(), w.form().confirming), (vec![], None));
    assert!(w.form().people.picked.is_empty() && !w.sees("Remove…") && w.sees("Only moderators add or remove people"));

    demoted(&mut w, MODERATOR);
    w.menu("Carl Exemple");
    w.click_on("Remove…");
    let yes = w.at("Remove");
    demoted(&mut w, USER);
    w.click(yes, egui::PointerButton::Primary);
    w.press(Key::Enter);
    assert_eq!((w.take_ran(), w.form().confirming), (vec![], None));
}

/// Hostile: someone whose role or kind isn't known has no action, not even from the question left
/// open about them.
#[test]
fn a_role_not_known_has_no_action() {
    let odd = vec![
        person(3, TalkSource::User, "Carl Exemple", None),
        person(4, TalkSource::Other, "Dora", Some(TalkRole::User)),
        person(-4, TalkSource::User, "Eve", Some(TalkRole::User)),
    ];
    let mut w = Win::of("talk-members-odd", MODERATOR, odd);
    for name in ["Carl Exemple", "Dora", "Eve"] {
        assert_eq!(w.menu(name), Vec::<&str>::new(), "{name}");
        let at = w.at(name);
        w.click(at, egui::PointerButton::Secondary);
        assert!(!w.sees("Remove…"), "{name}");
    }
    assert!(w.sees("Unknown kind"), "never taken for a colleague");
    for n in [3, 4, -4] {
        w.form().confirming = Some(n);
        assert!(w.sees("People in “Roof quote”"), "no question about {n}");
    }
}

/// Hostile: a group called as a colleague is said to be a group, before its name, and what is done
/// is done to it; two people of the same name show their ids.
#[test]
fn a_group_named_as_a_colleague_is_never_taken_for_them() {
    let people = vec![
        TalkMember { id: "carl".into(), ..person(3, TalkSource::User, "Carl Exemple", Some(TalkRole::User)) },
        TalkMember { id: "carl2".into(), ..person(4, TalkSource::User, "carl exemple ", Some(TalkRole::User)) },
        TalkMember { id: "impostors".into(), ..person(5, TalkSource::Group, "Carl Exemple", Some(TalkRole::User)) },
        TalkMember { id: "carl@far.example".into(), ..person(6, TalkSource::Federated, "Zoé", Some(TalkRole::User)) },
    ];
    let mut w = Win::of("talk-members-twins", MODERATOR, people);
    let seen = w.texts();
    for told in ["carl", "carl2", "impostors", "carl@far.example", "Other server"] {
        assert!(rect_of(&seen, told).is_some(), "{told:?} in {seen:?}");
    }
    let kind = rect_of(&seen, "Group").expect("the group is said to be one");
    let name = seen.iter().find(|(t, r)| t == "Carl Exemple" && r.y_range().contains(kind.center().y)).expect("its name").1;
    assert!(kind.right() < name.left());
    // Its own row: by its id, the two names being the same.
    assert_eq!(w.menu("impostors"), ["Remove…"]);
    w.click_on("Remove…");
    assert!(w.sees("Group") && w.sees("impostors"), "the question shows which");
    w.click_on("Remove");
    assert_eq!(w.take_ran(), [("talk.removePerson", json!({"chat": w.chat(), "person": 5}))]);
}

/// Hostile: a direction character in a name or in the conversation's never turns what is around it
/// over, and a name of 255 characters pushes neither the kind, the id, the role nor ⋯ away.
#[test]
fn a_hostile_name_stays_in_its_place() {
    // As the row puts it on one line.
    let long = |c: &str| one_line(&c.repeat(255));
    let people = vec![
        person(1, TalkSource::User, &long("W"), Some(TalkRole::Owner)),
        person(2, TalkSource::Guest, &long("g"), Some(TalkRole::GuestModerator)),
        TalkMember { id: format!("{}@far.example", long("f")), ..person(3, TalkSource::Federated, &long("é"), Some(TalkRole::User)) },
        person(4, TalkSource::User, "Carl\u{202E}\n\u{2066} elpmexE", Some(TalkRole::User)),
    ];
    let mut w = Win::of("talk-members-hostile", MODERATOR, people);
    let seen = w.texts();
    assert!(!seen.iter().any(|(t, _)| t.contains(['\u{202E}', '\u{2066}', '\n'])), "{seen:?}");
    assert!(rect_of(&seen, "Carl elpmexE").is_some(), "{seen:?}");
    let left = seen.first().expect("the title").1.left();
    let inside = |r: &egui::Rect| r.left() >= left - 1.0 && r.right() <= left + WIDE + 1.0;
    assert!(seen.iter().all(|(_, r)| inside(r)), "{seen:?}");
    let of = |text: &str| rect_of(&seen, text).unwrap_or_else(|| panic!("{text:?} in {seen:?}"));
    for (name, role) in [(long("W"), "Owner"), (long("g"), "Moderator")] {
        assert!(of(&name).right() < of(role).left(), "{role} is read whole");
    }
    assert!(of("Guest").right() < of(&long("g")).left());
    let (name, id) = (of(&long("é")), seen.iter().find(|(t, _)| t.starts_with("fff")).expect("their id").1);
    assert!(of("Other server").right() < name.left() && name.right() < id.left() && id.width() > 60.0, "{name:?} {id:?}");
    // And in what is asked about them, the name cut short.
    assert_eq!(w.menu(&long("g")), ["Take back moderator rights", "Remove…"]);
    w.click_on("Remove…");
    let title = w.texts().first().expect("the question").clone();
    assert!(title.0.starts_with("Remove ggg") && title.0.ends_with("… from “Roof quote”?") && title.1.width() <= WIDE, "{title:?}");
}

/// A thousand people: only the rows in sight are laid out, Tab reaches the others one by one, and
/// Enter opens the menu of the one it is at, its first entry ready for the next.
#[test]
fn a_thousand_people_are_not_all_drawn() {
    let people = (1..=1000).map(|n| person(n, TalkSource::User, &format!("User {n:04}"), Some(TalkRole::User))).collect();
    let mut w = Win::of("talk-members-crowd", MODERATOR, people);
    w.members().cut = true;
    let drawn = |w: &mut Win| -> Vec<String> { w.texts().into_iter().map(|(t, _)| t).filter(|t| t.starts_with("User ")).collect() };
    let first = drawn(&mut w);
    assert!((8..=14).contains(&first.len()) && first.first().is_some_and(|n| n == "User 0001"), "{first:?}");
    assert!(w.sees("The first 1,000 people"));
    // From "To:", past Add (greyed: nobody is picked), down the rows.
    for _ in 0..40 {
        w.press(Key::Tab);
    }
    let there = drawn(&mut w);
    assert!(there.contains(&"User 0040".to_string()) && !there.contains(&"User 0001".to_string()) && there.len() <= 14, "{there:?}");
    w.press(Key::Enter);
    assert!(w.sees("Make a moderator"));
    w.press(Key::Enter);
    assert_eq!(w.take_ran(), [("talk.setModerator", json!({"chat": w.chat(), "person": 40, "on": true}))]);
}

/// In the app: "Manage people…" at the foot of the participants' menu opens the window; what the
/// engine refuses is said in it, not over it; Esc closes a menu, answers the question, empties
/// "To:", then closes the window.
#[test]
fn the_window_opens_from_the_participants_and_closes_with_escape() {
    let (mut a, dir, _) = talk_app("talk-members-way-in");
    rooms(&mut a, "sample", vec![TalkRoom { participant_type: MODERATOR, ..room("r1", "Roof quote", 100) }], vec![]);
    open(&mut a, "r1");
    let bo = TalkPerson { who: super::super::user("bo", "Bo Member"), status: None };
    a.session.apply(talk_event(talk::Event::People { account: "sample".into(), room: "r1".into(), people: vec![bo], count: 1 }));
    let (ctx, size) = (egui::Context::default(), egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let button = settled_text_at(&ctx, &mut a, "Participants: 1", size).expect("the bar's button");
    click_at(&ctx, &mut a, button, 1, size);
    let manage = settled_text_at(&ctx, &mut a, "Manage people…", size).expect("the menu's foot");
    click_at(&ctx, &mut a, manage, 1, size);
    let form = |a: &mut MailApp| match a.ui.dialog.as_mut() {
        Some(Dialog::TalkMembers(f)) => Some(f.clone()),
        _ => None,
    };
    assert_eq!(form(&mut a).map(|f| f.chat), Some(row_id("sample", "r1")));
    a.session.talk_chats.groups.members = Some(TalkMembers { chat: row_id("sample", "r1"), people: roof(), ..Default::default() });
    // Someone who isn't in the list: refused by the engine, and said in the window.
    a.act(Action::Run("talk.removePerson", json!({"chat": row_id("sample", "r1"), "person": 77})));
    assert!(form(&mut a).is_some_and(|f| f.error.is_some()), "said in the window: {:?}", a.ui.dialog);

    let escape = |a: &mut MailApp| {
        frame(&ctx, a, vec![key(Key::Escape, Modifiers::NONE)]);
        frame(&ctx, a, vec![]);
    };
    let carl = settled_text_at(&ctx, &mut a, "Carl Exemple", size).expect("the list");
    let press = |pressed| Event::PointerButton { pos: carl, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    frame(&ctx, &mut a, vec![Event::PointerMoved(carl)]);
    frame(&ctx, &mut a, vec![press(true)]);
    frame(&ctx, &mut a, vec![press(false)]);
    assert!(settled_text_at(&ctx, &mut a, "Remove…", size).is_some(), "the menu");
    if let Some(Dialog::TalkMembers(f)) = a.ui.dialog.as_mut() {
        f.people.to = "dor".into();
    }
    escape(&mut a);
    assert_eq!(form(&mut a).map(|f| f.people.to), Some("dor".into()), "the menu's");
    escape(&mut a);
    assert_eq!(form(&mut a).map(|f| f.people.to), Some(String::new()), "the search's");
    if let Some(Dialog::TalkMembers(f)) = a.ui.dialog.as_mut() {
        f.confirming = Some(3);
    }
    frame(&ctx, &mut a, vec![]);
    escape(&mut a);
    assert_eq!(form(&mut a).map(|f| f.confirming), Some(None), "the question's");
    escape(&mut a);
    assert!(a.ui.dialog.is_none(), "the window's");
    let _ = std::fs::remove_dir_all(dir);
}

/// In a conversation of two, the menu's foot begins a group: Talk's new conversation, with the
/// other person alone picked, on that account, whoever was picked in the one set aside.
#[test]
fn a_group_is_begun_from_a_conversation_of_two() {
    let (mut a, dir, _) = talk_app("talk-members-pair");
    let pair = |token: &str, name: &str, peer: &str| TalkRoom { kind: ChatKind::OneOnOne, peer: Some(peer.into()), ..room(token, name, 100) };
    let far = TalkRoom { federated: true, ..pair("p2", "Zoé", "zoe") };
    rooms(&mut a, "sample", vec![pair("p1", "Bo Member", "bo"), far, room("r1", "Roof quote", 100)], vec![]);
    let mut left = NewTalk::default();
    (left.account, left.name) = ("other".into(), "Old name".into());
    left.picked = vec![pick(TalkSource::User, "dora", "Dora")];
    a.ui.conversations.new_talk = Some(left.clone());
    for not in ["p2", "r1", "nope"] {
        members::new_group(&a.session, &mut a.ui.conversations, &row_id("sample", not));
        assert_eq!(a.ui.conversations.new_talk.as_ref().map(|n| n.name.as_str()), Some("Old name"), "{not}");
    }
    members::new_group(&a.session, &mut a.ui.conversations, &row_id("sample", "p1"));
    let n = a.ui.conversations.new_talk.clone().expect("the pane");
    assert_eq!((n.account.as_str(), n.name.as_str(), n.picked.as_slice()), ("sample", "", [pick(TalkSource::User, "bo", "Bo Member")].as_slice()));

    // The menu says what it does, and gives back which was clicked.
    let ctx = egui::Context::default();
    let people = [TalkPerson { who: super::super::user("bo", "Bo Member"), status: None }];
    let (mut picked, t) = (None, crate::theme::Tokens::light());
    let mut at = egui::pos2(20.0, 16.0);
    for turn in 0..2 {
        for step in 0..40 {
            let events = match step {
                36 => vec![Event::PointerMoved(at)],
                37 | 38 => {
                    vec![Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: step == 37, modifiers: Modifiers::NONE }]
                }
                _ => vec![],
            };
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0));
            let mut out = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                picked = picked.or(crate::panes::talk::presence::participants(ui, &t, &people, 1, NOW, Some(Foot::NewGroup)));
            });
            out.textures_delta.clear();
            let shapes: Vec<Shape> = out.shapes.into_iter().flat_map(|s| if let Shape::Vec(v) = s.shape { v } else { vec![s.shape] }).collect();
            if turn == 1 && step == 30 {
                assert!(text_at(&shapes, "A new group is made; this conversation stays as it is").is_some(), "{:?}", texts_of(&shapes));
                at = text_at(&shapes, "Add people…").expect("the entry");
            }
        }
    }
    assert_eq!(picked, Some(Foot::NewGroup));
    let _ = std::fs::remove_dir_all(dir);
}

/// In the participants' menu too, a name too long is cut, never the mark after it.
#[test]
fn the_participants_menu_keeps_a_guests_mark() {
    let (mut a, dir, _) = talk_app("talk-members-marks");
    rooms(&mut a, "sample", vec![room("r1", "Roof quote", 100)], vec![]);
    open(&mut a, "r1");
    let guest = TalkPerson { who: Sender::Guest { id: "g".into(), name: "M".repeat(255) }, status: None };
    a.session.apply(talk_event(talk::Event::People { account: "sample".into(), room: "r1".into(), people: vec![guest], count: 1 }));
    let (ctx, size) = (egui::Context::default(), egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    let button = settled_text_at(&ctx, &mut a, "Participants: 1", size).expect("the bar's button");
    click_at(&ctx, &mut a, button, 1, size);
    let mut shapes = Vec::new();
    for _ in 0..30 {
        shapes = frame_shapes(&ctx, &mut a, vec![], size);
    }
    let whole = shapes.iter().find_map(|s| match s {
        Shape::Text(g) if g.galley.text().starts_with("MMM") => Some(!g.galley.elided && g.galley.text().ends_with("… (guest)")),
        _ => None,
    });
    assert_eq!(whole, Some(true), "{:?}", texts_of(&shapes));
    let _ = std::fs::remove_dir_all(dir);
}

/// The participants' menu painted, "Manage people…" at its foot.
#[test]
fn the_participants_menu_ends_with_the_way_in() {
    let (mut a, dir, _) = talk_app("talk-members-foot");
    a.ui.dark = Some(false);
    rooms(&mut a, "sample", vec![TalkRoom { participant_type: USER, ..room("r1", "Roof quote", 100) }], vec![]);
    open(&mut a, "r1");
    let people = vec![
        TalkPerson { who: super::super::user("bo", "Bo Member"), status: None },
        TalkPerson { who: Sender::Guest { id: "g".into(), name: "Visitor ".repeat(30) }, status: None },
    ];
    a.session.apply(talk_event(talk::Event::People { account: "sample".into(), room: "r1".into(), people, count: 2 }));
    let (ctx, mut tex, size) = (egui::Context::default(), Textures::default(), egui::vec2(SIZE.0 as f32, SIZE.1 as f32));
    for _ in 0..8 {
        frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
    }
    let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
    let button = text_at(&shapes, "Participants: 2").expect("the bar's button");
    for event in [None, Some(true), Some(false)] {
        let press = |pressed| Event::PointerButton { pos: button, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        frame_with_size(&ctx, &mut a, &mut tex, vec![event.map_or(Event::PointerMoved(button), press)], None, SIZE);
    }
    for _ in 0..30 {
        frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
    }
    let png = std::env::var_os("QUATRELLE_FRAME_PNG").map(|d| std::path::PathBuf::from(d).join("talk-g4-participants.png"));
    let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
    let (last, foot) = (text_at(&shapes, "Bo Member").expect("the people"), text_at(&shapes, "Manage people…").expect("the way in"));
    assert!(last.y < foot.y && foot.x < size.x, "{last:?} {foot:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The window painted: a full one in light and dark, very long names, Arabic, and its question.
#[test]
fn the_window_light_dark_long_and_arabic() {
    let pictures = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from);
    let chat = row_id("sample", "r1");
    let mut full = roof();
    full.insert(2, person(8, TalkSource::User, "Zoé Modèle", Some(TalkRole::Moderator)));
    full.insert(4, TalkMember { id: "carl2".into(), ..person(9, TalkSource::User, "Carl Exemple", Some(TalkRole::User)) });
    full.insert(6, TalkMember { id: "farid@far.example".into(), ..person(10, TalkSource::Federated, "Farid Exemple", Some(TalkRole::User)) });
    full.insert(7, person(11, TalkSource::Email, "gus@example.org", Some(TalkRole::Guest)));
    full.push(person(12, TalkSource::Team, "Site office", Some(TalkRole::User)));
    let long = |c: &str| c.repeat(40).chars().take(255).collect::<String>();
    let wide = vec![
        person(1, TalkSource::User, &long("Anastasia Exemple "), Some(TalkRole::Owner)),
        TalkMember { me: true, ..person(2, TalkSource::User, "Bruno", Some(TalkRole::Moderator)) },
        person(3, TalkSource::Guest, &long("Guillemette "), Some(TalkRole::GuestModerator)),
        TalkMember {
            id: format!("{}@far.example", long("farid")),
            ..person(4, TalkSource::Federated, &long("Farid Exemple "), Some(TalkRole::User))
        },
        person(5, TalkSource::Group, &long("Roofing "), Some(TalkRole::User)),
    ];
    let arabic = vec![
        person(1, TalkSource::User, "ليلى النموذجية", Some(TalkRole::Owner)),
        TalkMember { me: true, ..person(2, TalkSource::User, "Bruno", Some(TalkRole::Moderator)) },
        person(3, TalkSource::User, "سامي مثال", Some(TalkRole::User)),
        TalkMember { id: "farid@far.example".into(), ..person(4, TalkSource::Federated, "فريد", Some(TalkRole::User)) },
        person(5, TalkSource::Guest, "Eve", Some(TalkRole::Guest)),
        person(6, TalkSource::Group, "الاستوديو", Some(TalkRole::User)),
    ];
    let picked = vec![pick(TalkSource::User, "dora", "Dora"), pick(TalkSource::Group, "roofing", "Roofing")];
    let left = vec![(picked[0].clone(), Left::Banned)];
    for (name, lang, dark, people, chat_name, confirming) in [
        ("light", "en", false, &full, "Roof quote".to_string(), None),
        ("dark", "fr", true, &full, "Devis du toit".to_string(), None),
        ("long", "en", false, &wide, long("Roof quote "), None),
        ("arabic", "ar", false, &arabic, "عرض سعر السقف".to_string(), None),
        ("question", "fr", false, &full, "Devis du toit".to_string(), Some(5)),
        ("menu", "fr", false, &full, "Devis du toit".to_string(), None),
        ("found", "fr", true, &full, "Devis du toit".to_string(), None),
        ("readonly", "fr", false, &full, "Devis du toit".to_string(), None),
    ] {
        let (mut a, dir, _) = talk_app("talk-members-frame");
        (a.ui.dark, a.ui.language) = (Some(dark), lang.into());
        let mine = if name == "readonly" { USER } else { MODERATOR };
        rooms(&mut a, "sample", vec![TalkRoom { participant_type: mine, ..room("r1", &chat_name, 100) }], vec![]);
        a.act(asked(&a.session, &chat).expect("the window"));
        let (ctx, mut tex) = (egui::Context::default(), Textures::default());
        // An Arabic font to look at the picture with, when one is given.
        if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").filter(|_| lang == "ar").and_then(|p| std::fs::read(p).ok()) {
            crate::theme::install_fonts_with(&ctx, None, None, Vec::new(), Some(font));
            a.ui.fonts_ready = true;
        }
        // The window asks for the list before it is said.
        for _ in 0..3 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let not_added = if name == "dark" { left.clone() } else { vec![] };
        a.session.talk_chats.groups.members = Some(TalkMembers { chat: chat.clone(), people: people.clone(), not_added, ..Default::default() });
        if let Some(Dialog::TalkMembers(f)) = a.ui.dialog.as_mut() {
            (f.error, f.confirming) = (None, confirming);
            f.people.picked = picked.clone();
        }
        if name == "dark" {
            // Added, all but one.
            for adding in [true, false] {
                a.session.talk_chats.groups.members.as_mut().expect("the list").adding = adding;
                frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
            }
        }
        for _ in 0..30 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        if name == "menu" {
            let carl = settled_text_at(&ctx, &mut a, "carl2", egui::vec2(SIZE.0 as f32, SIZE.1 as f32)).expect("the list");
            for event in [None, Some(true), Some(false)] {
                let press = |pressed| Event::PointerButton { pos: carl, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
                frame_with_size(&ctx, &mut a, &mut tex, vec![event.map_or(Event::PointerMoved(carl), press)], None, SIZE);
            }
        }
        if name == "found" {
            if let Some(Dialog::TalkMembers(f)) = a.ui.dialog.as_mut() {
                f.people.to = "car".into();
            }
            let people = vec![
                pick_of(TalkSource::User, "carla", "Carla Exemple", "carla@studio.example").expect("someone"),
                pick_of(TalkSource::Group, "carpenters", "Carpenters", "12 people").expect("a group"),
                pick_of(TalkSource::Email, "carmen@example.org", "carmen@example.org", "").expect("an address"),
            ];
            let found = TalkFoundPeople { account: "sample".into(), query: "car".into(), chat: Some(chat.clone()), people, ..Default::default() };
            a.session.talk_chats.groups.found = Some(found);
        }
        for _ in 0..30 {
            frame_with_size(&ctx, &mut a, &mut tex, vec![], None, SIZE);
        }
        let png = pictures.as_ref().map(|d| d.join(format!("talk-g4-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut a, &mut tex, vec![], png, SIZE);
        let seen = texts_of(&shapes);
        for p in people.iter().filter(|p| !p.me && name != "found" && confirming.is_none_or(|n| n == p.attendee)) {
            assert!(seen.iter().any(|(t, _)| *t == one_line(&p.name)), "{name}: {:?} in {seen:?}", p.name);
        }
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}
