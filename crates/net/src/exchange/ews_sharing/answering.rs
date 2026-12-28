// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting request received for someone else, on Exchange through EWS: whom the server says it's
//! for, how the meeting is in *their* calendar, and the answer given there in their name.
//!
//! **Answered on the meeting in their calendar, never on the copy received.** Exchange refuses a
//! delegate's answer on their copy of the request (`ErrorCalendarIsDelegatedForAccept`…); it
//! documents a delegate finding the owner's items by naming their Calendar folder with their
//! address (explicit access), then acting on them by their ids, and says such an answer goes in
//! the owner's name, sent by the delegate. grommunio takes both ways, but answers a copy whose
//! owner it doesn't know as the delegate's own. An id in the other person's calendar isn't
//! mistaken for one of the account's: nothing goes into the delegate's calendar, nor out in the
//! delegate's name in their place.
//!
//! **What is hostile.** Whom a message was received for (`ReceivedRepresenting`) is the server's
//! word, never read in the message; but a server that keeps what a message's `winmail.dat` says of
//! it can be made to say it by a stranger. It only chooses whose calendar is looked in: the
//! meeting must be there already, put there when its request reached *them*, by the identifier the
//! server gives ([MS-OXOCAL] `PidLidCleanGlobalObjectId`), and be what the message shows
//! ([`shows_the_same`]). Names are kept on one line, an address that isn't one is nobody's.
//!
//! **Once.** Everything is read again just before the answer goes: one that isn't as the user was
//! shown it isn't sent. The request goes up once; its reply lost, their calendar says whether it
//! was taken, and it's never sent again.

use quatrelle_model::addr::directory::directory_address;
use quatrelle_model::ical::CalEvent;
use quatrelle_model::job::{AnswerFor, AnsweredFor, PERMISSION_NAME_CHARS, Principal, ReceivedFor, TheirMeeting, Whose, shows_the_same};
use quatrelle_model::pim::same_meeting;
use quatrelle_model::pim::teams::short_line;

use crate::ews::{Client, El, SAYS_NOTHING, check_message, esc, lid_uri, messages};
use crate::ews_pim::events::series_uid;
use crate::ews_pim::{calendar_folder, event_of, exception_of, occurrence_item_id};
use crate::{NetError, Result};

/// `PidLidCleanGlobalObjectId`: a meeting's identifier, the same on every copy of it, occurrences
/// included ([MS-OXOCAL] 2.2.1.28).
const CLEAN_GLOBAL_OBJECT_ID: u32 = 35;
/// The longest identifier taken (base64), and appointments looked at under one.
const MAX_IDENTIFIER: usize = 4096;
const MAX_FOUND: usize = 50;
/// More overlaps than that are said as that many.
const MAX_OVERLAPS: u32 = 99;

/// The fields read of a meeting in someone's calendar.
const MEETING_FIELDS: [&str; 15] = [
    "item:Subject",
    "item:EffectiveRights",
    "calendar:UID",
    "calendar:Start",
    "calendar:End",
    "calendar:OriginalStart",
    "calendar:IsAllDayEvent",
    "calendar:IsCancelled",
    "calendar:CalendarItemType",
    "calendar:MyResponseType",
    "calendar:Organizer",
    "calendar:Recurrence",
    "calendar:DeletedOccurrences",
    "calendar:AppointmentSequenceNumber",
    // How many of the calendar's other meetings it overlaps, worked out by the server.
    "calendar:ConflictingMeetingCount",
];

/// What the server says of a meeting's message.
struct Said {
    whose: Whose,
    /// The meeting's identifier, as the server writes it; empty when it gives none.
    goid: String,
}

/// A meeting found in someone's calendar: its item there, and how it is.
struct Found {
    /// Set only for one that can be answered.
    item: Option<String>,
    meeting: TheirMeeting,
    /// The calendar opened is the account's own (another of its addresses).
    own: bool,
}

impl From<TheirMeeting> for Found {
    fn from(meeting: TheirMeeting) -> Found {
        Found { item: None, meeting, own: false }
    }
}

/// Someone as the server names them: their address, by which kind of address, and a name.
struct Named<'a> {
    address: &'a str,
    /// An Exchange address (`/o=…`), which only the server's directory makes an email address of.
    exchange: bool,
    name: &'a str,
}

