// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: the organisation's people as its address book shows them: a search's, with their job
//! title, department, office and phone, and someone's whole card, with their manager and reports
//! (`ResolveNames` with `ReturnFullContactData`, Exchange 2010 SP2 and later for all of it).
//!
//! What's hostile: every text (cleaned and cut), the number of reports, a person who is their own
//! manager. Nothing here follows a manager or a report: one is asked about when it's opened.

use quatrelle_model::addr::directory::{Colleague, ColleagueCard, MAX_REPORTS, PhoneKind, directory_address, directory_line, directory_text};

use super::*;

/// The most phone numbers of a card.
const MAX_PHONES: usize = 20;

impl Client {
    /// The people, lists and rooms of the organisation's address book (not the account's own
    /// contacts) for `query`, with what their lines show; whether it has more.
    pub fn search_colleagues(&self, query: &str) -> Result<(Vec<Colleague>, bool)> {
        let query: String = query.trim().chars().take(MAX_QUERY).collect();
        if query.is_empty() {
            return Ok((Vec::new(), false));
        }
        if let Some(m) = self.resolve_whole(&query, "Default")? {
            return Ok(colleagues_of(&m));
        }
        // Nothing begins so, as far as this server resolves names: the other documented way.
        let found = self.find_people(&query).unwrap_or_else(|e| {
            log::info!("ews: the directory wasn't searched by FindPeople ({e})");
            None
        });
        let (people, more) = found.unwrap_or_default();
        Ok((people.into_iter().map(|a| Colleague { name: a.name, address: a.address, kind: a.kind, ..Default::default() }.cleaned()).collect(), more))
    }

    /// The whole card of the person with this address; `None` when the address book has no one
    /// there.
    pub fn colleague_card(&self, address: &str) -> Result<Option<ColleagueCard>> {
        let address = directory_address(address);
        if address.is_empty() {
            return Ok(None);
        }
        Ok(self.resolve_whole(&format!("SMTP:{address}"), "AllProperties")?.and_then(|m| card_of(&m, &address)))
    }

    /// `ResolveNames` in the organisation's address book alone, with as much of each as `shape`
    /// says (all of it, certificates and reports too, only for a card); `None` when it finds no one.
    fn resolve_whole(&self, entry: &str, shape: &str) -> Result<Option<El>> {
        let doc = self.call(&format!(
            "<m:ResolveNames ReturnFullContactData=\"true\" SearchScope=\"ActiveDirectory\" ContactDataShape=\"{shape}\">\
             <m:UnresolvedEntry>{}</m:UnresolvedEntry></m:ResolveNames>",
            esc(entry)
        ))?;
        let Some(m) = messages(&doc).first().map(|m| (*m).clone()) else { return Ok(None) };
        if m.text_of("ResponseCode") == Some("ErrorNameResolutionNoResults") {
            return Ok(None);
        }
        // Several matches answer with a warning, and the matches.
        if m.attr("ResponseClass") == Some("Error") {
            check_message(&m)?;
        }
        Ok(Some(m))
    }
}

/// The people in a `ResolveNames` answer, each once, a hundred at most; whether there are more.
/// For the fuzz target too.
#[doc(hidden)]
pub fn colleagues_of(m: &El) -> (Vec<Colleague>, bool) {
    let mut resolutions = Vec::new();
    m.all("Resolution", &mut resolutions);
    let mut out: Vec<Colleague> = Vec::new();
    for c in resolutions.iter().take(MAX_ANSWER).filter_map(|r| colleague(r)) {
        if !out.iter().any(|x| x.address.eq_ignore_ascii_case(&c.address)) {
            out.push(c);
        }
    }
    let more = resolutions.len() > MAX_ANSWER || m.find("ResolutionSet").and_then(|s| s.attr("IncludesLastItemInRange")) == Some("false");
    (out, more)
}

/// Someone as a `Resolution` says: only with an address to write to.
fn colleague(r: &El) -> Option<Colleague> {
    let who = addressee_of(r.child("Mailbox")?)?;
    let mut c = Colleague { name: who.name, address: who.address, kind: who.kind, ..Default::default() };
    if let Some(x) = r.child("Contact") {
        let text = |k: &str| x.text_of(k).unwrap_or("").to_string();
        if c.name.is_empty() {
            c.name = text("DisplayName");
        }
        (c.title, c.department, c.office, c.company) = (text("JobTitle"), text("Department"), text("OfficeLocation"), text("CompanyName"));
        let phone = |want: PhoneKind| phones(x).into_iter().find(|(k, _)| *k == want).map(|(_, n)| n).unwrap_or_default();
        (c.phone, c.mobile) = (phone(PhoneKind::Work), phone(PhoneKind::Mobile));
    }
    let c = c.cleaned();
    (!c.address.is_empty()).then_some(c)
}

