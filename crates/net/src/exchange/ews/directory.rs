// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: the organisation's address book (the Global Address List) and the account's contacts:
//! people, lists and contact groups found by name or address, as Outlook's Check Names finds them,
//! each with its kind; a list's members (`ExpandDL`); and the certificates the directory keeps for
//! people, to encrypt to a colleague who never sent signed mail, as Outlook does.

use quatrelle_model::addr::valid_item_id;
use quatrelle_model::{Addressee, AddresseeKind};

use super::*;

pub mod cards;

/// The biggest certificate (or bundle of them) taken from the directory.
const MAX_CERT: usize = 64 * 1024;

/// The longest name or address looked up.
const MAX_QUERY: usize = 255;

/// The most resolutions read from one `ResolveNames` answer (Exchange gives a hundred at most).
const MAX_ANSWER: usize = 100;

/// The most members read from one `ExpandDL` answer.
const MAX_MEMBERS: usize = 500;

/// The most groups inside a group followed (each asked of the server once).
const NESTED_MAX: usize = 50;

/// The most groups (and addresses that aren't) kept on a connection.
const GROUPS_KEPT: usize = 500;

/// The longest name kept (characters; a longer one is cut).
const MAX_NAME: usize = 200;

/// The longest address kept (bytes; an entry with a longer one is dropped).
const MAX_ADDRESS: usize = 320;

/// The longest item id kept (a contact group with a longer one is dropped).
const MAX_ITEM_ID: usize = 512;

/// What a server that says a contact group's members neither way is answered with.
const MEMBERS_UNKNOWN: &str = "this server doesn't say who is in a contact group";

/// The members Outlook keeps in a contact group ([MS-OXOCNTC] 2.2.2.2.2 and 2.2.2.2.1:
/// PidLidDistributionListOneOffMembers and PidLidDistributionListMembers, in PSETID_Address).
const GROUP_MEMBER_PROPS: &str = "<t:ExtendedFieldURI DistinguishedPropertySetId=\"Address\" PropertyId=\"32852\" PropertyType=\"BinaryArray\"/>\
<t:ExtendedFieldURI DistinguishedPropertySetId=\"Address\" PropertyId=\"32853\" PropertyType=\"BinaryArray\"/>";

/// The longest member entry read (an entry id is a few hundred bytes).
const MAX_ENTRY: usize = 4096;

impl Client {
    /// The people, lists, contact groups and rooms the directory and the account's contacts have
    /// for `query` (the start of a name, a first or last name, an alias or an address: Exchange's
    /// ambiguous name resolution), each with its kind, as many as it gives (a hundred at most),
    /// and whether it has more.
    pub fn search_directory(&self, query: &str) -> Result<(Vec<Addressee>, bool)> {
        let query: String = query.trim().chars().take(MAX_QUERY).collect();
        if query.is_empty() {
            return Ok((Vec::new(), false));
        }
        let doc = self.call(&format!(
            "<m:ResolveNames ReturnFullContactData=\"false\" SearchScope=\"ActiveDirectoryContacts\"><m:UnresolvedEntry>{}</m:UnresolvedEntry></m:ResolveNames>",
            esc(&query)
        ))?;
        let Some(m) = messages(&doc).first().map(|m| (*m).clone()) else { return Ok((Vec::new(), false)) };
        if m.text_of("ResponseCode") == Some("ErrorNameResolutionNoResults") {
            // Nothing begins so, as far as this server resolves names (grommunio resolves only a
            // whole address): the directory searched the other documented way.
            return Ok(match self.find_people(&query) {
                Ok(found) => found.unwrap_or_default(),
                Err(e) => {
                    log::info!("ews: the directory wasn't searched by FindPeople ({e})");
                    (Vec::new(), false)
                }
            });
        }
        // Several matches answer with a warning, and the matches.
        if m.attr("ResponseClass") == Some("Error") {
            check_message(&m)?;
        }
        Ok(people_of(&m))
    }

