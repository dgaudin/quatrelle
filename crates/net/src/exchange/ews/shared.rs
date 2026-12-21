// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: other people's mailboxes (shared, found with Autodiscover) and public folders (walked in
//! `public.rs`).

use std::collections::HashSet;

use super::*;

mod policy;
mod public;
mod special_only;
pub(super) use policy::own_tag;
#[cfg(test)]
pub(crate) use policy::tags_read;
pub use policy::{ItemPolicy, tags_listed};

/// The folder an online archive is listed under when the server gives it no name.
pub use quatrelle_model::ONLINE_ARCHIVE;

/// Where an Autodiscover question about `address` is asked: the Exchange server's own origin
/// first, then (only when not `own`, and only when `address` is on the account's own domain) the
/// domain's Autodiscover addresses. This client holds no trust for other sites, so the account's
/// credentials never leave its domain, as in the discovery at sign-in. A session signed in with
/// a token (`bearer`, OpenID Connect) asks only at `https://autodiscover.<domain>/…` after its
/// server's own, never the domain's plain address, often a web site another party runs: the
/// token opens the whole mailbox, and the discovery at sign-in never sends it there either.
pub(super) fn autodiscover_targets(server_url: &str, account_email: &str, address: &str, own: bool, bearer: bool) -> Vec<String> {
    let mut urls = Vec::new();
    // The origin as the address parser read it, never cut out of the text by length: a `?`
    // straight after the host, a space escaped or a space before would cut the host short.
    if let Ok(u) = http::Url::parse(server_url) {
        urls.push(format!("{}/autodiscover/autodiscover.xml", u.origin()));
    }
    if !own {
        let mine = address_domain(account_email);
        if mine.is_some() && address_domain(address) == mine {
            urls.extend(autodiscover_urls(address).into_iter().filter(|u| !bearer || u.starts_with("https://autodiscover.")));
        }
    }
    urls
}

/// The folders of the account's online archive as last listed: what their `mailbox` says (the
/// archive's address, or `archive`), and each one's id with the role it has there.
#[derive(Clone, Debug, Default)]
pub(super) struct ArchiveListed {
    pub(super) mailbox: String,
    pub(super) roles: HashMap<String, FolderRole>,
}

/// Why a shared mailbox's folders didn't list: the reason the window says, and the error the
/// log keeps.
#[derive(Debug)]
pub(super) struct Unopened {
    pub(super) why: SharedRefusal,
    pub(super) error: NetError,
}

impl From<NetError> for Unopened {
    fn from(error: NetError) -> Unopened {
        Unopened { why: SharedRefusal::Unknown, error }
    }
}

/// What a refusal about another mailbox says of it, by its code, Exchange's or grommunio's: no
/// right to it (`ErrorAccessDenied`, both), no such mailbox (`ErrorNonExistentMailbox`,
/// Exchange's; `ErrorCannotFindUser`, grommunio's), or anything else.
pub(super) fn refusal_of(code: &str) -> SharedRefusal {
    match code.trim() {
        "ErrorAccessDenied" => SharedRefusal::NoAccess,
        "ErrorNonExistentMailbox" | "ErrorCannotFindUser" | "ErrorInvalidSmtpAddress" => SharedRefusal::NotFound,
        _ => SharedRefusal::Unknown,
    }
}

/// [`check_message`] of an answer about another mailbox, the reason kept with the error.
pub(super) fn check_opened(m: &El) -> std::result::Result<(), Unopened> {
    check_message(m).map_err(|error| Unopened { why: m.text_of("ResponseCode").map_or(SharedRefusal::Unknown, refusal_of), error })
}

/// A folder's rights, asked in another mailbox: whether the account may read it.
const RIGHTS: &str = "<t:FieldURI FieldURI=\"folder:EffectiveRights\"/>";

