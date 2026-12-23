// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One file put on the server ([`Places::put`]), then shared in its room ([`Places::share`]): a
//! voice message, or one of a parcel. Two steps, so that several files are all there before the
//! first is seen.
//!
//! * A server that keeps each room's files apart is asked where they wait; every other, and a room
//!   of another server, takes them flat: in the attachments folder, then shared one by one. A server
//!   that announced the first way and then says it hasn't it is served the second.
//! * **A file is shared once.** A refusal is an answer: nothing was made. Anything else (no answer, an
//!   error of the server's own) may hide a share that was made: the room is looked through for its
//!   reference, and a file that isn't there is said not to have gone, never shared again here.
//! * What waited under a name of ours and isn't there any more, though we didn't take it away, was
//!   taken by the server: it is at the share, whose message may come yet. That is said, and nothing is put
//!   or shared again until it had ample time to end ([`Going::at_it`]).
//! * **A file for a thread goes nowhere else.** The server says nothing of a thread that isn't there:
//!   the file would be in the conversation. So the thread is asked for before anything is put, and
//!   again right before each file is shared.
//! * What waited to be shared and was refused is taken away, and only that (its name was made at
//!   random by us); what was put flat stays, as any file of the user's, and serves the next try.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::PARCEL_MAYBE;

use super::super::tries::{Going, Put};
use super::super::{Nextcloud, NextcloudCaps};
use crate::protocols::nextcloud::webdav::{ShareMeta, draft_name};

/// Where the files of one room go, found out once for all those that go together.
pub(in super::super) struct Places<'a> {
    n: &'a Nextcloud,
    token: &'a str,
    /// The thread they go in, and whether it was asked for before the first was put.
    thread: Option<i64>,
    looked: bool,
    /// What the files are to be called, said to the server as it is asked where they wait.
    names: Vec<String>,
    /// The server keeps this room's files apart, as far as it is known.
    apart: bool,
    attachments: &'a str,
    /// The two folders, once known: where files wait, and the attachments' made.
    waiting: Option<String>,
    flat: Option<String>,
}

/// A file to share.
pub(in super::super) struct Item<'a> {
    /// Its name in the room, a safe one.
    pub(in super::super) name: &'a str,
    /// Puts it at a path of the user's files.
    pub(in super::super) put: &'a mut dyn FnMut(&Nextcloud, &str) -> Result<(), NextcloudError>,
}

/// Why a file wasn't shared.
#[derive(Debug, PartialEq, Eq)]
pub(in super::super) enum Unshared {
    /// The server said no, or was never asked: nothing was made.
    Refused(NextcloudError),
    /// Asked, and no sure answer came: the room was looked through and doesn't have it.
    NotThere(NextcloudError),
    /// Asked, no sure answer came, and the room can't be read: it may be there.
    Unknown(NextcloudError),
    /// Asked, no sure answer came, and the server took the file: its message may come yet.
    AtIt(NextcloudError),
}

impl Unshared {
    /// What the server, or the network, said.
    pub(in super::super) fn why(self) -> NextcloudError {
        match self {
            Unshared::Refused(e) | Unshared::NotThere(e) | Unshared::Unknown(e) | Unshared::AtIt(e) => e,
        }
    }

    /// The same as it is told to the user: what may come yet is said to.
    pub(in super::super) fn told(self) -> NextcloudError {
        if let Unshared::AtIt(_) = self { maybe() } else { self.why() }
    }
}

fn maybe() -> NextcloudError {
    NextcloudError::Failed(PARCEL_MAYBE.into())
}

impl<'a> Places<'a> {
    /// The places of a room (its token, `federated`: on another server) for files called `names`, that
    /// go in this thread of it if there is one.
    pub(in super::super) fn new(
        n: &'a Nextcloud,
        caps: &'a NextcloudCaps,
        (token, thread): (&'a str, Option<i64>),
        federated: bool,
        names: Vec<String>,
    ) -> Places<'a> {
        Places {
            n,
            token,
            thread,
            looked: false,
            names,
            apart: caps.subfolders && !federated,
            attachments: &caps.attachments_folder,
            waiting: None,
            flat: None,
        }
    }

    /// `item` put on the server, unless a try before did and it is there still, or the server took it.
    pub(in super::super) fn put(&mut self, going: &mut Going, item: &mut Item<'_>) -> Result<(), NextcloudError> {
        if !self.looked {
            self.thread_there()?;
            self.looked = true;
        }
        if let Some(put) = going.made.at.clone() {
            if self.n.dav_exists(&put.path)? {
                return Ok(());
            }
            if put.draft && going.made.shared && going.at_it() {
                return Err(maybe());
            }
        }
        going.made.at = None;
        if self.waiting()?.is_none() {
            return self.put_flat(going, item);
        }
        let path = format!("{}/{}", self.waiting.as_deref().unwrap_or_default(), draft_name(item.name));
        (item.put)(self.n, &path)?;
        going.made.at = Some(Put { path, draft: true });
        Ok(())
    }

