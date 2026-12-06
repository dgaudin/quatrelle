// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: a step of copying a folder within the account ([`Job::CopyFolder`]),
//! answered by [`Event::FolderCopied`]. IMAP: the copy's folder made, then the next batch of
//! the folder's messages copied into it (`UID COPY`), the folder only read (`EXAMINE`);
//! Exchange: the folder and every folder in it copied at once (`CopyFolder`). Nothing is taken
//! from the folder copied, ever: no flag set on it, no message moved or deleted.
//!
//! What is hostile here is the server's answers: a count, a numbering, a list of UIDs. The copy
//! takes [`COPY_BATCH`] messages a step at most, refuses a folder holding more than one copy
//! takes ([`COPY_MAX_MESSAGES`]), stops when the folder is numbered anew, and copies only UIDs
//! after the last one copied (a server answering the same ones again can't make it go round).
//!
//! What it protects: a message is never taken as copied that isn't. Each step answers where the
//! server stands after it ([`CopyMark`]); a step tried again after its answer was lost (the
//! connection dropped as the server copied, or before) takes the batch before as copied only when
//! exactly that batch arrived in the copy since, by the copy's count and the UID it gives next,
//! and the folder copied hasn't changed (so the batch is the one that went); when nothing arrived,
//! it copies the batch; anything else stops the copy, saying so. (UIDPLUS `COPYUID` can't be read
//! again once its answer is lost: it counts what a step it answers copied.)

use super::*;
use quatrelle_model::job::{COPY_BATCH, COPY_MAX_MESSAGES, CopyMark};

/// A step's fields, as the job gives them.
pub(in crate::worker) struct Step {
    pub ask: u64,
    pub from: String,
    pub to: String,
    pub after: u32,
    pub validity: u32,
    pub mark: CopyMark,
    pub made: bool,
    pub retry: bool,
    pub whole: bool,
    pub messages: bool,
}

/// What a step did.
#[derive(Default)]
struct Done {
    copied: u32,
    last: u32,
    validity: u32,
    made: bool,
    more: bool,
    /// The copy's folder was made by this step: the folders are listed again.
    listed: bool,
    mark: CopyMark,
}

/// Why the first step refuses a folder past what one copy takes.
pub(crate) const COPY_TOO_MANY: &str = "it holds more messages than one copy takes (50000)";

/// Why a step tried again stops the copy: what came of the step before can't be told.
pub(crate) const COPY_UNSURE: &str =
    "whether the last batch was copied can't be told: the folder or its copy changed meanwhile; delete the copy and copy the folder again";

impl Worker {
    /// A step of a folder copy, answered whether it went or not.
    pub(super) fn copy_folder(&mut self, step: Step) {
        let r = (|| -> Result<Done> {
            if self.conn.is_none() {
                self.connect()?;
            }
            match self.conn.as_ref() {
                Some(Conn::Imap(_)) if !step.whole => self.copy_imap(&step),
                Some(Conn::Ews(_)) if step.whole => self.copy_ews(&step),
                _ => Err(NetError::Refused("this server doesn't copy folders from Quatrelle".into())),
            }
        })();
        let (account, ask, from, to) = (self.id(), step.ask, step.from, step.to);
        let e = match r {
            Ok(d) => {
                if d.listed && !self.relist() {
                    log::warn!("{account}: a folder copy's folder was made; the folders will be listed at the next sync");
                }
                Event::FolderCopied {
                    account,
                    ask,
                    from,
                    to,
                    copied: d.copied,
                    last: d.last,
                    validity: d.validity,
                    made: d.made,
                    more: d.more,
                    error: None,
                    lost: false,
                    mark: d.mark,
                }
            }
            Err(e) => {
                // The connection gone, the sign-in refused or the server busy: the step goes again
                // once the account is back. A refusal stops the copy.
                let lost = e.is_fatal() || matches!(e, NetError::Auth(_) | NetError::Split(_) | NetError::Later(_));
                let error = Some(e.to_string());
                if lost {
                    self.failed(e);
                }
                Event::FolderCopied {
                    account,
                    ask,
                    from,
                    to,
                    copied: 0,
                    last: step.after,
                    validity: step.validity,
                    made: step.made,
                    more: true,
                    error,
                    lost,
                    mark: step.mark,
                }
            }
        };
        self.sink.emit(e);
    }

