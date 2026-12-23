// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the commands about a conversation itself would do: its settings, its people, one made or
//! joined, one left or taken away. A setting is said by what it does to the people, never by its
//! name.

use quatrelle_model::pim::talk::{RoomRule, RuleKey};

use super::*;

/// The params of `talk.configure` that say a setting.
const SETTINGS: [&str; 8] = ["guests", "password", "readOnly", "lobby", "until", "expiration", "mentionAll", "openTo"];

impl Asked<'_> {
    /// Those the `people` param names, as `account`'s directory gave them.
    pub(super) fn people(&mut self, account: &str) -> Vec<talk::TalkPick> {
        self.params.push("people");
        let given = self.v.get("people").and_then(Value::as_array).filter(|l| !l.is_empty());
        let Some(given) = given else {
            self.unknown("`people`");
            return Vec::new();
        };
        let mut picked = Vec::new();
        for one in given.iter().take(LISTED) {
            let source = one.get("source").and_then(Value::as_str).and_then(TalkSource::from_code);
            let id = one.get("id").and_then(Value::as_str);
            match (source, id) {
                (Some(source), Some(id)) => match self.s.talk_known(account, source, id) {
                    Some(p) => {
                        self.who(p.source, &p.name, &p.id);
                        picked.push(p);
                    }
                    None => self.unknown(id),
                },
                _ => self.unknown(&one.to_string()),
            }
        }
        if given.len() > LISTED {
            self.unknown("`people`");
        }
        let brings = |of: fn(TalkSource) -> bool| picked.iter().any(|p| of(p.source));
        if brings(|k| matches!(k, TalkSource::Group | TalkSource::Team)) {
            self.then.push(Said::Does(Does::GroupJoins));
        }
        if brings(|k| k == TalkSource::Email) {
            self.then.push(Said::Does(Does::GuestsMayJoin));
        }
        picked
    }

    /// The participant the `person` param numbers, in the conversation `chat`.
    pub(super) fn person(&mut self, chat: Option<&str>) -> Option<TalkSource> {
        self.params.push("person");
        let Some(n) = p::i64(self.v, "person") else {
            self.unknown("`person`");
            return None;
        };
        match chat.and_then(|c| self.s.talk_someone(c, n)) {
            Some(m) => {
                let source = m.source;
                self.who(source, &m.name, &m.id);
                Some(source)
            }
            None => {
                self.unknown(&n.to_string());
                None
            }
        }
    }

    pub(super) fn of_a_room(&mut self, verb: &str) {
        self.room(false);
        match verb {
            "setRead" => self.switch("read", Does::Read),
            "setFavorite" => self.switch("on", Does::Favorite),
            "setCalls" => self.switch("on", Does::Calls),
            "setArchived" => self.switch("on", Does::Archived),
            "setNotify" => {
                self.params.push("level");
                match self.needed("level").map(|l| (l, NotifyLevel::from_code(l))) {
                    Some((_, Some(level))) => self.does(Does::Notify(level)),
                    Some((l, None)) => self.unknown(l),
                    None => {}
                }
            }
            "rename" => {
                if let Some(name) = self.needed("name") {
                    self.field(Field::Name, name, talk::MAX_NAME);
                    self.params.push("name");
                }
            }
            "describe" => match p::str(self.v, "text") {
                Some(t) if t.trim().is_empty() => {
                    self.does(Does::NoDescription);
                    self.params.push("text");
                }
                _ => self.words("text"),
            },
            "clearHistory" => self.does(Does::Clears),
            "leave" => self.does(Does::Leaves),
            _ => self.does(Does::Deletes),
        }
    }

    /// A conversation made with a name alone, for a mail or not: anyone with its link joins it.
    pub(super) fn make(&mut self, verb: &str) {
        self.params.push("account");
        let given = p::str(self.v, "account");
        let made = match verb {
            "create" => self.needed("account").zip(self.needed("name")).map(|(a, n)| (a.to_string(), n.to_string())),
            "newWithMail" => self.s.talk_new_mail_account(given).ok().zip(self.needed("name")).map(|(a, n)| (a, n.to_string())),
            _ => self.s.talk_reply_room(p::str(self.v, "untitled")),
        };
        match made {
            Some((account, name)) => {
                self.field(Field::Name, &name, talk::MAX_NAME);
                self.params.extend(["name", "untitled"]);
                self.account(&account);
            }
            None if verb == "replyByTalk" => self.unknown("`account`"),
            None => self.unknown(given.unwrap_or("`account`")),
        }
        self.does(Does::OpenByLink);
        if let Some(intro) = self.text("intro") {
            self.goes(intro, "intro");
            self.params.push("intro");
        }
    }

    pub(super) fn invitation(&mut self) {
        self.params.extend(["account", "id"]);
        let (Some(account), Some(id)) = (self.needed("account"), p::i64(self.v, "id")) else {
            self.unknown("`id`");
            return;
        };
        match self.s.talk_chats.invitations.iter().find(|(a, i)| a == account && i.id == id) {
            Some((_, i)) => {
                self.say(Said::Invitation { inviter: bounded_name(&i.inviter), room: bounded_name(&i.room), server: bounded_name(&i.server) })
            }
            None => self.unknown(&id.to_string()),
        }
        self.account(account);
    }

    pub(super) fn join(&mut self, verb: &str) {
        let chat = self.room(verb == "joinCall");
        if verb == "joinRinging" {
            match chat.and_then(|c| self.s.talk_ring_of(c)) {
                Some(r) => self.say(Said::Caller { name: bounded_name(&r.caller), guest: r.guest }),
                None => self.unknown(chat.unwrap_or("`chat`")),
            }
        }
        match chat.and_then(|c| self.s.talk_link_of(c)) {
            Some(link) => {
                self.field(Field::Link, &link, talk::MAX_TEXT);
                self.does(Does::OpensBrowser);
            }
            None => self.unknown(chat.unwrap_or("`chat`")),
        }
    }

    /// What the one setting of `configure` does, and the settings as they are.
    pub(super) fn configure(&mut self) {
        let room = self.room(false).and_then(|c| self.s.talk_chats.room(c));
        let Ok(rule) = crate::cmd::rule_given(self.v) else {
            self.unknown("`guests`, `password`, `readOnly`, `lobby`, `expiration`, `mentionAll`, `openTo`");
            return;
        };
        self.params.extend(SETTINGS);
        if rule.key() == RuleKey::Guests {
            // What it becomes is said, not what it is.
            self.then.retain(|s| *s != Said::Does(Does::OpenByLink));
        }
        match &rule {
            RoomRule::Guests { on, password } => {
                self.does(Does::Guests(*on));
                if password.is_some() {
                    self.does(Does::PasswordSet(true));
                }
            }
            RoomRule::Password(password) => self.does(Does::PasswordSet(password.is_some())),
            RoomRule::ReadOnly(on) => self.does(Does::ReadOnly(*on)),
            RoomRule::Lobby { on: true, until } if *until > 0 => self.say(Said::LobbyUntil(*until)),
            RoomRule::Lobby { on, .. } => self.does(Does::Lobby(*on)),
            RoomRule::Expire(secs) => self.does(Does::Expire(*secs)),
            RoomRule::MentionAll(who) => self.does(Does::MentionAll(*who)),
            RoomRule::OpenTo(who) => self.does(Does::OpenTo(*who)),
        }
        if let Some(r) = room {
            let now = (&r.kind, r.has_password, r.read_only, r.lobby, r.lobby_until, r.expire_after, r.mentions_moderators, r.open_to, r.attributes);
            self.stamp.push(format!("{now:?}"));
        }
    }

    /// An open conversation joined: one of a list that was read.
    pub(super) fn join_room(&mut self) {
        self.params.extend(["account", "token", "password"]);
        let (account, token) = (self.needed("account"), self.needed("token"));
        match account.zip(token).and_then(|(a, t)| self.s.talk_chats.entering.listed_room(a, t)) {
            Some(r) => {
                self.say(Said::Room { name: bounded_name(&r.name), id: r.token.clone(), people: None });
                if r.public {
                    self.does(Does::OpenByLink);
                }
                self.stamp.push(format!("{r:?}"));
            }
            None => self.unknown(token.unwrap_or("`token`")),
        }
        if self.v.get("password").is_some_and(|x| !x.is_null()) {
            self.does(Does::WithPassword);
        }
        self.does(Does::Joins);
        if let Some(a) = account {
            self.account(a);
        }
    }

    /// The user's conversation with themself.
    pub(super) fn note(&mut self) {
        self.params.push("account");
        self.does(Does::OpensNote);
        let given = p::str(self.v, "account");
        match self.s.talk_note_account(given) {
            Ok(account) => {
                self.stamp.extend(self.s.talk_note_row(&account).map(str::to_string));
                self.account(&account);
            }
            Err(_) => self.unknown(given.unwrap_or("`account`")),
        }
    }
}
