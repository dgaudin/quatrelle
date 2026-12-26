// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Conditional formatting: the person's rules in their order, each shown as it makes a message
//! look, turned on or off, moved, changed and deleted, Quatrelle's own looks after them; and the
//! form of a rule: what a message is, the tests of a mail rule the list can answer, and the look.

use std::collections::BTreeSet;

use quatrelle_engine::{FORMATTING_MAX, FieldId, FormatLook, FormatRule, MailState};

use super::*;

/// A rule being written.
#[derive(Clone, Debug, Default)]
pub struct FormatForm {
    /// The rule being changed (`None`: a new one).
    pub index: Option<usize>,
    pub name: String,
    pub enabled: bool,
    pub states: BTreeSet<MailState>,
    pub conditions: Vec<RuleCond>,
    pub look: FormatLook,
    pub error: Option<String>,
}

/// The colours offered, by name; the command takes the categories' others too.
const COLORS: [&str; 8] = ["Red", "Orange", "Green", "Blue", "Purple", "Yellow", "Teal", "Pink"];

/// The tests the list answers without reading the message.
fn offered(t: RuleTest) -> bool {
    !matches!(t, RuleTest::Body | RuleTest::SubjectOrBody | RuleTest::Header | RuleTest::MeetingRequest)
}

impl FormatForm {
    fn new() -> FormatForm {
        FormatForm { enabled: true, ..Default::default() }
    }

    pub(crate) fn of(index: usize, r: &FormatRule) -> FormatForm {
        FormatForm {
            index: Some(index),
            name: r.name.clone(),
            enabled: r.enabled,
            states: r.states.clone(),
            conditions: r.conditions.iter().map(RuleCond::of).collect(),
            look: r.look.clone(),
            error: None,
        }
    }

    /// Its contacts fields, each with its text.
    pub(crate) fn people_fields(&self) -> Vec<(FieldId, &str)> {
        self.conditions.iter().enumerate().filter_map(|(i, c)| rule_field(i, c.test).map(|f| (f, c.text.as_str()))).collect()
    }

    /// The rule it says, or what it lacks.
    fn rule(&self) -> Result<FormatRule, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(tl!("Give the rule a name").into());
        }
        if self.states.is_empty() && self.conditions.is_empty() {
            return Err(tl!("Add what the rule looks at").into());
        }
        let conditions = self.conditions.iter().map(RuleCond::condition).collect::<Result<Vec<_>, _>>()?;
        if self.look == FormatLook::default() {
            return Err(tl!("Choose how these messages look").into());
        }
        Ok(FormatRule { name: name.to_string(), enabled: self.enabled, states: self.states.clone(), conditions, look: self.look.clone() })
    }
}

/// The rules as they'll be, for the command.
fn set(rules: &[FormatRule]) -> serde_json::Value {
    json!({"rules": rules})
}

/// `text` as a message the rule holds for looks.
fn sample(text: &str, l: &FormatLook, t: &Tokens) -> RichText {
    let ground = l.fill.map(|c| theme::category_wash(t, theme::category_color(c, t.dark)));
    let color = l.color.map_or(t.text, |c| theme::readable_on(t, theme::category_color(c, t.dark), ground.unwrap_or(t.surface)));
    let mut r = RichText::new(text).font(if l.bold { theme::bold(13.0) } else { theme::regular(13.0) }).color(color);
    if let Some(g) = ground {
        r = r.background_color(g);
    }
    if l.italic {
        r = r.italics();
    }
    if l.strike { r.strikethrough() } else { r }
}

/// What a rule looks at, in a line.
fn said(s: &Session, r: &FormatRule) -> String {
    let states = r.states.iter().map(|x| tl!(x.label()).to_string());
    states.chain(r.conditions.iter().map(|c| say_condition(c, Some(&s.clock)))).collect::<Vec<_>>().join(&format!(" {} ", tl!("and")))
}