/// Whether the account may read a folder, as its rights say: one they don't name (a server
/// that doesn't give them) is read, as before.
fn readable(folder: &El) -> bool {
    folder.find("EffectiveRights").and_then(|r| r.text_of("Read")).is_none_or(|v| !v.trim().eq_ignore_ascii_case("false"))
}

/// Out of another mailbox's folders, those it may not read (`unreadable`, by id) that no folder
/// it may read is under (grommunio lists them all, each refused at every sync); the ids of those
/// kept, as steps on the way to one it may.
fn without_unreadable(out: &mut Vec<Mailbox>, unreadable: &HashSet<String>) -> Vec<String> {
    if unreadable.is_empty() {
        return Vec::new();
    }
    let mut steps: HashSet<String> = HashSet::new();
    {
        let parent: HashMap<&str, &str> = out.iter().filter_map(|m| Some((m.id.as_str(), m.parent.as_deref()?))).collect();
        for m in out.iter().filter(|m| !unreadable.contains(&m.id)) {
            // Up to the root, each step once (a tree whose parents loop ends too).
            let mut at = m.parent.as_deref();
            let mut walked = 0;
            while let Some(p) = at
                && walked < MAX_FOLDERS
            {
                if unreadable.contains(p) && !steps.insert(p.to_string()) {
                    break;
                }
                at = parent.get(p).copied().filter(|up| *up != p);
                walked += 1;
            }
        }
    }
    out.retain(|m| !unreadable.contains(&m.id) || steps.contains(&m.id));
    out.iter().filter(|m| steps.contains(&m.id)).map(|m| m.id.clone()).collect()
}

/// Mailboxes remembered without a calendar, at most (other people's calendars are listed by the
/// few hundred at most).
const MAX_WITHOUT_CALENDAR: usize = 500;

/// The shared mailboxes added to the account by hand (their addresses), and the name each shared
/// mailbox was listed under before, by its address in lower case ([`Client::set_known_shared`]).
#[derive(Clone, Debug, Default)]
pub(super) struct Added {
    pub(super) addresses: Vec<String>,
    pub(super) names: HashMap<String, String>,
}

/// Names of shared mailboxes remembered at most, and the characters of each kept.
const MAX_KNOWN_NAMES: usize = 200;
const NAME_CHARS: usize = 120;

impl Client {
    /// The shared mailboxes added to the account by hand.
    pub fn set_shared(&self, addresses: &[String]) {
        self.shared_added.borrow_mut().addresses =
            addresses.iter().map(|a| a.trim().to_string()).filter(|a| a.contains('@')).take(MAX_SHARED).collect();
    }

    /// The name each shared mailbox was listed under before (by address), so that a directory that
    /// doesn't answer never renames it: a mailbox added by hand is named as the directory says, and
    /// while it doesn't answer it keeps that name rather than taking its address (which changed
    /// the path of every one of its folders). Its top folder's name will do: an address added to
    /// tell it from another folder (`Sales (sales@…)`) is taken off.
    pub fn set_known_shared(&self, names: HashMap<String, String>) {
        let known = names
            .into_iter()
            .filter_map(|(address, name)| {
                let address = address.trim().to_ascii_lowercase();
                let told = format!(" ({address})");
                let name = name.trim();
                let cut = name.len().checked_sub(told.len()).filter(|at| name.get(*at..).is_some_and(|end| end.eq_ignore_ascii_case(&told)));
                let name: String = cut.and_then(|at| name.get(..at)).unwrap_or(name).trim().chars().take(NAME_CHARS).collect();
                (address.contains('@') && !name.is_empty()).then_some((address, name))
            })
            .take(MAX_KNOWN_NAMES)
            .collect();
        self.shared_added.borrow_mut().names = known;
    }

    /// Whether shared mailbox `address` was found without a calendar this session.
    pub(crate) fn has_no_calendar(&self, address: &str) -> bool {
        self.no_calendar.borrow().iter().any(|a| a.eq_ignore_ascii_case(address))
    }

