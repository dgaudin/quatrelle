// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mailbox's delegates on Exchange through EWS: read with `GetDelegate`, added, changed and
//! taken off with `AddDelegate`, `UpdateDelegate` and `RemoveDelegate`, then read again.
//!
//! **One person a request.** A refusal is said in a message that doesn't name whom it's about
//! (Microsoft's own examples), and some servers refuse the whole request for one address they
//! don't know: asked one by one, each refusal is one person's, and the others are done. An
//! update carries what changed alone; a level given on the folder itself (Custom) is never sent.
//!
//! **Someone taken off has their rights taken first** (every level at None), then goes from the
//! list: Microsoft's pages don't say that `RemoveDelegate` takes the rights in the folders with
//! it, and gromox's doesn't. The folders' own permissions are read after, and any right left is
//! said ([`DelegateStill`]).
//!
//! What the server says is hostile: people past [`MAX_DELEGATES`] mark the list cut, a name is
//! kept on one line without characters that turn its reading round, an address that isn't one
//! and a SID that doesn't look like one are left out, a level Quatrelle doesn't know is Custom.

use quatrelle_model::addr::directory::directory_address;
use quatrelle_model::job::{
    DELEGATES_CHANGED, Delegate, DelegateChange, DelegateDoing, DelegateFolder, DelegateLevel, DelegateLevels, DelegateRefusal, DelegateStill,
    Delegates, DelegatesAnswer, DelegatesWrite, MAX_DELEGATES, MeetingDelivery, PERMISSION_NAME_CHARS, PERMISSION_SID_BYTES, Rights, Who,
    delegate_changes,
};
use quatrelle_model::pim::teams::short_line;

use crate::ews::{Client, El, check_message, esc, messages};
use crate::{NetError, Result};

/// Exchange's word for a mailbox whose delegate settings aren't there, or not all.
const UNSET: &str = "ErrorDelegateMissingConfiguration";

/// A SID as Windows writes one (`S-1-5-21-…`: numbers, or one in hexadecimal, and dashes); empty
/// for anything else.
fn sid(text: Option<&str>) -> String {
    let s = text.unwrap_or("").trim();
    let ok =
        s.len() <= PERMISSION_SID_BYTES && s.strip_prefix("S-").is_some_and(|n| n.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b'x' | b'-')));
    if ok { s.to_string() } else { String::new() }
}

/// A delegate as a `DelegateUser` gives them. A level left out is None: Microsoft's pages say so
/// of one never given.
fn delegate_of(u: &El) -> Delegate {
    let id = u.child("UserId");
    let of = |name: &str| id.and_then(|i| i.text_of(name));
    let mut levels = DelegateLevels::default();
    if let Some(p) = u.child("DelegatePermissions") {
        for f in DelegateFolder::ALL {
            levels.set(f, p.text_of(f.ews()).map(DelegateLevel::from_ews).unwrap_or_default());
        }
    }
    let flag = |name: &str| u.text_of(name).is_some_and(|v| v.trim().eq_ignore_ascii_case("true") || v.trim() == "1");
    Delegate {
        address: directory_address(of("PrimarySmtpAddress").unwrap_or("")),
        name: short_line(of("DisplayName").unwrap_or(""), PERMISSION_NAME_CHARS),
        sid: sid(of("SID")),
        levels,
        copies: flag("ReceiveCopiesOfMeetingMessages"),
        private: flag("ViewPrivateItems"),
    }
}

