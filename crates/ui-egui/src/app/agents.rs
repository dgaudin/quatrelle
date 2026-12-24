// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! AI agents in the open window (issue #255): what Quatrelle's MCP server asks of it, over the
//! control channel the desktop app serves while the user lets agents in (File › Options › AI
//! agents). What reads (the agents' tools, the commands there are, what the window shows) is
//! answered at once and changes nothing. A command waits for the user, in a small window of its
//! own above the rest (a dialog being filled in stays): Allow, Always allow (that command, from
//! then on), or Deny. What agents asked, and what came of it, is listed in File › Info.

use std::collections::VecDeque;

use serde_json::{Value, json};

use crate::*;

mod described;
mod digest;
mod talk;
mod undoing;
mod voice;

use described::turns;

/// What agents asked lately, kept for File › Info.
const LOG_KEPT: usize = 50;
/// The most commands waiting for the user at once; past that, one is refused.
const ASKS_MAX: usize = 8;
/// The most characters of each line of a question its notification shows: a hundred recipients
/// don't push out the next line's.
const NOTIFIED: usize = 160;
/// The most characters of a command's params the asking window shows; past that, it says so.
const PARAMS_SHOWN: usize = 20_000;

/// How the window answers a request.
#[derive(Debug, PartialEq)]
pub enum AgentAnswer {
    /// Answered.
    Now(Result<Value, String>),
    /// Waits for the user: [`MailApp::agent_decisions`] gives its answer under this ticket.
    Asking(u64),
}

/// A command an agent asked to run, waiting for the user.
#[derive(Clone, Debug)]
pub struct AgentAsk {
    pub ticket: u64,
    pub command: String,
    pub label: &'static str,
    pub params: Value,
    /// The params as the asking window shows them, made once.
    pub shown: String,
    /// What it's about, in words, made once ([`MailApp::told`]).
    pub about: Vec<String>,
    /// The texts that go, whole.
    pub texts: Vec<String>,
    /// What it acts on can't be named, or is refused to an agent: it is said, and nobody can allow it.
    pub unnamed: bool,
    /// The one of its words that says why, when it is refused.
    pub why: Option<String>,
    /// The sound it would send isn't here, to be sent (yet, or at all): nor can this be allowed.
    pub waits: bool,
    /// That sound, copied: what goes.
    pub(crate) held: Option<voice::Held>,
    /// Whether those words say every param it has (but secrets): if not, its details are shown
    /// unfolded.
    pub all_said: bool,
    /// What it acts on beyond its params, as it was asked ([`MailApp::acts_on`]): changed by
    /// Allow, it asks again.
    pub acts: Vec<String>,
    /// For a Send, the digest of the message as it was asked about, made on a lane
    /// ([`digest::SendDigest`]): Allow waits for it.
    pub(crate) sent: Option<digest::SendDigest>,
    /// A Send allowed, the message as it was then being digested, to be compared with the one
    /// asked about.
    pub(crate) allowing: Option<digest::Allowing>,
    /// Asked again: what it would do changed after it was asked.
    pub changed: bool,
    /// The session's stamp when it was last said ([`quatrelle_engine::Session::stamp`]).
    said_at: (u64, i64),
}

impl AgentAsk {
    /// Its digests no longer wanted: it was answered, withdrawn, refused or asked again.
    fn stop(&self) {
        if let Some(d) = &self.sent {
            d.stop();
        }
        if let Some(h) = &self.held {
            h.stop();
        }
        if let Some(a) = &self.allowing {
            a.stop();
        }
    }
}

/// What a command an agent asks for is about, in words.
#[derive(Clone, Debug, Default)]
struct About {
    lines: Vec<String>,
    texts: Vec<String>,
    /// The params the words say whole, and whether that is every one.
    params: Vec<&'static str>,
    every: bool,
    unnamed: bool,
    why: Option<String>,
    waits: bool,
}

impl AgentAsk {
    /// What it's about is `now`.
    fn tell(&mut self, now: About) {
        (self.about, self.texts, self.all_said) = (now.lines, now.texts, now.every);
        (self.unnamed, self.why, self.waits) = (now.unnamed, now.why, now.waits);
    }

