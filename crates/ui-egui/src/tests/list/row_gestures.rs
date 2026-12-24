// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: what's done on a row of the list is done to that row's message, while the message
//! read is another of its conversation, picked in the reading pane: the user's answer in Sent
//! Items, or an older one of the folder. The row is lit (its conversation is the one read), and
//! its buttons, its flag, its checkbox and its drag took the message read instead. Deleted,
//! archived and dragged, the row is its whole conversation in the folder, an older one read
//! included.

use egui::accesskit::{Role, Toggled};
use egui::{PointerButton, Rect, pos2};

use super::elsewhere::{answered, settle};
use super::selecting::{click, list_rows};
use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The message read from the reading pane's conversation.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Read {
    /// The user's answer, in Sent Items.
    Elsewhere,
    /// An older one of the list's folder.
    Older,
}

/// The app reading a message of a conversation that isn't its row's.
struct Conversation {
    a: MailApp,
    dir: std::path::PathBuf,
    ctx: egui::Context,
    /// The message of the conversation's row.
    row: MessageKey,
    /// The one read, and selected.
    read: MessageKey,
}

fn reading(name: &str, read: Read, layout: &str) -> Conversation {
    let (mut a, dir, mine) = answered(&format!("row-gestures-{name}-{read:?}-{layout}"));
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    if layout == "table" {
        a.run("view.readingPane", json!({"value": "bottom"}));
    }
    a.run("view.listLayout", json!({"value": layout}));
    settle(&ctx, &mut a);
    let thread = a.session.reading.as_ref().map(|r| r.thread.clone()).expect("a conversation open");
    let row = a.session.row_keys().into_iter().find(|k| thread.contains(k)).expect("its row");
    let read = match read {
        Read::Elsewhere => mine,
        Read::Older => thread.into_iter().find(|k| *k != row && k.folder == row.folder).expect("an older one"),
    };
    a.run("list.open", json!({"key": read.to_id()}));
    settle(&ctx, &mut a);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.selection, std::slice::from_ref(&read), "the message read is the one selected");
    assert!(a.session.row_of_reading(&row, 2), "its conversation's row is lit");
    Conversation { a, dir, ctx, row, read }
}

impl Conversation {
    fn done(self) {
        let _ = std::fs::remove_dir_all(self.dir);
    }

    /// Where the row of `key` is.
    fn rect(&mut self, key: &MessageKey) -> Rect {
        let at = self.a.session.row_keys().iter().position(|k| k == key).expect("a row of its own");
        let rows = list_rows(&self.ctx, &mut self.a);
        rows.get(at).map(|(_, r)| *r).expect("the row is on screen")
    }

    /// The control named `name` on the row of `key`, the pointer over the row.
    fn control(&mut self, key: &MessageKey, role: Role, name: &str) -> Option<(egui::Pos2, Option<Toggled>)> {
        let row = self.rect(key);
        frame(&self.ctx, &mut self.a, vec![Event::PointerMoved(row.center())]);
        let input = RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
        let mut out = self.ctx.run_ui(input, |ui| self.a.ui(ui));
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
        tree.nodes
            .iter()
            .filter(|(_, n)| n.role() == role && n.label() == Some(name))
            .filter_map(|(_, n)| Some((n.bounds()?, n.toggled())))
            .map(|(b, t)| (pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0), t))
            .find(|(c, _)| row.contains(*c))
    }

    fn click_on(&mut self, at: egui::Pos2, modifiers: Modifiers) {
        click(&self.ctx, &mut self.a, at, PointerButton::Primary, modifiers);
        frame(&self.ctx, &mut self.a, vec![]);
    }

    /// The button `name` of the row of `key`, clicked.
    fn press_button(&mut self, key: &MessageKey, name: &str, modifiers: Modifiers) {
        let (at, _) = self.control(key, Role::Button, name).unwrap_or_else(|| panic!("the row hovered shows {name}"));
        self.click_on(at, modifiers);
    }

    /// The mail `folder` keeps, on the disk.
    fn folder(&self, folder: &str) -> Vec<Summary> {
        self.a.session.store.as_ref().and_then(|s| s.load_folder("sample", folder).ok()).expect("the folder").messages
    }

    /// The message of `key` as its folder keeps it.
    fn kept(&self, key: &MessageKey) -> Option<Summary> {
        self.folder(&key.folder).into_iter().find(|m| m.key == *key)
    }

    /// How many messages the folder of `role` keeps.
    fn count(&self, role: quatrelle_engine::model::FolderRole) -> usize {
        let path = self.a.session.account("sample").unwrap().folder(role).unwrap().path.clone();
        self.folder(&path).len()
    }
}

