// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The ribbon: each module's tabs (Home, Send / Receive, Folder and View, and Search while
//! searching), as Outlook gives them, and what each tab draws, from the pieces beside this file
//! (`ribbon/`): one per module, and what they share (View › Current view in `views.rs`).

use crate::*;

mod calendar;
mod chats;
mod mail;
mod notes;
mod people;
mod shared;
mod sharing;
mod tasks;
mod views;

#[cfg(test)]
pub(crate) use shared::close_all_items;

/// Every module's tabs but Notes' and Conversations', which have no folders to act on.
const FULL_TABS: [(RibbonTab, &str); 5] = [
    (RibbonTab::Home, "Home"),
    (RibbonTab::SendReceive, "Send / Receive"),
    (RibbonTab::Folder, "Folder"),
    (RibbonTab::View, "View"),
    (RibbonTab::Search, "Search"),
];
const SHORT_TABS: [(RibbonTab, &str); 3] = [(RibbonTab::Home, "Home"), (RibbonTab::SendReceive, "Send / Receive"), (RibbonTab::View, "View")];

/// The tabs `module` has, in their order, with their names (Search is shown only while
/// searching).
pub(crate) fn tabs_of(module: Module) -> &'static [(RibbonTab, &'static str)] {
    match module {
        Module::Notes | Module::Conversations | Module::Talk | Module::Webex => &SHORT_TABS,
        Module::Mail | Module::Calendar | Module::People | Module::Tasks => &FULL_TABS,
    }
}

/// Whether the module shown is being searched: the mail by its search, the Calendar, People and
/// Tasks by the words in their own box.
fn module_searched(s: &Session, st: &UiState) -> bool {
    match s.module {
        Module::Mail => s.search.is_some(),
        Module::Calendar => !st.cal_search.query.trim().is_empty(),
        Module::People => !st.people_query.trim().is_empty(),
        Module::Tasks => !st.tasks.query.trim().is_empty(),
        Module::Notes | Module::Conversations | Module::Talk | Module::Webex => false,
    }
}

/// Whether command `id` can run now (its `enabled` says nothing against it).
fn can_run(s: &Session, id: &str) -> bool {
    s.registry().get(id).is_some_and(|c| (c.enabled)(s).is_none())
}

