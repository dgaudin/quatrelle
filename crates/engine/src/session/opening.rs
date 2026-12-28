// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: opening and selecting mail.

use super::*;

mod senders;
pub use senders::SenderMarks;
pub(crate) use senders::Senders;
mod acted;
mod docs;
mod held;
mod loose;
mod named;
mod prepare;
mod reports;
mod selecting;
mod source;
mod start;
mod stepping;
mod told;
mod tracking;
mod windows;
pub(crate) use acted::GrownRow;
pub use held::{HELD_SOURCE_MAX, HeldSource, NOT_DOWNLOADED, STILL_DOWNLOADING};
pub use loose::{Loose, MAX_LOOSE, attached_key};
pub(crate) use named::Chosen;
pub(crate) use prepare::BodyLane;
pub use prepare::{BodyWork, PreparedBody};
pub use reports::AboutSent;
pub use selecting::Toward;
#[cfg(test)]
pub(crate) use source::source_lines;
pub use source::{SOURCE_SHOWN, SourceView};
pub use told::{TOLD_HAS_NO_TRASH, TOLD_IN_TRASH, TOLD_IS_GONE, Told};
pub(crate) use tracking::Tracks;
pub use tracking::{Aside, AsideWhat, Said, TrackWork, Tracked, Tracking, TracksRead};
pub(crate) use windows::OwnWindows;
pub use windows::WindowScope;

impl Session {
    /// A message file read by the network layer, to show as `file.open` shows one.
    pub(crate) fn message_file_read(&mut self, path: &str, raw: Result<Vec<u8>, String>) {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        self.opened_file = Some(match raw {
            Ok(raw) => crate::cmd::message_preview(self, &name, &raw),
            Err(e) => Err(CmdError::Failed(format!("{name} can't be read as a message: {e}"))),
        });
    }

    /// What drops of message files on folders did, since last asked.
    pub fn take_filed(&mut self) -> Vec<Filed> {
        std::mem::take(&mut self.filed)
    }

    pub fn open_view(&mut self, view: View) {
        // A reply written in the reading pane is set aside (in Drafts) for the folder.
        self.set_compose_aside(None);
        // Older mail read on the server belongs to the folder it was read for.
        if !matches!((&view, &self.older), (View::Folder { account, folder }, Some((a, f, ..))) if a == account && f == folder) {
            self.older = None;
        }
        // A folder not kept on this computer (a public folder, a shared mailbox's when they
        // aren't kept) is read from the server when it's opened, as in Outlook: its newest few
        // hundred come in, and the list fills as they do.
        if let View::Folder { account, folder } = &view
            && self.read_on_server(account, folder)
        {
            self.jobs.push(Job::SyncFolder { account: account.clone(), folder: folder.clone() });
        }
        self.set_view(view);
        self.note_last_view();
        self.filter_keep = None;
        self.search = None;
        self.stop_server_search();
        self.search_pending = false;
        self.index = None;
        self.summary_index = None;
        self.selection.clear();
        self.focus = None;
        self.anchor = None;
        self.reading = None;
        self.forget_elsewhere();
        self.leave_reading(None);
        self.refresh_list();
    }

    /// Mark a message read (when it's there and isn't yet).
    pub(super) fn mark_seen(&mut self, key: &MessageKey) {
        if key.folder != OUTBOX && self.summary(key).is_some_and(|m| !m.flags.seen) {
            self.apply_op(&key.account.clone(), Op::SetFlag { keys: vec![key.clone()], flag: Flag::Seen, on: true, all: false });
        }
    }

    /// The reading pane moves on from what it showed (to `next`, or to nothing): one waiting for
    /// that is marked read now, and one waiting for its time no longer is.
    pub(super) fn leave_reading(&mut self, next: Option<&MessageKey>) {
        if self.read_due.as_ref().is_some_and(|(k, _)| Some(k) != next) {
            self.read_due = None;
        }
        if let Some(prev) = self.read_on_leave.take() {
            if Some(&prev) == next {
                self.read_on_leave = Some(prev);
            } else {
                self.mark_seen(&prev);
            }
        }
    }

    /// Seconds until the message waiting in the reading pane is marked read, while one is: the
    /// window wakes then (issue #304), not at its next look.
    pub fn read_due_in(&self) -> Option<u64> {
        let (_, at) = self.read_due.as_ref()?;
        Some(u64::try_from(at.saturating_sub(self.clock.now)).unwrap_or(0))
    }

