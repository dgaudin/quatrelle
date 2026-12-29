// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: a message just sent kept back a few seconds, so that its Send can be undone.
//! Until then it's a message being written, only out of sight ([`Session::held_sends`]): nothing goes,
//! the message it answers isn't marked, its copy stays in Drafts. Its time over, it goes as any
//! Send does. Taking it out of that list ([`Session::take_held`]) is what decides, once, whether
//! it goes or comes back.

use super::*;

/// The seconds a message may be kept back before it goes ([`crate::Prefs::undo_send`]); 0: not.
pub const UNDO_SEND: [u32; 3] = [0, 5, 10];

/// The ids (`Vec<u64>`) of the messages kept back that are in Drafts: some left there as the
/// session opens hadn't gone, and it says so.
const HELD_SENDS: &str = "held-sends.json";

impl Session {
    /// The messages sent and kept back for now, the last one sent at the end.
    pub fn held_sends(&self) -> &[Compose] {
        &self.held_sends
    }

    /// How many seconds are left before `c` goes.
    pub fn held_for(&self, c: &Compose) -> i64 {
        c.held_until.map_or(0, |at| at.saturating_sub(self.clock.now)).clamp(0, UNDO_MOST)
    }

    /// How long `c` is kept back when it's sent: not at all unless that was chosen, nor one with
    /// a time of its own to go at, one an AI agent sends, or one sent with no window to undo it in.
    pub(in crate::session) fn undo_delay(&self, c: &Compose) -> Option<i64> {
        let later = c.send_after.is_some_and(|at| at > self.clock.now);
        let secs = i64::from(self.prefs.undo_send).min(UNDO_MOST);
        (secs > 0 && !later && self.interactive && !self.for_agent()).then_some(secs)
    }

    /// The message being written, looked at and ready to go, kept back `secs` seconds. It's saved
    /// in Drafts first: were Quatrelle ended meanwhile, it's there.
    pub(in crate::session) fn hold_send(&mut self, secs: i64) -> CmdResult {
        let c = self.compose.as_ref().ok_or_else(|| CmdError::Disabled("nothing to send".into()))?;
        if c.autosave.saved_fp != Some(c.fingerprint()) {
            // One that can't be kept is said there, and is held all the same.
            let _ = self.save_compose_draft(c.id, true);
        }
        let until = self.clock.now.saturating_add(secs);
        let mut c = self.compose.take().ok_or_else(|| CmdError::Disabled("nothing to send".into()))?;
        c.held_until = Some(until);
        c.error = None;
        let id = c.id;
        self.held_sends.push(c);
        self.save_held_sends();
        Ok(serde_json::json!({ "held": id, "until": until }))
    }

    /// The message kept back whose copy in Drafts `key` is.
    pub(in crate::session) fn held_draft(&self, key: &MessageKey) -> Option<u64> {
        let mid = self.summary(key).map(|m| m.message_id.as_str()).filter(|m| !m.is_empty());
        let its = |c: &&Compose| c.draft.as_ref() == Some(key) || (c.account == key.account && mid == Some(c.saved_id.as_str()));
        self.held_sends.iter().find(its).map(|c| c.id)
    }

    /// Message `id` no longer kept back: whoever takes it here has it go, or come back.
    pub(in crate::session) fn take_held(&mut self, id: u64) -> Option<Compose> {
        let at = self.held_sends.iter().position(|c| c.id == id)?;
        let mut c = self.held_sends.remove(at);
        c.held_until = None;
        self.save_held_sends();
        Some(c)
    }

    /// The Send of message `id` undone (the last one's, without): it's written again where it was
    /// and as it was. One already gone is past that.
    pub fn undo_send(&mut self, id: Option<u64>) -> CmdResult {
        let id = id.or_else(|| self.held_sends.last().map(|c| c.id)).ok_or_else(|| CmdError::Disabled("no message is waiting to go".into()))?;
        let mut c = self.take_held(id).ok_or_else(|| CmdError::Disabled("the message has gone already".into()))?;
        // A mail merge's summary is looked at again.
        c.held_accept = None;
        if c.window {
            // In its own window again, the one in the reading pane left there.
            self.composes.push(c);
            self.activate_compose(id);
        } else {
            for other in &mut self.composes {
                other.window = true;
            }
            self.bring_back(c);
            self.module = crate::Module::Mail;
        }
        Ok(serde_json::json!({ "compose": id }))
    }

