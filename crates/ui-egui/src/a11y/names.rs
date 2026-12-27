// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The names of a form's fields. A sighted person knows what a box is for by the words beside
//! it: those are its name to a screen reader too, unless it was given one. Read from where they
//! are drawn: on its line, before it (after it, in a language read from the right), else just
//! above it; failing those, by the grey words the box holds while empty. A box for a day and one
//! for a time say which: two of them often share the words before them.
//!
//! What is hostile here: a message, a chat, a shared calendar are drawn in the same window, and a
//! line of theirs at a field's height isn't its name (« Password », beside the box for a new
//! task). Only the words laid out with the field count: [`FORM`].

use std::collections::HashMap;

use egui::Rect;
use egui::accesskit::{Node, NodeId, Role};

/// How far before a field its words can be, and how far above.
const BESIDE: f32 = 320.0;
const ABOVE: f32 = 30.0;
/// How many of the boxes round a field its words can be in: its row, its form. What another pane
/// shows is much further (the panes only meet at the window).
const FORM: usize = 4;
/// Words longer than this are an explanation: the shorter ones over them are the name.
const LONG: usize = 48;

/// A field one types in or picks a value of.
fn is_field(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::PasswordInput
            | Role::ComboBox
            | Role::SpinButton
            | Role::Slider
            | Role::CheckBox
    )
}

fn worded(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// The words of a node that can name the field beside it: a label's, or a box's or a choice's
/// before it ("Remind me" before how long before).
fn words(n: &Node) -> Option<&str> {
    let words = match n.role() {
        Role::Label => worded(n.value()),
        Role::CheckBox | Role::RadioButton => worded(n.label()),
        _ => None,
    }?;
    // A mark between two fields ("–", ":") names neither.
    words.chars().any(char::is_alphanumeric).then_some(words)
}

fn rect(n: &Node) -> Option<Rect> {
    let b = n.bounds()?;
    let r = Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
    r.is_positive().then_some(r)
}

/// Every nameless field among `nodes` takes its name from the words beside it.
pub(super) fn fields(nodes: &mut [(NodeId, Node)]) {
    let nameless = |n: &Node| is_field(n.role()) && worded(n.label()).is_none() && n.labelled_by().is_empty();
    if !nodes.iter().any(|(_, n)| nameless(n)) {
        return;
    }
    let tree = Tree::of(nodes);
    let said: Vec<(NodeId, Rect, &str)> = nodes.iter().filter_map(|(id, n)| Some((*id, rect(n)?, words(n)?))).collect();
    let rtl = crate::i18n::current().rtl();
    // Its name, and what is said of it under that.
    let mut found: Vec<(usize, String, Option<String>)> = Vec::new();
    for (i, (id, n)) in nodes.iter().enumerate().filter(|(_, (_, n))| nameless(n)) {
        let form = tree.form(*id);
        let near: Vec<(Rect, &str)> = said.iter().filter(|(w, ..)| tree.is_in(*w, &form)).map(|(_, r, s)| (*r, *s)).collect();
        let Some(r) = rect(n) else { continue };
        let grey = worded(n.placeholder());
        let part = grey.and_then(part);
        let grey = grey.filter(|_| part.is_none());
        let over = above(r, &near, rtl);
        let name = tree
            .group(*id, nodes)
            .or_else(|| before(r, &near, rtl, BESIDE))
            .or_else(|| grey.filter(|g| !is_example(g)))
            .or(over.map(|(name, _)| name))
            // A setting's box is at the far end of its row.
            .or_else(|| before(r, &near, rtl, f32::INFINITY))
            .or(grey)
            .or(part);
        let Some(name) = name else { continue };
        let name = name.trim_end_matches([':', '：', ' ', '\u{a0}']);
        let told = over.filter(|(of, _)| *of == name).and_then(|(_, told)| told).map(str::to_string);
        found.push((i, part.filter(|p| *p != name).map_or_else(|| name.to_string(), |p| format!("{name}, {p}")), told));
    }
    for (i, name, told) in found {
        if let Some((_, n)) = nodes.get_mut(i) {
            n.set_label(name);
            if let Some(told) = told.filter(|_| n.description().is_none()) {
                n.set_description(told);
            }
        }
    }
}

/// Whether a box's grey words are an example of what goes in it (`imap.example.com`), not what it's for.
fn is_example(grey: &str) -> bool {
    !grey.contains(char::is_whitespace) && grey.contains(['.', '@', '/', ':', '-'])
}

/// What a box holds, for one whose grey words show how to write it: a day, or a time.
fn part(grey: &str) -> Option<&'static str> {
    if grey == tl!("YYYY-MM-DD") {
        return Some(tl!("Day"));
    }
    let time =
        grey.split_once(':').is_some_and(|(h, m)| [h, m].iter().all(|x| x.len() == 2 && x.chars().all(|c| c.is_ascii_digit() || "HM".contains(c))));
    time.then(|| tl!("Time"))
}

