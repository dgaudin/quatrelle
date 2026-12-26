// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Inbox rules: the list kept on this computer, the ones a server runs too (Sieve, Exchange),
//! and a rules file brought in or taken out.

use quatrelle_model::organize::KeptRules;

use super::*;

mod agreed;
mod asked;
mod given;
mod reading;
mod running;
mod sending;
mod unsent;
pub use asked::{RuleSends, RunAsk};
pub use reading::{RuleRead, RuleWork};
pub use running::RuleAlert;
pub(crate) use running::RulesWork;
pub(crate) use unsent::{Unsent, refused_for_good, take_ids};

/// What a server would be told for these rules (Quatrelle's ids left out): comparing it says
/// whether a change is worth a round trip to the server.
fn server_shape(rules: &[Rule], kind: &impl Fn(&str) -> Option<ServerKind>) -> Vec<String> {
    rules
        .iter()
        .filter(|r| r.server && r.account.as_deref().and_then(kind).is_some_and(|k| r.server_ready_for(k)))
        .map(|r| format!("{:?}|{}|{}|{:?}|{}|{:?}|{:?}|{}", r.account, r.name, r.enabled, r.conditions, r.match_all, r.exceptions, r.actions, r.stop))
        .collect()
}

impl Session {
    /// The folders `rule` moves mail into, named as they read by an agent or a script
    /// (`Réunions`), named as they're kept (`R&AOk-unions`: [`Session::kept_path`]).
    fn rule_folders_as_kept(&self, rule: &mut Rule) {
        for a in &mut rule.actions {
            let (account, folder) = match a {
                RuleAction::MoveTo(folder) | RuleAction::CopyTo(folder) => (rule.account.as_deref(), folder),
                RuleAction::MoveToAccount { account, folder } => (Some(account.as_str()), folder),
                _ => continue,
            };
            if let Some(kept) = self.kept_path(account, folder) {
                *folder = kept;
            }
        }
    }

    /// Keep these rules. One that would send, or delete for good, in a way the person never agreed
    /// to is kept turned off ([`Session::set_rules_asking`] asks).
    pub fn set_rules(&mut self, rules: Vec<Rule>) -> CmdResult {
        self.set_rules_agreed(rules, false)
    }

    /// Why rule `r` would reach more mail than it reads, or none, if it would: a test that says
    /// nothing is left out by a server, which then runs the rule on the mail it was to leave. One
    /// kept here already is let be: it does nothing, and stops no other from being changed.
    /// (`kept`: the places of those given back already, each once.)
    fn empty_refusal(&self, r: &Rule, kept: &mut BTreeSet<usize>) -> Result<(), CmdError> {
        let same = |k: &Rule| k.conditions == r.conditions && k.exceptions == r.exceptions && k.actions == r.actions;
        if r.is_whole() || self.rules.iter().enumerate().any(|(i, k)| same(k) && kept.insert(i)) {
            return Ok(());
        }
        Err(CmdError::Params(format!("rule {}: one of its tests says nothing, or it looks at nothing", r.name)))
    }

