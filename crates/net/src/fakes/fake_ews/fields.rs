// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server: which fields Exchange knows, what the fields of a message's text give, and
//! an item as an answer has it.

use super::*;
use crate::exchange::ews::{
    PID_LID_COMMON_END, PID_LID_COMMON_START, PID_LID_FLAG_REQUEST, PID_LID_REMINDER_SET, PID_LID_REMINDER_SIGNAL_TIME, PID_LID_REMINDER_TIME,
    PID_LID_TASK_DUE_DATE, PID_LID_TASK_START_DATE, PID_LID_TO_DO_TITLE,
};

/// The `item:` and `message:` names Exchange knows, from Microsoft's FieldURI page. A `GetItem`
/// naming any other is refused whole, whatever the other fields are.
pub(super) const MICROSOFT_FIELDS: [&str; 63] = [
    "item:ArchiveTag",
    "item:Attachments",
    "item:Body",
    "item:Categories",
    "item:ConversationId",
    "item:Culture",
    "item:DateTimeCreated",
    "item:DateTimeReceived",
    "item:DateTimeSent",
    "item:DisplayCc",
    "item:DisplayTo",
    "item:EffectiveRights",
    "item:Flag",
    "item:HasAttachments",
    "item:Importance",
    "item:InReplyTo",
    "item:InstanceKey",
    "item:InternetMessageHeaders",
    "item:IsAssociated",
    "item:IsDraft",
    "item:IsFromMe",
    "item:IsResend",
    "item:IsSubmitted",
    "item:IsUnmodified",
    "item:ItemClass",
    "item:ItemId",
    "item:LastModifiedName",
    "item:LastModifiedTime",
    "item:MimeContent",
    "item:NormalizedBody",
    "item:ParentFolderId",
    "item:PolicyTag",
    "item:Preview",
    "item:ReminderDueBy",
    "item:ReminderIsSet",
    "item:ReminderMinutesBeforeStart",
    "item:ResponseObjects",
    "item:RetentionDate",
    "item:Sensitivity",
    "item:Size",
    "item:StoreEntryId",
    "item:Subject",
    "item:TextBody",
    "item:UniqueBody",
    "message:ApprovalRequestData",
    "message:BccRecipients",
    "message:CcRecipients",
    "message:ConversationIndex",
    "message:ConversationTopic",
    "message:From",
    "message:InternetMessageId",
    "message:IsDeliveryReceiptRequested",
    "message:IsRead",
    "message:IsReadReceiptRequested",
    "message:IsResponseRequested",
    "message:ReceivedBy",
    "message:ReceivedRepresenting",
    "message:References",
    "message:ReminderMessageData",
    "message:ReplyTo",
    "message:Sender",
    "message:ToRecipients",
    "message:VotingInformation",
];

/// What the fake makes of a request for the messages' first lines (`item:Preview`), under Exchange
/// 2013's version: under an older one it's refused, being that version's field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Previews {
    /// Given, as Exchange 2013 and later.
    #[default]
    Given,
    /// Not said, the rest answered.
    LeftOut,
    /// The whole request refused (a SOAP fault), or each message of it.
    Refused,
    RefusedEach,
}

/// `item:Preview` as the fake cuts it (Microsoft's pages give no length; 255 characters is what
/// Microsoft Graph's `bodyPreview` has).
const PREVIEW_LENGTH: usize = 255;

impl Data {
    /// Whether a request naming `item:Preview` is refused whole: by this server, or for the
    /// version it goes under.
    pub(super) fn refuses_previews(&self, op: &El, version: &str) -> bool {
        fields_named(op).contains(&"item:Preview")
            && (self.previews == Previews::Refused || self.reminders.before_2013 || !version.starts_with("Exchange2013"))
    }

    /// An item's answer with its first lines, when they're asked for and given.
    pub(super) fn with_preview(&self, x: String, it: &It, op: &El) -> String {
        if self.previews != Previews::Given || !fields_named(op).contains(&"item:Preview") {
            return x;
        }
        let text: String = quatrelle_mime::parse(&it.raw).map(|p| p.text).unwrap_or_default().chars().take(PREVIEW_LENGTH).collect();
        x.replacen("</t:Message>", &format!("<t:Preview>{}</t:Preview></t:Message>", esc(&text)), 1)
    }
}

