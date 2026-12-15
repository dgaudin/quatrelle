// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A draft's copies on an IMAP server without UIDPLUS. A plain `EXPUNGE` removes whatever is
//! marked `\Deleted` in the folder — another program's mail too — so without UIDPLUS a copy is
//! only marked when it's replaced or when its draft leaves Drafts (sent, deleted, moved), and
//! expunged only when what is left marked there is only Quatrelle's own copies (found by their
//! Message-ID, as the engine finds the copy a save replaces). Au plus simple, adapté à la fourche :
//! pas de marque d'en-tête comme l'amont, le Message-ID tient lieu de marque.

use super::remote::{apply_remote_with, by_folder, expunge_keys};
use super::*;

use crate::imap::uid_set;

/// How many marked-deleted messages are looked at, at most, to tell our copies from another
/// program's: past that, nothing is expunged.
const MAX_COPIES: usize = 256;

/// The Message-IDs of `going` (UIDs of the folder open), read from their headers only.
fn ids_of<S: std::io::Read + std::io::Write>(c: &mut Client<S>, going: &[u32]) -> Result<Vec<String>> {
    Ok(c.uid_fetch(&uid_set(going), "BODY.PEEK[HEADER]", "")?
        .into_iter()
        .filter(|f| going.contains(&f.uid))
        .filter_map(|f| f.header.as_deref().map(quatrelle_mime::written_message_id))
        .filter(|id| !id.is_empty())
        .collect())
}

/// Which of `deleted` (UIDs of the folder open, marked deleted) are Quatrelle's own copies of the
/// drafts `ids`: every save of a draft carries its Message-ID.
fn own_among<S: std::io::Read + std::io::Write>(c: &mut Client<S>, deleted: &[u32], ids: &[String]) -> Result<Vec<u32>> {
    let heads = c.uid_fetch(&uid_set(deleted), "BODY.PEEK[HEADER]", "")?;
    Ok(heads
        .into_iter()
        .filter(|f| {
            deleted.contains(&f.uid)
                && f.header.as_deref().is_some_and(|h| {
                    let id = quatrelle_mime::written_message_id(h);
                    !id.is_empty() && ids.contains(&id)
                })
        })
        .map(|f| f.uid)
        .collect())
}

/// The marked-deleted messages of the folder open besides `going` (all of them when it's empty);
/// `None` past [`MAX_COPIES`]: those not looked at may be another program's, so a plain `EXPUNGE`
/// can't go.
fn others_deleted<S: std::io::Read + std::io::Write>(c: &mut Client<S>, going: &[u32]) -> Result<Option<Vec<u32>>> {
    let deleted = c.others_deleted(&uid_set(going))?;
    Ok((deleted.len() <= MAX_COPIES).then_some(deleted))
}

/// `keys` (of the folder open) only marked `\Deleted`, expunged only when what else is marked
/// there is only Quatrelle's own copies of the drafts `ids` — a plain `EXPUNGE` then takes them and
/// nothing else. Otherwise they wait, marked (Quatrelle doesn't show them), for the draft to leave
/// or the next save.
fn mark_and_maybe_expunge<S: std::io::Read + std::io::Write>(
    c: &mut Client<S>,
    folder: &str,
    set: &str,
    going: &[u32],
    ids: &[String],
) -> Result<()> {
    c.uid_store(set, true, Flag::Deleted.imap())?;
    let gone = (|| {
        let Some(others) = others_deleted(c, going)? else { return Ok(()) };
        if others.is_empty() {
            return c.expunge(set);
        }
        if own_among(c, &others, ids)?.len() == others.len() {
            return c.expunge(&format!("{set},{}", uid_set(&others)));
        }
        Ok(())
    })();
    if let Err(e) = gone {
        log::info!("{folder}: a draft's earlier copy is marked deleted, but still there: {e}");
    }
    Ok(())
}

/// The copy a save replaces (`keys`), gone from its folder: exactly with UIDPLUS's `UID EXPUNGE`;
/// without it, only marked, and expunged when what is left marked is only our own copies
/// ([`mark_and_maybe_expunge`]). `message_id` is the draft's, as the new copy carries it.
pub(super) fn replace_copy<S: std::io::Read + std::io::Write>(
    c: &mut Client<S>,
    keys: &[MessageKey],
    trash: Option<&str>,
    message_id: &str,
) -> Result<()> {
    if c.has("UIDPLUS") {
        return expunge_keys(c, keys, trash);
    }
    by_folder(c, keys, |c, folder, set| {
        // The replaced copy's ID is the draft's, as the new copy carries the same one.
        let ids = if message_id.is_empty() { Vec::new() } else { vec![message_id.to_string()] };
        mark_and_maybe_expunge(c, folder, set, &[], &ids)
    })
}

/// `op` on an IMAP server without UIDPLUS, when it takes drafts out of Drafts (`drafts`): a plain
/// `EXPUNGE` would take another program's marked-deleted mail with them, so the draft's copies are
/// only marked, and expunged when what is left marked there is only ours. Any other op goes as it
/// is.
pub(super) fn apply_leaving_drafts<S: std::io::Read + std::io::Write>(
    c: &mut Client<S>,
    op: &Op,
    trash: Option<&str>,
    drafts: Option<&str>,
) -> Result<()> {
    let Some(drafts) = drafts else { return apply_remote_with(c, op, trash) };
    let keys = op.keys();
    if c.has("UIDPLUS") || keys.iter().all(|k| k.folder != drafts) {
        return apply_remote_with(c, op, trash);
    }
    match op {
        Op::Expunge { keys, .. } => by_folder(c, keys, |c, folder, set| {
            // The going copies' IDs, before they're marked: their headers say which draft they are.
            let sel = c.select(folder, false)?;
            let going: Vec<u32> = keys.iter().filter(|k| k.folder == folder && k.validity == sel.validity).map(|k| k.uid).collect();
            let ids = ids_of(c, &going).unwrap_or_default();
            mark_and_maybe_expunge(c, folder, set, &going, &ids)
        }),
        // The drafts go, and the earlier copies left marked go when what's left marked is only
        // theirs. Their IDs are read before they leave (after, they aren't there to read). With
        // MOVE nothing is expunged by the move itself; without it, a COPY and a mark, never the
        // plain `EXPUNGE` the COPY fallback of a move would send.
        Op::Move { keys, to } => by_folder(c, keys, |c, folder, set| {
            if folder == to {
                return Ok(());
            }
            let sel = c.select(folder, false)?;
            let going: Vec<u32> = keys.iter().filter(|k| k.folder == folder && k.validity == sel.validity).map(|k| k.uid).collect();
            let ids = ids_of(c, &going).unwrap_or_default();
            if !c.has("MOVE") {
                c.uid_copy(set, to)?;
                return mark_and_maybe_expunge(c, folder, set, &going, &ids);
            }
            c.uid_move(set, to)?;
            // Moved: a failure past here leaves the earlier copies marked, never fails the move.
            let tidied = (|| -> Result<()> {
                let Some(others) = others_deleted(c, &[])? else { return Ok(()) };
                if !others.is_empty() && own_among(c, &others, &ids)?.len() == others.len() {
                    c.expunge(&uid_set(&others))?;
                }
                Ok(())
            })();
            if let Err(e) = tidied {
                log::info!("{folder}: a draft's earlier copies are marked deleted, but still there: {e}");
            }
            Ok(())
        }),
        _ => apply_remote_with(c, op, trash),
    }
}
