// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Scheduling a meeting: the rooms a server offers (Outlook's Room Finder) and when people and
//! rooms are free (its Scheduling Assistant). Pure data: the network layer fills it from
//! Exchange (EWS `GetRoomLists`/`GetRooms`/`GetUserAvailability`) or Microsoft Graph
//! (`findRoomLists`/`findRooms`/`getSchedule`), the engine from the calendars it has here.

use serde::{Deserialize, Serialize};

/// A room (or other bookable resource) with a mailbox of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub email: String,
    pub name: String,
    /// The room list it came from (its address or name as the server gives it); empty for a
    /// room known from the calendar rather than from a list.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub list: String,
    /// Equipment (a projector, a car: RFC 5545's `CUTYPE=RESOURCE`) rather than a room: it's
    /// invited, but its name isn't the meeting's place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub equipment: bool,
}

/// A room list (a group of rooms the organisation set up: a building, a floor).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomList {
    pub email: String,
    pub name: String,
}

/// How a stretch of someone's time is taken, as Exchange tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BusyKind {
    Free,
    Tentative,
    #[default]
    Busy,
    OutOfOffice,
    WorkingElsewhere,
    /// The server has no information for that time (or wouldn't say).
    NoData,
}

impl BusyKind {
    /// As Exchange's `BusyType` and Graph's `status` name it (also the merged view's digit).
    pub fn parse(s: &str) -> BusyKind {
        match s.trim() {
            "Free" | "free" | "0" => BusyKind::Free,
            "Tentative" | "tentative" | "1" => BusyKind::Tentative,
            "Busy" | "busy" | "2" => BusyKind::Busy,
            "OOF" | "oof" | "3" => BusyKind::OutOfOffice,
            "WorkingElsewhere" | "workingElsewhere" => BusyKind::WorkingElsewhere,
            _ => BusyKind::NoData,
        }
    }

    /// Its name in commands (`busy`, `outOfOffice`…).
    pub fn code(self) -> &'static str {
        match self {
            BusyKind::Free => "free",
            BusyKind::Tentative => "tentative",
            BusyKind::Busy => "busy",
            BusyKind::OutOfOffice => "outOfOffice",
            BusyKind::WorkingElsewhere => "workingElsewhere",
            BusyKind::NoData => "noData",
        }
    }
}

/// A stretch of someone's time, as their calendar has it taken.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusySlot {
    /// Unix seconds.
    pub start: i64,
    pub end: i64,
    pub kind: BusyKind,
    /// What takes it, when the server says (a detailed view the person allows).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subject: String,
}

/// When one person or room is busy over a window of time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Availability {
    pub email: String,
    pub slots: Vec<BusySlot>,
    /// Why nothing could be read for them (no rights to their free/busy, unknown address…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When they work, when their server said it with their free/busy time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<super::work_hours::WorkHours>,
}

/// What a server says about a message's recipient before it's sent (Outlook's MailTips), as
/// Exchange (`GetMailTips`) and Microsoft Graph (`getMailTips`) answer it. Kept for a recipient
/// with something to tell; an ordinary one gets no entry at all (a size limit alone is kept: the
/// message is compared with it as it is drawn).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailTip {
    pub email: String,
    /// Their automatic reply, as text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub automatic_replies: String,
    /// Their mailbox is full: mail sent to it may bounce.
    #[serde(default)]
    pub mailbox_full: bool,
    /// The tip the organisation set for them (Exchange's `CustomMailTip`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom: String,
    /// Mail to them is restricted (Exchange's `DeliveryRestricted`).
    #[serde(default)]
    pub restricted: bool,
    /// How many people outside the organisation a list reaches.
    #[serde(default)]
    pub external_members: u32,
    /// Their mail is moderated: delivery waits for the moderator.
    #[serde(default)]
    pub moderated: bool,
    /// The server doesn't know this recipient.
    #[serde(default)]
    pub invalid: bool,
    /// The largest message they accept, in bytes (0: the server didn't say).
    #[serde(default)]
    pub max_message_size: u64,
    /// `internal`, `external`, `externalPartner` or `externalNonPartner`, as Graph spells them
    /// (empty when the server didn't say).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope: String,
}

impl MailTip {
    /// Whether there's something to tell the user (an ordinary recipient says nothing). A size
    /// limit alone counts: the message being written is compared with it as it's drawn.
    pub fn worth_telling(&self) -> bool {
        !self.automatic_replies.is_empty()
            || self.mailbox_full
            || !self.custom.is_empty()
            || self.restricted
            || self.external_members > 0
            || self.moderated
            || self.invalid
            || self.max_message_size > 0
    }
}

