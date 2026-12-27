// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: categories, rules, Search Folders, Quick Steps and saved views (`organize/views.rs`).

use super::*;
use crate::dialogs::people_field::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field};
use quatrelle_engine::model::addr::{matched, matched_text};
use quatrelle_engine::model::search::from_people;

mod columns;
mod deleted;
mod follow_up;
mod formatting;
mod quick_step;
mod rule_ask;
mod rule_form;
mod views;

pub(crate) use columns::mail_column_menu;
pub use follow_up::*;
pub use formatting::*;
pub use quick_step::*;
pub use rule_ask::*;
pub use rule_form::*;
pub use views::*;

/// A change of a rule the server keeps, waiting for the user to agree to Outlook's copy of the
/// account's rules being replaced (issue #214): a command run, or the rule's form opened.
#[derive(Clone, Debug)]
pub enum RuleChange {
    Run(&'static str, serde_json::Value),
    Edit(Box<RuleForm>),
}

impl RuleChange {
    /// The change made: its command run, or its form opened.
    fn action(self) -> Action {
        match self {
            RuleChange::Run(cmd, params) => Action::Run(cmd, params),
            RuleChange::Edit(form) => Action::Dialog(Dialog::EditRule(form)),
        }
    }
}

/// A change of one of an account's rules on the server, as its buttons make it: at once, or,
/// while Outlook keeps its own copy of an Exchange account's rules (Exchange changes none of them
/// while it's there), once the user has agreed to the copy being replaced, asked first (issue
/// #214: refused, the change had to be made again after). `back`: made from the Rules dialog,
/// which comes back after the question.
pub(crate) fn server_rule_change(s: &Session, account: &str, change: RuleChange, back: bool) -> Action {
    if s.outlook_rules_copy_kept(account) {
        let email = s.account(account).map(|a| a.config.email.clone()).unwrap_or_default();
        return Action::Dialog(Dialog::ReplaceOutlookRules { account: account.to_string(), email, then: Some(change), back });
    }
    change.action()
}

/// Follow Up › Custom… and Add Reminder… (`follow_up.rs`).
fn draw_follow_up(ui: &mut Ui, d: &mut Dialog, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    follow_up::draw(ui, d, s, t, acts)
}

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::FollowUp(..) => draw_follow_up(ui, d, s, t, acts),
        Dialog::NewCategory { name, color, error } => {
            ui.set_width(340.0);
            title(ui, t, "New category");
            let r = ui.add(egui::TextEdit::singleline(name).hint_text(tl!("Name")).desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            ui.horizontal_wrapped(|ui| {
                for c in 0..quatrelle_engine::model::organize::CATEGORY_COLORS {
                    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::click());
                    widgets::swatch(&resp, *color == c, usize::from(c) + 1);
                    if resp.hovered() {
                        ui.painter().circle_filled(rect.center(), 11.0, t.hover);
                    }
                    ui.painter().circle_filled(rect.center(), 8.0, theme::category_color(c, t.dark));
                    if *color == c {
                        ui.painter().circle_stroke(rect.center(), 10.0, egui::Stroke::new(2.0, t.text));
                    }
                    if resp.clicked() {
                        *color = c;
                    }
                }
            });
            if let Some(e) = error {
                ui.label(RichText::new(e.as_str()).color(t.danger).small());
            }
            let ready = !name.trim().is_empty();
            let (ok, cancel) = buttons(ui, t, "Create", ready);
            if ok {
                *error = None;
                acts.push(Action::Submit("category.create", json!({"name": name.trim(), "color": color})));
            }
            !cancel
        }
        Dialog::ReplaceOutlookRules { account, email, then, back } => {
            ui.set_width(440.0);
            title(ui, t, "Replace Outlook's copy of the rules?");
            ui.label(RichText::new(email.as_str()).color(t.dim));
            ui.add_space(4.0);
            // A change asked for waits on the answer (issue #214): said first.
            if then.is_some() {
                ui.label(RichText::new(tl!("Exchange makes this change only once Outlook's own copy of the rules is replaced.")));
                ui.add_space(2.0);
            }
            ui.label(RichText::new(tl!(
                "Outlook keeps a copy of this mailbox's rules, and Exchange won't change them while it's there. Replacing it lets Quatrelle change them. The rules Outlook keeps turned off, or runs only while it's open on a computer, will be lost for good; the rules on the server stay."
            )));
            // Enter cancels: what's lost can't be brought back.
            let (ok, cancel) = danger_buttons(ui, t, "Replace", true);
            let edit = matches!(then, Some(RuleChange::Edit(_)));
            if ok {
                acts.push(Action::Run("rules.replaceOutlookCopy", json!({"account": account})));
                // The change after it, on the account's connection: its own request removes the copy.
                if let Some(change) = then.take() {
                    acts.push(change.action());
                }
            }
            // A rule's form opened stays; the Rules dialog comes back otherwise.
            if (cancel || (ok && !edit)) && *back {
                acts.push(Action::Dialog(Dialog::Rules));
            }
            !(ok || cancel)
        }
        Dialog::Rules => {
            ui.set_width(560.0);
            title(ui, t, "Rules");
            ui.label(RichText::new(tl!("Rules run on new mail as it arrives in an Inbox, in this order.")).color(t.dim).small());
            ui.add_space(6.0);
            // Exchange refuses every change while Outlook keeps its own copy of the rules: said,
            // with the way out.
            for a in s.accounts.iter().filter(|a| s.outlook_keeps_rules(&a.config.id)) {
                egui::Frame::new().fill(t.warn.gamma_multiply(0.15)).corner_radius(6).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let text = tf!(
                        "Exchange won't change the rules of the account {email} while Outlook keeps its own copy of them.",
                        email = a.config.email
                    );
                    ui.label(RichText::new(text).color(t.text));
                    if ui.button(tl!("Replace Outlook's copy…")).clicked() {
                        acts.push(Action::Dialog(Dialog::ReplaceOutlookRules {
                            account: a.config.id.clone(),
                            email: a.config.email.clone(),
                            then: None,
                            back: true,
                        }));
                    }
                });
                ui.add_space(6.0);
            }
            // Another program made its own Sieve filters the ones that run (issue #243): the
            // account's rules on the server stopped. Said, with the way back.
            for a in s.accounts.iter().filter(|a| s.rules_not_running.contains(&a.config.id)) {
                egui::Frame::new().fill(t.warn.gamma_multiply(0.15)).corner_radius(6).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tf!("On the server: {account}", account = a.config.email)).color(t.text).strong());
                    ui.label(
                        RichText::new(tl!(
                            "These rules aren't running: another program made its own filters the ones that run. Run them again here, with that program's."
                        ))
                        .color(t.text),
                    );
                    if ui.button(tl!("Run my rules again")).clicked() {
                        acts.push(Action::Run("rules.server.resume", json!({"account": a.config.id})));
                    }
                });
                ui.add_space(6.0);
            }
            // Many rules: a box to find one by its name or what it does.
            let find_id = egui::Id::unique("rules-find");
            let mut find: String = ui.ctx().data(|d| d.get_temp(find_id)).unwrap_or_default();
            if s.rules.len() > 6 {
                ui.add(egui::TextEdit::singleline(&mut find).hint_text(tl!("Find a rule")).desired_width(f32::INFINITY));
                ui.ctx().data_mut(|d| d.insert_temp(find_id, find.clone()));
                ui.add_space(4.0);
            }
            let needle = find.trim().to_lowercase();
            if s.rules.is_empty() {
                ui.label(RichText::new(tl!("No rules yet.")).color(t.faint));
            }
            // The rule just deleted, with Undo (deleting one asks nothing first): put back where
            // it was, the list as it was set again.
            if let Some((name, rules)) = deleted::last::<(String, Vec<Rule>)>(ui, "rules")
                && deleted::undo_line(ui, t, &name)
            {
                deleted::forget::<(String, Vec<Rule>)>(ui, "rules");
                acts.push(Action::Run("rules.set", json!({"rules": rules})));
            }
            let mut rules = s.rules.clone();
            let mut changed = false;
            let mut remove = None;
            // A rule moved up or down the list (they run in its order): from where, to where.
            let mut moved: Option<(usize, usize)> = None;
            let mut shown = 0usize;
            // One line a rule (its switch, name, what it does, and its buttons as icons), in a
            // list that scrolls past a dozen or so.
            egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).show(ui, |ui| {
                // With the find box, a steady height, so the dialog doesn't jump while typing.
                let steady = s.rules.len() > 6;
                egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, !steady]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, r) in rules.iter_mut().enumerate() {
                        let what = describe(s, r);
                        if !needle.is_empty() && !r.name.to_lowercase().contains(&needle) && !what.to_lowercase().contains(&needle) {
                            continue;
                        }
                        let (row, hover) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                        if hover.hovered() {
                            ui.painter().rect_filled(row, 0.0, t.hover_row);
                        } else if shown % 2 == 1 {
                            ui.painter().rect_filled(row, 0.0, t.chrome);
                        }
                        shown += 1;
                        let mut inner = ui.new_child(
                            egui::UiBuilder::new().max_rect(row.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        let ui = &mut inner;
                        // One a later version made is kept, and does nothing here: not to turn
                        // on, change or run.
                        let ours = r.aside.is_none();
                        changed |= ui.add_enabled(ours, egui::Checkbox::without_text(&mut r.enabled)).on_hover_text(tl!("On / off")).changed();
                        // The account's server can run it while Quatrelle is closed (Exchange's
                        // inbox rules, or an IMAP account's Sieve script; the dialog says when it
                        // can't).
                        let can_server = ours && !r.sent && r.account.as_deref().is_some_and(|a| s.server_kind(a).is_some());
                        if can_server {
                            changed |= ui.checkbox(&mut r.server, "").on_hover_text(tl!("Also run on the server")).changed();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Apart enough that Delete isn't hit for Edit beside it.
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if widgets::tiny_icon_button(ui, Icon::Delete, "Delete", t).clicked() {
                                remove = Some(i);
                            }
                            if ours && widgets::tiny_icon_button(ui, Icon::Drafts, "Edit", t).clicked() {
                                acts.push(Action::Dialog(Dialog::EditRule(Box::new(RuleForm::from_rule(i, r)))));
                            }
                            if ours && !r.sent && widgets::tiny_icon_button(ui, Icon::Sync, "Run now", t).clicked() {
                                acts.push(Action::Run("rules.run", json!({"index": i, "inbox": true})));
                            }
                            let last = i + 1 >= s.rules.len();
                            if ui.add_enabled_ui(!last, |ui| widgets::tiny_icon_button(ui, Icon::ChevronDown, "Move down", t)).inner.clicked() {
                                moved = Some((i, i + 1));
                            }
                            if ui.add_enabled_ui(i > 0, |ui| widgets::tiny_icon_button(ui, Icon::ChevronUp, "Move up", t)).inner.clicked() {
                                moved = i.checked_sub(1).map(|to| (i, to));
                            }
                            ui.add_space(6.0);
                            // The server wouldn't take it: said here with why, until it's
                            // changed (then it's sent again).
                            if let Some(why) = &r.refused {
                                ui.label(RichText::new(tl!("Refused by the server")).color(t.warn).small()).on_hover_text(why);
                            } else if s.rule_waits(r) {
                                ui.label(RichText::new(tl!("Not sent to the server yet")).color(t.warn).small());
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                let mut job = egui::text::LayoutJob::default();
                                let strong = egui::TextFormat {
                                    font_id: theme::bold(13.0),
                                    color: if r.enabled { t.text } else { t.faint },
                                    ..Default::default()
                                };
                                job.append(&r.name, 0.0, strong);
                                let dim = egui::TextFormat { font_id: theme::regular(12.0), color: t.dim, ..Default::default() };
                                job.append(&what, 10.0, dim);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width());
                                // Cut at the buttons: a label in a row otherwise runs on as far as
                                // its text goes, whatever its job says (a rule with a long sender
                                // ran under its buttons and out of the dialog, 29/10).
                                ui.add(egui::Label::new(job).truncate().selectable(false)).on_hover_text(format!("{}\n{}", r.name, what));
                            });
                        });
                    }
                    if shown == 0 && !s.rules.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(tl!("No rule matches.")).color(t.faint));
                        ui.add_space(8.0);
                    }
                });
            });
            if let Some(i) = remove {
                if let Some(r) = s.rules.get(i) {
                    deleted::remember(ui, "rules", (r.name.clone(), s.rules.clone()));
                }
                acts.push(Action::Run("rules.delete", json!({"index": i})));
            } else if let Some((from, to)) = moved.filter(|&(f, t)| f < s.rules.len() && t < s.rules.len()) {
                let mut all = s.rules.clone();
                all.swap(from, to);
                deleted::forget::<(String, Vec<Rule>)>(ui, "rules");
                acts.push(Action::Run("rules.set", json!({"rules": all})));
            } else if changed {
                // Undo would set the list as it was before this change too.
                deleted::forget::<(String, Vec<Rule>)>(ui, "rules");
                acts.push(Action::Run("rules.set", json!({"rules": rules})));
            }
            // The rules the accounts' servers run that Quatrelle didn't make (Outlook's own, a
            // server's web page, a Sieve script): shown, never changed here — whoever made them
            // owns them.
            if !s.foreign_rules.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(tl!("On the server, made elsewhere")).color(t.dim).small().strong());
                ui.add_space(2.0);
                // A mailbox can keep dozens (a web page's rules, Outlook's own): they scroll
                // rather than pushing the dialog's buttons off the screen.
                egui::ScrollArea::vertical().max_height(150.0).auto_shrink([false, true]).id_salt("server-rules").show(ui, |ui| {
                    for f in &s.foreign_rules {
                        // A rule in an IMAP account's Sieve script is managed on the server:
                        // listed and runnable here, never changed from here.
                        let sieve = f.id.starts_with("sieve:");
                        ui.horizontal(|ui| {
                            if sieve {
                                ui.label(RichText::new(tl!("Managed on the server")).color(t.faint).small());
                            } else {
                                // The server's own rule: it runs whether Quatrelle is open or not, so
                                // its switch acts there, not here.
                                // While Outlook keeps its own copy of the rules, asked first.
                                let mut on = f.enabled;
                                if ui.checkbox(&mut on, "").on_hover_text(tl!("On / off on the server")).changed() {
                                    let change = RuleChange::Run("rules.server.enabled", json!({"account": f.account, "id": f.id, "enabled": on}));
                                    acts.push(server_rule_change(s, &f.account, change, true));
                                }
                            }
                            let who = if s.accounts.len() > 1 {
                                s.account(&f.account).map(|a| a.config.email.clone()).unwrap_or_default()
                            } else {
                                String::new()
                            };
                            let text = if who.is_empty() { f.name.clone() } else { format!("{} — {}", f.name, who) };
                            // Its buttons first, at the right; its name in what's left, cut there.
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                // Apart enough that Delete isn't hit for Edit beside it.
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if !sieve && widgets::tiny_icon_button(ui, Icon::Delete, "Delete", t).clicked() {
                                    // Asked first, the rule named, Outlook's copy of the rules
                                    // too when it goes with it; this dialog comes back after.
                                    acts.push(Action::Dialog(Dialog::ConfirmDeleteServerRule {
                                        account: f.account.clone(),
                                        id: f.id.clone(),
                                        name: f.name.clone(),
                                        back: true,
                                        replace_copy: s.outlook_rules_copy_kept(&f.account),
                                    }));
                                }
                                if f.runnable {
                                    // On this computer's Inbox, for a Sieve rule too: the server's
                                    // own "Run now" is not what Quatrelle can do there.
                                    let tip = if sieve { tl!("Run this rule on this computer's Inbox") } else { tl!("Run now") };
                                    if widgets::tiny_icon_button(ui, Icon::Sync, tip, t).clicked() {
                                        acts.push(Action::Run("rules.server.run", json!({"account": f.account, "id": f.id})));
                                    }
                                }
                                // A rule every part of which Quatrelle knows can be changed here
                                // (its place among the server's rules stays); the others are
                                // shown with why, and stay as the program that made them has them.
                                if f.runnable && !sieve {
                                    if widgets::tiny_icon_button(ui, Icon::Drafts, "Edit", t).clicked()
                                        && let Some(form) = RuleForm::from_server(&f.account, f)
                                    {
                                        acts.push(server_rule_change(s, &f.account, RuleChange::Edit(Box::new(form)), true));
                                    }
                                } else if !f.runnable {
                                    ui.label(RichText::new(tl!("Quatrelle doesn't know every part of this rule yet")).color(t.faint).small());
                                }
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    let name = RichText::new(text).color(if f.enabled { t.text } else { t.faint }).small();
                                    // A rule Quatrelle can say in its own terms is described in the
                                    // interface's language; the others keep the server's words.
                                    // A rule every part of which Quatrelle knows is described in the
                                    // interface's language; the others too, from their parts.
                                    let hover = f.rule.as_ref().map(|r| describe(s, r)).unwrap_or_else(|| say_summary(f));
                                    ui.add(egui::Label::new(name).truncate()).on_hover_text(hover);
                                });
                            });
                        });
                    }
                });
                if s.foreign_rules.iter().all(|f| f.id.starts_with("sieve:")) {
                    ui.label(RichText::new(tl!("These rules are managed on the server; change them where they were made.")).color(t.faint).small());
                } else {
                    ui.label(
                        RichText::new(tl!("These rules run on the server. Turn them off, run them, change them or remove them here."))
                            .color(t.faint)
                            .small(),
                    );
                }
            }
            // Outlook's copy of an Exchange mailbox's rules (issue #214): the rules turned off in
            // Outlook, or run only on its computer, are in it alone, which isn't read here.
            if s.accounts.iter().any(|a| s.outlook_rules_copy_kept(&a.config.id)) {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(tl!(
                        "Outlook keeps the rules turned off there, or run only on its computer, in its own copy of the rules: they aren't listed here."
                    ))
                    .color(t.faint)
                    .small(),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tl!("New rule…")).clicked() {
                    acts.push(Action::Dialog(Dialog::rule_from("", None, false, None)));
                }
                let any_on = s.rules.iter().any(|r| r.enabled);
                if ui
                    .add_enabled(any_on, egui::Button::new(tl!("Run all")))
                    .on_hover_text(tl!("Run every rule that's on, on the mail already in the Inbox"))
                    .clicked()
                {
                    acts.push(Action::Run("rules.run", json!({"inbox": true})));
                }
                // As Outlook's Rules options: the rules to a file, or rules from one.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!s.rules.is_empty(), egui::Button::new(tl!("Export…"))).clicked() {
                        acts.push(Action::ExportRules);
                    }
                    if ui.button(tl!("Import…")).clicked() {
                        acts.push(Action::ImportRules);
                    }
                });
            });
            ui.add_space(6.0);
            close_row(ui)
        }
        Dialog::EditRule(f) => rule_form::edit_rule(ui, f, s, people, t, acts),
        Dialog::RuleAsk(f) => rule_ask::draw(ui, f, t, acts),
        Dialog::SearchFolder(f) => {
            ui.set_width(460.0);
            title(ui, t, if f.original.is_some() { "Edit Search Folder" } else { "New Search Folder" });
            ui.add(
                egui::Label::new(RichText::new(tl!("Shows the mail it finds in every folder, except Deleted Items and Junk Email.")).color(t.dim))
                    .wrap(),
            );
            ui.add_space(8.0);
            ui.label(RichText::new(tl!("Show")).color(t.dim).small());
            let before = f.preset;
            egui::ComboBox::from_id_salt("search-folder-preset")
                .width(ui.available_width())
                .selected_text(tl!(SEARCH_PRESETS.get(f.preset).map_or("Custom", |p| p.0)))
                .show_ui(ui, |ui| {
                    for (i, (label, _)) in SEARCH_PRESETS.iter().enumerate() {
                        ui.selectable_value(&mut f.preset, i, tl!(label));
                    }
                });
            if f.preset != before {
                f.apply_preset(before);
            }
            let (needs_people, custom) = f.needs();
            if needs_people {
                ui.add_space(6.0);
                ui.label(RichText::new(tl!("From these people (addresses or names, separated by commas)")).color(t.dim).small());
                // A contacts field: the addresses are what's looked for, a name or a domain as typed.
                let field = dialog_field(0, "search-people");
                let directory = s.directory_account(None);
                let accepts = accepts_of(field.name);
                people.draw(
                    ui,
                    t,
                    field,
                    directory.as_deref(),
                    accepts,
                    "",
                    "ana@example.com, Jun",
                    &mut f.people,
                    false,
                    directory.is_some(),
                    false,
                    acts,
                );
                people.choice_dialog(ui.ctx(), t, s, DIALOG_WINDOWS, &[field.name], acts);
            }
            if custom {
                ui.add_space(6.0);
                ui.label(RichText::new(tl!("Search for")).color(t.dim).small());
                ui.add(egui::TextEdit::singleline(&mut f.query).hint_text("from:ana subject:invoice has:attachment").desired_width(f32::INFINITY));
            }
            ui.add_space(6.0);
            ui.label(RichText::new(tl!("Name")).color(t.dim).small());
            ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(f32::INFINITY));
            if let Some(e) = &f.error {
                ui.add_space(4.0);
                ui.label(RichText::new(e.as_str()).color(t.danger).small());
            }
            let query = f.final_query();
            // An entry its place refuses (a contact group has no address) stops it.
            let stopped = needs_people && people.blocked(dialog_field(0, "search-people"));
            let ready = !f.name.trim().is_empty() && !query.trim().is_empty() && !stopped;
            let (ok, cancel) = buttons(ui, t, if f.original.is_some() { "Save" } else { "Create" }, ready);
            if ok {
                let p = match &f.original {
                    Some(old) => json!({"name": old, "newName": f.name.trim(), "query": query}),
                    None => json!({"name": f.name.trim(), "query": query}),
                };
                acts.push(Action::Submit(if f.original.is_some() { "searchFolder.edit" } else { "searchFolder.create" }, p));
            }
            !cancel
        }
        Dialog::QuickStep(f) => quick_step::draw(ui, f, s, t, acts),
        Dialog::SaveView(f) => views::draw_save(ui, f, s, t, acts),
        Dialog::ManageViews(f) => views::draw_manage(ui, f, s, t, acts),
        Dialog::ViewSettings(f) => views::draw_settings(ui, f, s, t, acts),
        Dialog::ListColumns => columns::draw(ui, s, t, acts),
        Dialog::Formatting => formatting::draw_list(ui, s, t, acts),
        Dialog::EditFormat(f) => formatting::draw_rule(ui, f, s, people, t, acts),
        // Every other kind is shown by its own group (`body`).
        _ => true,
    }
}

