// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the server's own mail rules (Exchange's inbox rules, ManageSieve's
//! script), put there, read back and changed one at a time.

use super::*;

/// The folders server rules name that the folder list here didn't have, each looked for once (the
/// folders listed again) in the worker's life: at most this many.
const MAX_RULE_FOLDERS_LOOKED: usize = 500;

/// No folder id is longer: a longer one a rule names is never looked for.
const MAX_RULE_FOLDER_ID: usize = 1024;

mod going;

/// The answer to the change `change` of `account`'s rules when it failed, and why; `read`: the
/// server refused nothing (the change is made, or never went); `now`, the rules read again.
pub(crate) fn rules_failed(account: &str, change: u64, why: String, read: bool, now: Option<Vec<quatrelle_model::organize::ForeignRule>>) -> Event {
    Event::ServerRules {
        account: account.to_string(),
        ids: Vec::new(),
        others: Vec::new(),
        cleared: Vec::new(),
        error: Some(why),
        watch: Vec::new(),
        read,
        change: Some(change),
        now,
    }
}

/// Why a change to a server's rules is answered though it never went: its connection stopped.
const LOST: &str = "the account's connection stopped before the rules went to its server";

impl Worker {
    /// The changes to the rules still waiting as the account stops (working offline, its
    /// settings changed) are answered: they're lost here, and whoever waits on them would
    /// forever.
    pub(crate) fn tell_rules_lost(&self) {
        for change in self.queue.iter().filter_map(Job::rule_change) {
            self.sink.emit(rules_failed(&self.acc.id, change, LOST.into(), true, None));
        }
    }

    /// The change to the rules in hand when a panic stopped it, answered.
    pub(crate) fn tell_rule_in_hand_lost(&mut self) {
        if let Some(change) = self.rule_in_hand.take() {
            self.sink.emit(rules_failed(&self.acc.id, change, LOST.into(), true, None));
        }
    }

    /// Exchange's rules as the server has them now, after it refused a change; `None` when they
    /// can't be read, or on another kind of server (a Sieve script is taken whole or not at all).
    fn rules_now(&mut self) -> Option<Vec<quatrelle_model::organize::ForeignRule>> {
        let read = match self.conn.as_ref() {
            Some(Conn::Ews(c)) => c.inbox_rules(),
            Some(Conn::Graph(c)) => c.message_rules(),
            _ => return None,
        };
        match read {
            Ok(mut rules) => {
                self.name_rule_folders(&mut rules, &mut []);
                Some(rules)
            }
            Err(e) => {
                log::warn!("{}: the server's rules couldn't be read again after its refusal: {e}", self.acc.id);
                None
            }
        }
    }