/// The rules; whether it stays open.
pub(super) fn draw_list(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let width = 520.0_f32.min(ui.ctx().content_rect().width() - 80.0);
    ui.set_width(width);
    title(ui, t, "Conditional formatting");
    let intro = tl!("How messages look in the list, by what they are. Every rule that holds counts; the first one that gives a color keeps it.");
    ui.add(egui::Label::new(RichText::new(intro).color(t.dim)).wrap());
    ui.add_space(8.0);
    let rules = &s.prefs.formatting;
    let mut next: Option<Vec<FormatRule>> = None;
    egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
        if rules.is_empty() {
            ui.label(RichText::new(tl!("No rule of yours yet")).color(t.faint));
        }
        for (i, r) in rules.iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    let mut on = r.enabled;
                    let tick = ui.add(egui::Checkbox::without_text(&mut on)).on_hover_text(tl!("On / off"));
                    named(ui, &tick, &r.name);
                    let mut change = |f: &mut dyn FnMut(&mut Vec<FormatRule>)| {
                        let mut all = rules.clone();
                        f(&mut all);
                        next = Some(all);
                    };
                    if tick.clicked() {
                        change(&mut |all| all.iter_mut().skip(i).take(1).for_each(|r| r.enabled = on));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add_space(12.0);
                        if widgets::tiny_icon_button(ui, Icon::Delete, "Delete", t).clicked() {
                            change(&mut |all| drop(all.remove(i)));
                        }
                        if widgets::tiny_icon_button(ui, Icon::Drafts, "Edit", t).clicked() {
                            acts.push(Action::Dialog(Dialog::EditFormat(Box::new(FormatForm::of(i, r)))));
                        }
                        let last = i + 1 >= rules.len();
                        if ui.add_enabled_ui(!last, |ui| widgets::tiny_icon_button(ui, Icon::ChevronDown, "Move down", t)).inner.clicked() {
                            change(&mut |all| all.swap(i, i + 1));
                        }
                        if ui.add_enabled_ui(i > 0, |ui| widgets::tiny_icon_button(ui, Icon::ChevronUp, "Move up", t)).inner.clicked() {
                            change(&mut |all| all.swap(i, i - 1));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let what = said(s, r);
                            ui.add(egui::Label::new(sample(&r.name, &r.look, t)).truncate()).on_hover_text(what.as_str());
                            ui.add(egui::Label::new(RichText::new(what.as_str()).color(t.dim).small()).truncate());
                        });
                    });
                });
            });
        }
    });
    if let Some(next) = next {
        acts.push(Action::Run("view.formatting", set(&next)));
    }
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("Quatrelle's own")).color(t.dim).small().strong());
    for (key, on, words) in [
        ("unread", s.prefs.unread_look, tl!("Unread mail in bold, in the color of Quatrelle")),
        ("expired", s.prefs.expired_look, tl!("Mail that has expired, dim and struck through")),
    ] {
        let mut on = on;
        if ui.checkbox(&mut on, words).clicked() {
            acts.push(Action::Run("view.formatting", json!({key: on})));
        }
    }
    ui.add_space(10.0);
    button_row(ui, |ui| {
        let keep = !ui.button(tl!("Close")).clicked() && !enter(ui);
        if ui.add_enabled(rules.len() < FORMATTING_MAX, egui::Button::new(tl!("New rule…"))).clicked() {
            acts.push(Action::Dialog(Dialog::EditFormat(Box::new(FormatForm::new()))));
        }
        keep
    })
}

/// A colour, by name and in itself, or none.
fn color_pick(ui: &mut Ui, id: &str, label: &str, chosen: &mut Option<u8>, t: &Tokens) {
    let shown = |c: Option<u8>| match c {
        None => RichText::new(crate::i18n::tc("color", "None")),
        Some(c) => {
            let name = COLORS.get(usize::from(c)).map_or_else(|| tf!("Color {n}", n = c), |n| tl!(n).to_string());
            RichText::new(format!("■ {name}")).color(theme::readable_on(t, theme::category_color(c, t.dark), t.surface))
        }
    };
    let l = ui.label(label);
    egui::ComboBox::from_id_salt(id)
        .width(130.0)
        .selected_text(shown(*chosen))
        .show_ui(ui, |ui| {
            for c in std::iter::once(None).chain((0..COLORS.len()).map(|c| u8::try_from(c).ok())) {
                ui.selectable_value(chosen, c, shown(c));
            }
        })
        .response
        .labelled_by(l.id);
}

/// The form of a rule; whether it stays open.
pub(super) fn draw_rule(ui: &mut Ui, f: &mut FormatForm, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let width = 540.0_f32.min(ui.ctx().content_rect().width() - 80.0);
    ui.set_width(width);
    title(ui, t, if f.index.is_some() { "Edit rule" } else { "New rule" });
    ui.horizontal(|ui| {
        let l = ui.label(tl!("Name"));
        ui.add(egui::TextEdit::singleline(&mut f.name).char_limit(200).desired_width(400.0_f32.min(width - 90.0))).labelled_by(l.id);
    });
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("When a message is all of these")).strong());
    ui.horizontal_wrapped(|ui| {
        for x in MailState::ALL {
            let mut on = f.states.contains(&x);
            if ui.checkbox(&mut on, tl!(x.label())).clicked() {
                if on {
                    f.states.insert(x);
                } else {
                    f.states.remove(&x);
                }
            }
        }
    });
    let directory = s.directory_account(None);
    tests_rows(ui, &mut f.conditions, offered, 0, s, people, directory.as_deref(), Widths::of(width), t, acts);
    if ui.button(tl!(if f.conditions.is_empty() { "+ Add a condition" } else { "+ Add another condition" })).clicked() {
        f.conditions.push(RuleCond::default());
    }
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("It looks like this")).strong());
    ui.horizontal_wrapped(|ui| {
        color_pick(ui, "format-color", tl!("Text"), &mut f.look.color, t);
        color_pick(ui, "format-fill", tl!("Background"), &mut f.look.fill, t);
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut f.look.bold, tl!("Bold"));
        ui.checkbox(&mut f.look.italic, tl!("Italic"));
        ui.checkbox(&mut f.look.strike, tl!("Strikethrough"));
    });
    let words = if f.name.trim().is_empty() { tl!("A message in the list") } else { f.name.trim() };
    ui.add(egui::Label::new(sample(words, &f.look, t)).truncate());
    let hint = tl!("A screen reader says the rule's name. A color too pale or too dark to read is adjusted.");
    ui.add(egui::Label::new(RichText::new(hint).color(t.dim).small()).wrap());
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let (ok, cancel) = buttons(ui, t, "Save", true);
    if ok {
        match f.rule() {
            Err(e) => f.error = Some(e),
            Ok(rule) => {
                f.error = None;
                let mut rules = s.prefs.formatting.clone();
                match f.index.and_then(|i| rules.get_mut(i)) {
                    Some(slot) => *slot = rule,
                    None => rules.push(rule),
                }
                acts.push(Action::Submit("view.formatting", set(&rules)));
            }
        }
    }
    !cancel
}
