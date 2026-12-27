// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's delegates (`GetDelegate`, `AddDelegate`, `UpdateDelegate`,
//! `RemoveDelegate`), answered as Microsoft's pages show: the response's own code always
//! `NoError`, a refusal in the message of the person it's about, the schema's order required,
//! what an update leaves out left as it is, a level written on the folder itself. With
//! [`Grommunio::delegates`], as gromox answers (read in its code, 27/12, not seen): copies of the
//! meeting requests and where they go neither kept nor said, addresses told apart by their
//! letters' case, no SID, `ErrorDelegateNotFound` for `ErrorNotDelegate`, someone it doesn't know
//! a fault for the whole request, and someone taken off keeps their rights in the folders.

use quatrelle_model::job::{Delegate, DelegateFolder, DelegateLevel, Delegates, Level, Permission, Who};

use super::super::*;

/// The mailbox's delegates, and what a test scripts on them.
#[derive(Clone, Debug, Default)]
pub struct Delegation {
    /// `delivery` as the server says it.
    pub list: Delegates,
    /// Whole messages put before the people's (a refusal, someone the server can't tell about).
    pub raw: Vec<String>,
    /// The mailbox has no delegate settings (`ErrorDelegateMissingConfiguration`), until it has
    /// a delegate.
    pub unset: bool,
    /// Each write asked, as its XML came.
    pub written: Vec<String>,
    /// Someone who becomes a delegate, from elsewhere, once the list was read this many times.
    pub elsewhere: Option<(usize, Delegate)>,
    /// How many times the list was read.
    pub reads: usize,
    /// What's written is answered as done, and isn't.
    pub drops_writes: bool,
    /// The connection is closed, unanswered, after this many writes were done (then no more).
    pub cut_after: Option<usize>,
}

impl Delegation {
    /// Delegates by their addresses alone, without any right.
    pub fn of(addresses: &[&str]) -> Delegation {
        let people = addresses.iter().map(|a| Delegate { address: (*a).into(), ..Default::default() }).collect();
        Delegation { list: Delegates { people, ..Default::default() }, ..Default::default() }
    }
}

/// Whether an element's children are of these names, in this order, each once at most.
fn in_order(el: &El, names: &[&str]) -> bool {
    let places: Option<Vec<usize>> = el.kids.iter().map(|k| names.iter().position(|n| *n == k.name)).collect();
    places.is_some_and(|p| p.windows(2).all(|w| w.first() < w.get(1)))
}

/// Whether a `DelegateUser` is as the schema has it.
fn valid_user(u: &El) -> bool {
    let levels: Vec<&str> = DelegateFolder::ALL.iter().map(|f| f.ews()).collect();
    u.child("UserId").is_some_and(|i| in_order(i, &["SID", "PrimarySmtpAddress", "DisplayName", "DistinguishedUser", "ExternalUserIdentity"]))
        && in_order(u, &["UserId", "DelegatePermissions", "ReceiveCopiesOfMeetingMessages", "ViewPrivateItems"])
        && u.child("DelegatePermissions").is_none_or(|p| in_order(p, &levels))
}

fn done(inner: &str) -> String {
    format!(
        "<m:DelegateUserResponseMessageType ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:DelegateUserResponseMessageType>"
    )
}

fn refused(code: &str) -> String {
    format!(
        "<m:DelegateUserResponseMessageType ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode>\
         <m:DescriptiveLinkKey>0</m:DescriptiveLinkKey></m:DelegateUserResponseMessageType>"
    )
}

impl Data {
    /// A whole request refused with a fault, as a schema's check or gromox refuses it.
    pub(in crate::fakes::fake_ews) fn delegates_fault(&self, op: &El) -> Option<String> {
        if !matches!(op.name.as_str(), "GetDelegate" | "AddDelegate" | "UpdateDelegate" | "RemoveDelegate") {
            return None;
        }
        let fault = |code: &str, why: &str| {
            Some(format!(
                "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><s:Fault><faultcode>a:{code}</faultcode>\
                 <faultstring>{why}</faultstring></s:Fault></s:Body></s:Envelope>"
            ))
        };
        let users = |f: fn(&El) -> bool| {
            op.child("DelegateUsers").is_none_or(|l| !l.kids.is_empty() && l.kids.iter().all(|u| u.name == "DelegateUser" && f(u)))
        };
        let sound = match op.name.as_str() {
            "GetDelegate" => op.attr("IncludePermissions").is_some() && in_order(op, &["Mailbox", "UserIds"]),
            "AddDelegate" => {
                op.child("DelegateUsers").is_some() && in_order(op, &["Mailbox", "DelegateUsers", "DeliverMeetingRequests"]) && users(valid_user)
            }
            "UpdateDelegate" => in_order(op, &["Mailbox", "DelegateUsers", "DeliverMeetingRequests"]) && users(valid_user),
            _ => in_order(op, &["Mailbox", "UserIds"]) && op.child("UserIds").is_some_and(|l| !l.kids.is_empty()),
        };
        if !sound || op.child("Mailbox").and_then(|m| m.text_of("EmailAddress")).is_none_or(|a| !a.contains('@')) {
            return fault("ErrorSchemaValidation", "The request failed schema validation.");
        }
        if self.grommunio.delegates {
            if op.name == "UpdateDelegate" && op.child("DelegateUsers").is_none() {
                return fault("Client", "E-3046: missing required child element  'DelegateUsers' in element 'm:UpdateDelegate'");
            }
            let mut asked = Vec::new();
            op.all("PrimarySmtpAddress", &mut asked);
            if op.name == "AddDelegate" && asked.iter().any(|a| a.text.ends_with("@nobody.example")) {
                return fault("ErrorInternalServerError", "E-3522: cannot make an entry id");
            }
        }
        None
    }