fn named<'a>(item: &'a El, element: &str) -> Option<Named<'a>> {
    let m = item.child(element)?.find("Mailbox")?;
    let address = m.text_of("EmailAddress").map(str::trim).filter(|a| !a.is_empty() && a.len() <= MAX_IDENTIFIER)?;
    let slash = address.get(..3).is_some_and(|start| start.eq_ignore_ascii_case("/o="));
    let exchange = slash || m.text_of("RoutingType").is_some_and(|t| t.trim().eq_ignore_ascii_case("EX"));
    Some(Named { address, exchange, name: m.text_of("Name").unwrap_or("") })
}

/// Whom `item` was received for, when it isn't whom it was received by: Exchange's own way to
/// tell a delegate's copy ([MS-OXODLGT] 4.2.1: the "received representing" properties are there
/// and aren't the "received by" ones). (`IsDelegated` tells of nobody, and isn't asked.) `own`: the
/// account's address; `directory`: the email address behind an Exchange one, when there's one.
/// Read as hostile: public for the fuzz target.
pub fn received_by_someone_else(item: &El, own: &str, mut directory: impl FnMut(&str) -> Result<Option<String>>) -> Result<Whose> {
    let by = named(item, "ReceivedBy");
    let Some(theirs) = named(item, "ReceivedRepresenting") else { return Ok(Whose::Own) };
    if theirs.address.eq_ignore_ascii_case(by.as_ref().map_or(own, |b| b.address)) {
        return Ok(Whose::Own);
    }
    let mut email = |n: &Named| -> Result<String> {
        let found = if n.exchange { directory(n.address)?.unwrap_or_default() } else { n.address.to_string() };
        Ok(directory_address(&found))
    };
    let address = email(&theirs)?;
    if address.is_empty() {
        return Ok(Whose::Unnamed);
    }
    let receiver = by.as_ref().map_or_else(|| Ok(own.to_string()), &mut email)?;
    if address.eq_ignore_ascii_case(&receiver) {
        return Ok(Whose::Own);
    }
    Ok(Whose::For(Principal { address, name: short_line(theirs.name, PERMISSION_NAME_CHARS) }))
}

/// The meeting's identifier an item gives, as the server writes it; empty for none, or one too long.
/// Public for the fuzz target.
pub fn identifier_of(item: &El) -> String {
    let binary = |p: &&El| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyType")).is_some_and(|t| t.eq_ignore_ascii_case("Binary"));
    let value = item.children("ExtendedProperty").find(binary).and_then(|p| p.text_of("Value")).map(str::trim);
    value.filter(|v| v.len() <= MAX_IDENTIFIER).unwrap_or_default().to_string()
}

/// How `it`, a meeting in someone's calendar, is set beside what a message shows (`shown`).
/// `adds`: the account may add to that calendar; `organizer`: their email address, when the
/// calendar gives an Exchange one. Read as hostile: public for the fuzz target.
pub fn set_beside(it: &El, shown: &CalEvent, adds: bool, organizer: Option<&str>) -> TheirMeeting {
    let Some(mut there) = event_of(it).or_else(|| exception_of(it)) else { return TheirMeeting::Another };
    if there.organizer.is_none()
        && let Some(email) = organizer
    {
        there.organizer = Some(quatrelle_model::ical::Attendee { email: email.to_string(), ..Default::default() });
    }
    // Their own meeting isn't one to answer.
    let organized = it.text_of("MyResponseType").is_some_and(|r| r.trim() == "Organizer");
    // Servers write an identifier's letters their own way.
    let upper = |uid: &str| uid.to_ascii_uppercase();
    let same = [there.uid.clone(), series_uid(&there.uid)].iter().any(|uid| same_meeting(&upper(uid), &upper(&shown.uid)));
    if organized || !same || !shows_the_same(&there, shown) {
        return TheirMeeting::Another;
    }
    if there.status == "CANCELLED" {
        return TheirMeeting::Cancelled;
    }
    // By the item's own rights, or by the calendar's where the item says none.
    let may = it.child("EffectiveRights").and_then(|r| r.text_of("Modify")).map_or(adds, |v| v.trim().eq_ignore_ascii_case("true"));
    if !may {
        return TheirMeeting::ReadOnly;
    }
    let answer = if there.my_answer.is_empty() { "NEEDS-ACTION".to_string() } else { there.my_answer };
    let overlaps = it.text_of("ConflictingMeetingCount").and_then(|n| n.trim().parse::<u32>().ok()).map(|n| n.min(MAX_OVERLAPS));
    TheirMeeting::There { answer, overlaps }
}