    /// Put the account's server-marked rules on its server (Exchange's inbox rules), so mail is
    /// filed while Quatrelle is closed, and remove the ones turned off or deleted here.
    pub(crate) fn set_server_rules(
        &mut self,
        rules: Vec<quatrelle_model::organize::Rule>,
        delete: Vec<String>,
        categories: Vec<(String, String)>,
        order: Vec<quatrelle_model::organize::RuleOrder>,
        change: u64,
    ) {
        let mut gone: Vec<String> = Vec::new();
        let r =
            (|| -> Result<(Vec<(String, String)>, Vec<quatrelle_model::organize::ForeignRule>, Vec<quatrelle_model::organize::rulewatch::Rule>)> {
                if rules.is_empty() && delete.is_empty() {
                    return Ok((Vec::new(), Vec::new(), Vec::new()));
                }
                if self.conn.is_none() {
                    self.connect()?;
                }
                // An IMAP account keeps them in its Sieve script, through ManageSieve: the script
                // holds the whole set, so it is written again (nothing to remove by id).
                if matches!(self.conn, Some(Conn::Imap(_))) {
                    // The account's folders not listed yet (it was just added): a rule filing mail
                    // by a folder's role (Archive, or Delete into Trash) waited, the account said
                    // to have no such folder.
                    if self.folders.is_empty() {
                        self.relist();
                    }
                    let (wanted, ids) = self.sieve_rules(&rules);
                    let secret = self.secret()?;
                    let user = if self.acc.username.is_empty() { self.acc.email.clone() } else { self.acc.username.clone() };
                    let mut s = crate::sieve::Client::connect(&self.acc.imap, self.sieve_port).map_err(|e| match e {
                        NetError::Io(_) => NetError::No("this server doesn't take inbox rules from Quatrelle (no ManageSieve)".into()),
                        e => e,
                    })?;
                    // The script holds the automatic replies too: they answer every address.
                    s.addresses = self.own_addresses();
                    if self.acc.oauth.is_some() {
                        s.login_xoauth2(&user, &secret)?;
                    } else {
                        s.login(&user, &secret)?;
                    }
                    let written = s.set_rules(wanted, categories.clone());
                    let listed = s.list();
                    let own_body = s.get(crate::sieve::SCRIPT).ok();
                    let bodies = foreign_scripts(&mut s, &listed);
                    s.logout();
                    written?;
                    let (names, active) = listed?;
                    // Our script runs the user's own through itself when it is the active one, so
                    // they are on then too, not only the one the server marks ACTIVE.
                    let included = own_body.as_deref().map(crate::sieve::included_scripts).unwrap_or_default();
                    let is_on = |n: &str| {
                        active.as_deref() == Some(n) || (active.as_deref() == Some(crate::sieve::SCRIPT) && included.iter().any(|i| i == n))
                    };
                    let others = foreign_rules(&self.acc.id, &names, &bodies, is_on, &categories);
                    let mut watch = watch_scripts(&self.acc.id, &names, &bodies, is_on, &categories);
                    watch.extend(self.watch_own_script(own_body.as_deref(), is_on(crate::sieve::SCRIPT), &categories));
                    self.tell_rules_not_running(own_body.as_deref(), active.as_deref());
                    return Ok((ids, others, watch));
                }
                // The folder each rule files mail into, by the id the server knows it by.
                let mut wanted: Vec<(quatrelle_model::organize::Rule, Option<String>)> = Vec::new();
                let kind = self.rules_kind();
                // The place in what goes of each rule given (none: it stays behind, and is said to).
                let mut goes: Vec<Option<usize>> = Vec::with_capacity(rules.len());
                for rule in &rules {
                    goes.push(None);
                    if !(rule.server && rule.server_ready_for(kind)) {
                        continue;
                    }
                    match self.with_folder_ids(rule) {
                        Ok(there) => {
                            goes.pop();
                            goes.push(Some(wanted.len()));
                            wanted.push(there);
                        }
                        // Its folder isn't on the server (any more), or the mailbox has none of that
                        // kind (no Archive): keeping the rule here is better than filing mail nowhere —
                        // sent without its move, it reached the server doing nothing.
                        Err(_) => self.notice(format!("the rule \"{}\" waits: its folder isn't on the server", rule.name)),
                    }
                }
                let mut order = order;
                for o in &mut order {
                    o.sent = o.sent.and_then(|i| goes.get(i).copied().flatten());
                }
                let made = match self.conn.as_mut() {
                    Some(Conn::Ews(c)) => c.set_inbox_rules_among(&wanted, &delete, &order),
                    Some(Conn::Graph(c)) => c.set_message_rules_among(&wanted, &delete, &order),
                    _ => Err(NetError::No("this server's rules can't be changed from Quatrelle".into())),
                }?;
                let id = |i: &Option<usize>| i.and_then(|i| made.get(i)).map(|(_, id)| id.clone()).unwrap_or_default();
                let ids: Vec<(String, String)> = rules.iter().zip(&goes).map(|(r, i)| (r.name.clone(), id(i))).collect();
                // One made anew: its own rule was deleted there.
                gone.extend(wanted.iter().filter_map(|(r, _)| r.remote_id.clone()).filter(|id| !id.is_empty() && !ids.iter().any(|(_, i)| i == id)));
                // What else the server runs: made in Outlook, or on its own web page. The watch gets
                // every rule the server listed, Quatrelle's own included.
                let (all, mut watch) = match self.conn.as_ref() {
                    Some(Conn::Ews(c)) => c.inbox_rules_watch()?,
                    Some(Conn::Graph(c)) => c.message_rules_watch()?,
                    _ => (Vec::new(), Vec::new()),
                };
                self.tell_outlook_rules_copy();
                let mine: Vec<String> = ids.iter().map(|(_, id)| id.clone()).filter(|id| !id.is_empty()).collect();
                let (_, mut others) = split_rules(all, &mine);
                for r in &mut others {
                    r.account.clone_from(&self.acc.id);
                }
                self.name_rule_folders(&mut others, &mut watch);
                Ok((ids, others, watch))
            })();
        match r {
            Ok((ids, others, watch)) => {
                // Removed there: not one written over in the same change (taken as the server's
                // own), which the server keeps.
                let cleared = delete.into_iter().chain(gone).filter(|d| !ids.iter().any(|(_, id)| id == d)).collect();
                self.sink.emit(Event::ServerRules {
                    account: self.acc.id.clone(),
                    ids,
                    others,
                    cleared,
                    error: None,
                    watch,
                    read: false,
                    change: Some(change),
                    now: None,
                })
            }
            Err(e) => {
                // What the server said, in the log too: a notice alone left a refused rule
                // unexplained once it was gone from the screen.
                log::warn!("{}: the server's rules weren't changed: {e}", self.acc.id);
                // Some of it may be done: what the server has now is what's shown.
                let now = if matches!(e, NetError::No(_)) { self.rules_now() } else { None };
                self.sink.emit(rules_failed(&self.acc.id, change, e.to_string(), false, now));
            }
        }
    }