/// Each button a card shows under the pointer: Delete, Archive, Flag, Mark read and Pin.
#[test]
fn a_cards_buttons_act_on_its_own_message() {
    use quatrelle_engine::model::FolderRole;
    for read in [Read::Elsewhere, Read::Older] {
        for (button, role) in [("Delete", FolderRole::Trash), ("Archive", FolderRole::Archive)] {
            let mut c = reading(button, read, "cards");
            c.a.run("options.rowActions", json!({"actions": ["delete", "archive"]}));
            let (row, other, before) = (c.row.clone(), c.read.clone(), c.count(role));
            let all = c.a.session.row_stands_for(&row);
            assert_eq!(all.contains(&other), read == Read::Older, "the folder's own messages");
            c.press_button(&row, button, Modifiers::NONE);
            assert!(c.a.ui.dialog.is_none(), "{button}, {read:?}: moved, unasked");
            assert!(all.iter().all(|k| c.kept(k).is_none()), "{button}, {read:?}: the row's conversation went");
            assert_eq!(c.kept(&other).is_some(), read == Read::Elsewhere, "{button}, {read:?}: another folder's stays where it is");
            assert_eq!(c.count(role), before + all.len(), "{button}, {read:?}: those alone");
            // What's shown next is known to the list, or nothing is.
            let shown = c.a.session.reading.as_ref().map(|r| r.key.clone());
            assert!(shown.as_ref().is_none_or(|k| c.a.session.summary(k).is_some()), "{button}, {read:?}: {shown:?} open, and gone");
            assert!(c.a.session.selection.iter().all(|k| c.a.session.summary(k).is_some()), "{button}, {read:?}: {:?}", c.a.session.selection);
            c.done();
        }
        let mut c = reading("marks", read, "cards");
        c.a.run("options.rowActions", json!({"actions": ["flag", "read", "pin"]}));
        let (row, other) = (c.row.clone(), c.read.clone());
        let (was, others) = (c.kept(&row).unwrap().flags, c.kept(&other).unwrap().flags);
        for name in [if was.flagged { "Unflag" } else { "Flag" }, if was.seen { "Mark unread" } else { "Mark read" }, "Pin"] {
            c.press_button(&row, name, Modifiers::NONE);
        }
        let now = c.kept(&row).unwrap().flags;
        assert_eq!((now.flagged, now.seen, now.pinned()), (!was.flagged, !was.seen, true), "{read:?}: the row's message");
        let now = c.kept(&other).unwrap().flags;
        assert_eq!((now.flagged, now.seen, now.pinned()), (others.flagged, others.seen, others.pinned()), "{read:?}: not the one read");
        assert_eq!(c.a.session.selection, [other], "{read:?}: read on");
        c.done();
    }
}

/// Shift held on a card's Delete: its conversation goes to Deleted Items as without it, unasked and
/// not for good, whatever the option about the question says.
#[test]
fn a_cards_delete_with_shift_is_for_its_own_message() {
    use quatrelle_engine::model::FolderRole;
    for read in [Read::Elsewhere, Read::Older] {
        for asks in [true, false] {
            let mut c = reading("shift", read, "cards");
            c.a.run("view.confirmDelete", json!({"on": asks}));
            let (row, other, trash) = (c.row.clone(), c.read.clone(), c.count(FolderRole::Trash));
            let all = c.a.session.row_stands_for(&row);
            c.press_button(&row, "Delete", Modifiers::SHIFT);
            assert!(c.a.ui.dialog.is_none(), "{read:?}: nothing to ask");
            assert!(c.kept(&row).is_none(), "{read:?}: the row's");
            assert_eq!(c.kept(&other).is_some(), read == Read::Elsewhere, "{read:?}: not the one of another folder");
            assert_eq!(c.count(FolderRole::Trash), trash + all.len(), "{read:?}, asks {asks}: into Deleted Items");
            c.done();
        }
    }
}

