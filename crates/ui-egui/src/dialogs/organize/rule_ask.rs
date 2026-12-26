// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is asked before a rule may send mail by itself, and before rules run on mail already there
//! send or delete for good: each address in full, how many messages at most. The command that
//! asked (`{"ask": …}`) is run again `confirmed` on a yes alone, and only if it still asks for no
//! more than what was shown here.

use quatrelle_engine::{RuleSends, RunAsk};
use serde_json::Value;

use super::*;

/// The commands that ask.
const ASKING: [&str; 6] = ["rules.set", "rules.add", "rules.run", "rules.server.save", "rules.server.enabled", "rules.server.run"];

/// The most addresses said one by one; a rule has fewer.
const SHOWN: usize = 200;

/// The question a rules command asked.
#[derive(Clone, Debug)]
pub struct RuleAsk {
    command: &'static str,
    params: Value,
    asked: Asked,
    /// The rule's form it was asked from, back on a no.
    pub(crate) back: Option<Box<Dialog>>,
}

#[derive(Clone, Debug, PartialEq)]
enum Asked {
    /// Rules that would send by themselves from now on.
    Keep(Vec<RuleSends>),
    /// What running them now would send, or delete for good.
    Run(RunAsk),
}

impl Asked {
    fn read(answer: &Value) -> Option<Asked> {
        let ask = answer.get("ask")?;
        if ask.is_array() {
            serde_json::from_value(ask.clone()).ok().map(Asked::Keep)
        } else {
            serde_json::from_value(ask.clone()).ok().map(Asked::Run)
        }
    }

    /// Whether what was shown (`self`) says all that `now` would do.
    fn covers(&self, now: &Asked) -> bool {
        match (self, now) {
            (Asked::Keep(shown), Asked::Keep(now)) => now.iter().all(|n| shown.contains(n)),
            (Asked::Run(shown), Asked::Run(now)) => {
                now.to.iter().all(|a| shown.to.contains(a))
                    && (shown.replies || !now.replies)
                    && now.sends <= shown.sends
                    && now.deletes <= shown.deletes
                    && now.unread <= shown.unread
            }
            _ => false,
        }
    }
}

impl RuleAsk {
    /// The question in what `command`, run with `params`, answered, when it asks one.
    pub(crate) fn from_answer(command: &str, params: &Value, answer: &Value) -> Option<RuleAsk> {
        let command = ASKING.into_iter().find(|c| *c == command)?;
        let asked = Asked::read(answer)?;
        let mut params = params.clone();
        if let Some(p) = params.as_object_mut() {
            p.remove("confirmed");
        }
        Some(RuleAsk { command, params, asked, back: None })
    }

    /// Whether `command` may ask, so that its params are worth keeping.
    pub(crate) fn may_ask(command: &str) -> bool {
        ASKING.contains(&command)
    }

    /// Runs what was agreed to, unless it has come to do more than was shown since (rules
    /// changed, or mail came in, while the question waited): it's then asked again.
    pub(crate) fn agreed(self, s: &mut Session) -> Result<Option<RuleAsk>, String> {
        let answer = s.run(self.command, &self.params).map_err(|e| e.to_string())?;
        let Some(now) = Self::from_answer(self.command, &self.params, &answer) else { return Ok(None) };
        if !self.asked.covers(&now.asked) {
            return Ok(Some(now));
        }
        let mut params = self.params;
        if let Some(p) = params.as_object_mut() {
            p.insert("confirmed".into(), Value::Bool(true));
        }
        s.run(self.command, &params).map(|_| None).map_err(|e| e.to_string())
    }

    /// The run to do once the rules are kept (`thenRun`).
    pub(crate) fn then_run(&self) -> Option<Value> {
        self.params.get("thenRun").cloned()
    }
}

/// A line of text that wraps.
fn line(ui: &mut Ui, text: RichText) {
    ui.add(egui::Label::new(text).wrap());
}