    /// What the account's server keeps: the ids Quatrelle's own rules have there (`ours` is what
    /// it holds), the names of the ones it didn't make, and its own the server no longer has.
    pub(crate) fn read_server_rules(
        &mut self,
        ours: Vec<String>,
        categories: &[(String, String)],
    ) -> Result<(Vec<(String, String)>, Vec<quatrelle_model::organize::ForeignRule>, Vec<String>, Vec<quatrelle_model::organize::rulewatch::Rule>)>
    {
        if self.conn.is_none() {
            self.connect()?;
        }
        if matches!(self.conn, Some(Conn::Pop)) {
            return Err(NetError::No("POP accounts keep no rules on their server".into()));
        }
        if matches!(self.conn, Some(Conn::Imap(_))) {
            let secret = self.secret()?;
            let user = if self.acc.username.is_empty() { self.acc.email.clone() } else { self.acc.username.clone() };
            let mut s = crate::sieve::Client::connect(&self.acc.imap, self.sieve_port).map_err(|e| match e {
                NetError::Io(_) => NetError::No("this server keeps no rules for Quatrelle (no ManageSieve)".into()),
                e => e,
            })?;
            if self.acc.oauth.is_some() {
                s.login_xoauth2(&user, &secret)?;
            } else {
                s.login(&user, &secret)?;
            }
            let listed = s.list();
            let mut own_body = s.get(crate::sieve::SCRIPT).ok();
            if listed.as_ref().is_ok_and(|(_, active)| active.as_deref() == Some(crate::sieve::SCRIPT)) {
                self.write_again_if_outdated(&mut s, &mut own_body, categories);
            }
            let bodies = foreign_scripts(&mut s, &listed);
            s.logout();
            let (names, active) = listed?;
            // Our script holds our rules; without it, they're gone from the server.
            let own = names.iter().any(|n| n == crate::sieve::SCRIPT);
            let ids =
                if own { ours.iter().map(|id| (id.strip_prefix("sieve:").unwrap_or(id).to_string(), id.clone())).collect() } else { Vec::new() };
            let cleared = if own { Vec::new() } else { ours };
            // A script ours includes runs when ours is the active one (see `set_server_rules`).
            let included = own_body.as_deref().map(crate::sieve::included_scripts).unwrap_or_default();
            let is_on =
                |n: &str| active.as_deref() == Some(n) || (active.as_deref() == Some(crate::sieve::SCRIPT) && included.iter().any(|i| i == n));
            let others = foreign_rules(&self.acc.id, &names, &bodies, is_on, categories);
            let mut watch = watch_scripts(&self.acc.id, &names, &bodies, is_on, categories);
            watch.extend(self.watch_own_script(own_body.as_deref(), is_on(crate::sieve::SCRIPT), categories));
            self.tell_rules_not_running(own_body.as_deref(), active.as_deref());
            return Ok((ids, others, cleared, watch));
        }
        // The watch reads every rule the server listed — Quatrelle's own and nameless ones
        // included: an attacker's rule must not hide behind the split.
        let (all, mut watch) = match self.conn.as_ref() {
            Some(Conn::Ews(c)) => c.inbox_rules_watch()?,
            Some(Conn::Graph(c)) => c.message_rules_watch()?,
            _ => return Err(NetError::No("this server keeps no inbox rules".into())),
        };
        self.tell_outlook_rules_copy();
        let on_server: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
        let cleared = ours.iter().filter(|id| !on_server.contains(&id.as_str())).cloned().collect();
        let (ids, mut others) = split_rules(all, &ours);
        for r in &mut others {
            r.account.clone_from(&self.acc.id);
        }
        self.name_rule_folders(&mut others, &mut watch);
        Ok((ids, others, cleared, watch))
    }