/// The fields a request names one by one.
pub(super) fn fields_named(op: &El) -> Vec<&str> {
    op.find("AdditionalProperties").map(|a| a.kids.iter().filter_map(|f| f.attr("FieldURI")).collect()).unwrap_or_default()
}

/// The list of an item's files, as `GetItem` gives it: no bytes, nothing when it has none.
pub(super) fn files_xml(it: &It, p: &quatrelle_mime::Parsed) -> String {
    let files: String = p
        .attachments
        .iter()
        .map(|a| {
            let element = if a.mime.eq_ignore_ascii_case("message/rfc822") { "ItemAttachment" } else { "FileAttachment" };
            let cid = a.content_id.as_deref().map(|c| format!("<t:ContentId>{}</t:ContentId>", esc(c))).unwrap_or_default();
            format!(
                "<t:{element}><t:AttachmentId Id=\"{}:{}\"/><t:Name>{}</t:Name><t:ContentType>{}</t:ContentType>{cid}<t:Size>{}</t:Size><t:IsInline>{}</t:IsInline></t:{element}>",
                it.id,
                a.index,
                esc(&a.name),
                esc(&a.mime),
                a.size,
                a.inline
            )
        })
        .collect();
    if files.is_empty() { files } else { format!("<t:Attachments>{files}</t:Attachments>") }
}

/// What `item:Body` and the fields asked with it add to an item: its text, the list of its files,
/// its class and importance.
pub(super) fn text_fields(it: &It, p: &quatrelle_mime::Parsed) -> String {
    let (kind, body) = if p.had_html { ("HTML", format!("<p>{}</p>", esc(&p.text))) } else { ("Text", p.text.clone()) };
    let files = files_xml(it, p);
    let importance = match quatrelle_mime::summary_from_header(&it.raw, Default::default(), Default::default(), 0, 0).importance {
        1 => "High",
        -1 => "Low",
        _ => "Normal",
    };
    format!(
        "<t:ItemClass>{}</t:ItemClass><t:Body BodyType=\"{kind}\">{}</t:Body>{files}<t:Importance>{importance}</t:Importance>",
        esc(&it.class),
        esc(&body)
    )
}

/// The last thing done with a message, as Exchange keeps it: `PidTagLastVerbExecuted` (102
/// replied to the sender, 103 to all, 104 forwarded…), `PidTagLastVerbExecutionTime` when, and
/// `PidTagIconIndex` the icon Outlook's list draws.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Verb {
    pub last: Option<String>,
    pub time: Option<String>,
    pub icon: Option<String>,
}

/// A message's follow-up as Exchange keeps it ([MS-OXOFLAG] 2.2.1): its start and due dates
/// (`PidLidTaskStartDate`, `PidLidTaskDueDate`, with `PidLidCommonStart`/`PidLidCommonEnd` the
/// same midnights in the local zone), its reminder (`PidLidReminderSet`, `PidLidReminderTime`,
/// `PidLidReminderSignalTime`) and its title (`PidLidFlagRequest`), each as Exchange writes it
/// (`2026-10-30T09:12:00Z`) when it has one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FollowUp {
    pub start: Option<String>,
    pub due: Option<String>,
    pub common_start: Option<String>,
    pub common_end: Option<String>,
    pub reminder_set: bool,
    pub reminder_time: Option<String>,
    pub reminder_signal: Option<String>,
    pub request: Option<String>,
    /// The task's title (`PidLidToDoTitle`, 0x85A4), what the To-Do List shows as the row's
    /// subject when Outlook set one.
    pub title: Option<String>,
    /// The flag's colour as Outlook 2003 wrote it (`PidTagFollowupIcon`, 0x1095), kept as
    /// written: Outlook takes a coloured flag on an item for one of its colour categories.
    pub icon: Option<String>,
}

