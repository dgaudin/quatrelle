// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message saved on its own has its copy built off the window's thread when the window has a
//! lane for it ([`Session::defer_draft_building`]): its MIME, every file in base64, took that
//! thread a frame and more for a message with tens of megabytes attached, every few minutes while
//! it was written. The session hands the work out ([`Session::take_draft_work`]); the copy built
//! is filed at the next frame, unless the message was sent, saved by hand or moved to another
//! account meanwhile. The browser, with no lane, builds it at once, as before.

use std::sync::{Arc, Mutex, MutexGuard};

use super::*;

/// A draft's copy to build: what the message holds, and what files the copy once built.
pub struct DraftBuild {
    pub(crate) filing: DraftFiling,
    draft: mime::Draft,
    from: EmailAddress,
    /// The message it answers or forwards, kept in the copy ([`mime::draft_copy`]).
    source: Option<(ReplyMode, String)>,
    /// Its Nextcloud links, one header each in the copy ([`mime::with_link_headers`]).
    links: Vec<mime::LinkHeader>,
    /// What it asks of its sending ([`mime::with_draft_options`]).
    options: mime::DraftOptions,
}

/// Where a draft's copy goes once built, and for which save.
#[derive(Clone, Debug)]
pub(crate) struct DraftFiling {
    pub(crate) id: u64,
    pub(crate) account: String,
    pub(crate) folder: String,
    pub(crate) mid: String,
    /// What the message held as its copy was taken ([`Compose::fingerprint`]).
    pub(crate) fp: u64,
    /// When it was taken (its `Date`): the save the copy is for ([`AutoSave::building`]).
    pub(crate) at: i64,
    /// The links the copy carries, by their number: saved once it is filed.
    pub(crate) links: Vec<u64>,
}

impl DraftBuild {
    /// The copy's source (what went wrong, else), and where it goes.
    pub(crate) fn build(self) -> (Result<Vec<u8>, String>, DraftFiling) {
        let source = self.source.as_ref().map(|(m, k)| (*m, k.as_str()));
        // A draft's copy alone keeps its links: never the message sent nor the Outbox's.
        let raw = mime::build(&self.draft, &self.from, self.filing.at, &self.filing.mid)
            .map(|raw| mime::with_link_headers(mime::draft_copy(raw, &self.draft.bcc, source), &self.links))
            .map(|raw| mime::with_draft_options(raw, &self.options));
        (raw, self.filing)
    }
}

/// The copies built, waiting for the next frame to file them.
type Built = Arc<Mutex<Vec<(Result<Vec<u8>, String>, DraftFiling)>>>;

/// Work for the window's lane: the drafts' copies waiting, built in turn.
pub struct DraftWork {
    builds: Vec<DraftBuild>,
    done: Built,
}

impl DraftWork {
    pub fn run(self) {
        for b in self.builds {
            let built = b.build();
            lock(&self.done).push(built);
        }
    }
}

/// The session's side of the copies built on a lane.
#[derive(Default)]
pub(crate) struct DraftBuilds {
    /// The window has a lane for them.
    defer: bool,
    /// Waiting to be handed to the lane.
    waiting: Vec<DraftBuild>,
    done: Built,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    /// From now on (`on`: the window has a lane, which runs [`Session::take_draft_work`]), a
    /// message saved on its own has its copy built there; or here again, those waiting first.
    pub fn defer_draft_building(&mut self, on: bool) {
        self.draft_builds.defer = on;
        if !on {
            for b in std::mem::take(&mut self.draft_builds.waiting) {
                let (raw, filing) = b.build();
                self.file_built_draft(raw, filing);
            }
        }
    }

    /// Whether the copies of messages saved on their own are built on the window's lane.
    pub(crate) fn drafts_built_aside(&self) -> bool {
        self.draft_builds.defer
    }

    /// The copies waiting to be built, for the window's lane: asked once a frame.
    pub fn take_draft_work(&mut self) -> Option<DraftWork> {
        if self.draft_builds.waiting.is_empty() {
            return None;
        }
        Some(DraftWork { builds: std::mem::take(&mut self.draft_builds.waiting), done: self.draft_builds.done.clone() })
    }

    /// `b` to be built on the lane; its message marked as being built.
    pub(crate) fn build_draft_aside(&mut self, b: DraftBuild) {
        if let Some(c) = self.compose_mut(b.filing.id) {
            c.autosave.building = Some(b.filing.at);
        }
        self.draft_builds.waiting.push(b);
    }