    pub(super) fn set_rules_agreed(&mut self, rules: Vec<Rule>, agreed: bool) -> CmdResult {
        if rules.len() > 500 {
            return Err(CmdError::Params("at most 500 rules".into()));
        }
        let mut rules = rules;
        for r in &mut rules {
            self.rule_folders_as_kept(r);
        }
        let mut kept = BTreeSet::new();
        for r in &rules {
            // One of another version's is kept as it came.
            if r.aside.is_some() {
                continue;
            }
            if r.name.trim().is_empty() {
                return Err(CmdError::Params("every rule needs a name".into()));
            }
            if !r.within_bounds() {
                return Err(CmdError::Params(format!("rule {}: it says too much, or names an account or a folder too long", r.name)));
            }
            self.empty_refusal(r, &mut kept)?;
            self.sending_refusal(r)?;
            self.sent_rule_refusal(r)?;
            if r.enabled {
                self.absence_refusal(r)?;
            }
            for a in &r.actions {
                if let RuleAction::Categorize(c) = a
                    && self.category(c).is_none()
                {
                    return Err(CmdError::Params(format!("rule {}: no category called {c}", r.name)));
                }
            }
        }
        // What goes to the server has to be something it can run (Exchange's rules, or an IMAP
        // account's Sieve): what it can't stays here (as Outlook's client-only rules do), and
        // the user is told.
        let mut kept_home: Vec<String> = Vec::new();
        for r in &mut rules {
            let ready = r.account.as_deref().and_then(|a| self.server_kind(a)).is_some_and(|kind| r.server_ready_for(kind));
            if r.server && !ready {
                r.server = false;
                kept_home.push(r.name.clone());
            }
        }
        // What the person agreed to is kept with the rule, as it says now.
        for r in rules.iter_mut().filter(|r| r.aside.is_none()) {
            r.agreed = if r.enabled && (agreed || self.agreed_before(r, &self.rules)) { self.acts_alone(r) } else { BTreeSet::new() };
            // One its server has goes on as the server has it, not with more.
            let as_there = |k: &Rule| k.enabled && k.remote_id == r.remote_id && self.acts_alone(k) == self.acts_alone(r);
            if r.enabled && r.remote_id.is_some() && !self.agreed_to(r) && !self.rules.iter().any(as_there) {
                r.enabled = false;
            }
        }
        for r in rules.iter().filter(|r| r.enabled && !r.server && r.aside.is_none()) {
            self.runs_here_refusal(r)?;
        }
        match kept_home.as_slice() {
            [] => {}
            [one] => self.notice_with("{rule} stays on this computer: the server can't run it", &[("rule", one)], false),
            more => self.notice_with("{rules} stay on this computer: the server can't run them", &[("rules", &more.join(", "))], false),
        }
        // The server copies that must go: rules removed here, turned off, or no longer sent.
        let mut delete: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for old in &self.rules {
            let Some(id) = old.remote_id.as_deref().filter(|id| !id.is_empty()) else { continue };
            if rules.iter().any(|r| r.server && r.remote_id.as_deref() == Some(id)) {
                continue;
            }
            if let Some(account) = old.account.as_deref() {
                delete.entry(account.to_string()).or_default().push(id.to_string());
            }
        }
        for r in &mut rules {
            if !r.server {
                r.remote_id = None;
                // Kept here only: nothing to be refused (turned on again, it's tried afresh).
                r.refused = None;
            }
        }
        if self.docs_unread.contains(RULES_DOC) {
            return Err(CmdError::Failed("Your rules couldn't be read, so they aren't saved over".into()));
        }
        let before = server_shape(&self.rules, &|a| self.server_kind(a));
        let was = std::mem::replace(&mut self.rules, rules);
        self.let_go(&was);
        self.turn_off_unagreed();
        if let Err(e) = self.store_rules() {
            return Err(CmdError::Failed(format!("the rules couldn't be saved: {e}")));
        }
        self.mark_sent();
        // Tell each server, when there is something to say: a change to what runs there, or a
        // rule to remove there.
        if before != server_shape(&self.rules, &|a| self.server_kind(a)) || !delete.is_empty() {
            let mut accounts: BTreeSet<String> = delete.keys().cloned().collect();
            for r in &self.rules {
                if r.server
                    && let Some(a) = &r.account
                {
                    accounts.insert(a.clone());
                }
            }
            for account in accounts {
                let remove = delete.remove(&account).unwrap_or_default();
                self.send_changed_rules(&account, remove, &was);
            }
        }
        Ok(serde_json::json!({ "rules": self.rules.len() }))
    }

    /// Why a rule for sent mail can't be kept, if it can't: it files, marks or copies the copy in
    /// Sent, and does nothing else.
    fn sent_rule_refusal(&self, r: &Rule) -> Result<(), CmdError> {
        if r.sent && (r.sends() || r.actions.iter().any(|a| matches!(a, RuleAction::DeleteForGood | RuleAction::SetImportance(_)))) {
            return Err(CmdError::Params(format!("rule {}: a rule for the mail you send can't send mail, nor delete it for good", r.name)));
        }
        Ok(())
    }

