// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The changes to Quatrelle's own rules on their way to an account's server: each has a number,
//! which its answer gives back; until the last one is answered for good, what the server had
//! before them is kept (on disk too), to show it again if it refuses, and to send again what
//! never got there (as Outlook keeps a cached mailbox's changes until it's online).

use std::collections::VecDeque;

use quatrelle_model::organize::{Condition, ForeignRule, RuleOrder};

use super::*;

/// An account's changes not answered for good, kept with its cache.
const UNSENT_DOC: &str = "rules-unsent.json";

/// The most changes to an account's rules followed to their answers at once.
const RULES_OUT_MAX: usize = 64;

/// The most rules kept of an account's in the document (as many as `rules.set` takes).
const RULES_MAX: usize = 500;

/// Quatrelle's rules on an account's server while changes to them wait for its answer.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Unsent {
    /// The rules as the server last said it has them, each with its id there.
    #[serde(with = "quatrelle_model::organize::kept_rules")]
    before: Vec<Rule>,
    /// The ids of those changed here since.
    changed: BTreeSet<String>,
    /// The ids of those given another place among the others here since.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    moved: BTreeSet<String>,
    /// The ids of those removed here since.
    removed: BTreeSet<String>,
    /// The changes sent and not answered yet, in the order they went (the server answers them
    /// in turn). A session's own: one never answered is sent again by the next.
    #[serde(skip)]
    out: VecDeque<Out>,
}

/// A change sent to the server: its number, and the rules it asked for.
#[derive(Default)]
struct Out {
    change: u64,
    asked: Vec<Rule>,
    /// Those of them it wrote.
    sent: Vec<Rule>,
}

/// The id a rule has on its account's server.
fn id_of(r: &Rule) -> Option<&str> {
    r.remote_id.as_deref().filter(|id| r.server && !id.is_empty())
}

/// What a rule's server is told of it: whether it changed for the server.
fn said_there(r: &Rule) -> String {
    format!("{}|{}|{:?}|{}|{:?}|{:?}|{}", r.name, r.enabled, r.conditions, r.match_all, r.exceptions, r.actions, r.stop)
}

/// The ids of the rules of `now` that aren't in the place they had in `was`, among those in both.
fn moved(was: &[&Rule], now: &[Rule]) -> BTreeSet<String> {
    let (then, here): (Vec<&str>, Vec<&str>) = (was.iter().filter_map(|r| id_of(r)).collect(), now.iter().filter_map(id_of).collect());
    let kept = |all: &[&str], other: &[&str]| all.iter().filter(|id| other.contains(id)).map(|id| id.to_string()).collect::<Vec<_>>();
    kept(&here, &then).into_iter().zip(kept(&then, &here)).filter(|(a, b)| a != b).map(|(a, _)| a).collect()
}

/// Give the `rules` of an account that have no id those its server has for them (`ids`, by name).
/// Answering a change, `ids` has one for each rule `sent`: a rule that says the same as one of them
/// is that one, whatever another of its name says. An id is never taken from a rule that has it,
/// nor given to one that has another. Whether any changed.
pub(crate) fn take_ids<'r>(rules: impl Iterator<Item = &'r mut Rule>, ids: &[(String, String)], sent: &[Rule]) -> bool {
    let mut rules: Vec<&mut Rule> = rules.collect();
    let sent = if sent.len() == ids.len() { sent } else { &[] };
    let mut changed = false;
    for (n, (name, id)) in ids.iter().enumerate() {
        if id.is_empty() || rules.iter().any(|r| id_of(r) == Some(id)) {
            continue;
        }
        let free = |r: &Rule| r.name == *name && r.server && id_of(r).is_none();
        let is = |r: &Rule| sent.get(n).is_some_and(|s| said_there(s) == said_there(r));
        let is_another = |r: &Rule| sent.iter().any(|s| s.name == r.name && said_there(s) == said_there(r));
        let at = rules.iter().position(|r| free(r) && is(r)).or_else(|| rules.iter().position(|r| free(r) && !is_another(r)));
        if let Some(r) = at.and_then(|i| rules.get_mut(i)) {
            (r.remote_id, r.refused, changed) = (Some(id.clone()), None, true);
        }
    }
    changed
}

/// Whether a refusal (`why`) is about the rule called `name`.
pub(super) fn names_rule(why: &str, name: &str) -> bool {
    why.contains(&format!("the rule “{name}”")) || why.contains(&format!("\"{name}\""))
}

