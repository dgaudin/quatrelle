// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server answering as a grommunio server was seen to (its EWS answers, observed
//! from outside), where that isn't Exchange's way: each switch off is Exchange's answer, on is
//! grommunio's, so both are tried.

/// How the fake signs clients in, as grommunio does: password and bearer both (`Mixed`), or
/// bearer only (`Oidc`, which refuses a password even on an open connection).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GromAuth {
    #[default]
    Mixed,
    Oidc,
}

/// The start of an Outlook Global Object ID written out ([MS-OXOCAL] 2.2.1.27: its Byte Array ID).
const GOID_ARRAY_ID: &str = "040000008200E00074C5B7101A82E008";

/// What the fake does as grommunio rather than as Exchange.
#[derive(Clone, Debug, Default)]
pub struct Grommunio {
    /// The sign-in mode.
    pub auth: GromAuth,
    /// Copy/MoveFolder refused without the right to make folders in the target
    /// (`ErrorAccessDenied`, its words beginning "E-3167: …").
    pub refuses_copy_move_folder: bool,
    /// Copy/MoveItem refused without the right to create items in the target (`ErrorAccessDenied`,
    /// "E-3167: …").
    pub refuses_copy_move_item: bool,
    /// `UpdateFolder` writing a `PermissionSet` refused without the owner right
    /// (`ErrorAccessDenied`, "E-3628: …").
    pub refuses_permission_set: bool,
    /// A `FindItem`'s `QueryString` is ignored: every item of the folders asked comes back.
    pub ignores_words: bool,
    /// A `Contains` on `item:Body` is refused (`ErrorInvalidRestriction`, the whole request).
    pub refuses_body_contains: bool,
    /// A message's source is given back rebuilt: an `application/pkcs7-mime` without its
    /// parameters (`smime-type`, `name`) and its `Content-Disposition`.
    pub drops_pkcs7_type: bool,
    /// `ExpandDL` of a contact group by its item id is refused (`ErrorNameResolutionNoResults`,
    /// "no email address in request"), and the group is given as a plain `Item` (its name in
    /// `Subject`, no `Members`).
    pub refuses_expand_by_id: bool,
    /// Such a group gives the members Outlook keeps in it when asked by their properties
    /// (PidLidDistributionListOneOffMembers): not seen, so not in [`Grommunio::all`].
    pub gives_member_props: bool,
    /// The reminders' operations (`GetReminders`, `PerformReminderAction`) are unknown: a SOAP
    /// fault, "Unknown request", without Exchange's detail.
    pub no_reminders: bool,
    /// An answer of notifications (`GetStreamingEvents`) sends nothing, not even its status, until
    /// it ends: then all it has to tell at once (as seen behind grommunio's proxy).
    pub holds_streams: bool,
    /// `ResolveNames` doesn't resolve an X.500 name (as Autodiscover gives one).
    pub ignores_x500: bool,
    /// `ResolveNames` finds someone only by their whole address (not by the start of a name or
    /// an address), and `FindPeople` is unknown (a test may make it known: not seen either way).
    pub resolves_whole_addresses_only: bool,
    pub unknown_find_people: bool,
    /// A MailTip's automatic reply comes as `OofState` and `OofReply`, not `ReplyBody`, and is
    /// said disabled whatever the recipient's (as seen; a test may lift that).
    pub oof_reply: bool,
    pub oof_always_disabled: bool,
    /// The room lists are made up, one per domain with rooms (`rooms@<domain>`, a public list
    /// named after the domain), left out where there are no rooms; `GetRooms` answers by the
    /// domain of the list asked about, the rooms' addresses as written. Rooms only: equipment
    /// isn't listed.
    pub rooms_by_domain: bool,
    /// A mailbox asked for by an address no one has is `ErrorCannotFindUser` (gromox's "cannot
    /// find user"), not Exchange's `ErrorNonExistentMailbox`.
    pub cannot_find_user: bool,
    /// `GetItem`'s `AllProperties` leaves out an item's categories, importance and reminder
    /// (`Categories`, `Importance`, `ReminderIsSet`, `ReminderDueBy`): they come only when named
    /// (`item:Categories`…).
    pub all_properties_partial: bool,
    /// An item's files are listed only when named (`item:Attachments`), and none is said to be a
    /// contact's picture (`IsContactPhoto`): its name tells (upstream #533, tried on grommunio).
    pub attachments_only_named: bool,
    /// A contact's postal addresses never come whole (`contacts:PhysicalAddresses`, even named):
    /// only the parts named one by one (`IndexedFieldURI contacts:PhysicalAddress:<part>` and its
    /// entry, `Business`, `Home` or `Other`).
    pub addresses_by_index_only: bool,
    /// A task made (`CreateItem`) keeps its `ReminderIsSet` but not its `ReminderDueBy`, which an
    /// `UpdateItem` sets.
    pub ignores_reminder_due_by_on_create: bool,
    /// Each refusal's words (`MessageText`) begin with the server's own error number
    /// (`E-3186: `), as gromox numbers its messages.
    pub error_prefix: bool,
    /// A contact keeps its first instant-messaging address (`ImAddress1`) only: the others given
    /// it, made or changed, are let go without a word.
    pub single_im_address: bool,
    /// A message sent reaches its recipients without the header fields the server doesn't know
    /// (`Autocrypt:`, any `X-…`), taken off on the way; the copy kept in Sent has them still.
    pub strips_unknown_headers_on_delivery: bool,
    /// Another mailbox's folders are all listed (`FindFolder` Deep), those the account may not
    /// read too, said so by their rights (`Read` false); reading them is refused as on Exchange.
    pub lists_unreadable_folders: bool,
    /// `MoveItem` into another mailbox's folder is refused (`E-3186` `ErrorCrossMailboxMoveCopy`,
    /// "move/copy between stores is not supported", `<m:Items/>`); filing a copy there
    /// (`CreateItem`) and deleting the original are taken.
    pub refuses_moves_between_mailboxes: bool,
    /// Mail given to the server to put in Deleted Items (`DeleteItem` `MoveToDeletedItems`) that
    /// can't go there is refused as `ErrorMoveCopyFailed` (`E-3133`), not as Exchange's
    /// `ErrorAccessDenied`: gromox checks only the right to delete in the folder it's in (its
    /// `E-3131` `ErrorAccessDenied`), and says the move into Deleted Items failing by its own
    /// code. Read in gromox's code (its `DeleteItem`, 09/12), not seen.
    pub trash_move_fails: bool,
    /// The work hours configuration (`Get/Create/UpdateUserConfiguration` named `WorkHours`) is
    /// refused as an unknown request: the work time is the one set in Quatrelle.
    pub refuses_work_time: bool,
    /// An occurrence changed on its own (`Exception`) is given the `UID` of its own Global Object
    /// ID, which carries the day of the occurrence it stands in for ([MS-OXOCAL] 2.2.1.27, its
    /// YH, YL, M and D bytes), not its series' as Exchange gives it. Read in gromox's code (its
    /// `calendar:UID` is `PidLidGlobalObjectId`'s), and its answers match it.
    pub dated_exception_uids: bool,
    /// MAPI over HTTP's session is in the cookies `sid` and `sequence` (Exchange: `MapiContext`,
    /// `MapiSequence`), and another's X.500 name is `ecAccessDenied`. This and the three below:
    /// read in gromox's code (22/12), not seen.
    pub mapi_cookies: bool,
    /// Autodiscover names its other protocols too to a client that says it knows MAPI over HTTP
    /// (Exchange leaves `EXCH` and `EXPR` out then).
    pub keeps_exch: bool,
    /// A message sent is always filed in Sent Items (Exchange: when `PidTagSentMailSvrEID` says so).
    pub always_files_sent: bool,
    /// `RopSubmitMessage`'s `NeedsSpooler` has the time a message is to go at ignored.
    pub spooler_ignores_time: bool,
    /// A message submitted for later, then taken out of the Outbox (deleted, moved) isn't sent.
    /// Off, it goes at its time all the same unless it was called off (`RopAbortSubmit`): what
    /// Exchange may do, its way not being written anywhere.
    pub deleting_cancels: bool,
    /// The delegates' operations as gromox answers them (`permissions/delegates.rs`): read in its
    /// code (27/12), not seen.
    pub delegates: bool,
}

