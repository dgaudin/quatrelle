// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mailbox-watch banner at the top of the reading pane: when the account's server rules,
//! the other signals, or the fraud watch have an unaccepted finding, it says so here, with the
//! buttons that answer it — « This is me » accepts the rules as they are, « Disable »/« Delete »
//! act on one rule (« Delete » asks first, naming it), « Confirm by phone » opens the advice for a
//! bank-details change. Keyboard: every button is a normal button. The banner and the audit page
//! (File › Info) say the watch's words in the interface's language, never its codes.

use std::sync::Arc;

use super::*;

/// How many findings the banner lists before pointing at the audit page.
const MAX_SHOWN: usize = 3;

/// The watch's report for `account` ([`Session::security_snapshot`]: its findings, its journal,
/// the messages that vanished), worked out again only when the watch changes
/// ([`Session::watch_revision`]), not at every frame of the reading pane or the audit page.
pub(crate) fn snapshot(ctx: &egui::Context, s: &Session, account: &str) -> Arc<serde_json::Value> {
    let id = egui::Id::unique(("watch-snapshot", account));
    let revision = s.watch_revision();
    if let Some((r, kept)) = ctx.data(|d| d.get_temp::<(u64, Arc<serde_json::Value>)>(id))
        && r == revision
    {
        return kept;
    }
    let made = Arc::new(s.security_snapshot(account));
    ctx.data_mut(|d| d.insert_temp(id, (revision, made.clone())));
    made
}

/// How much a finding weighs, in the interface's words.
pub(crate) fn severity_label(severity: &str) -> &'static str {
    match severity {
        "critical" => tl!("Critical"),
        "warning" => tl!("Warning"),
        _ => tl!("Information"),
    }
}

/// One line for a finding of the rules or the signals: one already there at the first audit
/// (nothing accepted yet) is said to be there, not to have changed. A whole sentence for each
/// signal and each case, so every language can say it its own way (« les délégués ont changé »).
pub(crate) fn finding_line(f: &serde_json::Value) -> String {
    let severity = severity_label(f["severity"].as_str().unwrap_or(""));
    let Some(signal) = f["signal"].as_str() else {
        let name = f["ruleName"].as_str().unwrap_or("");
        return tf!("{severity} — the rule “{name}” looks like an intruder's", severity = severity, name = name);
    };
    let there = f["change"].as_str() == Some("existing");
    match (signal, there) {
        ("oof", true) => tf!("{severity} — automatic replies are on for this account", severity = severity),
        ("oof", false) => tf!("{severity} — this account's automatic replies changed", severity = severity),
        ("delegates", true) => tf!("{severity} — this account has delegates", severity = severity),
        ("delegates", false) => tf!("{severity} — this account's delegates changed", severity = severity),
        ("permissions", true) => tf!("{severity} — others can read this account's Inbox", severity = severity),
        ("permissions", false) => tf!("{severity} — the permissions on this account's Inbox changed", severity = severity),
        ("folders", true) => tf!("{severity} — this account has hidden folders", severity = severity),
        ("folders", false) => tf!("{severity} — this account's hidden folders changed", severity = severity),
        ("associatedRules", true) => tf!("{severity} — this account's Inbox has hidden rule items", severity = severity),
        ("associatedRules", false) => tf!("{severity} — this account's hidden rule items changed", severity = severity),
        _ => tf!("{severity} — {what}", severity = severity, what = tl!("Something else the watch found")),
    }
}

/// One line for a fraud finding.
pub(crate) fn fraud_line(f: &serde_json::Value) -> String {
    match f["kind"].as_str().unwrap_or("") {
        "newBankDetails" => {
            let who = f["who"].as_str().unwrap_or("");
            let last4 = f["last4"].as_str().unwrap_or("");
            if f["asked"].as_bool() == Some(true) {
                tf!("{who} asks for a change of bank details (account ending {last4})", who = who, last4 = last4)
            } else {
                tf!("{who} sent a new bank account number (ending {last4})", who = who, last4 = last4)
            }
        }
        "unknownOutgoing" => tf!("a bank account number you never sent (ending {last4})", last4 = f["last4"].as_str().unwrap_or("")),
        "vanished" => {
            tf!("{count} message(s) vanished from {folder}", count = f["count"].as_u64().unwrap_or(0), folder = f["folder"].as_str().unwrap_or(""))
        }
        "vanishedBurst" => tf!(
            "{count} messages vanished from {folder} in the last hour",
            count = f["count"].as_u64().unwrap_or(0),
            folder = f["folder"].as_str().unwrap_or("")
        ),
        _ => tl!("Something else the watch found").to_string(),
    }
}