impl MailApp {
    pub(crate) fn ribbon(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let t = self.ui.tokens;
        let s = &self.session;
        let tabs = tabs_of(s.module);
        // The Search tab goes when the search does (and the box isn't being typed in); a tab the
        // module hasn't (Folder, in Notes) gives way to Home.
        let on_ribbon = self.ui.ribbon_rect.zip(ui.ctx().pointer_latest_pos()).is_some_and(|(r, p)| r.contains(p));
        let typing = s.module == Module::Mail && self.ui.search_focused;
        if self.ui.tab == RibbonTab::Search && !module_searched(s, &self.ui) && !typing && !on_ribbon {
            self.ui.tab = RibbonTab::Home;
        }
        if !tabs.iter().any(|(tab, _)| *tab == self.ui.tab) {
            self.ui.tab = RibbonTab::Home;
        }
        let searching = self.ui.tab == RibbonTab::Search || module_searched(s, &self.ui);
        let tips = egui::Id::unique("ribbon");
        let tabs_row = ui.horizontal(|ui| {
            let _tips = key_tips::row(ui, tips, key_tips::Level::Tabs);
            let file = ui.add(egui::Button::new(RichText::new(tl!("File")).color(t.dim).font(theme::regular(13.5))).frame_when_inactive(false));
            key_tips::name(ui, &file, tl!("File"));
            if file.clicked() {
                acts.push(Action::Backstage(backstage::Page::Info));
            }
            for &(tab, label) in tabs.iter().filter(|(tab, _)| *tab != RibbonTab::Search || searching) {
                let on = self.ui.tab == tab;
                let r = ui.add(
                    egui::Button::new(RichText::new(tl!(label)).color(if on { t.accent } else { t.dim }).font(if on {
                        theme::bold(13.5)
                    } else {
                        theme::regular(13.5)
                    }))
                    .frame_when_inactive(false),
                );
                key_tips::tab(ui, &r, tl!(label));
                if on {
                    // The underline glides from the tab left to the one chosen.
                    let rect = r.rect;
                    let ctx = ui.ctx().clone();
                    let left = motion::glide(&ctx, egui::Id::unique("ribbon-tab-left"), rect.left() + 6.0, motion::NORMAL);
                    let right = motion::glide(&ctx, egui::Id::unique("ribbon-tab-right"), rect.right() - 6.0, motion::NORMAL);
                    ui.painter().line_segment(
                        [egui::pos2(left, rect.bottom() + 1.0), egui::pos2(right, rect.bottom() + 1.0)],
                        egui::Stroke::new(2.0, t.accent),
                    );
                }
                if r.clicked() {
                    self.ui.tab = tab;
                    // A tab clicked while the ribbon is folded away brings it back.
                    self.ui.ribbon_collapsed = false;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (icon, tip) = if self.ui.ribbon_collapsed {
                    (Icon::ChevronDown, "Show the ribbon (Ctrl+F1)")
                } else {
                    (Icon::ChevronUp, "Collapse the ribbon (Ctrl+F1)")
                };
                if widgets::tiny_icon_button(ui, icon, tip, &t).clicked() {
                    self.ui.ribbon_collapsed = !self.ui.ribbon_collapsed;
                }
            });
        });
        self.ui.ribbon_tabs_rect = Some(tabs_row.response.rect);
        if self.ui.ribbon_collapsed {
            return;
        }
        ui.add_space(2.0);
        let st = &mut self.ui;
        // A narrow window scrolls the ribbon sideways rather than cutting buttons off; each tab
        // of each module keeps its own place (one shared place opened View scrolled as far as
        // Home was, which gridcraft's ribbon found).
        crate::widgets::floating_scroll_bars(ui);
        egui::ScrollArea::horizontal().id_salt(("ribbon", format!("{:?}/{:?}", s.module, st.tab))).show(ui, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let _tips = key_tips::row(ui, tips, key_tips::Level::Buttons);
                let mut groups = widgets::Groups::new(ui);
                let groups = &mut groups;
                match (s.module, st.tab) {
                    (_, RibbonTab::SendReceive) => shared::send_receive(s, st, ui, groups, acts),
                    (Module::Mail, RibbonTab::Home) => mail::home(s, st, ui, groups, acts),
                    (Module::Mail, RibbonTab::Folder) => mail::folder(s, st, ui, groups, acts),
                    (Module::Mail, RibbonTab::View) => mail::view(s, st, ui, groups, acts),
                    (Module::Mail, RibbonTab::Search) => mail::search(s, st, ui, groups, acts),
                    (_, RibbonTab::Search) => shared::close_search(s, st, ui, groups),
                    (Module::Calendar, RibbonTab::View) => calendar::view(s, st, ui, groups, acts),
                    (Module::People, RibbonTab::View) => people::view(s, st, ui, groups, acts),
                    (Module::Tasks, RibbonTab::View) => tasks::view(s, st, ui, groups, acts),
                    (_, RibbonTab::View) => shared::view(s, st, ui, groups, acts),
                    (Module::Calendar, RibbonTab::Home) => calendar::home(s, st, ui, groups, acts),
                    (Module::Calendar, RibbonTab::Folder) => calendar::folder(s, st, ui, groups, acts),
                    (Module::People, RibbonTab::Home) => people::home(s, st, ui, groups, acts),
                    (Module::People, RibbonTab::Folder) => people::folder(s, st, ui, groups, acts),
                    (Module::Tasks, RibbonTab::Home) => tasks::home(s, st, ui, groups, acts),
                    (Module::Tasks, RibbonTab::Folder) => tasks::folder(s, st, ui, groups, acts),
                    // Notes have no Folder tab: Home's buttons (`tabs_of`).
                    (Module::Notes, RibbonTab::Home | RibbonTab::Folder) => notes::home(s, st, ui, groups, acts),
                    // Neither has a Folder tab: Home's buttons (`tabs_of`).
                    (Module::Conversations | Module::Talk | Module::Webex, RibbonTab::Home | RibbonTab::Folder) => {
                        chats::home(s, st, ui, groups, acts)
                    }
                }
            });
        });
    }
}