/// Whether the server may have done what it's asked again later: a refusal says no for good.
pub(crate) fn refused_for_good(why: &str) -> bool {
    why.starts_with("the server refused")
}

impl Session {
    /// The number of the next change to a server's rules.
    pub(crate) fn next_rule_change(&mut self) -> u64 {
        self.rule_changes = self.rule_changes.saturating_add(1);
        self.rule_changes
    }

    /// The changes kept from the sessions before, as the session opens.
    pub(crate) fn load_unsent_rules(&mut self) {
        let Some(store) = self.store.clone() else { return };
        for account in self.accounts.iter().map(|a| a.config.id.clone()) {
            let mut unsent: Unsent = store.load_account_doc(&account, UNSENT_DOC).unwrap_or_else(|e| {
                log::warn!("{account}: the changes to its rules not sent yet couldn't be read: {e}");
                Unsent::default()
            });
            unsent.before.truncate(RULES_MAX);
            if !(unsent.before.is_empty() && unsent.changed.is_empty() && unsent.removed.is_empty()) {
                self.rules_unsent.insert(account, unsent);
            }
        }
    }

    pub(super) fn save_unsent_rules(&self, account: &str) {
        let Some(store) = self.store.as_ref().filter(|_| self.account(account).is_some()) else { return };
        let saved = match self.rules_unsent.get(account) {
            Some(unsent) => store.save_account_doc(account, UNSENT_DOC, unsent),
            None => store.save_account_doc(account, UNSENT_DOC, &Unsent::default()),
        };
        if let Err(e) = saved {
            log::warn!("{account}: the changes to its rules not sent yet couldn't be kept: {e}");
        }
    }

    /// The account's rules meant for its server, as they are now.
    fn server_rules_of(&self, account: &str) -> Vec<Rule> {
        self.rules.iter().filter(|r| r.server && r.account.as_deref() == Some(account)).cloned().collect()
    }

    /// Send a change to Quatrelle's own rules, made here already (`was`: the rules before it):
    /// `delete` the ids to remove, and the rules the server hasn't as they are here. Exchange
    /// keeps each by itself: those that are new, changed or in another place go, no other (one
    /// changed in Outlook since, that Quatrelle can't write, kept every other from being
    /// changed). A Sieve script holds them all, written whole.
    pub(crate) fn send_changed_rules(&mut self, account: &str, delete: Vec<String>, was: &[Rule]) {
        self.note_rule_changes(account, delete, was);
        let mut rules = self.server_rules_of(account);
        if self.server_kind(account).is_some_and(ServerKind::is_exchange) {
            let (changed, moved, removals) =
                self.rules_unsent.get(account).map(|u| (u.changed.clone(), u.moved.clone(), !u.removed.is_empty())).unwrap_or_default();
            // One refused already waits to be changed.
            let as_it_was = |r: &Rule| {
                r.refused.is_some() && was.iter().any(|w| w.refused == r.refused && w.account == r.account && said_there(w) == said_there(r))
            };
            rules.retain(|r| match id_of(r) {
                Some(id) => changed.contains(id) || moved.contains(id),
                None => !as_it_was(r),
            });
            if rules.is_empty() && !removals {
                if !self.own_rules_out(account) {
                    self.rules_unsent.remove(account);
                }
                return;
            }
        }
        self.send_own_rules(account, rules, Vec::new(), was);
    }

    /// The same, `rules` written whatever changed.
    pub(crate) fn send_own_rules(&mut self, account: &str, rules: Vec<Rule>, delete: Vec<String>, was: &[Rule]) {
        self.note_rule_changes(account, delete, was);
        let change = self.next_rule_change();
        let asked = self.server_rules_of(account);
        let Some(unsent) = self.rules_unsent.get_mut(account) else { return };
        // (Those written are some of the account's, in its order.)
        let mut next = 0usize;
        let order = asked
            .iter()
            .map(|r| {
                let sent = (rules.get(next) == Some(r)).then_some(next);
                next = next.saturating_add(usize::from(sent.is_some()));
                RuleOrder { id: id_of(r).map(str::to_string), sent, moved: id_of(r).is_some_and(|id| unsent.moved.contains(id)) }
            })
            .collect();
        // Those removed before go too: their removal may never have got there.
        let delete = unsent.removed.iter().cloned().collect();
        if unsent.out.len() >= RULES_OUT_MAX {
            unsent.out.pop_front();
        }
        unsent.out.push_back(Out { change, asked, sent: rules.clone() });
        self.save_unsent_rules(account);
        self.jobs.push(Job::SetServerRules { account: account.to_string(), rules, delete, categories: self.rule_keywords(), order, change });
    }