    /// Whether Quatrelle's rules in an IMAP account's Sieve script run, as the scripts just read
    /// said (issue #243): another program can make its own script the one that runs (SOGo's
    /// "Manage everything in SOGo"), and they stop without a word. Nothing is changed here: they
    /// run again only when asked (`rules.server.resume`).
    fn tell_rules_not_running(&self, own_body: Option<&str>, active: Option<&str>) {
        let not_running = active != Some(crate::sieve::SCRIPT) && own_body.is_some_and(|b| crate::sieve::read_rules(b).iter().any(|r| r.enabled));
        self.sink.emit(Event::RulesNotRunning { account: self.acc.id.clone(), not_running });
    }

    /// Whether Outlook keeps its own copy of the rules, as the read just done said (Exchange
    /// only): the dialog asks before a change removes it (issue #214).
    fn tell_outlook_rules_copy(&self) {
        if let Some(Conn::Ews(c)) = self.conn.as_ref()
            && let Some(kept) = c.outlook_rules_copy()
        {
            self.sink.emit(Event::OutlookRulesCopy { account: self.id(), kept });
        }
    }

    /// The folder path behind the id a server's rule files mail into (Exchange names folders by
    /// id, Quatrelle by path).
    pub(crate) fn path_of_folder_id(&self, id: &str) -> Option<String> {
        self.folders
            .iter()
            .filter(|f| f.mailbox.is_none())
            .find(|f| self.jstate.mailboxes.get(&f.path).is_some_and(|x| x == id))
            .map(|f| f.path.clone())
    }

    /// A server rule's `MoveTo` names a folder by the id the server knows; in Quatrelle's terms
    /// it's the folder's path, so the rule can be shown and changed here.
    pub(crate) fn resolve_rule_folders(&self, rules: &mut [quatrelle_model::organize::ForeignRule]) {
        for f in rules.iter_mut() {
            let Some(rule) = &mut f.rule else { continue };
            for a in &mut rule.actions {
                if let quatrelle_model::organize::RuleAction::MoveTo(path) | quatrelle_model::organize::RuleAction::CopyTo(path) = a
                    && let Some(id) = path.strip_prefix("id:")
                    && let Some(found) = self.path_of_folder_id(id)
                {
                    *path = found;
                }
            }
        }
    }

    /// The folders the server's rules file mail into, by their paths here
    /// ([`Worker::resolve_rule_folders`], [`Worker::resolve_watch_folders`]). A folder the list
    /// here doesn't have (the account's folders not listed yet, just added; or the folder made in
    /// another program since) has the folders listed again, then the rules named again: by its
    /// id, the rule showed a folder no one knows, and the audit couldn't tell where it files mail.
    /// Once per folder in the worker's life, so a rule to a folder gone, or one the list leaves
    /// out, doesn't have the folders listed at each read; no request is made for the rules.
    pub(crate) fn name_rule_folders(
        &mut self,
        others: &mut [quatrelle_model::organize::ForeignRule],
        watch: &mut [quatrelle_model::organize::rulewatch::Rule],
    ) {
        use quatrelle_model::organize::{RuleAction, rulewatch::Action};
        self.resolve_rule_folders(others);
        self.resolve_watch_folders(watch);
        let named = others.iter().filter_map(|f| f.rule.as_ref()).flat_map(|r| &r.actions).filter_map(|a| match a {
            RuleAction::MoveTo(path) | RuleAction::CopyTo(path) => path.strip_prefix("id:"),
            _ => None,
        });
        let watched = watch.iter().flat_map(|r| &r.actions).filter_map(|a| match a {
            Action::MoveTo(path) => path.strip_prefix("id:"),
            _ => None,
        });
        let unknown: Vec<String> = named
            .chain(watched)
            .filter(|id| !id.is_empty() && id.len() <= MAX_RULE_FOLDER_ID && !self.rule_folders_looked.contains(*id))
            .map(str::to_string)
            .collect();
        let mut new = false;
        for id in unknown {
            if self.rule_folders_looked.len() >= MAX_RULE_FOLDERS_LOOKED {
                break;
            }
            new |= self.rule_folders_looked.insert(id);
        }
        if new && self.relist() {
            self.resolve_rule_folders(others);
            self.resolve_watch_folders(watch);
        }
    }

