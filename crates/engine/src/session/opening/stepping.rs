// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: to the next unread message, and from folder to folder as the folder pane shows
//! them, and the message read scrolled, for keys of the user's own (issue #414).

use super::*;

/// A row of [`Session::rows`] with unread mail: a message's (a conversation's).
fn has_unread(row: Option<&Row>) -> bool {
    matches!(row, Some(Row::Message { unread, .. }) if *unread > 0)
}

/// What comes after place `at` of `len` (before it, when `back`), going round past the end and
/// stopping short of `at`. From nowhere, all of them.
fn round(at: Option<usize>, len: usize, back: bool) -> Box<dyn Iterator<Item = usize>> {
    match (at, back) {
        (None, false) => Box::new(0..len),
        (None, true) => Box::new((0..len).rev()),
        (Some(at), false) => Box::new((at.saturating_add(1)..len).chain(0..at.min(len))),
        (Some(at), true) => Box::new((0..at.min(len)).rev().chain((at.saturating_add(1)..len).rev())),
    }
}

impl Session {
    /// The next unread message down the list (up it, when `back`), read; past the end, from the
    /// other end again. One under a folded heading shows that heading's mail. With `folders`,
    /// once the list has none, the next folder with unread mail opens on its first.
    pub fn step_unread(&mut self, back: bool, folders: bool) -> CmdResult {
        if let Some(key) = self.unread_in_list(back) {
            self.open_message(&key);
            return Ok(serde_json::json!({"key": key.to_id()}));
        }
        let Some(next) = self.unread_folder(back).filter(|_| folders) else {
            return Ok(serde_json::json!({"key": null}));
        };
        let view = serde_json::json!({"account": next.0, "folder": next.1});
        self.open_view(View::Folder { account: next.0, folder: next.1 });
        let mut key = self.unread_in_list(back);
        // All of it on the other of Focused and Other.
        if key.is_none() && self.focus_split() {
            self.focus_other = !self.focus_other;
            self.refresh_list();
            key = self.unread_in_list(back);
        }
        if let Some(key) = &key {
            self.open_message(key);
        }
        Ok(serde_json::json!({"key": key.map(|k| k.to_id()), "opened": view}))
    }

    /// The message in the reading pane scrolled, which the window does as it next draws it.
    pub(crate) fn scroll_reading(&mut self, down: bool, v: &serde_json::Value) -> CmdResult {
        let page = v.get("page").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let Some(r) = &self.reading else { return Err(CmdError::Disabled("open a message first".into())) };
        let by = if down { 1 } else { -1 };
        // With what's asked already and not drawn yet: two presses in a frame are two.
        let (steps, pages) = self.reading_scroll.take().filter(|(k, ..)| *k == r.key).map_or((0, 0), |(_, steps, pages)| (steps, pages));
        self.reading_scroll =
            Some(if page { (r.key.clone(), steps, pages.saturating_add(by)) } else { (r.key.clone(), steps.saturating_add(by), pages) });
        Ok(serde_json::json!({"down": down, "page": page}))
    }

    /// The unread message [`Session::step_unread`] goes to in the list shown.
    fn unread_in_list(&mut self, back: bool) -> Option<MessageKey> {
        let at = self.focus.as_ref().and_then(|k| self.row_index_of(k));
        // The rest of the conversation the focus is in first, then the other rows.
        if let (Some(r), Some(focus)) = (at, self.focus.clone())
            && let Some(key) = self.unread_of_row(r, back, Some(&focus))
        {
            return Some(key);
        }
        let len = self.rows().len();
        // The headings with unread mail under them, found once: unfolding each folded heading in
        // turn built the rows twice for each one passed.
        let mut with_unread: Option<std::collections::HashSet<String>> = None;
        for r in round(at, len, back) {
            match self.rows().get(r) {
                Some(Row::Message { unread, .. }) if *unread > 0 => return self.unread_of_row(r, back, None),
                // A heading folded away: its mail shows when it has unread, then one is read.
                Some(row) => {
                    if let Some(heading) = heading_text(row).filter(|h| self.folded.has(h)).map(str::to_string) {
                        if !with_unread.get_or_insert_with(|| self.headings_with_unread()).contains(&heading) {
                            continue;
                        }
                        self.folded.set(&heading, false);
                        self.rebuild_rows();
                        if let Some(key) = self.unread_under(&heading, back) {
                            return Some(key);
                        }
                        self.folded.set(&heading, true);
                        self.rebuild_rows();
                    }
                }
                None => {}
            }
        }
        None
    }

    /// The headings of the list with unread mail under them, folded or not: from the rows built
    /// once with every heading open, the rows shown left as they are.
    fn headings_with_unread(&mut self) -> std::collections::HashSet<String> {
        let folded = std::mem::take(&mut self.folded);
        let (rows, ..) = self.build_rows();
        self.folded = folded;
        let mut out = std::collections::HashSet::new();
        let mut under: Option<&str> = None;
        for row in &rows {
            match row {
                Row::Message { unread, .. } if *unread > 0 => {
                    if let Some(h) = under {
                        out.insert(h.to_string());
                    }
                }
                Row::Message { .. } => {}
                heading => under = heading_text(heading),
            }
        }
        out
    }