    /// The directory searched by `FindPeople` (Exchange 2013 and later: its `directory` folder,
    /// the Global Address List) for a query `ResolveNames` found nothing for; `None` when the
    /// server doesn't offer it (not asked again this session). What it gives is checked against
    /// the query ([`personas_listed`]): a server that ignored it can't fill the list.
    fn find_people(&self, query: &str) -> Result<Option<(Vec<Addressee>, bool)>> {
        if self.server_major().is_some_and(|v| v < 15) {
            return Ok(None);
        }
        let Some(doc) = self.call_optional(
            "Exchange2013",
            &format!(
                "<m:FindPeople><m:PersonaShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
                 <t:FieldURI FieldURI=\"persona:DisplayName\"/><t:FieldURI FieldURI=\"persona:EmailAddress\"/>\
                 <t:FieldURI FieldURI=\"persona:PersonaType\"/></t:AdditionalProperties></m:PersonaShape>\
                 <m:IndexedPageItemView BasePoint=\"Beginning\" MaxEntriesReturned=\"{MAX_ANSWER}\" Offset=\"0\"/>\
                 <m:ParentFolderId><t:DistinguishedFolderId Id=\"directory\"/></m:ParentFolderId>\
                 <m:QueryString>{}</m:QueryString></m:FindPeople>",
                esc(query)
            ),
        )?
        else {
            return Ok(None);
        };
        let m = operation(&doc, "FindPeopleResponse")?;
        if let Err(e) = check_message(m) {
            // A server without the directory folder, or that won't search it: not offered.
            log::info!("ews: the directory isn't searched by FindPeople here ({e}): not asked again this session");
            self.learnt.note_not_offered("FindPeople");
            return Ok(None);
        }
        Ok(Some(personas_listed(m, query)))
    }