/// The code of an answer about someone's calendar that says it doesn't open for the account:
/// Exchange's for a folder one has no right to (`ErrorItemNotFound`, `ErrorFolderNotFound` or
/// `ErrorAccessDenied`), or for an address it has no mailbox for.
fn doesnt_open(code: &str) -> bool {
    matches!(
        code.trim(),
        "ErrorAccessDenied"
            | "ErrorFolderNotFound"
            | "ErrorItemNotFound"
            | "ErrorNonExistentMailbox"
            | "ErrorCannotFindUser"
            | "ErrorInvalidSmtpAddress"
            | "ErrorNoCalendar"
    )
}

/// Why a server refused an answer given in someone else's name, in Quatrelle's words where its
/// code is known.
fn refusal(m: &El) -> Option<String> {
    let e = check_message(m).err()?;
    let code = m.text_of("ResponseCode").map(str::trim).unwrap_or_default();
    Some(match code {
        "ErrorSendAsDenied" => "the server doesn't let you write in their name: they, or the server's administrator, give that right".into(),
        "ErrorAccessDenied" | "ErrorCreateItemAccessDenied" => "the server doesn't let you answer in their calendar: they give that right".into(),
        c if c.starts_with("ErrorCalendarIsDelegatedFor") => {
            "this server doesn't take a delegate's answer: they answer it themselves, or you do in Outlook".into()
        }
        c if c.starts_with("ErrorCalendarIsCancelledFor") => "the meeting was called off by its organizer".into(),
        "ErrorCalendarMeetingRequestIsOutOfDate" => "the meeting changed since this request".into(),
        _ => e.to_string(),
    })
}

