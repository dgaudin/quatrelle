// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The rule editor: what a rule looks at and does, where it runs, and the form behind it.

use super::*;
use crate::dialogs::people_field::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field};
use quatrelle_engine::FieldId;
use quatrelle_engine::model::addr::matched;
use quatrelle_engine::model::organize::{ForeignRule, HeaderField, RulePart};

mod drawing;
mod parts;
mod said;

pub(super) use drawing::{Widths, edit_rule, named, tests_rows};
pub use parts::*;
pub(crate) use said::*;

/// Where the exceptions' contacts fields are numbered from, and the actions': the conditions'
/// start at 0, and a rule has far fewer of any.
pub(crate) const EXCEPTIONS: usize = 1000;
pub(crate) const ACTIONS: usize = 2000;

/// How wide a condition's contacts field is; the row's × follows it.
const RULE_FIELD_W: f32 = 260.0;

/// The contacts field condition `i` of a rule shows for its `test`: one address for From and To,
/// several for the lists. Any other test keeps its plain box (`None`).
pub(crate) fn rule_field(i: usize, test: RuleTest) -> Option<FieldId> {
    match test {
        RuleTest::From | RuleTest::To => Some(dialog_field(i as u64, "rule-one")),
        RuleTest::FromAny | RuleTest::ToAny => Some(dialog_field(i as u64, "rule-any")),
        _ => None,
    }
}

/// The contacts field action `i` of a rule shows, when it sends the message on.
pub(crate) fn action_field(i: usize, action: RuleDo) -> Option<FieldId> {
    action.sends_on().then(|| dialog_field((ACTIONS + i) as u64, "rule-to"))
}

#[derive(Clone, Debug)]
pub struct RuleForm {
    /// The rule being changed (`None`: a new one).
    pub index: Option<usize>,
    /// A rule of the server's own being changed: its account, and the id it has there.
    pub remote: Option<(String, String)>,
    pub name: String,
    pub enabled: bool,
    /// Every condition must match (`false`: any one).
    pub match_all: bool,
    pub conditions: Vec<RuleCond>,
    /// It does nothing for mail any of these holds for.
    pub exceptions: Vec<RuleCond>,
    /// For the mail the account sends, once it's in Sent, not the mail that comes in.
    pub sent: bool,
    pub actions: Vec<RuleAct>,
    /// The account whose mail the rule is for (`None`: every account's). Apart from the
    /// account of the folder a move goes to ([`RuleAct::account`]): a rule moves mail into
    /// another account's folder too, as Outlook's can.
    pub account: Option<String>,
    pub stop: bool,
    /// Run it on the server too (Exchange's inbox rules, an IMAP account's Sieve script), when
    /// the server can express it.
    pub server: bool,
    /// Run it once saved on the mail already there (Outlook's "run this rule now"): in
    /// `run_in`, or the Inbox.
    pub run_now: bool,
    /// The folder the rule was made from (a message's, by its path in `account`), to run it on
    /// now. `None`: the Inbox.
    pub run_in: Option<String>,
    /// Why the server refused the rule being changed, when it did (shown; saving sends it again).
    pub refused: Option<String>,
    pub error: Option<String>,
}

impl RuleForm {
    pub(crate) fn to_rule(&self) -> Result<Rule, String> {
        if self.name.trim().is_empty() {
            return Err(tl!("Give the rule a name").into());
        }
        let conditions = self.conditions.iter().map(RuleCond::condition).collect::<Result<Vec<_>, _>>()?;
        let exceptions = self.exceptions.iter().map(RuleCond::condition).collect::<Result<Vec<_>, _>>()?;
        // Every message but some is a rule; every message without a word of it is a slip.
        if conditions.is_empty() && exceptions.is_empty() {
            return Err(tl!("Add what the rule looks at").into());
        }
        let actions = self.actions.iter().map(|a| a.done(self.account.as_deref())).collect::<Result<Vec<_>, _>>()?;
        if actions.is_empty() {
            return Err(tl!("Add what the rule does").into());
        }
        Ok(Rule {
            name: self.name.trim().to_string(),
            enabled: self.enabled,
            // Whose mail it's for, as the form says.
            account: self.account.clone(),
            conditions,
            match_all: self.match_all,
            actions,
            stop: self.stop,
            server: (self.server && !self.sent) || self.remote.is_some(),
            remote_id: self.remote.as_ref().map(|(_, id)| id.clone()),
            priority: None,
            // Changed here, it goes to the server again.
            refused: None,
            exceptions,
            sent: self.sent && self.remote.is_none(),
            ..Default::default()
        })
    }

