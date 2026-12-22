// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is written to and who is in a Talk conversation: what the server's directory finds
//! ([`TalkPick`]: a person, a group, a team…), a conversation to be made with them ([`NewRoom`],
//! checked before anything is asked), its people with their role ([`TalkMember`]), and what became
//! of what was asked. Pure, so it builds for wasm.
//!
//! What is hostile here: the names, ids and details are the server's or a stranger's. [`pick_of`]
//! keeps each on one line without control or direction characters, within its length, and leaves
//! out what has no id. Two entries are the same person only with the same kind and the same id:
//! a group named as a colleague is never taken for them.

use serde::{Deserialize, Serialize};

use super::super::teams::short_line;
use super::{MAX_NAME, TalkRoom};

/// The most people picked for a conversation, or added at once, as for Teams.
pub const MAX_PICKS: usize = 20;
/// The most entries of the directory's answer kept, and the most bytes it is read for.
pub const FOUND_MAX: usize = 25;
pub const FOUND_BODY: usize = 256 << 10;
/// The most people read of a conversation, and the most bytes their list is read for.
pub const MEMBERS_MAX: usize = 1_000;
pub const MEMBERS_BODY: usize = 1 << 20;
/// The longest id taken, in bytes, and the longest detail, in characters.
const ID_BYTES: usize = 255;
const DETAIL_CHARS: usize = 100;

/// What is said when the server keeps the list of a conversation's people for its moderators.
pub const MEMBERS_HIDDEN: &str = "Only moderators see who is here";

/// What an entry of the directory, or someone in a conversation, is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TalkSource {
    /// An account of the user's own server.
    User,
    /// A group of it: its people join, and follow it.
    Group,
    /// A team (what the server also calls a circle).
    Team,
    /// An e-mail address: a guest, who gets an invitation.
    Email,
    /// An account of another server.
    Federated,
    /// A guest who came by the link.
    Guest,
    /// Anything else: shown, never acted on.
    #[default]
    Other,
}

impl TalkSource {
    /// Those that can be picked, in the order the directory is asked for them.
    pub const PICKED: [TalkSource; 5] = [TalkSource::User, TalkSource::Group, TalkSource::Team, TalkSource::Email, TalkSource::Federated];

    /// The kind an entry's `source` says, in the answer of a search.
    pub fn of_search(source: &str) -> TalkSource {
        match source {
            "users" => TalkSource::User,
            "groups" => TalkSource::Group,
            "circles" | "teams" => TalkSource::Team,
            "emails" => TalkSource::Email,
            // The search names other servers' accounts otherwise than the addition takes them.
            "remotes" | "federated_users" => TalkSource::Federated,
            _ => TalkSource::Other,
        }
    }

    /// The kind a participant's `actorType` says.
    pub fn of_actor(actor: &str) -> TalkSource {
        match actor {
            "guests" => TalkSource::Guest,
            "remotes" => TalkSource::Other,
            other => TalkSource::of_search(other),
        }
    }

    /// The number the search is asked for this kind by (`shareTypes[]`).
    pub fn share_type(self) -> Option<u8> {
        match self {
            TalkSource::User => Some(0),
            TalkSource::Group => Some(1),
            TalkSource::Email => Some(4),
            TalkSource::Federated => Some(6),
            TalkSource::Team => Some(7),
            TalkSource::Guest | TalkSource::Other => None,
        }
    }

    /// What someone of this kind is added to a conversation as (`source`); none: can't be.
    pub fn add_code(self) -> Option<&'static str> {
        match self {
            TalkSource::User => Some("users"),
            TalkSource::Group => Some("groups"),
            TalkSource::Team => Some("circles"),
            TalkSource::Email => Some("emails"),
            TalkSource::Federated => Some("federated_users"),
            TalkSource::Guest | TalkSource::Other => None,
        }
    }

    /// The list they go in when the conversation is made with them (`participants`); the same as
    /// [`TalkSource::add_code`] but for teams.
    pub fn create_key(self) -> Option<&'static str> {
        match self {
            TalkSource::Team => Some("teams"),
            other => other.add_code(),
        }
    }

    /// Whether someone of this kind can be picked and added.
    pub fn can_add(self) -> bool {
        self.add_code().is_some()
    }

    /// The name the commands take it by (`{"source": …}`).
    pub fn code(self) -> &'static str {
        match self {
            TalkSource::User => "user",
            TalkSource::Group => "group",
            TalkSource::Team => "team",
            TalkSource::Email => "email",
            TalkSource::Federated => "federated",
            TalkSource::Guest => "guest",
            TalkSource::Other => "other",
        }
    }

    /// The kind that can be picked a command names.
    pub fn from_code(code: &str) -> Option<TalkSource> {
        TalkSource::PICKED.into_iter().find(|s| s.code() == code)
    }
}