impl Client {
    /// What the server says of messages `ids`, in the account's mailbox or `mailbox_of`'s: one
    /// request, each with its own answer. The connection lost on the way, nothing is said of any.
    fn said_each(&self, ids: &[&str], mailbox_of: Option<&str>) -> Result<Vec<Result<Said>>> {
        let list: String = ids.iter().map(|id| format!("<t:ItemId Id=\"{}\"/>", esc(id))).collect();
        let doc = self.call(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"item:ItemClass\"/><t:FieldURI FieldURI=\"message:ReceivedBy\"/>\
             <t:FieldURI FieldURI=\"message:ReceivedRepresenting\"/>{}</t:AdditionalProperties></m:ItemShape>\
             <m:ItemIds>{list}</m:ItemIds></m:GetItem>",
            lid_uri("Meeting", CLEAN_GLOBAL_OBJECT_ID, "Binary")
        ))?;
        let answers = messages(&doc);
        let item = |m: &El| m.find("Items").and_then(|i| i.kids.first()).cloned();
        let named = |m: &El, id: &str| item(m).is_some_and(|it| it.child("ItemId").and_then(|i| i.attr("Id")) == Some(id));
        let mut out = Vec::with_capacity(ids.len());
        for (n, id) in ids.iter().enumerate() {
            // Answers that aren't one for each asked say nothing of those they don't name.
            let m = if answers.len() == ids.len() { answers.get(n).copied() } else { answers.iter().copied().find(|m| named(m, id)) };
            let empty = || NetError::Protocol("an empty answer".into());
            let said = m.ok_or_else(empty).and_then(|m| {
                check_message(m)?;
                self.said_in(&item(m).ok_or_else(empty)?, mailbox_of)
            });
            match said {
                Err(e) if e.is_fatal() || e.is_refused_sign_in() => return Err(e),
                said => out.push(said),
            }
        }
        Ok(out)
    }

    /// [`Client::said_each`], of one message.
    fn said_of(&self, id: &str, mailbox_of: Option<&str>) -> Result<Said> {
        self.said_each(&[id], mailbox_of)?.pop().unwrap_or_else(|| Err(NetError::Protocol("an empty answer".into())))
    }

    /// What the server says of a meeting's message by its fields `item`. In someone's own mailbox,
    /// what came for its owner is theirs.
    fn said_in(&self, item: &El, mailbox_of: Option<&str>) -> Result<Said> {
        let goid = identifier_of(item);
        let own = self.email().to_string();
        let whose = match received_by_someone_else(item, &own, |dn| self.address_in_directory(dn))? {
            Whose::Own => match mailbox_of {
                Some(owner) if !self.is_own(owner) => {
                    let name = named(item, "ReceivedRepresenting").map(|n| short_line(n.name, PERMISSION_NAME_CHARS)).unwrap_or_default();
                    Whose::For(Principal { address: owner.trim().to_string(), name })
                }
                _ => Whose::Own,
            },
            other => other,
        };
        Ok(Said { whose, goid })
    }

    /// The address behind an Exchange address (`/o=…`), as the directory has it, asked once a
    /// session; `None` when it knows nobody so.
    fn address_in_directory(&self, exchange: &str) -> Result<Option<String>> {
        if let Some(known) = self.resolved_name(exchange) {
            return Ok(known);
        }
        let found = self.resolve(exchange)?.map(|(address, _)| directory_address(&address)).filter(|a| !a.is_empty());
        self.keep_resolved_name(exchange, found.clone());
        Ok(found)
    }

    fn is_own(&self, address: &str) -> bool {
        self.email().eq_ignore_ascii_case(address.trim())
    }

    /// Whom messages `ids`, in one mailbox, were received for: one request for them all, each with
    /// its own answer, in their order.
    pub(crate) fn whose_each(&self, ids: &[&str], mailbox: Option<&str>) -> Result<Vec<Result<Whose>>> {
        Ok(self.said_each(ids, mailbox)?.into_iter().map(|said| said.map(|s| s.whose)).collect())
    }

    /// Whom message `id` (in the account's mailbox, or in `mailbox`'s) was received for; with
    /// `look`, the meeting it shows, how it is in their calendar.
    pub(crate) fn received_for(&self, id: &str, mailbox: Option<&str>, look: Option<&CalEvent>) -> Result<ReceivedFor> {
        let said = self.said_of(id, mailbox)?;
        let (Whose::For(p), Some(shown)) = (&said.whose, look) else { return Ok(ReceivedFor { whose: said.whose, meeting: None }) };
        let found = self.look_in(p, &said.goid, shown);
        if found.own {
            return Ok(ReceivedFor { whose: Whose::Own, meeting: None });
        }
        Ok(ReceivedFor { whose: said.whose, meeting: Some(found.meeting) })
    }

    /// The meeting of this identifier in someone's calendar, as `shown` in the message.
    fn look_in(&self, p: &Principal, goid: &str, shown: &CalEvent) -> Found {
        self.looked_in(p, goid, shown).unwrap_or_else(|e| TheirMeeting::Unread(e.to_string()).into())
    }

    fn looked_in(&self, p: &Principal, goid: &str, shown: &CalEvent) -> Result<Found> {
        let theirs = calendar_folder(Some(&p.address));
        // Theirs, and the account's own beside it: an address of the account's own opens its own.
        let doc = self.call(&format!(
            "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"folder:EffectiveRights\"/></t:AdditionalProperties></m:FolderShape>\
             <m:FolderIds>{}{theirs}</m:FolderIds></m:GetFolder>",
            calendar_folder(None)
        ))?;
        let answers = messages(&doc);
        let folder_id = |m: &El| m.find("FolderId").and_then(|f| f.attr("Id")).map(str::to_string);
        let Some(opened) = answers.last() else { return Err(NetError::Protocol("an empty answer".into())) };
        if let Err(e) = check_message(opened) {
            return if doesnt_open(opened.text_of("ResponseCode").unwrap_or_default()) { Ok(TheirMeeting::NoAccess.into()) } else { Err(e) };
        }
        let id = folder_id(opened).ok_or_else(|| NetError::Protocol("a calendar without an id".into()))?;
        if answers.len() > 1 && answers.first().and_then(|m| folder_id(m)).is_some_and(|own| own == id) {
            return Ok(Found { item: None, meeting: TheirMeeting::NotThere, own: true });
        }
        let right = |of: &El, name: &str| of.find("EffectiveRights").and_then(|r| r.text_of(name)).map(|v| v.trim().eq_ignore_ascii_case("true"));
        if right(opened, "Read") == Some(false) {
            return Ok(TheirMeeting::NoAccess.into());
        }
        let adds = right(opened, "CreateContents") == Some(true);
        if goid.is_empty() {
            return Ok(TheirMeeting::NotThere.into());
        }
        let ids = self.found_in(&theirs, goid)?;
        // A series' occurrences changed on their own answer to its identifier too.
        let mut read = Vec::new();
        for id in &ids {
            if let Some(it) = self.meeting_item(id)? {
                read.push((id.clone(), it));
            }
        }
        let series = |it: &El| it.child("Recurrence").is_some();
        let alone = |it: &El| !matches!(it.text_of("CalendarItemType"), Some("Occurrence" | "Exception"));
        let at_its_time = |it: &El| it.text_of("Start").and_then(quatrelle_jmap::utc_date) == Some(shown.start);
        let first = |of: &dyn Fn(&El) -> bool| read.iter().position(|(_, it)| of(it));
        // An occurrence is its series', where they have it; one of several sent as so many
        // appointments of the same name is the one at its time.
        let whole = shown.recurrence_id.and_then(|_| first(&series));
        let one = whole.or_else(|| first(&|it| alone(it) && at_its_time(it))).or_else(|| first(&alone)).or_else(|| first(&|_| true));
        let Some((id, it)) = one.and_then(|at| read.into_iter().nth(at)) else { return Ok(TheirMeeting::NotThere.into()) };
        let (id, it) = match (shown.recurrence_id, event_of(&it)) {
            // One occurrence of a series they have: its own item, by its place in the series.
            (Some(at), Some(series)) if series.rrule.is_some() => match occurrence_item_id(self, &id, &series, at) {
                Ok((id, _)) => match self.meeting_item(&id)? {
                    Some(it) => (id, it),
                    None => return Ok(TheirMeeting::NotThere.into()),
                },
                Err(NetError::No(_) | NetError::Gone(_)) => return Ok(TheirMeeting::NotThere.into()),
                Err(e) => return Err(e),
            },
            _ => (id, it),
        };
        Ok(self.as_shown(id, &it, shown, adds))
    }

    /// The meeting `it` (item `id`) in someone's calendar, set beside what the message shows.
    fn as_shown(&self, id: String, it: &El, shown: &CalEvent, adds: bool) -> Found {
        // The organizer given by an Exchange address: asked of the directory.
        let organizer = named(it, "Organizer").filter(|o| o.exchange).and_then(|o| self.address_in_directory(o.address).ok().flatten());
        let meeting = set_beside(it, shown, adds, organizer.as_deref());
        Found { item: matches!(meeting, TheirMeeting::There { .. }).then_some(id), meeting, own: false }
    }

    /// The appointments of a calendar that have this identifier, a few at most.
    fn found_in(&self, folder: &str, goid: &str) -> Result<Vec<String>> {
        let m = self.call_one(&format!(
            "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape>\
             <m:IndexedPageItemView MaxEntriesReturned=\"{MAX_FOUND}\" Offset=\"0\" BasePoint=\"Beginning\"/>\
             <m:Restriction><t:IsEqualTo>{}<t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction>\
             <m:ParentFolderIds>{folder}</m:ParentFolderIds></m:FindItem>",
            lid_uri("Meeting", CLEAN_GLOBAL_OBJECT_ID, "Binary"),
            esc(goid)
        ))?;
        let items =
            m.find("Items").map(|i| i.kids.iter().filter_map(|k| k.child("ItemId")?.attr("Id").map(str::to_string)).take(MAX_FOUND).collect());
        Ok(items.unwrap_or_default())
    }

    /// An appointment's fields read here; `None` when it's gone.
    fn meeting_item(&self, id: &str) -> Result<Option<El>> {
        let fields: String = MEETING_FIELDS.iter().map(|f| format!("<t:FieldURI FieldURI=\"{f}\"/>")).collect();
        let doc = self.call(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{fields}</t:AdditionalProperties></m:ItemShape>\
             <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
            esc(id)
        ))?;
        let Some(m) = messages(&doc).first().copied() else { return Err(NetError::Protocol("an empty answer".into())) };
        if m.text_of("ResponseCode").map(str::trim) == Some("ErrorItemNotFound") {
            return Ok(None);
        }
        check_message(m)?;
        Ok(m.find("CalendarItem").cloned())
    }

    /// Give an answer in someone else's name to the meeting shown by message `id` (in the
    /// account's mailbox, or in `mailbox`'s): what came of it, and how the meeting is in their
    /// calendar now, when it was looked at.
    pub(crate) fn answer_for(&self, id: &str, mailbox: Option<&str>, with: &AnswerFor) -> (AnsweredFor, Option<ReceivedFor>) {
        let refused = |e: NetError| (AnsweredFor::Refused(e.to_string()), None);
        let kind = match with.answer.as_str() {
            "ACCEPTED" => "AcceptItem",
            "TENTATIVE" => "TentativelyAcceptItem",
            "DECLINED" => "DeclineItem",
            other => return refused(NetError::Refused(format!("no such answer: {other}"))),
        };
        // Asked again now: whose it is, and the meeting there.
        let said = match self.said_of(id, mailbox) {
            Ok(said) => said,
            Err(e) => return refused(e),
        };
        let p = match &said.whose {
            Whose::For(p) if p.is(&with.address) => p.clone(),
            _ => return (AnsweredFor::Changed, Some(ReceivedFor { whose: said.whose, meeting: None })),
        };
        let found = self.look_in(&p, &said.goid, &with.event);
        if found.own {
            return (AnsweredFor::Changed, Some(ReceivedFor { whose: Whose::Own, meeting: None }));
        }
        let now = |meeting: TheirMeeting| Some(ReceivedFor { whose: Whose::For(p.clone()), meeting: Some(meeting) });
        let (item, there) = match (found.item, &found.meeting) {
            (Some(item), TheirMeeting::There { answer, .. }) => (item, answer.clone()),
            (_, other) => {
                let why = match other {
                    TheirMeeting::Cancelled => "the meeting was called off by its organizer",
                    TheirMeeting::NoAccess => "their calendar doesn't open for you",
                    TheirMeeting::ReadOnly => "you may only read their calendar",
                    TheirMeeting::Another => "the meeting in their calendar isn't the one this message shows",
                    TheirMeeting::Unread(why) => why.as_str(),
                    _ => "the meeting isn't in their calendar",
                };
                return (AnsweredFor::Refused(why.to_string()), now(found.meeting.clone()));
            }
        };
        if !there.eq_ignore_ascii_case(&with.seen) {
            return (AnsweredFor::Changed, now(found.meeting));
        }
        if there.eq_ignore_ascii_case(&with.answer) {
            return (AnsweredFor::Already, now(found.meeting));
        }
        // Kept from the organizer: what the server would have sent is filed in the account's
        // Deleted Items rather than its Drafts, to be sent by mistake.
        let (disposition, filed) = if with.quiet {
            ("SaveOnly", "<m:SavedItemFolderId><t:DistinguishedFolderId Id=\"deleteditems\"/></m:SavedItemFolderId>")
        } else {
            ("SendAndSaveCopy", "")
        };
        let note = if with.quiet || with.note.is_empty() { String::new() } else { format!("<t:Body BodyType=\"Text\">{}</t:Body>", esc(&with.note)) };
        let sent = self.send_answer(&format!(
            "<m:CreateItem MessageDisposition=\"{disposition}\">{filed}<m:Items><t:{kind}>{note}<t:ReferenceItemId Id=\"{}\"/></t:{kind}></m:Items></m:CreateItem>",
            esc(&item)
        ));
        // Their calendar says what became of it: it has the answer, or the meeting declined is gone.
        // A server can take an answer and fail on what comes after (issue #385): taken all the
        // same. One it refuses is never said to be given, though their calendar has it.
        let after = self.look_in(&p, &said.goid, &with.event).meeting;
        let kept = match &after {
            TheirMeeting::There { answer, .. } => answer.eq_ignore_ascii_case(&with.answer),
            TheirMeeting::NotThere => with.answer == "DECLINED",
            _ => false,
        };
        let outcome = match sent {
            Ok(None) => AnsweredFor::Given { kept },
            // Kept there, then refused: the rest, which tells the organizer, may not have been done.
            Ok(Some(why)) if kept => AnsweredFor::Untold(why),
            Err(NetError::No(why)) if kept => AnsweredFor::Untold(why),
            Ok(Some(why)) => AnsweredFor::Refused(why),
            // It didn't say (lost on the way, unreadable, or in trouble of its own): their calendar does.
            Err(NetError::Unconfirmed(_) | NetError::Protocol(_)) if kept => AnsweredFor::Given { kept },
            Err(NetError::Unconfirmed(why) | NetError::Protocol(why)) => AnsweredFor::Unsure(why),
            // The request never went whole, or was turned away before it was read.
            Err(e) => AnsweredFor::Refused(e.to_string()),
        };
        (outcome, now(after))
    }

    /// The answer's request, up once: `Ok(Some)` with why the server refused it, `Unconfirmed` when
    /// it didn't say whether it took it.
    fn send_answer(&self, body: &str) -> Result<Option<String>> {
        let m = self.call_sending_unchecked(body).map_err(|e| if self.in_trouble() { NetError::Unconfirmed(e.to_string()) } else { e })?;
        let code = m.text_of("ResponseCode").map(str::trim).unwrap_or_default();
        match refusal(&m) {
            // Its own trouble: it may have come once the answer was taken.
            Some(why) if SAYS_NOTHING.contains(&code) => Err(NetError::Unconfirmed(why)),
            said => Ok(said),
        }
    }
}