/// A message's follow-up as Exchange gives it, with the last thing done with it ([`Verb`]).
pub(super) fn follow_up_xml(f: &FollowUp) -> String {
    let mut x = String::new();
    let lid = |set: &str, id: u32, kind: &str, value: &str| {
        format!(
            "<t:ExtendedProperty><t:ExtendedFieldURI DistinguishedPropertySetId=\"{set}\" PropertyId=\"{id}\" PropertyType=\"{kind}\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
            esc(value)
        )
    };
    if let Some(v) = &f.start {
        x.push_str(&lid("Task", PID_LID_TASK_START_DATE, "SystemTime", v));
    }
    if let Some(v) = &f.due {
        x.push_str(&lid("Task", PID_LID_TASK_DUE_DATE, "SystemTime", v));
    }
    if let Some(v) = &f.common_start {
        x.push_str(&lid("Common", PID_LID_COMMON_START, "SystemTime", v));
    }
    if let Some(v) = &f.common_end {
        x.push_str(&lid("Common", PID_LID_COMMON_END, "SystemTime", v));
    }
    if f.reminder_set {
        x.push_str(&lid("Common", PID_LID_REMINDER_SET, "Boolean", "true"));
    }
    if let Some(v) = &f.reminder_time {
        x.push_str(&lid("Common", PID_LID_REMINDER_TIME, "SystemTime", v));
    }
    if let Some(v) = &f.reminder_signal {
        x.push_str(&lid("Common", PID_LID_REMINDER_SIGNAL_TIME, "SystemTime", v));
    }
    if let Some(v) = &f.request {
        x.push_str(&lid("Common", PID_LID_FLAG_REQUEST, "String", v));
    }
    if let Some(v) = &f.title {
        x.push_str(&lid("Common", PID_LID_TO_DO_TITLE, "String", v));
    }
    x
}

/// A message's follow-up flag as Exchange gives it: `PidTagFlagStatus` (2 flagged, 1 complete)
/// and `PidTagFlagCompleteTime` when it has one; with the last thing done with it ([`Verb`]) and
/// when, and the follow-up's dates and reminder ([`FollowUp`]). Its icon comes only when asked
/// for ([`kind_xml`]).
pub(super) fn flag_xml(flagged: bool, complete: bool, time: Option<&str>, verb: &Verb, follow_up: &FollowUp) -> String {
    let status = if flagged { Some(2) } else { complete.then_some(1) };
    let mut x = status
        .map(|v| {
            format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/><t:Value>{v}</t:Value></t:ExtendedProperty>"
            )
        })
        .unwrap_or_default();
    if let Some(t) = time {
        x.push_str(&format!(
            "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x1091\" PropertyType=\"SystemTime\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
            esc(t)
        ));
    }
    for (tag, kind, v) in [("0x1081", "Integer", &verb.last), ("0x1082", "SystemTime", &verb.time)] {
        if let Some(v) = v {
            x.push_str(&format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"{kind}\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                esc(v)
            ));
        }
    }
    x.push_str(&follow_up_xml(follow_up));
    x
}