/// An address as it's shown: whole, and a character nobody would see (one that turns the letters
/// around, a space of no width) drawn as one that isn't known, so that it's seen.
fn whole(address: &str) -> String {
    use quatrelle_engine::model::pim::teams::is_invisible;
    address.chars().map(|c| if c.is_control() || is_invisible(c) { '\u{FFFD}' } else { c }).collect()
}

/// The addresses, each in full on lines of its own: what's cut could be what matters.
fn addresses(ui: &mut Ui, to: &[String], t: &Tokens) {
    for a in to.iter().take(SHOWN) {
        let said = whole(a);
        ui.horizontal_top(|ui| {
            ui.add_space(12.0);
            line(ui, RichText::new(said).font(theme::bold(13.0)).color(t.text));
        });
    }
    if to.len() > SHOWN {
        line(ui, RichText::new(tf!("and {n} more", n = to.len() - SHOWN)).color(t.warn));
    }
}

pub(super) fn draw(ui: &mut Ui, f: &mut RuleAsk, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(460.0_f32.min(ui.ctx().content_rect().width() - 80.0));
    let (ok, cancel) = match &f.asked {
        Asked::Keep(rules) => {
            let sends = rules.iter().any(|r| !r.to.is_empty() || r.reply.is_some());
            title(ui, t, if sends { "Let mail leave by itself?" } else { "Let mail be deleted for good by itself?" });
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                for r in rules {
                    line(ui, RichText::new(tf!("The rule “{name}”:", name = r.rule)).color(t.text));
                    if !r.to.is_empty() {
                        line(ui, RichText::new(tl!("sends each message it matches to")).color(t.text));
                        addresses(ui, &r.to, t);
                    }
                    if let Some(x) = &r.reply {
                        line(ui, RichText::new(tf!("answers each sender with the template “{name}”", name = x)).color(t.text));
                    }
                    // One that sends too leaves it in Deleted Items here; the server may not.
                    if r.for_good {
                        line(ui, RichText::new(tl!("deletes each message it matches for good")).color(t.warn));
                    } else if r.deletes {
                        line(ui, RichText::new(tl!("then deletes the message here")).color(t.warn));
                    }
                    ui.add_space(6.0);
                }
            });
            let text = if sends {
                tl!("It will go without asking you again, for as long as the rule is on. If you didn't choose these addresses yourself, cancel.")
            } else {
                tl!("You won't be asked again, for as long as the rule is on. What it deletes can't be brought back.")
            };
            line(ui, RichText::new(text).color(t.dim).small());
            danger_buttons(ui, t, if sends { "Let it send" } else { "Let it delete" }, true)
        }
        Asked::Run(r) => {
            title(ui, t, "Run the rules on this mail?");
            if r.sends > 0 {
                line(ui, RichText::new(tf!("Messages that would leave, at most: {n}", n = r.sends)).color(t.text));
                if !r.to.is_empty() {
                    line(ui, RichText::new(tl!("They'd go to")).color(t.text));
                    egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| addresses(ui, &r.to, t));
                }
                if r.replies {
                    line(ui, RichText::new(tl!("Their senders would be answered.")).color(t.text));
                }
            }
            if r.deletes > 0 {
                line(ui, RichText::new(tf!("Messages that would be deleted for good, at most: {n}", n = r.deletes)).color(t.warn));
            }
            if r.unread > 0 {
                line(ui, RichText::new(tf!("Messages to read first, to know: {n}", n = r.unread)).color(t.dim).small());
            }
            danger_buttons(ui, t, "Run", true)
        }
    };
    if ok {
        acts.push(Action::AgreeRules(Box::new(RuleAsk { back: None, ..f.clone() })));
    } else if cancel {
        f.put_back(acts);
    }
    !(ok || cancel)
}

impl RuleAsk {
    /// A no: nothing done, the rule's form back as it was.
    pub(crate) fn put_back(&mut self, acts: &mut Vec<Action>) {
        if let Some(d) = self.back.take() {
            acts.push(Action::Dialog(*d));
        }
    }
}