/// The delegates a `GetDelegate` answer lists, within the caps: none for a mailbox that has none
/// or never had any (`unset`), an `Err` for a refusal. Someone the server can't tell about is
/// counted (`unread`). Read as hostile XML: public for the fuzz target.
pub fn delegates_of(doc: &El) -> Result<Delegates> {
    let whole = doc.find("GetDelegateResponse").ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
    let code = |m: &El| m.child("ResponseCode").map(|c| c.text.trim().to_string()).unwrap_or_default();
    let mut out =
        Delegates { delivery: whole.child("DeliverMeetingRequests").and_then(|d| MeetingDelivery::from_ews(&d.text)), ..Default::default() };
    if code(whole) == UNSET {
        return Ok(Delegates { unset: true, ..out });
    }
    check_message(whole)?;
    let mut refusal = None;
    for (n, m) in messages(doc).into_iter().enumerate() {
        if n >= MAX_DELEGATES {
            out.cut = true;
            break;
        }
        match (check_message(m), m.child("DelegateUser")) {
            (Err(_), _) if code(m) == UNSET => out.unset = true,
            (Err(e), _) => {
                out.unread += 1;
                refusal.get_or_insert(e);
            }
            (Ok(()), Some(u)) => out.people.push(delegate_of(u)),
            (Ok(()), None) => {}
        }
    }
    match refusal {
        // Nobody could be told of: the list itself is refused.
        Some(e) if out.people.is_empty() => Err(e),
        _ => Ok(out),
    }
}

/// Whom a request is about: their address as the server lists it (some tell addresses apart by
/// their letters' case), else their SID.
fn user_id(d: &Delegate) -> Result<String> {
    if !d.address.is_empty() {
        Ok(format!("<t:UserId><t:PrimarySmtpAddress>{}</t:PrimarySmtpAddress></t:UserId>", esc(&d.address)))
    } else if !d.sid.is_empty() {
        Ok(format!("<t:UserId><t:SID>{}</t:SID></t:UserId>", esc(&d.sid)))
    } else {
        Err(NetError::Refused("the server gives nothing to name this delegate by: change them in Outlook".into()))
    }
}

/// A delegate as a request carries them, in the schema's order: whole for someone added, else
/// what isn't as it `was` alone (what's left out stays as it is: supposed, from Microsoft's
/// example of `UpdateDelegate`, which gives one level or one box). Refused for a level that can't
/// be given.
pub fn delegate_xml(d: &Delegate, was: Option<&Delegate>) -> Result<String> {
    let mut levels = String::new();
    for f in DelegateFolder::ALL {
        let level = d.levels.get(f);
        if was.is_some_and(|w| w.levels.get(f) == level) {
            continue;
        }
        if level == DelegateLevel::Custom {
            return Err(NetError::Refused("custom rights are given on the folder itself, not to a delegate".into()));
        }
        levels.push_str(&format!("<t:{0}>{1}</t:{0}>", f.ews(), level.ews()));
    }
    let mut out = user_id(d)?;
    if !levels.is_empty() {
        out.push_str(&format!("<t:DelegatePermissions>{levels}</t:DelegatePermissions>"));
    }
    if was.is_none_or(|w| w.copies != d.copies) {
        out.push_str(&format!("<t:ReceiveCopiesOfMeetingMessages>{}</t:ReceiveCopiesOfMeetingMessages>", d.copies));
    }
    if was.is_none_or(|w| w.private != d.private) {
        out.push_str(&format!("<t:ViewPrivateItems>{}</t:ViewPrivateItems>", d.private));
    }
    Ok(format!("<t:DelegateUser>{out}</t:DelegateUser>"))
}

/// Why a server refused something about a delegate, in Quatrelle's words where its code is
/// known; `None` when it did it.
fn refused(m: &El) -> Option<NetError> {
    let e = check_message(m).err()?;
    let why = match m.child("ResponseCode").map(|c| c.text.trim()).unwrap_or_default() {
        "ErrorDelegateAlreadyExists" => "this person is already a delegate of the mailbox",
        "ErrorNotDelegate" | "ErrorDelegateNotFound" => "this person is no longer a delegate of the mailbox",
        "ErrorDelegateNoUser" | "ErrorInvalidDelegateUserId" | "ErrorDelegateValidationFailed" => {
            "the server knows nobody at this address who can be a delegate"
        }
        "ErrorDelegateCannotAddOwner" => "this person owns the mailbox",
        "ErrorInvalidDelegatePermission" => "the server doesn't give a delegate these rights",
        "ErrorAccessDenied" => "the server doesn't let this account change its delegates",
        _ => return Some(e),
    };
    Some(NetError::Refused(why.into()))
}