    /// Whether the question says what `now` does.
    fn says(&self, now: &About) -> bool {
        self.about == now.lines && self.texts == now.texts && (self.unnamed, self.waits) == (now.unnamed, now.waits)
    }

    /// Whether the user can allow it: all it acts on is named, and here.
    fn can_allow(&self) -> bool {
        !self.unnamed && !self.waits
    }
}

/// What an agent asked, and what came of it.
#[derive(Clone, Debug)]
pub struct AgentLogLine {
    pub at: i64,
    /// The tool, or the command's id.
    pub what: String,
    pub outcome: AgentOutcome,
}

/// What came of an agent's request.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentOutcome {
    /// Read; nothing changed.
    Read,
    /// The command ran.
    Ran,
    /// The user didn't allow it.
    Denied,
    /// It failed: why, as the engine said.
    Failed(String),
}

impl AgentOutcome {
    /// As File › Info says it.
    pub fn text(&self) -> String {
        match self {
            AgentOutcome::Read => tl!("Looked, changed nothing").to_string(),
            AgentOutcome::Ran => tl!("Ran").to_string(),
            AgentOutcome::Denied => tl!("You didn't allow it").to_string(),
            AgentOutcome::Failed(why) => tf!("Didn't run: {why}", why = why),
        }
    }
}

/// What agents asked of the window, and what's waiting.
#[derive(Default)]
pub struct Agents {
    pub(crate) asks: Vec<AgentAsk>,
    decided: Vec<(u64, Result<Value, String>)>,
    pub(crate) log: VecDeque<AgentLogLine>,
    next: u64,
    /// The ask last brought to the user's attention.
    announced: u64,
    /// Commands run whose answer is the server's, awaited ([`SETTLES`]).
    settling: Vec<Settling>,
}

/// A command that asks a server, answering `pending` (issue #255: an agent was given only that):
/// its answer is what it reads with `refresh` false, once that isn't pending any more.
const SETTLES: [&str; 1] = ["account.vacation"];
/// How long a server's answer is awaited, in seconds.
const SETTLE_WAIT: f64 = 60.0;

/// A command run whose answer is awaited from the server.
#[derive(Clone, Debug)]
struct Settling {
    ticket: u64,
    command: String,
    params: Value,
    /// When it was first looked at (the window's clock), once it has been.
    since: Option<f64>,
}

/// A reply's error, refused because agents are off.
pub const AGENTS_OFF: &str = "AI agents are turned off in Quatrelle: File › Options › AI agents › Let AI agents use Quatrelle";

impl MailApp {
    /// Answer a request an agent sent the window: `method` with `params`, as the control channel
    /// has them.
    pub fn agent_request(&mut self, method: &str, params: &Value) -> AgentAnswer {
        if !self.session.prefs.agents {
            return AgentAnswer::Now(Err(AGENTS_OFF.into()));
        }
        let text = |name: &str| params.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
        match method {
            "agents.read" => {
                let tool = text("tool");
                let args = params.get("args").cloned().unwrap_or_else(|| json!({}));
                let read = self.session.agent_read(&tool, &args);
                self.agent_note_read(&tool, &read);
                AgentAnswer::Now(read)
            }
            "engine.commands" => AgentAnswer::Now(Ok(self.agent_commands(&text("search")))),
            "ui.inspect" => {
                // What the window shows can be a message's subject and who it's from: noted.
                self.agent_log("inspect".into(), AgentOutcome::Read);
                AgentAnswer::Now(Ok(self.agent_inspect()))
            }
            "engine.execute" => self.agent_execute(&text("command"), params.get("params").cloned().unwrap_or_else(|| json!({}))),
            other => AgentAnswer::Now(Err(format!("unknown method `{other}`"))),
        }
    }