    /// The categories by name, with the keyword each is kept as (a rule run by a server adds
    /// the keyword of the category it files mail in).
    pub(crate) fn rule_keywords(&self) -> Vec<(String, String)> {
        self.prefs.categories.iter().map(|c| (c.name.clone(), c.keyword.clone())).collect()
    }

    /// Where an account's rules can also run beside this computer (`None`: its server keeps no
    /// rules at all — JMAP, POP). An IMAP account's are its Sieve script, through ManageSieve.
    pub fn server_kind(&self, account: &str) -> Option<ServerKind> {
        let a = self.account(account)?;
        if a.config.graph.is_some() {
            Some(ServerKind::Graph)
        } else if a.config.ews.is_some() {
            Some(ServerKind::Exchange)
        } else if a.config.jmap.is_some() || a.config.pop.is_some() {
            None
        } else {
            Some(ServerKind::Sieve)
        }
    }

    /// Keep the rules on disk, without telling any server (the server's answer brings the ids
    /// back through `Event::ServerRules`, which lands here).
    pub(crate) fn save_rules(&mut self) {
        // What couldn't be read isn't written over with what's shown in its place.
        if self.docs_unread.contains(RULES_DOC) {
            return;
        }
        if let Err(e) = self.store_rules() {
            self.notice_with("the rules couldn't be saved: {error}", &[("error", &e)], true);
        }
    }

    /// Read the rules the account's server keeps (`GetServerRules`): the ids Quatrelle's own have
    /// there, and the ones made elsewhere. Accounts whose server keeps none are left alone.
    pub(crate) fn refresh_server_rules(&mut self, account: &str) {
        if self.server_kind(account).is_none() {
            return;
        }
        let ours: Vec<String> = self.rules.iter().filter(|r| r.account.as_deref() == Some(account)).filter_map(|r| r.remote_id.clone()).collect();
        self.jobs.push(Job::GetServerRules { account: account.to_string(), ours, categories: self.rule_keywords() });
    }

    /// The server wouldn't change its rules: said once per account and reason a session (not
    /// on every try: the rules are sent again at each connection), and the rules sent there
    /// that it refused outright are marked with why — Exchange refuses every change while
    /// Outlook keeps its own copy of the rules, and a rule sent again on every connection
    /// forever was refused forever. A refusal that may pass (the network, a busy server) marks
    /// nothing: the rule goes again next time. Nor does one with another change after it on its
    /// way (`later`): that one's answer says. A refusal that names the rules it's about, among
    /// those there are or `asked` for, says nothing of the others: they go again.
    pub(crate) fn server_rules_refused(&mut self, account: &str, why: String, later: bool, asked: &[String]) {
        if refused_for_good(&why) && !later {
            let mut changed = false;
            let named = |name: &str| why.contains(&format!("the rule “{name}”")) || why.contains(&format!("\"{name}\""));
            let ours = |r: &Rule| r.server && r.account.as_deref() == Some(account);
            let some = asked.iter().any(|n| named(n)) || self.rules.iter().any(|r| ours(r) && named(&r.name));
            for r in self.rules.iter_mut().filter(|r| ours(r) && r.remote_id.is_none() && (!some || named(&r.name))) {
                if r.refused.as_deref() != Some(why.as_str()) {
                    r.refused = Some(why.clone());
                    // What the server won't send on isn't sent from here in its place: running it
                    // here is the person's to ask for. Nor is what only it can tell deleted.
                    if r.sends() || r.loses_by_absence() {
                        r.enabled = false;
                        r.agreed.clear();
                    }
                    changed = true;
                }
            }
            if changed {
                self.save_rules();
            }
        }
        if self.rules_refused_told.get(account) != Some(&why) {
            self.rules_refused_told.insert(account.to_string(), why.clone());
            self.notice_with("the server's rules weren't changed: {error}", &[("error", &why)], true);
        }
    }