    /// Whether the connection goes down now, a write done and not answered.
    pub(in crate::fakes::fake_ews) fn delegates_cut(&mut self, op: &El) -> bool {
        let writes = matches!(op.name.as_str(), "AddDelegate" | "UpdateDelegate" | "RemoveDelegate");
        match self.delegation.cut_after {
            Some(n) if writes && n <= 1 => {
                self.delegation.cut_after = None;
                true
            }
            Some(n) if writes => {
                self.delegation.cut_after = Some(n - 1);
                false
            }
            _ => false,
        }
    }

    /// The folder's own set of permissions, given what a delegate's level is on it.
    fn delegate_in_folder(&mut self, who: &Delegate, folder: DelegateFolder, level: DelegateLevel) {
        let id = self.known_or(folder.id());
        let user = Who::User { address: who.address.clone(), name: who.name.clone(), sid: who.sid.clone() };
        let at = match self.acl.sets.iter().position(|(f, _)| *f == id) {
            Some(at) => at,
            None => {
                self.acl.sets.push((id, Vec::new()));
                self.acl.sets.len() - 1
            }
        };
        let Some((_, set)) = self.acl.sets.get_mut(at) else { return };
        set.retain(|p| p.who.key() != user.key());
        let rights = Level::from_ews(level.ews()).and_then(Level::rights).unwrap_or_default();
        if level != DelegateLevel::None {
            set.push(Permission { who: user, rights, said: None, unreadable: false });
        }
    }

    /// The id a distinguished folder has here, or stands under when there's no folder for it.
    fn known_or(&self, name: &str) -> String {
        self.folders.iter().find(|f| f.known.as_deref() == Some(name) && f.owner.is_empty()).map_or_else(|| format!("known:{name}"), |f| f.id.clone())
    }