    /// Whether an agent may have a picture of the window now, noted as what it read when it may:
    /// agents let in, and no account kept from them (the window could show it: the calendar
    /// shows every account's).
    pub fn agent_may_picture(&mut self) -> Result<(), String> {
        if !self.session.prefs.agents {
            return Err(AGENTS_OFF.into());
        }
        if !self.session.prefs.agents_hidden.is_empty() {
            return Err("no picture of the window while an account is kept from AI agents: it could show it".into());
        }
        self.agent_log("screenshot".into(), AgentOutcome::Read);
        Ok(())
    }

    /// A command an agent asks to run: at once when the user always allows it, else asked about.
    fn agent_execute(&mut self, command: &str, params: Value) -> AgentAnswer {
        if !params.is_object() {
            return AgentAnswer::Now(Err("a command's params are an object".into()));
        }
        let label = match self.agent_gate(command, &params) {
            Ok(label) => label,
            Err(e) => return AgentAnswer::Now(Err(e)),
        };
        if self.agent_runs_unasked(command, Some(&params)) {
            let ran = self.agent_run(command, &params);
            if awaits_server(command, &ran) {
                self.ui.agents.next = self.ui.agents.next.wrapping_add(1);
                let ticket = self.ui.agents.next;
                self.ui.agents.settling.push(Settling { ticket, command: command.to_string(), params, since: None });
                return AgentAnswer::Asking(ticket);
            }
            return AgentAnswer::Now(ran);
        }
        if self.ui.agents.asks.len() >= ASKS_MAX {
            return AgentAnswer::Now(Err("too many commands are waiting for the user's answer".into()));
        }
        self.ui.agents.next = self.ui.agents.next.wrapping_add(1);
        let ticket = self.ui.agents.next;
        let shown = shown_params(&params);
        let held = self.held_sound(command, &params);
        // Who someone outside looks like is told against the people the user knows, gathered by now.
        if command.starts_with("teams.") {
            self.session.keep_senders();
        }
        let now = self.told(command, &params, held.as_ref());
        let acts = self.acts_on(command, &params);
        let sent = self.sent_digest(command);
        let mut ask = AgentAsk {
            ticket,
            command: command.to_string(),
            label,
            params,
            shown,
            about: Vec::new(),
            texts: Vec::new(),
            unnamed: false,
            why: None,
            waits: false,
            held,
            all_said: false,
            acts,
            sent,
            allowing: None,
            changed: false,
            said_at: self.session.stamp(),
        };
        ask.tell(now);
        self.ui.agents.asks.push(ask);
        AgentAnswer::Asking(ticket)
    }

    /// Whether agents run `command` with `params` without the window asking first: always
    /// allowed on its own, or every command is, and it isn't one still asked about
    /// ([`quatrelle_engine::CommandSpec::asks`]). Without `params`, one that may be is taken as
    /// being.
    fn agent_runs_unasked(&self, command: &str, params: Option<&Value>) -> bool {
        let s = &self.session;
        // A command that asks is never run without asking, not even one the user put in
        // "always allow": what reaches past the mailbox stays asked, always.
        if let Some(c) = s.registry().get(command)
            && c.asks.is_some_and(|f| params.is_none_or(|v| f(s, v)))
        {
            return false;
        }
        s.prefs.agents_always.iter().any(|c| c == command) || s.prefs.agents_always_all
    }

    /// Whether agents run `command` without the window asking, as `engine.commands` lists it:
    /// `true` or `false`, or `null` when it asks only for some params (it depends on them).
    fn agent_without_asking(&self, c: &quatrelle_engine::CommandSpec) -> Value {
        if !self.session.prefs.agents_always_all && !self.session.prefs.agents_always.iter().any(|x| *x == c.id) {
            return json!(false);
        }
        match c.asks {
            None => json!(true),
            Some(f) => {
                if f(&self.session, &json!({})) {
                    json!(false)
                } else {
                    Value::Null
                }
            }
        }
    }