    /// The rules of Quatrelle's the account's server no longer has (`cleared`, by a read of it).
    /// On Exchange, with no change of them on its way there, they were deleted elsewhere (in
    /// Outlook, on the web), and they go here too, as in Outlook: sent again, they came back
    /// with their old content. Otherwise they're made there again: an IMAP account's Sieve
    /// script removed takes them all, and a change on its way writes them anew. Whether any
    /// changed.
    pub(crate) fn rules_cleared(&mut self, account: &str, cleared: &[String], ids: &[(String, String)], read: bool) -> bool {
        let gone = |r: &Rule| r.remote_id.as_deref().is_some_and(|id| cleared.iter().any(|c| c == id) && !ids.iter().any(|(_, i)| i == id));
        let elsewhere = read && self.server_kind(account).is_some_and(ServerKind::is_exchange) && !self.own_rules_out(account);
        self.unsent_rules_gone(account, cleared);
        let before = self.rules.len();
        if elsewhere {
            self.rules.retain(|r| {
                let keep = !(r.account.as_deref() == Some(account) && gone(r));
                if !keep {
                    log::info!("rules: {account}'s server no longer has \"{}\": deleted elsewhere, so here too", r.name);
                }
                keep
            });
        }
        let mut changed = self.rules.len() != before;
        for r in &mut self.rules {
            if gone(r) {
                r.remote_id = None;
                changed = true;
            }
        }
        changed
    }

    /// Make Quatrelle's rules on an IMAP account's server run again (issue #243), after another
    /// program made its own Sieve script the one that runs: Quatrelle's script is written again
    /// and made the one that runs, the other program's included in it, so its filters (and its
    /// automatic reply) still run, first. Nothing of the other program's is changed. Asked for
    /// only: the other program may take over again, and that's for the user to settle.
    pub fn resume_server_rules(&mut self, account: &str) -> CmdResult {
        if !self.rules_not_running.contains(account) {
            return Err(CmdError::Disabled("Quatrelle's rules on that server are running already".into()));
        }
        let wanted: Vec<Rule> = self.rules.iter().filter(|r| r.server && r.account.as_deref() == Some(account)).cloned().collect();
        if wanted.is_empty() {
            return Err(CmdError::Disabled("Quatrelle keeps no rules on that server".into()));
        }
        let now = self.rules.clone();
        self.send_own_rules(account, wanted, Vec::new(), &now);
        Ok(serde_json::json!({ "resumed": account }))
    }

    /// The ids Quatrelle's own rules have on that account's server (what tells the server's
    /// rules apart from the ones it didn't make).
    pub(crate) fn our_server_ids(&self, account: &str) -> Vec<String> {
        self.rules.iter().filter(|r| r.account.as_deref() == Some(account)).filter_map(|r| r.remote_id.clone()).collect()
    }

    /// Turn one of the server's own rules (made in Outlook, on a web page) on or off, there.
    pub fn set_server_rule_enabled(&mut self, account: &str, id: &str, enabled: bool, confirmed: bool) -> CmdResult {
        let Some(f) = self.foreign_rules.iter().find(|r| r.account == account && r.id == id) else {
            return Err(CmdError::Params(format!("no rule `{id}` on that server")));
        };
        let (rule, was_on) = (f.name.clone(), f.enabled);
        if let Some(e) = sieve_guard(id) {
            return Err(e);
        }
        let to = self.server_rule_writes_to(account, id);
        let gone = self.server_rule_deletes_for_good(account, id);
        if enabled && !was_on && !confirmed && (gone || !to.is_empty()) {
            return Ok(serde_json::json!({ "ask": [RuleSends { rule, to, reply: None, deletes: gone, for_good: gone }] }));
        }
        let ours = self.our_server_ids(account);
        let (change, categories) = (self.next_rule_change(), self.rule_keywords());
        self.jobs.push(Job::SetServerRuleEnabled { account: account.to_string(), id: id.to_string(), enabled, ours, categories, change });
        Ok(serde_json::json!({ "enabled": enabled }))
    }

