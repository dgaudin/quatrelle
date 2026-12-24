// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a Teams conversation asks of the window. A file shared in it, once the engine has saved
//! it: opened with the system's app, or, when its name could run a program or its kind is
//! unknown, its folder shown instead. What its box asks for ([`TeamsAct`]): files picked in the
//! system's file dialog, dropped on it, or copied in the system's file manager and pasted, or a
//! screenshot pasted, to go with the message being written: the box holds them, and nothing is sent
//! before Enter. What of the files sent together to a Talk conversation wasn't shared goes back in
//! its box; an agent's is said by a notice instead. So is, by its conversation and its thread, a message
//! that isn't sent after all while neither is on screen. Webex's conversations ask for the same things of
//! the window, and, on the user's click, for its application to be opened at someone: the link is the
//! engine's, made of an address, checked again where it is opened (`app/webex.rs`).
//!
//! What is hostile here: the file and its name are a stranger's. A program is never started from
//! here (the engine says which files could run: `teams_could_run`); the path is the engine's,
//! inside the user's own folder of files handed to other apps, and the system is handed it as it
//! is (the launching rules are `Services::open_path`'s). The name is said on one line, without
//! control or bidi characters, cut at [`NAME_MAX`]. A file removed since it was saved (the engine
//! hands it again at the next "Open") isn't handed over: the engine is told (`teams.fileGone`),
//! which downloads it again when an Open handed it, else it is said. The files picked and the
//! screenshot pasted are the user's: looked at, or written to a file of the user's own, by the box
//! (`writing/attach.rs`).

use quatrelle_engine::model::pim::teams::{is_bidi, one_line};
use quatrelle_engine::{ChatService, TeamsOpen, TeamsSaved, teams_open};

use super::*;
use crate::conversations::TeamsAct;
use crate::conversations::writing::looking;
use crate::conversations::writing::voice::engine;
use crate::panes::talk::threads;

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

