// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Talk's, Teams' and Webex's ribbon: Home, from the list of actions the conversation's menu draws
//! (`Session::chat_actions`), for the conversation open. The places are fixed, as Outlook's are:
//! of two entries that undo each other (read and unread, favourite or not...) the one the list
//! gives takes the place; what the service never has is not drawn (Teams' description), what the
//! open conversation or the server doesn't allow, or any when none is open, is greyed. A click
//! pushes the same [`Pick`] the menu does, so the answer is the same (a question first for what
//! is removed or needs a text). The tab is never empty, the service on or off, connected or not;
//! Teams signed out adds the way to sign in. There is no "New meeting": the appointment's window
//! can't open with its Teams or Talk meeting ticked (the meeting is made as it is saved).
//!
//! Teams' list has no filter box, so Filter offers what `teams.filter` takes; Talk's is the one
//! of its list's head.

use quatrelle_engine::model::pim::teams::ChatFilter;
use quatrelle_engine::{ActionGroup, ChatAction, ChatActionId, ChatService};

use super::*;
use crate::panes::conversations;

use ChatActionId as A;

/// Why a button is greyed while no conversation is open.
const OPEN_ONE: &str = "Open a conversation first";
/// What a button for something Webex doesn't know of says on hover.
const KEPT_HERE: &str = "Webex doesn't know this setting: it only holds in Quatrelle, on this computer.";

/// A place of the ribbon: the entry that stands there, one of these.
type Slot = &'static [ChatActionId];

const READ: Slot = &[A::MarkRead, A::MarkUnread];
const FAVORITE: Slot = &[A::Favorite, A::Unfavorite];
const NOTIFICATIONS: Slot = &[A::Notifications];
const ARCHIVE: Slot = &[A::Archive, A::Unarchive];
const MANAGE: [Slot; 9] = [
    &[A::Rename],
    &[A::Describe],
    &[A::People],
    &[A::Settings],
    &[A::Scheduled],
    &[A::Hide, A::Unhide],
    &[A::ClearHistory],
    &[A::Leave],
    &[A::DeleteConversation],
];
/// Those of [`MANAGE`] that take a place only where the service, or a server, has them.
const SOMETIMES: [ChatActionId; 3] = [A::People, A::Settings, A::Scheduled];
const SHARE: [Slot; 5] = [&[A::CopyLink], &[A::MailLink], &[A::SharedItems], &[A::Threads], &[A::OpenInTeams, A::OpenInWebex]];
const CALL: Slot = &[A::JoinCall, A::Call, A::CallInWebex];

/// What Home draws of one conversation service.
struct Chats {
    service: ChatService,
    /// The conversation open, which the buttons act on.
    open: Option<String>,
    list: Vec<ChatAction>,
}

impl Chats {
    /// The entry that stands in `slot`, if the service has any.
    fn entry(&self, slot: Slot) -> Option<&ChatAction> {
        self.list.iter().find(|a| slot.contains(&a.id) && !matches!(a.group, ActionGroup::Message))
    }

    /// Whether `a` can be done now: the conversation allows it and one is open.
    fn ready(&self, a: &ChatAction) -> bool {
        a.possible && self.open.is_some()
    }

    /// A large button for the entry of `slot` (nothing when the service never has one).
    fn big(&self, ui: &mut Ui, t: &Tokens, slot: Slot, acts: &mut Vec<Action>) {
        let Some(a) = self.entry(slot) else { return };
        let r = widgets::big_button(ui, conversations::icon_of(a.id), conversations::label_of(a), t, self.ready(a));
        self.picked(r, a, acts);
    }

    /// A small button, the same.
    fn small(&self, ui: &mut Ui, t: &Tokens, slot: Slot, acts: &mut Vec<Action>) {
        let Some(a) = self.entry(slot) else { return };
        let r = widgets::small_button(ui, conversations::icon_of(a.id), conversations::label_of(a), t, self.ready(a));
        self.picked(r, a, acts);
    }

    /// `r` with what it says on hover: that a conversation is to be opened first, or that what `a` sets
    /// only holds here, when it does.
    fn hover(&self, r: egui::Response, a: &ChatAction) -> egui::Response {
        match self.service {
            _ if self.open.is_none() => r.on_disabled_hover_text(tl!(OPEN_ONE)),
            ChatService::Webex if a.local => r.on_hover_text(tl!(KEPT_HERE)),
            _ => conversations::mark(r, a),
        }
    }

    fn picked(&self, r: egui::Response, a: &ChatAction, acts: &mut Vec<Action>) {
        let r = self.hover(r, a);
        if r.clicked()
            && let Some(chat) = &self.open
        {
            acts.push(conversations::pick_of(self.service, chat, a, a.params.clone()));
        }
    }

    /// Notifications ▾: the levels and the calls' switch, as the menu has them.
    fn notifications(&self, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
        let Some(a) = self.entry(NOTIFICATIONS) else { return };
        let r = widgets::big_button(ui, conversations::icon_of(a.id), conversations::label_of(a), t, self.ready(a));
        let r = self.hover(r, a);
        let Some(chat) = self.open.clone().filter(|_| a.possible) else { return };
        if a.local {
            // What Quatrelle keeps itself: its levels and the mute, in one list.
            let mute = self.list.iter().find(|c| matches!(c.id, A::Mute | A::Unmute) && c.possible);
            egui::Popup::menu(&r).show(|ui| conversations::local_notifications_items(ui, self.service, &chat, a, mute, acts));
            return;
        }
        let calls = self.list.iter().find(|c| c.id == A::Calls && c.possible);
        egui::Popup::menu(&r).show(|ui| conversations::notifications_items(ui, self.service, &chat, a, calls, acts));
    }

