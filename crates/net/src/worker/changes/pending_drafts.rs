// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: drafts that couldn't be saved to the server, kept on this computer until
//! it connects again, and taken off the list one by one as each is filed.

use super::*;

/// Drafts that couldn't be saved to the server (offline, or it failed), kept with the account
/// until it connects again.
pub(in crate::worker) const PENDING_DRAFTS: &str = "drafts-pending.json";

#[derive(serde::Serialize, serde::Deserialize)]
pub(in crate::worker) struct PendingDraft {
    pub(in crate::worker) folder: String,
    #[serde(default)]
    pub(in crate::worker) replaces: Option<quatrelle_model::MessageKey>,
    pub(in crate::worker) raw: Vec<u8>,
}

/// Keep a draft on this computer for the next connection. A list that can't be read stops it:
/// saved as just this one, the drafts waiting in it would be lost.
pub(in crate::worker) fn keep_draft(
    store: &Store,
    account: &str,
    folder: &str,
    replaces: Option<quatrelle_model::MessageKey>,
    raw: Vec<u8>,
) -> Result<()> {
    let mut list: Vec<PendingDraft> = store.load_account_doc(account, PENDING_DRAFTS)?;
    // A newer version of the same draft replaces the one kept.
    if let Some(r) = &replaces {
        list.retain(|d| d.replaces.as_ref() != Some(r));
    }
    // The same version kept again (filing it failed), or the same draft closed once more with
    // no copy known to replace (its Message-ID, as the engine gives its copies the one it
    // went by): one entry, not two.
    let id = draft_id(&raw);
    // A newer version of a draft kept here that replaces no copy (saved again before Drafts was
    // listed, the same draft by its Message-ID) replaces the copy that one was to (found with
    // #327: saved twice offline, the copy on the server before stayed beside the new one).
    let inherited = if replaces.is_some() {
        None
    } else {
        id.as_ref().and_then(|mid| list.iter().filter(|d| draft_id(&d.raw).as_ref() == Some(mid)).find_map(|d| d.replaces.clone()))
    };
    list.retain(|d| d.raw != raw && (id.is_none() || draft_id(&d.raw) != id));
    list.push(PendingDraft { folder: folder.to_string(), replaces: replaces.or(inherited), raw });
    store.save_account_doc(account, PENDING_DRAFTS, &list).map_err(NetError::from)
}

/// The Message-ID of a draft's source, when it has one.
fn draft_id(raw: &[u8]) -> Option<String> {
    quatrelle_mime::parse(raw).map(|p| p.message_id).filter(|id| !id.trim().is_empty())
}

/// A draft filed on the server leaves the list kept, and only then (the list is emptied from
impl Worker {
    /// The copies of a draft (its Message-ID) in `folder` on an API server, as this computer last
    /// listed it (each filing lists it again), but the copy the filing replaces (`but`): its own,
    /// as the session finds the copy it sends from Drafts by its Message-ID. Sixteen at most.
    pub(super) fn listed_copies(
        &self,
        folder: &str,
        message_id: &str,
        but: Option<&quatrelle_model::MessageKey>,
    ) -> Vec<quatrelle_model::MessageKey> {
        if message_id.is_empty() {
            return Vec::new();
        }
        let Ok(listed) = self.store.load_folder(&self.acc.id, folder) else { return Vec::new() };
        listed
            .messages
            .iter()
            .filter(|m| quatrelle_model::thread::norm_id(&m.message_id) == message_id && Some(&m.key) != but)
            .map(|m| m.key.clone())
            .take(16)
            .collect()
    }
}

/// the disk one draft at a time, as each is filed). One that can't be taken off stays, and
/// would be filed again: logged, never fatal.
pub(in crate::worker) fn forget_draft(store: &Store, account: &str, raw: &[u8]) {
    let result = store.load_account_doc::<Vec<PendingDraft>>(account, PENDING_DRAFTS).and_then(|mut list| {
        let before = list.len();
        list.retain(|d| d.raw != raw);
        if list.len() == before { Ok(()) } else { store.save_account_doc(account, PENDING_DRAFTS, &list) }
    });
    if let Err(e) = result {
        log::warn!("{account}: the draft filed couldn't be taken off the list kept: {e}");
    }
}