    /// The copies the lane built, filed (each frame, [`Session::save_drafts_due`]).
    pub(crate) fn file_built_drafts(&mut self) {
        let built = std::mem::take(&mut *lock(&self.draft_builds.done));
        for (raw, filing) in built {
            self.file_built_draft(raw, filing);
        }
    }

    /// The copy built for `filing` filed in Drafts, as a save on its own: not when its message
    /// was sent, saved by hand, or moved to another account since (that copy isn't wanted).
    fn file_built_draft(&mut self, raw: Result<Vec<u8>, String>, filing: DraftFiling) {
        let wanted = |c: &Compose| c.id == filing.id && !c.sending && c.account == filing.account && c.autosave.building == Some(filing.at);
        if !self.all_composes().any(wanted) {
            return;
        }
        if let Some(c) = self.compose_mut(filing.id) {
            c.autosave.building = None;
        }
        let DraftFiling { id, account, folder, mid, fp, links, .. } = filing;
        let filed = raw.map_err(CmdError::Failed).and_then(|raw| {
            let c = self.compose_without_files(id).ok_or_else(|| CmdError::Disabled("nothing to save".into()))?;
            self.file_draft_bytes(&c, raw, folder, mid, false)
        });
        match filed {
            Ok((draft, mid)) => self.draft_saved(id, &account, draft, mid, fp, true, &links),
            Err(e) => self.quiet_save_failed(id, &account, &e),
        }
    }

    /// What `c`'s copy is built from (`attachments`, its files: copied once, here), filed in its
    /// account's Drafts, under the `Message-ID` its earlier copies went by.
    pub(crate) fn draft_build(&mut self, c: &Compose, attachments: Vec<OutAttachment>) -> Result<DraftBuild, CmdError> {
        // Drafts may hold unfinished addresses: keep only the valid ones. A contact group not yet
        // expanded (`Team <group:ID>`, which has no address) is one of them: the copy filed here
        // or on the server carries the addresses alone, with no error, and the group stays only
        // in the message being written. Expanding it at every save would make saving wait on the
        // server; a draft reopened from Drafts has its addresses, and the group is typed again.
        let lenient = addr::parse_valid;
        let (body, html, inline) = c.bodies_with(&mut self.mention_ids());
        // A mail merge's people are kept in Bcc: opened by another program, or an earlier version,
        // and sent as it stands, nobody would see the others.
        let (to, bcc) = if c.merge.is_some() {
            (Vec::new(), [addr::parse_valid_of(&c.to, quatrelle_model::merge::PEOPLE_MAX), lenient(&c.bcc)].concat())
        } else {
            (lenient(&c.to), lenient(&c.bcc))
        };
        let draft = mime::Draft {
            reply_to: lenient(&c.reply_to),
            to,
            cc: lenient(&c.cc),
            bcc,
            subject: c.subject.clone(),
            body,
            in_reply_to: c.in_reply_to.clone(),
            references: c.references.clone(),
            attachments,
            html,
            inline,
            calendar: None,
            importance: c.importance,
            read_receipt: c.read_receipt,
            sensitivity: c.options.sensitivity,
            expires: c.options.expires,
            voting: String::new(),
            seven_bit: false,
        };
        // A server account without one gets Drafts made where it's filed, as Outlook makes it
        // (refused, the message was lost as Quatrelle closed).
        let account = self.account(&c.account);
        let folder = match account.and_then(|a| a.folder(FolderRole::Drafts)) {
            Some(f) => f.path.clone(),
            None if account.is_some_and(|a| !a.is_local()) => "Drafts".to_string(),
            None => return Err(CmdError::Failed("this account has no Drafts folder".into())),
        };
        let earlier = Some(c.saved_id.as_str()).filter(|m| !m.is_empty());
        let (from, _, mid) = self.sender_and_id(c, earlier)?;
        // Its copy keeps its Bcc and the message it answers, as Outlook's drafts do (opened
        // again, it had neither).
        let source = c.source.as_ref().zip(c.mode).map(|(k, m)| (m, k.to_id()));
        let filing = DraftFiling { id: c.id, account: c.account.clone(), folder, mid, fp: 0, at: self.clock.now, links: self.saved_link_locals(c) };
        Ok(DraftBuild { filing, draft, from, source, links: self.link_headers_of(c), options: c.draft_options() })
    }

    /// A copy of the message being written `id` without its files (tens of megabytes, say):
    /// what filing its copy looks at.
    pub(crate) fn compose_without_files(&mut self, id: u64) -> Option<Compose> {
        let files = std::mem::take(&mut self.compose_mut(id)?.attachments);
        let c = self.all_composes().find(|c| c.id == id).cloned();
        if let Some(m) = self.compose_mut(id) {
            m.attachments = files;
        }
        c
    }
}