/// The table's flag column and its checkboxes.
#[test]
fn a_table_rows_flag_and_checkbox_are_its_own_messages() {
    for read in [Read::Elsewhere, Read::Older] {
        let mut c = reading("flag", read, "table");
        let (row, other) = (c.row.clone(), c.read.clone());
        let (was, others) = (c.kept(&row).unwrap().flags.flagged, c.kept(&other).unwrap().flags.flagged);
        let r = c.rect(&row);
        // The flag column stands last.
        c.click_on(pos2(r.right() - 19.0, r.top() + 11.0), Modifiers::NONE);
        assert_eq!(c.kept(&row).unwrap().flags.flagged, !was, "{read:?}: the row's message");
        assert_eq!(c.kept(&other).unwrap().flags.flagged, others, "{read:?}: not the one read");
        c.done();

        let mut c = reading("check", read, "table");
        c.a.session.prefs.checkbox_column = true;
        let (row, other) = (c.row.clone(), c.read.clone());
        let (at, ticked) = c.control(&row, Role::CheckBox, "Select this message").expect("a box a row");
        assert_eq!(ticked, Some(Toggled::False), "{read:?}: its message isn't the one selected");
        c.click_on(at, Modifiers::NONE);
        assert_eq!(c.a.session.selection, std::slice::from_ref(&row), "{read:?}: ticked, it's the one selected, and {other:?} no more");
        assert_eq!(c.control(&row, Role::CheckBox, "Select this message").and_then(|(_, t)| t), Some(Toggled::True));
        c.done();
    }
}

/// The row dragged onto a folder: its conversation goes there, in cards and in the table.
#[test]
fn a_row_dragged_takes_its_own_conversation() {
    for read in [Read::Elsewhere, Read::Older] {
        for layout in ["cards", "table"] {
            let mut c = reading("drag", read, layout);
            let (row, other) = (c.row.clone(), c.read.clone());
            let all = c.a.session.row_stands_for(&row);
            let from = c.rect(&row).center();
            let onto = settled_text_at(&c.ctx, &mut c.a, "Archive", SIZE).expect("the Archive folder");
            let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            frame(&c.ctx, &mut c.a, vec![Event::PointerMoved(from)]);
            frame(&c.ctx, &mut c.a, vec![press(from, true)]);
            for step in 1..=8 {
                frame(&c.ctx, &mut c.a, vec![Event::PointerMoved(from + (onto - from) * (step as f32 / 8.0))]);
            }
            let carried = egui::DragAndDrop::payload::<crate::list::DragKeys>(&c.ctx).map(|p| p.0.clone());
            assert_eq!(carried.as_ref(), Some(&all), "{read:?}, {layout}: what the drag carries");
            frame(&c.ctx, &mut c.a, vec![press(onto, false)]);
            frame(&c.ctx, &mut c.a, vec![]);
            assert!(all.iter().all(|k| c.kept(k).is_none()), "{read:?}, {layout}: the row's conversation went");
            assert_eq!(c.kept(&other).is_some(), read == Read::Elsewhere, "{read:?}, {layout}: another folder's stays where it is");
            c.done();
        }
    }
}

/// Clicks with Shift and Ctrl held choose the rows clicked, and never the message read with
/// them, which no row shows: what's done next would be done to it unseen.
#[test]
fn choosing_rows_leaves_out_the_message_read() {
    for read in [Read::Elsewhere, Read::Older] {
        for layout in ["cards", "table"] {
            for (modifiers, both) in [(Modifiers::SHIFT, true), (Modifiers::CTRL, false), (Modifiers::CTRL | Modifiers::SHIFT, true)] {
                let mut c = reading("choosing", read, layout);
                let (row, hidden) = (c.row.clone(), c.read.clone());
                let keys = c.a.session.row_keys();
                let at = keys.iter().position(|k| *k == row).unwrap();
                let next = keys.get(at + 1).or_else(|| keys.get(at.wrapping_sub(1))).expect("another row").clone();
                let r = c.rect(&next);
                c.click_on(r.center(), modifiers);
                let chosen = &c.a.session.selection;
                assert!(!chosen.contains(&hidden), "{read:?}, {layout}, {modifiers:?}: {chosen:?}");
                assert!(chosen.contains(&next) && chosen.contains(&row) == both, "{read:?}, {layout}, {modifiers:?}: {chosen:?}");
                c.done();
            }
        }
    }
}

/// The ribbon and the keyboard act on the message read, as in Outlook.
#[test]
fn the_keyboard_acts_on_the_message_read() {
    for read in [Read::Elsewhere, Read::Older] {
        let mut c = reading("keys", read, "cards");
        let (row, other) = (c.row.clone(), c.read.clone());
        frame(&c.ctx, &mut c.a, vec![key(Key::Delete, Modifiers::NONE)]);
        frame(&c.ctx, &mut c.a, vec![]);
        assert!(c.kept(&row).is_some() && c.kept(&other).is_none(), "{read:?}");
        c.done();
    }
}