    /// Shared mailbox `address` found without a calendar: not asked again this session.
    pub(crate) fn note_no_calendar(&self, address: &str) {
        let mut list = self.no_calendar.borrow_mut();
        if list.len() < MAX_WITHOUT_CALENDAR && !list.iter().any(|a| a.eq_ignore_ascii_case(address)) {
            list.push(address.to_string());
        }
    }

    /// Whether the server won't give the changes of this folder (named by its element) this
    /// session.
    pub(crate) fn changes_refused(&self, folder: &str) -> bool {
        self.changes_refused.borrow().iter().any(|f| f == folder)
    }

    /// The server won't give this folder's changes: it's read whole this session, not asked again.
    pub(crate) fn note_changes_refused(&self, folder: &str) {
        let mut list = self.changes_refused.borrow_mut();
        if list.len() < MAX_WITHOUT_CALENDAR && !list.iter().any(|f| f == folder) {
            list.push(folder.to_string());
        }
    }

    /// The public folder mailbox with this GUID, when it was found this session (nothing asked).
    pub(crate) fn known_public_folder_mailbox(&self, guid: &str) -> Option<String> {
        self.pf_mailboxes.borrow().get(guid).cloned()
    }

    /// The account's Autodiscover answer, asked once and kept for the session. One that didn't
    /// come is kept only till the next folder listing asks again
    /// ([`Client::forget_failed_discovery`]): kept for the session, it kept the mailboxes it maps
    /// to the account, the online archive and the public folders it names out of every listing.
    pub(super) fn discovery(&self) -> Option<String> {
        if let Some(known) = self.discovered.borrow().clone() {
            return known;
        }
        let found = self.ask_autodiscover(&self.email).ok();
        *self.discovered.borrow_mut() = Some(found.clone());
        found
    }

    /// An Autodiscover answer that didn't come is asked for again (by the next [`Client::discovery`]):
    /// at the start of each folder listing, so once for it.
    pub(super) fn forget_failed_discovery(&self) {
        let mut known = self.discovered.borrow_mut();
        if matches!(*known, Some(None)) {
            *known = None;
        }
    }

    /// The mailboxes this account opens besides its own: those added by hand, then those the
    /// server maps to it (Autodiscover's `AlternativeMailbox`, the mailboxes it has full access
    /// to, as Outlook opens them by itself). Its own address isn't one; each is there once.
    pub fn shared_mailboxes(&self) -> Vec<SharedMailbox> {
        self.shared_mailboxes_told().0
    }

    /// [`Client::shared_mailboxes`], and whether some may be missing from them because they
    /// couldn't be told this time: Autodiscover didn't answer, or the directory didn't answer for
    /// the address of one Autodiscover names by its Exchange address only.
    pub(super) fn shared_mailboxes_told(&self) -> (Vec<SharedMailbox>, bool) {
        let mut out: Vec<SharedMailbox> = Vec::new();
        let add = |out: &mut Vec<SharedMailbox>, address: String, name: String| {
            let a = address.trim().to_string();
            if a.contains('@')
                && !a.eq_ignore_ascii_case(&self.email)
                && !out.iter().any(|x| x.address.eq_ignore_ascii_case(&a))
                && out.len() < MAX_SHARED
            {
                let name = if name.trim().is_empty() { a.clone() } else { name.trim().chars().take(120).collect() };
                out.push(SharedMailbox { address: a, name });
            }
        };
        // Added by hand: named as the server knows it (its address when it knows no such name);
        // while the directory doesn't answer, as it was listed before.
        let added = self.shared_added.borrow().clone();
        for a in added.addresses {
            let name = match self.resolve(&a) {
                Ok(found) => found.map(|(_, name)| name).unwrap_or_default(),
                Err(_) => {
                    log::info!("the directory didn't answer for a shared mailbox added by hand: named as last listed, or by its address");
                    added.names.get(&a.to_ascii_lowercase()).cloned().unwrap_or_default()
                }
            };
            add(&mut out, a, name);
        }
        let Some(xml) = self.discovery() else { return (out, true) };
        let mut untold = false;
        for alt in alternative_mailboxes(&xml) {
            // An older server names it by its Exchange address only: asked for its email address.
            let address = match (alt.smtp, alt.legacy_dn.as_deref()) {
                (Some(a), _) => Some(a),
                (None, Some(dn)) => match self.resolve(dn) {
                    Ok(found) => found.map(|(a, _)| a),
                    // The directory didn't answer: this one may be there still.
                    Err(_) => {
                        untold = true;
                        None
                    }
                },
                (None, None) => None,
            };
            match address {
                Some(a) => add(&mut out, a, alt.name),
                None => log::info!("shared mailbox {}: no address for it", alt.name),
            }
        }
        (out, untold)
    }

