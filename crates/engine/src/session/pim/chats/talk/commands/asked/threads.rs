// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the commands about a thread would do: one begun (its title and its first message, whole), one
//! renamed for everyone, how one tells of its replies; and the thread what is written goes in. A
//! thread is said by its title and its number; one that isn't known here can't be allowed. Its title
//! and how many replies it has are part of what was asked about: changed since, it is asked again.

use quatrelle_model::pim::talk::{THREAD_TITLE, thread_title};
use quatrelle_model::pim::teams::ThreadSummary;

use super::*;

impl<'a> Asked<'a> {
    /// `startThread`, `renameThread`, `notifyThread`.
    pub(super) fn of_a_thread(&mut self, verb: &str) {
        if verb == "startThread" {
            self.open_room();
            self.begins();
            return self.written();
        }
        let chat = self.room(false);
        self.params.push("thread");
        let Some(given) = self.needed("thread") else { return };
        self.thread(chat, given);
        if verb == "renameThread" {
            self.does(Does::RenamesThread);
            self.params.push("title");
            let Some(title) = self.needed("title") else { return };
            self.field(Field::ThreadTitle, title, THREAD_TITLE);
            if thread_title(title).is_err() {
                self.unknown("`title`");
            }
        } else {
            self.params.push("level");
            match self.needed("level").map(|l| (l, NotifyLevel::from_code(l))) {
                Some((_, Some(level))) => self.does(Does::NotifyThread(level)),
                Some((l, None)) => self.unknown(l),
                None => {}
            }
        }
    }

    /// The thread begun by what is written, by the param `title`.
    fn begins(&mut self) {
        self.params.push("title");
        let Some(title) = self.needed("title") else { return };
        self.say(Said::NewThread(short_line(title, THREAD_TITLE)));
        if thread_title(title).is_err() {
            self.unknown("`title`");
        }
    }

    /// Where what is written in `chat` goes, when that is a thread: the one the param `thread` names,
    /// the one of the message it answers or that this one begins, or, with `title`, the one it begins.
    pub(super) fn in_thread(&mut self, chat: Option<&str>, begins: bool) {
        self.params.push("thread");
        let is_open = chat.is_some() && self.s.talk_chats.open.as_deref() == chat;
        match self.v.get("thread") {
            None | Some(Value::Null) => {
                // An answer goes in the thread of what it answers, named or not.
                let answered = self.text("replyTo").and_then(|id| self.s.talk_chats.thread_of_answer(chat.filter(|_| is_open)?, id));
                if let Some(root) = answered {
                    self.in_the_open_one(chat, &root.to_string(), is_open);
                }
                if begins && self.v.get("title").is_some_and(|t| !t.is_null()) {
                    self.begins();
                }
            }
            Some(Value::String(given)) => self.in_the_open_one(chat, given, is_open),
            Some(_) => self.unknown("`thread`"),
        }
    }

    /// In the thread `given` of `chat`: only the one open takes what is written.
    fn in_the_open_one(&mut self, chat: Option<&str>, given: &str, is_open: bool) {
        self.thread(chat, given);
        if self.s.talk_chats.thread.as_ref().filter(|_| is_open).is_none_or(|t| t.root.to_string() != given) {
            self.unknown(given);
        }
    }

    /// The thread `given` of `chat`, by its title and its number.
    fn thread(&mut self, chat: Option<&str>, given: &str) {
        let number = given.parse::<i64>().ok().filter(|n| *n > 0);
        let known: Option<&ThreadSummary> = chat.zip(number).and_then(|(c, n)| self.s.talk_chats.thread_known(c, n));
        match known {
            Some(t) => {
                self.stamp.push(format!("{:?}", (&t.title, t.replies)));
                let title = short_line(t.title.as_deref().unwrap_or_default(), THREAD_TITLE);
                self.say(Said::Thread { title, id: short_line(&t.root, talk::MAX_NAME) });
            }
            None => self.unknown(given),
        }
    }
}