    /// A watch rule's `MoveTo` names a folder by the id the server knows; turned into a path, so
    /// the audit can tell a Deleted Items move from a harmless one.
    pub(crate) fn resolve_watch_folders(&self, watch: &mut [quatrelle_model::organize::rulewatch::Rule]) {
        for r in watch.iter_mut() {
            for a in r.actions.iter_mut() {
                if let quatrelle_model::organize::rulewatch::Action::MoveTo(path) = a
                    && let Some(id) = path.strip_prefix("id:")
                    && let Some(found) = self.path_of_folder_id(id)
                {
                    *path = found;
                }
            }
        }
    }

    /// Change one of the server's own rules (one Quatrelle didn't make): only that rule is sent,
    /// with the place it already has there, so the other rules and their order stay as they are.
    pub(crate) fn edit_server_rule(
        &mut self,
        id: &str,
        rule: &quatrelle_model::organize::Rule,
        ours: Vec<String>,
        categories: &[(String, String)],
        change: u64,
    ) {
        use quatrelle_model::organize::RuleAction;
        let r = (|| -> Result<()> {
            // The server files mail in its own mailbox alone: said, and nothing sent (written
            // without its move, the rule would do something else).
            if rule.actions.iter().any(|a| matches!(a, RuleAction::MoveToAccount { .. })) {
                return Err(NetError::No(quatrelle_model::organize::ACROSS_ON_SERVER.into()));
            }
            if self.conn.is_none() {
                self.connect()?;
            }
            let mut rule = rule.clone();
            rule.remote_id = Some(id.to_string());
            rule.server = true;
            // What the server can't do is said, never left out.
            if let Some(why) = rule.server_blockers_for(self.rules_kind()).first() {
                return Err(NetError::No(format!("the server's rules can't do this: {why}")));
            }
            let wanted = [self.with_folder_ids(&rule)?];
            match self.conn.as_mut() {
                Some(Conn::Ews(c)) => c.set_inbox_rules(&wanted, &[]).map(|_| ()),
                Some(Conn::Graph(c)) => c.set_message_rules(&wanted, &[]).map(|_| ()),
                _ => Err(NetError::No("this server's rules can't be changed from Quatrelle".into())),
            }
        })();
        match r {
            Ok(()) => match self.read_server_rules(ours, categories) {
                Ok((ids, others, cleared, watch)) => self.sink.emit(Event::ServerRules {
                    account: self.id(),
                    ids,
                    others,
                    cleared,
                    error: None,
                    watch,
                    read: false,
                    change: Some(change),
                    now: None,
                }),
                Err(e) => self.sink.emit(rules_failed(&self.acc.id, change, e.to_string(), true, None)),
            },
            Err(e) => self.sink.emit(rules_failed(&self.acc.id, change, e.to_string(), false, None)),
        }
    }

