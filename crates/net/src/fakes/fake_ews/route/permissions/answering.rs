// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's meeting messages received for someone else, and the answers given in
//! their name: whom a message came for (`ReceivedBy`, `ReceivedRepresenting`, `IsDelegated`), a
//! meeting found in their calendar by its Global Object ID, and `AcceptItem` and the others on it.
//!
//! As Microsoft's pages show: an answer on the delegate's own copy of the request is refused
//! (`ErrorCalendarIsDelegatedForAccept`…); on the meeting in the other person's calendar it's
//! theirs, and says who sent it for them. With [`Grommunio::delegates`], as gromox answers (read in
//! its code, 28/12, not seen): an answer on the delegate's copy goes into the other person's
//! calendar, and into the delegate's own when it doesn't know whom the copy is for; sending in
//! someone's name without their leave is `ErrorSendAsDenied` before anything changes.

use super::super::*;

/// Whom a message of the fake's was received for, as the server says.
#[derive(Clone, Debug, Default)]
pub struct Received {
    /// The message's item.
    pub item: String,
    /// `ReceivedBy` and `ReceivedRepresenting`, each a name, an address and its kind (`SMTP`,
    /// `EX`); an empty address: the element isn't given.
    pub by: (String, String, String),
    pub representing: (String, String, String),
    /// `IsDelegated`, when it's said.
    pub delegated: Option<bool>,
    /// The meeting's `PidLidCleanGlobalObjectId`, in base64.
    pub goid: String,
}

/// An answer the server took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// Whose calendar has it, and whose name the organizer reads (empty: the account's own).
    pub whose: String,
    pub kind: String,
    /// The organizer was told.
    pub sent: bool,
    /// The item answered.
    pub item: String,
}

/// What a test scripts on them.
#[derive(Clone, Debug, Default)]
pub struct Answering {
    pub received: Vec<Received>,
    /// The Global Object ID of appointments, by item.
    pub goids: Vec<(String, String)>,
    /// People the account may not send in the name of, though it may change their calendar.
    pub no_leave: Vec<String>,
    /// Answers are said to be taken, and aren't.
    pub drops: bool,
    /// Answers are kept in the calendar, then refused by this code: the server fails on what comes
    /// after (`ErrorInternalServerError`), or won't send it to the organizer (any other).
    pub fails_after: Option<&'static str>,
    /// An answer sent is answered by a SOAP fault of this code, once done.
    pub faults: Option<&'static str>,
    /// The messages of each request that asked whom they came for.
    pub asked: Vec<usize>,
    /// The meeting `.0` gets this answer from someone else once it was looked for `.2` times.
    pub elsewhere: Option<(String, &'static str, usize)>,
    pub looks: usize,
    /// The answers taken, in order.
    pub taken: Vec<Taken>,
}

/// The Global Object ID a request's restriction looks for ([MS-OXOCAL] 2.2.1.28, `PidLidCleanGlobalObjectId`).
fn goid_wanted(op: &El) -> Option<String> {
    let r = op.child("Restriction")?.find("IsEqualTo")?;
    let uri = r.child("ExtendedFieldURI")?;
    let named = uri.attr("DistinguishedPropertySetId") == Some("Meeting")
        && uri.attr("PropertyId") == Some("35")
        && uri.attr("PropertyType") == Some("Binary");
    named.then(|| r.find("Constant").and_then(|c| c.attr("Value")).unwrap_or_default().to_string())
}

/// An appointment's `MyResponseType` for an answer.
fn response_type(kind: &str) -> &'static str {
    match kind {
        "AcceptItem" => "Accept",
        "TentativelyAcceptItem" => "Tentative",
        _ => "Decline",
    }
}

fn answered(el: &mut El, with: &str) {
    el.kids.retain(|k| k.name != "MyResponseType");
    el.kids.push(El { name: "MyResponseType".into(), text: with.into(), ..Default::default() });
}

impl Data {
    /// Whose calendar appointment `id` is in, when it's another mailbox's.
    fn appointment_of(&self, id: &str) -> Option<String> {
        let folder = self.pim.iter().find(|(i, _, _)| i == id).map(|(_, f, _)| f.as_str())?;
        folder
            .strip_prefix("mailbox:")
            .map(str::to_string)
            .or_else(|| self.folders.iter().find(|f| f.id == folder && !f.owner.is_empty()).map(|f| f.owner.clone()))
    }

