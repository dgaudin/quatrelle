// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How a meeting shows in a calendar and what it asks of its guests, as Outlook sets them: Show As
//! (`TRANSP`, and Microsoft's `X-MICROSOFT-CDO-BUSYSTATUS`, which says more), Private (`CLASS`),
//! whether answers are asked for (each guest's `RSVP`) and whether new times may be proposed
//! (`X-MICROSOFT-DISALLOW-COUNTER`); and which guests are optional (`ROLE`).

use super::*;
use crate::pim::teams::valid_teams_meeting_id;

/// How its time shows to others (Outlook's Show As).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShowAs {
    Free,
    Tentative,
    #[default]
    Busy,
    OutOfOffice,
    WorkingElsewhere,
}

impl ShowAs {
    /// Every one, in Outlook's order.
    pub const ALL: [ShowAs; 5] = [ShowAs::Free, ShowAs::WorkingElsewhere, ShowAs::Tentative, ShowAs::Busy, ShowAs::OutOfOffice];

    pub fn is_busy(&self) -> bool {
        *self == ShowAs::Busy
    }

    /// Microsoft's name for it (`X-MICROSOFT-CDO-BUSYSTATUS`).
    pub fn cdo(&self) -> &'static str {
        match self {
            ShowAs::Free => "FREE",
            ShowAs::Tentative => "TENTATIVE",
            ShowAs::Busy => "BUSY",
            ShowAs::OutOfOffice => "OOF",
            ShowAs::WorkingElsewhere => "WORKINGELSEWHERE",
        }
    }

    /// From Microsoft's name (iCalendar's or EWS's: `OOF`, `WorkingElsewhere`…), any case.
    pub fn from_cdo(s: &str) -> Option<ShowAs> {
        let s = s.trim();
        ShowAs::ALL.into_iter().find(|x| x.cdo().eq_ignore_ascii_case(s))
    }

    /// Microsoft Graph's name for it (`showAs` on an event).
    pub fn graph(&self) -> &'static str {
        match self {
            ShowAs::Free => "free",
            ShowAs::WorkingElsewhere => "workingElsewhere",
            ShowAs::Tentative => "tentative",
            ShowAs::Busy => "busy",
            ShowAs::OutOfOffice => "oof",
        }
    }

    /// The command parameter's name for it (`free`, `outOfOffice`…).
    pub fn param(&self) -> &'static str {
        match self {
            ShowAs::Free => "free",
            ShowAs::Tentative => "tentative",
            ShowAs::Busy => "busy",
            ShowAs::OutOfOffice => "outOfOffice",
            ShowAs::WorkingElsewhere => "workingElsewhere",
        }
    }

    pub fn from_param(s: &str) -> Option<ShowAs> {
        ShowAs::ALL.into_iter().find(|x| x.param().eq_ignore_ascii_case(s.trim()))
    }
}

/// What the organizer meant the time to show as for a guest who accepts
/// (`X-MICROSOFT-CDO-INTENDEDSTATUS`): the first such line among the extra lines that reads.
pub fn intended_show_as(e: &CalEvent) -> Option<ShowAs> {
    e.extra.iter().find_map(|l| {
        let (head, value) = l.split_once(':')?;
        let name = head.split(';').next().unwrap_or("").trim();
        if !name.eq_ignore_ascii_case("X-MICROSOFT-CDO-INTENDEDSTATUS") {
            return None;
        }
        ShowAs::from_cdo(value)
    })
}

/// A guest answered (`partstat`, any case). Outlook sends the guest's copy tentative until it is
/// answered, so accepting turns it into what the organizer meant (else Busy); accepting
/// tentatively makes it Tentative unless it shows Free; anything else leaves it as it is.
pub fn show_as_answered(e: &mut CalEvent, partstat: &str) {
    let p = partstat.trim();
    if p.eq_ignore_ascii_case("ACCEPTED") {
        if let Some(intent) = intended_show_as(e) {
            e.show_as = intent;
        } else if e.show_as == ShowAs::Tentative {
            e.show_as = ShowAs::Busy;
        }
    } else if p.eq_ignore_ascii_case("TENTATIVE") && e.show_as != ShowAs::Free {
        e.show_as = ShowAs::Tentative;
    }
}

/// Whether the user's answer to a meeting is still awaited (`mine`: the user's addresses, in
/// lower case). The user's own answer as the server keeps it (`my_answer`, Exchange's
/// `MyResponseType`) comes first, as the answer shown does: Exchange can leave the user's line
/// among the guests waiting after the meeting was accepted from another program, and such a
/// meeting asked for an answer already given. Without one, the user's line among the guests
/// says. A meeting called off awaits nothing: the caller knows (an occurrence can be).
pub fn awaits_answer(e: &CalEvent, mine: &[String]) -> bool {
    if !e.my_answer.trim().is_empty() {
        return e.my_answer.trim().eq_ignore_ascii_case("NEEDS-ACTION");
    }
    e.attendees.iter().any(|a| mine.contains(&a.email.to_ascii_lowercase()) && a.partstat == "NEEDS-ACTION")
}