    /// A message waiting in the reading pane for its time to be marked read, once it's come.
    pub(crate) fn read_when_due(&mut self) {
        let Some((key, at)) = self.read_due.clone() else { return };
        if self.clock.now >= at {
            self.read_due = None;
            if self.reading.as_ref().is_some_and(|r| r.key == key) {
                self.mark_seen(&key);
            }
        }
    }

    /// How many times a message was shown in the reading pane (each one read from the cache and
    /// parsed): a held arrow key is one per frame, whatever the key repeat rate.
    pub fn messages_shown(&self) -> u64 {
        self.shown
    }

    /// Select one message and show it in the reading pane (marked read as the options say).
    pub fn open_message(&mut self, key: &MessageKey) {
        self.show_message(key, true);
    }

    /// Show a message where it is (issue #273: its new-mail notification clicked): its folder
    /// open unless the list shows it already (a unified Inbox, a search), the Focused or Other tab
    /// that has it, a filter hiding it lifted, and it selected and shown. One no longer there
    /// (moved, deleted) is said.
    pub fn reveal_message(&mut self, key: &MessageKey) -> CmdResult {
        let gone = || CmdError::Failed("that message isn't there any more".into());
        if self.index_of(key).is_none() {
            if self.folder(&key.account, &key.folder).is_none() {
                return Err(gone());
            }
            self.open_view(View::Folder { account: key.account.clone(), folder: key.folder.clone() });
        }
        if self.index_of(key).is_none() && self.focus_split() {
            self.focus_other = !self.focus_other;
            self.refresh_list();
        }
        if self.index_of(key).is_none() && self.filter != ListFilter::All {
            self.filter = ListFilter::All;
            self.refresh_list();
        }
        if self.index_of(key).is_none() {
            return Err(gone());
        }
        self.open_message(key);
        Ok(serde_json::json!({"key": key.to_id()}))
    }

    /// Open a message wherever it's kept: one from another folder (a To-Do List row, a reminder)
    /// takes the view to that folder first, so the reading pane and the list agree. One shown in
    /// the conversation open is read there, its list as it is.
    pub fn open_any(&mut self, key: &MessageKey) {
        if self.index_of(key).is_none()
            && !self.is_elsewhere(key)
            && self.window_unlisted(key).is_none()
            && self.folder(&key.account, &key.folder).is_some()
        {
            self.open_view(View::Folder { account: key.account.clone(), folder: key.folder.clone() });
        }
        self.open_message(key);
    }

    /// Select one message and show it; `mark`: as the reading options say (else left as it is).
    pub(super) fn show_message(&mut self, key: &MessageKey, mark: bool) {
        self.shown = self.shown.wrapping_add(1);
        // A reply written in the reading pane is set aside (in Drafts) for another message, and
        // one set aside for this message comes back.
        self.set_compose_aside(Some(key));
        self.take_up(key);
        self.look_elsewhere(key, false);
        // One of the conversation in another folder: its message in the list stays there, kept
        // under the filter as it is.
        let kept_before = if self.is_elsewhere(key) { None } else { self.filter_keep.replace(key.clone()).filter(|k| k != key) };
        self.leave_reading(Some(key));
        (self.chosen_alone, self.row_grown) = (None, None);
        self.rows_grown.clear();
        self.selection = vec![key.clone()];
        self.focus = Some(key.clone());
        self.anchor = Some(key.clone());
        let thread = self.thread_of(key);
        // Not kept here and open already (shown again, or in a window): its source stays held.
        let held = self.held_source(key).cloned();
        self.reading = Some(Reading { key: key.clone(), parsed: None, error: None, thread, warning: None, security: None, text_first: false, held });
        self.ask_archive_tag(key);
        if self.body.defer {
            // Read and parsed on another thread: the pane waits for it.
            self.defer_read(key);
        } else {
            match self.cached_source(key) {
                Some(raw) => self.show_body(key, &raw),
                None => self.jobs.push(self.fetch_job(key)),
            }
        }
        let unread = key.folder != OUTBOX && self.summary(key).is_some_and(|m| !m.flags.seen);
        // With the reading pane off, a chosen message isn't shown at all: only opening it in its
        // own window reads it (#146, mail passed over with the arrow keys was marked read).
        let shown = self.prefs.reading_pane != ReadingPane::Off;
        // Nor in a folder chosen to keep its mail unread there (#203).
        let kept = self.unread_folder_of(&key.account, &key.folder).is_some();
        if mark && unread && shown && self.prefs.mark_read_on_open && !kept {
            match (self.prefs.read_in_pane, self.prefs.read_after_secs) {
                (ReadInPane::Shown, 0) => self.mark_seen(key),
                (ReadInPane::Shown, secs) => self.read_due = Some((key.clone(), self.clock.now.saturating_add(i64::from(secs.min(3600))))),
                (ReadInPane::Left, _) => self.read_on_leave = Some(key.clone()),
            }
        }
        // The one kept under the filter while it was read goes, now that another is: marked read
        // as it was left, it stayed under Unread (from upstream aaed8d6).
        if let Some(prev) = kept_before.filter(|k| self.summary(k).is_some_and(|m| !self.filter_keeps(self.filter, m))) {
            self.drop_from_list(&prev);
        }
    }