/// The Search Folders offered, as Outlook's New Search Folder lists them: a name and what it
/// searches for. "Mail from specific people" asks for them; "Custom" for the search.
pub const SEARCH_PRESETS: [(&str, &str); 10] = [
    ("Unread mail", "is:unread"),
    ("Mail flagged for follow up", "is:flagged"),
    ("Important mail", "is:important"),
    ("Categorized mail", "is:categorized"),
    ("Mail with attachments", "has:attachment"),
    ("Large mail (over 100 KB)", "larger:100KB"),
    ("Pinned mail", "is:pinned"),
    // Not one of Outlook's: what you sent that nobody has answered (two to thirty days old).
    ("Sent mail waiting for a reply", "is:awaiting"),
    ("Mail from specific people", "from:"),
    ("Custom", ""),
];

pub(super) const PRESET_PEOPLE: usize = 8;

pub(super) const PRESET_CUSTOM: usize = 9;

#[derive(Clone, Debug, Default)]
pub struct SearchFolderForm {
    /// The name it had (`None`: a new one).
    pub original: Option<String>,
    /// Which of [`SEARCH_PRESETS`].
    pub preset: usize,
    pub name: String,
    /// For "Mail from specific people": the contacts field's text (addresses, names or domains,
    /// separated by `;` or `,`).
    pub people: String,
    /// For "Custom": the search, as typed in the search box.
    pub query: String,
    pub error: Option<String>,
}