/// An `UpdateItem` change to the follow-up flag taken (`SetItemField` or `DeleteItemField` of
/// `0x1090` or `0x1091`), or to the last thing done with it (`0x1081`, `0x1082`, `0x1080`).
pub(super) fn take_flag_update(it: &mut It, u: &El) {
    let set = u.name == "SetItemField";
    // The follow-up's dates, reminder and title, by the property set and id Exchange names
    // them ([MS-OXPROPS] 1.3.2).
    if let Some(uri) = u.find("ExtendedFieldURI")
        && let (Some(id), Some(set_name)) = (uri.attr("PropertyId"), uri.attr("DistinguishedPropertySetId"))
    {
        let v = u.find("Value").map(|v| v.text.trim().to_string()).filter(|_| set);
        let Ok(id) = id.parse::<u32>() else { return };
        match (set_name, id) {
            ("Task", PID_LID_TASK_START_DATE) => it.follow_up.start = v,
            ("Task", PID_LID_TASK_DUE_DATE) => it.follow_up.due = v,
            ("Common", PID_LID_COMMON_START) => it.follow_up.common_start = v,
            ("Common", PID_LID_COMMON_END) => it.follow_up.common_end = v,
            ("Common", PID_LID_REMINDER_SET) => it.follow_up.reminder_set = set && v.as_deref() == Some("true"),
            ("Common", PID_LID_REMINDER_TIME) => it.follow_up.reminder_time = v,
            ("Common", PID_LID_REMINDER_SIGNAL_TIME) => it.follow_up.reminder_signal = v,
            ("Common", PID_LID_FLAG_REQUEST) => it.follow_up.request = v,
            ("Common", PID_LID_TO_DO_TITLE) => it.follow_up.title = v,
            _ => {}
        }
        return;
    }
    match u.find("ExtendedFieldURI").and_then(|e| e.attr("PropertyTag")) {
        Some("0x1090") => {
            let v = u.find("Value").map(|v| v.text.trim().to_string());
            it.flagged = set && v.as_deref() == Some("2");
            it.complete = set && v.as_deref() == Some("1");
        }
        Some("0x1091") => it.complete_time = u.find("Value").map(|v| v.text.trim().to_string()).filter(|_| set),
        Some("0x1095") => it.follow_up.icon = u.find("Value").map(|v| v.text.trim().to_string()).filter(|_| set),
        // The last thing done with it, when, and its icon (as written).
        Some(tag @ ("0x1081" | "0x1082" | "0x1080")) => {
            let v = u.find("Value").map(|v| v.text.trim().to_string()).filter(|_| set);
            match tag {
                "0x1081" => it.verb.last = v,
                "0x1082" => it.verb.time = v,
                _ => it.verb.icon = v,
            }
        }
        _ => {}
    }
}

/// A restriction's range on `PidTagLastVerbExecuted` (`0x1081` at least and at most so much).
pub(super) fn verb_range(restriction: &El) -> Option<(i64, i64)> {
    let bound = |name: &str| {
        let mut all = Vec::new();
        restriction.all(name, &mut all);
        all.into_iter()
            .find(|c| c.find("ExtendedFieldURI").and_then(|e| e.attr("PropertyTag")) == Some("0x1081"))
            .and_then(|c| c.find("Constant").and_then(|k| k.attr("Value")).and_then(|v| v.parse().ok()))
    };
    Some((bound("IsGreaterThanOrEqualTo")?, bound("IsLessThanOrEqualTo")?))
}

/// Whether a request's shape asks for what a message is: its class (`item:ItemClass`) and its
/// icon (`PidTagIconIndex`, `0x1080`).
pub(super) fn kind_asked(op: &El) -> (bool, bool) {
    let Some(shape) = op.find("AdditionalProperties") else { return (false, false) };
    let class = shape.kids.iter().any(|f| f.attr("FieldURI") == Some("item:ItemClass"));
    let icon = shape.kids.iter().any(|f| f.name == "ExtendedFieldURI" && f.attr("PropertyTag") == Some("0x1080"));
    (class, icon)
}

/// A message's class and icon, as far as they're asked for (its icon only when it has one).
pub(super) fn kind_xml(it: &It, class: bool, icon: bool) -> String {
    let mut x = if class { format!("<t:ItemClass>{}</t:ItemClass>", esc(&it.class)) } else { String::new() };
    if let Some(v) = it.verb.icon.as_deref().filter(|_| icon) {
        x.push_str(&format!(
            "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x1080\" PropertyType=\"Integer\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
            esc(v)
        ));
    }
    x
}

/// An item's answer (`<t:Message>…</t:Message>`) with its class and icon, as far as `op` asks for
/// them; the class not again when the text's fields carry it (`text`).
pub(super) fn with_kind(x: String, it: &It, op: &El, text: bool) -> String {
    let (class, icon) = kind_asked(op);
    let more = kind_xml(it, class && !text, icon);
    match x.rfind("</t:Message>") {
        Some(at) if !more.is_empty() => format!("{}{more}{}", x.get(..at).unwrap_or_default(), x.get(at..).unwrap_or_default()),
        _ => x,
    }
}

/// The search for what messages are (`FindItem` restricted to an `Or` of classes by their start,
/// `Contains` `Prefixed` on `item:ItemClass`, and of last verbs, `IsEqualTo` on `0x1081`).
pub(super) struct KindsSearch {
    starts: Vec<String>,
    verbs: Vec<String>,
}

