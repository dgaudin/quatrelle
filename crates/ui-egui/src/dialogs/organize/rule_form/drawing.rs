// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The New rule / Edit rule dialog, drawn.

use quatrelle_engine::model::Sensitivity;
use quatrelle_engine::model::organize::{ServerKind, is_header_name};

use super::*;

/// How wide a row's list of tests is, its contacts field and its other fields: narrower in a
/// narrow window, where the form would run past both its sides.
#[derive(Clone, Copy)]
pub(in crate::dialogs::organize) struct Widths {
    test: f32,
    people: f32,
    words: f32,
}

impl Widths {
    /// For a form of `width`: each row also has its × and the gaps between.
    pub(in crate::dialogs::organize) fn of(width: f32) -> Widths {
        let room = (width - 50.0).max(120.0);
        let people = RULE_FIELD_W.min(room * 0.53);
        Widths { test: 230.0_f32.min(room * 0.47), people, words: 220.0_f32.min(people - 8.0) }
    }
}

/// Names a control for a screen reader, when nothing beside it does.
pub(in crate::dialogs::organize) fn named(ui: &Ui, r: &egui::Response, name: &str) {
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(name));
}

/// The importance's three values, to choose one.
fn importance(ui: &mut Ui, id: impl egui::AsIdSalt, level: &mut i8, width: f32) {
    let said = |n: i8| match n {
        1.. => tl!("High importance"),
        0 => tl!("Normal importance"),
        _ => tl!("Low importance"),
    };
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .selected_text(said(*level))
        .show_ui(ui, |ui| {
            for n in [1, 0, -1] {
                ui.selectable_value(level, n, said(n));
            }
        })
        .response
        .accessible_name(tl!("Importance"));
}

/// The categories, to choose one.
fn category(ui: &mut Ui, id: impl egui::AsIdSalt, chosen: &mut String, s: &Session, width: f32) {
    let shown = if chosen.is_empty() { tl!("Choose…").to_string() } else { crate::i18n::category(chosen).to_string() };
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for c in &s.prefs.categories {
                ui.selectable_value(chosen, c.name.clone(), crate::i18n::category(&c.name));
            }
        })
        .response
        .accessible_name(tl!("Category"));
}

/// One end of the time a message came in: whether it counts, its day and its hour.
fn moment(ui: &mut Ui, w: &mut When, end: bool, s: &Session) {
    let label = if end { tl!("Before") } else { tl!("After") };
    ui.horizontal(|ui| {
        ui.checkbox(&mut w.on, label);
        let (day, hour) = w.fields(end, &s.clock);
        let day = ui.add(egui::TextEdit::singleline(day).desired_width(104.0).hint_text(tl!("YYYY-MM-DD")));
        let hour = ui.add(egui::TextEdit::singleline(hour).desired_width(56.0).hint_text("HH:MM"));
        for (field, name) in [(&day, tl!("Day")), (&hour, tl!("Time"))] {
            // To a screen reader, which of the two ends it's the day or the hour of.
            named(ui, field, &format!("{label}, {name}"));
        }
        if day.changed() || hour.changed() {
            w.take(end, &s.clock);
        }
    });
}

/// What test `c` looks for, when it isn't people: the fields it needs, if any.
fn looked_for(ui: &mut Ui, id: usize, c: &mut RuleCond, s: &Session, w: f32) {
    match c.test {
        RuleTest::Importance => importance(ui, ("rule-importance", id), &mut c.level, w),
        RuleTest::Sensitivity => {
            let said = crate::dialogs::sensitivity_name;
            egui::ComboBox::from_id_salt(("rule-sensitivity", id))
                .width(w)
                .truncate()
                .selected_text(said(c.sensitivity))
                .show_ui(ui, |ui| {
                    for x in Sensitivity::ALL {
                        ui.selectable_value(&mut c.sensitivity, x, said(x));
                    }
                })
                .response
                .accessible_name(c.test.label());
        }
        RuleTest::Category => category(ui, ("rule-category", id), &mut c.text, s, w),
        RuleTest::Size => {
            ui.horizontal(|ui| {
                let least = ui.add(egui::TextEdit::singleline(&mut c.least).desired_width(70.0));
                named(ui, &least, tl!("At least, in KB"));
                ui.label("–");
                let most = ui.add(egui::TextEdit::singleline(&mut c.most).desired_width(70.0));
                named(ui, &most, tl!("At most, in KB"));
                ui.label(tl!("KB"));
            });
        }
        RuleTest::Received => {
            ui.vertical(|ui| {
                ui.set_width(w.max(250.0));
                moment(ui, &mut c.after, false, s);
                moment(ui, &mut c.before, true, s);
            });
        }
        RuleTest::Header => {
            ui.vertical(|ui| {
                let header = ui.add(egui::TextEdit::singleline(&mut c.header).hint_text(tl!("Any header, or its name")).desired_width(w));
                named(ui, &header, tl!("The header's name"));
                let text = ui.add(egui::TextEdit::singleline(&mut c.text).hint_text(tl!("Words, separated by commas")).desired_width(w));
                named(ui, &text, tl!("Words, separated by commas"));
                if !c.header.trim().is_empty() && !is_header_name(&c.header) {
                    ui.label(RichText::new(tl!("A header's name has no space or accent")).small());
                }
            });
        }
        test if test.needs_text() => {
            let hint = match test {
                _ if test.words() => tl!("Words, separated by commas"),
                RuleTest::ListId => tl!("The list's name or address"),
                _ => tl!("Text or address"),
            };
            let field = ui.add(egui::TextEdit::singleline(&mut c.text).hint_text(hint).desired_width(w));
            named(ui, &field, test.label());
        }
        _ => {}
    }
}

