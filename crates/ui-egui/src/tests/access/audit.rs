// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a screen reader is told of every frame the tour draws: each module, state, window and
//! dialog, not only the main window ([`super::every_control_says_what_it_is`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use egui::accesskit::{Action, Node, NodeId, Role};

use super::*;

thread_local! {
    /// The controls with nothing to say, of the frames drawn on this thread since [`listen`].
    /// Each once, with the first place it was met in.
    static HEARD: RefCell<Option<BTreeMap<String, String>>> = const { RefCell::new(None) };
}

/// From here on, every frame of this thread is read as a screen reader reads it.
fn listen() {
    HEARD.with(|h| *h.borrow_mut() = Some(BTreeMap::new()));
}

fn heard() -> BTreeMap<String, String> {
    HEARD.with(|h| h.borrow_mut().take()).unwrap_or_default()
}

pub(in crate::tests) fn before(ctx: &egui::Context) {
    if HEARD.with(|h| h.borrow().is_some()) {
        ctx.enable_accesskit();
    }
}

pub(in crate::tests) fn after(a: &MailApp, out: &egui::FullOutput) {
    HEARD.with(|h| {
        let mut h = h.borrow_mut();
        let (Some(seen), Some(tree)) = (h.as_mut(), &out.platform_output.accesskit_update) else { return };
        for m in mute(&tree.nodes, &out.shapes) {
            seen.entry(m).or_insert_with(|| place(a));
        }
    });
}

/// Where the frame was: the module, and the dialog or File page over it.
fn place(a: &MailApp) -> String {
    let dialog = a.ui.dialog.as_ref().map(|d| {
        let d = format!("{d:?}");
        d.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_string()
    });
    let page = a.ui.backstage.is_some().then(|| "File page".to_string());
    format!("{:?}{}", a.session.module, dialog.or(page).map(|d| format!(" › {d}")).unwrap_or_default())
}

/// The controls among `nodes` that say nothing of what they are (no name, or no role), each with
/// what is written on it, to find it by.
fn mute(nodes: &[(NodeId, Node)], shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let said = |s: Option<&str>| s.is_some_and(|s| !s.trim().is_empty());
    let mut out = Vec::new();
    // Under a dialog nothing else takes a press: what's behind it was read before it opened.
    let modal = nodes.iter().find(|(_, n)| n.is_modal()).map(|(id, _)| within(nodes, *id));
    for (id, n) in nodes.iter().filter(|(_, n)| !n.is_hidden() && n.role() != Role::ScrollBar) {
        if modal.as_ref().is_some_and(|m| !m.contains(id)) {
            continue;
        }
        let typed = matches!(
            n.role(),
            Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput | Role::ComboBox | Role::SpinButton | Role::Slider
        );
        if !typed && !n.supports_action(Action::Click) {
            continue;
        }
        // What a text box holds isn't what it's for.
        let named = said(n.label()) || !n.labelled_by().is_empty() || !typed && said(n.value());
        if n.role() != Role::Unknown && named {
            continue;
        }
        let r = n
            .bounds()
            .map_or(egui::Rect::NOTHING, |b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)));
        let mut written = Vec::new();
        for s in shapes {
            texts_in(&s.shape, r, &mut written);
        }
        // The one on top: the others are under it, in another window.
        let on = written.pop().map_or_else(|| format!("{:.0}x{:.0}", r.width(), r.height()), |w| format!("{w:?}"));
        out.push(format!("{:?} {:?} {on}", n.role(), n.label().unwrap_or("?")));
    }
    out
}

/// What's written that no node over it says: seen, and never heard.
fn unsaid(nodes: &[(NodeId, Node)], shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let mut said: Vec<(egui::Rect, String)> = Vec::new();
    for (_, n) in nodes {
        let Some(b) = n.bounds() else { continue };
        let r = egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)).expand(4.0);
        let words = [n.label(), n.value(), n.description(), n.placeholder()].into_iter().flatten().map(plain).collect::<Vec<_>>().join("|");
        if !words.is_empty() {
            said.push((r, words));
        }
    }
    let mut out = Vec::new();
    let mut texts = Vec::new();
    for s in shapes {
        written(&s.shape, s.clip_rect, &mut texts);
    }
    for (at, text) in texts {
        // As far as it's shown: a name cut short is said whole.
        let words = plain(text.trim_end_matches('…'));
        // A letter alone is a mark (a day's, a person's initials beside their name).
        if words.chars().count() > 2 && !said.iter().any(|(r, s)| r.contains(at) && s.contains(&words)) {
            out.push(format!("written, never said: {:?}", text.chars().take(70).collect::<String>()));
        }
    }
    out
}