    /// The delegate a `UserId` names: by their address, else (Exchange) by their SID.
    fn delegate_at(&self, id: Option<&El>) -> Result<usize, &'static str> {
        let gromox = self.grommunio.delegates;
        let unknown = if gromox { "ErrorDelegateNotFound" } else { "ErrorNotDelegate" };
        let address = id.and_then(|i| i.text_of("PrimarySmtpAddress")).map(str::trim).unwrap_or_default();
        let sid = id.and_then(|i| i.text_of("SID")).map(str::trim).unwrap_or_default();
        if address.is_empty() && (gromox || sid.is_empty()) {
            return Err("ErrorDelegateNoUser");
        }
        let same = |d: &Delegate| match (address.is_empty(), gromox) {
            (true, _) => d.sid == sid,
            (_, true) => d.address == address,
            (_, false) => d.address.eq_ignore_ascii_case(address),
        };
        self.delegation.list.people.iter().position(same).ok_or(unknown)
    }

    /// What a `DelegateUser` gives, written on the delegate at `at`.
    fn write_delegate(&mut self, at: usize, user: &El) -> Result<(), &'static str> {
        let given: Vec<(DelegateFolder, DelegateLevel)> = DelegateFolder::ALL
            .into_iter()
            .filter_map(|f| Some((f, DelegateLevel::from_ews(user.child("DelegatePermissions")?.text_of(f.ews())?))))
            .collect();
        if given.iter().any(|(_, l)| *l == DelegateLevel::Custom) {
            return Err("ErrorInvalidDelegatePermission");
        }
        let flag = |name: &str| user.text_of(name).map(|v| v.trim() == "true");
        let gromox = self.grommunio.delegates;
        let Some(d) = self.delegation.list.people.get_mut(at) else { return Err("ErrorNotDelegate") };
        for (folder, level) in &given {
            d.levels.set(*folder, *level);
        }
        if let Some(copies) = flag("ReceiveCopiesOfMeetingMessages").filter(|_| !gromox) {
            d.copies = copies;
        }
        if let Some(private) = flag("ViewPrivateItems") {
            d.private = private;
        }
        let who = d.clone();
        for (folder, level) in given {
            self.delegate_in_folder(&who, folder, level);
        }
        Ok(())
    }

    /// A delegate operation answered, the whole of what its response element holds; `None` for
    /// any other.
    pub(in crate::fakes::fake_ews) fn delegates_route(&mut self, op: &El) -> Option<(String, Vec<String>)> {
        let gromox = self.grommunio.delegates;
        let mut said: Vec<String> = Vec::new();
        let mut after = String::new();
        let writes = matches!(op.name.as_str(), "AddDelegate" | "UpdateDelegate" | "RemoveDelegate");
        if (writes || op.name == "GetDelegate") && self.refuse_ops.contains(&op.name) {
            return Some((
                format!("{}Response", op.name),
                vec![format!("<m:ResponseMessages>{}</m:ResponseMessages>", refused("ErrorAccessDenied"))],
            ));
        }
        let kept = (writes && self.delegation.drops_writes).then(|| self.delegation.list.clone());
        if writes {
            self.delegation.written.push(xml(op));
            if let Some(d) = op.text_of("DeliverMeetingRequests").filter(|_| !gromox) {
                self.delegation.list.delivery = quatrelle_model::job::MeetingDelivery::from_ews(d);
            }
        }
        match op.name.as_str() {
            "GetDelegate" => {
                self.delegation.reads += 1;
                if let Some((_, who)) = self.delegation.elsewhere.take_if(|(n, _)| *n < self.delegation.reads) {
                    self.delegation.list.people.push(who);
                }
                said.extend(self.delegation.raw.iter().cloned());
                if self.delegation.unset {
                    said.push(refused("ErrorDelegateMissingConfiguration"));
                }
                let whole = op.attr("IncludePermissions") == Some("true");
                for d in &self.delegation.list.people {
                    let part = |name: &str, v: &str| if v.is_empty() { String::new() } else { format!("<t:{name}>{}</t:{name}>", esc(v)) };
                    let levels: String = DelegateFolder::ALL.into_iter().map(|f| part(f.ews(), d.levels.get(f).ews())).collect();
                    let copies = if gromox { String::new() } else { part("ReceiveCopiesOfMeetingMessages", &d.copies.to_string()) };
                    let rights = format!(
                        "<t:DelegatePermissions>{levels}</t:DelegatePermissions>{copies}{}",
                        part("ViewPrivateItems", &d.private.to_string())
                    );
                    said.push(done(&format!(
                        "<m:DelegateUser><t:UserId>{}{}{}</t:UserId>{}</m:DelegateUser>",
                        if gromox { String::new() } else { part("SID", &d.sid) },
                        part("PrimarySmtpAddress", &d.address),
                        part("DisplayName", &d.name),
                        if whole { rights } else { String::new() }
                    )));
                }
                if let Some(d) = self.delegation.list.delivery.filter(|_| !gromox) {
                    after = format!("<m:DeliverMeetingRequests>{}</m:DeliverMeetingRequests>", d.ews());
                }
            }
            "AddDelegate" => {
                for u in op.child("DelegateUsers").map(|l| l.kids.clone()).unwrap_or_default() {
                    let address = u.child("UserId").and_then(|i| i.text_of("PrimarySmtpAddress")).unwrap_or_default().trim().to_string();
                    if address.is_empty() || address.ends_with("@nobody.example") {
                        said.push(refused("ErrorDelegateNoUser"));
                    } else if self.delegate_at(u.child("UserId")).is_ok() {
                        said.push(refused("ErrorDelegateAlreadyExists"));
                    } else {
                        let name = address.split('@').next().unwrap_or_default().to_string();
                        self.delegation.list.people.push(Delegate { address, name, ..Default::default() });
                        let at = self.delegation.list.people.len() - 1;
                        match self.write_delegate(at, &u) {
                            Ok(()) => {
                                self.delegation.unset = false;
                                said.push(done(""));
                            }
                            Err(code) => {
                                self.delegation.list.people.truncate(at);
                                said.push(refused(code));
                            }
                        }
                    }
                }
            }
            "UpdateDelegate" => {
                for u in op.child("DelegateUsers").map(|l| l.kids.clone()).unwrap_or_default() {
                    let wrote = self.delegate_at(u.child("UserId")).and_then(|at| self.write_delegate(at, &u));
                    said.push(wrote.map_or_else(refused, |()| done("")));
                }
            }
            "RemoveDelegate" => {
                for u in op.child("UserIds").map(|l| l.kids.clone()).unwrap_or_default() {
                    match self.delegate_at(Some(&u)) {
                        Ok(at) => {
                            let gone = self.delegation.list.people.remove(at);
                            // Supposed of Exchange: no page says it.
                            for f in DelegateFolder::ALL.into_iter().filter(|_| !gromox) {
                                self.delegate_in_folder(&gone, f, DelegateLevel::None);
                            }
                            said.push(done(""));
                        }
                        Err(code) => said.push(refused(code)),
                    }
                }
            }
            _ => return None,
        }
        if let Some(kept) = kept {
            self.delegation.list = kept;
        }
        let list = if said.is_empty() { String::new() } else { format!("<m:ResponseMessages>{}</m:ResponseMessages>", said.concat()) };
        Some((format!("{}Response", op.name), vec!["<m:ResponseCode>NoError</m:ResponseCode>".into(), list, after]))
    }
}