/// With nothing selected, a row's buttons and its flag act all the same.
#[test]
fn a_rows_buttons_act_with_nothing_selected() {
    for layout in ["cards", "table"] {
        let mut c = reading("none", Read::Elsewhere, layout);
        c.a.run("list.selectNone", json!({}));
        let row = c.row.clone();
        let was = c.kept(&row).unwrap().flags.flagged;
        let r = c.rect(&row);
        if layout == "cards" {
            c.press_button(&row, if was { "Unflag" } else { "Flag" }, Modifiers::NONE);
        } else {
            c.click_on(pos2(r.right() - 19.0, r.top() + 11.0), Modifiers::NONE);
        }
        assert_eq!(c.kept(&row).unwrap().flags.flagged, !was, "{layout}");
        c.done();
    }
}

/// A row dragged and let go nowhere, or onto what won't take it, and a question answered no, leave
/// the message read the one the keys act on.
#[test]
fn a_gesture_given_up_leaves_the_message_read_chosen() {
    for read in [Read::Elsewhere, Read::Older] {
        let mut c = reading("given-up", read, "cards");
        let (row, other) = (c.row.clone(), c.read.clone());
        let from = c.rect(&row).center();
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        frame(&c.ctx, &mut c.a, vec![Event::PointerMoved(from)]);
        frame(&c.ctx, &mut c.a, vec![press(from, true)]);
        for step in 1..=4 {
            frame(&c.ctx, &mut c.a, vec![Event::PointerMoved(from + egui::vec2(0.0, 20.0 * step as f32))]);
        }
        assert!(egui::DragAndDrop::has_payload_of_type::<crate::list::DragKeys>(&c.ctx), "{read:?}: dragged");
        frame(&c.ctx, &mut c.a, vec![press(from + egui::vec2(0.0, 80.0), false)]);
        frame(&c.ctx, &mut c.a, vec![]);
        assert_eq!(c.a.session.selection, std::slice::from_ref(&other), "{read:?}: let go nowhere");
        // What a folder that's gone, or another account's, answers.
        let refused = crate::list::DragKeys(vec![row.clone()]).onto(json!({"folder": "Not there"}));
        assert!(c.a.session.run("mail.move", &refused).is_err());
        assert_eq!(c.a.session.selection, std::slice::from_ref(&other), "{read:?}: refused");
        frame(&c.ctx, &mut c.a, vec![key(Key::Delete, Modifiers::NONE)]);
        frame(&c.ctx, &mut c.a, vec![]);
        assert!(c.kept(&row).is_some() && c.kept(&other).is_none(), "{read:?}: Delete takes the message read");
        c.done();
    }
}

/// In Deleted Items, where deleting is for good, a row's button asks about its own message, and
/// what's selected and read stays, answered yes or no.
#[test]
fn in_deleted_items_a_rows_delete_is_asked_for_it_alone() {
    let (mut a, dir) = app("row-gestures-trash");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let keys: Vec<String> = a.session.row_keys().iter().take(3).map(MessageKey::to_id).collect();
    a.run("mail.delete", json!({"keys": keys}));
    a.run("folder.open", json!({"account": "sample", "folder": "Trash"}));
    let rows = a.session.row_keys();
    assert!(rows.len() >= 3);
    a.run("list.open", json!({"key": rows[0].to_id()}));
    frame(&ctx, &mut a, vec![]);
    let mut c = Conversation { a, dir, ctx, row: rows[2].clone(), read: rows[0].clone() };
    let (row, other) = (c.row.clone(), c.read.clone());
    for answer in [Key::Escape, Key::Enter] {
        c.press_button(&row, "Delete", Modifiers::NONE);
        assert!(matches!(c.a.ui.dialog, Some(Dialog::ConfirmDelete { count: 1, refused: false, .. })), "asked first");
        assert!(c.kept(&row).is_some(), "nothing deleted before the answer");
        frame(&c.ctx, &mut c.a, vec![key(answer, Modifiers::NONE)]);
        frame(&c.ctx, &mut c.a, vec![]);
        assert_eq!(c.kept(&row).is_none(), answer == Key::Enter);
        assert_eq!(c.a.session.selection, std::slice::from_ref(&other), "{answer:?}");
        assert_eq!(c.a.session.reading.as_ref().map(|r| &r.key), Some(&other), "{answer:?}: read on");
    }
    assert!(c.kept(&other).is_some());
    c.done();
}

