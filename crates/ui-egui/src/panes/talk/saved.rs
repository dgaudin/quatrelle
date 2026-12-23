// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the window does with the files of a Talk conversation once the engine has them: a file
//! saved to be opened is handed to the system's app (or, when its name could run a program or its
//! kind is unknown, its folder is shown with the reason said); a file saved where the user said is
//! only said; a failure is said as a notice in the interface's language.
//!
//! What is hostile here: the name is a stranger's, said on one line without bidi or control
//! characters, cut at [`NAME_MAX`]; the path is the engine's (inside the user's own folder of
//! files handed to other apps, or the place the user chose) and the system is handed it as it is
//! (the launching rules are `Services::open_path`'s). A file removed since it was saved isn't
//! handed over: it is said. Only fixed sentences are translated; any other word of a failure is
//! never drawn (it could be a server's).

use quatrelle_engine::model::pim::talk::{FILES_FEDERATED, PARCEL_SAID};
use quatrelle_engine::model::pim::teams::{is_bidi, one_line};
use quatrelle_engine::sample::SAMPLE_NO_SERVER;
use quatrelle_engine::{Session, TalkSaved, TalkSavedHow, TeamsOpen};

use crate::Services;

/// The most characters of a name said in a notice.
const NAME_MAX: usize = 80;

/// A name as a notice says it: on one line, without bidi characters, at most [`NAME_MAX`] long.
fn plain(name: &str) -> String {
    let line: String = one_line(name).chars().filter(|&c| !is_bidi(c)).collect();
    if line.chars().count() > NAME_MAX {
        let cut: String = line.chars().take(NAME_MAX - 1).collect();
        format!("{cut}…")
    } else {
        line
    }
}

/// The files the engine has for the window, each handed on once; what failed said.
pub(crate) fn handle(s: &mut Session, services: &mut dyn Services) {
    while let Some(saved) = s.take_talk_saved() {
        one(s, services, saved);
    }
    if let Some(why) = s.take_talk_file_error() {
        s.notice(file_why_text(&why), true);
    }
}

/// One file the engine has, of Talk's or of Webex's: opened, or said.
pub(crate) fn one(s: &mut Session, services: &mut dyn Services, saved: TalkSaved) {
    let name = plain(&saved.name);
    let path = std::path::PathBuf::from(&saved.path);
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(e) = std::fs::metadata(&path) {
        return s.notice(tf!("{name} could not be opened: {error}", name = name, error = e), true);
    }
    let (target, opens) = match saved.how {
        TalkSavedHow::SavedAs => return s.notice(tf!("{name} was saved", name = name), false),
        TalkSavedHow::Open => (path.clone(), TeamsOpen::Opened),
        TalkSavedHow::Folder(why) => match path.parent() {
            Some(folder) => (folder.to_path_buf(), why),
            None => return,
        },
    };
    match services.open_path(&target) {
        Ok(()) if opens != TeamsOpen::Opened => {
            let said = match opens {
                TeamsOpen::Unknown => tl!("Quatrelle doesn't know this kind of file: it is shown in its folder, not opened."),
                _ => tl!("This file could run a program: it is shown in its folder, not opened."),
            };
            s.notice(format!("{name}: {said}"), false)
        }
        Ok(()) => {}
        Err(e) => s.notice(tf!("{name} could not be opened: {error}", name = name, error = e), true),
    }
}

/// Why a file wasn't sent or saved, in the interface's language: the sentences the worker and the
/// engine say. Any other words are never drawn.
pub(crate) fn file_why_text(why: &str) -> String {
    let said = match why {
        "This file is bigger than Quatrelle takes" => tl!("This file is bigger than Quatrelle takes"),
        FILES_FEDERATED => tl!("Files can't be shared in a conversation on another server: this server's Talk doesn't allow it"),
        SAMPLE_NO_SERVER => tl!("Not available: the sample mailbox has no server."),
        "Sign in to Nextcloud again" => tl!("Sign in to Nextcloud again"),
        "Nextcloud can't be reached right now" => tl!("Nextcloud can't be reached right now"),
        "The Nextcloud server is busy; try again in a moment" => tl!("The Nextcloud server is busy; try again in a moment"),
        "This conversation is no longer there" => tl!("This conversation is no longer there"),
        "Too many files are going up or down: wait for one to end" => tl!("Too many files are going up or down: wait for one to end"),
        "A file of that name is on the server already" | "Every numbered name of this file is taken on the server" => {
            tl!("A file of that name is on the server already")
        }
        "The file couldn't be saved: it can't be written there"
        | "The file couldn't be saved: every numbered name is taken"
        | "The file couldn't be saved" => {
            tl!("The file couldn't be saved on this computer")
        }
        "The file couldn't be read" | "This isn't a file" => tl!("The file couldn't be read"),
        "Nextcloud answered 404: This file isn't on the server" => tl!("This file isn't on the server any more"),
        "Nextcloud answered 507: There isn't enough room on the server" => tl!("There isn't enough room on the server"),
        w if PARCEL_SAID.contains(&w) => tl!(w),
        w => {
            let code = w.strip_prefix("Nextcloud answered ").and_then(|r| r.split(':').next());
            return match code.filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_digit())) {
                Some(code) => tf!("Nextcloud answered with an error ({status})", status = code),
                None => tl!("The file couldn't be sent or saved: try again later").to_string(),
            };
        }
    };
    said.to_string()
}
