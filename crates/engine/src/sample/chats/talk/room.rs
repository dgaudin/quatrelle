// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation of the studio's Talk ([`Room`]): what is said in it, its threads, polls and
//! people, and what its server would count of them. A text is read as the worker reads one.

use super::*;

/// The most characters of a pinned message's or a hit's line.
pub(super) const LINE: usize = 160;

/// A conversation as the studio's server would have it.
#[derive(Default)]
pub(super) struct Room {
    pub info: TalkRoom,
    /// Oldest first, the replies of its threads among them.
    pub messages: Vec<ChatMessage>,
    pub people: Vec<TalkMember>,
    /// Who reacted, to which message, with what.
    pub reacted: Vec<(String, String, Sender)>,
    pub threads: Vec<ThreadSummary>,
    pub polls: Vec<TalkPoll>,
    pub laters: Vec<TalkLater>,
    /// The messages pinned, the last pinned first.
    pub pinned: Vec<String>,
}

/// A person's status, as the server would say it; none for whoever shares none.
pub(super) fn status_of(id: &str) -> Option<TalkStatus> {
    let said = |kind, icon: &str, message: &str| TalkStatus { kind, icon: icon.into(), message: message.into(), clear_at: 0 };
    match id {
        "zoe" => Some(said(StatusKind::Online, "🎬", "In the edit suite")),
        "sam" => Some(said(StatusKind::Dnd, "", "")),
        "jun" => Some(said(StatusKind::Away, "☕", "Back in a moment")),
        "ana" => Some(said(StatusKind::Online, "🎧", "Mixing: write rather than call")),
        "ops" => Some(said(StatusKind::Offline, "", "")),
        _ => None,
    }
}

/// `text` as Talk writes it (someone named is `@"id"`) with the `objects` it shows, read as the
/// worker reads a message.
pub(super) fn read(text: &str, mut objects: Vec<RichObject>) -> TalkText {
    let mut shown = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("@\"") {
        shown.push_str(before);
        let named = after.split_once('"').and_then(|(id, tail)| Some((cast::ALL.iter().find(|w| w.id == id)?, tail)));
        match named {
            Some((who, tail)) => {
                let key = format!("mention-user{}", objects.len());
                shown.push_str(&format!("{{{key}}}"));
                objects.push(RichObject { key, kind: "user".into(), id: who.id.into(), name: who.name.into(), ..RichObject::default() });
                rest = tail;
            }
            None => {
                shown.push_str("@\"");
                rest = after;
            }
        }
    }
    shown.push_str(rest);
    talk_text(&shown, &objects, true)
}

pub(super) fn number(id: &str) -> i64 {
    id.parse().unwrap_or(0)
}

/// Who `sender` is, for a list of names; empty for no one.
pub(super) fn name_of(sender: &Sender) -> String {
    match sender {
        Sender::User { name, .. } | Sender::Guest { name, .. } | Sender::App { name, .. } | Sender::Federated { name, .. } => name.clone(),
        Sender::Deleted | Sender::Nobody => String::new(),
    }
}

pub(super) fn is_me(sender: &Sender) -> bool {
    matches!(sender, Sender::User { id, .. } if id == RILEY.id)
}

impl Room {
    pub(super) fn add_people(&mut self, people: &[(&Who, TalkRole)]) {
        for (who, role) in people {
            let attendee = i64::try_from(self.people.len()).unwrap_or(0).saturating_add(1);
            self.people.push(TalkMember {
                attendee,
                source: TalkSource::User,
                id: who.id.into(),
                name: who.name.into(),
                role: Some(*role),
                me: who.id == RILEY.id,
            });
        }
        sort_members(&mut self.people);
    }

    pub(super) fn at(&mut self, id: &str) -> Option<&mut ChatMessage> {
        self.messages.iter_mut().find(|m| m.id == id)
    }