/// An entry of the directory: who a conversation can be made with, or someone added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkPick {
    pub source: TalkSource,
    pub id: String,
    /// On one line; the id when the server gives no name.
    pub name: String,
    /// What the server says beside the name (its `subline`), on one line; may be empty.
    #[serde(default)]
    pub detail: String,
}

impl TalkPick {
    /// Whether it is the same person (or group…): the same kind and the same id, whatever the name.
    pub fn is(&self, source: TalkSource, id: &str) -> bool {
        self.source == source && self.id == id
    }
}

fn id_ok(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= ID_BYTES && !id.chars().any(char::is_control)
}

/// An entry as the server gives it, kept within its bounds; none without a usable id or of a kind
/// that can't be added.
pub fn pick_of(source: TalkSource, id: &str, name: &str, detail: &str) -> Option<TalkPick> {
    if !source.can_add() || !id_ok(id) {
        return None;
    }
    let mut name = short_line(name, MAX_NAME);
    if name.is_empty() {
        name = short_line(id, MAX_NAME);
    }
    Some(TalkPick { source, id: id.to_string(), name, detail: short_line(detail, DETAIL_CHARS) })
}

/// Whether `p` is as [`pick_of`] makes them.
pub fn pick_ok(p: &TalkPick) -> bool {
    p.source.can_add()
        && id_ok(&p.id)
        && !p.name.is_empty()
        && short_line(&p.name, MAX_NAME) == p.name
        && short_line(&p.detail, DETAIL_CHARS) == p.detail
}

/// Whether `people` can be asked for at once: 1 to [`MAX_PICKS`], each usable and once.
pub fn picks_ok(people: &[TalkPick]) -> bool {
    let once = people.iter().enumerate().all(|(i, p)| people.iter().take(i).all(|q| !q.is(p.source, &p.id)));
    (1..=MAX_PICKS).contains(&people.len()) && once && people.iter().all(pick_ok)
}

/// A conversation to be made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRoom {
    pub people: Vec<TalkPick>,
    /// The name typed; may be empty ([`NewRoom::shown_name`]).
    #[serde(default)]
    pub name: String,
}

impl NewRoom {
    /// Whether it can be asked for: its people ([`picks_ok`]), and a name on one line of at most
    /// [`MAX_NAME`] characters.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.people.is_empty() {
            return Err("choose who to write to first");
        }
        if self.people.len() > MAX_PICKS {
            return Err("a conversation begins with at most 20 people");
        }
        if !picks_ok(&self.people) {
            return Err("each person once, as the directory gave them");
        }
        if self.name.chars().count() > MAX_NAME || self.name.chars().any(char::is_control) {
            return Err("the name is at most 255 characters on one line");
        }
        Ok(())
    }

    /// The person a conversation of two is with: the only one picked, an account of this server.
    /// None for a group's.
    pub fn one_to_one(&self) -> Option<&TalkPick> {
        match self.people.as_slice() {
            [only] if only.source == TalkSource::User => Some(only),
            _ => None,
        }
    }

    /// The name the conversation is given: what was typed, else its people's names one after the
    /// other, at most [`MAX_NAME`] characters.
    pub fn shown_name(&self) -> String {
        let typed = short_line(self.name.trim(), MAX_NAME);
        if !typed.is_empty() {
            return typed;
        }
        let names: Vec<&str> = self.people.iter().take(MAX_PICKS).map(|p| p.name.as_str()).collect();
        short_line(&names.join(", "), MAX_NAME)
    }
}