    /// Turn one of the server's own rules on or off, or remove it; then read them all back, so
    /// the dialog shows what the server now keeps.
    pub(crate) fn change_server_rule(
        &mut self,
        id: &str,
        enabled: Option<bool>,
        delete: bool,
        ours: Vec<String>,
        categories: &[(String, String)],
        change: u64,
    ) {
        let r = (|| -> Result<()> {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Ews(c)) => {
                    if delete {
                        c.delete_rule(id)
                    } else {
                        c.set_rule_enabled(id, enabled.unwrap_or(true))
                    }
                }
                Some(Conn::Graph(c)) => {
                    if delete {
                        c.delete_rule(id)
                    } else {
                        c.set_rule_enabled(id, enabled.unwrap_or(true))
                    }
                }
                _ => Err(NetError::No("this server's rules can't be changed from Quatrelle".into())),
            }
        })();
        match r {
            Ok(()) => match self.read_server_rules(ours, categories) {
                Ok((ids, others, cleared, watch)) => self.sink.emit(Event::ServerRules {
                    account: self.id(),
                    ids,
                    others,
                    cleared,
                    error: None,
                    watch,
                    read: false,
                    change: Some(change),
                    now: None,
                }),
                Err(e) => self.sink.emit(rules_failed(&self.acc.id, change, e.to_string(), true, None)),
            },
            Err(e) => self.sink.emit(rules_failed(&self.acc.id, change, e.to_string(), false, None)),
        }
    }

    /// The rules an IMAP account's Sieve script gets, their destinations resolved to the
    /// server's folder names, and the id kept for each (the script holds the rules by name).
    pub(crate) fn sieve_rules(&self, rules: &[quatrelle_model::organize::Rule]) -> (Vec<quatrelle_model::organize::Rule>, Vec<(String, String)>) {
        use quatrelle_model::organize::RuleAction;
        let mut wanted = Vec::new();
        let mut ids = Vec::new();
        for rule in rules.iter().filter(|r| r.server && r.sieve_ready()) {
            if !rule.enabled {
                // Off: it isn't in the script. Its id still comes back, so it isn't sent again
                // until it changes.
                ids.push((rule.name.clone(), format!("sieve:{}", rule.name)));
                continue;
            }
            let mut kept = rule.clone();
            let mut actions = Vec::new();
            let mut missing = false;
            for a in &rule.actions {
                match a {
                    RuleAction::MoveTo(path) | RuleAction::CopyTo(path) => {
                        if self.folders.iter().any(|f| &f.path == path) {
                            actions.push(a.clone());
                        } else {
                            missing = true;
                        }
                    }
                    RuleAction::MoveToRole(role) => match self.folders.iter().find(|f| f.role == *role && f.mailbox.is_none()) {
                        Some(f) => actions.push(RuleAction::MoveTo(f.path.clone())),
                        None => missing = true,
                    },
                    // Deleting is filing in Deleted Items, as Quatrelle does here.
                    RuleAction::Delete => match self.folders.iter().find(|f| f.role == quatrelle_model::FolderRole::Trash && f.mailbox.is_none()) {
                        Some(f) => actions.push(RuleAction::MoveTo(f.path.clone())),
                        None => missing = true,
                    },
                    other => actions.push(other.clone()),
                }
            }
            // Its folder isn't on the server (any more): keeping the rule here is better than
            // filing mail nowhere.
            if missing {
                self.notice(format!("the rule \"{}\" waits: its folder isn't on the server", rule.name));
                ids.push((rule.name.clone(), String::new()));
                continue;
            }
            kept.actions = actions;
            ids.push((rule.name.clone(), format!("sieve:{}", rule.name)));
            wanted.push(kept);
        }
        (wanted, ids)
    }
}

/// The scripts Quatrelle didn't write that are read whole (a `GETSCRIPT` each): past this many
/// of them, the rest stay one entry each, named as they are.
const MAX_FOREIGN_SCRIPTS: usize = 64;
/// The total bytes of those scripts read at once (each answer is capped on its own already).
const MAX_FOREIGN_BYTES: usize = 4 << 20;

/// The bodies of the scripts Quatrelle didn't write (a `GETSCRIPT` each, before the logout),
/// within the caps: a script past them, or one that vanished between the listing and the read,
/// is just left out (it stays one entry, named as it is).
fn foreign_scripts<S: std::io::Read + std::io::Write>(
    s: &mut crate::sieve::Client<S>,
    listed: &crate::Result<(Vec<String>, Option<String>)>,
) -> Vec<(String, String)> {
    let Ok((names, _)) = listed else { return Vec::new() };
    let foreign: Vec<&String> = names.iter().filter(|n| n.as_str() != crate::sieve::SCRIPT).collect();
    let mut out = Vec::new();
    let mut bytes = 0usize;
    for n in &foreign {
        if out.len() >= MAX_FOREIGN_SCRIPTS || bytes >= MAX_FOREIGN_BYTES {
            log::warn!("ManageSieve: {} of {} scripts are past the read cap and stay named only", foreign.len() - out.len(), foreign.len());
            break;
        }
        if let Ok(body) = s.get(n) {
            bytes += body.len();
            out.push(((*n).clone(), body));
        }
    }
    out
}

