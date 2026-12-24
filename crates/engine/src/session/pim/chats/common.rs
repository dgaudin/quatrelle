// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is asked alike of every service that has conversations ([`ChatService`]): its names, its
//! module, a row of its list, the conversation open, and what may be done to one of the user's own
//! messages. The screen, the reminders and the notifications ask here, whichever the service is.
//!
//! Each answer is a `match` that names every service, without a catch-all: one more doesn't compile
//! until it has its own, and never passes for another.

use quatrelle_mime::Typed;
use quatrelle_model::pim::teams::{ChatMessage, ChatRow, OutKind, Outgoing};
use serde::{Deserialize, Serialize};

use super::super::*;

/// The conversations of which service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatService {
    Talk,
    Teams,
    Webex,
}

impl ChatService {
    pub const ALL: [ChatService; 3] = [ChatService::Talk, ChatService::Teams, ChatService::Webex];

    /// The name it is written by: before the dot of its commands (`talk.send`), at the head of its
    /// reminders' keys.
    pub fn code(self) -> &'static str {
        match self {
            ChatService::Talk => "talk",
            ChatService::Teams => "teams",
            ChatService::Webex => "webex",
        }
    }

    pub fn from_code(code: &str) -> Option<ChatService> {
        Self::ALL.into_iter().find(|s| s.code() == code)
    }

    /// Its name, in English (the screen translates it).
    pub fn name(self) -> &'static str {
        match self {
            ChatService::Talk => "Talk",
            ChatService::Teams => "Teams",
            ChatService::Webex => "Webex",
        }
    }

    /// The module its conversations are shown in.
    pub fn module(self) -> Module {
        match self {
            ChatService::Talk => Module::Talk,
            ChatService::Teams => Module::Conversations,
            ChatService::Webex => Module::Webex,
        }
    }

    /// The service whose conversations `module` shows; none for a module that has none.
    pub fn of_module(module: Module) -> Option<ChatService> {
        Self::ALL.into_iter().find(|s| s.module() == module)
    }
}

/// The edit or the deletion of message `message` going out among `outgoing`, as it is drawn under the
/// message ("Editing…", "Not deleted"…): the last of them, a deletion before any edit.
pub fn chat_change_in<'a>(outgoing: &'a [Outgoing], message: &str) -> Option<&'a Outgoing> {
    let last = |of: fn(&OutKind) -> bool| outgoing.iter().rev().find(|o| of(&o.what) && o.what.message() == Some(message));
    last(|k| matches!(k, OutKind::Delete { .. })).or_else(|| last(|k| matches!(k, OutKind::Edit { .. })))
}

/// Whether the last messages of the open conversation are on screen, as the window that draws them says:
/// what is out of sight isn't read, and is announced. Without a window that says so, the conversation open
/// is taken as shown to its end.
#[derive(Debug, Default)]
pub(super) struct EndShown(Option<Option<String>>);

impl EndShown {
    /// Whether they are, for `chat`: one just opened isn't until the window's next word.
    pub(super) fn of(&self, chat: &str) -> bool {
        self.0.as_ref().is_none_or(|said| said.as_deref() == Some(chat))
    }

    fn say(&mut self, chat: Option<&str>) {
        if self.0.as_ref().map(Option::as_deref) != Some(chat) {
            self.0 = Some(chat.map(str::to_string));
        }
    }
}

impl Session {
    /// The window draws the last messages of conversation `chat` of `service` (none: of no conversation, the
    /// open one being scrolled up), as it says each frame, before whether it has the focus.
    pub fn chat_end_shown(&mut self, service: ChatService, chat: Option<&str>) {
        match service {
            ChatService::Talk => self.talk_chats.end.say(chat),
            ChatService::Teams => self.teams.end.say(chat),
            ChatService::Webex => self.webex_chats.end.say(chat),
        }
    }

    /// The row of conversation `id` of `service`, listed or not; none for one it doesn't have.
    pub fn chat_row(&self, service: ChatService, id: &str) -> Option<&ChatRow> {
        match service {
            ChatService::Talk => self.talk_chats.row(id),
            ChatService::Teams => self.teams.row(id),
            ChatService::Webex => self.webex_chats.row(id),
        }
    }