/// Of the words `said`, those on the line of a field at `r`, before it, at most `far` away: the
/// ones that start nearest it, the upper ones of two lines that start together (a setting's
/// name, over what is said of it).
fn before<'a>(r: Rect, said: &[(Rect, &'a str)], rtl: bool, far: f32) -> Option<&'a str> {
    let mut best: Option<(f32, Rect, &str)> = None;
    for &(w, s) in said {
        let (gap, start) = if rtl { (w.left() - r.right(), w.right() - r.right()) } else { (r.left() - w.right(), r.left() - w.left()) };
        // A tall box's words are level with its top.
        let level = w.center().y >= r.top() - 2.0 && w.center().y <= r.bottom().min(r.top() + 40.0);
        if !level || !(-1.0..=far).contains(&gap) {
            continue;
        }
        let nearer = best.is_none_or(|(d, b, _)| if (start - d).abs() <= 4.0 { w.top() < b.top() } else { start < d });
        if nearer {
            best = Some((start, w, s));
        }
    }
    best.map(|(.., s)| s)
}

/// Of the words `said`, those just above a field at `r`, lined up with it; when they're long, they
/// explain it, and the ones over them are its name.
fn above<'a>(r: Rect, said: &[(Rect, &'a str)], rtl: bool) -> Option<(&'a str, Option<&'a str>)> {
    let over = |r: Rect| {
        let lined = move |w: &Rect| if rtl { (r.right() - w.right()).abs() <= 12.0 } else { (w.left() - r.left()).abs() <= 12.0 };
        let up = move |w: &Rect| r.top() - w.bottom();
        said.iter().filter(move |(w, _)| lined(w) && (-1.0..=ABOVE).contains(&up(w))).min_by(|a, b| up(&a.0).total_cmp(&up(&b.0))).copied()
    };
    let (w, s) = over(r)?;
    let long = |s: &str| s.chars().count() > LONG;
    let name = over(w).filter(|(_, n)| long(s) && !long(n)).map(|(_, n)| n);
    Some(name.map_or((s, None), |name| (name, Some(s))))
}

/// Which box each node is laid out in.
struct Tree {
    parents: HashMap<NodeId, NodeId>,
    /// The groups that have a name, by their place among the nodes.
    groups: HashMap<NodeId, usize>,
}

impl Tree {
    fn of(nodes: &[(NodeId, Node)]) -> Tree {
        let named = |n: &Node| n.role() == Role::Group && worded(n.label()).is_some();
        Tree {
            parents: nodes.iter().flat_map(|(id, n)| n.children().iter().map(|c| (*c, *id))).collect(),
            groups: nodes.iter().enumerate().filter(|(_, (_, n))| named(n)).map(|(i, (id, _))| (*id, i)).collect(),
        }
    }

    /// The boxes round `id`, from the nearest, the window left out.
    fn over(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let root = egui::accesskit_root_id().accesskit_id();
        // As deep as a tree is, at most: a damaged one can't hold the frame.
        std::iter::successors(self.parents.get(&id).copied(), |at| self.parents.get(at).copied()).take_while(move |at| *at != root).take(256)
    }

    /// The boxes a field's words can be in with it.
    fn form(&self, id: NodeId) -> Vec<NodeId> {
        self.over(id).take(FORM).collect()
    }

    fn is_in(&self, id: NodeId, form: &[NodeId]) -> bool {
        self.over(id).any(|at| form.contains(&at))
    }