impl KindsSearch {
    /// Whether a message is one the search finds: its class starts with one of them (without
    /// case), or its last verb is one of them.
    pub(super) fn admits(&self, it: &It) -> bool {
        let class = it.class.to_ascii_lowercase();
        self.starts.iter().any(|s| class.starts_with(s.as_str())) || it.verb.last.as_ref().is_some_and(|v| self.verbs.contains(v))
    }
}

/// The search for what messages are, if a restriction is one.
pub(super) fn kinds_search(restriction: &El) -> Option<KindsSearch> {
    let or = restriction.find("Or")?;
    let mut contains = Vec::new();
    or.all("Contains", &mut contains);
    let starts: Vec<String> = contains
        .iter()
        .filter(|c| c.find("FieldURI").and_then(|f| f.attr("FieldURI")) == Some("item:ItemClass"))
        .filter_map(|c| c.find("Constant").and_then(|k| k.attr("Value")).map(str::to_ascii_lowercase))
        .collect();
    if starts.is_empty() {
        return None;
    }
    let mut equal = Vec::new();
    or.all("IsEqualTo", &mut equal);
    let verbs = equal
        .iter()
        .filter(|c| c.find("ExtendedFieldURI").and_then(|e| e.attr("PropertyTag")) == Some("0x1081"))
        .filter_map(|c| c.find("Constant").and_then(|k| k.attr("Value")).map(str::to_string))
        .collect();
    Some(KindsSearch { starts, verbs })
}

/// Whether a restriction is one Exchange refuses as invalid (`ErrorInvalidRequest`): a
/// comparison names its field first ([MS-OXWSSRCH] `IsEqualTo` and the others), not wrapped in a
/// `FieldURIOrConstant`, and that field is one EWS has (a message's class is `item:ItemClass`;
/// there is no `message:MessageClass`).
pub(super) fn restriction_refused(restriction: &El) -> bool {
    const COMPARISONS: [&str; 6] = ["IsEqualTo", "IsNotEqualTo", "IsGreaterThan", "IsGreaterThanOrEqualTo", "IsLessThan", "IsLessThanOrEqualTo"];
    const PATHS: [&str; 3] = ["FieldURI", "ExtendedFieldURI", "IndexedFieldURI"];
    let mut fields = Vec::new();
    restriction.all("FieldURI", &mut fields);
    if fields.iter().any(|f| f.attr("FieldURI") == Some("message:MessageClass")) {
        return true;
    }
    COMPARISONS.iter().any(|name| {
        let mut found = Vec::new();
        restriction.all(name, &mut found);
        found.iter().any(|c| c.kids.first().is_none_or(|first| !PATHS.contains(&first.name.as_str())))
    })
}

/// Whether a field URI names its property on the type it's declared on, as Exchange checks it: an
/// `item:` property is on `ItemType`, a `calendar:` one on `CalendarItemType`. One on the wrong
/// type is refused for the whole request ("The request is invalid."), which is what a reminder
/// sent as `calendar:ReminderIsSet` got. What the lists don't know is left alone.
pub(super) fn field_uri_is_known(uri: &str) -> bool {
    const ITEM: [&str; 8] = ["Subject", "Body", "Categories", "Sensitivity", "ReminderIsSet", "ReminderMinutesBeforeStart", "Importance", "IsDraft"];
    const CALENDAR: [&str; 11] = [
        "Start",
        "End",
        "IsAllDayEvent",
        "Location",
        "Recurrence",
        "UID",
        "RequiredAttendees",
        "OptionalAttendees",
        "Resources",
        "LegacyFreeBusyStatus",
        "TimeZone",
    ];
    const TASK: [&str; 6] = ["DueDate", "StartDate", "PercentComplete", "Status", "CompleteDate", "Recurrence"];
    let Some((kind, name)) = uri.split_once(':') else { return false };
    match kind {
        "item" => !CALENDAR.contains(&name) && !TASK.contains(&name),
        "calendar" => !ITEM.contains(&name),
        "task" => TASK.contains(&name),
        _ => true,
    }
}