    /// Open a message in its own window (it stays open while the list changes). Already open:
    /// nothing changes. At most [`MAX_WINDOWS`]; the oldest closes first.
    pub fn pop_out(&mut self, key: &MessageKey) -> CmdResult {
        if !self.windows.iter().any(|w| &w.key == key) {
            if self.windows.len() >= MAX_WINDOWS {
                let oldest = self.windows.remove(0);
                self.window_closed(&oldest.key);
            }
            let w = self.window_reading(key);
            self.windows.push(w);
            // Its subject changed here, waiting for the server or over the one protected inside.
            self.show_subject_waiting(key);
            // Opened on its own (a double-click): read, whatever the reading pane does.
            self.mark_seen(key);
            self.window_opened(key);
        }
        Ok(serde_json::json!({"key": key.to_id(), "windows": self.windows.len()}))
    }

    /// Message `key` as its window shows it: read from the cache, or asked for.
    pub(crate) fn window_reading(&mut self, key: &MessageKey) -> Reading {
        let cached = self.cached_source(key);
        // Not kept here and shown in the reading pane: the window holds its source too.
        let held = self.held_source(key).cloned();
        let mut w =
            Reading { key: key.clone(), parsed: None, error: None, thread: Vec::new(), warning: None, security: None, text_first: false, held };
        match cached {
            Some(raw) => {
                let (shown, security) = self.unwrap(key, &raw);
                w.parsed = self.parse_for_reading(key, &shown);
                w.error = w.parsed.is_none().then(|| "this message could not be read".to_string());
                w.warning = w.parsed.as_ref().and_then(|p| self.message_warning(key, p));
                w.security = security;
                self.look_for_reported(key, &shown);
                self.look_for_tracking(key, &shown);
                self.look_whose(key, &shown, w.parsed.as_deref());
            }
            None => self.jobs.push(self.fetch_job(key)),
        }
        w
    }

    /// The message `by` rows from `key` in the list, in the order it shows them: where the window
    /// showing `key` goes on to (issue #391). `None` past either end, or for a message not in the
    /// list.
    pub fn window_neighbour(&self, key: &MessageKey, by: i64) -> Option<MessageKey> {
        let at = i64::try_from(self.msg_row_of(key)?).ok()?;
        let to = usize::try_from(at.checked_add(by)?).ok()?;
        self.row_key(to).filter(|k| *k != key).cloned()
    }

    /// The window showing `key` shows the message `by` rows from it in the list instead
    /// ([`Session::window_neighbour`]), read as a message opened in its window is; one open in
    /// another window already is shown here, that window closed.
    pub fn step_window(&mut self, key: &MessageKey, by: i64) -> CmdResult {
        let at = self.windows.iter().position(|w| &w.key == key).ok_or_else(|| CmdError::Params(format!("`{}` is not open", key.to_id())))?;
        let to = self.window_neighbour(key, by).ok_or_else(|| CmdError::Disabled("there's no message there in the list".into()))?;
        let w = self.window_reading(&to);
        let at = match self.windows.iter().position(|w| w.key == to) {
            Some(other) => {
                let removed = self.windows.remove(other);
                self.window_closed(&removed.key);
                if other < at { at.saturating_sub(1) } else { at }
            }
            None => at,
        };
        let old = self.windows.get(at).map(|w| w.key.clone());
        if let Some(slot) = self.windows.get_mut(at) {
            *slot = w;
        }
        if let Some(old) = old {
            self.window_stepped(&old, &to);
        }
        self.mark_seen(&to);
        Ok(serde_json::json!({"key": to.to_id()}))
    }

