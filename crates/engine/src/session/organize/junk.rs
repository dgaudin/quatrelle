// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Junk Email lists: blocked senders, whose mail goes to Junk as it arrives, safe senders,
//! whose mail is taken back out of Junk (and whose pictures load), and safe recipients, the lists
//! whose mail is. An entry is an address or a whole domain (`@example.com`). And how much else
//! goes to Junk by itself ([`level`]).

use super::*;

mod level;
mod once;
pub use level::JunkLevel;
pub(in crate::session) use level::lenient_level;
pub(crate) use once::Arriving as JunkArriving;

/// The most entries a list keeps.
pub const JUNK_LIST_MAX: usize = 10_000;

/// The most recipients of a message looked at (it may name thousands).
const RECIPIENTS_READ: usize = 500;

/// Which list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JunkList {
    Blocked,
    Safe,
    /// Addresses mail is written to: a mailing list's.
    Recipients,
}

/// An entry as it's kept: a lower-case address, or `@domain`; `None` when it's neither.
pub fn junk_entry(raw: &str) -> Option<String> {
    let v = raw.trim().trim_matches(|c| c == '<' || c == '>').to_ascii_lowercase();
    if v.len() > 320 {
        return None;
    }
    match v.split_once('@') {
        Some(("", domain)) => is_domain(domain).then(|| format!("@{domain}")),
        Some((local, domain)) => {
            (!local.is_empty() && !local.contains(char::is_whitespace) && is_domain(domain) && quatrelle_model::addr::is_valid_email(&v)).then_some(v)
        }
        None => is_domain(&v).then(|| format!("@{v}")),
    }
}

/// The identifier in a `List-Id` (`Films <films.lists.example.org>`, RFC 2919 §3).
fn bare_list_id(list_id: &str) -> &str {
    let inside = list_id.rsplit_once('<').and_then(|(_, r)| r.split_once('>')).map(|(id, _)| id);
    inside.unwrap_or(list_id).trim()
}

/// Whether an address is that of the list: its identifier is the address with a dot for the `@`.
fn is_address_of_list(email: &str, list_id: &str) -> bool {
    email.split_once('@').is_some_and(|(local, domain)| format!("{local}.{domain}").eq_ignore_ascii_case(bare_list_id(list_id)))
}

/// Whether an address has the list's name: its identifier is of another domain (`lists.` added).
fn is_named_as_list(email: &str, list_id: &str) -> bool {
    let name = bare_list_id(list_id).split_once('.').map(|(name, _)| name).filter(|n| !n.is_empty());
    name.is_some_and(|n| email.split_once('@').is_some_and(|(local, _)| local.eq_ignore_ascii_case(n)))
}

