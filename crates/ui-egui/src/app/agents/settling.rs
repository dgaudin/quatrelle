// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The commands agents had run whose answer is a server's, still to come: the agent is answered once it is there,
//! not that it is waited for (issue #255). A setting read from the server; and a Teams conversation begun
//! (`teams.create`), which may end with nothing sent: refused, or one someone else began whom the user hasn't
//! accepted. The agent is told which, and why. And a message saved as a PDF or as Outlook message files (`.msg`), made
//! off the window's thread.

use quatrelle_engine::TeamsCreating;

use super::*;

/// A command that asks a server, answering `pending`: its answer is what it reads with `refresh` false, once that
/// isn't pending any more.
const SETTLES: [&str; 1] = ["account.vacation"];
/// How long a server's answer is awaited, in seconds.
const SETTLE_WAIT: f64 = 60.0;

/// A command run whose answer is awaited from the server.
#[derive(Clone, Debug)]
pub(super) struct Settling {
    pub(super) ticket: u64,
    command: String,
    params: Value,
    /// The Teams conversation it asked for, by the name the engine gave it, when it is one that is created.
    creation: Option<String>,
    /// The PDF it asked for, made off the window's thread.
    pdf: Option<u64>,
    /// The `.msg` files it asked for, made off the window's thread too.
    msg: Option<u64>,
    /// When it was first looked at (the window's clock), once it has been.
    since: Option<f64>,
}

impl MailApp {
    /// Whether what `command` came to (`ran`) is a server's answer still to come: it is then awaited, and given under
    /// `ticket`.
    pub(super) fn agent_awaits(&mut self, ticket: u64, command: &str, params: &Value, ran: &Result<Value, String>) -> bool {
        let Ok(answered) = ran else { return false };
        // By what the engine waits for: with an account kept from agents, `ran` doesn't say it.
        let creation = match &self.session.teams.creating {
            Some(TeamsCreating::Waiting { local }) if command == "teams.create" => Some(local.clone()),
            _ => None,
        };
        let pending = SETTLES.contains(&command) && answered.get("pending").and_then(Value::as_bool) == Some(true);
        let (pdf, msg) = (self.session.pdf_asked.take(), self.session.msgs.asked.take());
        if pending || creation.is_some() || pdf.is_some() || msg.is_some() {
            let awaited = Settling { ticket, command: command.to_string(), params: params.clone(), creation, pdf, msg, since: None };
            self.ui.agents.settling.push(awaited);
            return true;
        }
        false
    }

    /// The commands awaiting a server's answer, answered once it came, or after [`SETTLE_WAIT`]
    /// with what there is: every frame, at the window's time `now`.
    pub(crate) fn agents_settle(&mut self, now: f64) {
        for mut w in std::mem::take(&mut self.ui.agents.settling) {
            let since = *w.since.get_or_insert(now);
            let answer = match (&w.creation, w.pdf, w.msg) {
                (Some(local), ..) => self.session.teams_creation_answer(local),
                (None, Some(id), _) => self.pdf_answer(id),
                (None, None, Some(ask)) => self.msg_answer(ask),
                (None, None, None) => self.answer_read(&w),
            };
            let answer = match answer {
                Some(answer) => self.agent_given(answer),
                None if w.pdf.is_some() || w.msg.is_some() || now - since < SETTLE_WAIT => {
                    self.ui.agents.settling.push(w);
                    continue;
                }
                None if w.creation.is_some() => Err("the conversation is still being created: its message goes once it exists, unless \
                                                     whoever is there has to be accepted by the user first; don't ask again"
                    .into()),
                None => Err(format!("`{}`: the server didn't answer within a minute; ask again with \"refresh\": false later", w.command)),
            };
            self.ui.agents.decided.push((w.ticket, answer));
        }
    }

    /// The answer of a command that says `pending` until the server's came: none while it does.
    fn answer_read(&mut self, w: &Settling) -> Option<Result<Value, String>> {
        let mut asked = w.params.clone();
        if let Some(o) = asked.as_object_mut() {
            o.insert("refresh".into(), json!(false));
        }
        let read = self.session.run(&w.command, &asked).map_err(|e| e.to_string());
        let waiting = read.as_ref().is_ok_and(|v| v.get("pending").and_then(Value::as_bool) == Some(true));
        (!waiting).then_some(read)
    }

    /// Whether answers are awaited from servers for agents.
    pub fn agents_settling(&self) -> bool {
        !self.ui.agents.settling.is_empty()
    }
}