    /// Its contacts fields, each with its text: the conditions', the exceptions', and those of the
    /// actions that send the message on.
    pub(crate) fn people_fields(&self) -> Vec<(FieldId, &str)> {
        let tests =
            |from: usize, v: &'_ [RuleCond]| -> Vec<Option<FieldId>> { v.iter().enumerate().map(|(i, c)| rule_field(from + i, c.test)).collect() };
        let fields =
            tests(0, &self.conditions).into_iter().zip(&self.conditions).chain(tests(EXCEPTIONS, &self.exceptions).into_iter().zip(&self.exceptions));
        let mut out: Vec<(FieldId, &str)> = fields.filter_map(|(f, c)| f.map(|f| (f, c.text.as_str()))).collect();
        out.extend(self.actions.iter().enumerate().filter_map(|(i, a)| action_field(i, a.action).map(|f| (f, a.target.as_str()))));
        out
    }

    /// The folder the rule runs on now, named as the folder pane names it — when it's one other
    /// than the Inbox (`None`: the Inbox, or no folder given).
    pub(crate) fn run_now_folder(&self, s: &Session) -> Option<String> {
        let (account, path) = (self.account.as_deref()?, self.run_in.as_deref()?);
        let folder = s.folder(account, path)?;
        (folder.role != FolderRole::Inbox).then(|| folder_path_label(s, path))
    }

    /// Saving: the rules as they'll be (`rules.set`, or `rules.server.save` for a rule the
    /// server keeps), then the new one run on the mail already there when asked — in the folder
    /// it was made from, or the Inbox. That run goes with the command (`thenRun`), so that it
    /// waits for the rule to be kept: a rule refused, or one asked about first, isn't run.
    pub(crate) fn save_actions(&self, s: &Session) -> Result<Vec<Action>, String> {
        let rule = self.to_rule()?;
        if s.rule_loses_by_absence(&rule) {
            return Err(tl!("it can't delete for good what isn't sent to you, or only to you, as Quatrelle may not know all your addresses; have it Delete instead (Deleted Items)").into());
        }
        // The server's own rule: only its parts go back, at the place it keeps.
        if let Some((account, id)) = &self.remote {
            return Ok(vec![Action::Submit("rules.server.save", json!({"account": account, "id": id, "rule": rule}))]);
        }
        let mut rules = s.rules.clone();
        let at = match self.index.filter(|i| *i < rules.len()) {
            Some(i) => {
                // Keep what the server knows of it: its id, and whether it runs.
                let (enabled, remote_id, priority) = match rules.get(i) {
                    Some(r) => (r.enabled, r.remote_id.clone(), r.priority),
                    None => (true, None, None),
                };
                if let Some(slot) = rules.get_mut(i) {
                    *slot = Rule { enabled, remote_id, priority, ..rule };
                }
                i
            }
            None => {
                rules.push(rule);
                rules.len() - 1
            }
        };
        let mut params = json!({"rules": rules});
        // A rule for sent mail runs as it's sent.
        if self.run_now && !self.sent {
            params["thenRun"] = match self.account.as_deref().zip(self.run_in.as_deref()).filter(|(a, f)| s.folder(a, f).is_some()) {
                Some((account, folder)) => json!({"index": at, "account": account, "folder": folder}),
                None => json!({"index": at, "inbox": true}),
            };
        }
        Ok(vec![Action::Submit("rules.set", params)])
    }