/// What's done to a message that isn't the one read — by an agent, asked about or not, by its
/// row's button, by dropping its row on a folder — leaves the one read chosen and read; Ctrl+Z
/// puts that message back, and Delete then takes the one read.
#[test]
fn delete_after_a_command_on_another_message_takes_the_one_read() {
    use crate::AgentAnswer;
    for gesture in ["agent", "agent asked", "button", "drop"] {
        let (mut a, dir) = app(&format!("row-gestures-after-{}", gesture.replace(' ', "-")));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        a.run("options.agents", json!({"on": true}));
        a.run("options.agentsRun", json!({"on": true}));
        a.run("options.agentsAlwaysAll", json!({"on": true}));
        a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
        let rows = a.session.row_keys();
        a.run("list.open", json!({"key": rows[1].to_id()}));
        settle(&ctx, &mut a);
        let mut c = Conversation { a, dir, ctx, row: rows[3].clone(), read: rows[1].clone() };
        let (row, read) = (c.row.clone(), c.read.clone());
        let id = c.kept(&row).expect("the row's message").message_id;
        match gesture {
            "agent" => {
                let answer = c.a.agent_request("engine.execute", &json!({"command": "mail.delete", "params": {"keys": [row.to_id()]}}));
                assert!(matches!(answer, AgentAnswer::Now(Ok(_))), "{answer:?}");
            }
            "agent asked" => {
                let params = json!({"keys": [row.to_id()], "folder": "Archive"});
                let AgentAnswer::Asking(ticket) = c.a.agent_request("engine.execute", &json!({"command": "mail.move", "params": params})) else {
                    panic!("a move is asked about")
                };
                frame(&c.ctx, &mut c.a, vec![]);
                c.a.agent_decide(ticket, true, false);
                assert!(c.a.agent_decisions().iter().any(|(t, done)| *t == ticket && done.is_ok()));
            }
            "button" => c.press_button(&row, "Delete", Modifiers::NONE),
            _ => {
                let from = c.rect(&row).center();
                let onto = settled_text_at(&c.ctx, &mut c.a, "Archive", SIZE).expect("the Archive folder");
                let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                frame(&c.ctx, &mut c.a, vec![Event::PointerMoved(from)]);
                frame(&c.ctx, &mut c.a, vec![press(from, true)]);
                for step in 1..=8 {
                    frame(&c.ctx, &mut c.a, vec![Event::PointerMoved(from + (onto - from) * (step as f32 / 8.0))]);
                }
                frame(&c.ctx, &mut c.a, vec![press(onto, false)]);
            }
        }
        frame(&c.ctx, &mut c.a, vec![]);
        let chosen = |c: &Conversation| (c.a.session.selection.clone(), c.a.session.reading.as_ref().map(|r| r.key.clone()));
        let own = (vec![read.clone()], Some(read.clone()));
        assert!(c.kept(&row).is_none(), "{gesture}: done");
        assert_eq!(chosen(&c), own, "{gesture}: the one read is still the one chosen");
        frame(&c.ctx, &mut c.a, vec![key(Key::Z, Modifiers::COMMAND)]);
        frame(&c.ctx, &mut c.a, vec![]);
        let back = |c: &Conversation| c.folder("INBOX").iter().any(|m| m.message_id == id);
        assert!(back(&c), "{gesture}: Ctrl+Z puts it back");
        assert_eq!(chosen(&c), own, "{gesture}: and the one read stays");
        frame(&c.ctx, &mut c.a, vec![key(Key::Delete, Modifiers::NONE)]);
        frame(&c.ctx, &mut c.a, vec![]);
        assert!(c.kept(&read).is_none(), "{gesture}: Delete takes the one read");
        assert!(back(&c), "{gesture}: not the other");
        c.done();
    }
}

/// A message's menu in a window lower than it is: it scrolls to its last entry, none out of reach.
#[test]
fn a_messages_menu_is_whole_in_a_low_window() {
    let (mut a, dir) = app("row-menu-low");
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 560.0);
    frame_sized(&ctx, &mut a, vec![], size);
    let at = settled_text_at(&ctx, &mut a, "Zoe Park", size).expect("a row");
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    for e in [Event::PointerMoved(at), button(true), button(false)] {
        frame_sized(&ctx, &mut a, vec![e], size);
    }
    let inside = settled_text_at(&ctx, &mut a, "Reply all", size).expect("the menu");
    let last = |a: &mut MailApp| text_at(&frame_shapes(&ctx, a, vec![], size), "Create rule…").filter(|p| p.y < size.y - 10.0);
    assert!(last(&mut a).is_none(), "the menu is taller than this window");
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(inside)], size);
    let wheel = Event::MouseWheel {
        source: egui::MouseWheelSource::Wheel,
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -2000.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    };
    frame_sized(&ctx, &mut a, vec![wheel], size);
    for _ in 0..40 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    assert!(last(&mut a).is_some(), "scrolled to its last entries");
    let _ = std::fs::remove_dir_all(dir);
}