    /// A mailbox the server knows by an address (an email address, or an Exchange address
    /// `/o=…`): its email address and name. `None` when the directory has no one so (or no
    /// address for them); `Err` when it didn't answer, which says nothing of the mailbox.
    pub(super) fn resolve(&self, entry: &str) -> Result<Option<(String, String)>> {
        let doc = self.call(&format!(
            "<m:ResolveNames ReturnFullContactData=\"false\"><m:UnresolvedEntry>{}</m:UnresolvedEntry></m:ResolveNames>",
            esc(entry)
        ))?;
        let m = messages(&doc).first().copied().ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
        // It found no one so; any other refusal isn't an answer about the name.
        if m.attr("ResponseClass") == Some("Error") && m.text_of("ResponseCode").is_some_and(|c| c.trim().starts_with("ErrorNameResolution")) {
            return Ok(None);
        }
        check_message(m)?;
        let Some(b) = m.find("Mailbox") else { return Ok(None) };
        let address = b.text_of("EmailAddress").map(|a| a.trim().to_string()).filter(|a| a.contains('@'));
        Ok(address.map(|a| (a, b.text_of("Name").unwrap_or("").trim().to_string())))
    }

    /// Run `f` with every request routed to another mailbox (a shared one).
    pub(super) fn anchored_to<T, E>(&self, mailbox: &str, f: impl FnOnce() -> std::result::Result<T, E>) -> std::result::Result<T, E> {
        let before = self.anchor.replace(Some(mailbox.to_string()));
        let r = f();
        *self.anchor.borrow_mut() = before;
        r
    }