    /// Remove one of the server's own rules.
    pub fn delete_server_rule(&mut self, account: &str, id: &str) -> CmdResult {
        let found = self.foreign_rules.iter().any(|r| r.account == account && r.id == id);
        if !found {
            return Err(CmdError::Params(format!("no rule `{id}` on that server")));
        }
        if let Some(e) = sieve_guard(id) {
            return Err(e);
        }
        let ours = self.our_server_ids(account);
        let (change, categories) = (self.next_rule_change(), self.rule_keywords());
        self.jobs.push(Job::DeleteServerRule { account: account.to_string(), id: id.to_string(), ours, categories, change });
        Ok(serde_json::json!({ "deleted": id }))
    }

    /// Change one of the server's own rules: its name, whether it runs, what it looks at and
    /// what it does — nothing else (its place among the server's rules stays).
    pub fn save_server_rule(&mut self, account: &str, id: &str, mut rule: Rule, confirmed: bool) -> CmdResult {
        let Some(f) = self.foreign_rules.iter().find(|r| r.account == account && r.id == id) else {
            return Err(CmdError::Params(format!("no rule `{id}` on that server")));
        };
        if let Some(e) = sieve_guard(id) {
            return Err(e);
        }
        if !f.runnable {
            return Err(CmdError::Failed(format!("Quatrelle doesn't know every part of \"{}\" yet", f.name)));
        }
        let (known, was) = (f.name.clone(), f.rule.clone());
        // The server files mail in its own mailbox alone: said, and nothing sent there.
        if rule.actions.iter().any(|a| matches!(a, RuleAction::MoveToAccount { .. })) {
            return Err(CmdError::Disabled(quatrelle_model::organize::ACROSS_ON_SERVER.into()));
        }
        if rule.name.trim().is_empty() {
            return Err(CmdError::Params("a rule needs a name".into()));
        }
        if !rule.is_whole() || !rule.within_bounds() {
            return Err(CmdError::Params("one of its tests says nothing, or it looks at nothing".into()));
        }
        if let Some(why) = self.server_kind(account).and_then(|k| rule.server_blockers_for(k).first().copied()) {
            return Err(CmdError::Disabled(format!("the server can't run \"{known}\" so changed: {why}")));
        }
        // What the server keeps: its id, its place, and that it runs there.
        rule.remote_id = Some(id.to_string());
        rule.priority = self.foreign_rules.iter().find(|r| r.account == account && r.id == id).and_then(|r| r.rule.as_ref()).and_then(|r| r.priority);
        rule.server = true;
        rule.account = Some(account.to_string());
        self.rule_folders_as_kept(&mut rule);
        // Whom it sends to, unless it did already: those a server knows by a name alone stay as
        // they are (the network layer sends them back untouched).
        let does = was.as_ref().map(|w| self.acts_alone(w)).unwrap_or_default();
        let was: Vec<Rule> = was.into_iter().map(|w| Rule { account: Some(account.to_string()), agreed: does.clone(), ..w }).collect();
        for to in rule.recipients().iter().filter(|a| asked::address(a).is_none()) {
            if !was.iter().any(|w| w.recipients().contains(to)) {
                return Err(CmdError::Params(format!("not an email address: {to}")));
            }
        }
        let asks = self.new_acts(&was, std::slice::from_ref(&rule));
        if !confirmed && !asks.is_empty() {
            return Ok(serde_json::json!({ "ask": asks }));
        }
        let ours = self.our_server_ids(account);
        let (change, categories) = (self.next_rule_change(), self.rule_keywords());
        self.jobs.push(Job::SetServerRule { account: account.to_string(), id: id.to_string(), rule, ours, categories, change });
        Ok(serde_json::json!({ "saved": id }))
    }