/// The ribbon's height (its tabs and its row of buttons), the same whichever tab is shown.
pub(crate) const RIBBON_H: f32 = 65.0;

/// The Quick Steps menu: each step (done to the selection), then making and changing them. The
/// ready-made steps are added the first time it is drawn.
pub(crate) fn quick_steps_menu(ui: &mut egui::Ui, s: &Session, acts: &mut Vec<Action>) {
    let has = !s.selection.is_empty();
    if !s.prefs.quick_steps_seeded {
        // One call: the answer sets `quick_steps_seeded` before the next frame draws this.
        acts.push(Action::Run(
            "quickStep.seed",
            json!({"names": [tl!("Forward to my manager"), tl!("Write to the team"), tl!("Handled"), tl!("Reply then delete")]}),
        ));
    }
    if s.prefs.quick_steps.is_empty() {
        ui.label(RichText::new(tl!("No Quick Steps yet.")).weak());
    }
    for (i, q) in s.prefs.quick_steps.iter().enumerate() {
        let mut b = egui::Button::new(q.name.as_str());
        if i < 9 {
            b = b.shortcut_text(tf!("Ctrl+Shift+{n}", n = i + 1));
        }
        // A step that moves mail is off while some of the selection is in the online archive.
        if ui.add_enabled(has && !s.quick_step_refused(&q.actions), b).clicked() {
            acts.push(run_quick_step(s, i));
            ui.close();
        }
    }
    ui.separator();
    if ui.button(tl!("New Quick Step…")).clicked() {
        acts.push(Action::Dialog(Dialog::QuickStep(Box::new(crate::dialogs::QuickStepForm::new(s)))));
        ui.close();
    }
    if !s.prefs.quick_steps.is_empty() {
        ui.menu_button(tl!("Edit a Quick Step"), |ui| {
            for q in &s.prefs.quick_steps {
                if ui.button(q.name.as_str()).clicked() {
                    acts.push(Action::Dialog(Dialog::QuickStep(Box::new(crate::dialogs::QuickStepForm::edit(s, q)))));
                    ui.close();
                }
            }
        });
    }
}

/// What a click (or Ctrl+Shift+N) on the Quick Step at `i` does: run it, or, when it is a
/// ready-made one not set up yet, open its setting first.
pub(crate) fn run_quick_step(s: &Session, i: usize) -> Action {
    match s.prefs.quick_steps.get(i) {
        Some(q) if q.unset => Action::Dialog(Dialog::QuickStep(Box::new(crate::dialogs::QuickStepForm::set_up(s, q)))),
        _ => Action::Run("quickStep.run", json!({"index": i})),
    }
}

/// The Junk menu: block the selection's senders, or never block them (or their domain), and
/// the lists themselves (File › Options).
pub(crate) fn junk_menu(ui: &mut egui::Ui, s: &Session, acts: &mut Vec<Action>) {
    let has = !s.selection.is_empty();
    for (id, label, tip) in [
        ("junk.blockSender", "Block sender", "Their mail goes to Junk Email from now on"),
        ("junk.neverBlockSender", "Never block sender", "Their mail is never treated as junk"),
        ("junk.neverBlockDomain", "Never block sender's domain", "Mail from anyone at their domain is never treated as junk"),
        ("junk.neverBlockList", "Never block this mailing list", "Mail sent to the list this message was written to is never treated as junk"),
    ] {
        // Blocking a sender sends the mail to Junk, which the online archive's mail can't go to.
        let on = has && !(id == "junk.blockSender" && s.selection_read_only());
        if ui.add_enabled(on, egui::Button::new(tl!(label))).on_hover_text(tl!(tip)).clicked() {
            // The mailing list is named before it's made safe; with none to name, the command says so.
            let lists = if id == "junk.neverBlockList" { s.lists_of_selection() } else { Vec::new() };
            acts.push(if lists.is_empty() { Action::Run(id, json!({})) } else { Action::Dialog(Dialog::TrustLists { lists }) });
            ui.close();
        }
    }
    ui.separator();
    if ui.button(tl!("Junk Email options…")).clicked() {
        acts.push(Action::Backstage(backstage::Page::Options));
        ui.close();
    }
}