    /// The conversation of `service` that is open (a row's id).
    pub fn chat_open(&self, service: ChatService) -> Option<&str> {
        match service {
            ChatService::Talk => self.talk_chats.open.as_deref(),
            ChatService::Teams => self.teams.open.as_deref(),
            ChatService::Webex => self.webex_chats.open.as_deref(),
        }
    }

    /// The edit or the deletion going out of message `message` of `service`'s open conversation
    /// ([`chat_change_in`]).
    pub fn chat_change_of(&self, service: ChatService, message: &str) -> Option<&Outgoing> {
        match service {
            ChatService::Talk => chat_change_in(&self.talk_chats.outgoing, message),
            ChatService::Teams => self.teams.change_of(message),
            ChatService::Webex => chat_change_in(&self.webex_chats.outgoing, message),
        }
    }

    /// Whether `m`, a message of `service`'s open conversation, is the user's own and can be edited
    /// now.
    pub fn chat_editable(&self, service: ChatService, m: &ChatMessage) -> bool {
        match service {
            ChatService::Talk => self.talk_reader().is_some_and(|me| self.talk_chats.editable(m, me, self.clock.now)),
            ChatService::Teams => self.teams.editable(m, &self.prefs.teams.object_id),
            ChatService::Webex => self.webex_editable(m),
        }
    }

    /// Whether `m`, a message of `service`'s open conversation, is the user's own and can be deleted
    /// now.
    pub fn chat_deletable(&self, service: ChatService, m: &ChatMessage) -> bool {
        match service {
            ChatService::Talk => self.talk_reader().is_some_and(|me| self.talk_chats.deletable(m, me, self.clock.now)),
            ChatService::Teams => self.teams.deletable(m, &self.prefs.teams.object_id),
            ChatService::Webex => self.webex_deletable(m),
        }
    }

    /// What the box loads to edit message `message` of `service`'s open conversation: the words of its
    /// edit going out when there is one, else its own. None when it can't be edited now, or when the
    /// box can't hold its words whole.
    pub fn chat_typed(&self, service: ChatService, message: &str) -> Option<Typed> {
        match service {
            ChatService::Talk => self.talk_typed(message),
            ChatService::Teams => {
                let m = self.teams.window.iter().find(|m| m.id == message)?;
                self.teams.editable(m, &self.prefs.teams.object_id).then(|| self.teams.typed_for(m)).flatten()
            }
            ChatService::Webex => {
                let m = self.webex_chats.message(message)?;
                self.webex_editable(m).then(|| self.webex_typed(message)).flatten()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A service left out of [`ChatService::ALL`] would be found by neither its code nor its module.
    #[test]
    fn a_service_is_found_by_its_code_and_by_its_module() {
        for service in ChatService::ALL {
            assert_eq!(ChatService::from_code(service.code()), Some(service));
            assert_eq!(ChatService::of_module(service.module()), Some(service));
            assert!(!service.name().is_empty());
        }
        let apart = |of: fn(ChatService) -> String| {
            let mut all: Vec<String> = ChatService::ALL.into_iter().map(of).collect();
            all.sort();
            all.dedup();
            all.len()
        };
        assert_eq!(apart(|s| s.code().into()), ChatService::ALL.len());
        assert_eq!(apart(|s| s.name().into()), ChatService::ALL.len());
        assert_eq!((ChatService::from_code("mail"), ChatService::from_code(""), ChatService::from_code("Talk")), (None, None, None));
        assert_eq!((ChatService::of_module(Module::Mail), ChatService::of_module(Module::Calendar)), (None, None));
    }

    /// The names already written in the settings (a reminder's key) and in the scripts stay as they are.
    #[test]
    fn the_names_written_stay() {
        assert_eq!((ChatService::Talk.code(), ChatService::Teams.code()), ("talk", "teams"));
        assert_eq!((ChatService::Talk.module(), ChatService::Teams.module()), (Module::Talk, Module::Conversations));
        assert_eq!((ChatService::Webex.code(), ChatService::Webex.module()), ("webex", Module::Webex));
    }
}