    /// Whether an agent may have `command` run with `params` now, asked when it asks, every frame
    /// while it waits and again as the user allows it: [`Session::agent_may_run`]'s, and, with an
    /// account kept from agents, not while the window shows that account's mail (a command
    /// without params acts on what's shown).
    fn agent_gate(&self, command: &str, params: &Value) -> Result<&'static str, String> {
        let label = self.session.agent_may_run(command, params)?;
        if self.agent_window_shows_kept() {
            return Err("Quatrelle's window shows an account kept from AI agents: no command of theirs runs while it does".into());
        }
        Ok(label)
    }

    /// The window shows mail of an account kept from agents: its folder (or every account's,
    /// as All Inboxes and the Outbox do), a search that looks in it (whatever it found), the
    /// calendar, contacts or tasks (every account's), a message of it listed, selected, open or
    /// being written.
    fn agent_window_shows_kept(&self) -> bool {
        let s = &self.session;
        if s.prefs.agents_hidden.is_empty() {
            return false;
        }
        let view = match &s.view {
            quatrelle_engine::View::Folder { account, .. } => !s.agent_sees(account),
            quatrelle_engine::View::Empty => false,
            _ => true,
        };
        view || s.module != quatrelle_engine::Module::Mail
            || s.agent_search_reaches_kept()
            || s.list.iter().any(|m| !s.agent_sees(&m.key.account))
            || s.acted_on().iter().any(|k| !s.agent_sees(&k.account))
            || s.reading.as_ref().is_some_and(|r| !s.agent_sees(&r.key.account))
            || s.compose.as_ref().is_some_and(|c| !s.agent_sees(&c.account))
    }

    /// Run an agent's command, and note it. With an account kept from agents, what the command
    /// returns isn't given them: a command can read (`list.messages`, `account.list`…), and
    /// only the reading tools leave that account out.
    fn agent_run(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let ran = self.session.run_for_agent(command, params);
        self.agent_ran(command, ran)
    }

    /// What an agent's `command` came to, noted, as it is given back.
    fn agent_ran(&mut self, command: &str, ran: quatrelle_engine::CmdResult) -> Result<Value, String> {
        let ran = ran.map_err(|e| e.to_string());
        self.agent_log(command.to_string(), ran.as_ref().map_or_else(|e| AgentOutcome::Failed(e.clone()), |_| AgentOutcome::Ran));
        if self.session.prefs.agents_hidden.is_empty() {
            ran
        } else {
            ran.map(|_| json!({"ran": true, "result": "not given while an account is kept from AI agents"}))
        }
    }

    /// The asks that may no longer run (agents let ask no more, an account kept meanwhile, the
    /// window showing one) are refused, each said; one that can't be allowed as it is, something in
    /// it not named or not here yet, is said again as things are, once they moved: every frame, before the
    /// user is asked.
    pub(crate) fn agents_recheck(&mut self) {
        let asks = std::mem::take(&mut self.ui.agents.asks);
        for mut ask in asks {
            match self.agent_gate(&ask.command, &ask.params) {
                Ok(_) => {
                    let now = self.session.stamp();
                    if !ask.can_allow() && (ask.waits || ask.said_at != now) {
                        ask.said_at = now;
                        ask.tell(self.told(&ask.command, &ask.params, ask.held.as_ref()));
                        ask.acts = self.acts_on(&ask.command, &ask.params);
                    }
                    self.ui.agents.asks.push(ask);
                }
                Err(e) => {
                    ask.stop();
                    self.agent_log(ask.command.clone(), AgentOutcome::Failed(e.clone()));
                    self.ui.agents.decided.push((ask.ticket, Err(e)));
                }
            }
        }
    }

    /// The ask under `ticket` taken back, unanswered: the agent cancelled it or gave up waiting,
    /// or it waited too long. Whether it was still waiting.
    pub fn agent_withdraw(&mut self, ticket: u64) -> bool {
        let before = self.ui.agents.asks.len() + self.ui.agents.settling.len();
        for a in self.ui.agents.asks.iter().filter(|a| a.ticket == ticket) {
            a.stop();
        }
        self.ui.agents.asks.retain(|a| a.ticket != ticket);
        self.ui.agents.settling.retain(|a| a.ticket != ticket);
        self.ui.agents.asks.len() + self.ui.agents.settling.len() != before
    }

    /// The commands awaiting a server's answer, answered once it came, or after [`SETTLE_WAIT`]
    /// with what there is: every frame, at the window's time `now`.
    pub(crate) fn agents_settle(&mut self, now: f64) {
        for mut w in std::mem::take(&mut self.ui.agents.settling) {
            let since = *w.since.get_or_insert(now);
            let mut asked = w.params.clone();
            if let Some(o) = asked.as_object_mut() {
                o.insert("refresh".into(), json!(false));
            }
            let read = self.session.run(&w.command, &asked).map_err(|e| e.to_string());
            let waiting = read.as_ref().is_ok_and(|v| v.get("pending").and_then(Value::as_bool) == Some(true));
            if waiting && now - since < SETTLE_WAIT {
                self.ui.agents.settling.push(w);
                continue;
            }
            let answer = if waiting {
                Err(format!("`{}`: the server didn't answer within a minute; ask again with \"refresh\": false later", w.command))
            } else if self.session.prefs.agents_hidden.is_empty() {
                read
            } else {
                read.map(|_| json!({"ran": true, "result": "not given while an account is kept from AI agents"}))
            };
            self.ui.agents.decided.push((w.ticket, answer));
        }
    }

    /// Whether answers are awaited from servers for agents.
    pub fn agents_settling(&self) -> bool {
        !self.ui.agents.settling.is_empty()
    }

    /// The user's answer to the command waiting under `ticket`: `allow` (and, with `always`, that
    /// command from then on), or not.
    pub fn agent_decide(&mut self, ticket: u64, allow: bool, always: bool) {
        let Some(i) = self.ui.agents.asks.iter().position(|a| a.ticket == ticket) else { return };
        let mut ask = self.ui.agents.asks.remove(i);
        // What the window said is what runs: a draft sent elsewhere, other messages selected or
        // another one open since it asked (by the agent's next command, or the user meanwhile)
        // asks again, as things are now.
        if allow {
            // Allowed already, its message being compared: once is enough.
            if ask.allowing.is_some() {
                self.ui.agents.asks.insert(i, ask);
                return;
            }
            let (now, acts) = (self.told(&ask.command, &ask.params, ask.held.as_ref()), self.acts_on(&ask.command, &ask.params));
            let writing = ask.command == "compose.send" && self.session.compose.is_some();
            if !ask.says(&now) || acts != ask.acts || writing != ask.sent.is_some() {
                self.ask_again(&mut ask);
                self.ui.agents.asks.insert(i, ask);
                return;
            }
            // What it is about can't be said: there is nothing to allow.
            if !ask.can_allow() {
                self.ui.agents.asks.insert(i, ask);
                return;
            }
            // A Send goes once the message as it is now is digested, off the window's thread, and
            // found the one asked about.
            if ask.sent.is_some() {
                self.ui.agents.asks.insert(i, ask);
                self.allow_send(i, always);
                return;
            }
        }
        if allow {
            self.agent_allowed(ask, always);
        } else {
            ask.stop();
            self.agent_log(ask.command.clone(), AgentOutcome::Denied);
            self.ui.agents.decided.push((ticket, Err(format!("the user didn't allow `{}`", ask.command))));
        }
    }

    /// `ask` allowed (`always`: and its command from then on), as things are now, not as they
    /// were when it asked: run, its answer given (or awaited from the server).
    fn agent_allowed(&mut self, mut ask: AgentAsk, always: bool) {
        // The sound it sends stays, until it is sent.
        let held = ask.held.take();
        ask.stop();
        let answer = match self.agent_gate(&ask.command, &ask.params) {
            Ok(_) => {
                if always {
                    let _ = self.session.run("options.agentsAlways", &json!({"allow": ask.command}));
                }
                let ran = self.agent_run_asked(&ask.command, &ask.params, held);
                if awaits_server(&ask.command, &ran) {
                    self.ui.agents.settling.push(Settling { ticket: ask.ticket, command: ask.command, params: ask.params, since: None });
                    return;
                }
                ran
            }
            Err(e) => {
                held.iter().for_each(voice::Held::stop);
                self.agent_log(ask.command.clone(), AgentOutcome::Failed(e.clone()));
                Err(e)
            }
        };
        self.ui.agents.decided.push((ask.ticket, answer));
    }

    /// The answers the user gave since the last call, each under its ticket.
    pub fn agent_decisions(&mut self) -> Vec<(u64, Result<Value, String>)> {
        std::mem::take(&mut self.ui.agents.decided)
    }

    /// Whether commands agents asked to run are waiting for the user.
    pub fn agents_asking(&self) -> bool {
        !self.ui.agents.asks.is_empty()
    }

    /// Everything waiting is refused: agents were turned off, or the channel closed.
    pub fn agents_refuse_all(&mut self, why: &str) {
        for ask in std::mem::take(&mut self.ui.agents.asks) {
            ask.stop();
            self.ui.agents.decided.push((ask.ticket, Err(why.to_string())));
        }
    }

    /// Note what an agent asked, and what came of it. The tool or command is the agent's own
    /// text, so it's cut short, as is why it failed.
    fn agent_log(&mut self, what: String, outcome: AgentOutcome) {
        let outcome = match outcome {
            AgentOutcome::Failed(e) => AgentOutcome::Failed(e.chars().take(200).collect()),
            o => o,
        };
        let what = what.chars().take(80).collect();
        self.ui.agents.log.push_back(AgentLogLine { at: self.session.clock.now, what, outcome });
        while self.ui.agents.log.len() > LOG_KEPT {
            self.ui.agents.log.pop_front();
        }
    }

    /// Note what an agent read (`tool`) and how it went, for File › Info › What AI agents did:
    /// a read answered here, or off the window's thread (the desktop app's reads' worker), or
    /// refused before it was read.
    pub fn agent_note_read(&mut self, tool: &str, read: &Result<Value, String>) {
        self.agent_log(tool.to_string(), read.as_ref().map_or_else(|e| AgentOutcome::Failed(e.clone()), |_| AgentOutcome::Read));
    }

    /// What agents asked lately, the newest last.
    pub fn agents_log(&self) -> impl Iterator<Item = &AgentLogLine> {
        self.ui.agents.log.iter()
    }

    /// The commands there are (those whose id, label or place has `search`), as the CLI's
    /// `commands` lists them, with whether each can run now and whether agents run it without
    /// asking.
    fn agent_commands(&self, search: &str) -> Value {
        let s = search.trim().to_lowercase();
        let listed: Vec<Value> = self
            .session
            .registry()
            .all()
            .iter()
            // Not those never offered to agents (their own settings, which keys are trusted).
            .filter(|c| self.session.agent_command(c.id).is_ok())
            .filter(|c| s.is_empty() || [c.id, c.label, c.location].iter().any(|x| x.to_lowercase().contains(&s)))
            .map(|c| {
                let why = (c.enabled)(&self.session);
                let mut d = json!({
                    "id": c.id,
                    "label": c.label,
                    "location": c.location,
                    "params": c.params,
                    "enabled": why.is_none(),
                    // `null` when the command asks for some params and not others: it depends
                    // on what the agent passes.
                    "withoutAsking": self.agent_without_asking(c),
                });
                // Why not now, and (issue #255: "enabled: false unless something is selected")
                // that the messages a command acts on can be named instead.
                if let Some(why) = why {
                    d["why"] = json!(why);
                }
                if c.on_selection {
                    d["keys"] = json!("the messages it acts on, in the list shown: [key]; else those selected");
                }
                d
            })
            .collect();
        json!(listed)
    }

    /// What the window shows: where it is, what's open, what's waiting. What's of an account kept
    /// from agents is left out.
    fn agent_inspect(&self) -> Value {
        let s = &self.session;
        json!({
            "module": s.module,
            "view": match &s.view {
                quatrelle_engine::View::Folder { account, .. } if !s.agent_sees(account) => Value::Null,
                quatrelle_engine::View::Folder { account, folder } => json!({"account": account, "folder": folder}),
                other => json!(format!("{other:?}")),
            },
            "search": s.search.as_ref().map(|(q, _)| q.clone()),
            "listed": s.list.iter().filter(|m| s.agent_sees(&m.key.account)).count(),
            "selected": s.selection.iter().filter(|k| s.agent_sees(&k.account)).take(100).map(|k| k.to_id()).collect::<Vec<_>>(),
            "reading": s.reading.as_ref().filter(|r| s.agent_sees(&r.key.account)).map(|r| json!({"key": r.key.to_id(), "subject": r.parsed.as_ref().map(|m| m.subject.clone())})),
            "writing": s.compose.as_ref().filter(|c| s.agent_sees(&c.account)).map(|c| json!({"to": c.to, "subject": c.subject})),
            "dialog": self.ui.dialog.as_ref().map(|d| format!("{d:?}").split(['(', ' ', '{']).next().unwrap_or_default().to_string()),
            "accounts": s.accounts.iter().map(|a| a.config.id.clone()).filter(|a| s.agent_sees(a)).collect::<Vec<_>>(),
            "waitingForUser": self.ui.agents.asks.iter().map(|a| a.command.clone()).collect::<Vec<_>>(),
        })
    }

    /// The commands agents asked to run, waiting for the user: a small window above the rest.
    pub(crate) fn agents_asking_window(&mut self, ctx: &egui::Context) {
        if self.agents_settling() {
            self.agents_settle(ctx.input(|i| i.time));
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        self.agents_recheck();
        // The Sends allowed whose messages have been digested on the lane: sent, or asked again.
        self.agents_allowed();
        if self.agents_comparing() || self.ui.agents.asks.iter().any(|a| a.held.as_ref().is_some_and(voice::Held::pending)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let Some(ask) = self.ui.agents.asks.first().cloned() else { return };
        // Easy to miss behind the agent's own window (issue #255: calls timed out waiting): each
        // ask, as it comes up, brings Quatrelle forward and is said in a notification.
        if ask.ticket != self.ui.agents.announced {
            self.ui.agents.announced = ask.ticket;
            self.bring_forward(ctx);
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
            let mut body = tf!("An AI agent wants to: {command}", command = tl!(ask.label));
            // On a screen shared or locked: nothing of the mail or the conversations where their
            // words are hidden, only what the agent wants to do.
            let prefs = &self.session.prefs;
            let said = prefs.notifying.mail_text
                && prefs.notifying.reminders_text
                && quatrelle_engine::ChatService::ALL.into_iter().all(|c| prefs.chat_notify(c).text);
            for line in ask.about.iter().take(if said { 3 } else { 0 }) {
                body.push('\n');
                body.push_str(&crate::widgets::shorten(line, NOTIFIED));
            }
            if self.session.silence().is_none() {
                self.services.notify(tl!("An AI agent asks"), &body);
            }
        }
        let t = self.ui.tokens;
        let mut decided = None;
        // However much there is to say, its first lines and its buttons stay on the screen.
        let room = ctx.content_rect().height();
        egui::Window::new(tl!("An AI agent asks"))
            .id(egui::Id::unique("agents-asking"))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(egui::RichText::new(tf!("An AI agent wants to: {command}", command = tl!(ask.label))).strong());
                if ask.changed {
                    ui.add(egui::Label::new(egui::RichText::new(tl!("This changed since it was asked: look it over again.")).color(t.warn)).wrap());
                }
                // What it's about, in words; the command and its params as sent, folded away when the
                // words say every one.
                let most = if ask.texts.is_empty() { 0.4 } else { 0.25 };
                egui::ScrollArea::vertical().id_salt(("agent-about", ask.ticket)).max_height((room * most).max(60.0)).show(ui, |ui| {
                    // Why it can't be allowed is said by the buttons.
                    for line in ask.about.iter().filter(|l| ask.why.as_ref() != Some(*l)) {
                        ui.add(egui::Label::new(egui::RichText::new(line.as_str()).color(t.text)).wrap());
                    }
                });
                // The words that go, apart from the question's own, however long.
                for (n, text) in ask.texts.iter().enumerate() {
                    ui.label(egui::RichText::new(tl!("Message text")).color(t.dim).small());
                    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(4).inner_margin(6).show(ui, |ui| {
                        let area = egui::ScrollArea::vertical().id_salt(("agent-text", ask.ticket, n)).max_height((room * 0.2).clamp(48.0, 180.0));
                        area.show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(egui::Label::new(egui::RichText::new(text.as_str()).color(t.text)).wrap());
                        });
                    });
                }
                if ask.unnamed {
                    let why = ask.why.as_deref().unwrap_or(tl!("What this is about can't be named, so it can't be allowed."));
                    ui.add(egui::Label::new(egui::RichText::new(why).color(t.warn)).wrap());
                }
                egui::CollapsingHeader::new(tl!("Details"))
                    .id_salt(("agent-ask", ask.ticket))
                    .default_open(ask.about.is_empty() || !ask.all_said)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(ask.command.as_str()).monospace().color(t.dim));
                        if ask.params.as_object().is_some_and(|o| !o.is_empty()) {
                            egui::ScrollArea::vertical().max_height((room * 0.25).clamp(60.0, 220.0)).show(ui, |ui| {
                                ui.label(egui::RichText::new(ask.shown.as_str()).monospace().small());
                            });
                        }
                    });
                if self.ui.agents.asks.len() > 1 {
                    ui.label(egui::RichText::new(tf!("{n} more waiting", n = self.ui.agents.asks.len() - 1)).color(t.dim).small());
                }
                ui.add_space(6.0);
                // Allowed, while its message is compared with the one asked about: once is enough.
                let open = ask.allowing.is_none() && ask.can_allow();
                ui.horizontal(|ui| {
                    if ui.add_enabled(open, egui::Button::new(tl!("Allow"))).clicked() {
                        decided = Some((true, false));
                    }
                    let always = ui.add_enabled(open, egui::Button::new(tl!("Always allow")));
                    if always.on_hover_text(tl!("Agents run this command from now on without asking")).clicked() {
                        decided = Some((true, true));
                    }
                    if ui.button(tl!("Deny")).clicked() {
                        decided = Some((false, false));
                    }
                });
            });
        if let Some((allow, always)) = decided {
            self.agent_decide(ask.ticket, allow, always);
        }
    }
}