impl Data {
    /// An item as an answer has it: with its whole source when `mime_content`, with its text and
    /// the list of its files when `text` (`item:Body` asked for).
    pub(super) fn item_xml(&self, it: &It, mime_content: bool, text: bool) -> String {
        let p = quatrelle_mime::parse(&it.raw).unwrap_or_default();
        let mb = |a: &quatrelle_model::EmailAddress| {
            format!(
                "<t:Mailbox><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Mailbox>",
                esc(&a.name),
                esc(&a.email)
            )
        };
        let ext = |tag: &str, v: i64| {
            format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"Integer\"/><t:Value>{v}</t:Value></t:ExtendedProperty>"
            )
        };
        let mut x = format!("<t:Message><t:ItemId Id=\"{}\" ChangeKey=\"ck\"/>", it.id);
        if mime_content {
            x.push_str(&format!("<t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent>", crate::imap::base64(&self.grommunio.source(&it.raw))));
        }
        x.push_str(&format!(
            "<t:Subject>{}</t:Subject><t:DateTimeReceived>{}</t:DateTimeReceived><t:Size>{}</t:Size><t:HasAttachments>{}</t:HasAttachments>",
            esc(&p.subject),
            it.received,
            it.raw.len(),
            !p.attachments.is_empty()
        ));
        if text {
            x.push_str(&text_fields(it, &p));
        }
        x.push_str(&flag_xml(it.flagged, it.complete, it.complete_time.as_deref(), &it.verb, &it.follow_up));
        x.push_str(&ext("0x0E07", self.outbox_flags(it).map_or(if it.draft { 8 } else { 1 }, i64::from)));
        if !it.voting.is_empty() {
            x.push_str(&format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34080\" PropertyType=\"Binary\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                crate::imap::base64(&it.voting)
            ));
        }
        if !it.vote.is_empty() {
            x.push_str(&format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"34084\" PropertyType=\"String\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                esc(&it.vote)
            ));
        }
        // What it answers, as its MAPI properties (`PidTagInReplyToId`, `PidTagInternetReferences`),
        // with the item's other extended properties: before the message's own fields, as the
        // schema orders them.
        let refs: Vec<String> = p.references.iter().map(|r| format!("<{r}>")).collect();
        for (tag, v) in
            [("0x1042", (!p.in_reply_to.is_empty()).then(|| format!("<{}>", p.in_reply_to))), ("0x1039", (!refs.is_empty()).then(|| refs.join(" ")))]
        {
            if let Some(v) = v {
                x.push_str(&format!(
                    "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"String\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                    esc(&v)
                ));
            }
        }
        x.push_str(&format!("<t:ToRecipients>{}</t:ToRecipients>", p.to.iter().map(mb).collect::<String>()));
        if !p.cc.is_empty() {
            x.push_str(&format!("<t:CcRecipients>{}</t:CcRecipients>", p.cc.iter().map(mb).collect::<String>()));
        }
        x.push_str(&format!("<t:From>{}</t:From>", mb(&p.from)));
        x.push_str(&format!(
            "<t:InternetMessageId>&lt;{}&gt;</t:InternetMessageId><t:IsRead>{}</t:IsRead>{}</t:Message>",
            esc(&p.message_id),
            it.read,
            categories_xml(&it.categories)
        ));
        x
    }

    /// `GetUserConfiguration`'s answer: the master category list when Outlook made one; the work
    /// hours (`route/work_time.rs`).
    pub(super) fn user_configuration(&self, op: &El) -> String {
        if super::route::work_time::is_work_hours(op) {
            return self.work_hours_configuration(op);
        }
        let name = op.find("UserConfigurationName").and_then(|n| n.attr("Name")).unwrap_or_default();
        match self.category_list.as_ref().filter(|_| name == "CategoryList") {
            Some(xml) => format!(
                "<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:UserConfiguration>\
                 <t:UserConfigurationName Name=\"CategoryList\"/><t:XmlData>{}</t:XmlData></m:UserConfiguration></m:R>",
                crate::imap::base64(xml.as_bytes())
            ),
            None => "<m:R ResponseClass=\"Error\"><m:MessageText>The specified object was not found in the store.</m:MessageText>\
                     <m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:R>"
                .into(),
        }
    }
}