    /// The members of a list: a distribution list by its `address`, or a contact group by its
    /// `item_id` (which wins when both are given). Each member comes with its kind (a list in it
    /// stays a list, to be expanded in turn); also whether the server left some out, and how many
    /// it says the list has. A list the server doesn't know has none.
    pub fn expand_list(&self, address: &str, item_id: Option<&str>) -> Result<(Vec<Addressee>, bool, usize)> {
        let mailbox = match item_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(id) if valid_item_id(id) => return self.group_members(id),
            Some(_) => return Err(NetError::No("that contact group's id isn't one Exchange gives".into())),
            None => {
                let address = address.trim();
                if address.is_empty() {
                    return Ok((Vec::new(), false, 0));
                }
                if address.len() > MAX_ADDRESS {
                    return Err(NetError::No("that list's address is too long".into()));
                }
                format!("<t:EmailAddress>{}</t:EmailAddress>", esc(address))
            }
        };
        let doc = self.call(&format!("<m:ExpandDL><m:Mailbox>{mailbox}</m:Mailbox></m:ExpandDL>"))?;
        let Some(m) = messages(&doc).first().map(|m| (*m).clone()) else { return Ok((Vec::new(), false, 0)) };
        if m.text_of("ResponseCode") == Some("ErrorNameResolutionNoResults") {
            return Ok((Vec::new(), false, 0));
        }
        check_message(&m)?;
        Ok(members_of(&m))
    }

    /// Everyone with a mailbox in the distribution list `address`, the lists inside it in their
    /// people's place (each asked about once: one inside itself, or inside a list inside it, isn't
    /// gone round again; at most [`MAX_MEMBERS`] people, [`NESTED_MAX`] lists), by address:
    /// `None` when the server knows no list by that address (a person's, or no one's, or one
    /// with no one in it). Kept for the connection: a calendar that can't be read is asked about
    /// at each sync.
    pub(crate) fn group_people(&self, address: &str) -> Result<Option<Vec<String>>> {
        let key = address.trim().to_ascii_lowercase();
        if let Some(known) = self.groups.borrow().get(&key) {
            return Ok(known.clone());
        }
        let found = self.expand_nested(&key)?;
        let mut kept = self.groups.borrow_mut();
        if kept.len() < GROUPS_KEPT {
            kept.insert(key, found.clone());
        }
        Ok(found)
    }

    /// [`Client::group_people`], uncached.
    fn expand_nested(&self, key: &str) -> Result<Option<Vec<String>>> {
        let (first, _, _) = self.expand_list(key, None)?;
        if first.is_empty() {
            return Ok(None);
        }
        let mut seen: Vec<String> = vec![key.to_string()];
        let mut waiting: std::collections::VecDeque<Addressee> = first.into();
        let mut people: Vec<String> = Vec::new();
        let mut asked = 0usize;
        while let Some(m) = waiting.pop_front() {
            if people.len() >= MAX_MEMBERS {
                break;
            }
            let email = m.address.to_ascii_lowercase();
            if email.is_empty() || seen.contains(&email) {
                continue;
            }
            seen.push(email.clone());
            match m.kind {
                AddresseeKind::Person | AddresseeKind::Unknown => people.push(email),
                AddresseeKind::DistributionList if asked < NESTED_MAX => {
                    asked += 1;
                    match self.expand_list(&email, None) {
                        Ok((inner, _, _)) => waiting.extend(inner),
                        // One the server can't expand is left out, as it has no calendar either.
                        Err(e) => log::info!("a group inside {key}: {e}"),
                    }
                }
                _ => {}
            }
        }
        Ok(Some(people))
    }

    /// The name the directory gives the distribution list `address` (empty when it gives none).
    pub(crate) fn group_name_of(&self, address: &str) -> String {
        let found = self.search_directory(address).map(|(l, _)| l).unwrap_or_default();
        found.into_iter().find(|a| a.address.eq_ignore_ascii_case(address) && a.kind.is_list()).map(|a| a.name).unwrap_or_default()
    }

    /// The members of the contact group `id`. Exchange expands one by its item id (`ExpandDL`); a
    /// server that won't (grommunio refuses: "no email address in request") is asked for the
    /// group itself ([`Client::members_in_group`]), as it is from then on this session when that
    /// gave members. A server that says them neither way: they aren't known, said at once from
    /// then on (never asked again and again).
    fn group_members(&self, id: &str) -> Result<(Vec<Addressee>, bool, usize)> {
        if self.learnt.group_members_unknown() {
            return Err(NetError::No(MEMBERS_UNKNOWN.into()));
        }
        let mut expanded = None;
        if !self.learnt.groups_read_whole() {
            let doc = self.call(&format!("<m:ExpandDL><m:Mailbox><t:ItemId Id=\"{}\"/></m:Mailbox></m:ExpandDL>", esc(id)))?;
            match messages(&doc).first().map(|m| (check_message(m), *m)) {
                Some((Ok(()), m)) => {
                    let found = members_of(m);
                    if !found.0.is_empty() {
                        return Ok(found);
                    }
                    expanded = Some(found);
                }
                Some((Err(e @ NetError::Later(_)), _)) => return Err(e),
                Some((Err(e), _)) => log::info!("ews: a contact group not expanded by its id ({e}): the group itself is read"),
                None => {}
            }
        }
        // None expanded (or the server refused): what the group itself says.
        match self.members_in_group(id)? {
            Some(found) => {
                if !found.0.is_empty() && !self.learnt.groups_read_whole() {
                    log::info!("ews: the server doesn't expand a contact group by its id: groups are read whole this session");
                    self.learnt.note_groups_read_whole();
                }
                Ok(found)
            }
            // Expanded as having none, and the group says nothing more: none.
            None => expanded.ok_or_else(|| {
                log::info!("ews: the server says a contact group's members neither way: not known this session");
                self.learnt.note_group_members_unknown();
                NetError::No(MEMBERS_UNKNOWN.into())
            }),
        }
    }

    /// The contact group `id` read whole (`GetItem`): its members as Exchange gives them
    /// (`distributionlist:Members`), else as Outlook keeps them in the item ([MS-OXOCNTC]
    /// 2.2.2.2: PidLidDistributionListOneOffMembers, PidLidDistributionListMembers). A server
    /// that won't name the members' field is asked again without it. `None` when the item says
    /// nothing of them ([`group_listed`]).
    fn members_in_group(&self, id: &str) -> Result<Option<(Vec<Addressee>, bool, usize)>> {
        for with_members in [true, false] {
            let members = if with_members { "<t:FieldURI FieldURI=\"distributionlist:Members\"/>" } else { "" };
            let asked = self.call(&format!(
                "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI=\"item:ItemClass\"/>\
                 {members}{GROUP_MEMBER_PROPS}</t:AdditionalProperties></m:ItemShape><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
                esc(id)
            ));
            let doc = match asked {
                Err(e @ NetError::Later(_)) => return Err(e),
                Err(e) if with_members => {
                    log::info!("ews: a contact group's members' field refused ({e}): asked without it");
                    continue;
                }
                r => r?,
            };
            let Some(m) = messages(&doc).first().copied() else { return Ok(None) };
            if let Err(e) = check_message(m) {
                if with_members && m.text_of("ResponseCode").is_some_and(|c| c.trim() == "ErrorInvalidPropertyRequest") {
                    continue;
                }
                return Err(e);
            }
            return Ok(group_listed(m));
        }
        Ok(None)
    }

    /// The certificates Exchange's directory keeps for an address, as DER: those Outlook
    /// published (`userCertificate`, EWS's `MSExchangeCertificate`) and the S/MIME bundles
    /// (`userSMIMECertificate`, a PKCS #7 that signs nothing). None when nobody has that
    /// address there, or nothing is kept for them.
    pub fn directory_certificates(&self, email: &str) -> Result<Vec<Vec<u8>>> {
        let doc = self.call(&format!(
            "<m:ResolveNames ReturnFullContactData=\"true\" SearchScope=\"ActiveDirectory\" ContactDataShape=\"AllProperties\">\
             <m:UnresolvedEntry>SMTP:{}</m:UnresolvedEntry></m:ResolveNames>",
            esc(email.trim())
        ))?;
        let Some(m) = messages(&doc).first().map(|m| (*m).clone()) else { return Ok(Vec::new()) };
        if m.text_of("ResponseCode") == Some("ErrorNameResolutionNoResults") {
            return Ok(Vec::new());
        }
        // Several matches answer with a warning, and the matches.
        if m.attr("ResponseClass") == Some("Error") {
            check_message(&m)?;
        }
        Ok(certificates_of(&m, email))
    }
}