    /// IMAP: the copy's folder made at its first step (and nothing else), then the next batch
    /// copied into it at each.
    fn copy_imap(&mut self, step: &Step) -> Result<Done> {
        let c = self.client()?;
        // What the copy's folder holds now, and the UID it gives next, when it's there.
        let there = match c.fill_status(&step.to) {
            Ok(x) => Some(x),
            Err(NetError::No(_)) => None,
            Err(e) => return Err(e),
        };
        if !step.made {
            match there {
                // Made by this step before its answer was lost: nothing else goes in at this step,
                // so it's empty. One that holds messages isn't this copy's.
                Some((0, _)) if step.retry => {}
                Some(_) => return Err(NetError::No("there is already a folder of that name there".into())),
                None => {}
            }
            // The folder copied as it is now, refused before anything is made when it holds more
            // than one copy takes.
            let source = if step.messages { Some(c.select(&step.from, true)?) } else { None };
            if let Some(info) = &source
                && u64::from(info.exists) > COPY_MAX_MESSAGES
            {
                return Err(NetError::No(COPY_TOO_MANY.into()));
            }
            if there.is_none() {
                c.create(&step.to)?;
            }
            let (held, next) = c.fill_status(&step.to)?;
            let (exists, validity, source_next) = source.map_or((0, 0, 0), |i| (i.exists, i.validity, i.uid_next));
            return Ok(Done {
                made: true,
                listed: true,
                validity,
                more: exists > 0,
                mark: CopyMark { held, next, source: exists, source_next },
                ..Done::default()
            });
        }
        let Some((held, next)) = there else { return Err(NetError::No("the copy's folder is gone from the server".into())) };
        let info = c.select(&step.from, true)?;
        if step.validity != 0 && info.validity != step.validity {
            return Err(NetError::No("the folder copied was numbered anew by its server".into()));
        }
        let uids: Vec<u32> = if info.exists == 0 {
            Vec::new()
        } else {
            c.uid_search(&format!("UID {}:*", step.after.saturating_add(1)))?.into_iter().filter(|u| *u > step.after).collect()
        };
        let batch: Vec<u32> = uids.iter().copied().take(COPY_BATCH).collect();
        let n = u32::try_from(batch.len()).unwrap_or(u32::MAX);
        let mut done = Done {
            made: true,
            validity: info.validity,
            last: batch.last().copied().unwrap_or(step.after),
            more: uids.len() > batch.len(),
            ..Done::default()
        };
        let m = step.mark;
        // Nothing put in the copy since the last answer: the UID it gives next hasn't moved (its
        // count, when the server doesn't say that).
        let nothing = if m.next != 0 && next != 0 { next == m.next } else { held == m.held };
        if step.retry && !nothing {
            // The batch before landed (a copy is all or nothing): taken as copied only when it's
            // that batch exactly, and nothing else, and the folder copied is as it was then.
            let unchanged = m.source_next != 0 && info.exists == m.source && info.uid_next == m.source_next;
            let exactly = n > 0 && held == m.held.saturating_add(n) && (m.next == 0 || next == 0 || next == m.next.saturating_add(n));
            if !(unchanged && exactly) {
                return Err(NetError::No(COPY_UNSURE.into()));
            }
            done.copied = n;
            done.mark = CopyMark { held, next, source: info.exists, source_next: info.uid_next };
            return Ok(done);
        }
        let landed = if batch.is_empty() { Vec::new() } else { c.uid_copy(&crate::imap::uid_set(&batch), &step.to)? };
        // As many as the server says it copied (a message deleted meanwhile isn't), else the batch.
        done.copied = if landed.is_empty() { n } else { u32::try_from(landed.len()).unwrap_or(u32::MAX).min(n) };
        let (held, next) = c.fill_status(&step.to)?;
        done.mark = CopyMark { held, next, source: info.exists, source_next: info.uid_next };
        Ok(done)
    }

    /// Exchange: the folder and every folder in it at once, into the copy's parent. Tried again,
    /// the folders listed say first whether the copy was made before the connection went.
    fn copy_ews(&mut self, step: &Step) -> Result<Done> {
        if step.retry {
            // Not known whether the copy was made: never asked for again blind (a second copy, or
            // one done taken for refused).
            if !self.relist() {
                return Err(NetError::Later("the folders couldn't be listed to see whether the copy was made".into()));
            }
            if self.folders.iter().any(|f| f.path == step.to) {
                return Ok(Done { made: true, ..Done::default() });
            }
        }
        let Some(Conn::Ews(c)) = self.conn.as_ref() else { return Err(NetError::Closed("not connected".into())) };
        crate::ews::copy_folder(c, &self.jstate, &step.from, &step.to)?;
        Ok(Done { made: true, listed: true, ..Done::default() })
    }
}