/// What someone is in a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TalkRole {
    Owner,
    Moderator,
    User,
    Guest,
    /// Came by the link, with an account of this server.
    Link,
    GuestModerator,
}

impl TalkRole {
    /// The role Talk's `participantType` says; none for one not known.
    pub fn of(kind: i64) -> Option<TalkRole> {
        match kind {
            1 => Some(TalkRole::Owner),
            2 => Some(TalkRole::Moderator),
            3 => Some(TalkRole::User),
            4 => Some(TalkRole::Guest),
            5 => Some(TalkRole::Link),
            6 => Some(TalkRole::GuestModerator),
            _ => None,
        }
    }

    /// Whether they moderate the conversation.
    pub fn moderates(self) -> bool {
        matches!(self, TalkRole::Owner | TalkRole::Moderator | TalkRole::GuestModerator)
    }
}

/// Someone in a conversation: a person, a group or a team.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkMember {
    /// The number the server acts on them by, 1 or more.
    pub attendee: i64,
    pub source: TalkSource,
    pub id: String,
    /// On one line; empty for a guest who gave none.
    pub name: String,
    /// None: not one known, and so nothing can be done to them.
    pub role: Option<TalkRole>,
    /// The user themself.
    #[serde(default)]
    pub me: bool,
}

impl TalkMember {
    /// Whether a moderator can take them out from here: not the user themself (they leave), nor an
    /// owner (the server refuses it), nor someone whose role isn't known.
    pub fn removable(&self) -> bool {
        self.attendee >= 1 && !self.me && self.role.is_some_and(|r| r != TalkRole::Owner)
    }

    /// What `talk.setModerator` would make of them: true, a moderator; false, no longer one. None
    /// when it can't be changed from here (the user themself, an owner, a group, someone of
    /// another server).
    pub fn moderator_next(&self) -> Option<bool> {
        let person = matches!(self.source, TalkSource::User | TalkSource::Guest | TalkSource::Email);
        self.role.filter(|_| person && self.removable()).map(|r| !r.moderates())
    }

    /// Whether they bring others with them, who leave with them.
    pub fn is_group(&self) -> bool {
        matches!(self.source, TalkSource::Group | TalkSource::Team)
    }

    /// Their place in the list: owners, moderators, the others, then the groups and teams.
    fn rank(&self) -> u8 {
        match self.role {
            _ if self.is_group() => 3,
            Some(TalkRole::Owner) => 0,
            Some(r) if r.moderates() => 1,
            _ => 2,
        }
    }
}

/// `people` in the order they are shown: owners, moderators, the others, then groups and teams,
/// each by name (whatever its capitals), then by number.
pub fn sort_members(people: &mut [TalkMember]) {
    people.sort_by_cached_key(|p| (p.rank(), p.name.to_lowercase(), p.attendee));
}

/// Why someone wasn't added to a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum Left {
    NotFound,
    /// Banned from this conversation.
    Banned,
    /// People of other servers aren't allowed there.
    OtherServers,
    /// Guests aren't allowed there.
    Guests,
    /// The user doesn't moderate it.
    NotModerator,
    Refused {
        status: u16,
    },
    /// The answer was lost: they may be there.
    NoAnswer,
    /// The server can't be reached: nothing was asked.
    Offline,
}

/// A conversation made, or found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedRoom {
    pub room: TalkRoom,
    /// Those of its people who aren't in it, and why.
    pub left: Vec<(TalkPick, Left)>,
    /// The first message is in its outbox. False when no one could be added: it waits to be sent
    /// by the user.
    pub sent: bool,
}

/// Why a conversation wasn't made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum NotStarted {
    /// The server can't be reached: nothing was asked.
    Offline,
    /// The answer was lost: it may be there. Never asked again on its own.
    MayExist,
    /// The server only lets one person be written to at a time.
    OnlyOne,
    Refused {
        status: u16,
    },
}