/// One entry of a `ResolveNames` or `ExpandDL` answer (a `Mailbox`), read with care: its name cut
/// to a length; kept only with an internet address of a sane length, or as a contact group with a
/// usable item id; its kind from its `MailboxType` (one nobody documented reads as unknown).
fn addressee_of(b: &El) -> Option<Addressee> {
    let shown = |c: &char| !c.is_control() && !quatrelle_model::pim::teams::is_invisible(*c);
    let name: String = b.text_of("Name").unwrap_or("").chars().filter(shown).take(MAX_NAME).collect::<String>().trim().to_string();
    let kind = AddresseeKind::from_mailbox_type(b.text_of("MailboxType").unwrap_or("").trim());
    let address = b.text_of("EmailAddress").unwrap_or("").trim();
    let item_id = b.child("ItemId").and_then(|i| i.attr("Id")).unwrap_or("").trim();
    let item_id = if kind == AddresseeKind::ContactGroup && item_id.len() <= MAX_ITEM_ID && valid_item_id(item_id) { item_id } else { "" };
    if address.contains('@') && address.len() <= MAX_ADDRESS {
        return Some(Addressee { item_id: item_id.to_string(), ..Addressee::new(name, address, kind) });
    }
    // No address: only a contact group (the account's own), named by its item.
    (kind == AddresseeKind::ContactGroup && !item_id.is_empty()).then(|| Addressee { item_id: item_id.to_string(), ..Addressee::new(name, "", kind) })
}

/// Whether `a` is already among `out`: the same address, or (a group without one) the same item.
fn known(out: &[Addressee], a: &Addressee) -> bool {
    out.iter().any(|x| if a.address.is_empty() { x.address.is_empty() && x.item_id == a.item_id } else { x.address.eq_ignore_ascii_case(&a.address) })
}

/// The entries in a `ResolveNames` answer (people with an internet address, lists, the account's
/// contact groups), each once, from the first hundred resolutions; and whether the directory has
/// more (it says so, or it gave more than were read).
pub(super) fn people_of(m: &El) -> (Vec<Addressee>, bool) {
    let mut resolutions = Vec::new();
    m.all("Resolution", &mut resolutions);
    let mut out: Vec<Addressee> = Vec::new();
    for r in resolutions.iter().take(MAX_ANSWER) {
        let Some(a) = r.child("Mailbox").and_then(addressee_of) else { continue };
        if !known(&out, &a) {
            out.push(a);
        }
    }
    let more = resolutions.len() > MAX_ANSWER || m.find("ResolutionSet").and_then(|s| s.attr("IncludesLastItemInRange")) == Some("false");
    (out, more)
}