    /// Note what a change made here is for the account's server, until it's answered.
    pub(super) fn note_rule_changes(&mut self, account: &str, delete: Vec<String>, was: &[Rule]) {
        let asked = self.server_rules_of(account);
        let was: Vec<&Rule> = was.iter().filter(|r| r.account.as_deref() == Some(account) && id_of(r).is_some()).collect();
        let unsent = self
            .rules_unsent
            .entry(account.to_string())
            .or_insert_with(|| Unsent { before: was.iter().map(|r| (*r).clone()).collect(), ..Default::default() });
        for r in &asked {
            let Some(id) = id_of(r) else { continue };
            if !was.iter().any(|w| id_of(w) == Some(id) && said_there(w) == said_there(r)) {
                unsent.changed.insert(id.to_string());
            }
        }
        unsent.moved.extend(moved(&was, &asked));
        unsent.removed.extend(delete);
        unsent.removed.retain(|id| !asked.iter().any(|r| id_of(r) == Some(id)));
    }

    /// The changes that never got to the account's server (it was offline when they were made,
    /// the connection was lost on the way, Quatrelle was closed), sent now that it's connected:
    /// the rules it never had, those changed since it last said what it has, and the removals.
    /// A rule the server refused outright waits to be changed here, or sent again by hand
    /// (`rules.set`): sent on every connection, it was refused on every connection. Nothing
    /// while a change is on its way: its answer comes.
    pub(crate) fn resend_server_rules(&mut self, account: &str) {
        // Rules that couldn't be read aren't none: nothing is said of them to a server.
        if self.docs_unread.contains(RULES_DOC) || self.own_rules_out(account) {
            return;
        }
        let (changed, removed) = self.rules_unsent.get(account).map(|u| (&u.changed | &u.moved, u.removed.clone())).unwrap_or_default();
        let waits = |r: &Rule| match id_of(r) {
            Some(id) => changed.contains(id),
            None => r.refused.is_none(),
        };
        let rules = self.server_rules_of(account);
        let removals = removed.iter().any(|id| !rules.iter().any(|r| id_of(r) == Some(id)));
        if !removals && !rules.iter().any(waits) {
            if self.rules_unsent.remove(account).is_some() {
                self.save_unsent_rules(account);
            }
            return;
        }
        let now = self.rules.clone();
        if self.server_kind(account).is_some_and(ServerKind::is_exchange) {
            self.send_changed_rules(account, Vec::new(), &now);
        } else {
            // A Sieve script holds them all, written whole: without the others, they'd stop.
            let rules = rules.into_iter().filter(|r| id_of(r).is_some() || waits(r)).collect();
            self.send_own_rules(account, rules, Vec::new(), &now);
        }
    }

    /// Whether a change to Quatrelle's own rules is on its way to the account's server.
    pub(crate) fn own_rules_out(&self, account: &str) -> bool {
        self.rules_unsent.get(account).is_some_and(|u| !u.out.is_empty())
    }

    /// Whether a change to Quatrelle's own rules went to the account's server after `change`.
    pub(crate) fn own_rules_out_after(&self, account: &str, change: u64) -> bool {
        self.rules_unsent.get(account).is_some_and(|u| u.out.iter().any(|o| o.change > change))
    }

    /// The account's connection stopped: what was on its way is lost, and goes again once it's
    /// back.
    pub(crate) fn rules_out_lost(&mut self, account: &str) {
        if let Some(unsent) = self.rules_unsent.get_mut(account) {
            unsent.out.clear();
        }
    }

    /// Whether `r`, meant for its account's server, isn't there as it reads here, nothing being on
    /// its way: it goes at the next connection, or with the next change.
    pub fn rule_waits(&self, r: &Rule) -> bool {
        let Some(account) = r.account.as_deref().filter(|a| r.server && r.refused.is_none() && !self.own_rules_out(a)) else { return false };
        id_of(r).is_none_or(|id| self.rules_unsent.get(account).is_some_and(|u| u.changed.contains(id) || u.moved.contains(id)))
    }