    /// A shared mailbox's mail folders, under a folder named for it (`top`): asked for in that
    /// mailbox (its root named with the `Mailbox` element), routed there. Its special folders'
    /// roles there are noted (`shared_roles`), for their icons and places. Its root refused, its
    /// special folders the account may read are opened one at a time ([`Client::special_folders_only`]).
    /// Refused, it says why ([`Unopened`]).
    pub(super) fn shared_folders(&self, sm: &SharedMailbox, top: &str) -> std::result::Result<Vec<Mailbox>, Unopened> {
        let mb = format!("<t:Mailbox><t:EmailAddress>{}</t:EmailAddress></t:Mailbox>", esc(&sm.address));
        self.anchored_to(&sm.address, || {
            let doc = self.call(&format!(
                "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{RIGHTS}</t:AdditionalProperties>\
                 </m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"msgfolderroot\">{mb}</t:DistinguishedFolderId></m:FolderIds></m:GetFolder>"
            ))?;
            let root = messages(&doc).first().copied().ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
            if let Err(refused) = check_opened(root) {
                // No right to see its root (its Inbox alone shared, say): its folders shared are
                // asked for by their names; none answering, it's refused.
                return match refused.why {
                    SharedRefusal::NoAccess => self.special_folders_only(sm, top).ok_or(refused),
                    _ => Err(refused),
                };
            }
            let Some(root_id) = root.find("FolderId").and_then(|f| f.attr("Id")).map(str::to_string) else { return Ok(Vec::new()) };
            // What the account may not read there (the root itself, shared as "folder visible"
            // alone, and the folders the list says so of).
            let mut unreadable = HashSet::new();
            if !readable(root) {
                unreadable.insert(root_id.clone());
            }
            // Its special folders, and its Outbox and the like, which stay out as the account's
            // own do; one it hasn't is an error in its place.
            let hidden = ["outbox", "conversationhistory", "syncissues"];
            let ids: String = SPECIAL
                .iter()
                .map(|(n, _)| *n)
                .chain(hidden)
                .map(|n| format!("<t:DistinguishedFolderId Id=\"{n}\">{mb}</t:DistinguishedFolderId>"))
                .collect();
            let doc = self.call(&format!(
                "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{ids}</m:FolderIds></m:GetFolder>"
            ))?;
            let found: Vec<Option<String>> =
                messages(&doc)
                    .iter()
                    .map(|m| {
                        if m.attr("ResponseClass") == Some("Error") {
                            None
                        } else {
                            m.find("FolderId").and_then(|f| f.attr("Id")).map(str::to_string)
                        }
                    })
                    .collect();
            let skip: Vec<String> = found.iter().skip(SPECIAL.len()).flatten().cloned().collect();
            {
                let mut roles = self.shared_roles.borrow_mut();
                roles.insert(root_id.clone(), (sm.address.clone(), FolderRole::Other));
                for ((_, role), id) in SPECIAL.iter().zip(&found) {
                    if let Some(id) = id {
                        roles.insert(id.clone(), (sm.address.clone(), *role));
                    }
                }
            }
            let mut out = self.mail_tree(&distinguished("msgfolderroot", Some(&sm.address)), &root_id, top, &skip, Some(&mut unreadable))?;
            let steps = without_unreadable(&mut out, &unreadable);
            if !steps.is_empty() {
                log::info!("shared mailbox {}: {} folders it may not read kept as steps to others", sm.address, steps.len());
            }
            self.shared_unread.borrow_mut().extend(steps);
            let mut roles = self.shared_roles.borrow_mut();
            for m in &out {
                roles.entry(m.id.clone()).or_insert_with(|| (sm.address.clone(), FolderRole::Other));
            }
            Ok(out)
        })
    }