impl SearchFolderForm {
    pub fn new() -> SearchFolderForm {
        SearchFolderForm { name: tl!("Unread mail").to_string(), ..Default::default() }
    }

    /// An existing one, to change: its search shown as written.
    pub fn edit(f: &quatrelle_engine::SearchFolder) -> SearchFolderForm {
        // People (`from:a,"b c"`) reopen as the people they are, as chips.
        if let Some(list) = from_people(&f.query) {
            return SearchFolderForm {
                original: Some(f.name.clone()),
                preset: PRESET_PEOPLE,
                name: f.name.clone(),
                people: matched_text(&list),
                ..Default::default()
            };
        }
        let preset = SEARCH_PRESETS.iter().position(|p| !p.1.is_empty() && p.1 != "from:" && p.1 == f.query).unwrap_or(PRESET_CUSTOM);
        SearchFolderForm { original: Some(f.name.clone()), preset, name: f.name.clone(), query: f.query.clone(), ..Default::default() }
    }

    /// Another kind picked: its name follows, unless one was typed.
    pub fn apply_preset(&mut self, before: usize) {
        let was = SEARCH_PRESETS.get(before).map(|p| tl!(p.0).to_string()).unwrap_or_default();
        if self.name.trim().is_empty() || self.name == was {
            self.name = SEARCH_PRESETS.get(self.preset).map(|p| tl!(p.0).to_string()).unwrap_or_default();
        }
        if self.preset == PRESET_CUSTOM && self.query.trim().is_empty() {
            self.query = SEARCH_PRESETS.get(before).map(|p| p.1.to_string()).filter(|q| q != "from:").unwrap_or_default();
        }
    }

    /// Whether it asks for people, and for a search of its own.
    pub fn needs(&self) -> (bool, bool) {
        (self.preset == PRESET_PEOPLE, self.preset == PRESET_CUSTOM)
    }

    /// What it searches for: `from:ana,"zoe park"` for people.
    pub fn final_query(&self) -> String {
        match self.preset {
            PRESET_PEOPLE => {
                let people: Vec<String> = matched(&self.people)
                    .into_iter()
                    .map(|p| p.replace('"', "").trim().to_string())
                    .filter(|p| !p.is_empty())
                    .map(|p| if p.contains(|c: char| c.is_whitespace() || c == ',') { format!("\"{p}\"") } else { p })
                    .collect();
                if people.is_empty() { String::new() } else { format!("from:{}", people.join(",")) }
            }
            PRESET_CUSTOM => self.query.trim().to_string(),
            i => SEARCH_PRESETS.get(i).map(|p| p.1.to_string()).unwrap_or_default(),
        }
    }
}