/// The numbers of a contact, those it has.
fn phones(contact: &El) -> Vec<(PhoneKind, String)> {
    let Some(list) = contact.child("PhoneNumbers") else { return Vec::new() };
    let mut out: Vec<(PhoneKind, String)> = Vec::new();
    for e in list.children("Entry").take(MAX_PHONES) {
        let number = directory_line(&e.text);
        if number.is_empty() || out.iter().any(|(_, n)| *n == number) {
            continue;
        }
        let kind = match e.attr("Key").unwrap_or("") {
            "BusinessPhone" | "BusinessPhone2" | "CompanyMainPhone" | "PrimaryPhone" => PhoneKind::Work,
            "MobilePhone" | "CarPhone" => PhoneKind::Mobile,
            "HomePhone" | "HomePhone2" => PhoneKind::Home,
            "BusinessFax" | "HomeFax" | "OtherFax" => PhoneKind::Fax,
            "Pager" => PhoneKind::Pager,
            "AssistantPhone" => PhoneKind::Assistant,
            _ => PhoneKind::Other,
        };
        out.push((kind, number));
    }
    out
}

/// The card a `ResolveNames` answer gives for `address`: the entry with that address, or the only
/// one there is (the address asked may be another of theirs). For the fuzz target too.
#[doc(hidden)]
pub fn card_of(m: &El, address: &str) -> Option<ColleagueCard> {
    let mut resolutions = Vec::new();
    m.all("Resolution", &mut resolutions);
    let found: Vec<(&El, Colleague)> = resolutions.iter().take(MAX_ANSWER).filter_map(|r| colleague(r).map(|c| (*r, c))).collect();
    let at = found.iter().position(|(_, c)| c.address.eq_ignore_ascii_case(address)).or_else(|| (found.len() == 1).then_some(0))?;
    let (r, who) = found.into_iter().nth(at)?;
    let mut card = ColleagueCard { who, ..Default::default() };
    let Some(x) = r.child("Contact") else { return Some(card) };
    let text = |k: &str| x.text_of(k).unwrap_or("");
    card.phones = phones(x);
    card.postal = postal(x);
    card.assistant = directory_line(text("AssistantName"));
    card.notes = directory_text(text("Notes"));
    let own = card.who.address.clone();
    let named = x.child("ManagerMailbox").and_then(|b| b.child("Mailbox")).and_then(person);
    let manager = named.or_else(|| Some(Addressee::new(directory_line(text("Manager")), "", AddresseeKind::Person)).filter(|a| !a.name.is_empty()));
    card.manager = manager.filter(|a| !a.address.eq_ignore_ascii_case(&own));
    if let Some(list) = x.child("DirectReports") {
        card.more_reports = list.children("Mailbox").count() > MAX_REPORTS;
        for a in list.children("Mailbox").take(MAX_REPORTS).filter_map(person) {
            if !a.address.eq_ignore_ascii_case(&own) && !known(&card.reports, &a) {
                card.reports.push(a);
            }
        }
    }
    Some(card)
}

/// A manager or a report: someone with an address to be asked about by.
fn person(b: &El) -> Option<Addressee> {
    let a = addressee_of(b)?;
    let address = directory_address(&a.address);
    (!address.is_empty()).then(|| Addressee::new(directory_line(&a.name), address, a.kind))
}

/// The postal address of a contact, the work one first.
fn postal(contact: &El) -> String {
    let Some(list) = contact.child("PhysicalAddresses") else { return String::new() };
    let entry = list.children("Entry").find(|e| e.attr("Key") == Some("Business")).or_else(|| list.child("Entry"));
    let Some(e) = entry else { return String::new() };
    let part = |k: &str| directory_text(e.text_of(k).unwrap_or(""));
    let town = [part("PostalCode"), part("City"), part("State")].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
    directory_text(&[part("Street"), town, part("CountryOrRegion")].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n"))
}
