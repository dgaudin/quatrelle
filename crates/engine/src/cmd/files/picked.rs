// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contacts file picked in a browser, which has no path: `file.open` and `file.add` on its bytes
//! as they are. A command's params would hold a number for each byte, hundreds of megabytes for
//! the longest file, which a page never gives back.

use super::*;

impl Session {
    /// What the contacts file `name` (`.csv` or `.vcf`), made of `bytes`, would add: `file.open`'s
    /// answer. Nothing is added.
    pub fn open_picked(&mut self, name: &str, bytes: &[u8], into: FileInto<'_>) -> CmdResult {
        self.with_picked(name, bytes, into, open_csv_bytes, open_card_bytes)
    }

    /// Add its people, once the user agreed to: `file.add`'s answer.
    pub fn add_picked(&mut self, name: &str, bytes: &[u8], into: FileInto<'_>) -> CmdResult {
        self.with_picked(name, bytes, into, add_csv, add_card_bytes)
    }

    /// Read a picked file as its kind is, held to the most bytes read, a panic made an error as
    /// [`Session::run`] does.
    fn with_picked(&mut self, name: &str, bytes: &[u8], into: FileInto<'_>, csv: Reader, cards: Reader) -> CmdResult {
        self.stir();
        let name = name.trim();
        let read = match Kind::of(name, bytes) {
            Kind::ContactsCsv => csv,
            Kind::Contacts => cards,
            _ => return Err(CmdError::Params(format!("{name} is not a contacts file"))),
        };
        if bytes.len() as u64 > MAX_PIM {
            return Err(CmdError::Params(format!("{name} is too big")));
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(self, name, bytes, into))).unwrap_or_else(|_| {
            log::error!("reading a picked contacts file panicked");
            crate::PANICS_CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Err(CmdError::Failed(format!("{name} can't be read")))
        })
    }
}

type Reader = fn(&mut Session, &str, &[u8], FileInto<'_>) -> CmdResult;

fn open_csv_bytes(s: &mut Session, name: &str, bytes: &[u8], into: FileInto<'_>) -> CmdResult {
    open_csv(s, name, "", bytes, into)
}

fn open_card_bytes(s: &mut Session, name: &str, mut bytes: &[u8], into: FileInto<'_>) -> CmdResult {
    open_cards(s, name, "", &mut bytes, into)
}

fn add_card_bytes(s: &mut Session, name: &str, mut bytes: &[u8], into: FileInto<'_>) -> CmdResult {
    add_cards(s, name, &mut bytes, into)
}