    /// The first unread message under the heading `heading` (the last, when `back`), now that its
    /// mail is shown.
    fn unread_under(&mut self, heading: &str, back: bool) -> Option<MessageKey> {
        let at = self.rows().iter().position(|row| heading_text(row) == Some(heading))?;
        let under = |r: usize| matches!(self.rows().get(r), Some(Row::Message { .. }));
        let rows: Vec<usize> = (at + 1..self.rows().len()).take_while(|r| under(*r)).filter(|r| has_unread(self.rows().get(*r))).collect();
        let r = if back { rows.last().copied()? } else { rows.first().copied()? };
        self.unread_of_row(r, back, None)
    }

    /// An unread message of row `r`: of a conversation, the oldest (the newest, when `back`),
    /// or the next one after `from`.
    fn unread_of_row(&self, r: usize, back: bool, from: Option<&MessageKey>) -> Option<MessageKey> {
        let Some(Row::Message { index, .. }) = self.rows().get(r) else { return None };
        let mut members: Vec<usize> = match self.thread_at(*index).filter(|_| self.prefs.conversations) {
            Some(t) => t.messages.clone(),
            None => vec![*index],
        };
        members.sort_by_key(|&i| self.list.get(i).map(|m| (m.received_at(), i)));
        if back {
            members.reverse();
        }
        let after = from.map_or(0, |k| members.iter().position(|&i| self.list.get(i).is_some_and(|m| m.key == *k)).map_or(members.len(), |p| p + 1));
        members.into_iter().skip(after).filter_map(|i| self.list.get(i)).find(|m| !m.flags.seen).map(|m| m.key.clone())
    }

    /// The next folder with unread mail that counts as new (not Sent, Drafts, Archive, Junk or
    /// Deleted Items), in the folder pane's order, those collapsed away too.
    fn unread_folder(&self, back: bool) -> Option<(String, String)> {
        let tree = self.pane_tree();
        let at = self.place_in(&tree);
        let new = |f: &Folder| f.selectable && f.unread > 0 && matches!(f.look(), FolderRole::Inbox | FolderRole::Other);
        let i = round(at, tree.len(), back).find(|i| tree.get(*i).is_some_and(|(f, _)| new(f)))?;
        tree.get(i).map(|(f, _)| (f.account.clone(), f.path.clone()))
    }

    /// Every mailbox's folders in the order the folder pane has them, and whether each is shown
    /// there (its account or shared mailbox, or a folder it's in, isn't collapsed).
    pub(crate) fn pane_tree(&self) -> Vec<(&Folder, bool)> {
        let mut out = Vec::new();
        for sec in self.pane_sections() {
            let Some(a) = self.account(&sec.account) else { continue };
            let id = &a.config.id;
            let collapsed = |path: &str| self.prefs.collapsed.contains(&format!("folder:{id}/{path}"));
            let shown = |f: &Folder| !f.ancestors().any(&collapsed);
            match sec.mailbox.as_ref().and_then(|top| a.folders.iter().find(|f| f.path == *top)) {
                Some(top) => {
                    let open = !collapsed(&top.path);
                    out.extend(a.folders.iter().filter(|f| f.mailbox == top.mailbox && f.depth() > 0).map(|f| (f, open && shown(f))));
                }
                None => {
                    let open = !self.prefs.collapsed.contains(&format!("account:{id}"));
                    out.extend(a.folders.iter().filter(|f| f.mailbox.is_none()).map(|f| (f, open && shown(f))));
                }
            }
        }
        out
    }

    /// Where the folder open is among `tree`.
    fn place_in(&self, tree: &[(&Folder, bool)]) -> Option<usize> {
        let View::Folder { account, folder } = &self.view else { return None };
        tree.iter().position(|(f, _)| f.account == *account && f.path == *folder)
    }

    /// The folder after the one open in the folder pane (before it, when `back`), opened: one
    /// shown there. At the end it stays; from All Inboxes and the like, the first.
    pub fn step_folder(&mut self, back: bool) -> CmdResult {
        let tree = self.pane_tree();
        let at = self.place_in(&tree);
        let there = |i: &usize| tree.get(*i).is_some_and(|(f, shown)| *shown && f.selectable);
        let to = match (at, back) {
            (Some(at), true) => (0..at).rev().find(there),
            (None, true) => None,
            (at, false) => (at.map_or(0, |at| at.saturating_add(1))..tree.len()).find(there),
        };
        let Some((account, folder)) = to.and_then(|i| tree.get(i)).map(|(f, _)| (f.account.clone(), f.path.clone())) else {
            return Ok(serde_json::json!({"folder": null}));
        };
        let said = serde_json::json!({"account": account, "folder": folder});
        self.open_view(View::Folder { account, folder });
        Ok(said)
    }

    /// The key the folder pane collapses for the folder open: the collapsed folder it's hidden
    /// in, else its own when it has folders in it.
    pub(crate) fn fold_of_open_folder(&self) -> Option<String> {
        let View::Folder { account, folder } = &self.view else { return None };
        let f = self.folder(account, folder)?;
        let key = |path: &str| format!("folder:{account}/{path}");
        if let Some(up) = f.ancestors().map(key).find(|k| self.prefs.collapsed.contains(k)) {
            return Some(up);
        }
        let parent = self.account(account)?.folders.iter().any(|x| x.ancestors().any(|up| up == f.path));
        parent.then(|| key(&f.path))
    }
}