/// Which kind of private something is. The lock shows one way, but each has its own word, kept
/// through a change so that editing a title doesn't change what it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrivateKind {
    #[default]
    Private,
    Confidential,
    /// Exchange's Personal, which iCalendar has no word for: `CLASS:X-PERSONAL`.
    Personal,
}

impl PrivateKind {
    /// Plain Private, the default.
    pub fn is_plain(&self) -> bool {
        *self == PrivateKind::Private
    }

    /// The kind a `CLASS` names; `None` for one that isn't private.
    pub fn from_class(value: &str) -> Option<PrivateKind> {
        match value.trim().to_ascii_uppercase().as_str() {
            "PRIVATE" => Some(PrivateKind::Private),
            "CONFIDENTIAL" => Some(PrivateKind::Confidential),
            "X-PERSONAL" => Some(PrivateKind::Personal),
            _ => None,
        }
    }

    /// Its `CLASS`.
    pub fn class(self) -> &'static str {
        match self {
            PrivateKind::Private => "PRIVATE",
            PrivateKind::Confidential => "CONFIDENTIAL",
            PrivateKind::Personal => "X-PERSONAL",
        }
    }

    /// The kind an Exchange `Sensitivity` names; `None` for `Normal`.
    pub fn from_sensitivity(value: &str) -> Option<PrivateKind> {
        [PrivateKind::Private, PrivateKind::Confidential, PrivateKind::Personal]
            .into_iter()
            .find(|k| k.sensitivity().eq_ignore_ascii_case(value.trim()))
    }

    /// Its Exchange `Sensitivity`.
    pub fn sensitivity(self) -> &'static str {
        match self {
            PrivateKind::Private => "Private",
            PrivateKind::Confidential => "Confidential",
            PrivateKind::Personal => "Personal",
        }
    }
}

/// An optional guest (`ROLE=OPT-PARTICIPANT`), Outlook's Optional line.
pub const OPTIONAL: &str = "OPT-PARTICIPANT";

impl Attendee {
    /// Invited as optional rather than required.
    pub fn is_optional(&self) -> bool {
        self.role == OPTIONAL
    }
}

/// The role a guest's `ROLE` gives, as kept (a required one, the default, is kept empty).
pub(super) fn role_of(param: Option<&str>) -> String {
    match param.map(|r| r.trim().to_ascii_uppercase()) {
        Some(r) if matches!(r.as_str(), "OPT-PARTICIPANT" | "NON-PARTICIPANT" | "CHAIR") => r,
        _ => String::new(),
    }
}

/// A guest's kind (`CUTYPE`, RFC 5545 §3.2.3) as kept, to be written back as it came: in
/// capitals, of letters, digits and `-` alone, 30 of them at most (it goes back into a line); a
/// person's (`INDIVIDUAL`, the default) kept empty.
pub fn cutype_kept(v: &str) -> String {
    let t: String = v.trim().trim_matches('"').chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(30).collect();
    let t = t.to_ascii_uppercase();
    if t == "INDIVIDUAL" { String::new() } else { t }
}

/// Whether a kind is a room's or equipment's, which its own calendar answers for.
pub fn is_resource_type(cutype: &str) -> bool {
    matches!(cutype, "ROOM" | "RESOURCE")
}

/// Read one of the properties this module knows into `e`; `false` for any other. `said`: the
/// event's Microsoft status was read already (it says more than `TRANSP`, whichever comes first).
pub(super) fn read(e: &mut CalEvent, name: &str, value: &str, said: &mut bool) -> bool {
    match name {
        "X-MICROSOFT-CDO-BUSYSTATUS" => {
            if let Some(s) = ShowAs::from_cdo(value) {
                e.show_as = s;
                *said = true;
            }
        }
        "TRANSP" => {
            if !*said && value.trim().eq_ignore_ascii_case("TRANSPARENT") {
                e.show_as = ShowAs::Free;
            }
        }
        "CLASS" => {
            let kind = PrivateKind::from_class(value);
            e.private = kind.is_some();
            e.private_kind = kind.unwrap_or_default();
        }
        "X-MICROSOFT-DISALLOW-COUNTER" => e.no_new_times = value.trim().eq_ignore_ascii_case("TRUE"),
        "X-QUATRELLE-WEBEX-ID" => e.webex_id = Some(value.trim()).filter(|v| valid_webex_id(v)).map(str::to_string),
        "X-QUATRELLE-TALK-LINK" => e.talk_link = Some(value.trim()).filter(|v| crate::talk_link_parts(v).is_some()).map(str::to_string),
        "X-QUATRELLE-TEAMS-ID" => e.teams_meeting_id = Some(value.trim()).filter(|v| valid_teams_meeting_id(v)).map(str::to_string),
        _ => return false,
    }
    true
}