/// The banner, when the account has an unaccepted finding. `account`: the one the pane shows.
/// Each line wraps, and the buttons go to the next line when they run out of room, so all of
/// them show however narrow the pane: a rule's buttons under its own line (they name it on
/// hover too), the account's under all of them — « Confirm by phone » only for a bank account
/// number. Past [`MAX_SHOWN`] lines, « and N more » opens the audit page.
pub(crate) fn watch_banner(s: &Session, t: &Tokens, ui: &mut Ui, account: &str, acts: &mut Vec<Action>) {
    let snap = snapshot(ui.ctx(), s, account);
    // Information (what an ordinary mailbox has) is for the audit page, not the banner.
    let worth = |f: &&serde_json::Value| f["severity"].as_str().is_some_and(|v| v != "info");
    let mut findings: Vec<&serde_json::Value> = snap["findings"].as_array().into_iter().flatten().filter(worth).collect();
    findings.extend(snap["signalFindings"].as_array().into_iter().flatten().filter(worth));
    let fraud: Vec<&serde_json::Value> = snap["fraud"]["findings"].as_array().into_iter().flatten().filter(worth).collect();
    let critical = findings.iter().chain(fraud.iter()).any(|f| f["severity"].as_str() == Some("critical"));
    if findings.is_empty() && fraud.is_empty() {
        return;
    }
    // The gravest first, so what's cut past the lines shown is the least grave.
    let weight = |f: &&serde_json::Value| match f["severity"].as_str() {
        Some("critical") => 0,
        _ => 1,
    };
    findings.sort_by_key(weight);
    let mut fraud = fraud;
    fraud.sort_by_key(weight);
    let shown_findings = findings.len().min(MAX_SHOWN);
    let shown_fraud = fraud.len().min(MAX_SHOWN.saturating_sub(shown_findings).max(1));
    let left = (findings.len() - shown_findings) + (fraud.len() - shown_fraud);
    let banking = |f: &&serde_json::Value| matches!(f["kind"].as_str(), Some("newBankDetails" | "unknownOutgoing"));
    let bank = fraud.iter().any(banking);
    let mut from_server = findings.iter().chain(fraud.iter().filter(|f| !banking(f)));
    let server = from_server.clone().next().is_some();
    let server_critical = from_server.any(|f| f["severity"].as_str() == Some("critical"));
    let color = if critical { t.danger } else { t.warn };
    let line = |ui: &mut Ui, text: String| {
        ui.add(egui::Label::new(RichText::new(text).color(t.text).small()).wrap());
    };
    egui::Frame::new().fill(color.gamma_multiply(0.12)).corner_radius(6).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Warning, color);
            ui.vertical(|ui| {
                // As wide as what's left, never wider: what doesn't fit goes to the next line.
                ui.set_max_width(ui.available_width());
                // What the server shows (its rules, its signals) and mail vanishing say the account
                // may be compromised; a correspondent's new bank details are a fraud to check, under
                // their own title. Both, when there are both.
                if server {
                    let title =
                        if server_critical { tl!("This account shows signs of compromise") } else { tl!("Something changed on this account") };
                    ui.add(egui::Label::new(RichText::new(title).color(t.text)).wrap());
                }
                if bank {
                    ui.add(egui::Label::new(RichText::new(tl!("Bank details to check before paying")).color(t.text)).wrap());
                }
                for f in findings.iter().take(shown_findings) {
                    line(ui, finding_line(f));
                    // A rule's own buttons, under its line.
                    let id = f["ruleId"].as_str().unwrap_or("").to_string();
                    if f["signal"].is_null() && !id.is_empty() {
                        let name = f["ruleName"].as_str().unwrap_or("").to_string();
                        ui.horizontal_wrapped(|ui| {
                            // While Outlook keeps its own copy of the rules, asked first (issue #214).
                            if ui.button(tl!("Disable the rule")).on_hover_text(&name).clicked() {
                                let change =
                                    crate::dialogs::RuleChange::Run("rules.server.enabled", json!({"account": account, "id": id, "enabled": false}));
                                acts.push(crate::dialogs::server_rule_change(s, account, change, false));
                            }
                            // It can't be undone: asked first, the rule named.
                            if ui.button(tl!("Delete the rule")).on_hover_text(&name).clicked() {
                                acts.push(Action::Dialog(crate::Dialog::ConfirmDeleteServerRule {
                                    account: account.to_string(),
                                    id: id.clone(),
                                    name: name.clone(),
                                    back: false,
                                    replace_copy: s.outlook_rules_copy_kept(account),
                                }));
                            }
                        });
                        ui.add_space(2.0);
                    }
                }
                for f in fraud.iter().take(shown_fraud) {
                    line(ui, fraud_line(f));
                }
                if left > 0
                    && ui
                        .link(RichText::new(tf!("and {n} more", n = crate::widgets::count_text(left as u64))).small())
                        .on_hover_text(tl!("Mailbox watch"))
                        .clicked()
                {
                    acts.push(Action::Backstage(crate::panes::backstage::Page::Info));
                }
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tl!("This is me")).on_hover_text(tl!("Accept the rules and signals as they are now")).clicked() {
                        acts.push(Action::Run("security.rules.accept", json!({"account": account})));
                    }
                    if bank {
                        let advice_id = egui::Id::unique(("watch-phone-advice", account));
                        let mut open = ui.data_mut(|d| d.get_temp::<bool>(advice_id).unwrap_or(false));
                        if ui.button(tl!("Confirm by phone")).clicked() {
                            open = !open;
                            ui.data_mut(|d| d.insert_temp(advice_id, open));
                        }
                        if open {
                            line(ui, tl!("Before paying a new bank account number, call the sender at a number you already know.").to_string());
                        }
                    }
                });
            });
        });
    });
    ui.add_space(8.0);
}
