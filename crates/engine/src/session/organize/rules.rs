// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Inbox rules: the list kept on this computer, the ones a server runs too (Sieve, Exchange),
//! and a rules file brought in or taken out.

use super::*;

/// The most changes to an account's rules followed to their answers at once.
const RULES_OUT_MAX: usize = 64;

/// A change to Quatrelle's own rules on its way to the account's server
/// ([`Session::send_rule_change`]).
pub(crate) struct RuleChangeOut {
    /// The account's rules before it: put back if the server refuses it.
    before: Vec<Rule>,
    /// The account's rules as it asked for them, ids left out ([`asked`]): put back only while
    /// they still are (an answer taken for another change's puts nothing back).
    asked: Vec<Rule>,
}

/// An account's rules as asked of its server: what the server answers (its ids, a refusal) left
/// out.
fn asked<'a>(rules: impl Iterator<Item = &'a Rule>) -> Vec<Rule> {
    rules
        .map(|r| {
            let mut r = r.clone();
            r.remote_id = None;
            r.refused = None;
            r
        })
        .collect()
}

/// What a server would be told for these rules (Quatrelle's ids left out): comparing it says
/// whether a change is worth a round trip to the server.
fn server_shape(rules: &[Rule], kind: &impl Fn(&str) -> Option<ServerKind>) -> Vec<String> {
    rules
        .iter()
        .filter(|r| r.server && r.account.as_deref().and_then(kind).is_some_and(|k| r.server_ready_for(k)))
        .map(|r| format!("{:?}|{}|{}|{:?}|{:?}|{}", r.account, r.name, r.enabled, r.conditions, r.actions, r.stop))
        .collect()
}

impl Session {
    /// Whether a rule for `from`'s mail can move it into a folder of account `to`: its own, or
    /// one the two accounts can send mail between ([`Session::across`]).
    pub fn rule_can_move(&self, from: &str, to: &str) -> bool {
        from == to || self.across(from, to).is_some()
    }

    /// The folders `rule` moves mail into, named as they read by an agent or a script
    /// (`Réunions`), named as they're kept (`R&AOk-unions`: [`Session::kept_path`]).
    fn rule_folders_as_kept(&self, rule: &mut Rule) {
        for a in &mut rule.actions {
            let (account, folder) = match a {
                RuleAction::MoveTo(folder) => (rule.account.as_deref(), folder),
                RuleAction::MoveToAccount { account, folder } => (Some(account.as_str()), folder),
                _ => continue,
            };
            if let Some(kept) = self.kept_path(account, folder) {
                *folder = kept;
            }
        }
    }