/// Whether an error is the server's word on one request, so the next can be asked; not a
/// connection lost, a sign-in refused or a server that's busy.
fn about_one(e: &NetError) -> bool {
    matches!(e, NetError::No(_) | NetError::Refused(_) | NetError::Protocol(_) | NetError::Bad(_))
}

impl Client {
    /// `<m:Mailbox>`, the account's own.
    fn own_mailbox(&self) -> String {
        format!("<m:Mailbox><t:EmailAddress>{}</t:EmailAddress></m:Mailbox>", esc(self.email()))
    }

    /// The mailbox's delegates as the server lists them now.
    pub fn delegates(&self) -> Result<Delegates> {
        delegates_of(&self.call_here(&format!("<m:GetDelegate IncludePermissions=\"true\">{}</m:GetDelegate>", self.own_mailbox()))?)
    }

    /// One write (`AddDelegate`, `UpdateDelegate`, `RemoveDelegate`), its answer checked: that of
    /// the person it's about, or the whole one's.
    fn write_delegates(&self, operation: &str, body: &str) -> Result<()> {
        let doc = self.call_here(&format!("<m:{operation}>{}{body}</m:{operation}>", self.own_mailbox()))?;
        let whole = doc.find(&format!("{operation}Response")).ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
        match [whole].into_iter().chain(messages(&doc)).find_map(refused) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Someone added, or changed (`was`), and with it where the meeting requests go when `to` says.
    fn give_delegate(&self, d: &Delegate, was: Option<&Delegate>, to: Option<MeetingDelivery>) -> Result<()> {
        let to = to.map(|to| format!("<m:DeliverMeetingRequests>{}</m:DeliverMeetingRequests>", to.ews())).unwrap_or_default();
        let users = format!("<m:DelegateUsers>{}</m:DelegateUsers>", delegate_xml(d, was)?);
        self.write_delegates(if was.is_some() { "UpdateDelegate" } else { "AddDelegate" }, &format!("{users}{to}"))
    }

    /// Someone taken off: their rights first, then their place in the list.
    fn take_off_delegate(&self, d: &Delegate) -> Result<()> {
        let nothing = Delegate { levels: DelegateLevels::default(), copies: false, private: false, ..d.clone() };
        if !d.same_rights(&nothing) {
            match self.give_delegate(&nothing, Some(d), None) {
                // Someone whose account is gone, say: they can still go from the list, and what's
                // left to them is looked for after.
                Err(e) if about_one(&e) => log::info!("ews: a delegate's rights couldn't be taken before they're taken off: {e}"),
                other => other?,
            }
        }
        self.write_delegates("RemoveDelegate", &format!("<m:UserIds>{}</m:UserIds>", user_id(d)?))
    }

    /// The rights those in `gone` still have in the six folders, from the folders' own
    /// permissions; and whether some couldn't be read.
    fn delegates_still_in(&self, gone: &[Delegate]) -> (Vec<DelegateStill>, bool) {
        let ids: String = DelegateFolder::ALL.iter().map(|f| format!("<t:DistinguishedFolderId Id=\"{}\"/>", f.id())).collect();
        let asked = self.call_here(&format!(
            "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"folder:PermissionSet\"/></t:AdditionalProperties></m:FolderShape><m:FolderIds>{ids}</m:FolderIds></m:GetFolder>"
        ));
        let Ok(doc) = asked else { return (Vec::new(), true) };
        let answers = messages(&doc);
        let (mut still, mut unread) = (Vec::new(), answers.len() < DelegateFolder::ALL.len());
        for (folder, m) in DelegateFolder::ALL.into_iter().zip(answers) {
            // A mailbox without that folder gives nobody a right in it.
            if m.child("ResponseCode").is_some_and(|c| c.text.trim() == "ErrorFolderNotFound") {
                continue;
            }
            let Ok(set) = super::permissions_of(m) else {
                unread = true;
                continue;
            };
            unread |= set.cut;
            for who in gone {
                let theirs = set.entries.iter().find(|p| match &p.who {
                    Who::User { address, sid, .. } => {
                        (!address.is_empty() && address.eq_ignore_ascii_case(&who.address)) || (!sid.is_empty() && *sid == who.sid)
                    }
                    _ => false,
                });
                if let Some(p) = theirs.filter(|p| p.rights != Rights::default() || p.unreadable) {
                    still.push(DelegateStill { who: who.clone(), folder, level: p.level(set.calendar) });
                }
            }
        }
        (still, unread)
    }

    /// The changes of `write` made, person by person, unless the server's list is no longer the
    /// one they were shown against ([`DELEGATES_CHANGED`]); then the list read again. Rights are
    /// taken before any is given. A connection lost stops there: what was done is what the list
    /// says after, when it can be read.
    pub fn save_delegates(&self, write: &DelegatesWrite) -> (DelegatesAnswer, Option<NetError>) {
        let mut out = DelegatesAnswer::default();
        let now = match self.delegates() {
            Ok(now) => now,
            Err(e) => return (out, Some(e)),
        };
        if !write.seen.same_as(&now) {
            out.read = Some(now);
            return (out, Some(NetError::Refused(DELEGATES_CHANGED.into())));
        }
        if let Some(why) = now.unwritable() {
            out.read = Some(now);
            return (out, Some(NetError::Refused(why.into())));
        }
        let mut changes = delegate_changes(&now, &write.wanted);
        changes.sort_by_key(|c| match c {
            DelegateChange::Removed { .. } => 0,
            DelegateChange::Changed { .. } => 1,
            DelegateChange::Added { .. } => 2,
            DelegateChange::Delivery { .. } => 3,
        });
        let moved = changes.iter().find_map(|c| match c {
            DelegateChange::Delivery { to, .. } => Some(*to),
            _ => None,
        });
        let (mut delivered, mut gone, mut failed) = (false, Vec::new(), None);
        for c in changes {
            let (who, doing, done) = match c {
                DelegateChange::Removed { who } => {
                    let done = self.take_off_delegate(&who);
                    gone.push(who.clone());
                    (Some(who), DelegateDoing::Remove, done)
                }
                DelegateChange::Changed { who, was } => {
                    // Named as the server lists them.
                    let who = Delegate { address: was.address.clone(), sid: was.sid.clone(), ..who };
                    let done = self.give_delegate(&who, Some(&was), moved);
                    delivered |= done.is_ok();
                    (Some(who), DelegateDoing::Change, done)
                }
                DelegateChange::Added { who } => {
                    let done = self.give_delegate(&who, None, write.wanted.delivery);
                    delivered |= done.is_ok();
                    (Some(who), DelegateDoing::Add, done)
                }
                // Gone with someone already; else alone, which Microsoft's page allows.
                DelegateChange::Delivery { .. } if delivered => continue,
                DelegateChange::Delivery { to, .. } => {
                    let done = self.write_delegates("UpdateDelegate", &format!("<m:DeliverMeetingRequests>{}</m:DeliverMeetingRequests>", to.ews()));
                    (None, DelegateDoing::Delivery, done)
                }
            };
            match done {
                Ok(()) => out.wrote = true,
                Err(e) if about_one(&e) => out.refused.push(DelegateRefusal { who, doing, why: e.to_string() }),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        match self.delegates() {
            Ok(read) => {
                out.refused.retain(|r| r.stands(&read));
                gone.retain(|d| read.get(&d.key()).is_none());
                if !gone.is_empty() {
                    (out.still, out.unchecked) = self.delegates_still_in(&gone);
                }
                out.read = Some(read);
            }
            Err(e) => failed = failed.or(Some(e)),
        }
        (out, failed)
    }
}

#[cfg(test)]
mod tests;