    /// The mail folders under a mailbox's root (`root`, the element naming it; `root_id`, its
    /// id), with a folder named `top` standing for the root: mail folders only (`IPF.Note` and
    /// containers), without the hidden ones nor those in `skip`, a page at a time, at most
    /// [`MAX_FOLDERS`]; one whose parent isn't listed is left out. With `unreadable` (another
    /// mailbox's), each folder's rights are asked too, and those it may not read noted there.
    /// Refused, it says why ([`Unopened`]).
    fn mail_tree(
        &self,
        root: &str,
        root_id: &str,
        top: &str,
        skip: &[String],
        mut unreadable: Option<&mut HashSet<String>>,
    ) -> std::result::Result<Vec<Mailbox>, Unopened> {
        let rights = if unreadable.is_some() { RIGHTS } else { "" };
        let mut out = vec![Mailbox { id: root_id.to_string(), name: top.to_string(), parent: None, role: FolderRole::Other, total: 0, unread: 0 }];
        let mut offset = 0;
        loop {
            let doc = self.call(&format!(
                "<m:FindFolder Traversal=\"Deep\"><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
                 <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:FieldURI FieldURI=\"folder:ParentFolderId\"/>\
                 <t:FieldURI FieldURI=\"folder:TotalCount\"/><t:FieldURI FieldURI=\"folder:UnreadCount\"/>\
                 <t:FieldURI FieldURI=\"folder:FolderClass\"/>{HIDDEN}{rights}</t:AdditionalProperties></m:FolderShape>\
                 <m:IndexedPageFolderView MaxEntriesReturned=\"500\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>\
                 <m:ParentFolderIds>{root}</m:ParentFolderIds></m:FindFolder>"
            ))?;
            // An answer without a response message ends the list, as the account's own folders'
            // does, rather than failing the mailbox: the folders before it are listed.
            let Some(m) = messages(&doc).first().copied() else { break };
            check_opened(m)?;
            let Some(rf) = m.child("RootFolder") else { break };
            let folders = rf.folders();
            let n = folders.len();
            for f in folders {
                let Some(id) = f.child("FolderId").and_then(|i| i.attr("Id")).map(str::to_string) else { continue };
                let class = f.text_of("FolderClass").unwrap_or("");
                if !(class.is_empty() || class == "IPF.Note" || class.starts_with("IPF.Note."))
                    || skip.contains(&id)
                    || is_hidden(f)
                    || out.len() >= MAX_FOLDERS
                {
                    continue;
                }
                let parent = f.child("ParentFolderId").and_then(|p| p.attr("Id")).map(str::to_string).or_else(|| Some(root_id.to_string()));
                let count = |k: &str| f.text_of(k).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
                if let Some(set) = unreadable.as_deref_mut()
                    && !readable(f)
                {
                    set.insert(id.clone());
                }
                out.push(Mailbox {
                    name: f.text_of("DisplayName").unwrap_or_default().chars().take(255).collect(),
                    parent,
                    role: FolderRole::Other,
                    total: count("TotalCount"),
                    unread: count("UnreadCount"),
                    id,
                });
            }
            let last = rf.attr("IncludesLastItemInRange").is_none_or(|v| v == "true");
            offset += n;
            if last || n == 0 || out.len() >= MAX_FOLDERS {
                break;
            }
        }
        keep_rooted(&mut out);
        Ok(out)
    }

    /// The account's online archive, as its Autodiscover answer names it (asked once): its name
    /// ([`ONLINE_ARCHIVE`] when the server gives none) and its address, when it has one.
    pub(super) fn online_archive(&self) -> Option<(String, Option<String>)> {
        let found = archive_mailbox(&self.discovery()?)?;
        let name = if found.name.is_empty() { ONLINE_ARCHIVE.to_string() } else { found.name };
        Some((name, found.smtp))
    }

    /// The online archive's mail folders, under a folder named for it (`top`): the tree under
    /// `archivemsgfolderroot`, listed with the calls a shared mailbox's is, routed to the
    /// archive's address when it has one. Nothing without an archive. Names are shortened and
    /// lose their control characters; the folders listed are noted ([`ArchiveListed`]), its
    /// Deleted Items with its role there.
    pub(super) fn archive_folders(&self, top: &str) -> Result<Vec<Mailbox>> {
        let Some((_, address)) = self.online_archive() else { return Ok(Vec::new()) };
        let list = || {
            let doc = self.call(&format!(
                "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{}{}</m:FolderIds></m:GetFolder>",
                distinguished("archivemsgfolderroot", None),
                distinguished("archivedeleteditems", None)
            ))?;
            let answers = messages(&doc);
            let Some(root) = answers.first() else { return Ok(Vec::new()) };
            check_message(root)?;
            let Some(root_id) = root.find("FolderId").and_then(|f| f.attr("Id")).map(str::to_string) else { return Ok(Vec::new()) };
            let deleted = answers
                .get(1)
                .filter(|m| m.attr("ResponseClass") != Some("Error"))
                .and_then(|m| m.find("FolderId"))
                .and_then(|f| f.attr("Id"))
                .map(str::to_string);
            let mut out = self.mail_tree(&distinguished("archivemsgfolderroot", None), &root_id, top, &[], None).map_err(|u| u.error)?;
            for m in out.iter_mut().skip(1) {
                m.name = clean_name(&m.name);
            }
            let mut listed = ArchiveListed { mailbox: address.clone().unwrap_or_else(|| "archive".into()), roles: HashMap::new() };
            for m in &out {
                let role = if Some(&m.id) == deleted.as_ref() { FolderRole::Trash } else { FolderRole::Other };
                listed.roles.insert(m.id.clone(), role);
            }
            *self.archive.borrow_mut() = listed;
            Ok(out)
        };
        match &address {
            Some(a) => self.anchored_to(a, list),
            None => list(),
        }
    }

