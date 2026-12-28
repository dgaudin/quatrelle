// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a mail merge would send, before it goes: how many messages, from which address, how big
//! together, who's left out and why, what's empty, who's there twice, and what the checks of any
//! message find over the whole list. Nothing goes until it's agreed to, and what's agreed to is
//! what goes ([`quatrelle_engine::MergeSummary`]).

use quatrelle_engine::{MergeSummary, SendCheck};

use super::*;
use crate::reading::merge_words;

/// What one of the checks of a message says, for the whole list.
pub(super) fn check_text(check: &SendCheck) -> Option<String> {
    Some(match check {
        SendCheck::Lookalike { address, like } => {
            tf!("{address} looks like an address at {like}, but isn't one. Is it the right one?", address = address, like = like)
        }
        SendCheck::Exposed { count } => tf!("{n} people who may not know each other will all see each other's addresses.", n = count),
        SendCheck::MissingAttachment => return None,
        SendCheck::LinksFailed { names } => tf!("The link to {names} couldn't be made. Send without it?", names = names.join(", ")),
        SendCheck::NoReceipts => tl!("This account's server doesn't offer delivery receipts. The message can go without asking for one.").to_string(),
        SendCheck::Expired => tl!("The message will have expired before it's sent.").to_string(),
        SendCheck::LinksUnverified { count } => tf!("{count} links couldn't be checked on Nextcloud. Send anyway?", count = count),
    })
}

/// What's to be looked at before it goes, a sentence each.
fn warnings(m: &MergeSummary) -> Vec<String> {
    let mut out: Vec<String> = m.checks.iter().filter_map(check_text).collect();
    if m.checks.contains(&SendCheck::MissingAttachment) {
        out.push(tl!("You wrote that something is attached, but nothing is.").to_string());
    }
    if !m.left_out.is_empty() {
        out.push(merge_words::left_out(&m.left_out));
    }
    for f in &m.empty {
        out.push(match (f.instead.as_str(), f.missing) {
            ("", 1) => tf!("{field}: empty for 1 person, nothing is written there", field = f.name),
            ("", n) => tf!("{field}: empty for {n} people, nothing is written there", field = f.name, n = n),
            (text, 1) => tf!("{field}: empty for 1 person, “{text}” is written there", field = f.name, text = text),
            (text, n) => tf!("{field}: empty for {n} people, “{text}” is written there", field = f.name, n = n, text = text),
        });
    }
    if !m.twice.is_empty() {
        out.push(merge_words::twice(&m.twice, m.each_time));
    }
    out.extend(merge_words::as_they_are(&m.strays, &m.in_links));
    if m.no_subject > 0 {
        out.push(tf!("{n} messages would have no subject", n = m.no_subject));
    }
    if m.cut > 0 {
        out.push(tf!("{n} values were too long, and are cut at 2,000 characters", n = m.cut));
    }
    out
}

/// The summary, in its dialog; `false` once it's answered.
pub(super) fn merge(ui: &mut Ui, t: &Tokens, m: &MergeSummary, clock: &quatrelle_engine::model::dates::Clock, acts: &mut Vec<Action>) -> bool {
    ui.set_width(480.0);
    title(ui, t, "Send the mail merge?");
    egui::Grid::new("merge-summary").num_columns(2).spacing(vec2(20.0, 6.0)).show(ui, |ui| {
        let mut row = |label: &str, value: String| {
            ui.label(RichText::new(label).color(t.dim));
            ui.add(egui::Label::new(RichText::new(value).color(t.text)).wrap());
            ui.end_row();
        };
        row(tl!("Messages"), tf!("{n}, one for each person", n = m.count));
        row(tl!("From"), m.from.clone());
        row(tl!("Size"), tf!("about {size} together", size = crate::widgets::size_text(m.bytes)));
        if let Some(at) = m.send_after {
            row(tl!("They go"), crate::i18n::date(&quatrelle_engine::model::dates::full_time(at, clock)));
        }
    });
    ui.add_space(8.0);
    let warnings = warnings(m);
    if !warnings.is_empty() {
        egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            for text in &warnings {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    crate::icons::paint(ui.painter(), r, crate::icons::Icon::Warning, t.warn);
                    ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
                });
                ui.add_space(4.0);
            }
        });
        ui.add_space(4.0);
    }
    ui.label(
        RichText::new(tl!("Nobody sees anybody else's address. They go one after the other, and can be stopped on the way.")).color(t.dim).small(),
    );
    let go = match m.count {
        1 => tl!("Send 1 message").to_string(),
        n => tf!("Send {n} messages", n = n),
    };
    let (ok, cancel) = buttons(ui, t, &go, true);
    if ok {
        acts.push(Action::Run("compose.send", json!({"allowEmptySubject": true, "merge": m.accept})));
    }
    !(ok || cancel)
}