    /// Whom messages were received for, and a meeting looked for by its Global Object ID; `None`
    /// for anything else.
    pub(in crate::fakes::fake_ews) fn answering_route(&mut self, op: &El) -> Option<(String, Vec<String>)> {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        match op.name.as_str() {
            "GetItem" if fields_named(op).contains(&"message:ReceivedRepresenting") => {
                let ids: Vec<String> =
                    op.child("ItemIds").map(|l| l.kids.iter().filter_map(|k| k.attr("Id").map(str::to_string)).collect()).unwrap_or_default();
                self.answering.asked.push(ids.len());
                let given = ids.iter().map(|id| {
                    let Some(it) = self.items.iter().find(|i| i.id == *id) else { return err("ErrorItemNotFound") };
                    let r = self.answering.received.iter().find(|r| r.item == *id).cloned().unwrap_or_default();
                    let mb = |name: &str, (who, address, kind): &(String, String, String)| {
                        if address.is_empty() {
                            return String::new();
                        }
                        format!(
                            "<t:{name}><t:Mailbox><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>{kind}</t:RoutingType></t:Mailbox></t:{name}>",
                            esc(who),
                            esc(address)
                        )
                    };
                    let goid = if r.goid.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "<t:ExtendedProperty><t:ExtendedFieldURI DistinguishedPropertySetId=\"Meeting\" PropertyId=\"35\" PropertyType=\"Binary\"/>\
                             <t:Value>{}</t:Value></t:ExtendedProperty>",
                            esc(&r.goid)
                        )
                    };
                    let element = match it.class.as_str() {
                        c if c.starts_with("IPM.Schedule.Meeting.Request") => "MeetingRequest",
                        c if c.starts_with("IPM.Schedule.Meeting.Canceled") => "MeetingCancellation",
                        _ => "Message",
                    };
                    let delegated = r.delegated.map(|d| format!("<t:IsDelegated>{d}</t:IsDelegated>")).unwrap_or_default();
                    ok(format!(
                        "<m:Items><t:{element}><t:ItemId Id=\"{}\" ChangeKey=\"ck\"/><t:ItemClass>{}</t:ItemClass>{goid}{}{}{delegated}</t:{element}></m:Items>",
                        esc(id),
                        esc(&it.class),
                        mb("ReceivedBy", &r.by),
                        mb("ReceivedRepresenting", &r.representing)
                    ))
                });
                Some(("GetItemResponse".into(), given.collect()))
            }
            "FindItem" => {
                let goid = goid_wanted(op)?;
                self.answering.looks += 1;
                if let Some((id, answer, after)) = self.answering.elsewhere.clone().filter(|(_, _, after)| *after < self.answering.looks) {
                    log::debug!("answered elsewhere after {after} looks");
                    if let Some((_, _, el)) = self.pim.iter_mut().find(|(i, _, _)| *i == id) {
                        answered(el, answer);
                    }
                    self.answering.elsewhere = None;
                }
                let Some(folder) = op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| self.folder_id(f)) else {
                    return Some(("FindItemResponse".into(), vec![err("ErrorFolderNotFound")]));
                };
                let items: String = self
                    .pim
                    .iter()
                    .filter(|(id, f, _)| *f == folder && self.answering.goids.iter().any(|(i, g)| i == id && *g == goid))
                    .map(|(id, _, _)| format!("<t:CalendarItem><t:ItemId Id=\"{id}\" ChangeKey=\"ck\"/></t:CalendarItem>"))
                    .collect();
                Some((
                    "FindItemResponse".into(),
                    vec![ok(format!("<m:RootFolder IncludesLastItemInRange=\"true\"><t:Items>{items}</t:Items></m:RootFolder>"))],
                ))
            }
            _ => None,
        }
    }

    /// An answer `m` on something of someone else's, answered: on a delegate's copy of a request,
    /// or on the meeting in another person's calendar. `None`: on the account's own.
    pub(in crate::fakes::fake_ews) fn answers_for_someone(&mut self, m: &El, send: bool) -> Option<String> {
        let item = m.child("ReferenceItemId").and_then(|r| r.attr("Id")).unwrap_or_default().to_string();
        let gromox = self.grommunio.delegates;
        let refused = |code: &str| {
            let text = if gromox { format!("E-3474: {code}") } else { code.to_string() };
            Some(format!("<m:R ResponseClass=\"Error\"><m:MessageText>{text}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>"))
        };
        let taken = || Some("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:Items/></m:R>".to_string());
        // The delegate's own copy of a request.
        if let Some(copy) = self.items.iter().any(|i| i.id == item).then(|| self.answering.received.iter().find(|r| r.item == item).cloned()) {
            let for_other = copy.as_ref().is_some_and(|c| !c.representing.1.is_empty() && !c.representing.1.eq_ignore_ascii_case(&c.by.1));
            if for_other && !gromox {
                return refused(match m.name.as_str() {
                    "AcceptItem" => "ErrorCalendarIsDelegatedForAccept",
                    "TentativelyAcceptItem" => "ErrorCalendarIsDelegatedForTentative",
                    _ => "ErrorCalendarIsDelegatedForDecline",
                });
            }
            // gromox: the person its own mark names, else the account's owner.
            let whose = copy.filter(|c| for_other && c.delegated == Some(true)).map(|c| c.representing.1).unwrap_or_default();
            self.answering.taken.push(Taken { whose, kind: m.name.clone(), sent: send, item });
            return taken();
        }
        let whose = self.appointment_of(&item)?;
        if !self.may_change(&item) && !self.shared.iter().any(|b| b.granted && b.address.eq_ignore_ascii_case(&whose)) {
            return refused("ErrorAccessDenied");
        }
        if send && self.answering.no_leave.iter().any(|a| a.eq_ignore_ascii_case(&whose)) {
            return refused("ErrorSendAsDenied");
        }
        if let Some(refused) = self.refuses_answer() {
            return Some(refused);
        }
        if !self.answering.drops {
            if m.name == "DeclineItem" {
                self.pim.retain(|(id, _, _)| *id != item);
            } else if let Some((_, _, el)) = self.pim.iter_mut().find(|(id, _, _)| *id == item) {
                answered(el, response_type(&m.name));
            }
        }
        let note = m.child("Body").map(|b| b.text.clone()).unwrap_or_default();
        self.answer_notes.push((note, String::new()));
        let after = self.answering.fails_after;
        let told = send && after.is_none_or(|code| code == "ErrorInternalServerError");
        self.answering.taken.push(Taken { whose, kind: m.name.clone(), sent: told, item });
        after.map_or_else(taken, refused)
    }
}