    /// Its messages without the replies of its threads, as the conversation shows them.
    pub(super) fn shown(&self) -> Vec<ChatMessage> {
        let known = |root: &str| self.threads.iter().any(|t| t.root == root);
        self.messages.iter().filter(|m| m.in_thread(known).is_none()).cloned().collect()
    }

    pub(super) fn replies(&self, root: &str) -> Vec<ChatMessage> {
        self.messages.iter().filter(|m| m.in_thread(|r| r == root).is_some()).cloned().collect()
    }

    /// Its threads, counted again from their replies.
    pub(super) fn threads(&self) -> Vec<ThreadSummary> {
        let counted = |t: &ThreadSummary| {
            let replies = self.replies(&t.root);
            let first = self.messages.iter().find(|m| m.id == t.root);
            let last = replies.last().or(first);
            ThreadSummary {
                replies: u32::try_from(replies.len()).unwrap_or(0),
                last_at: last.map_or(0, |m| m.created),
                last_from: last.map(|m| m.sender.clone()).unwrap_or_default(),
                last_line: replies.last().map(ChatMessage::plain_or_files).unwrap_or_default(),
                own: first.is_some_and(|m| is_me(&m.sender)),
                ..t.clone()
            }
        };
        self.threads.iter().map(counted).collect()
    }

    pub(super) fn last_id(&self) -> i64 {
        self.messages.last().map_or(0, |m| number(&m.id))
    }

    /// Its line in the list brought up to its last message, and what is unread counted again.
    pub(super) fn sum_up(&mut self) {
        self.info.preview = self.messages.iter().rfind(|m| m.deleted.is_none()).map(|m| Preview {
            sender: m.sender.clone(),
            text: short_line(&m.plain_or_files(), LINE),
            at: m.created,
            expires: None,
            thread: m.thread.as_ref().is_some_and(|t| t.root != m.id),
        });
        if let Some(last) = self.messages.last() {
            self.info.last_activity = last.created / 1000;
        }
        let read = self.info.last_read;
        let unread = self.messages.iter().filter(|m| number(&m.id) > read && !is_me(&m.sender));
        let named = |m: &ChatMessage| m.mentions.iter().any(|x| x.user_id.as_deref() == Some(RILEY.id));
        (self.info.unread, self.info.mentioned) = unread.fold((0, false), |(n, named_me), m| (n + 1, named_me || named(m)));
        self.info.scheduled = u32::try_from(self.laters.len()).unwrap_or(0);
        self.info.last_pinned = self.pinned.first().map_or(0, |id| number(id));
    }

    /// The reactions of message `id` as its chips show them.
    pub(super) fn count_reactions(&mut self, id: &str) {
        let mut chips: Vec<Reaction> = Vec::new();
        for (_, emoji, who) in self.reacted.iter().filter(|(m, ..)| m == id) {
            let mine = is_me(who);
            match chips.iter_mut().find(|c| same_reaction(&c.emoji, emoji)) {
                Some(c) => (c.count, c.mine) = (c.count.saturating_add(1), c.mine || mine),
                None => chips.push(Reaction { emoji: emoji.clone(), users: Vec::new(), count: 1, mine }),
            }
        }
        if let Some(m) = self.at(id) {
            m.reactions = chips;
        }
    }