impl Grommunio {
    /// Every switch on: the fake answers as grommunio does wherever it was seen to differ.
    pub fn all() -> Grommunio {
        Grommunio {
            ignores_words: true,
            refuses_body_contains: true,
            drops_pkcs7_type: true,
            refuses_expand_by_id: true,
            no_reminders: true,
            holds_streams: true,
            ignores_x500: true,
            resolves_whole_addresses_only: true,
            unknown_find_people: true,
            oof_reply: true,
            oof_always_disabled: true,
            rooms_by_domain: true,
            cannot_find_user: true,
            all_properties_partial: true,
            attachments_only_named: true,
            addresses_by_index_only: true,
            ignores_reminder_due_by_on_create: true,
            error_prefix: true,
            single_im_address: true,
            strips_unknown_headers_on_delivery: true,
            lists_unreadable_folders: true,
            refuses_moves_between_mailboxes: true,
            trash_move_fails: true,
            refuses_work_time: true,
            dated_exception_uids: true,
            mapi_cookies: true,
            keeps_exch: true,
            always_files_sent: true,
            spooler_ignores_time: true,
            deleting_cancels: true,
            delegates: true,
            ..Default::default()
        }
    }

    /// A contact as the server keeps it once made or changed: with `single_im_address`, its first
    /// instant-messaging address only.
    pub(crate) fn kept_ims(&self, contact: &mut crate::ews::El) {
        if !self.single_im_address {
            return;
        }
        if let Some(list) = contact.kids.iter_mut().find(|k| k.name == "ImAddresses") {
            list.kids.retain(|e| e.attr("Key") == Some("ImAddress1"));
        }
        contact.kids.retain(|k| k.name != "ImAddresses" || !k.kids.is_empty());
    }