/// Rooms read at most.
pub const MAX_ROOMS: usize = 2000;
/// Room lists read at most (each is one more request to the server).
pub const MAX_ROOM_LISTS: usize = 100;
/// The longest room or list name kept, in characters.
pub const ROOM_NAME_MAX: usize = 200;
/// The longest room address kept, in bytes (RFC 5321's path, less its brackets).
pub const ROOM_ADDRESS_MAX: usize = 254;
/// Busy stretches kept for one person over one window at most.
pub const MAX_SLOTS: usize = 2000;
/// People and rooms asked about in one request at most.
pub const MAX_PEOPLE: usize = 100;
/// Recipients a server is asked about for MailTips in one request at most.
pub const MAX_MAIL_TIPS: usize = 100;
/// The longest window availability is asked for (Exchange answers 62 days at most).
pub const MAX_WINDOW: i64 = 62 * 86_400;

/// Whether a calendar group's name is the one Outlook gives the group it keeps room calendars
/// in ("Rooms", or its name in the mailbox's language), as "Salles" in French. A server with
/// no room lists set up offers these calendars' mailboxes as rooms.
pub fn is_rooms_group(name: &str) -> bool {
    const NAMES: [&str; 20] = [
        "rooms",
        "room",
        "salles",
        "salle",
        "salas",
        "sala",
        "räume",
        "raeume",
        "raum",
        "sale",
        "stanze",
        "zalen",
        "ruimtes",
        "комнаты",
        "переговорные",
        "会議室",
        "회의실",
        "会议室",
        "會議室",
        "غرف",
    ];
    let n = name.trim().to_lowercase();
    !n.is_empty() && NAMES.contains(&n.as_str())
}

/// A room's address as a server gave it (`mailto:` or not), kept if it's one: a single `@`
/// with something on both sides, no space, control or punctuation an address can't hold,
/// [`ROOM_ADDRESS_MAX`] bytes at most; in small letters, so the same room is known once.
pub fn room_address(raw: &str) -> Option<String> {
    let t = raw.trim();
    let t = match t.get(..7) {
        Some(p) if p.eq_ignore_ascii_case("mailto:") => t.get(7..).unwrap_or_default(),
        _ => t,
    };
    let (local, domain) = t.split_once('@')?;
    let bad = |c: char| c.is_whitespace() || c.is_control() || "<>()[],;:\\\"@/".contains(c);
    (!local.is_empty() && !domain.is_empty() && t.len() <= ROOM_ADDRESS_MAX && !local.chars().any(bad) && !domain.chars().any(bad))
        .then(|| t.to_lowercase())
}

/// A room (or equipment) as a server gave it, kept if its address is one ([`room_address`]):
/// its name on one line and [`ROOM_NAME_MAX`] characters at most (its address where it has
/// none), as its list's.
pub fn room_kept(email: &str, name: &str, list: &str, equipment: bool) -> Option<Room> {
    let email = room_address(email)?;
    let name = short_line(name, ROOM_NAME_MAX);
    Some(Room { name: if name.is_empty() { email.clone() } else { name }, email, list: short_line(list, ROOM_NAME_MAX), equipment })
}

/// The rooms a server gave, each kept ([`room_kept`]), each once, [`MAX_ROOMS`] at most.
pub fn rooms_kept(rooms: impl IntoIterator<Item = Room>) -> Vec<Room> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out: Vec<Room> = Vec::new();
    for r in rooms {
        if out.len() >= MAX_ROOMS {
            break;
        }
        if let Some(r) = room_kept(&r.email, &r.name, &r.list, r.equipment)
            && seen.insert(r.email.clone())
        {
            out.push(r);
        }
    }
    out
}

/// The room lists a server gave, kept as rooms are, each once, [`MAX_ROOM_LISTS`] at most.
pub fn lists_kept(lists: impl IntoIterator<Item = RoomList>) -> Vec<RoomList> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out: Vec<RoomList> = Vec::new();
    for l in lists {
        if out.len() >= MAX_ROOM_LISTS {
            break;
        }
        if let Some(r) = room_kept(&l.email, &l.name, "", false)
            && seen.insert(r.email.clone())
        {
            out.push(RoomList { email: r.email, name: r.name });
        }
    }
    out
}

/// The longest subject kept for a stretch of someone's time, in characters, and the longest
/// reason kept for a refusal.
pub const SLOT_SUBJECT_MAX: usize = 200;
pub const REFUSAL_MAX: usize = 300;