    /// The thread the files go in is there, when they go in one.
    fn thread_there(&self) -> Result<(), NextcloudError> {
        self.thread.map_or(Ok(()), |thread| self.n.talk_thread_there(self.token, thread))
    }

    /// The folder where the files wait; none when they go flat.
    fn waiting(&mut self) -> Result<Option<&str>, NextcloudError> {
        if self.apart && self.waiting.is_none() {
            match self.n.talk_draft(self.token, &self.names) {
                Ok(folder) => self.waiting = Some(folder),
                // Set otherwise since it was asked, or an answer that can't be used (a folder out
                // of the user's files): as on any other server.
                Err(NextcloudError::Refused { status: 404 | 405 | 501, .. } | NextcloudError::Failed(_)) => {
                    log::info!("nextcloud: the room's files can't be kept apart: shared from the attachments folder");
                    self.apart = false;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(self.waiting.as_deref().filter(|_| self.apart))
    }

    fn put_flat(&mut self, going: &mut Going, item: &mut Item<'_>) -> Result<(), NextcloudError> {
        let folder = match &self.flat {
            Some(folder) => folder.clone(),
            None => self.flat.insert(self.n.folder_made(self.attachments)?).clone(),
        };
        let path = self.n.free_place(&folder, item.name)?;
        (item.put)(self.n, &path)?;
        going.made.at = Some(Put { path, draft: false });
        Ok(())
    }

    /// `item`, put before by [`put`](Self::put), shared in the room with what `meta` says of it.
    /// Its try is `sent` once it is known to be there.
    pub(in super::super) fn share(&mut self, going: &mut Going, item: &mut Item<'_>, meta: &ShareMeta) -> Result<(), Unshared> {
        let asked = going.made.shared;
        if let Err(e) = self.thread_there() {
            return self.unsure(going, e, asked);
        }
        if let Some(Put { path, draft: true }) = going.made.at.clone() {
            // Not asked when an earlier file learned that the server doesn't, after all.
            if self.apart {
                going.made.shared = true;
                match self.n.talk_publish(self.token, &path, item.name, &going.made.reference, meta) {
                    Ok(()) => {
                        going.sent = true;
                        return Ok(());
                    }
                    Err(NextcloudError::Refused { status: status @ (404 | 422 | 501), .. }) => {
                        // Moved by the try before, whose answer was lost: looked for once more.
                        if asked && self.found(going)? {
                            return Ok(());
                        }
                        if asked && self.taken(going) {
                            return Err(Unshared::AtIt(NextcloudError::Refused { status, message: status.to_string() }));
                        }
                        self.apart = status != 501;
                        // It may be the thread that isn't there any more.
                        if let Err(e) = self.thread_there() {
                            return self.unsure(going, e, asked);
                        }
                    }
                    Err(e) => return self.unsure(going, e, asked),
                }
            }
            self.n.talk_draft_dropped(&path);
            (going.made.at, going.made.shared) = (None, asked);
        }
        if going.made.at.is_none() {
            self.put_flat(going, item).map_err(Unshared::Refused)?;
        }
        let path = going.made.at.as_ref().map(|p| p.path.clone()).unwrap_or_default();
        going.made.shared = true;
        match self.n.talk_share(self.token, &path, &going.made.reference, meta) {
            Ok(()) => {
                going.sent = true;
                Ok(())
            }
            Err(e) => self.unsure(going, e, asked),
        }
    }

    /// Whether the room has what a try before asked for; an error when it can't be known.
    fn found(&self, going: &mut Going) -> Result<bool, Unshared> {
        going.sent = going.is_there(self.n).map_err(Unshared::Unknown)?;
        Ok(going.sent)
    }

    /// Whether the file that waited was taken by the server, which may be at it still.
    fn taken(&self, going: &mut Going) -> bool {
        let waited = going.made.at.as_ref().filter(|p| p.draft).map(|p| p.path.clone());
        waited.is_some_and(|path| self.n.dav_exists(&path) == Ok(false)) && going.at_it()
    }

    /// The share was answered by `e`, or not at all: gone all the same, or why not. `asked`: a try
    /// before this one asked for it too, and its answer was lost.
    fn unsure(&self, going: &mut Going, e: NextcloudError, asked: bool) -> Result<(), Unshared> {
        let refused = matches!(
            e,
            NextcloudError::Refused { status: 400..=499, .. } | NextcloudError::SignIn | NextcloudError::TooBig | NextcloudError::ThreadGone
        );
        if refused && !asked {
            going.made.shared = false;
            // A sign-in made again shares what is there; what was refused won't be.
            if let Some(Put { path, draft: true }) = going.made.at.as_ref().filter(|_| e != NextcloudError::SignIn) {
                self.n.talk_draft_dropped(path);
                going.made.at = None;
            }
            return Err(Unshared::Refused(e));
        }
        match going.is_there(self.n) {
            Ok(true) => {
                going.sent = true;
                Ok(())
            }
            Ok(false) if self.taken(going) => Err(Unshared::AtIt(e)),
            Ok(false) => Err(Unshared::NotThere(e)),
            Err(_) => Err(Unshared::Unknown(e)),
        }
    }
}