    /// The address Exchange knows someone's mailbox by. Another mailbox or calendar is asked
    /// for by its primary address, and one typed as an alias (or in other letters) gets "no
    /// mailbox associated with it": the directory says which it is (asked once).
    pub(crate) fn address_of(&self, who: &str) -> String {
        let who = who.trim().to_ascii_lowercase();
        if let Some(a) = self.addresses.borrow().get(&who) {
            return a.clone();
        }
        // `SMTP:` asks for that exact address among everyone's (their aliases included); a plain
        // one also matches names starting so, and several answers are then told apart by it.
        let mut found = None;
        for entry in [format!("SMTP:{who}"), who.clone()] {
            let answer = self.call(&format!(
                "<m:ResolveNames ReturnFullContactData=\"false\" SearchScope=\"ActiveDirectory\"><m:UnresolvedEntry>{}</m:UnresolvedEntry></m:ResolveNames>",
                esc(&entry)
            ));
            let doc = match answer {
                Ok(doc) => doc,
                Err(e) => {
                    log::info!("the directory on {entry}: {e}");
                    continue;
                }
            };
            let mut all = Vec::new();
            doc.all("Resolution", &mut all);
            let people: Vec<(String, String)> = all
                .iter()
                .filter_map(|r| {
                    let m = r.find("Mailbox")?;
                    Some((m.text_of("EmailAddress")?.trim().to_ascii_lowercase(), m.text_of("MailboxType").unwrap_or("").to_string()))
                })
                .filter(|(e, _)| e.contains('@'))
                .collect();
            log::info!("the directory on {entry}: {people:?}");
            found = match people.as_slice() {
                [(one, _)] => Some(one.clone()),
                many => many.iter().find(|(e, _)| *e == who).map(|(e, _)| e.clone()),
            };
            if found.is_some() {
                break;
            }
        }
        let address = found.unwrap_or_else(|| who.clone());
        if address != who {
            log::info!("{who} is {address} in the directory");
        }
        self.addresses.borrow_mut().insert(who, address.clone());
        address
    }

    /// Ask Autodiscover about an address (at the Exchange server's own Autodiscover first, then
    /// the domain's when it is the account's own domain): the first answer.
    pub(super) fn ask_autodiscover(&self, address: &str) -> Result<String> {
        self.ask_autodiscover_at(address, false)
    }

    /// Someone's X.500 name (Autodiscover's `User/LegacyDN`), what Outlook's shortcut to their
    /// calendar names them by: asked of the Exchange server's own Autodiscover only (the account's
    /// credentials go nowhere else for another's address), and taken only when the answer is
    /// theirs — not the account's own (a server answering for whoever signed in), nor another
    /// address's. Kept for the session.
    pub(crate) fn legacy_dn_of(&self, address: &str) -> Option<String> {
        let address = address.trim().to_ascii_lowercase();
        if let Some(known) = self.learnt.legacy_dn(&address) {
            return known;
        }
        let answer = self.ask_autodiscover_at(&address, true).ok();
        let mine = self.discovery().and_then(|xml| autodiscover_legacy_dn(&xml).map(|(dn, _)| dn));
        let found = answer.as_deref().and_then(autodiscover_legacy_dn).and_then(|(dn, said)| {
            let theirs = said.is_none_or(|s| s.eq_ignore_ascii_case(&address) || s.eq_ignore_ascii_case(&self.address_of(&address)));
            (theirs && mine.as_deref().is_none_or(|m| !m.eq_ignore_ascii_case(&dn))).then_some(dn)
        });
        if found.is_none() {
            log::info!("ews: the server's Autodiscover gave no X.500 name for a colleague");
        }
        self.learnt.keep_legacy_dn(&address, found.clone());
        found
    }

