// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The image of a file shared in a message (OneDrive, SharePoint), shown with it without a click
//! ([`Picture::File`]): only in the chat on screen, for a message the copy holds there, not deleted, and
//! for a file named as an image on the user's own organisation's drives ([`shown_image`]). A stranger's
//! chat has none (`sync/strangers.rs`).
//!
//! Graph is asked, with the token, where the file's thumbnail is (800 pixels on its longest side), one
//! chat's at most one a second; it is fetched from there without the token, on a lane of its own
//! (`files/shown.rs`), one at a time, [`MAX_PICTURE`] bytes at most. That address passes the check of any
//! download (`transfer_url`: Microsoft's file hosts alone). Graph may give a thumbnail's on another host:
//! it isn't followed, and the file itself is asked for instead, by the same way and within the same bytes,
//! as are the next ones in this run. So is a file Graph has no thumbnail of.
//!
//! What is hostile here: the file's name and address (the sender's), and the bytes. What can't be had is
//! said so once and not asked again in this run, but for the network's failures: [`TRIES`] in all. An
//! answer that comes after its message was deleted, or its file changed, isn't kept nor shown.

use quatrelle_model::pim::teams::shown_image;

use super::*;
use crate::teams::files::Missed;
use crate::teams::graph::Thumbnail;

/// The address of the file `attachment` when its image is shown: `chat` on screen, its message as the copy
/// holds it there, not deleted, carrying that file, and the file one whose image is ([`shown_image`]).
pub(super) fn shown(w: &mut Worker, chat: &str, message: &str, attachment: &str) -> Option<String> {
    if w.open.as_deref() != Some(chat) {
        return None;
    }
    let m = message_in_copy(w, chat, message).filter(|m| m.deleted.is_none())?;
    let file = m.attachments.iter().find(|a| matches!(a, Attachment::File { id, .. } if id == attachment))?;
    shown_image(file, w.settings.drive_host.as_deref()).map(str::to_string)
}

/// Graph asked where the image is, which goes to its lane. Not for a chat left since, which asks again once
/// it is back on screen. Whether a request was made.
pub(super) fn fetch(w: &mut Worker, chat: String, message: String, attachment: String, tries: u8, now: Instant) -> bool {
    if w.open.as_deref() != Some(chat.as_str()) {
        return false;
    }
    let picture = Picture::File { chat: chat.clone(), message: message.clone(), attachment: attachment.clone() };
    let Some(url) = shown(w, &chat, &message, &attachment) else { return refuse(w, picture) };
    if let Some(bytes) = kept(w, &picture) {
        say(w, picture, bytes);
        return false;
    }
    let (route, whole) = (Route::Hosted(w.key_of(&chat)), w.pictures.whole || w.pictures.unshrunk.contains(&picture));
    let asked = w.request(route, now, |c| if whole { c.shared_location(&url).map(Thumbnail::At) } else { c.shared_thumbnail(&url) });
    match asked {
        Ok(Thumbnail::At(from)) => {
            let (base, floor) = (w.graph.clone(), w.floor());
            if w.transfers.show(picture.clone(), tries, from, MAX_PICTURE, &base, floor) {
                w.pictures.under_way = url;
            } else {
                refuse(w, picture);
            }
        }
        Ok(Thumbnail::Missing) => {
            log::info!("teams: a file has no thumbnail: the file itself is asked for");
            if w.pictures.unshrunk.len() >= MAX_REFUSED {
                w.pictures.unshrunk.clear();
            }
            w.pictures.unshrunk.insert(picture.clone());
            w.pictures.pending.push_front((picture, tries));
        }
        Ok(Thumbnail::Elsewhere) => {
            log::info!("teams: a file's thumbnail isn't on Microsoft's file hosts: the files themselves are asked for");
            w.pictures.whole = true;
            w.pictures.pending.push_front((picture, tries));
        }
        Err(e) => failed(w, picture, tries, &e, now),
    }
    true
}

/// The lane's word on an image: kept in the copy and said, unless its message doesn't show it any more; after
/// a failure of the network, back in the queue, [`TRIES`] times in all; else not to be had.
pub(crate) fn came(w: &mut Worker, picture: Picture, tries: u8, got: Result<Vec<u8>, Missed>) {
    let Picture::File { chat, message, attachment } = &picture else { return };
    let tries = tries.saturating_add(1);
    match got {
        Ok(bytes) => {
            // Left meanwhile: nobody waits for it, and it is asked for again when the chat is back.
            if w.open.as_deref() != Some(chat.as_str()) {
                return;
            }
            // A deletion, or an edit, purged what the message showed: a late answer never brings it back.
            let under_way = std::mem::take(&mut w.pictures.under_way);
            let Some(url) = shown(w, chat, message, attachment).filter(|url| *url == under_way) else {
                refuse(w, picture);
                return;
            };
            if let Some(copy) = w.copy.as_ref()
                && copy.put_file_image(chat, message, &url, &bytes).is_err()
            {
                log::warn!("teams: the image of a file couldn't be kept in the copy");
            }
            say(w, picture, bytes);
        }
        Err(Missed::Later) if tries < TRIES => w.pictures.pending.push_back((picture, tries)),
        Err(_) => {
            refuse(w, picture);
        }
    }
}

/// The image under way was let go (working offline): it waits again, first, while Teams is on.
pub(crate) fn again(w: &mut Worker, picture: Picture, tries: u8) {
    if w.polling() {
        w.pictures.pending.push_front((picture, tries));
    }
}