/// Why someone's place in a conversation wasn't changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum MemberError {
    LastModerator,
    Owner,
    NotModerator,
    /// The conversation is no longer there.
    Gone,
    /// They are no longer in it.
    NotHere,
    Refused {
        status: u16,
    },
    Offline,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(source: TalkSource, id: &str, name: &str) -> TalkPick {
        TalkPick { source, id: id.into(), name: name.into(), detail: String::new() }
    }

    fn member(attendee: i64, name: &str, source: TalkSource, role: Option<TalkRole>) -> TalkMember {
        TalkMember { attendee, source, id: name.to_lowercase(), name: name.into(), role, me: false }
    }

    #[test]
    fn a_kind_is_named_as_each_call_wants_it() {
        assert_eq!(TalkSource::of_search("circles"), TalkSource::Team);
        assert_eq!(TalkSource::of_search("remotes"), TalkSource::Federated);
        assert_eq!(TalkSource::of_actor("federated_users"), TalkSource::Federated);
        assert_eq!(TalkSource::of_actor("guests"), TalkSource::Guest);
        for odd in ["", "phones", "bots", "Users", "../x"] {
            assert_eq!((TalkSource::of_search(odd), TalkSource::of_actor(odd)), (TalkSource::Other, TalkSource::Other), "{odd:?}");
        }
        let codes: Vec<_> = TalkSource::PICKED.iter().map(|s| (s.share_type(), s.add_code(), s.create_key())).collect();
        assert_eq!(
            codes,
            [
                (Some(0), Some("users"), Some("users")),
                (Some(1), Some("groups"), Some("groups")),
                (Some(7), Some("circles"), Some("teams")),
                (Some(4), Some("emails"), Some("emails")),
                (Some(6), Some("federated_users"), Some("federated_users")),
            ]
        );
        for s in TalkSource::PICKED {
            assert!(s.can_add());
            assert_eq!(TalkSource::from_code(s.code()), Some(s));
        }
        assert!(!TalkSource::Guest.can_add() && !TalkSource::Other.can_add());
        assert_eq!((TalkSource::from_code("guest"), TalkSource::from_code("users")), (None, None));
    }

    /// What the directory gives is a stranger's: no id, no entry; a direction character in a name
    /// never turns what is around it over.
    #[test]
    fn an_entry_of_the_directory_is_kept_within_its_bounds() {
        let p = pick_of(TalkSource::User, "bruno", "Bruno\n\u{202E}Modèle", "  bruno@studio.example ").unwrap();
        assert_eq!((p.name.as_str(), p.detail.as_str()), ("Bruno Modèle", "bruno@studio.example"));
        assert!(pick_ok(&p));
        assert_eq!(pick_of(TalkSource::User, "bruno", " ", "").map(|p| p.name), Some("bruno".into()), "called by the id");
        let long = pick_of(TalkSource::Group, "studio", &"é".repeat(900), &"d".repeat(900)).unwrap();
        assert_eq!((long.name.chars().count(), long.detail.chars().count()), (255, 100));
        for (source, id) in [
            (TalkSource::User, String::new()),
            (TalkSource::User, "  ".into()),
            (TalkSource::User, "a\u{0}b".into()),
            (TalkSource::User, "x".repeat(256)),
            (TalkSource::Guest, "g".into()),
            (TalkSource::Other, "o".into()),
        ] {
            assert_eq!(pick_of(source, &id, "Name", ""), None, "{source:?} {id:?}");
        }
        assert!(!pick_ok(&pick(TalkSource::User, "bruno", "two\nlines")));
        assert!(!pick_ok(&pick(TalkSource::User, "bruno", "")));
    }

    /// A group with a colleague's name and id is another entry: both can be picked, neither twice.
    #[test]
    fn the_same_name_of_another_kind_is_someone_else() {
        let (person, group) = (pick(TalkSource::User, "studio", "Studio"), pick(TalkSource::Group, "studio", "Studio"));
        assert!(picks_ok(&[person.clone(), group.clone()]));
        assert!(!picks_ok(&[person.clone(), group, person.clone()]));
        assert!(!picks_ok(&[person.clone(), TalkPick { name: "Another".into(), ..person }]), "the same id under another name");
        assert!(!picks_ok(&[]));
    }

    #[test]
    fn a_conversation_is_checked_before_it_is_asked() {
        let ana = || pick(TalkSource::User, "ana", "Ana Exemple");
        let room = |people: Vec<TalkPick>, name: &str| NewRoom { people, name: name.into() };
        assert_eq!(room(vec![ana()], "").check(), Ok(()));
        assert!(room(vec![], "").check().is_err());
        assert!(room(vec![ana(), ana()], "").check().is_err());
        assert!(room(vec![ana()], "a\nb").check().is_err());
        assert!(room(vec![ana()], &"n".repeat(255)).check().is_ok());
        assert!(room(vec![ana()], &"n".repeat(256)).check().is_err());
        let many = |n: usize| (0..n).map(|i| pick(TalkSource::User, &format!("u{i}"), "Someone")).collect::<Vec<_>>();
        assert!(room(many(20), "").check().is_ok());
        assert!(room(many(21), "").check().is_err());
    }

    #[test]
    fn one_account_of_this_server_alone_makes_a_conversation_of_two() {
        let one = |source| NewRoom { people: vec![pick(source, "ana", "Ana Exemple")], ..NewRoom::default() };
        assert_eq!(one(TalkSource::User).one_to_one().map(|p| p.id.as_str()), Some("ana"));
        for source in [TalkSource::Group, TalkSource::Team, TalkSource::Email, TalkSource::Federated] {
            assert_eq!(one(source).one_to_one(), None, "{source:?}");
        }
        let two = NewRoom { people: vec![pick(TalkSource::User, "ana", "Ana"), pick(TalkSource::User, "bo", "Bo")], ..NewRoom::default() };
        assert_eq!(two.one_to_one(), None);
        assert_eq!(two.shown_name(), "Ana, Bo");
        assert_eq!(NewRoom { name: "  Roof quote ".into(), ..two }.shown_name(), "Roof quote");
        let wide = NewRoom { people: (0..20).map(|i| pick(TalkSource::User, &i.to_string(), &"é".repeat(200))).collect(), ..NewRoom::default() };
        assert_eq!(wide.shown_name().chars().count(), 255);
    }

    #[test]
    fn what_can_be_done_to_someone_follows_their_role() {
        use TalkRole as R;
        assert_eq!((R::of(0), R::of(7), R::of(-1), R::of(i64::MAX)), (None, None, None, None));
        assert_eq!((1..=6).filter_map(R::of).filter(|r| r.moderates()).collect::<Vec<_>>(), [R::Owner, R::Moderator, R::GuestModerator]);
        let next = |source, role| member(4, "Carl", source, role).moderator_next();
        assert_eq!(next(TalkSource::User, Some(R::User)), Some(true));
        assert_eq!(next(TalkSource::Guest, Some(R::GuestModerator)), Some(false));
        assert_eq!(next(TalkSource::User, Some(R::Owner)), None);
        assert_eq!(next(TalkSource::Group, Some(R::User)), None);
        assert_eq!(next(TalkSource::Federated, Some(R::User)), None);
        assert_eq!(next(TalkSource::User, None), None, "a role not known: nothing");
        assert!(member(4, "Studio", TalkSource::Group, Some(R::User)).removable());
        assert!(!member(4, "Ana", TalkSource::User, Some(R::Owner)).removable());
        assert!(!member(4, "Ana", TalkSource::User, None).removable());
        assert!(!member(0, "Ana", TalkSource::User, Some(R::User)).removable(), "no number to act by");
        assert!(!TalkMember { me: true, ..member(4, "Ana", TalkSource::User, Some(R::Moderator)) }.removable());
    }

    #[test]
    fn the_people_are_listed_by_role_then_by_name() {
        use TalkRole as R;
        let mut all = vec![
            member(1, "Studio", TalkSource::Group, Some(R::User)),
            member(2, "eve", TalkSource::Guest, Some(R::Guest)),
            member(3, "Carl", TalkSource::User, Some(R::User)),
            member(4, "Bruno", TalkSource::User, Some(R::Moderator)),
            member(5, "Ana", TalkSource::User, Some(R::Owner)),
            member(6, "Zoé", TalkSource::User, None),
            member(7, "carl", TalkSource::User, Some(R::User)),
        ];
        sort_members(&mut all);
        assert_eq!(all.iter().map(|m| m.attendee).collect::<Vec<_>>(), [5, 4, 3, 7, 2, 6, 1]);
    }
}