    /// The messages whose time is over go (each frame, [`Session::tick`]). One whose account is
    /// gone comes back at once: nothing would send it.
    pub(crate) fn held_sends_due(&mut self) {
        if self.held_sends.is_empty() {
            return;
        }
        let now = self.clock.now;
        // The clock put back: not held for more than it can be.
        for c in &mut self.held_sends {
            c.held_until = c.held_until.map(|at| at.min(now.saturating_add(UNDO_MOST)));
        }
        let over = |c: &&Compose| c.held_until.is_none_or(|at| at <= now) || self.account(&c.account).is_none();
        let due: Vec<u64> = self.held_sends.iter().filter(over).map(|c| c.id).collect();
        for id in due {
            self.let_go_held(id);
        }
    }

    /// Every message kept back goes now, Quatrelle closing. How many there were.
    pub fn send_held_now(&mut self) -> usize {
        let held: Vec<u64> = self.held_sends.iter().map(|c| c.id).collect();
        for id in &held {
            self.let_go_held(*id);
        }
        held.len()
    }

    /// Message `id` goes, as a Send of it does, its checks made before it was kept back. Out of
    /// sight, as one closed as it goes; refused, it opens again with why. The message being
    /// written is set aside meanwhile, never out of the session.
    fn let_go_held(&mut self, id: u64) {
        let Some(mut c) = self.take_held(id) else { return };
        let accepted = c.held_accept.take();
        // Shown encrypted as it was sent: never in clear since, were someone's key gone meanwhile.
        if c.encrypt {
            c.encrypt_auto = false;
        }
        let removed = self.account(&c.account).is_none();
        let writing = self.compose.as_ref().map(|c| c.id);
        self.composes.push(c);
        self.activate_compose(id);
        let gone = match accepted {
            _ if removed => Err(CmdError::Failed("the sending account is gone".into())),
            _ => self.send_held(accepted.as_deref()),
        };
        if self.compose.as_ref().is_some_and(|c| c.id == id) {
            match gone {
                Ok(_) => {
                    self.let_go_compose();
                }
                Err(CmdError::Unknown(why) | CmdError::Params(why) | CmdError::Disabled(why) | CmdError::Failed(why)) => {
                    if let Some(mut c) = self.compose.take() {
                        c.error = Some(why.clone());
                        c.window = true;
                        self.composes.push(c);
                    }
                    self.notice_with("Not sent: {error}", &[("error", &why)], true);
                }
            }
        }
        if let Some(writing) = writing {
            self.activate_compose(writing);
        }
    }

    /// Writes [`HELD_SENDS`]: those Drafts keeps. For what's said at the next start only: a disk
    /// that refuses it stops nothing.
    pub(in crate::session) fn save_held_sends(&self) {
        let Some(store) = &self.store else { return };
        let kept: Vec<u64> = self.held_sends.iter().filter(|c| c.autosave.saved_fp.is_some()).map(|c| c.id).collect();
        if let Err(e) = store.save_doc(HELD_SENDS, &kept) {
            log::warn!("{HELD_SENDS}: {e}");
        }
    }

    /// Messages were kept back as Quatrelle was ended the last time: they didn't go, and that's
    /// said once, as it starts.
    pub fn tell_held_at_start(&mut self) {
        let Some(store) = &self.store else { return };
        let left = store.load_doc_within::<Vec<u64>>(HELD_SENDS, 64 << 10).unwrap_or_else(|e| {
            log::warn!("{HELD_SENDS}: {e}");
            Vec::new()
        });
        match left.len() {
            0 => return,
            1 => self.notice("A message hadn't gone yet: it's in Drafts", true),
            n => self.notice_with("{count} messages hadn't gone yet: they're in Drafts", &[("count", &n.to_string())], true),
        }
        self.save_held_sends();
    }
}

/// The longest a message is kept back, whatever the settings' file says.
const UNDO_MOST: i64 = 10;
