// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Options' AI agents card (upstream #255): whether agents may use Quatrelle through its MCP
//! server, how they connect, and the commands they run without asking. What they asked lately
//! is in File › Info ([`log`]).

use super::*;

pub(super) fn agents(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let rows = Rows(t);
    rows.group(ui, tl!("AI agents"), None, &mut |ui| {
        let about = tl!(
            "An AI assistant on this computer (Claude Desktop, Claude Code…) reads your mail, calendar, tasks and people through Quatrelle's MCP server, and asks here before each command it wants to run. Off, it reaches nothing."
        );
        rows.setting(ui, true, tl!("Let AI agents use Quatrelle"), Some(about), &mut |ui| {
            let mut on = s.prefs.agents;
            if widgets::switch(ui, t, &mut on, tl!("Let AI agents use Quatrelle")).changed() {
                acts.push(Action::Run("options.agents", json!({"on": on})));
            }
        });
        if s.prefs.agents {
            rows.setting(
                ui,
                false,
                tl!("Connect an assistant"),
                Some(tl!("Add Quatrelle's MCP server to it: the command quatrelle-cli with the argument mcp")),
                &mut |_| {},
            );
            let about =
                tl!("Sending, moving, answering an invitation… each asked about here first, unless you always allow it. Off, agents only read.");
            rows.setting(ui, false, tl!("Let AI agents ask to run commands"), Some(about), &mut |ui| {
                let mut on = s.prefs.agents_run;
                if widgets::switch(ui, t, &mut on, tl!("Let AI agents ask to run commands")).changed() {
                    acts.push(Action::Run("options.agentsRun", json!({"on": on})));
                }
            });
            if s.prefs.agents_run {
                let about = tl!("Still asked about first: sending to other people, accounts and security, the web, saving files, and deleting for good.");
                rows.setting(ui, false, tl!("Always allow every command"), Some(about), &mut |ui| {
                    let mut on = s.prefs.agents_always_all;
                    if widgets::switch(ui, t, &mut on, tl!("Always allow every command")).changed() {
                        acts.push(Action::Run("options.agentsAlwaysAll", json!({"on": on})));
                    }
                });
            }
            // Each account, read by agents or kept from them.
            if s.accounts.len() > 1 || !s.prefs.agents_hidden.is_empty() {
                rows.setting(
                    ui,
                    false,
                    tl!("Accounts AI agents read"),
                    Some(tl!("One turned off is left out of all they read, and they can't take pictures of the window")),
                    &mut |_| {},
                );
                for a in &s.accounts {
                    let id = a.config.id.as_str();
                    let name = if a.config.email.is_empty() { a.config.name.as_str() } else { a.config.email.as_str() };
                    rows.setting(ui, false, name, None, &mut |ui| {
                        let mut on = s.agent_sees(id);
                        if widgets::switch(ui, t, &mut on, name).changed() {
                            acts.push(Action::Run("options.agentsAccount", json!({"account": id, "on": on})));
                        }
                    });
                }
            }
        }
        if !s.prefs.agents_always.is_empty() {
            rows.setting(ui, false, tl!("Run without asking"), Some(tl!("Commands agents run without asking first")), &mut |_| {});
            // Each one by its name, its id below it, as the commands are listed to agents.
            for id in &s.prefs.agents_always {
                let label = s.registry().get(id).map(|c| tl!(c.label).to_string()).unwrap_or_else(|| id.clone());
                rows.setting(ui, false, &label, Some(id), &mut |ui| {
                    if ui.button(tl!("Forget")).clicked() {
                        acts.push(Action::Run("options.agentsAlways", json!({"forget": id})));
                    }
                });
            }
        }
    });
}

/// What agents asked lately, and what came of it (File › Info): the newest first.
pub(in crate::panes::backstage) fn log(s: &Session, t: &Tokens, agents: &crate::app::Agents, ui: &mut Ui) {
    let lines: Vec<&crate::AgentLogLine> = agents.log.iter().rev().collect();
    if lines.is_empty() && !s.prefs.agents {
        return;
    }
    card(ui, t, tl!("What AI agents did"), None, |ui: &mut Ui| {
        if lines.is_empty() {
            ui.label(RichText::new(tl!("Nothing yet")).color(t.dim));
        }
        for l in lines {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(crate::panes::calendar::hm(l.at, s)).color(t.dim));
                ui.label(RichText::new(l.what.as_str()).monospace());
                ui.label(RichText::new(l.outcome.text()).color(t.dim));
            });
        }
    });
}