    /// The change `change` was answered: taken out of those on their way, with any before it
    /// (answered in turn, theirs was lost). What it was, if it was one to Quatrelle's rules.
    fn answered(&mut self, account: &str, change: u64) -> Option<Out> {
        let unsent = self.rules_unsent.get_mut(account)?;
        let out = unsent.out.iter_mut().find(|o| o.change == change).map(std::mem::take);
        unsent.out.retain(|o| o.change > change);
        out
    }

    /// `change` didn't get to the server, or no one can say: it stays to be sent again.
    pub(crate) fn rule_change_unsent(&mut self, account: &str, change: u64) {
        self.answered(account, change);
    }

    /// The server did `change`: nothing is left to send but the rules it left waiting, unless
    /// another went after it; what the server has is then what this one asked for, with the ids it
    /// gave (`ids`). The rules it wrote.
    pub(crate) fn rule_change_done(&mut self, account: &str, change: u64, ids: &[(String, String)]) -> Vec<Rule> {
        let Some(Out { mut asked, sent, .. }) = self.answered(account, change) else { return Vec::new() };
        let later = self.own_rules_out(account);
        let Some(unsent) = self.rules_unsent.get_mut(account) else { return sent };
        let mut waits: BTreeSet<String> = BTreeSet::new();
        if sent.len() == ids.len() {
            for (r, (_, id)) in sent.iter().zip(ids) {
                let Some(own) = id_of(r) else { continue };
                if id.is_empty() {
                    waits.insert(own.to_string());
                } else if id != own {
                    // Made anew: its own was deleted there.
                    asked.iter_mut().filter(|a| id_of(a) == Some(own)).for_each(|a| a.remote_id = Some(id.clone()));
                }
            }
        }
        take_ids(asked.iter_mut(), ids, &sent);
        let was = std::mem::take(&mut unsent.before);
        unsent.before = asked
            .into_iter()
            .filter_map(|a| match id_of(&a) {
                Some(id) if waits.contains(id) => was.iter().find(|w| id_of(w) == Some(id)).cloned(),
                Some(_) => Some(a),
                None => None,
            })
            .collect();
        if !later {
            unsent.moved.retain(|id| waits.contains(id));
            unsent.removed.clear();
            unsent.changed = waits;
            if unsent.changed.is_empty() {
                self.rules_unsent.remove(account);
            }
        }
        self.save_unsent_rules(account);
        sent
    }

    /// The server refused `change` (`why`): the account's rules are shown as it has them, not as it
    /// was asked to (shown so, they said the server ran what it didn't). `now` is its rules read
    /// again after the refusal, for some of the change may be done. Without them, what it had before
    /// the change. When the refusal names the rules it's about, those alone: the others that the
    /// server isn't known to have as asked stay so, and go again. With another change on its way,
    /// nothing is shown yet: that one's answer says. The names of the rules it asked for.
    pub(crate) fn rule_change_refused(&mut self, account: &str, change: u64, why: &str, now: Option<Vec<ForeignRule>>) -> Vec<String> {
        let asked = self.answered(account, change).map(|o| o.asked);
        let later = self.own_rules_out(account);
        let names: Vec<String> = asked.iter().flatten().map(|r| r.name.clone()).collect();
        if asked.is_none() && (later || !self.rules_unsent.contains_key(account)) {
            return names;
        }
        // An answer that came after its connection was said stopped: the rules are still as asked.
        let asked = asked.unwrap_or_else(|| self.server_rules_of(account));
        let before = self.rules_unsent.get_mut(account).map(|u| std::mem::take(&mut u.before)).unwrap_or_default();
        let read = now.is_some();
        let has = match now {
            Some(now) => self.rules_there(account, &before, &asked, &now),
            None => before.clone(),
        };
        if later {
            if let Some(unsent) = self.rules_unsent.get_mut(account) {
                unsent.before = has;
            }
        } else {
            let left = self.left_by_refusal(account, why, &before, &asked, &has, read);
            let mut shown: Vec<Rule> = has.iter().filter(|h| !id_of(h).is_some_and(|id| left.removed.contains(id))).cloned().collect();
            for a in asked.iter().filter(|a| id_of(a).is_some_and(|id| left.changed.contains(id))) {
                match shown.iter_mut().find(|h| id_of(h) == id_of(a)) {
                    Some(h) => *h = a.clone(),
                    None => shown.push(a.clone()),
                }
            }
            self.show_server_rules(account, shown);
            if left.changed.is_empty() && left.moved.is_empty() && left.removed.is_empty() {
                self.rules_unsent.remove(account);
            } else {
                self.rules_unsent.insert(account.to_string(), Unsent { before: has, ..left });
            }
        }
        self.save_unsent_rules(account);
        names
    }