    /// The rules' moves into other accounts' folders, once the rest of what they do is done:
    /// each folder's mail sent there as *Move to* sends mail between accounts
    /// ([`Session::rule_sends`]), copied and checked before it's taken from where it was. Mail
    /// sent to Deleted Items or Junk isn't announced (`quiet`).
    pub(crate) fn rules_move_across(&mut self, across: Vec<(String, String, Arc<Summary>)>, quiet: &mut Vec<MessageKey>) {
        let mut by_folder: BTreeMap<(String, String), Vec<Arc<Summary>>> = BTreeMap::new();
        for (account, folder, m) in across {
            by_folder.entry((account, folder)).or_default().push(m);
        }
        for ((account, folder), mail) in by_folder {
            let stays = self.rule_sends(&mail, &account, &folder);
            if matches!(self.folder(&account, &folder).map(|f| f.role), Some(FolderRole::Trash | FolderRole::Junk)) {
                quiet.extend(mail.iter().filter(|m| !stays.iter().any(|s| s.key == m.key)).map(|m| m.key.clone()));
            }
        }
    }

    /// The rules as a file to keep or take to another computer (Outlook's Export Rules): each
    /// rule's account named by its address, which another computer knows it by.
    pub fn rules_file(&self) -> Result<Vec<u8>, CmdError> {
        let stored = match quatrelle_model::organize::stored_rules(&self.rules) {
            serde_json::Value::Array(list) => list,
            _ => Vec::new(),
        };
        let rules: Vec<serde_json::Value> = self
            .rules
            .iter()
            .zip(stored)
            .map(|(r, mut v)| {
                // In the rule as an earlier version reads it, and in the whole of it.
                if let Some(id) = &r.account {
                    let email = self.account(id).map(|a| a.config.email.clone()).unwrap_or_default();
                    for part in [true, false] {
                        if let Some(o) = if part { Some(&mut v) } else { v.get_mut("whole") }.and_then(serde_json::Value::as_object_mut) {
                            o.insert("account".into(), serde_json::Value::Null);
                            o.insert("accountEmail".into(), serde_json::Value::String(email.clone()));
                        }
                    }
                }
                // A move into another account's folder names that account by its address too.
                for to in moves_across(&mut v) {
                    let id = to.get("account").and_then(serde_json::Value::as_str).unwrap_or_default();
                    let email = self.account(id).map(|a| a.config.email.clone()).unwrap_or_default();
                    to.insert("account".into(), serde_json::Value::String(String::new()));
                    to.insert("accountEmail".into(), serde_json::Value::String(email));
                }
                v
            })
            .collect();
        let doc = serde_json::json!({ "quatrelleRules": 1, "rules": rules });
        serde_json::to_vec_pretty(&doc).map_err(|e| CmdError::Failed(e.to_string()))
    }