/// The texts of `shape` in sight, whole, each with its middle.
fn written(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(egui::Pos2, String)>) {
    match shape {
        egui::Shape::Vec(v) => v.iter().for_each(|s| written(s, clip, out)),
        egui::Shape::Text(t) => {
            let r = t.galley.rect.translate(t.pos.to_vec2());
            // Whole: one cut by the edge of what scrolls is said once it's scrolled to.
            if clip.expand(1.0).contains_rect(r.shrink(1.0)) {
                out.push((r.center(), t.galley.text().to_string()));
            }
        }
        _ => {}
    }
}

/// The node `top` and every one under it.
fn within(nodes: &[(NodeId, Node)], top: NodeId) -> HashSet<NodeId> {
    let children: HashMap<NodeId, &[NodeId]> = nodes.iter().map(|(id, n)| (*id, n.children())).collect();
    let (mut found, mut next) = (HashSet::new(), vec![top]);
    while let Some(id) = next.pop() {
        if found.insert(id) {
            next.extend(children.get(&id).copied().unwrap_or_default());
        }
    }
    found
}

/// The texts of `shape` written within `r`.
fn texts_in(shape: &egui::Shape, r: egui::Rect, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Vec(v) => v.iter().for_each(|s| texts_in(s, r, out)),
        egui::Shape::Text(t) if r.contains(t.pos + t.galley.rect.center().to_vec2()) => out.push(t.galley.text().to_string()),
        _ => {}
    }
}

/// Everything the tour draws can be named by a screen reader.
#[test]
fn everything_the_tour_draws_says_what_it_is() {
    listen();
    tour();
    let heard = heard();
    let list: Vec<String> = heard.iter().map(|(m, place)| format!("{place}: {m}")).collect();
    assert!(heard.is_empty(), "{} controls a screen reader can't name:\n{}", heard.len(), list.join("\n"));
}

/// Every conversation of the sample, in Talk, Teams and Webex: what's written in its bubbles and in
/// the list is heard too. (The text of a bubble was only drawn: a screen reader found nothing in it.)
#[test]
fn everything_said_in_a_conversation_is_heard() {
    let (mut a, dir, _asked) = windows::sample_chats::with_chats("heard-chats");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut unheard = Vec::new();
    for (module, open) in [("talk", "talk.open"), ("teams", "teams.open"), ("webex", "webex.open")] {
        a.run("view.module", json!({"name": module}));
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let rooms: Vec<String> = match module {
            "talk" => a.session.talk_chats.rows.iter().map(|r| r.id.clone()).collect(),
            "teams" => a.session.teams.rows.iter().map(|r| r.id.clone()).collect(),
            _ => a.session.webex_chats.rows.iter().map(|r| r.id.clone()).collect(),
        };
        assert!(!rooms.is_empty(), "{module}");
        for room in rooms {
            a.run(open, json!({"chat": room}));
            for _ in 0..4 {
                frame(&ctx, &mut a, vec![]);
            }
            let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| a.ui(ui));
            out.textures_delta.clear();
            let nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
            // The rail's own short name, said there in full; a thread's line, said in other words.
            let other = |u: &String| u.contains("\"NC Talk\"") || u.contains(" replies · ") || u.contains("1 reply · ");
            unheard.extend(unsaid(&nodes, &out.shapes).into_iter().filter(|u| !other(u)).map(|u| format!("{module} {room}: {u}")));
            unheard.extend(mute(&nodes, &out.shapes).into_iter().map(|u| format!("{module} {room}: nameless {u}")));
        }
    }
    assert!(unheard.is_empty(), "{} never heard:\n{}", unheard.len(), unheard.join("\n"));
    let _ = std::fs::remove_dir_all(dir);
}