/// A Webex meeting id that is safe to keep and to put in an address: 1 to 200 ASCII letters,
/// digits, `_` and `-`.
pub fn valid_webex_id(id: &str) -> bool {
    (1..=200).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Its lines for what this module knows (none for a busy, public event that takes answers and
/// new times, the defaults).
pub(super) fn lines(e: &CalEvent) -> Vec<String> {
    let mut out = Vec::new();
    if e.show_as == ShowAs::Free {
        out.push("TRANSP:TRANSPARENT".to_string());
    }
    if !e.show_as.is_busy() {
        out.push(format!("X-MICROSOFT-CDO-BUSYSTATUS:{}", e.show_as.cdo()));
    }
    if e.private {
        out.push(format!("CLASS:{}", e.private_kind.class()));
    }
    if e.no_new_times {
        out.push("X-MICROSOFT-DISALLOW-COUNTER:TRUE".to_string());
    }
    if let Some(id) = e.webex_id.as_deref().filter(|id| valid_webex_id(id)) {
        out.push(format!("X-QUATRELLE-WEBEX-ID:{id}"));
    }
    if let Some(link) = e.talk_link.as_deref().filter(|l| crate::talk_link_parts(l).is_some()) {
        out.push(format!("X-QUATRELLE-TALK-LINK:{link}"));
    }
    if let Some(id) = e.teams_meeting_id.as_deref().filter(|id| valid_teams_meeting_id(id)) {
        out.push(format!("X-QUATRELLE-TEAMS-ID:{id}"));
    }
    out
}

/// Whether going from `old` to `new` moves the meeting: its start, its end, all day or not, or how
/// it repeats (its rule or its added days). Its guests answered for another time, so they're asked
/// again, as Outlook asks them (RFC 5546 §2.1.4 has the organizer set their answers back for such
/// a change). Its title, notes or place changed alone keep their answers.
pub fn moved_for_guests(old: &CalEvent, new: &CalEvent) -> bool {
    old.start != new.start || old.end != new.end || old.all_day != new.all_day || old.rrule != new.rrule || old.rdates != new.rdates
}

/// Whether an event is a series: a rule repeats it, or days are added to it (`RDATE`), which a
/// series can be made of alone.
pub fn is_series(e: &CalEvent) -> bool {
    e.rrule.is_some() || !e.rdates.is_empty()
}

/// Whether going from `old` to `new` is a change that makes a new version of the meeting, its
/// `SEQUENCE` raised (RFC 5546 §2.1.4): it moves ([`moved_for_guests`]), takes days out of its
/// series, or changes its status. Its title, notes, place or guests alone don't: the answers and
/// proposals given for it still speak of it as it is.
pub fn significant_change(old: &CalEvent, new: &CalEvent) -> bool {
    moved_for_guests(old, new) || old.exdates != new.exdates || !old.status.trim().eq_ignore_ascii_case(new.status.trim())
}

/// Each guest of `e` asked to answer again (`PARTSTAT=NEEDS-ACTION`, `RSVP=TRUE`), the meeting
/// having moved ([`moved_for_guests`]): all but those at `own` addresses (the user's own place, in
/// any case, with or without `mailto:`) and those who handed theirs on, whose delegate is asked
/// instead.
pub fn ask_guests_again(e: &mut CalEvent, own: &[String]) {
    let plain = |a: &str| {
        let a = a.trim();
        match a.get(..7) {
            Some(m) if m.eq_ignore_ascii_case("mailto:") => a.get(7..).unwrap_or_default().trim().to_string(),
            _ => a.to_string(),
        }
    };
    for a in e.attendees.iter_mut() {
        let email = plain(&a.email);
        if own.iter().any(|o| plain(o).eq_ignore_ascii_case(&email)) || a.partstat.eq_ignore_ascii_case("DELEGATED") {
            continue;
        }
        a.partstat = "NEEDS-ACTION".into();
        a.rsvp = true;
    }
}

/// The comment an answer goes with (`COMMENT`, RFC 5546 §3.2.3), in place of any the meeting came
/// with; empty: none. It goes first among the lines kept, so it's never inside one of the
/// components they hold (one cut short), whose own comments stay.
pub fn set_comment(e: &mut CalEvent, text: &str) {
    let mut depth = 0usize;
    e.extra.retain(|raw| {
        let name = raw.split([':', ';']).next().unwrap_or_default().trim().to_ascii_uppercase();
        match name.as_str() {
            "BEGIN" => depth = depth.saturating_add(1),
            "END" => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth > 0 || name != "COMMENT"
    });
    if !text.is_empty() {
        e.extra.insert(0, format!("COMMENT:{}", escape(text)));
    }
}
