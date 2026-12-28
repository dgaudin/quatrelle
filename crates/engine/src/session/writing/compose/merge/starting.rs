// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge begun, from contacts chosen, from the people in a message's To or from a file's
//! rows; its fields put in the text, what's written where one is empty, one person's message
//! looked at; and the merge turned off, the message an ordinary one again.

use quatrelle_model::merge::{Rows, written};
use quatrelle_model::vcard::csv::NotAList;

use super::*;

/// The most bytes of what's written in place of the empty fields, all together: a draft keeps it
/// in a header ([`mime::DraftOptions`]).
const INSTEAD_MAX: usize = 4_000;

impl Merge {
    /// `text` written in place of the field `name` for whoever has nothing there (empty: nothing);
    /// `false`, and nothing changed, when it's too long with the others.
    pub fn write_instead(&mut self, name: &str, text: &str) -> bool {
        let text = merge::typed(text);
        let others: usize = self.instead.iter().filter(|(n, _)| *n != name).map(|(n, t)| n.len().saturating_add(t.len())).sum();
        if others.saturating_add(name.len()).saturating_add(text.len()) > INSTEAD_MAX {
            return false;
        }
        if text.is_empty() {
            self.instead.remove(name);
        } else {
            self.instead.insert(name.to_string(), text);
        }
        true
    }
}

impl Compose {
    /// The field `name` put in the text at character `at` (the end without one), or in the
    /// subject, in the look of what's there. Where the cursor goes: after it.
    pub fn put_field(&mut self, name: &str, at: Option<usize>, subject: bool) -> usize {
        let field = written(name);
        let n = if subject { &self.subject } else { &self.body }.chars().count();
        let at = at.unwrap_or(n).min(n);
        if subject {
            let byte = self.subject.char_indices().nth(at).map_or(self.subject.len(), |(b, _)| b);
            self.subject.insert_str(byte, &field);
        } else {
            crate::cmd::insert_text_at(self, at, &field);
        }
        at.saturating_add(field.chars().count())
    }
}

impl Session {
    fn merge_names(&self) -> merge::Names {
        self.merges.names.clone().unwrap_or_else(merge::names)
    }

    /// The message being written, to change its merge: not one being sent.
    fn merge_mut(&mut self) -> Result<(&mut Compose, bool), CmdError> {
        let c = self.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        if c.sending {
            return Err(CmdError::Disabled("the message is being sent".into()));
        }
        let on = c.merge.is_some();
        Ok((c, on))
    }

    /// The message being written becomes a mail merge: whoever is in To is written to, each on
    /// their own. Nothing for one that is already.
    pub fn start_merge(&mut self) -> CmdResult {
        let names = self.merge_names();
        let (c, on) = self.merge_mut()?;
        if c.mode.is_some() || c.quote.is_some() {
            return Err(CmdError::Params(refusals::ANSWER.into()));
        }
        if !on {
            c.merge = Some(Merge { names, ..Default::default() });
        }
        let id = c.id;
        Ok(serde_json::json!({ "compose": id, "people": self.merge_now().map_or(0, |n| n.list.people.len()) }))
    }

    /// A new message, a mail merge to the contacts `whos` name (their references, or uids they
    /// alone have), each once: a group's people, those kept here where it stands, else as it's
    /// sent (its server says who they are).
    pub fn merge_to_contacts(&mut self, whos: &[String]) -> CmdResult {
        if let Some(several) = self.several_named(whos) {
            return Err(self.no_contact(several));
        }
        let (mut to, mut without) = (Vec::new(), Vec::new());
        let mut gone = 0usize;
        let mut there: HashSet<String> = HashSet::new();
        let mut add = |to: &mut Vec<String>, name: &str, email: &str| {
            if there.insert(email.trim().to_lowercase()) {
                to.push(addr::Addressee::new(name, email.trim(), quatrelle_model::AddresseeKind::Unknown).text());
            }
        };
        let mut picked = std::collections::BTreeMap::new();
        for uid in whos {
            // Deleted since it was picked.
            let Some(p) = self.person_ref(uid) else {
                gone = gone.saturating_add(1);
                continue;
            };
            if !p.card.is_group() {
                let called = p.card.display();
                match p.card.emails.iter().map(|e| e.value.trim()).find(|e| quatrelle_model::vcard::plain_address(e)) {
                    Some(email) => {
                        add(&mut to, &quatrelle_model::vcard::member_name(&called, email), email);
                        picked.entry(email.to_lowercase()).or_insert_with(|| p.who());
                    }
                    None => without.push(called),
                }
                continue;
            }
            match self.opened_here(uid) {
                Some((people, bare)) => {
                    people.iter().for_each(|a| add(&mut to, &a.name, &a.email));
                    without.extend(bare);
                }
                None => to.extend(self.kept_group(uid).map(|g| g.who.text())),
            }
        }
        if to.is_empty() {
            return Err(CmdError::Failed(if without.is_empty() { refusals::NONE_CHOSEN } else { refusals::NO_ONE }.into()));
        }
        if to.len() > PEOPLE_MAX {
            return Err(CmdError::Failed(refusals::TOO_MANY.into()));
        }
        without.truncate(PEOPLE_MAX);
        let names = self.merge_names();
        let c = self.new_compose(None)?;
        c.to = format!("{}; ", to.join("; "));
        c.merge = Some(Merge { names, without, picked, ..Default::default() });
        let id = c.id;
        if gone > 0 {
            self.notice_with("{count} of the contacts picked aren't there any more: nobody writes to them", &[("count", &gone.to_string())], true);
        }
        Ok(serde_json::json!({ "compose": id, "people": self.merge_now().map_or(0, |n| n.list.people.len()) }))
    }