/// The rules of an account's scripts Quatrelle didn't write that are kept, in all: past them the
/// rest is one entry that says how many.
const MAX_FOREIGN_RULES: usize = 500;

/// The rules the account's scripts Quatrelle didn't write come to, in all.
fn foreign_rules(
    account: &str,
    names: &[String],
    bodies: &[(String, String)],
    is_on: impl Fn(&str) -> bool,
    categories: &[(String, String)],
) -> Vec<quatrelle_model::organize::ForeignRule> {
    let mut rules: Vec<quatrelle_model::organize::ForeignRule> = Vec::new();
    let mut more = 0usize;
    for n in names.iter().filter(|n| n.as_str() != crate::sieve::SCRIPT) {
        let body = bodies.iter().find(|(b, _)| b == n).map(|(_, b)| b.as_str());
        for r in foreign_script(account, n, body, is_on(n), categories) {
            if rules.len() < MAX_FOREIGN_RULES {
                rules.push(r);
            } else {
                more = more.saturating_add(1);
            }
        }
    }
    if more > 0 {
        log::warn!("ManageSieve: {more} rules past the cap of {MAX_FOREIGN_RULES} are not listed");
        // Said once, not run, never changed: the id is no script's name.
        rules.push(quatrelle_model::organize::ForeignRule {
            account: account.to_string(),
            id: "sieve:".to_string(),
            name: format!("\u{2026} +{more}"),
            enabled: false,
            runnable: false,
            rule: None,
            summary: quatrelle_model::organize::RuleSummary {
                when: quatrelle_model::organize::RulePart::Word(String::new()),
                then: Vec::new(),
                stop: false,
            },
        });
    }
    rules
}

/// The scripts the server lists as the rule watch reads them, but Quatrelle's own
/// (`Worker::watch_own_script`).
fn watch_scripts(
    account: &str,
    names: &[String],
    bodies: &[(String, String)],
    is_on: impl Fn(&str) -> bool,
    categories: &[(String, String)],
) -> Vec<quatrelle_model::organize::rulewatch::Rule> {
    names
        .iter()
        .filter(|n| n.as_str() != crate::sieve::SCRIPT)
        .flat_map(|n| {
            let body = bodies.iter().find(|(b, _)| b == n).map(|(_, b)| b.as_str());
            foreign_script(account, n, body, is_on(n), categories)
        })
        .map(|r| quatrelle_model::organize::rulewatch::from_foreign(&r))
        .take(MAX_FOREIGN_RULES.saturating_add(1))
        .collect()
}

/// The entries a script Quatrelle didn't write becomes: its rules read as Sieve statements when
/// it has `if` blocks in it, else the script itself as one entry, named as it is (its summary is
/// left empty: the interface says what it is, in its own language).
fn foreign_script(
    account: &str,
    name: &str,
    body: Option<&str>,
    active: bool,
    categories: &[(String, String)],
) -> Vec<quatrelle_model::organize::ForeignRule> {
    let stub = || quatrelle_model::organize::ForeignRule {
        account: account.to_string(),
        // The id goes back to the server as it named the script; the name is shown, cleaned.
        id: format!("sieve:{name}"),
        name: crate::sieve::clean(name),
        enabled: active,
        runnable: false,
        rule: None,
        // An empty word for the test: the interface says what it is, in its own language.
        summary: quatrelle_model::organize::RuleSummary {
            when: quatrelle_model::organize::RulePart::Word(String::new()),
            then: Vec::new(),
            stop: false,
        },
    };
    match body {
        Some(b) => {
            let parsed = crate::sieve::parse_rules(account, name, b, active, categories);
            if parsed.is_empty() { vec![stub()] } else { parsed }
        }
        None => vec![stub()],
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod lost;