    pub(crate) fn from_rule(index: usize, r: &Rule) -> RuleForm {
        RuleForm {
            index: Some(index),
            remote: None,
            name: r.name.clone(),
            enabled: r.enabled,
            match_all: r.match_all,
            conditions: r.conditions.iter().map(RuleCond::of).collect(),
            exceptions: r.exceptions.iter().map(RuleCond::of).collect(),
            sent: r.sent,
            actions: r.actions.iter().map(|a| RuleAct::of(a, r.account.as_deref())).collect(),
            account: r.account.clone(),
            stop: r.stop,
            server: r.server,
            run_now: false,
            run_in: None,
            refused: r.refused.clone(),
            error: None,
        }
    }

    /// A rule the server keeps (made in Outlook, on a web page, in a Sieve script Quatrelle
    /// doesn't own): shown and changed from its parts, never re-ordered.
    pub(crate) fn from_server(account: &str, f: &ForeignRule) -> Option<RuleForm> {
        let r = f.rule.as_ref()?;
        Some(RuleForm {
            remote: Some((account.to_string(), f.id.clone())),
            account: Some(account.to_string()),
            ..RuleForm::from_rule(0, r).without_index()
        })
    }

    pub(crate) fn without_index(mut self) -> RuleForm {
        self.index = None;
        self
    }
}

/// A folder as the folder pane names it, with the folders it's in: `Inbox › gzamer`.
pub(crate) fn folder_path_label(s: &Session, path: &str) -> String {
    // The folder's own delimiter; "/" (the commonest) for one not synced yet.
    let delimiter = s.accounts.iter().flat_map(|a| &a.folders).find(|f| f.path == path).map_or(Some('/'), |f| f.delimiter);
    let decoded = quatrelle_engine::model::utf7::decode(path);
    let parts: Vec<&str> = match delimiter {
        Some(d) => decoded.split(d).collect(),
        None => vec![decoded.as_str()],
    };
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| if i == 0 && p.eq_ignore_ascii_case("INBOX") { tl!("Inbox").to_string() } else { crate::i18n::tc("folder", p).to_string() })
        .collect::<Vec<_>>()
        .join(" › ")
}

/// A move into `path` of `folder_account`, for a rule for `rule_account`'s mail: named by its
/// account when that isn't the rule's own (a move within it is written as ever).
fn move_action(rule_account: Option<&str>, folder_account: Option<&str>, path: &str) -> RuleAction {
    match folder_account {
        Some(a) if rule_account != Some(a) => RuleAction::MoveToAccount { account: a.to_string(), folder: path.to_string() },
        _ => RuleAction::MoveTo(path.to_string()),
    }
}

impl Dialog {
    /// A new rule for mail like this: from its sender, moved to a folder to choose, as Outlook's
    /// Create Rule. Made from a message, it's for that message's account's mail (into a folder
    /// of that account or another's),
    /// and it runs on the server too when the server keeps rules (`server`): Exchange's rules work
    /// while Quatrelle is closed. (It used to belong to no account, filed into an Archive folder
    /// an Exchange mailbox may not have — the rule then did nothing.) Once saved it runs on the
    /// mail already in `folder` (the message's: made from one in another folder, it ran on the
    /// Inbox alone, and seemed to do nothing), or the Inbox.
    pub fn rule_from(sender: &str, account: Option<&str>, server: bool, folder: Option<&str>) -> Dialog {
        Dialog::EditRule(Box::new(RuleForm {
            index: None,
            remote: None,
            name: if sender.is_empty() { String::new() } else { tf!("Mail from {sender}", sender = sender) },
            enabled: true,
            match_all: true,
            conditions: vec![RuleCond { test: RuleTest::From, text: sender.to_string(), ..Default::default() }],
            exceptions: Vec::new(),
            sent: false,
            actions: vec![RuleAct { action: if account.is_some() { RuleDo::MoveTo } else { RuleDo::Archive }, ..Default::default() }],
            account: account.map(str::to_string),
            stop: false,
            server: server && account.is_some(),
            run_now: true,
            run_in: folder.filter(|_| account.is_some()).map(str::to_string),
            refused: None,
            error: None,
        }))
    }
}