/// Whether a command's answer is a server's, still to come ([`SETTLES`]).
fn awaits_server(command: &str, ran: &Result<Value, String>) -> bool {
    SETTLES.contains(&command) && ran.as_ref().is_ok_and(|v| v.get("pending").and_then(Value::as_bool) == Some(true))
}

/// Param names whose value never shows in the asking window, whatever an agent sent.
const SECRET_PARAMS: &[&str] = &["password", "smtppassword", "passphrase", "pin", "secret", "token", "accesstoken", "refreshtoken"];

/// `v` with every secret-looking param's value replaced by `<redacted>`, as [`Secret`] does:
/// the window is a local display, and what an agent sent it is not for the screen.
fn mask_secrets(v: &Value, depth: usize) -> Value {
    if depth > 8 {
        return v.clone();
    }
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, val)| {
                    if SECRET_PARAMS.iter().any(|s| k.eq_ignore_ascii_case(s)) {
                        (k.clone(), Value::String("<redacted>".into()))
                    } else {
                        (k.clone(), mask_secrets(val, depth + 1))
                    }
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(|x| mask_secrets(x, depth + 1)).collect()),
        other => other.clone(),
    }
}

/// A command's params as the asking window shows them: every one, as JSON, up to
/// [`PARAMS_SHOWN`] characters, then how many more there are (never cut without a word).
/// Secrets are masked first.
fn shown_params(params: &Value) -> String {
    let all = serde_json::to_string_pretty(&mask_secrets(params, 0)).unwrap_or_default();
    let total = all.chars().count();
    if total <= PARAMS_SHOWN {
        return all;
    }
    let mut shown: String = all.chars().take(PARAMS_SHOWN).collect();
    shown.push('\n');
    shown.push_str(&tf!("… and {n} more characters", n = total - PARAMS_SHOWN));
    shown
}
