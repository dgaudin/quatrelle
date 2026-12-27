// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Info › Security › Mailbox watch: the audit page — the watch's state per signal, the
//! findings not accepted yet, and the journal (each entry with its day and time), in the
//! interface's words (the banner's lines, `reading::watch`); rows of words take the whole width
//! and wrap. Buttons: « Audit now » queues a fresh read, « This is me » accepts what was
//! last read as the baseline.

use super::*;
use crate::reading::watch::{finding_line, fraud_line, severity_label};

/// The watch state's label.
fn state_label(state: &str) -> &'static str {
    match state {
        "complete" => tl!("complete"),
        "partial" => tl!("partial — something couldn't be read"),
        "unavailable" => tl!("unavailable"),
        _ => tl!("not run yet"),
    }
}

/// One signal's row: its name and its state.
fn signal_label(signal: &str) -> &'static str {
    match signal {
        "oof" => tl!("Automatic replies"),
        "delegates" => tl!("Delegates"),
        "permissions" => tl!("Inbox permissions"),
        "folders" => tl!("Hidden folders"),
        "associatedRules" => tl!("Hidden rule items (experimental)"),
        _ => "",
    }
}

/// What an entry of the journal is about: a signal or a rule by its name, a finding of the fraud
/// watch in words (the journal names them by their codes).
fn journal_what(e: &serde_json::Value) -> String {
    if let Some(signal) = e["signal"].as_str() {
        // The user's own doing, here.
        if let Some(who) = e["signalReason"]["delegateMadeHere"].as_str() {
            return tf!("you made {who} a delegate, here", who = who);
        }
        if let Some(who) = e["signalReason"]["delegateTakenOffHere"].as_str() {
            return tf!("you took {who} off the delegates, here", who = who);
        }
        let label = signal_label(signal);
        return if label.is_empty() { tl!("Something else the watch found").to_string() } else { label.to_string() };
    }
    match e["ruleName"].as_str().unwrap_or("") {
        "iban" => tl!("A new bank account number received").to_string(),
        "iban-out" => tl!("A bank account number sent for the first time").to_string(),
        "vanished" => tl!("Messages that vanished").to_string(),
        name => tf!("the rule “{name}”", name = name),
    }
}

/// When an entry was written, to the minute: the day and the time (several the same day are
/// told apart).
fn journal_time(s: &Session, at: i64) -> String {
    let local = at.saturating_add(i64::from(s.clock.offset));
    let day = crate::i18n::date(&quatrelle_engine::model::dates::day_label(local.div_euclid(86_400)));
    let minutes = local.rem_euclid(86_400) / 60;
    format!("{day} {:02}:{:02}", minutes / 60, minutes % 60)
}

/// The card. `a`: the account the page is for.
pub(super) fn watch_card(s: &Session, t: &Tokens, ui: &mut Ui, a: &AccountState, acts: &mut Vec<Action>) {
    let id = a.config.id.clone();
    let snap = crate::reading::watch::snapshot(ui.ctx(), s, &id);
    let about = tl!(
        "The account's server rules and a few other signals are watched for signs of a compromised mailbox — a rule that forwards your mail outside and deletes it, made over the web."
    );
    card(ui, t, tl!("Mailbox watch"), Some(about), |ui| {
        setting_row(
            ui,
            t,
            true,
            name(t, tl!("Watch the server's rules and the other signals")),
            Some(note(
                t,
                tl!("Read and audited periodically for signs of a compromised mailbox; on by default. An explicit audit still works when off."),
            )),
            |ui| {
                let mut on = s.prefs.watch_server_rules;
                if widgets::switch(ui, t, &mut on, tl!("Watch the server's rules and the other signals")).changed() {
                    acts.push(Action::Run("security.watch.rules", json!({"on": on})));
                }
            },
        );
        setting_row(
            ui,
            t,
            false,
            name(t, tl!("Watch bank account numbers and vanished messages")),
            Some(note(t, tl!("Bank account numbers in mail and messages that vanish on their own; on by default."))),
            |ui| {
                let mut on = s.prefs.watch_fraud;
                if widgets::switch(ui, t, &mut on, tl!("Watch bank account numbers and vanished messages")).changed() {
                    acts.push(Action::Run("security.watch.fraud", json!({"on": on})));
                }
            },
        );
        setting_row(
            ui,
            t,
            true,
            name(t, &tf!("Rules watch: {state}", state = state_label(snap["state"].as_str().unwrap_or("")))),
            snap["lastError"].as_str().map(|e| note(t, e)),
            |ui| {
                if ui.button(tl!("Audit now")).on_hover_text(tl!("Read the rules and the other signals again from the server")).clicked() {
                    acts.push(Action::Run("security.rules.audit", json!({"account": id})));
                }
                if ui.button(tl!("This is me")).on_hover_text(tl!("Accept the rules and signals as they were last read")).clicked() {
                    acts.push(Action::Run("security.rules.accept", json!({"account": id})));
                }
            },
        );
        if let Some(states) = snap["signalStates"].as_object() {
            for (signal, state) in states {
                text_row(ui, t, name(t, &tf!("{signal}: {state}", signal = signal_label(signal), state = state_label(state.as_str().unwrap_or("")))));
            }
        }
        let mut lines: Vec<String> = snap["findings"].as_array().into_iter().flatten().map(finding_line).collect();
        lines.extend(snap["signalFindings"].as_array().into_iter().flatten().map(finding_line));
        lines.extend(
            snap["fraud"]["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| tf!("{severity} — {what}", severity = severity_label(f["severity"].as_str().unwrap_or("")), what = fraud_line(f))),
        );
        if lines.is_empty() {
            text_row(ui, t, name(t, tl!("No finding")));
        } else {
            for line in lines.iter().take(10) {
                text_row(ui, t, name(t, line));
            }
        }
        let journal = snap["journal"]["entries"].as_array().cloned().unwrap_or_default();
        if !journal.is_empty() {
            text_row(ui, t, name(t, tl!("Journal")));
            for e in journal.iter().rev().take(15) {
                let line = tf!(
                    "{at} — {severity}: {what}",
                    at = journal_time(s, e["at"].as_i64().unwrap_or(0)),
                    severity = severity_label(e["severity"].as_str().unwrap_or("")),
                    what = journal_what(e)
                );
                ui.add(egui::Label::new(RichText::new(line).color(t.dim).small()).wrap());
            }
        }
    });
}