    /// Add the rules in a file made by [`Session::rules_file`] (Outlook's Import Rules) after
    /// those here, or in place of them (`replace`). A rule for an account this computer doesn't
    /// have comes in turned off; a category one files mail under is made when it's missing; a
    /// rule already here (the same in every part) isn't added twice. What came in, and how many
    /// were turned off. None goes to a server by itself: that is asked for in the rule's window.
    pub fn import_rules(&mut self, bytes: &[u8], replace: bool) -> CmdResult {
        if bytes.len() > 4 << 20 {
            return Err(CmdError::Failed("that file is too big for a rules file".into()));
        }
        // A file saved again by an editor may start with a byte order mark.
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let doc: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| CmdError::Failed("not a Quatrelle rules file".into()))?;
        let list = match (doc.get("quatrelleRules"), doc.get("rules").and_then(serde_json::Value::as_array)) {
            (Some(_), Some(list)) => list.clone(),
            _ => return Err(CmdError::Failed("not a Quatrelle rules file".into())),
        };
        let mut rules = if replace { Vec::new() } else { self.rules.clone() };
        let (mut added, mut off) = (0usize, 0usize);
        let mut sending: Vec<String> = Vec::new();
        for (i, mut v) in list.into_iter().take(500).enumerate() {
            let email = v.get("accountEmail").and_then(serde_json::Value::as_str).map(str::to_string);
            // A move into another account's folder: the account here with that address, never
            // the id another computer gave its own (it may be another account here); none here,
            // the rule comes in turned off, and its move names no account (it moves nothing).
            let mut unknown = false;
            for to in moves_across(&mut v) {
                let email = to.get("accountEmail").and_then(serde_json::Value::as_str).unwrap_or_default();
                let found = self.accounts.iter().find(|a| !email.is_empty() && a.config.email.eq_ignore_ascii_case(email));
                unknown |= found.is_none();
                let id = found.map(|a| a.config.id.clone()).unwrap_or_default();
                to.insert("account".into(), serde_json::Value::String(id));
            }
            let whole = v.as_object_mut().and_then(|o| o.remove("whole")).unwrap_or(v);
            let mut rule: Rule =
                serde_json::from_value(whole).map_err(|e| CmdError::Failed(format!("not a Quatrelle rules file: rule {}: {e}", i + 1)))?;
            // What another computer's server knew it by is nothing here, and what it would send, or
            // delete for good, waits until the person turned it on (which asks).
            (rule.aside, rule.remote_id, rule.priority, rule.refused, rule.server) = (None, None, None, None, false);
            if !self.acts_alone(&rule).is_empty() {
                sending.push(rule.name.clone());
                if std::mem::replace(&mut rule.enabled, false) {
                    off += 1;
                }
            }
            rule.account = None;
            if let Some(email) = email.filter(|e| !e.is_empty()) {
                match self.accounts.iter().find(|a| a.config.email.eq_ignore_ascii_case(&email)) {
                    Some(a) => rule.account = Some(a.config.id.clone()),
                    // Kept for that account only: off until it's chosen again.
                    None => {
                        if std::mem::replace(&mut rule.enabled, false) {
                            off += 1;
                        }
                    }
                }
            }
            if unknown && rule.enabled {
                rule.enabled = false;
                off += 1;
            }
            // What only a server does waits to be put there.
            if rule.enabled && self.runs_here_refusal(&rule).is_err() {
                rule.enabled = false;
                off += 1;
            }
            for a in &rule.actions {
                if let RuleAction::Categorize(c) = a
                    && self.category(c).is_none()
                {
                    self.add_category(c, None)?;
                }
            }
            // The same as one here, but for what that one's server gave it and whether it's on.
            let here = |k: &Rule| {
                let enabled = if self.acts_alone(k).is_empty() && self.runs_here_refusal(k).is_ok() { k.enabled } else { rule.enabled };
                let k = Rule { enabled, server: false, remote_id: None, priority: None, refused: None, agreed: BTreeSet::new(), ..k.clone() };
                k == rule
            };
            // In place of all there are, one its server runs already goes on as it is.
            let there = self.rules.iter().find(|k| replace && k.server && self.acts_alone(k).is_empty() && here(k)).cloned();
            if !rules.iter().any(here) {
                rules.push(there.unwrap_or(rule));
                added += 1;
            }
        }
        self.set_rules(rules)?;
        if !sending.is_empty() {
            self.notice_with(
                "These rules send mail by themselves, or delete it for good, so they came in turned off: {rules}",
                &[("rules", &sending.join(", "))],
                true,
            );
        }
        Ok(serde_json::json!({ "added": added, "turnedOff": off, "rules": self.rules.len(), "sending": sending }))
    }
}

/// The values of a rule's moves into another account's folder (`{"account", "folder"}`), in a
/// rule as a rules file has it.
fn moves_across(rule: &mut serde_json::Value) -> impl Iterator<Item = &mut serde_json::Map<String, serde_json::Value>> {
    let rule = if rule.get("whole").is_some() { rule.get_mut("whole") } else { Some(rule) };
    rule.and_then(|r| r.get_mut("actions"))
        .and_then(serde_json::Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter(|a| a.get("do").and_then(serde_json::Value::as_str) == Some("moveToAccount"))
        .filter_map(|a| a.get_mut("value").and_then(serde_json::Value::as_object_mut))
}

/// A rule in an IMAP account's Sieve script (`sieve:…`): listed and runnable here, but managed
/// on the server — Quatrelle never changes it there, so the commands that would are refused
/// before any job is sent.
fn sieve_guard(id: &str) -> Option<CmdError> {
    id.starts_with("sieve:").then(|| CmdError::Disabled("rules in an IMAP account's Sieve script are managed on the server".into()))
}