    pub fn set_rules(&mut self, rules: Vec<Rule>) -> CmdResult {
        if rules.len() > 500 {
            return Err(CmdError::Params("at most 500 rules".into()));
        }
        let mut rules = rules;
        for r in &mut rules {
            self.rule_folders_as_kept(r);
        }
        for r in &rules {
            if r.name.trim().is_empty() {
                return Err(CmdError::Params("every rule needs a name".into()));
            }
            for a in &r.actions {
                if let RuleAction::Categorize(c) = a
                    && self.category(c).is_none()
                {
                    return Err(CmdError::Params(format!("rule {}: no category called {c}", r.name)));
                }
                if !a.within_bounds() {
                    return Err(CmdError::Params(format!("rule {}: the account or the folder it moves mail into is too long", r.name)));
                }
            }
            // Into a folder of an account its mail can't go to: it would set its marks on the
            // mail (read keeps it out of the new mail announced) and leave it where it is. Made,
            // changed or turned on, it's refused; one kept as it was saved stays (the accounts
            // changed since), and is said when it runs.
            if let Some(from) = r.account.as_deref()
                && r.enabled
                && !self.rules.contains(r)
                && r.actions.iter().any(|a| matches!(a, RuleAction::MoveToAccount { account, .. } if !self.rule_can_move(from, account)))
            {
                return Err(CmdError::Disabled(quatrelle_model::organize::RULE_ACROSS_NOT_YET.into()));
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
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(RULES_DOC, &self.rules)
        {
            return Err(CmdError::Failed(format!("the rules couldn't be saved: {e}")));
        }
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
                let wanted: Vec<Rule> = self.rules.iter().filter(|r| r.server && r.account.as_deref() == Some(&account)).cloned().collect();
                let remove = delete.remove(&account).unwrap_or_default();
                if !wanted.is_empty() || !remove.is_empty() {
                    let before = was.iter().filter(|r| r.account.as_deref() == Some(&account)).cloned().collect();
                    let job = Job::SetServerRules { account, rules: wanted, delete: remove, categories: self.rule_keywords() };
                    self.send_rule_change(job, Some(before));
                }
            }
        }
        Ok(serde_json::json!({ "rules": self.rules.len() }))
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
        if a.config.graph.is_some() || a.config.ews.is_some() {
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
        if let Some(store) = &self.store
            && let Err(e) = store.save_doc(RULES_DOC, &self.rules)
        {
            self.notice_with("the rules couldn't be saved: {error}", &[("error", &e.to_string())], true);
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
    /// nothing: the rule goes again next time.
    pub(crate) fn server_rules_refused(&mut self, account: &str, why: String) {
        if why.starts_with("the server refused") {
            let mut changed = false;
            for r in self.rules.iter_mut().filter(|r| r.server && r.account.as_deref() == Some(account) && r.remote_id.is_none()) {
                if r.refused.as_deref() != Some(why.as_str()) {
                    r.refused = Some(why.clone());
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

    /// Rules marked for the server that never got there (the account was offline when they were
    /// made): send them now that it's connected. One the server refused outright waits to be
    /// changed here, or sent again by hand (`rules.set`): sent on every connection, it was
    /// refused on every connection, with the same notice each time.
    pub(crate) fn resend_server_rules(&mut self, account: &str) {
        let pending: Vec<Rule> = self
            .rules
            .iter()
            .filter(|r| r.server && r.account.as_deref() == Some(account) && r.remote_id.is_none() && r.refused.is_none())
            .cloned()
            .collect();
        if pending.is_empty() {
            return;
        }
        let job = Job::SetServerRules { account: account.to_string(), rules: pending, delete: Vec::new(), categories: self.rule_keywords() };
        self.send_rule_change(job, Some(self.account_rules(account)));
    }

    /// A change to an account's rules on its server, queued and followed to its answer (the
    /// server answers them in turn, [`Session::rules_out`]): `before`, for a change to
    /// Quatrelle's own rules (made here already), is the account's rules as they were, put back
    /// if it's refused.
    pub(crate) fn send_rule_change(&mut self, job: Job, before: Option<Vec<Rule>>) {
        let account = job.account().to_string();
        let change =
            before.map(|before| RuleChangeOut { before, asked: asked(self.rules.iter().filter(|r| r.account.as_deref() == Some(&account))) });
        let out = self.rules_out.entry(account).or_default();
        // Answers lost (a worker stopped): the oldest are let go.
        if out.len() >= RULES_OUT_MAX {
            out.pop_front();
        }
        out.push_back(change);
        self.jobs.push(job);
    }

    /// The account's rules as they are now.
    fn account_rules(&self, account: &str) -> Vec<Rule> {
        self.rules.iter().filter(|r| r.account.as_deref() == Some(account)).cloned().collect()
    }

    /// The server answered the oldest change to the account's rules still out: what the
    /// account's rules were before it, if it was a change to Quatrelle's own and they're still
    /// as it asked (changed since, or the answer another's, nothing is to be put back).
    pub(crate) fn rule_change_answered(&mut self, account: &str) -> Option<Vec<Rule>> {
        let change = self.rules_out.get_mut(account).and_then(std::collections::VecDeque::pop_front).flatten()?;
        let now = asked(self.rules.iter().filter(|r| r.account.as_deref() == Some(account)));
        (now == change.asked).then_some(change.before)
    }

    /// Whether a change to Quatrelle's own rules is still out to the account's server.
    fn own_rules_out(&self, account: &str) -> bool {
        self.rules_out.get(account).is_some_and(|out| out.iter().any(Option::is_some))
    }

    /// The server refused a change to Quatrelle's rules (it does nothing of a refused request):
    /// the account's rules go back to what they were before it, which is what the server has,
    /// not what was asked of it (shown, they said the server ran what it didn't). The rules the
    /// change made stay, waiting ([`Session::server_rules_refused`] marks them refused); other
    /// accounts' are left alone.
    pub(crate) fn put_back_rules(&mut self, account: &str, mut before: Vec<Rule>) {
        let mine = |r: &Rule| r.account.as_deref() == Some(account);
        let mut made: Vec<Rule> =
            self.rules.iter().filter(|r| mine(r) && r.server && r.remote_id.is_none() && !before.iter().any(|b| b.name == r.name)).cloned().collect();
        let mut rules = Vec::with_capacity(self.rules.len().saturating_add(before.len()));
        let mut placed = false;
        for r in std::mem::take(&mut self.rules) {
            if !mine(&r) {
                rules.push(r);
            } else if !placed {
                rules.append(&mut before);
                rules.append(&mut made);
                placed = true;
            }
        }
        rules.append(&mut before);
        rules.append(&mut made);
        log::info!("rules: {account}'s server refused the change, its rules are as it has them");
        self.rules = rules;
        self.save_rules();
    }

    /// The rules of Quatrelle's the account's server no longer has (`cleared`, by a read of it).
    /// On Exchange, with no change of them on its way there, they were deleted elsewhere (in
    /// Outlook, on the web), and they go here too, as in Outlook: sent again, they came back
    /// with their old content. Otherwise they're made there again: an IMAP account's Sieve
    /// script removed takes them all, and a change on its way writes them anew. Whether any
    /// changed.
    pub(crate) fn rules_cleared(&mut self, account: &str, cleared: &[String], ids: &[(String, String)], read: bool) -> bool {
        let gone = |r: &Rule| r.remote_id.as_deref().is_some_and(|id| cleared.iter().any(|c| c == id) && !ids.iter().any(|(_, i)| i == id));
        let elsewhere = read && matches!(self.server_kind(account), Some(ServerKind::Exchange)) && !self.own_rules_out(account);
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
        let job = Job::SetServerRules { account: account.to_string(), rules: wanted, delete: Vec::new(), categories: self.rule_keywords() };
        self.send_rule_change(job, Some(self.account_rules(account)));
        Ok(serde_json::json!({ "resumed": account }))
    }

    /// The ids Quatrelle's own rules have on that account's server (what tells the server's
    /// rules apart from the ones it didn't make).
    pub(super) fn our_server_ids(&self, account: &str) -> Vec<String> {
        self.rules.iter().filter(|r| r.account.as_deref() == Some(account)).filter_map(|r| r.remote_id.clone()).collect()
    }

    /// Turn one of the server's own rules (made in Outlook, on a web page) on or off, there.
    pub fn set_server_rule_enabled(&mut self, account: &str, id: &str, enabled: bool) -> CmdResult {
        let found = self.foreign_rules.iter().any(|r| r.account == account && r.id == id);
        if !found {
            return Err(CmdError::Params(format!("no rule `{id}` on that server")));
        }
        if let Some(e) = sieve_guard(id) {
            return Err(e);
        }
        let ours = self.our_server_ids(account);
        let job = Job::SetServerRuleEnabled { account: account.to_string(), id: id.to_string(), enabled, ours, categories: self.rule_keywords() };
        self.send_rule_change(job, None);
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
        self.send_rule_change(
            Job::DeleteServerRule { account: account.to_string(), id: id.to_string(), ours, categories: self.rule_keywords() },
            None,
        );
        Ok(serde_json::json!({ "deleted": id }))
    }

    /// Change one of the server's own rules: its name, whether it runs, what it looks at and
    /// what it does — nothing else (its place among the server's rules stays).
    pub fn save_server_rule(&mut self, account: &str, id: &str, mut rule: quatrelle_model::organize::Rule) -> CmdResult {
        let Some(f) = self.foreign_rules.iter().find(|r| r.account == account && r.id == id) else {
            return Err(CmdError::Params(format!("no rule `{id}` on that server")));
        };
        if let Some(e) = sieve_guard(id) {
            return Err(e);
        }
        if !f.runnable {
            return Err(CmdError::Failed(format!("Quatrelle doesn't know every part of \"{}\" yet", f.name)));
        }
        // The server files mail in its own mailbox alone: said, and nothing sent there.
        if rule.actions.iter().any(|a| matches!(a, RuleAction::MoveToAccount { .. })) {
            return Err(CmdError::Disabled(quatrelle_model::organize::ACROSS_ON_SERVER.into()));
        }
        if rule.name.trim().is_empty() {
            return Err(CmdError::Params("a rule needs a name".into()));
        }
        if rule.conditions.is_empty() || rule.actions.is_empty() {
            return Err(CmdError::Params("a rule needs a condition and an action".into()));
        }
        // What the server keeps: its id, its place, and that it runs there.
        rule.remote_id = Some(id.to_string());
        rule.priority = self.foreign_rules.iter().find(|r| r.account == account && r.id == id).and_then(|r| r.rule.as_ref()).and_then(|r| r.priority);
        rule.server = true;
        rule.account = Some(account.to_string());
        self.rule_folders_as_kept(&mut rule);
        let ours = self.our_server_ids(account);
        self.send_rule_change(
            Job::SetServerRule { account: account.to_string(), id: id.to_string(), rule, ours, categories: self.rule_keywords() },
            None,
        );
        Ok(serde_json::json!({ "saved": id }))
    }

    /// Run one of the server's own rules on the mail already in the Inbox (Outlook's "Run this
    /// rule now"): only for a rule every part of which Quatrelle knows.
    pub fn run_server_rule(&mut self, account: &str, id: &str) -> CmdResult {
        let f = self
            .foreign_rules
            .iter()
            .find(|r| r.account == account && r.id == id)
            .ok_or_else(|| CmdError::Params(format!("no rule `{id}` on that server")))?;
        let rule = f.rule.clone().ok_or_else(|| {
            CmdError::Disabled("Quatrelle can't run this rule here: it uses a condition or an action Quatrelle doesn't know".into())
        })?;
        let inbox = self.account(account).and_then(|a| a.folder(FolderRole::Inbox)).map(|x| x.path.clone());
        let Some(inbox) = inbox else { return Err(CmdError::Disabled("that account has no Inbox yet".into())) };
        let msgs: Vec<Arc<Summary>> = self.folder_state(account, &inbox).messages.iter().filter(|m| !m.flags.deleted).cloned().collect();
        let saved = std::mem::replace(&mut self.rules, vec![Rule { enabled: true, account: Some(account.to_string()), ..rule }]);
        let n = msgs.iter().filter(|m| !actions_for(&self.rules, m).is_empty()).count();
        self.run_rules(&msgs);
        self.rules = saved;
        if n == 1 {
            self.notice("The rule ran on the mail there now: 1 message matched", false);
        } else {
            self.notice_with("The rule ran on the mail there now: {n} messages matched", &[("n", &n.to_string())], false);
        }
        Ok(serde_json::json!({ "matched": n }))
    }

    /// The rules' moves into other accounts' folders, once the rest of what they do is done:
    /// each folder's mail sent there as *Move to* sends mail between accounts
    /// ([`Session::file_across`]), copied and checked before it's taken from where it was. What
    /// can't go between its account and that one stays where it is, said once a session for
    /// each pair of accounts. Mail sent to Deleted Items or Junk isn't announced (`quiet`).
    pub(crate) fn rules_move_across(&mut self, across: Vec<(String, String, Arc<Summary>)>, quiet: &mut Vec<MessageKey>) {
        let mut by_folder: BTreeMap<(String, String), Vec<Arc<Summary>>> = BTreeMap::new();
        for (account, folder, m) in across {
            by_folder.entry((account, folder)).or_default().push(m);
        }
        for ((account, folder), mail) in by_folder {
            let stays = self.file_across(&mail, &account, &folder, true);
            let away = matches!(self.folder(&account, &folder).map(|f| f.role), Some(FolderRole::Trash | FolderRole::Junk));
            if away {
                quiet.extend(mail.iter().filter(|m| !stays.iter().any(|s| s.key == m.key)).map(|m| m.key.clone()));
            }
            let from: BTreeSet<String> = stays.iter().map(|m| m.key.account.clone()).collect();
            for from in from {
                if !self.rules_across_told.insert((from, account.clone())) {
                    continue;
                }
                let email = self.account(&account).map(|a| a.config.email.clone()).unwrap_or_default();
                let name = format!("{} ({email})", quatrelle_model::utf7::decode(&folder));
                self.notice_with("A rule couldn't move mail into {folder}: not between these accounts yet", &[("folder", &name)], true);
            }
        }
    }

    /// The rules as a file to keep or take to another computer (Outlook's Export Rules): each
    /// rule's account named by its address, which another computer knows it by.
    pub fn rules_file(&self) -> Result<Vec<u8>, CmdError> {
        let rules: Vec<serde_json::Value> = self
            .rules
            .iter()
            .map(|r| {
                let mut v = serde_json::to_value(r).unwrap_or_default();
                if let (Some(id), Some(o)) = (&r.account, v.as_object_mut()) {
                    let email = self.account(id).map(|a| a.config.email.clone()).unwrap_or_default();
                    o.insert("account".into(), serde_json::Value::Null);
                    o.insert("accountEmail".into(), serde_json::Value::String(email));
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
    /// were turned off.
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
            let mut rule: Rule =
                serde_json::from_value(v).map_err(|e| CmdError::Failed(format!("not a Quatrelle rules file: rule {}: {e}", i + 1)))?;
            rule.account = None;
            if let Some(email) = email.filter(|e| !e.is_empty()) {
                match self.accounts.iter().find(|a| a.config.email.eq_ignore_ascii_case(&email)) {
                    Some(a) => rule.account = Some(a.config.id.clone()),
                    // Kept for that account only: off until it's chosen again.
                    None => {
                        rule.enabled = false;
                        off += 1;
                    }
                }
            }
            if unknown && rule.enabled {
                rule.enabled = false;
                off += 1;
            }
            // Into an account its mail can't go to here (`set_rules` would refuse it): off too.
            if let Some(from) = rule.account.as_deref().filter(|_| rule.enabled)
                && rule.actions.iter().any(|a| matches!(a, RuleAction::MoveToAccount { account, .. } if !self.rule_can_move(from, account)))
            {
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
            if !rules.contains(&rule) {
                rules.push(rule);
                added += 1;
            }
        }
        self.set_rules(rules)?;
        Ok(serde_json::json!({ "added": added, "turnedOff": off, "rules": self.rules.len() }))
    }
}

/// The values of a rule's moves into another account's folder (`{"account", "folder"}`), in a
/// rule as a rules file has it.
fn moves_across(rule: &mut serde_json::Value) -> impl Iterator<Item = &mut serde_json::Map<String, serde_json::Value>> {
    rule.get_mut("actions")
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