    /// The name of the group just over `id` (a setting's controls): not of one further up, which
    /// is the name of more than the field.
    fn group<'a>(&self, id: NodeId, nodes: &'a [(NodeId, Node)]) -> Option<&'a str> {
        let (_, n) = self.over(id).take(3).find_map(|at| self.groups.get(&at)).and_then(|i| nodes.get(*i))?;
        worded(n.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a screen reader calls the fields of the form `ui`, in the order drawn.
    fn called(mut ui: impl FnMut(&mut egui::Ui)) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut nodes = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(Default::default(), |root| ui(root));
            out.textures_delta.clear();
            nodes = out.platform_output.accesskit_update.expect("AccessKit is on").nodes;
        }
        fields(&mut nodes);
        let mut found: Vec<(i32, i32, String)> = nodes
            .iter()
            .filter(|(_, n)| is_field(n.role()))
            .filter_map(|(_, n)| rect(n).map(|r| (r.top() as i32, r.left() as i32, n.label().unwrap_or("?").to_string())))
            .collect();
        found.sort();
        found.into_iter().map(|(.., s)| s).collect()
    }

    fn typed(ui: &mut egui::Ui) {
        ui.add(egui::TextEdit::singleline(&mut String::new()).desired_width(80.0));
    }

    /// The words before a field name it, those above it else, and never those of the field before.
    #[test]
    fn a_field_is_called_by_the_words_beside_it() {
        let got = called(|ui| {
            ui.horizontal(|ui| {
                ui.label("Start:");
                typed(ui);
                ui.label("–");
                typed(ui);
                ui.label("End");
                typed(ui);
            });
            ui.add_space(60.0);
            ui.label("Passphrase");
            typed(ui);
            ui.add_space(60.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut true, "Remind me");
                egui::ComboBox::from_id_salt("when").selected_text("15 minutes before").show_ui(ui, |_| {});
            });
        });
        assert_eq!(got, ["Start", "Start", "End", "Passphrase", "Remind me", "Remind me"]);
    }

    /// A setting's box, at the far end of its row, goes by the setting's name, not by what is
    /// said of it under that; a box under an explanation, by the name over it.
    #[test]
    fn a_settings_box_goes_by_its_name_not_by_what_is_said_of_it() {
        let got = called(|ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(egui::RichText::new("Keep mail").size(11.0));
                    ui.label(egui::RichText::new("Older mail stays on the server, and is read from there.").size(9.0));
                });
                ui.add_space(500.0);
                ui.add_sized((80.0, 28.0), egui::TextEdit::singleline(&mut String::new()));
            });
            ui.add_space(60.0);
            ui.label("Blocked senders");
            ui.label("Mail from these addresses and domains goes to Junk Email as it arrives.");
            typed(ui);
        });
        assert_eq!(got, ["Keep mail", "Blocked senders"]);
        // What's said of it is its description.
        let (name, told) =
            (Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(80.0, 14.0)), Rect::from_min_size(egui::pos2(0.0, 18.0), egui::vec2(300.0, 14.0)));
        let long = "Mail from these addresses and domains goes to Junk Email as it arrives.";
        let field = Rect::from_min_size(egui::pos2(0.0, 36.0), egui::vec2(200.0, 26.0));
        assert_eq!(above(field, &[(name, "Blocked senders"), (told, long)], false), Some(("Blocked senders", Some(long))));
    }

    /// Of a day and a time after the same words, each says which it is.
    #[test]
    fn a_day_and_a_time_say_which_they_are() {
        let got = called(|ui| {
            ui.horizontal(|ui| {
                ui.label("Start time");
                ui.add(egui::TextEdit::singleline(&mut String::new()).hint_text("YYYY-MM-DD").desired_width(80.0));
                ui.add(egui::TextEdit::singleline(&mut String::new()).hint_text("09:00").desired_width(80.0));
            });
        });
        assert_eq!(got, ["Start time, Day", "Start time, Time"]);
    }

    /// The grey words of an empty box name it when nothing is written beside it, or in another
    /// window than its own.
    #[test]
    fn grey_words_name_a_field_with_nothing_beside_it() {
        let got = called(|ui| {
            egui::Area::new(egui::Id::unique("over")).fixed_pos((100.0, 10.0)).show(ui.ctx(), |ui| {
                ui.add(egui::TextEdit::singleline(&mut String::new()).hint_text("Search people").desired_width(80.0));
            });
            ui.label("Inbox");
        });
        assert_eq!(got, ["Search people"]);
    }

    /// A name given is kept, whatever is written beside the field.
    #[test]
    fn a_name_given_is_kept() {
        let got = called(|ui| {
            ui.horizontal(|ui| {
                ui.label("14:00");
                let r = ui.add(egui::TextEdit::singleline(&mut String::new()).desired_width(80.0));
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_label("End time"));
            });
        });
        assert_eq!(got, ["End time"]);
    }
}
