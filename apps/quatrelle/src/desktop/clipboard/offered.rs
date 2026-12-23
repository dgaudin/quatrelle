// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the X11 clipboard offers, asked before it's read (Linux and the BSDs, where arboard reads
//! the clipboard through X11, XWayland's on a Wayland desktop). A paste asked for text or HTML
//! first, then a picture; a program that offers a picture alone (xclip, Flameshot's Qt) answers
//! a request for another kind with the picture, which for a screenshot comes in pieces (INCR).
//! arboard turns that down and leaves the transfer half done, and the picture's own request then
//! got nothing: a screenshot copied with xclip was never pasted. Asked first, only what's
//! offered is read.

#[cfg(all(unix, not(target_os = "macos")))]
use std::time::{Duration, Instant};

/// A kind of content a paste reads.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    /// Windows reads a copied page its own way, without asking.
    #[cfg_attr(windows, allow(dead_code))]
    Html,
    Picture,
    /// Files copied in a file manager (`files.rs`).
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
    Files,
}

/// How long a paste waits for the clipboard's owner to say what it offers.
#[cfg(all(unix, not(target_os = "macos")))]
const WAIT: Duration = Duration::from_millis(250);

/// The kinds of content the clipboard's owner offers, of those a paste reads (plain text is
/// read by egui itself, without this asking).
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Offered {
    html: bool,
    picture: bool,
    files: bool,
}

/// The names of the targets each kind is read as (arboard's, `platform/linux/x11.rs`).
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
const HTML: &[&str] = &["text/html"];
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
const FILES: &[&str] = &["text/uri-list"];
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
const PICTURE: &[&str] = &["image/png", "image/jpeg", "image/bmp", "image/gif", "image/tiff", "image/x-ms-bmp", "image/vnd.microsoft.icon"];

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
impl Offered {
    /// From the names of the targets offered.
    fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Offered {
        let mut o = Offered::default();
        for name in names {
            o.html |= HTML.contains(&name);
            o.picture |= PICTURE.contains(&name);
            o.files |= FILES.contains(&name);
        }
        o
    }

    /// What the clipboard offers: `None` when it can't be told (no X display, no owner, one that
    /// doesn't answer in time), and everything is read as before.
    #[cfg(all(unix, not(target_os = "macos")))]
    fn ask() -> Option<Offered> {
        let deadline = Instant::now() + WAIT;
        let (tx, rx) = std::sync::mpsc::channel();
        // x11rb's replies wait without a limit: on a thread of its own, left to a stuck owner.
        std::thread::Builder::new()
            .name("clipboard targets".into())
            .spawn(move || {
                let _ = tx.send(targets(deadline));
            })
            .ok()?;
        let names = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok().flatten()?;
        Some(Offered::of(names.iter().map(String::as_str)))
    }

    fn has(self, kind: Kind) -> bool {
        match kind {
            Kind::Html => self.html,
            Kind::Picture => self.picture,
            Kind::Files => self.files,
        }
    }
}

/// Whether `kind` is worth asking the clipboard for: offered, or what's offered isn't known.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn worth(offered: Option<Offered>, kind: Kind) -> bool {
    offered.is_none_or(|o| o.has(kind))
}

/// Whether the clipboard may hold `kind`, its owner asked.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn may_hold(kind: Kind) -> bool {
    worth(Offered::ask(), kind)
}

/// The names of the clipboard's targets, asked of its owner (`TARGETS`).
#[cfg(all(unix, not(target_os = "macos")))]
fn targets(deadline: Instant) -> Option<Vec<String>> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, WindowClass};
    /// The most targets read: an owner offers a few dozen at most.
    const MOST: u32 = 256;
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let atom = |name: &[u8]| conn.intern_atom(false, name).ok()?.reply().ok().map(|r| r.atom);
    let (clipboard, wanted, property) = (atom(b"CLIPBOARD")?, atom(b"TARGETS")?, atom(b"QUATRELLE_CLIPBOARD_TARGETS")?);
    if conn.get_selection_owner(clipboard).ok()?.reply().ok()?.owner == x11rb::NONE {
        return None;
    }
    let window = conn.generate_id().ok()?;
    let aux = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
    conn.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, x11rb::COPY_FROM_PARENT, &aux).ok()?;
    conn.convert_selection(window, clipboard, wanted, property, x11rb::CURRENT_TIME).ok()?;
    conn.flush().ok()?;
    while Instant::now() < deadline {
        let Some(event) = conn.poll_for_event().ok()? else {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        };
        let Event::SelectionNotify(e) = event else { continue };
        if e.requestor != window || e.selection != clipboard || e.target != wanted || e.property == x11rb::NONE {
            return None;
        }
        let reply = conn.get_property(true, window, property, AtomEnum::ATOM, 0, MOST).ok()?.reply().ok()?;
        // A whole list of atoms, or nothing known.
        if reply.bytes_after != 0 || reply.format != 32 || reply.type_ != u32::from(AtomEnum::ATOM) {
            return None;
        }
        let atoms: Vec<u32> = reply.value32()?.collect();
        let names = atoms.iter().map(|a| conn.get_atom_name(*a).ok()?.reply().ok().map(|n| String::from_utf8_lossy(&n.name).into_owned()));
        return names.collect();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// xclip with a picture, a text editor, a browser's selection.
    #[test]
    fn what_each_owner_offers_is_told_apart() {
        let picture = Offered::of(["TARGETS", "image/png"]);
        assert!(picture.picture && !picture.html);
        let text = Offered::of(["TARGETS", "UTF8_STRING", "STRING", "TEXT"]);
        assert!(!text.picture && !text.html);
        let page = Offered::of(["text/html", "text/plain;charset=utf-8"]);
        assert!(page.html && !page.picture);
        let files = Offered::of(["text/uri-list", "UTF8_STRING", "text/plain;charset=utf-8"]);
        assert!(files.files && !files.html && !files.picture && !text.files && !page.files);
    }

    /// What isn't offered isn't asked for; when what's offered can't be told, everything is.
    #[test]
    fn only_what_is_offered_is_read() {
        let picture = Some(Offered::of(["TARGETS", "image/png"]));
        assert!(!worth(picture, Kind::Html), "html of a picture");
        assert!(worth(None, Kind::Html), "html of what can't be told");
        assert!(worth(None, Kind::Picture), "picture of what can't be told");
        assert!(!worth(Some(Offered::of(["UTF8_STRING"])), Kind::Html));
        assert!(worth(Some(Offered::of(["image/png"])), Kind::Picture));
        assert!(worth(Some(Offered::of(["text/html"])), Kind::Html));
    }
}