    /// What is still to be sent of a change refused for the rules `why` names: the rest of it, less
    /// what the server is known to have done (`has`, when its rules were `read` again). Nothing when
    /// it names none.
    fn left_by_refusal(&self, account: &str, why: &str, before: &[Rule], asked: &[Rule], has: &[Rule], read: bool) -> Unsent {
        let Some(unsent) = self.rules_unsent.get(account) else { return Unsent::default() };
        if !before.iter().chain(asked).any(|r| names_rule(why, &r.name)) {
            return Unsent::default();
        }
        let named = |id: &str| before.iter().chain(asked).any(|r| id_of(r) == Some(id) && names_rule(why, &r.name));
        let there = |id: &str| has.iter().find(|h| id_of(h) == Some(id)).filter(|_| read);
        let undone = |id: &&String| {
            let a = asked.iter().find(|a| id_of(a) == Some(id.as_str()));
            !named(id) && a.is_some_and(|a| there(id).is_none_or(|h| self.does(account, h) != self.does(account, a)))
        };
        let changed: BTreeSet<String> = unsent.changed.iter().filter(undone).cloned().collect();
        let removed: BTreeSet<String> = unsent.removed.iter().filter(|id| !named(id) && (!read || there(id).is_some())).cloned().collect();
        // Where the server has them isn't read: it did nothing when anything else is still to do.
        let new_undone = asked.iter().any(|a| {
            id_of(a).is_none()
                && !names_rule(why, &a.name)
                && !has.iter().any(|h| id_of(h).is_some() && self.does(account, h) == self.does(account, a))
        });
        let whole = !read || new_undone || !changed.is_empty() || !removed.is_empty();
        let moved = unsent.moved.iter().filter(|id| whole && !named(id)).cloned().collect();
        Unsent { changed, moved, removed, ..Default::default() }
    }

    /// Quatrelle's rules as the server has them `now`: those it had `before`, with what they say
    /// now, less those it no longer has; and those of `asked` it made meanwhile, known by their
    /// name and all they do (one of the same name that does otherwise is someone else's).
    fn rules_there(&self, account: &str, before: &[Rule], asked: &[Rule], now: &[ForeignRule]) -> Vec<Rule> {
        let mut out: Vec<Rule> = Vec::with_capacity(before.len());
        for b in before {
            let Some((id, there)) = id_of(b).and_then(|id| Some((id, now.iter().find(|f| f.id == id)?))) else { continue };
            let known = there
                .rule
                .as_ref()
                .filter(|r| !r.actions.iter().any(|a| matches!(a, RuleAction::MoveTo(f) | RuleAction::CopyTo(f) if f.starts_with("id:"))));
            let Some(rule) = known else {
                // A part Quatrelle doesn't know: what it does can't be said better than before.
                out.push(Rule { name: there.name.clone(), enabled: there.enabled, ..b.clone() });
                continue;
            };
            let same = |r: &&Rule| self.does(account, r) == self.does(account, rule);
            let ours = Some(b).filter(same).or_else(|| asked.iter().find(|a| id_of(a) == Some(id)).filter(same));
            out.push(Rule {
                account: Some(account.to_string()),
                server: true,
                remote_id: Some(id.to_string()),
                priority: b.priority,
                refused: None,
                ..ours.unwrap_or(rule).clone()
            });
        }
        for a in asked.iter().filter(|a| id_of(a).is_none()) {
            let made = now.iter().find(|f| {
                !out.iter().any(|o| id_of(o) == Some(&f.id)) && f.rule.as_ref().is_some_and(|r| self.does(account, r) == self.does(account, a))
            });
            if let Some(f) = made {
                out.push(Rule { remote_id: Some(f.id.clone()), refused: None, ..a.clone() });
            }
        }
        out
    }

    /// All a rule says, as a server may write it back: its values in any order and any case
    /// (grommunio keeps a sender's in capitals), one list for each field, a folder by its path.
    fn does(&self, account: &str, r: &Rule) -> Does {
        let actions = r.actions.iter().map(|a| match a {
            RuleAction::MoveToRole(role) => {
                let path = self.account(account).and_then(|x| x.folder(*role)).map(|f| f.path.clone());
                format!("{:?}", path.map_or_else(|| a.clone(), RuleAction::MoveTo))
            }
            RuleAction::Forward(to) | RuleAction::ForwardAsAttachment(to) | RuleAction::Redirect(to) => {
                let to: BTreeSet<String> = to.iter().map(|t| t.trim().to_lowercase()).collect();
                format!("{:?} {to:?}", std::mem::discriminant(a))
            }
            a => format!("{a:?}"),
        });
        (r.name.trim().to_string(), r.enabled, r.stop, tests(&r.conditions), tests(&r.exceptions), actions.collect())
    }