/// The rows of `tests`, a rule's conditions or its exceptions, their contacts fields numbered
/// from `from`; `offered`: the tests to choose among.
#[allow(clippy::too_many_arguments)]
pub(in crate::dialogs::organize) fn tests_rows(
    ui: &mut Ui,
    tests: &mut Vec<RuleCond>,
    offered: fn(RuleTest) -> bool,
    from: usize,
    s: &Session,
    people: &mut PeopleFields,
    directory: Option<&str>,
    w: Widths,
    t: &Tokens,
    acts: &mut Vec<Action>,
) {
    let mut remove = None;
    for (i, c) in tests.iter_mut().enumerate() {
        let id = from + i;
        ui.horizontal_top(|ui| {
            let before = c.test;
            egui::ComboBox::from_id_salt(("rule-test", id))
                .width(w.test)
                .truncate()
                .height(420.0)
                .selected_text(c.test.label())
                .show_ui(ui, |ui| {
                    for x in RuleTest::ALL.into_iter().filter(|x| offered(*x)) {
                        ui.selectable_value(&mut c.test, x, x.label());
                    }
                })
                .response
                .accessible_name(tl!("When a message"));
            if c.test != before {
                // Another test, another field (or none): made again from the text, unless what
                // was typed was a category, or is to be one.
                people.reset_window(DIALOG_WINDOWS | id as u64);
                if RuleTest::Category == c.test || RuleTest::Category == before {
                    c.text.clear();
                }
            }
            if let Some(field) = rule_field(id, c.test) {
                ui.vertical(|ui| {
                    ui.set_width(w.people);
                    let accepts = accepts_of(field.name);
                    let (hint, known) = (tl!("Text or address"), directory.is_some());
                    people.draw(ui, t, field, directory, accepts, "", hint, &mut c.text, false, known, false, acts);
                });
            } else {
                looked_for(ui, id, c, s, w.words);
            }
            if widgets::tiny_icon_button(ui, Icon::Delete, "Remove", t).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        // Each field after it is the next one's now: made again from its text.
        for j in i..tests.len() {
            people.reset_window(DIALOG_WINDOWS | (from + j) as u64);
        }
        tests.remove(i);
    }
    // Which person a name means, when several fit (Ctrl+K in a field).
    for (i, c) in tests.iter().enumerate() {
        if let Some(field) = rule_field(from + i, c.test) {
            people.choice_dialog(ui.ctx(), t, s, field.window, &[field.name], acts);
        }
    }
}

/// The New rule / Edit rule dialog; whether it stays open.
pub(in crate::dialogs::organize) fn edit_rule(
    ui: &mut Ui,
    f: &mut RuleForm,
    s: &Session,
    people: &mut PeopleFields,
    t: &Tokens,
    acts: &mut Vec<Action>,
) -> bool {
    let width = 540.0_f32.min(ui.ctx().content_rect().width() - 80.0);
    let w = Widths::of(width);
    ui.set_width(width);
    let on_server = f.remote.clone();
    title(
        ui,
        t,
        if on_server.is_some() {
            "Change the rule"
        } else if f.index.is_some() {
            "Edit rule"
        } else {
            "New rule"
        },
    );
    ui.horizontal(|ui| {
        ui.label(tl!("Name"));
        ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(400.0_f32.min(width - 90.0)));
    });
    // Whose mail it's for, apart from where it moves mail: a rule moves one account's mail into
    // another's folder too, as Outlook's can (the folder picked made it that account's rule, and
    // the mail it was meant for never matched). A rule the server keeps is its account's.
    if on_server.is_none() && s.accounts.len() > 1 {
        ui.horizontal(|ui| {
            let l = ui.label(tl!("For mail to"));
            let said = |x: &Option<String>| match x {
                None => tl!("Every account").to_string(),
                Some(id) => s.account(id).map_or_else(|| id.clone(), |a| a.shown_name().to_string()),
            };
            egui::ComboBox::from_id_salt("rule-scope")
                .width(300.0_f32.min(width - 130.0))
                .truncate()
                .selected_text(said(&f.account))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.account, None, said(&None));
                    for a in &s.accounts {
                        let id = Some(a.config.id.clone());
                        let label = said(&id);
                        ui.selectable_value(&mut f.account, id, label);
                    }
                })
                .response
                .labelled_by(l.id);
        });
    }
    // For the mail that comes in, or what one sends (here only: no server runs a rule on it).
    if on_server.is_none() {
        ui.horizontal(|ui| {
            let l = ui.label(tl!("Runs on"));
            let said = |sent: bool| if sent { tl!("Mail I send") } else { tl!("Mail that comes in") };
            egui::ComboBox::from_id_salt("rule-sent")
                .width(300.0_f32.min(width - 130.0))
                .truncate()
                .selected_text(said(f.sent))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.sent, false, said(false));
                    ui.selectable_value(&mut f.sent, true, said(true));
                })
                .response
                .labelled_by(l.id);
        });
    }
    ui.add_space(8.0);
    // What the rule looks at: as many tests as needed, all of them or any one.
    ui.label(RichText::new(tl!("When a message")).strong());
    if f.conditions.len() > 1 {
        ui.horizontal(|ui| {
            ui.radio_value(&mut f.match_all, true, tl!("matches all of them"));
            ui.radio_value(&mut f.match_all, false, tl!("matches any of them"));
        });
    }
    // The directory the names are looked up in, when an account has one (Ctrl+K and Expand).
    let directory = s.directory_account(f.account.as_deref());
    tests_rows(ui, &mut f.conditions, |_| true, 0, s, people, directory.as_deref(), w, t, acts);
    if ui.button(tl!(if f.conditions.is_empty() { "+ Add a condition" } else { "+ Add another condition" })).clicked() {
        f.conditions.push(RuleCond::default());
    }
    // What it leaves alone: any one of them is enough.
    if !f.exceptions.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new(tl!("Unless it matches any of these")).strong());
        tests_rows(ui, &mut f.exceptions, |_| true, EXCEPTIONS, s, people, directory.as_deref(), w, t, acts);
    }
    if ui.button(tl!(if f.exceptions.is_empty() { "+ Add an exception" } else { "+ Add another exception" })).clicked() {
        f.exceptions.push(RuleCond::default());
    }
    ui.add_space(8.0);
    // What it does: as many actions as needed.
    ui.label(RichText::new(tl!("Then")).strong());
    let mut remove_act = None;
    // A rule the server keeps files mail in its own account's folders alone.
    let offered: Vec<&quatrelle_engine::AccountState> =
        s.accounts.iter().filter(|acc| on_server.as_ref().is_none_or(|(id, _)| *id == acc.config.id)).collect();
    let mut picked_in: Option<String> = None;
    // What only a server does is offered where one can.
    let kind = f.account.as_deref().and_then(|a| s.server_kind(a));
    for (i, a) in f.actions.iter_mut().enumerate() {
        ui.horizontal_top(|ui| {
            let before = a.action;
            egui::ComboBox::from_id_salt(("rule-do", i))
                .width(w.test.min(200.0))
                .truncate()
                .height(420.0)
                .selected_text(a.action.label())
                .show_ui(ui, |ui| {
                    for x in RuleDo::ALL {
                        let offered = match x {
                            _ if f.sent && !x.for_sent() => false,
                            RuleDo::Importance => kind.is_some_and(ServerKind::is_exchange),
                            _ => true,
                        };
                        if offered || x == before {
                            ui.selectable_value(&mut a.action, x, x.label());
                        }
                    }
                })
                .response
                .accessible_name(tl!("Then"));
            if a.action != before {
                people.reset_window(DIALOG_WINDOWS | (ACTIONS + i) as u64);
                // Whom it goes to stays from one way of sending it on to another.
                if !(a.action.sends_on() && before.sends_on()) {
                    a.target.clear();
                }
                a.account = None;
            }
            match a.action {
                RuleDo::MoveTo | RuleDo::CopyTo => {
                    // The folder's account: the one it was picked in, else the rule's own.
                    let in_account = a.account.clone().or_else(|| f.account.clone());
                    let shown = in_account
                        .as_deref()
                        .and_then(|id| s.folder(id, &a.target))
                        .map(|x| {
                            format!(
                                "{} ({})",
                                crate::i18n::folder(x),
                                s.account(&x.account).map(quatrelle_engine::AccountState::shown_name).unwrap_or_default()
                            )
                        })
                        .unwrap_or_else(|| tl!("Choose…").into());
                    // A copy stays in the rule's own account.
                    let own = f.account.as_deref().filter(|_| a.action == RuleDo::CopyTo);
                    egui::ComboBox::from_id_salt(("rule-folder", i))
                        .width(w.words)
                        .truncate()
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for acc in offered.iter().filter(|acc| own.is_none_or(|o| o == acc.config.id)) {
                                ui.label(RichText::new(acc.shown_name()).small().color(t.faint));
                                for x in acc.folders.iter().filter(|x| x.selectable) {
                                    let on = in_account.as_deref() == Some(acc.config.id.as_str()) && a.target == x.path;
                                    let label = format!("{}{}", "    ".repeat(x.depth()), crate::i18n::folder(x));
                                    if ui.selectable_label(on, label).clicked() {
                                        a.account = Some(acc.config.id.clone());
                                        a.target = x.path.clone();
                                        picked_in = Some(acc.config.id.clone());
                                    }
                                }
                            }
                        })
                        .response
                        .accessible_name(a.action.label());
                }
                RuleDo::Categorize => category(ui, ("rule-cat", i), &mut a.target, s, w.words),
                RuleDo::Importance => importance(ui, ("rule-set-importance", i), &mut a.level, w.words),
                RuleDo::Forward | RuleDo::ForwardAsAttachment | RuleDo::Redirect => {
                    if let Some(field) = action_field(i, a.action) {
                        ui.vertical(|ui| {
                            ui.set_width(w.people);
                            let accepts = accepts_of(field.name);
                            let (hint, known) = ("name@example.com", directory.is_some());
                            people.draw(ui, t, field, directory.as_deref(), accepts, "", hint, &mut a.target, false, known, false, acts);
                        });
                    }
                }
                RuleDo::Reply => {
                    let templates = s.templates();
                    let shown = if a.target.is_empty() { tl!("Choose…") } else { a.target.as_str() }.to_string();
                    if templates.is_empty() && a.target.is_empty() {
                        let none = tl!("No template yet: My templates, in a message being written, makes them.");
                        ui.add(egui::Label::new(RichText::new(none).color(t.dim).small()).wrap());
                    } else {
                        egui::ComboBox::from_id_salt(("rule-template", i))
                            .width(w.words)
                            .selected_text(shown)
                            .truncate()
                            .show_ui(ui, |ui| {
                                for x in templates.iter() {
                                    ui.selectable_value(&mut a.target, x.title.clone(), x.title.as_str());
                                }
                            })
                            .response
                            .accessible_name(a.action.label());
                    }
                }
                RuleDo::Notify => {
                    let field = ui
                        .add(egui::TextEdit::singleline(&mut a.target).hint_text(tl!("What it says (else the rule's name)")).desired_width(w.words));
                    named(ui, &field, tl!("What it says (else the rule's name)"));
                }
                RuleDo::Archive | RuleDo::Delete | RuleDo::DeleteForGood | RuleDo::MarkRead | RuleDo::Flag | RuleDo::Pin => {}
            }
            if widgets::tiny_icon_button(ui, Icon::Delete, "Remove", t).clicked() {
                remove_act = Some(i);
            }
        });
    }
    for (i, a) in f.actions.iter().enumerate() {
        if let Some(field) = action_field(i, a.action) {
            people.choice_dialog(ui.ctx(), t, s, field.window, &[field.name], acts);
        }
    }
    // A rule for every account's mail moving it into a folder picked is that folder's account's,
    // as before: it can be made every account's again above (it then moves every account's mail
    // there).
    if f.account.is_none()
        && let Some(id) = picked_in
    {
        f.account = Some(id);
    }
    if let Some(i) = remove_act {
        for j in i..f.actions.len() {
            people.reset_window(DIALOG_WINDOWS | (ACTIONS + j) as u64);
        }
        f.actions.remove(i);
    }
    if ui.button(tl!(if f.actions.is_empty() { "+ Add an action" } else { "+ Add another action" })).clicked() {
        f.actions.push(RuleAct::default());
    }
    if f.actions.iter().any(|a| a.action == RuleDo::DeleteForGood) {
        ui.add(egui::Label::new(RichText::new(tl!("What it deletes for good can't be brought back.")).color(t.warn).small()).wrap());
    }
    ui.add_space(6.0);
    ui.checkbox(&mut f.stop, tl!("Don't run later rules on mail this one matches"));
    // Outlook's "on this server": the server files the mail while Quatrelle is closed, as far
    // as it can express the rule (Exchange's inbox rules, a Sieve script). A rule the server
    // keeps already runs there.
    if on_server.is_none() && !f.sent {
        let server_account = f
            .account
            .clone()
            .filter(|a| s.server_kind(a).is_some())
            .or_else(|| s.accounts.iter().find(|a| s.server_kind(&a.config.id).is_some()).map(|a| a.config.id.clone()));
        if let Some(id) = server_account {
            let mut on = f.server;
            if ui.checkbox(&mut on, tl!("Also run on the server")).changed() {
                f.server = on;
                if on && f.account.is_none() {
                    f.account = Some(id.clone());
                }
            }
        }
    }
    let on = f.server && !f.sent;
    // What this account's server (Exchange's rules, or Sieve) can't express stays here, and the
    // dialog says why.
    let kind = f.account.clone().or_else(|| on_server.as_ref().map(|(a, _)| a.clone())).and_then(|a| s.server_kind(&a));
    let rule = f.to_rule().ok();
    let blockers: Vec<&str> =
        rule.as_ref().zip(kind).map(|(r, k)| r.server_blockers_for(k)).unwrap_or_default().into_iter().map(crate::i18n::t).collect();
    if (on || on_server.is_some()) && !blockers.is_empty() {
        let why = blockers.join(", ");
        // One the server keeps can't come here: it's changed in what the server does, or not.
        let text = if on_server.is_some() {
            tf!("The server can't run this rule so changed: {why}.", why = why)
        } else {
            tf!("The server can't run this rule: {why}. It stays on this computer.", why = why)
        };
        ui.add(egui::Label::new(RichText::new(text).color(t.warn).small()).wrap());
    }
    if on_server.is_none() && !(on && blockers.is_empty() && kind.is_some()) {
        let text = tl!("This rule runs on this computer: Quatrelle has to be open.");
        ui.add(egui::Label::new(RichText::new(text).color(t.dim).small()).wrap());
    }
    if let Some(why) = f.refused.as_deref().filter(|_| f.server) {
        let text = if !f.enabled && rule.as_ref().is_some_and(quatrelle_engine::model::organize::Rule::sends) {
            tf!(
                "The server refused this rule ({why}), so it's off. To run it on this computer instead, take it off the server, then turn it on: you'll be asked first.",
                why = why
            )
        } else {
            tf!("The server refused this rule ({why}). It's sent there again once saved.", why = why)
        };
        ui.add(egui::Label::new(RichText::new(text).color(t.warn).small()).wrap());
    }
    // Whom "me" is: an address missing there would make the rule act on mail that is theirs.
    if rule.as_ref().is_some_and(quatrelle_engine::model::organize::Rule::about_me) {
        let of = |id: &str| s.addresses_of(id);
        let mine: Vec<String> = f.account.as_deref().map(of).unwrap_or_else(|| s.accounts.iter().flat_map(|a| of(&a.config.id)).collect());
        let text = tf!("Addresses that count as yours: {addresses}", addresses = mine.join(", "));
        ui.add(egui::Label::new(RichText::new(text).color(t.dim).small()).wrap());
    }
    if on_server.is_none() && !f.sent {
        // Made from a message in another folder, the rule runs on that folder's mail now (the
        // Inbox alone, it seemed to do nothing there).
        match f.run_now_folder(s) {
            Some(folder) => ui.checkbox(&mut f.run_now, tf!("Run it now on the mail already in {folder}", folder = folder)),
            None => ui.checkbox(&mut f.run_now, tl!("Run it now on the mail already in the Inbox")),
        };
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    // An entry its place refuses (a contact group has no address) stops the rule.
    let refused = |from: usize, v: &[RuleCond]| v.iter().enumerate().any(|(i, c)| rule_field(from + i, c.test).is_some_and(|x| people.blocked(x)));
    let stopped = refused(0, &f.conditions) || refused(EXCEPTIONS, &f.exceptions);
    let (ok, cancel) = buttons(ui, t, "Save", !stopped);
    if ok {
        match f.save_actions(s) {
            Ok(a) => {
                f.error = None;
                acts.extend(a);
            }
            Err(e) => f.error = Some(e),
        }
    }
    !cancel
}