    /// A message sent as its recipients receive it: with `strips_unknown_headers_on_delivery`,
    /// without its `Autocrypt:` and `X-…` header fields (their folded lines too); its parts as
    /// they were.
    pub(crate) fn delivered(&self, raw: &[u8]) -> Vec<u8> {
        if !self.strips_unknown_headers_on_delivery {
            return raw.to_vec();
        }
        let mut out = Vec::with_capacity(raw.len());
        let (mut rest, mut dropping) = (raw, false);
        while !rest.is_empty() {
            let end = rest.windows(2).position(|w| w == b"\r\n").map_or(rest.len(), |at| at.saturating_add(2));
            let (line, after) = rest.split_at(end);
            if line == b"\r\n" {
                out.extend_from_slice(rest);
                break;
            }
            if !line.starts_with(b" ") && !line.starts_with(b"\t") {
                let name = line.split(|b| *b == b':').next().unwrap_or_default().to_ascii_lowercase();
                dropping = name == b"autocrypt" || name.starts_with(b"x-");
            }
            if !dropping {
                out.extend_from_slice(line);
            }
            rest = after;
        }
        out
    }

    /// An answer's refusals as the server words them: with `error_prefix`, each `MessageText`
    /// begun with an error number, by the response code of its message (those seen: 3136 a
    /// refusal of rights, 3133 a move into Deleted Items failed, 3186 a move between mailboxes,
    /// 3331 an unknown user, 3392 something not found, 3499 the rest).
    pub(crate) fn worded(&self, xml: String) -> String {
        const OPEN: &str = "<m:MessageText>";
        if !self.error_prefix || !xml.contains(OPEN) {
            return xml;
        }
        let mut out = String::with_capacity(xml.len() + 64);
        let mut rest = xml.as_str();
        while let Some(at) = rest.find(OPEN) {
            let (before, after) = rest.split_at(at.saturating_add(OPEN.len()));
            // Its message's code: the next one before another message's words, else the last
            // one before them.
            let up_to_next = after.find(OPEN).and_then(|n| after.get(..n)).unwrap_or(after);
            let code = match up_to_next.split_once("<m:ResponseCode>") {
                Some((_, c)) => c.split('<').next(),
                None => before.rsplit_once("<m:ResponseCode>").and_then(|(_, c)| c.split('<').next()),
            };
            let number = match code.map(str::trim) {
                Some("ErrorAccessDenied") => 3136,
                Some("ErrorMoveCopyFailed") => 3133,
                Some("ErrorCrossMailboxMoveCopy") => 3186,
                Some("ErrorCannotFindUser") => 3331,
                Some("ErrorItemNotFound") => 3392,
                _ => 3499,
            };
            out.push_str(before);
            out.push_str(&format!("E-{number}: "));
            rest = after;
        }
        out.push_str(rest);
        out
    }