/// The members in an `ExpandDL` answer, each once, five hundred at most; whether the server has
/// more (it says so, or it gave more than were read); and how many it says the list has (as many
/// as it listed, when it doesn't say).
pub(super) fn members_of(m: &El) -> (Vec<Addressee>, bool, usize) {
    let Some(x) = m.find("DLExpansion") else { return (Vec::new(), false, 0) };
    let listed = x.children("Mailbox").count();
    let mut out: Vec<Addressee> = Vec::new();
    for b in x.children("Mailbox").take(MAX_MEMBERS) {
        let Some(a) = addressee_of(b) else { continue };
        if !known(&out, &a) {
            out.push(a);
        }
    }
    let more = listed > MAX_MEMBERS || x.attr("IncludesLastItemInRange") == Some("false");
    let total = x.attr("TotalItemsInView").and_then(|t| t.trim().parse::<usize>().ok()).unwrap_or(listed).max(out.len());
    (out, more, total)
}

/// The certificates in a `ResolveNames` answer for the entry with this address.
pub(super) fn certificates_of(m: &El, email: &str) -> Vec<Vec<u8>> {
    let mut resolutions = Vec::new();
    m.all("Resolution", &mut resolutions);
    let mut out: Vec<Vec<u8>> = Vec::new();
    for r in resolutions {
        let mail = r.child("Mailbox").and_then(|b| b.text_of("EmailAddress")).unwrap_or("");
        let Some(contact) = r.child("Contact").filter(|_| mail.trim().eq_ignore_ascii_case(email.trim())) else { continue };
        for field in ["MSExchangeCertificate", "UserSMIMECertificate"] {
            for b in contact.children(field).flat_map(|f| f.children("Base64Binary")) {
                let Some(der) = unb64(b.text.trim()).filter(|d| !d.is_empty() && d.len() <= MAX_CERT) else { continue };
                // A certificate itself, or a bundle of them.
                let certs =
                    if quatrelle_smime::cert::info(&der).is_ok() { vec![der] } else { quatrelle_smime::certificates(&der).unwrap_or_default() };
                for c in certs {
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
            }
        }
    }
    out
}

/// A contact group's members as the group itself says them (a `GetItem` answer's response
/// message, or its item): Exchange's `Members` (each `Member`'s `Mailbox`), else the one-off
/// entries Outlook keeps in it, each once, five hundred at most; whether there are more, and how
/// many. An Exchange `DistributionList` saying neither has none; any other item saying neither
/// (a server that gives a group as a plain item) says nothing: `None`. For the fuzz target too.
#[doc(hidden)]
pub fn group_listed(m: &El) -> Option<(Vec<Addressee>, bool, usize)> {
    let it = m.find("Items").and_then(|i| i.kids.first()).unwrap_or(m);
    let mut out: Vec<Addressee> = Vec::new();
    if let Some(list) = it.child("Members") {
        let listed = list.children("Member").count();
        for a in list.children("Member").filter_map(|x| x.child("Mailbox")).take(MAX_MEMBERS).filter_map(addressee_of) {
            if !known(&out, &a) {
                out.push(a);
            }
        }
        let total = listed.max(out.len());
        return Some((out, listed > MAX_MEMBERS, total));
    }
    let entries = |id: &str| -> Vec<Vec<u8>> {
        it.children("ExtendedProperty")
            .filter(|p| p.child("ExtendedFieldURI").and_then(|u| u.attr("PropertyId")).is_some_and(|i| i.trim() == id))
            .filter_map(|p| p.child("Values"))
            .flat_map(|v| v.children("Value"))
            .filter(|v| v.text.trim().len() <= MAX_ENTRY * 2)
            .filter_map(|v| unb64(v.text.trim()))
            .take(MAX_MEMBERS * 2)
            .collect()
    };
    let (one_offs, wrapped) = (entries("32852"), entries("32853"));
    if one_offs.is_empty() && wrapped.is_empty() {
        return (it.name == "DistributionList").then(|| (Vec::new(), false, 0));
    }
    let said = one_offs.iter().map(Vec::as_slice).chain(wrapped.iter().filter_map(|b| crate::pst_pim::wrapped_one_off(b)));
    let mut seen = 0usize;
    for (name, address) in said.filter_map(crate::pst::one_off_address) {
        seen += 1;
        let name: String = name.chars().take(MAX_NAME).collect();
        let a = Addressee::new(name, &address, AddresseeKind::Person);
        if address.len() <= MAX_ADDRESS && !known(&out, &a) && out.len() < MAX_MEMBERS {
            out.push(a);
        }
    }
    let total = seen.max(out.len());
    Some((out, seen > MAX_MEMBERS, total))
}

/// The people in a `FindPeople` answer (its `Persona`s: a name, an address, a kind) whose name or
/// address holds `query` (without case), each once, a hundred at most; and whether there are more
/// (the server says so, or it gave more than were read). For the fuzz target too.
#[doc(hidden)]
pub fn personas_listed(m: &El, query: &str) -> (Vec<Addressee>, bool) {
    let want = query.trim().to_lowercase();
    let Some(people) = m.find("People") else { return (Vec::new(), false) };
    let listed = people.children("Persona").count();
    let mut out: Vec<Addressee> = Vec::new();
    for p in people.children("Persona").take(MAX_ANSWER) {
        let Some(mut a) = p.child("EmailAddress").and_then(addressee_of) else { continue };
        if a.name.is_empty() {
            a.name = p.text_of("DisplayName").unwrap_or("").trim().chars().take(MAX_NAME).collect();
        }
        if a.kind == AddresseeKind::Unknown {
            a.kind = match p.text_of("PersonaType").unwrap_or("").trim() {
                "Person" => AddresseeKind::Person,
                "DistributionList" => AddresseeKind::DistributionList,
                "ModernGroup" => AddresseeKind::Microsoft365Group,
                _ => AddresseeKind::Unknown,
            };
        }
        let holds = want.is_empty() || a.name.to_lowercase().contains(&want) || a.address.to_lowercase().contains(&want);
        if holds && !known(&out, &a) {
            out.push(a);
        }
    }
    let total = m.text_of("TotalNumberOfPeopleInView").and_then(|t| t.trim().parse::<usize>().ok()).unwrap_or(listed);
    (out, listed > MAX_ANSWER || total > listed)
}

/// The people in a `ResolveNames` answer (at most a hundred, each once) and whether there are
/// more. For the fuzz target.
#[doc(hidden)]
pub fn people_listed(doc: &El) -> (Vec<Addressee>, bool) {
    people_of(doc)
}

/// The members in an `ExpandDL` answer (five hundred at most, each once), whether there are more
/// and how many the list says it has. For the fuzz target.
#[doc(hidden)]
pub fn members_listed(doc: &El) -> (Vec<Addressee>, bool, usize) {
    members_of(doc)
}

/// The certificates in a `ResolveNames` answer for an address, each at most 64 KB. For the fuzz
/// target.
#[doc(hidden)]
pub fn certificates_listed(doc: &El, email: &str) -> Vec<Vec<u8>> {
    certificates_of(doc, email)
}

#[cfg(test)]
mod tests {
    use quatrelle_model::EmailAddress;

    use super::*;

    fn testdata(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../smime/testdata").join(name)).unwrap()
    }

    #[test]
    fn the_address_book_gives_a_persons_certificates_and_bundles() {
        let pem = String::from_utf8(testdata("ana.pem")).unwrap();
        let ana = der::pem::decode_vec(pem.as_bytes()).unwrap().1;
        // A signature carries its signer's certificate: as a bundle, it gives it too.
        let bundle = testdata("sig-rsa.der");
        let from_bundle = quatrelle_smime::certificates(&bundle).unwrap();
        assert!(!from_bundle.is_empty());
        let answer = format!(
            "<m:ResolveNamesResponseMessage ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:ResolutionSet>\
             <t:Resolution><t:Mailbox><t:EmailAddress>Ana@Posteo.example</t:EmailAddress></t:Mailbox><t:Contact>\
             <t:MSExchangeCertificate><t:Base64Binary>{}</t:Base64Binary><t:Base64Binary>not a certificate</t:Base64Binary></t:MSExchangeCertificate>\
             <t:UserSMIMECertificate><t:Base64Binary>{}</t:Base64Binary></t:UserSMIMECertificate></t:Contact></t:Resolution>\
             <t:Resolution><t:Mailbox><t:EmailAddress>other@posteo.example</t:EmailAddress></t:Mailbox><t:Contact>\
             <t:MSExchangeCertificate><t:Base64Binary>{}</t:Base64Binary></t:MSExchangeCertificate></t:Contact></t:Resolution>\
             </m:ResolutionSet></m:ResolveNamesResponseMessage>",
            b64(&ana),
            b64(&bundle),
            b64(&ana)
        );
        let certs = certificates_of(&parse(&answer), "ana@posteo.example");
        assert_eq!(certs.first(), Some(&ana), "the published certificate first");
        assert!(from_bundle.iter().all(|c| certs.contains(c)), "and those of the bundle");
        assert_eq!(certs.iter().filter(|c| **c == ana).count(), 1, "each once");
        assert!(certificates_of(&parse(&answer), "nobody@posteo.example").is_empty());
    }

    #[test]
    fn the_directory_gives_people_with_an_internet_address() {
        let answer = "<m:ResolveNamesResponseMessage ResponseClass=\"Warning\"><m:ResponseCode>ErrorNameResolutionMultipleResults</m:ResponseCode>\
             <m:ResolutionSet TotalItemsInView=\"100\" IncludesLastItemInRange=\"false\">\
             <t:Resolution><t:Mailbox><t:Name>Projets R\u{e9}seau</t:Name><t:EmailAddress>reseaux@contoso.example</t:EmailAddress>\
             <t:RoutingType>SMTP</t:RoutingType><t:MailboxType>Mailbox</t:MailboxType></t:Mailbox></t:Resolution>\
             <t:Resolution><t:Mailbox><t:Name>Old entry</t:Name><t:EmailAddress>/o=Org/cn=old</t:EmailAddress><t:RoutingType>EX</t:RoutingType></t:Mailbox></t:Resolution>\
             <t:Resolution><t:Mailbox><t:Name>Again</t:Name><t:EmailAddress>Reseaux@contoso.example</t:EmailAddress></t:Mailbox></t:Resolution>\
             </m:ResolutionSet></m:ResolveNamesResponseMessage>";
        let (people, more) = people_of(&parse(answer));
        assert_eq!(
            people.iter().map(Addressee::email).collect::<Vec<_>>(),
            [EmailAddress::new("Projets R\u{e9}seau", "reseaux@contoso.example")],
            "an X.500 name and a second copy left out"
        );
        assert_eq!(people[0].kind, AddresseeKind::Person);
        assert!(more);
    }

    fn resolution(inner: &str) -> String {
        format!("<t:Resolution><t:Mailbox>{inner}</t:Mailbox></t:Resolution>")
    }

    fn resolve_answer(resolutions: &str) -> String {
        format!(
            "<m:ResolveNamesResponseMessage ResponseClass=\"Warning\"><m:ResponseCode>ErrorNameResolutionMultipleResults</m:ResponseCode>\
             <m:ResolutionSet IncludesLastItemInRange=\"true\">{resolutions}</m:ResolutionSet></m:ResolveNamesResponseMessage>"
        )
    }

    #[test]
    fn kinds_and_contact_groups_come_from_resolve_names() {
        use AddresseeKind::*;
        let one = |name: &str, email: &str, kind: &str| {
            resolution(&format!(
                "<t:Name>{name}</t:Name><t:EmailAddress>{email}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType><t:MailboxType>{kind}</t:MailboxType>"
            ))
        };
        let answer = resolve_answer(
            &[
                one("Anne Dupont", "anne@contoso.example", "Mailbox"),
                one("R\u{e9}seaux", "reseaux@contoso.example", "PublicDL"),
                resolution("<t:Name>Dupont family</t:Name><t:RoutingType>MAPIPDL</t:RoutingType><t:MailboxType>PrivateDL</t:MailboxType><t:ItemId Id=\"AAMk=\" ChangeKey=\"EQ\"/>"),
                one("Archives", "archives@contoso.example", "PublicFolder"),
                one("Projet Lyon", "projet.lyon@contoso.example", "GroupMailbox"),
                one("Marc Dupont", "marc@posteo.example", "Contact"),
                one("Odd", "odd@contoso.example", "Something"),
            ]
            .concat(),
        );
        let (people, _) = people_of(&parse(&answer));
        assert_eq!(
            people.iter().map(|p| p.kind).collect::<Vec<_>>(),
            [Person, DistributionList, ContactGroup, PublicFolder, Microsoft365Group, Person, Unknown]
        );
        assert_eq!((people[2].address.as_str(), people[2].item_id.as_str()), ("", "AAMk="));
        assert_eq!(people[2].name, "Dupont family");
    }

    #[test]
    fn a_hostile_directory_answer_is_capped_and_unknown_kinds_read_as_unknown() {
        let mut set = String::new();
        set.push_str(&resolution(&format!(
            "<t:Name>{}</t:Name><t:EmailAddress>long@contoso.example</t:EmailAddress><t:MailboxType>Mailbox</t:MailboxType>",
            "n".repeat(5000)
        )));
        set.push_str(&resolution("<t:Name>No id</t:Name><t:MailboxType>PrivateDL</t:MailboxType>"));
        set.push_str(&resolution(&format!(
            "<t:Name>Huge id</t:Name><t:MailboxType>PrivateDL</t:MailboxType><t:ItemId Id=\"{}\"/>",
            "A".repeat(10_000)
        )));
        set.push_str(&resolution(&format!("<t:Name>Far</t:Name><t:EmailAddress>{}@contoso.example</t:EmailAddress>", "a".repeat(400))));
        for i in 0..10_000 {
            set.push_str(&resolution(&format!(
                "<t:Name>P{i}</t:Name><t:EmailAddress>p{i}@contoso.example</t:EmailAddress><t:MailboxType>Weird{i}</t:MailboxType>"
            )));
        }
        let answer = resolve_answer(&set);
        let (people, more) = people_of(&parse(&answer));
        assert!(people.len() <= 100 && more, "{} people, more {more}", people.len());
        assert!(people.iter().all(|p| p.name.chars().count() <= 200 && p.address.len() <= 320 && p.item_id.len() <= 512));
        assert!(!people.iter().any(|p| p.kind == AddresseeKind::ContactGroup && p.item_id.is_empty()), "a group with no id is dropped");
        assert!(people.iter().skip(1).all(|p| p.kind == AddresseeKind::Unknown), "a type nobody documented reads as unknown");
        assert_eq!(people[0].address, "long@contoso.example", "a long name is cut, the entry kept");
    }

    #[test]
    fn a_list_is_expanded_with_its_members_and_how_many_more() {
        let answer = "<m:ExpandDLResponseMessage ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>\
             <m:DLExpansion TotalItemsInView=\"3\" IncludesLastItemInRange=\"false\">\
             <t:Mailbox><t:Name>Lyon team</t:Name><t:EmailAddress>lyon@contoso.example</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType>\
             <t:MailboxType>PublicDL</t:MailboxType></t:Mailbox>\
             <t:Mailbox><t:Name>Anne Dupont</t:Name><t:EmailAddress>anne@contoso.example</t:EmailAddress><t:MailboxType>Mailbox</t:MailboxType></t:Mailbox>\
             <t:Mailbox><t:Name>Gone</t:Name><t:MailboxType>Mailbox</t:MailboxType></t:Mailbox>\
             </m:DLExpansion></m:ExpandDLResponseMessage>";
        let (members, more, total) = members_of(&parse(answer));
        assert_eq!((members.len(), more, total), (2, true, 3));
        assert_eq!(members[0].kind, AddresseeKind::DistributionList, "a nested list stays a list");
        assert_eq!(members[1].email(), EmailAddress::new("Anne Dupont", "anne@contoso.example"));
    }

    #[test]
    fn a_hostile_expansion_is_capped() {
        let mut set = String::new();
        for i in 0..2000 {
            set.push_str(&format!("<t:Mailbox><t:Name>M{i}</t:Name><t:EmailAddress>m{i}@contoso.example</t:EmailAddress></t:Mailbox>"));
        }
        let answer = format!(
            "<m:ExpandDLResponseMessage ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>\
             <m:DLExpansion TotalItemsInView=\"not a number\" IncludesLastItemInRange=\"true\">{set}</m:DLExpansion></m:ExpandDLResponseMessage>"
        );
        let (members, more, total) = members_of(&parse(&answer));
        assert_eq!(members.len(), 500);
        assert!(more, "members left out are more");
        assert_eq!(total, 2000, "an unreadable total is how many were listed");
    }
}