    /// Show the account's rules on its server as it `has` them: each in the place it has here,
    /// one removed here or kept from the server back, one it no longer has gone. The rules that
    /// run on this computer alone stay as they are, and so do those the server never took
    /// ([`Session::server_rules_refused`] marks them refused).
    fn show_server_rules(&mut self, account: &str, has: Vec<Rule>) {
        let here: Vec<Rule> = std::mem::take(&mut self.rules);
        let ids_here: BTreeSet<String> =
            here.iter().filter(|r| r.account.as_deref() == Some(account)).filter_map(id_of).map(str::to_string).collect();
        let mut shown: BTreeSet<String> = BTreeSet::new();
        let mut rules = Vec::with_capacity(here.len().saturating_add(has.len()));
        for r in here {
            if r.account.as_deref() != Some(account) {
                rules.push(r);
                continue;
            }
            let there = match id_of(&r) {
                Some(id) => match has.iter().find(|h| id_of(h) == Some(id)) {
                    Some(h) => Some(h),
                    None => {
                        log::info!("rules: {account}'s server no longer has \"{}\"", r.name);
                        continue;
                    }
                },
                // Made by the change, or kept from the server by it: the one of its name.
                None => has.iter().find(|h| h.name == r.name && id_of(h).is_some_and(|id| !ids_here.contains(id))),
            };
            match there {
                Some(h) if id_of(h).is_some_and(|id| shown.insert(id.to_string())) => rules.push(h.clone()),
                _ => rules.push(r),
            }
        }
        // Those removed here: back, each after the one it came after.
        let mut after: Option<String> = None;
        for h in has {
            let id = id_of(&h).map(str::to_string);
            if id.as_ref().is_some_and(|id| shown.insert(id.clone())) {
                let mine = |r: &Rule| r.account.as_deref() == Some(account);
                let at = match &after {
                    Some(a) => rules.iter().position(|r| mine(r) && id_of(r) == Some(a)).map(|i| i.saturating_add(1)),
                    None => rules.iter().position(mine),
                };
                rules.insert(at.unwrap_or(rules.len()).min(rules.len()), h);
            }
            after = id;
        }
        log::info!("rules: {account}'s server refused the change, its rules are shown as it has them");
        self.rules = rules;
        self.save_rules();
    }

    /// The server no longer has these rules of Quatrelle's (deleted elsewhere): not what it has
    /// before a change any more.
    pub(crate) fn unsent_rules_gone(&mut self, account: &str, gone: &[String]) {
        let Some(unsent) = self.rules_unsent.get_mut(account) else { return };
        let was = unsent.before.len();
        unsent.before.retain(|r| !id_of(r).is_some_and(|id| gone.iter().any(|g| g == id)));
        if unsent.before.len() != was {
            self.save_unsent_rules(account);
        }
    }
}

/// All a rule says ([`Session::does`]): its name, whether it's on and stops the others, its
/// conditions, its exceptions, its actions.
type Does = (String, bool, bool, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>);

/// Tests as they read whatever their order and their case.
fn tests(all: &[Condition]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for c in all {
        let (field, values): (String, &[String]) = match c {
            Condition::Subject(v) => ("subject".into(), std::slice::from_ref(v)),
            Condition::From(v) => ("from".into(), std::slice::from_ref(v)),
            Condition::To(v) => ("to".into(), std::slice::from_ref(v)),
            Condition::SubjectAny(v) => ("subject".into(), v),
            Condition::FromAny(v) => ("from".into(), v),
            Condition::ToAny(v) => ("to".into(), v),
            Condition::Body(v) => ("body".into(), v),
            Condition::SubjectOrBody(v) => ("subject or body".into(), v),
            Condition::Header { name, any } => (format!("header {}", name.trim().to_lowercase()), any),
            other => {
                out.insert(format!("{other:?}"));
                continue;
            }
        };
        out.extend(values.iter().map(|v| format!("{field}:{}", v.trim().to_lowercase())));
    }
    out
}