    /// How a message not on this computer is brought: kept as it comes, its text ahead when it's
    /// a big one, or, older than what's kept, read on the server for showing only.
    pub(super) fn fetch_job(&self, key: &MessageKey) -> Job {
        if self.is_older(key) {
            Job::ReadOnline { key: key.clone() }
        } else if self.text_first_wanted(key) {
            Job::FetchTextFirst { key: key.clone() }
        } else {
            Job::FetchBody { key: key.clone() }
        }
    }

    /// Whether a message is worth showing as its text before the whole of it: one with files, on
    /// Exchange from [`TEXT_FIRST_OVER`] on, on Microsoft Graph whatever it weighs (it gives no
    /// size); on IMAP, one from [`IMAP_TEXT_FIRST_OVER`] on and not signed or encrypted, its
    /// structure saying whether it has files (a header alone doesn't).
    fn text_first_wanted(&self, key: &MessageKey) -> bool {
        let Some(config) = self.account(&key.account).map(|a| &a.config) else { return false };
        let imap = !config.is_api() && config.pop.is_none() && !config.imap.host.trim().is_empty();
        key.folder != OUTBOX
            && self.summary(key).is_some_and(|m| {
                (m.has_attachments && (config.graph.is_some() || (config.ews.is_some() && m.size >= TEXT_FIRST_OVER)))
                    || (imap && m.size >= IMAP_TEXT_FIRST_OVER && m.smime == quatrelle_model::Smime::None)
            })
    }

    /// Whether a message is one of the older mail read on the server, not kept.
    pub(super) fn is_older(&self, key: &MessageKey) -> bool {
        self.older.as_ref().is_some_and(|(_, _, items, _)| items.iter().any(|m| &m.key == key))
    }

    /// Whether the reading pane or a window shows `key`'s text alone, the whole message to come.
    pub fn text_first(&self, key: &MessageKey) -> bool {
        self.reading.iter().chain(&self.windows).any(|r| &r.key == key && r.text_first)
    }

    /// Refuses what needs the whole message while the open one has only its text here: it's
    /// coming, or, once that failed, why it isn't.
    pub(crate) fn whole_here(&self) -> Result<(), CmdError> {
        match self.reading.as_ref().filter(|r| r.text_first) {
            Some(r) => Err(CmdError::Failed(r.error.clone().unwrap_or_else(|| STILL_COMING.into()))),
            None => Ok(()),
        }
    }

    pub fn close_window(&mut self, key: &MessageKey) {
        self.windows.retain(|w| &w.key != key);
        self.window_closed(key);
    }

    /// A message as it's read: one without a `Date` gets the time the server took it in, as the
    /// list shows it (replies and forwards quoted it as sent on 1 January 1970).
    fn parse_for_reading(&mut self, key: &MessageKey, raw: &[u8]) -> Option<Arc<mime::Parsed>> {
        self.body.parsed_here = self.body.parsed_here.wrapping_add(1);
        mime::parse(raw).map(|p| Arc::new(self.dated(key, p)))
    }

    fn dated(&self, key: &MessageKey, mut p: mime::Parsed) -> mime::Parsed {
        if p.date == 0
            && let Some(m) = self.summary(key)
        {
            p.date = m.date;
        }
        p
    }

    /// A message's text ahead of the whole of it: shown where nothing is yet, so it can never
    /// replace a whole message. It isn't kept, nor indexed.
    pub(super) fn show_text_first(&mut self, key: &MessageKey, raw: &[u8]) {
        let waits = |r: &Reading| &r.key == key && r.parsed.is_none();
        if !self.reading.iter().chain(&self.windows).any(waits) {
            return;
        }
        // Read as it was built: a name alone stays, where the address isn't known yet.
        self.body.parsed_here = self.body.parsed_here.wrapping_add(1);
        let Some(parsed) = mime::parse_text_first(raw).map(|p| Arc::new(self.dated(key, p))) else { return };
        let warning = self.message_warning(key, &parsed);
        for r in self.reading.iter_mut().chain(&mut self.windows).filter(|r| waits(r)) {
            r.parsed = Some(parsed.clone());
            r.error = None;
            r.warning = warning.clone();
            r.text_first = true;
        }
        if self.reading.as_ref().is_some_and(|r| &r.key == key && r.text_first) {
            self.text_shown_first(key);
        }
        self.request_pictures();
    }