    /// [`Client::ask_autodiscover`], at the Exchange server's own Autodiscover only when `own`.
    /// The account's credentials never go beyond its own domain (see [`autodiscover_targets`]).
    fn ask_autodiscover_at(&self, address: &str, own: bool) -> Result<String> {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><Autodiscover xmlns=\"http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006\">\
             <Request><EMailAddress>{}</EMailAddress><AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema></Request></Autodiscover>",
            esc(address)
        );
        let urls = autodiscover_targets(&self.url, &self.email, address, own, *self.scheme.borrow() == Scheme::Bearer);
        let mut last = NetError::No("Autodiscover didn't answer".into());
        for (i, url) in urls.iter().enumerate() {
            let c = match Client::new(url, &self.user, "", &self.email) {
                Ok(c) => {
                    // The password goes along sealed, never opened for it.
                    let mut c = Client { password: self.password.clone(), ..c }.with_agent(self.user_agent.as_deref());
                    c = c.answering(patience(urls.get(i + 1..).unwrap_or_default(), any_address));
                    // A bearer session's own Autodiscover carries the same token, sealed too.
                    if *self.scheme.borrow() == Scheme::Bearer
                        && let Some(t) = self.bearer.borrow().clone()
                    {
                        *c.bearer.borrow_mut() = Some(t);
                        *c.scheme.borrow_mut() = Scheme::Bearer;
                    }
                    // The account's Kerberos settings go along, with the same rules as the
                    // requests' client (a « Kerberos only » account sends nothing to a server
                    // that offers no Negotiate).
                    if let Some(k) = self.kerberos.as_ref() {
                        c = c.with_kerberos(k);
                    }
                    c
                }
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            match c.post_try(&body, i + 1, urls.len()) {
                Ok(resp) if resp.ok() => return Ok(String::from_utf8_lossy(&resp.body).into_owned()),
                Ok(resp) => last = NetError::Protocol(format!("Autodiscover answered HTTP {}", resp.status)),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// The account's public folder hierarchy mailbox, from Autodiscover (asked once it answered):
    /// where listing public folders is routed on Exchange 2013 and later.
    pub(crate) fn public_hierarchy_mailbox(&self) -> Option<String> {
        if let Some(known) = self.pf_hierarchy.borrow().clone() {
            return known;
        }
        // Not kept while Autodiscover doesn't answer: asked again with it.
        let found = autodiscover_public(&self.discovery()?);
        *self.pf_hierarchy.borrow_mut() = Some(found.clone());
        found
    }

    /// Run `f` with every request routed to a public folder mailbox.
    pub(crate) fn routed_to<T>(&self, mailbox: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let before = self.route.replace(Some(mailbox.to_string()));
        let r = f();
        *self.route.borrow_mut() = before;
        r
    }

    /// The address of the public folder mailbox with this GUID, from Autodiscover (asked at
    /// the Exchange server's own Autodiscover first, then the domain's), kept once found.
    pub(crate) fn public_folder_mailbox(&self, guid: &str) -> Result<String> {
        if let Some(m) = self.pf_mailboxes.borrow().get(guid) {
            return Ok(m.clone());
        }
        let domain = self.email.rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase()).unwrap_or_default();
        if domain.is_empty() {
            return Err(NetError::No("no domain to ask about public folders".into()));
        }
        let answer = self.ask_autodiscover(&format!("{guid}@{domain}"))?;
        let found = autodiscover_smtp(&answer).ok_or_else(|| NetError::No("Autodiscover didn't find the public folder mailbox".into()))?;
        self.pf_mailboxes.borrow_mut().insert(guid.to_string(), found.clone());
        Ok(found)
    }
}