    /// Filter ▾: which conversations the list shows.
    fn filter(&self, ui: &mut Ui, t: &Tokens, acts: &mut Vec<Action>) {
        let Some(a) = self.entry(&[A::Filter]) else { return };
        let r = widgets::big_button(ui, conversations::icon_of(a.id), a.id.label(), t, a.possible);
        if !a.possible {
            return;
        }
        let now = a.params.get("filter").and_then(Value::as_str).and_then(ChatFilter::from_code);
        let (command, filters): (&'static str, &[ChatFilter]) = match self.service {
            ChatService::Talk => ("talk.filter", &[ChatFilter::All, ChatFilter::Unread, ChatFilter::Favorites, ChatFilter::Archived]),
            // What `teams.filter` takes: all, the unread, Quatrelle's favourites and archive, and
            // the hidden ones.
            ChatService::Teams => {
                ("teams.filter", &[ChatFilter::All, ChatFilter::Unread, ChatFilter::Favorites, ChatFilter::Archived, ChatFilter::Hidden])
            }
            // None is archived nor hidden.
            ChatService::Webex => ("webex.filter", &[ChatFilter::All, ChatFilter::Unread, ChatFilter::Favorites]),
        };
        egui::Popup::menu(&r).show(|ui| {
            for f in filters {
                let item =
                    egui::Button::new((widgets::menu_icon(None), tl!(conversations::filter_label(self.service, *f)))).selected(now == Some(*f));
                if ui.add(item).clicked() {
                    acts.push(Action::Run(command, json!({"filter": f.code()})));
                    ui.close();
                }
            }
        });
    }
}

/// Home: New (a conversation; Talk's ▾, one with a customer; Teams signed out: the way in),
/// Conversation (read, favourite, notifications, archive), Manage, Share, Call and Filter.
pub(super) fn home(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let Some(service) = ChatService::of_module(s.module) else { return };
    let open = s.chat_open(service);
    let chats = Chats { service, open: open.map(str::to_string), list: s.chat_actions(service, open) };
    let mut new_chat = false;
    groups.fold(ui, &t, "New", Icon::NewMail, |ui| {
        let can = chats.entry(&[A::NewChat]).is_some_and(|a| a.possible)
            && match service {
                ChatService::Talk => s.talk_can_chat(),
                ChatService::Teams | ChatService::Webex => true,
            };
        if widgets::big_accent(ui, conversations::icon_of(A::NewChat), A::NewChat.label(), &t, can).clicked() {
            new_chat = true;
        }
        if service == ChatService::Talk && can {
            let more = widgets::big_more(ui, "New items", &t);
            egui::Popup::menu(&more).show(|ui| crate::panes::talk::new::items(s, ui, acts));
        }
        if service == ChatService::Teams && !s.prefs.teams.signed_in {
            let can = can_run(s, "teams.signIn");
            if widgets::big_button(ui, Icon::Person, "Sign in to Teams", &t, can).clicked() {
                acts.push(Action::Run("teams.signIn", json!({})));
            }
        }
    });
    groups.end(ui, &t, "New");
    groups.fold(ui, &t, "Conversation", Icon::Read, |ui| {
        chats.big(ui, &t, READ, acts);
        chats.big(ui, &t, FAVORITE, acts);
        chats.notifications(ui, &t, acts);
        chats.big(ui, &t, ARCHIVE, acts);
    });
    groups.end(ui, &t, "Conversation");
    // Webex's spaces are managed in its application: nothing to put there.
    if MANAGE.iter().any(|slot| chats.entry(slot).is_some()) {
        groups.fold(ui, &t, "Manage", Icon::Rename, |ui| {
            // The people's, the settings' and the scheduled messages' only where they are: the others keep
            // their places.
            let there = |s: &Slot| !s.first().is_some_and(|a| SOMETIMES.contains(a)) || chats.entry(s).is_some();
            let slots: Vec<Slot> = MANAGE.into_iter().filter(there).collect();
            for column in slots.chunks(3) {
                widgets::small_stack(ui, |ui| {
                    for slot in column {
                        chats.small(ui, &t, slot, acts);
                    }
                });
            }
        });
        groups.end(ui, &t, "Manage");
    }
    groups.fold(ui, &t, "Share", Icon::Link, |ui| {
        for slot in SHARE {
            chats.big(ui, &t, slot, acts);
        }
    });
    groups.end(ui, &t, "Share");
    groups.fold(ui, &t, "Call", Icon::Phone, |ui| chats.big(ui, &t, CALL, acts));
    groups.end(ui, &t, "Call");
    groups.fold(ui, &t, "Current View", Icon::Funnel, |ui| chats.filter(ui, &t, acts));
    groups.last(ui, &t, "Current View");
    if new_chat {
        match service {
            ChatService::Talk => conversations::open_new_talk(s, &mut st.conversations),
            ChatService::Teams => conversations::open_new_chat(s, &mut st.conversations),
            // Its new conversation isn't written yet, nor its entry given.
            ChatService::Webex => {}
        }
    }
}