    pub(super) fn show_body(&mut self, key: &MessageKey, raw: &[u8]) {
        self.show_body_with(key, raw, None);
    }

    /// [`Session::show_body`], with the OpenPGP keys the message brings found already (on the
    /// reading lane, [`BodyWork`]). `None`: found here, where bodies aren't got ready elsewhere
    /// (the CLI, the tests); where they are, a message's own window learns nothing (the reading
    /// pane does), so the window's thread never reads a message twice for its keys.
    pub(super) fn show_body_with(&mut self, key: &MessageKey, raw: &[u8], offered: Option<Vec<security::OfferedKey>>) {
        // Signed or encrypted: what's inside is what's shown, the protection said beside it.
        let shown = self.reading.as_ref().is_some_and(|r| &r.key == key)
            || self.windows.iter().any(|w| &w.key == key && (w.parsed.is_none() || w.text_first));
        if shown {
            let offered = match offered {
                Some(o) => o,
                None if !self.body.defer && mime::smime::is_protected(raw) => security::offered(raw),
                None => Vec::new(),
            };
            // Learnt first: the message may then say its sender's key changed.
            self.learn_offered(key, offered);
        }
        let (raw, security) = if shown { self.unwrap(key, raw) } else { (std::borrow::Cow::Borrowed(raw), None) };
        self.show_ready(key, &raw, None, security);
    }

    /// Show a body (its protection taken off already): `parsed`, when it was parsed already
    /// (on another thread), else it's parsed here.
    fn show_ready(&mut self, key: &MessageKey, raw: &[u8], parsed: Option<Option<Arc<mime::Parsed>>>, security: Option<Security>) {
        // Shown now: the pane waits for it no longer.
        if self.reading.as_ref().is_some_and(|r| &r.key == key) {
            self.stop_waiting(key);
        }
        // Gathered before the windows are set aside: a gathering says again what every one shows.
        if self.reading.as_ref().is_some_and(|r| &r.key == key) || self.windows.iter().any(|w| &w.key == key && (w.parsed.is_none() || w.text_first))
        {
            self.keep_senders();
        }
        let mut windows = std::mem::take(&mut self.windows);
        // Parsed once, however many places show it.
        let mut parsed = parsed;
        for w in windows.iter_mut().filter(|w| &w.key == key && (w.parsed.is_none() || w.text_first)) {
            w.text_first = false;
            if parsed.is_none() {
                parsed = Some(self.parse_for_reading(key, raw));
            }
            w.parsed = parsed.clone().flatten();
            w.error = w.parsed.is_none().then(|| "this message could not be read".to_string());
            w.warning = w.parsed.as_ref().and_then(|p| self.message_warning(key, p));
            w.security = security.clone();
        }
        self.windows = windows;
        // Only the open message is laid out (bodies downloaded ahead aren't, each costing time).
        if self.reading.as_ref().is_some_and(|r| &r.key == key)
            && let parsed = parsed.unwrap_or_else(|| self.parse_for_reading(key, raw))
            && let Some(r) = self.reading.as_mut()
        {
            r.error = if parsed.is_none() { Some("this message could not be read".into()) } else { None };
            r.parsed = parsed;
            r.security = security;
            r.text_first = false;
        }
        // Taken out while it's checked (`self` is borrowed by the check), and put back.
        let parsed = self.reading.as_mut().filter(|r| &r.key == key).and_then(|r| r.parsed.take());
        if let Some(parsed) = parsed {
            let warning = self.message_warning(key, &parsed);
            if let Some(r) = self.reading.as_mut() {
                r.warning = warning;
                r.parsed = Some(parsed);
            }
        }
        self.look_for_reported(key, raw);
        if self.tracking_shown(key) {
            self.look_for_tracking(key, raw);
            let parsed = self.reading.iter().chain(&self.windows).find(|r| &r.key == key).and_then(|r| r.parsed.clone());
            self.look_whose(key, raw, parsed.as_deref());
        }
        // Its subject changed here, waiting for the server or over the one protected inside.
        self.show_subject_waiting(key);
        self.request_pictures();
    }
}