/// `example.com`, `mail.example.co.uk`: dotted labels of letters, digits and hyphens.
fn is_domain(d: &str) -> bool {
    let labels: Vec<&str> = d.split('.').collect();
    labels.len() >= 2
        && d.len() <= 253
        && labels.iter().all(|l| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// Whether an address is on a list: the address itself, or its domain.
pub fn junk_listed(list: &BTreeSet<String>, email: &str) -> bool {
    if list.is_empty() {
        return false;
    }
    let email = email.trim().to_ascii_lowercase();
    let Some((_, domain)) = email.rsplit_once('@') else { return false };
    !domain.is_empty() && (list.contains(&email) || list.contains(&format!("@{domain}")))
}

impl Session {
    fn junk_list_mut(&mut self, which: JunkList) -> &mut BTreeSet<String> {
        match which {
            JunkList::Blocked => &mut self.prefs.blocked_senders,
            JunkList::Safe => &mut self.prefs.safe_senders,
            JunkList::Recipients => &mut self.prefs.safe_recipients,
        }
    }

    /// Put an entry on a list (off the other one), or take it off. The entry as it's kept.
    pub fn set_junk_entry(&mut self, which: JunkList, raw: &str, on: bool) -> Result<String, CmdError> {
        let entry = junk_entry(raw).ok_or_else(|| CmdError::Params(format!("`{}` is not an address or a domain", raw.trim())))?;
        if on {
            // A sender is on one list or the other; a recipient's is apart.
            match which {
                JunkList::Blocked => self.prefs.safe_senders.remove(&entry),
                JunkList::Safe => self.prefs.blocked_senders.remove(&entry),
                JunkList::Recipients => false,
            };
            let list = self.junk_list_mut(which);
            if list.len() >= JUNK_LIST_MAX && !list.contains(&entry) {
                return Err(CmdError::Failed(format!("the list is full ({JUNK_LIST_MAX} entries)")));
            }
            list.insert(entry.clone());
        } else {
            self.junk_list_mut(which).remove(&entry);
        }
        Ok(entry)
    }

    /// Whether mail from this address goes to Junk: blocked, and not also safe.
    pub fn sender_blocked(&self, email: &str) -> bool {
        junk_listed(&self.prefs.blocked_senders, email) && !junk_listed(&self.prefs.safe_senders, email)
    }

    pub fn sender_safe(&self, email: &str) -> bool {
        junk_listed(&self.prefs.safe_senders, email)
    }

    /// Whether mail was written to an address on the safe recipients' list.
    pub fn sent_to_safe(&self, m: &Summary) -> bool {
        !self.prefs.safe_recipients.is_empty()
            && m.to.iter().chain(&m.cc).take(RECIPIENTS_READ).any(|a| junk_listed(&self.prefs.safe_recipients, &a.email))
    }

    /// The mailing lists the selection came through, by the addresses it was written to: for each
    /// message, the one its `List-Id` is of, else the first that isn't the user's (a colleague's, as
    /// well: the window names them before they're made safe).
    pub fn lists_of_selection(&self) -> Vec<String> {
        self.lists_written_to(&self.selected().iter().map(|m| Summary::clone(m)).collect::<Vec<_>>())
    }

    fn lists_written_to(&self, sel: &[Summary]) -> Vec<String> {
        let mine = self.my_addresses();
        let mut found: Vec<String> = Vec::new();
        for m in sel {
            let own = self.own_addresses_of(&m.key.account);
            let to: Vec<String> =
                m.to.iter()
                    .chain(&m.cc)
                    .take(RECIPIENTS_READ)
                    .map(|a| a.email.trim().to_ascii_lowercase())
                    .filter(|e| !e.is_empty() && !mine.contains(e) && !own.contains(e))
                    .collect();
            let of = |f: fn(&str, &str) -> bool| to.iter().find(|e| f(e, &m.list_id));
            let one = of(is_address_of_list).or_else(|| of(is_named_as_list)).or(to.first());
            if let Some(e) = one.and_then(|e| junk_entry(e)).filter(|e| !found.contains(e)) {
                found.push(e);
            }
        }
        found
    }

    /// The selection's mailing lists made safe recipients, as Outlook's Junk menu: their mail is
    /// never junk, and comes out of Junk Email.
    /// `only`: of those, the ones the user was asked about.
    pub fn trust_lists_of_selection(&mut self, only: Option<&[String]>) -> CmdResult {
        let sel: Vec<Summary> = self.selected().iter().map(|m| Summary::clone(m)).collect();
        if sel.is_empty() {
            return Err(CmdError::Disabled("no message selected".into()));
        }
        let mut lists = self.lists_written_to(&sel);
        lists.retain(|l| only.is_none_or(|o| o.contains(l)));
        let Some(one) = lists.first().cloned() else {
            return Err(CmdError::Failed("the selected mail was written to you alone: there's no mailing list to add".into()));
        };
        for l in &lists {
            self.set_junk_entry(JunkList::Recipients, l, true)?;
        }
        if lists.len() == 1 {
            self.notice_with("Mail sent to {list} is never treated as junk", &[("list", one.as_str())], false);
        } else {
            let n = lists.len().to_string();
            self.notice_with("Mail sent to {n} lists is never treated as junk", &[("n", n.as_str())], false);
        }
        let in_junk = sel.iter().all(|m| self.folder(&m.key.account, &m.key.folder).is_some_and(|f| f.role == FolderRole::Junk));
        let moved = if in_junk { self.move_selection(MoveTarget::Role(FolderRole::Inbox)).ok() } else { None };
        Ok(serde_json::json!({ "added": lists, "moved": moved.and_then(|v| v.get("moved").cloned()) }))
    }

    /// The selection's senders put on a list (`domain`: their domains), as Outlook's Junk menu.
    pub fn junk_list_selection(&mut self, which: JunkList, domain: bool) -> CmdResult {
        let sel = self.selected();
        if sel.is_empty() {
            return Err(CmdError::Disabled("no message selected".into()));
        }
        // Blocking a sender sends the mail to Junk, which the online archive doesn't allow.
        if which == JunkList::Blocked {
            self.refuse_archive_selection()?;
        }
        let mut added = Vec::new();
        for m in &sel {
            let email = m.from.email.trim().to_ascii_lowercase();
            let raw = if domain { email.rsplit_once('@').map(|(_, d)| d.to_string()).unwrap_or_default() } else { email };
            if let Ok(e) = self.set_junk_entry(which, &raw, true)
                && !added.contains(&e)
            {
                added.push(e);
            }
        }
        if added.is_empty() {
            return Err(CmdError::Failed("the selected mail has no sender address to add".into()));
        }
        let (one, n) = (added.first().cloned().unwrap_or_default(), added.len().to_string());
        let values = [("sender", one.as_str()), ("n", n.as_str())];
        let moved = match which {
            JunkList::Blocked => {
                if added.len() == 1 {
                    self.notice_with("Mail from {sender} now goes to Junk Email", &values, false);
                } else {
                    self.notice_with("Mail from {n} senders now goes to Junk Email", &values, false);
                }
                self.move_selection(MoveTarget::Role(FolderRole::Junk)).ok()
            }
            JunkList::Safe => {
                if added.len() == 1 {
                    self.notice_with("Mail from {sender} is never treated as junk", &values, false);
                } else {
                    self.notice_with("Mail from {n} senders is never treated as junk", &values, false);
                }
                // Out of Junk, as Outlook does when the sender is trusted from there.
                let in_junk = sel.iter().all(|m| self.folder(&m.key.account, &m.key.folder).is_some_and(|f| f.role == FolderRole::Junk));
                if in_junk { self.move_selection(MoveTarget::Role(FolderRole::Inbox)).ok() } else { None }
            }
            JunkList::Recipients => None,
        };
        Ok(serde_json::json!({ "added": added, "moved": moved.and_then(|v| v.get("moved").cloned()) }))
    }

    /// Mail just arrived from blocked senders goes to Junk, and in an Inbox (`inbox`) what the level
    /// chosen takes for junk ([`JunkLevel`]); returns those keys.
    pub(in crate::session) fn block_arrived(&mut self, msgs: &[Summary], inbox: bool) -> Vec<MessageKey> {
        let level = inbox && self.junk_level_ready(msgs);
        if self.prefs.blocked_senders.is_empty() && !level {
            return Vec::new();
        }
        let mut gone = Vec::new();
        for m in msgs {
            if (self.sender_blocked(&m.from.email) || level && self.junk_by_level(m)) && self.file_in_junk(m) {
                gone.push(m.key.clone());
            }
        }
        if let Some(account) = gone.first().map(|k| k.account.clone()) {
            self.note_junk(&account, msgs.iter().filter(|m| gone.contains(&m.key)));
        }
        gone
    }

    /// Mail just arrived in Junk from safe senders, or sent to safe recipients by someone who isn't
    /// blocked, goes back to the Inbox.
    pub(in crate::session) fn rescue_arrived(&mut self, msgs: &[Summary]) {
        for m in msgs {
            if !self.sender_safe(&m.from.email) && (!self.sent_to_safe(m) || self.sender_blocked(&m.from.email)) {
                continue;
            }
            let a = m.key.account.clone();
            if let Some(inbox) = self.account(&a).and_then(|x| x.folder(FolderRole::Inbox)).map(|f| f.path.clone())
                && inbox != m.key.folder
            {
                self.apply_op(&a, Op::Move { keys: vec![m.key.clone()], to: inbox });
            }
        }
    }
}