    /// The list of the mail merge being written is the file `name`'s, read from `bytes`: a row a
    /// person, whose columns are fields. A message that isn't one yet becomes one.
    pub fn take_merge_file(&mut self, name: &str, bytes: Vec<u8>) -> CmdResult {
        self.start_merge()?;
        let id = self.compose.as_ref().map(|c| c.id).unwrap_or_default();
        self.read_list(id, name.chars().take(200).collect(), bytes);
        if self.merge_reading(id) {
            return Ok(serde_json::json!({ "compose": id, "reading": true }));
        }
        // Read here at once: what went wrong is the command's.
        if let Some(why) = self.compose_mut(id).and_then(|c| c.merge.as_mut()).and_then(|m| m.problem.take()) {
            return Err(CmdError::Failed(why));
        }
        let now = self.merge_now();
        let columns = c_columns(self.compose.as_ref());
        Ok(serde_json::json!({ "compose": id, "people": now.map_or(0, |n| n.list.people.len()), "columns": columns }))
    }

    /// The list a file was read for: the message's people from now on, those in To set aside.
    pub(super) fn list_read(&mut self, compose: u64, rows: Result<Rows, NotAList>) {
        let Some(c) = self.compose_mut(compose).filter(|c| !c.sending) else { return };
        let Some(m) = c.merge.as_mut() else { return };
        match rows {
            Ok(rows) => {
                let left = rows.columns_left;
                if m.file.is_none() {
                    m.to_before = std::mem::take(&mut c.to);
                }
                m.without.clear();
                m.file = Some(Arc::new(rows));
                (m.file_gone, m.preview, m.problem) = (None, None, None);
                if left > 0 {
                    self.notice_with("{count} columns of the list past the 64th aren't fields", &[("count", &left.to_string())], true);
                }
            }
            Err(why) => m.problem = Some(not_a_list(why)),
        }
    }

    /// The addresses are in the column `name` of the file.
    pub fn merge_addresses_from(&mut self, name: &str) -> CmdResult {
        let (c, _) = self.merge_mut()?;
        let file = c.merge.as_mut().and_then(|m| m.file.as_mut()).ok_or_else(|| CmdError::Params("the mail merge has no file".into()))?;
        let at = file.columns.iter().position(|n| n == name).ok_or_else(|| CmdError::Params(format!("the list has no column `{name}`")))?;
        Arc::make_mut(file).take_addresses_from(at);
        Ok(serde_json::json!({ "people": self.merge_now().map_or(0, |n| n.list.people.len()) }))
    }

    /// The field `name` put in the text or the subject ([`Compose::put_field`]).
    pub fn insert_merge_field(&mut self, name: &str, at: Option<usize>, subject: bool) -> CmdResult {
        let now = self.merge_now().ok_or_else(|| CmdError::Disabled("the message isn't a mail merge".into()))?;
        if !now.list.fields.iter().any(|f| f.name == name) {
            return Err(CmdError::Params(format!("the mail merge has no field `{name}`")));
        }
        let (c, _) = self.merge_mut()?;
        Ok(serde_json::json!({ "at": c.put_field(name, at, subject) }))
    }

    /// What's written in place of the field `name` for whoever has nothing there (empty: nothing).
    pub fn merge_instead(&mut self, name: &str, text: &str) -> CmdResult {
        let (c, _) = self.merge_mut()?;
        let m = c.merge.as_mut().ok_or_else(|| CmdError::Disabled("the message isn't a mail merge".into()))?;
        if !m.write_instead(name, text) {
            return Err(CmdError::Params(refusals::INSTEAD_LONG.into()));
        }
        Ok(serde_json::json!({ "field": name }))
    }

    /// Show the message of person `n` of the list (`None`: the text being written again).
    pub fn preview_merge(&mut self, n: Option<usize>) -> CmdResult {
        let people = self.merge_now().ok_or_else(|| CmdError::Disabled("the message isn't a mail merge".into()))?.list.people.len();
        let n = n.map(|n| n.min(people.saturating_sub(1))).filter(|_| people > 0);
        let shown = n.and_then(|n| self.merged(n));
        if let Some(m) = self.compose.as_mut().and_then(|c| c.merge.as_mut()) {
            m.preview = n;
        }
        Ok(match (n, shown) {
            (Some(n), Some(c)) => serde_json::json!({ "person": n, "of": people, "to": c.to, "subject": c.subject, "body": c.bodies().0 }),
            _ => serde_json::json!({ "person": null, "of": people }),
        })
    }

    /// The message is an ordinary one again: its text as it was written, its fields by their
    /// names, and the people who were in To before a file took their place back there.
    pub fn stop_merge(&mut self) -> CmdResult {
        let (c, _) = self.merge_mut()?;
        let m = c.merge.take().ok_or_else(|| CmdError::Disabled("the message isn't a mail merge".into()))?;
        if m.file.is_some() {
            c.to = m.to_before;
        }
        c.error = None;
        let together = addr::split_entries(&c.to).len() > 1;
        if together {
            self.notice("The message is an ordinary one again: everyone in To sees who else is", false);
        }
        Ok(serde_json::json!({ "merge": false }))
    }
}

fn c_columns(c: Option<&Compose>) -> Vec<String> {
    c.and_then(|c| c.merge.as_ref()).and_then(|m| m.file.as_ref()).map(|f| f.columns.clone()).unwrap_or_default()
}

fn not_a_list(why: NotAList) -> String {
    match why {
        NotAList::TooBig => refusals::FILE_BIG.into(),
        NotAList::Spreadsheet => refusals::SPREADSHEET.into(),
        NotAList::Empty => refusals::FILE_EMPTY.into(),
        NotAList::NoAddress => refusals::FILE_NO_ADDRESS.into(),
        NotAList::TooMany(n) => refusals::with(refusals::FILE_LONG, n),
    }
}