    /// `who` says `text`, the message `id`, `created` (milliseconds since 1970), with what it shares.
    pub(super) fn say(&mut self, id: i64, who: Sender, created: i64, text: &str, objects: Vec<RichObject>, place: &Place) -> ChatMessage {
        let TalkText { body, mentions, files } = read(text, objects);
        let quoted = place.reply_to.and_then(|to| self.messages.iter().find(|m| m.id == to.to_string())).map(|m| Quote {
            id: m.id.clone(),
            sender: m.sender.clone(),
            line: short_line(&m.plain_or_files(), QUOTE_CHARS),
            deleted: m.deleted.is_some(),
            image: m.attachments.iter().find_map(|a| match a {
                Attachment::Shared { id, preview: Some(preview), .. } => Some(QuotedImage { file: id.clone(), preview: *preview }),
                _ => None,
            }),
            expires: None,
        });
        // An answer goes in the thread of what it answers.
        let of_answered =
            || self.messages.iter().find(|m| Some(number(&m.id)) == place.reply_to).and_then(|m| m.thread.clone()).map(|t| number(&t.root));
        let mark = match (place.thread.or_else(of_answered), &place.title) {
            (Some(root), _) => Some(ThreadMark { root: root.to_string(), title: None, replies: Some(0) }),
            (None, Some(title)) => Some(ThreadMark { root: id.to_string(), title: Some(title.clone()), replies: Some(0) }),
            (None, None) => None,
        };
        if let (None, Some(title)) = (place.thread, &place.title) {
            self.threads.push(ThreadSummary { root: id.to_string(), title: Some(title.clone()), followed: true, ..ThreadSummary::default() });
        }
        let said = ChatMessage {
            id: id.to_string(),
            chat: self.info.token.clone(),
            sender: who,
            created,
            modified: created,
            body,
            mentions,
            attachments: files,
            quoted,
            silent: place.silent,
            replyable: true,
            thread: mark,
            ..ChatMessage::default()
        };
        self.messages.push(said.clone());
        said
    }

    pub(super) fn pins(&self) -> Vec<PinnedMessage> {
        let of = |id: &String| self.messages.iter().find(|m| m.id == *id);
        let pin = |m: &ChatMessage| PinnedMessage {
            id: m.id.clone(),
            author: name_of(&m.sender),
            excerpt: short_line(&m.plain_or_files(), LINE),
            at: m.created,
            expires: None,
        };
        self.pinned.iter().filter_map(of).map(pin).collect()
    }

    pub(super) fn people_there(&self) -> Vec<TalkPerson> {
        let who = |p: &TalkMember| match p.source {
            TalkSource::User => Sender::User { id: p.id.clone(), name: p.name.clone(), identity_type: None, tenant_id: None },
            _ => Sender::Guest { id: p.id.clone(), name: p.name.clone() },
        };
        self.people.iter().map(|p| TalkPerson { who: who(p), status: status_of(&p.id) }).collect()
    }

    /// What was shared in it of `kind`, newest first.
    pub(super) fn shared(&self, kind: SharedKind) -> Vec<ChatMessage> {
        let is = |m: &ChatMessage| match kind {
            SharedKind::Link => m.body.blocks.iter().flat_map(|b| &b.runs).any(|r| r.link.is_some()),
            SharedKind::Poll => m.attachments.iter().any(|a| matches!(a, Attachment::Poll { .. })),
            SharedKind::Voice => m.attachments.iter().any(|a| matches!(a, Attachment::Shared { voice: true, .. })),
            SharedKind::Media => m.attachments.iter().any(|a| matches!(a, Attachment::Shared { preview: Some(_), .. })),
            SharedKind::File => m.attachments.iter().any(|a| matches!(a, Attachment::Shared { preview: None, voice: false, .. })),
            _ => false,
        };
        self.messages.iter().rev().filter(|m| m.deleted.is_none() && is(m)).cloned().collect()
    }

    /// Take a rule its moderators set.
    pub(super) fn rule(&mut self, rule: RoomRule) {
        let i = &mut self.info;
        match rule {
            RoomRule::Guests { on, password } => {
                i.kind = if on { ChatKind::Public } else { ChatKind::Group };
                i.has_password = on && password.is_some();
            }
            RoomRule::Password(password) => i.has_password = password.is_some(),
            RoomRule::ReadOnly(on) => i.read_only = on,
            RoomRule::Lobby { on, until } => (i.lobby, i.lobby_until) = (on, if on { until } else { 0 }),
            RoomRule::Expire(after) => i.expire_after = after,
            RoomRule::MentionAll(who) => i.mentions_moderators = who.number() == 1,
            RoomRule::OpenTo(to) => i.open_to = to,
        }
    }
}