/// A server's answer about one person kept to what was asked: the stretches within the window
/// `from`..`to` (cut at its edges, none the wrong way round), merged, [`MAX_SLOTS`] at most; a
/// subject or a reason on one line and short. A server can say anything: this is what's kept.
pub fn within_window(mut a: Availability, from: i64, to: i64) -> Availability {
    let one_line = short_line;
    let slots: Vec<BusySlot> = std::mem::take(&mut a.slots)
        .into_iter()
        .filter_map(|s| {
            let (start, end) = (s.start.max(from), s.end.min(to));
            (end > start).then(|| BusySlot { start, end, kind: s.kind, subject: one_line(&s.subject, SLOT_SUBJECT_MAX) })
        })
        .collect();
    a.slots = merge_slots(slots);
    a.error = a.error.map(|e| one_line(&e, REFUSAL_MAX));
    // Hours said with a refusal aren't theirs to trust.
    a.work = if a.error.is_none() { a.work.and_then(super::work_hours::WorkHours::kept) } else { None };
    a
}

/// A server's text on one line (each run of whitespace or control characters one space), `max`
/// characters at most.
pub fn short_line(text: &str, max: usize) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// Merge the stretches of time that touch or overlap, by kind, so a day of back-to-back
/// meetings is drawn as one block (and the list stays small); sorted by start.
pub fn merge_slots(mut slots: Vec<BusySlot>) -> Vec<BusySlot> {
    slots.retain(|s| s.end > s.start);
    // Kind by kind, so a tentative hour inside a busy day stays its own block.
    slots.sort_by_key(|s| (s.kind.code(), s.start, s.end));
    let mut out: Vec<BusySlot> = Vec::new();
    for s in slots {
        match out.last_mut() {
            Some(last) if last.kind == s.kind && s.start <= last.end && (last.subject.is_empty() || last.subject == s.subject) => {
                last.end = last.end.max(s.end);
                if last.subject.is_empty() {
                    last.subject = s.subject;
                }
            }
            _ => out.push(s),
        }
    }
    out.sort_by_key(|s| (s.start, s.end));
    out.truncate(MAX_SLOTS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_parse_both_ways() {
        for (s, k) in [("Busy", BusyKind::Busy), ("tentative", BusyKind::Tentative), ("OOF", BusyKind::OutOfOffice), ("3", BusyKind::OutOfOffice)] {
            assert_eq!(BusyKind::parse(s), k);
        }
        assert_eq!(BusyKind::parse("nonsense"), BusyKind::NoData);
        assert_eq!(BusyKind::parse(BusyKind::WorkingElsewhere.code()), BusyKind::WorkingElsewhere);
    }

    #[test]
    fn rooms_groups_by_name() {
        assert!(is_rooms_group("Salles") && is_rooms_group(" rooms ") && is_rooms_group("Räume"));
        assert!(!is_rooms_group("Équipe : Studio") && !is_rooms_group(""));
    }

    /// A hostile answer: stretches outside the window, the wrong way round, astride its
    /// edges, by the thousand, with long subjects on several lines: kept within the window,
    /// merged and capped.
    #[test]
    fn an_answer_is_kept_within_its_window() {
        let s = |a: i64, b: i64, subject: &str| BusySlot { start: a, end: b, kind: BusyKind::Busy, subject: subject.into() };
        let mut slots = vec![s(-500, 50, "astride\nthe start"), s(5000, 9000, ""), s(300, 200, ""), s(990, 2000, ""), s(-90, -10, "")];
        slots.extend((0..10_000).map(|n| BusySlot { kind: BusyKind::Tentative, ..s(100 + n % 400, 101 + n % 400, &"x".repeat(5000)) }));
        let a = within_window(Availability { email: "a@x".into(), slots, error: Some("a\nreason ".repeat(100)), ..Default::default() }, 0, 1000);
        assert!(a.slots.len() <= MAX_SLOTS);
        assert!(a.slots.iter().all(|x| x.start >= 0 && x.end <= 1000 && x.end > x.start), "{:?}", &a.slots[..3]);
        assert_eq!((a.slots[0].start, a.slots[0].end, a.slots[0].subject.as_str()), (0, 50, "astride the start"));
        assert!(a.slots.iter().any(|x| (x.start, x.end) == (990, 1000)), "cut at the window's end");
        assert!(a.slots.iter().all(|x| x.subject.chars().count() <= SLOT_SUBJECT_MAX));
        assert!(a.error.as_deref().is_some_and(|e| e.chars().count() <= REFUSAL_MAX && !e.contains('\n')));
        // Working hours: kept when they can be placed, never beside a refusal.
        use crate::pim::work_hours::{WorkHours, WorkPeriod, WorkZone};
        let hours = WorkHours { periods: vec![WorkPeriod::default(); 50], zone: WorkZone { bias: -60, ..Default::default() } };
        let kept = within_window(Availability { email: "a@x".into(), work: Some(hours.clone()), ..Default::default() }, 0, 1000);
        assert_eq!(kept.work.map(|w| w.periods.len()), Some(crate::pim::work_hours::PERIODS_MAX));
        let refused = within_window(Availability { email: "a@x".into(), error: Some("no".into()), work: Some(hours), ..Default::default() }, 0, 1000);
        assert_eq!(refused.work, None);
    }

    #[test]
    fn room_addresses_are_kept_when_they_are_ones() {
        assert_eq!(room_address(" MAILTO:Room-A@Example.com ").as_deref(), Some("room-a@example.com"));
        for bad in ["", "room", "@example.com", "room@", "a@b@c", "a b@example.com", "a@exa\r\nmple.com", "<a@example.com>", "a@example.com;x"] {
            assert_eq!(room_address(bad), None, "{bad:?}");
        }
        assert_eq!(room_address(&format!("{}@example.com", "a".repeat(300))), None);
    }

    /// A hostile answer: rooms and lists by the ten thousand, names of a megabyte on several
    /// lines, addresses that aren't, the same room twice: kept capped, short, on one line, once.
    #[test]
    fn a_hostile_room_list_is_kept_small() {
        let huge = "Room\nA ".repeat(150_000);
        let mut rooms = vec![
            Room { email: "not an address".into(), name: "Bad".into(), ..Default::default() },
            Room { email: "Big@Example.com".into(), name: huge.clone(), list: huge.clone(), equipment: true },
            Room { email: "big@example.com".into(), name: "Again".into(), ..Default::default() },
            Room { email: "plain@example.com".into(), ..Default::default() },
        ];
        rooms.extend((0..10_000).map(|n| Room { email: format!("r{n}@example.org"), name: format!("R{n}"), ..Default::default() }));
        let kept = rooms_kept(rooms);
        assert_eq!(kept.len(), MAX_ROOMS);
        assert_eq!(kept[0].email, "big@example.com");
        assert!(kept[0].equipment && kept[0].name.chars().count() <= ROOM_NAME_MAX && !kept[0].name.contains('\n'));
        assert!(kept[0].list.chars().count() <= ROOM_NAME_MAX);
        assert_eq!((kept[1].email.as_str(), kept[1].name.as_str()), ("plain@example.com", "plain@example.com"));
        let lists = lists_kept((0..10_000).map(|n| RoomList { email: format!("l{n}@example.org"), name: huge.clone() }));
        assert_eq!(lists.len(), MAX_ROOM_LISTS);
        assert!(lists.iter().all(|l| l.name.chars().count() <= ROOM_NAME_MAX));
    }

    #[test]
    fn slots_merge_when_they_touch() {
        let s = |a: i64, b: i64, kind: BusyKind| BusySlot { start: a, end: b, kind, subject: String::new() };
        let merged = merge_slots(vec![
            s(10, 20, BusyKind::Busy),
            s(0, 10, BusyKind::Busy),
            s(25, 30, BusyKind::Busy),
            s(5, 8, BusyKind::Tentative),
            s(9, 3, BusyKind::Busy),
        ]);
        assert_eq!(merged.len(), 3);
        assert_eq!((merged[0].start, merged[0].end, merged[0].kind), (0, 20, BusyKind::Busy));
        assert_eq!((merged[1].start, merged[1].end, merged[1].kind), (5, 8, BusyKind::Tentative));
        assert_eq!((merged[2].start, merged[2].end), (25, 30));
    }
}

/// A change to a meeting's guests waiting for its server's copy to be readable
/// ([`DavSync::guests_waiting`]), the rest of the change stored meanwhile with no one told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuestsWait {
    /// The syncs in a row that couldn't read it, since the user last changed the meeting.
    pub passes: u8,
    /// The guests have something stored to be told of.
    pub owed: bool,
}

impl GuestsWait {
    /// The syncs waited before the guests are told of what's stored all the same.
    pub const PASSES: u8 = 3;

    /// Nothing waits.
    pub fn is_none(&self) -> bool {
        *self == GuestsWait::default()
    }
}