    /// A calendar item, contact or task as `GetItem` gives it, `asked` its `AdditionalProperties`:
    /// without what the server leaves out unless it's named.
    pub(crate) fn as_given(&self, item: &mut crate::ews::El, asked: Option<&crate::ews::El>) {
        let named = |uri: &str| asked.is_some_and(|a| a.kids.iter().any(|f| f.name == "FieldURI" && f.attr("FieldURI") == Some(uri)));
        if self.all_properties_partial {
            const UNLESS_NAMED: [&str; 4] = ["Categories", "Importance", "ReminderIsSet", "ReminderDueBy"];
            item.kids.retain(|k| !UNLESS_NAMED.contains(&k.name.as_str()) || named(&format!("item:{}", k.name)));
        }
        if self.attachments_only_named {
            item.kids.retain(|k| k.name != "Attachments" || named("item:Attachments"));
            for list in item.kids.iter_mut().filter(|k| k.name == "Attachments") {
                list.kids.iter_mut().for_each(|a| a.kids.retain(|k| k.name != "IsContactPhoto"));
            }
        }
        if self.addresses_by_index_only
            && let Some(at) = item.kids.iter().position(|k| k.name == "PhysicalAddresses")
        {
            let whole = item.kids.remove(at);
            // The parts named, each with its entry.
            let parts: Vec<(&str, &str)> = asked
                .map(|a| {
                    a.kids
                        .iter()
                        .filter(|f| f.name == "IndexedFieldURI")
                        .filter_map(|f| Some((f.attr("FieldURI")?.strip_prefix("contacts:PhysicalAddress:")?, f.attr("FieldIndex")?)))
                        .collect()
                })
                .unwrap_or_default();
            let entries: Vec<crate::ews::El> = whole
                .kids
                .iter()
                .filter_map(|e| {
                    let key = e.attr("Key")?;
                    let kids: Vec<crate::ews::El> = e.kids.iter().filter(|p| parts.contains(&(p.name.as_str(), key))).cloned().collect();
                    (!kids.is_empty()).then(|| crate::ews::El { kids, ..e.clone() })
                })
                .collect();
            if !entries.is_empty() {
                item.kids.insert(at, crate::ews::El { kids: entries, ..whole });
            }
        }
        if self.dated_exception_uids && item.text_of("CalendarItemType").map(str::trim) == Some("Exception") {
            let day = item
                .text_of("OriginalStart")
                .and_then(quatrelle_jmap::utc_date)
                .map(|t| quatrelle_model::dates::civil_from_days(t.div_euclid(86_400)));
            if let (Some((y, m, d)), Some(uid)) = (day, item.kids.iter_mut().find(|k| k.name == "UID")) {
                let goid = uid.text.trim();
                if goid.len() >= 40 && goid.is_char_boundary(40) && goid.get(..32).is_some_and(|p| p.eq_ignore_ascii_case(GOID_ARRAY_ID)) {
                    uid.text = format!("{}{y:04X}{m:02X}{d:02X}{}", &goid[..32], &goid[40..]);
                }
            }
        }
    }

    /// The answer to an operation the server doesn't know (HTTP 500), as grommunio gives it.
    /// Whether the operation is one this server refuses as unknown, beside `FindPeople`
    /// (`unknown_find_people`): the work hours configuration.
    pub(crate) fn refuses(&self, op: &crate::ews::El) -> bool {
        self.refuses_work_time && op.name.ends_with("UserConfiguration") && super::work_time::is_work_hours(op)
    }

    pub(crate) fn unknown_request(op: &str) -> (u16, String) {
        (
            500,
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><SOAP:Envelope xmlns:SOAP=\"http://schemas.xmlsoap.org/soap/envelope/\"><SOAP:Body>\
                 <SOAP:Fault><faultcode>SOAP:Server</faultcode><faultstring>Unknown request '{op}'.</faultstring></SOAP:Fault></SOAP:Body></SOAP:Envelope>"
            ),
        )
    }

    /// A message's source as the server gives it back.
    pub(crate) fn source<'a>(&self, raw: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        if !self.drops_pkcs7_type {
            return std::borrow::Cow::Borrowed(raw);
        }
        let text = String::from_utf8_lossy(raw);
        let (mut out, mut head, mut skipping) = (String::new(), true, false);
        for line in text.split_inclusive('\n') {
            if head && line.trim_end().is_empty() {
                head = false;
            }
            if head && skipping && line.starts_with([' ', '\t']) {
                continue;
            }
            skipping = false;
            let lower = line.to_ascii_lowercase();
            if head && lower.starts_with("content-type: application/pkcs7-mime") {
                out.push_str("Content-Type: application/pkcs7-mime\r\n");
                skipping = true;
                continue;
            }
            if head && lower.starts_with("content-disposition:") && text.to_ascii_lowercase().contains("pkcs7-mime") {
                skipping = true;
                continue;
            }
            out.push_str(line);
        }
        std::borrow::Cow::Owned(out.into_bytes())
    }
}