impl MailApp {
    /// What a conversation's box asked for: the system's file dialog (asked without waiting: its
    /// answer comes back here), whose files go with `chat`'s message; or a screenshot pasted in it,
    /// the picture egui handed over (the clipboard isn't read again). Nothing in the browser,
    /// which has no files.
    pub(crate) fn teams_act(&mut self, a: TeamsAct) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        match a {
            TeamsAct::Attach { chat } => {
                let again = Action::Teams(TeamsAct::Attach { chat: chat.clone() });
                // They wait in the box they were picked for, whatever conversation is open by now.
                if let Some(paths) = self.file_answer(FileAsk::Attach, again) {
                    conversations::add_files(conversations::draft(&mut self.ui.conversations, &chat), paths);
                }
            }
            TeamsAct::SaveShared { service, message, attachment, name, unscanned } => {
                let again = Action::Teams(TeamsAct::SaveShared {
                    service,
                    message: message.clone(),
                    attachment: attachment.clone(),
                    name: name.clone(),
                    unscanned,
                });
                let suggested = quatrelle_engine::mime::sanitize_filename(&name);
                if let Some(to) = self.file_answer_one(FileAsk::Save(suggested), again) {
                    let mut params = json!({"message": message, "attachment": attachment, "to": to.to_string_lossy()});
                    if let Some(o) = params.as_object_mut().filter(|_| unscanned) {
                        o.insert("unscanned".into(), json!(true));
                    }
                    let command = match service {
                        ChatService::Teams | ChatService::Talk => "talk.download",
                        ChatService::Webex => "webex.download",
                    };
                    if let Err(e) = self.session.run(command, &params) {
                        self.session.notice(e.to_string(), true);
                    }
                }
            }
            TeamsAct::Files { chat, paths } => conversations::add_files(conversations::draft(&mut self.ui.conversations, &chat), paths),
            TeamsAct::Clipboard { chat } => {
                let files = self.services.clipboard_files();
                conversations::pasted(conversations::draft(&mut self.ui.conversations, &chat), files);
            }
            TeamsAct::Paste { chat, png } => conversations::add_picture(conversations::draft(&mut self.ui.conversations, &chat), &png),
        }
    }

    /// The files the engine saved for the window since the last frame, each handed on once; and those
    /// that go the other way: pasted in the box that has the keyboard without egui knowing, and what
    /// wasn't shared of those sent together, back in its box. And the files looked at since, with their
    /// message.
    pub(crate) fn teams_files(&mut self) {
        let open = self.box_on_screen();
        for (chat, thread) in looking::settle(&mut self.ui.conversations, open.as_deref()) {
            self.say_of(&chat, thread.as_deref(), tl!("This message couldn't be sent"));
        }
        while let Some(saved) = self.session.take_teams_saved() {
            self.teams_saved(saved);
        }
        while let Some(saved) = self.session.take_webex_saved() {
            crate::panes::talk::file_saved(&mut self.session, &mut *self.services, saved);
        }
        if let Some(link) = self.session.take_webex_app_link() {
            self.open_webex_app(&link);
        }
        // Asked every frame: it tells what was pressed since the last, and the box says every time it
        // is drawn that it has the keyboard.
        let pressed = self.services.pasted_unseen();
        if let Some(chat) = self.ui.conversations.sendings.pasting.take().filter(|_| pressed) {
            self.teams_act(TeamsAct::Clipboard { chat });
        }
        while let Some(left) = engine::parcel_left(&mut self.session) {
            let open = self.session.talk_chats.open.clone();
            conversations::give_back(&mut self.ui.conversations, open.as_deref(), &left);
            let thread = left.params.get("thread").and_then(Value::as_str);
            self.say_if_away(&left.chat, thread, tl!("These files couldn't be shared"));
        }
        while let Some(unsent) = self.session.take_talk_unsent() {
            self.say_if_away(&unsent.chat, unsent.thread.as_deref(), tl!("This message couldn't be sent"));
        }
        while let Some(left) = self.session.take_talk_parcel_unshared() {
            let thread = left.params.get("thread").and_then(Value::as_str);
            self.say_of(&left.chat, thread, &conversations::unshared(&left));
        }
    }

    /// What the box of a conversation of Teams' or of Webex's asked for (`id`, a command of that service's),
    /// run: refused, a message or an edit goes back in the box, why said under it in the interface's
    /// language (not a notice). A conversation of Webex's that was there already takes the place of the new
    /// one that asked for it; how one of Teams' ends is told by the name it is given here.
    pub(super) fn box_asks(&mut self, id: &'static str, p: &Value) {
        match self.session.run(id, p) {
            Ok(v) if id == "webex.startWith" && v.get("chat").is_some_and(Value::is_string) => {
                conversations::new_chat::webex_found_there(&mut self.ui.conversations);
            }
            Ok(v) if id == "teams.create" => conversations::new_chat::taken(&mut self.ui.conversations, &v),
            Ok(_) => {}
            Err(e) => {
                log::info!("{id}: {e}");
                let service = id.split_once('.').and_then(|(code, _)| ChatService::from_code(code));
                let open = service.and_then(|service| self.session.chat_open(service));
                conversations::refused(&mut self.ui.conversations, open, id, p, &e);
            }
        }
    }

    /// The conversation whose box is on screen, or the new one's; none behind the File page or another
    /// module.
    fn box_on_screen(&self) -> Option<String> {
        let (s, c) = (&self.session, &self.ui.conversations);
        let (new, open) = match s.module {
            _ if self.ui.backstage.is_some() => return None,
            Module::Talk => (c.new_talk.as_ref().map(|_| conversations::NEW_TALK), &s.talk_chats.open),
            Module::Conversations => (c.new_chat.as_ref().map(|_| conversations::NEW), &s.teams.open),
            Module::Webex => (c.new_webex.as_ref().map(|_| conversations::NEW_WEBEX), &s.webex_chats.open),
            _ => return None,
        };
        new.map(str::to_string).or_else(|| open.clone())
    }

    /// `what`, back in the box of conversation `chat`, or of its `thread`: said in a notice too, with
    /// their names, when that box isn't on screen.
    pub(super) fn say_if_away(&mut self, chat: &str, thread: Option<&str>, what: &str) {
        if threads::away(&self.session, chat, thread) {
            self.say_of(chat, thread, what);
        }
    }

    /// `what`, said in a notice with the name of conversation `chat` and of its `thread`, when it has one.
    fn say_of(&mut self, chat: &str, thread: Option<&str>, what: &str) {
        let row = || self.session.teams.row(chat).or_else(|| self.session.webex_chats.row(chat));
        let named = || row().map(|r| plain(&r.name)).filter(|n| !n.is_empty());
        let said = match threads::place_name(&self.session, chat, thread).or_else(named) {
            Some(place) => format!("{place}: {what}"),
            None => what.to_string(),
        };
        self.session.notice(said, true);
    }

    /// One saved file: opened by the system's app, or, when it could run a program, its folder
    /// shown with a notice saying so. A file no longer there isn't handed to the system: the engine
    /// is told, and asks it again when an Open handed it (the card says it downloads); else it is
    /// said (the mail's sentence).
    pub(crate) fn teams_saved(&mut self, saved: TeamsSaved) {
        let name = plain(&saved.name);
        let path = std::path::PathBuf::from(&saved.path);
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(e) = std::fs::metadata(&path) {
            let again = self.session.run("teams.fileGone", &json!({"path": saved.path}));
            if !again.is_ok_and(|v| v["asked"] == true) {
                self.session.notice(tf!("{name} could not be opened: {error}", name = name, error = e), true);
            }
            return;
        }
        let (target, opens) = match (saved.open, path.parent()) {
            (true, _) => (path.clone(), TeamsOpen::Opened),
            (false, Some(folder)) => (folder.to_path_buf(), teams_open(&saved.name)),
            (false, None) => return,
        };
        match self.services.open_path(&target) {
            Ok(()) if opens != TeamsOpen::Opened => {
                // The mail's sentence for a file that could run, this one's for a kind Quatrelle
                // doesn't know; the name said apart before it.
                let said = match opens {
                    TeamsOpen::Unknown => tl!("Quatrelle doesn't know this kind of file: it is shown in its folder, not opened."),
                    _ => tl!("This file could run a program: it is shown in its folder, not opened."),
                };
                self.session.notice(format!("{name}: {said}"), false)
            }
            Ok(()) => {}
            Err(e) => self.session.notice(tf!("{name} could not be opened: {error}", name = name, error = e), true),
        }
    }
}
