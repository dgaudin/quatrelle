// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! EWS: the mailbox (its folders, their messages, sending, automatic replies).

use super::*;

/// Which of a folder's messages [`Client::newest_where`] lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Only {
    All,
    Categorized,
    Completed,
    Replied,
    /// Flagged (`PidTagFlagStatus` 2): the follow-ups Outlook set, read once ([`Client::follow_ups`]).
    FollowUps,
    /// What may be more than mail, or was replied to all ([`Client::kinds`]).
    Kinds,
}

/// The folders Exchange makes itself at the top of a mailbox, by name: some servers don't mark
/// them hidden.
pub(super) const SYSTEM_FOLDERS: [&str; 5] = ["Working Set", "Yammer Root", "PersonMetadata", "ExternalContacts", "Social Activity Notifications"];

/// A folder's own archive and retention policy tags (each the server's id).
type OwnTags = (Option<String>, Option<String>);

/// A folder of a `FindFolder` page, with its archive and retention tags of its own; `None` for
/// one Exchange hides, one that isn't the user's mail, or one with no id (`root`: the id of the
/// mailbox's own top folder, whose system folders by name are left out; `skip`: folders not to
/// list). The role is added by the caller, which knows the distinguished folders. For the fuzz
/// target too.
pub(super) fn folder_of(f: &El, root: Option<&str>, skip: &[String]) -> Option<(Mailbox, OwnTags)> {
    let id = f.child("FolderId").and_then(|i| i.attr("Id")).filter(|id| !id.trim().is_empty()).map(str::to_string)?;
    let class = f.text_of("FolderClass").unwrap_or("");
    // Exchange's own hidden folders aren't the user's mail: Outlook doesn't show them, and some
    // take long to read.
    let hidden = is_hidden(f);
    let top = f.child("ParentFolderId").and_then(|p| p.attr("Id")).is_some_and(|p| Some(p) == root);
    if hidden || (top && f.text_of("DisplayName").is_some_and(|n| SYSTEM_FOLDERS.contains(&n.trim()))) {
        return None;
    }
    if !(class.is_empty() || class == "IPF.Note" || class.starts_with("IPF.Note.")) || skip.contains(&id) {
        return None;
    }
    let parent = f.child("ParentFolderId").and_then(|p| p.attr("Id")).map(str::to_string).filter(|p| Some(p.as_str()) != root);
    let count = |k: &str| f.text_of(k).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
    let own = (shared::own_tag(f, quatrelle_model::PolicyKind::Archive), shared::own_tag(f, quatrelle_model::PolicyKind::Retention));
    Some((
        Mailbox {
            name: f.text_of("DisplayName").unwrap_or_default().chars().take(255).collect(),
            parent,
            role: FolderRole::Other,
            total: count("TotalCount"),
            unread: count("UnreadCount"),
            id,
        },
        own,
    ))
}

/// What a `FindFolder` answer's first page says: its folders, and whether it was the last page
/// (`root`: the id of the mailbox's own top folder, as the session reads it). For the fuzz target.
#[doc(hidden)]
pub fn mailboxes_listed(doc: &El, root: Option<&str>) -> (Vec<Mailbox>, bool) {
    let mut out = Vec::new();
    let found = messages(doc);
    let Some(m) = found.iter().find(|m| m.find("Folders").is_some()).copied() else { return (out, true) };
    let Some(rf) = m.child("RootFolder") else { return (out, true) };
    for f in rf.folders() {
        if out.len() >= MAX_FOLDERS {
            break;
        }
        if let Some((mailbox, _)) = folder_of(f, root, &[]) {
            out.push(mailbox);
        }
    }
    let last = rf.attr("IncludesLastItemInRange").is_none_or(|v| v == "true");
    (out, last)
}

/// The changes a `SyncFolderItems` answer lists, the state to ask from next and whether that was
/// all of them, read as hostile XML. For the fuzz target.
#[doc(hidden)]
pub fn changes_listed(doc: &El) -> Result<(Vec<Change>, String, bool)> {
    let found = messages(doc);
    let m = found.iter().find(|m| m.text_of("SyncState").is_some()).copied().ok_or_else(|| NetError::Protocol("no SyncFolderItems answer".into()))?;
    changes_of(m)
}

/// The ids and marks of the items a `FindItem` answer lists, and whether the last page was in.
/// For the fuzz target.
#[doc(hidden)]
pub fn items_listed(doc: &El) -> (Vec<(String, Flags)>, bool) {
    let mut out = Vec::new();
    let mut last = true;
    for m in messages(doc) {
        last &= m.find("RootFolder").and_then(|r| r.attr("IncludesLastItemInRange")) != Some("false");
        if let Some(items) = m.find("Items") {
            out.extend(items_of(items));
        }
    }
    (out, last)
}

/// What a `SyncFolderItems` response message lists: its changes, the state to ask from next and
/// whether that was all of them. Read as hostile XML; no sync state is an error, not a half read.
pub(super) fn changes_of(m: &El) -> Result<(Vec<Change>, String, bool)> {
    let next = m
        .text_of("SyncState")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| NetError::No("no sync state in the answer".into()))?;
    let last = m.text_of("IncludesLastItemInRange").is_none_or(|v| v.trim() == "true");
    let id_of = |el: &El| el.find("ItemId").and_then(|i| i.attr("Id")).map(str::to_string);
    let mut out = Vec::new();
    for ch in m.child("Changes").map(|c| c.kids.as_slice()).unwrap_or_default() {
        // A creation or an update carries the item (a message, a meeting request…).
        let item = || ch.kids.iter().find(|k| k.child("ItemId").is_some());
        match ch.name.as_str() {
            "Create" => {
                if let Some(it) = item()
                    && let Some(id) = id_of(it)
                {
                    out.push(Change::Created(id, flags(it)));
                }
            }
            "Update" => {
                if let Some(it) = item()
                    && let Some(id) = id_of(it)
                {
                    out.push(Change::Updated(id, flags(it)));
                }
            }
            "Delete" => {
                if let Some(id) = id_of(ch) {
                    out.push(Change::Deleted(id));
                }
            }
            "ReadFlagChange" => {
                if let Some(id) = id_of(ch) {
                    out.push(Change::Read(id, ch.text_of("IsRead").is_some_and(|v| v.trim() == "true")));
                }
            }
            _ => {}
        }
    }
    Ok((out, next, last))
}

/// The items a `FindItem` answer lists: each one's id and marks, those without an id left out.
pub(super) fn items_of(items: &El) -> Vec<(String, Flags)> {
    items.kids.iter().filter_map(id_and_flags).collect()
}

/// An item's id and marks (none without an id).
fn id_and_flags(it: &El) -> Option<(String, Flags)> {
    Some((it.child("ItemId")?.attr("Id")?.to_string(), flags(it)))
}

impl Client {
    /// The account's mail folders, with their roles and counts, and what of them couldn't be
    /// listed this time (a shared mailbox, the public folders, the online archive): the account's
    /// own folders list whole, or the listing fails.
    pub fn mailboxes(&self) -> Result<(Vec<Mailbox>, Missed)> {
        // An Autodiscover that didn't answer is asked again, once for this listing.
        self.forget_failed_discovery();
        let mut missed = Missed::default();
        // The Outbox too, where a message sent with Delay Delivery waits for its time on the
        // server, as Outlook lists it (a shared mailbox's stays out: `shared.rs`).
        let roles: Vec<(&str, FolderRole)> = SPECIAL.iter().copied().chain([("outbox", FolderRole::Outbox)]).collect();
        let hidden = ["msgfolderroot", "conversationhistory", "syncissues"];
        let ids: String = roles.iter().map(|(n, _)| *n).chain(hidden).map(|n| distinguished(n, None)).collect();
        let doc = self.call(&format!(
            "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{ids}</m:FolderIds></m:GetFolder>"
        ))?;
        // One answer per asked-for folder, in order; missing ones are errors.
        let found: Vec<Option<String>> = messages(&doc)
            .iter()
            .map(|m| if m.attr("ResponseClass") == Some("Error") { None } else { m.find("FolderId").and_then(|f| f.attr("Id")).map(str::to_string) })
            .collect();
        let role_of: HashMap<String, FolderRole> = roles.iter().zip(&found).filter_map(|((_, r), id)| Some((id.clone()?, *r))).collect();
        let root = found.get(roles.len()).cloned().flatten();
        let skip: Vec<String> = found.iter().skip(roles.len() + 1).flatten().cloned().collect();

        let mut out: Vec<Mailbox> = Vec::new();
        let mut offset = 0;
        // Each folder's archive and retention tags come with its counts, from a server that
        // offers tags (the others don't know the fields).
        let tag =
            if self.folder_tags_asked() { "<t:FieldURI FieldURI=\"folder:ArchiveTag\"/><t:FieldURI FieldURI=\"folder:PolicyTag\"/>" } else { "" };
        self.folder_tags.borrow_mut().clear();
        loop {
            let doc = self.call(&format!(
                "<m:FindFolder Traversal=\"Deep\"><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
                 <t:FieldURI FieldURI=\"folder:DisplayName\"/><t:FieldURI FieldURI=\"folder:ParentFolderId\"/>\
                 <t:FieldURI FieldURI=\"folder:TotalCount\"/><t:FieldURI FieldURI=\"folder:UnreadCount\"/>\
                 <t:FieldURI FieldURI=\"folder:FolderClass\"/>{tag}{HIDDEN}\
                 </t:AdditionalProperties></m:FolderShape>\
                 <m:IndexedPageFolderView MaxEntriesReturned=\"500\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>\
                 <m:ParentFolderIds>{}</m:ParentFolderIds></m:FindFolder>",
                distinguished("msgfolderroot", None)
            ))?;
            let Some(m) = messages(&doc).first().map(|m| (*m).clone()) else { break };
            check_message(&m)?;
            let Some(rf) = m.child("RootFolder") else { break };
            let folders = rf.folders();
            let n = folders.len();
            for f in folders {
                if out.len() >= MAX_FOLDERS {
                    break;
                }
                let Some((mut mailbox, own)) = folder_of(f, root.as_deref(), &skip) else { continue };
                mailbox.role = role_of.get(&mailbox.id).copied().unwrap_or(FolderRole::Other);
                if own.0.is_some() || own.1.is_some() {
                    self.folder_tags.borrow_mut().insert(mailbox.id.clone(), own);
                }
                out.push(mailbox);
            }
            let last = rf.attr("IncludesLastItemInRange").is_none_or(|v| v == "true");
            offset += n;
            if last || n == 0 || out.len() >= MAX_FOLDERS {
                break;
            }
        }
        keep_rooted(&mut out);
        // Exchange's public folders, under a folder of their own (a server without them, or
        // one that won't show them, just has none).
        match self.public_folders() {
            // A folder whose own didn't list whole: what was under it may be there still.
            Ok((pf, under)) if !pf.is_empty() => {
                missed.public = under;
                out.extend(pf);
            }
            // None listed (refused, empty, or the mailbox holding their list couldn't be asked
            // for): whatever was under them may be there still.
            Ok(_) => missed.public = PublicMissed::All,
            Err(e) => {
                missed.public = PublicMissed::All;
                log::info!("no public folders: {e}");
            }
        }
        // Shared mailboxes, each under a folder of its own (named so it can't be taken for one
        // of the account's folders).
        let mut open = Vec::new();
        self.shared_roles.borrow_mut().clear();
        self.shared_unread.borrow_mut().clear();
        let (boxes, untold) = self.shared_mailboxes_told();
        missed.shared_unknown = untold;
        // One added by hand that won't open is said, with why; one the server maps to the
        // account by itself wasn't asked for.
        let mut refused = Vec::new();
        let added = |address: &str| self.shared_added.borrow().addresses.iter().any(|a| a.eq_ignore_ascii_case(address));
        for sm in boxes {
            let taken = |n: &str| out.iter().any(|m| m.parent.is_none() && m.name.eq_ignore_ascii_case(n));
            let top = if taken(&sm.name) { format!("{} ({})", sm.name, sm.address) } else { sm.name.clone() };
            let listed = self.shared_folders(&sm, &top);
            // Refused, cut, or nothing under the folder named for it: its folders didn't list.
            // Nothing of it came back is what a mailbox without Full Access to it gives.
            if !listed.as_ref().is_ok_and(|f| f.len() > 1) {
                missed.shared.push(sm.address.clone());
                if added(&sm.address) {
                    refused.push((sm.address.clone(), listed.as_ref().map_or_else(|u| u.why, |_| SharedRefusal::NoAccess)));
                }
            }
            match listed {
                Ok(f) if !f.is_empty() => {
                    log::info!("shared mailbox {}: {} folders", sm.address, f.len().saturating_sub(1));
                    open.push(sm.address.clone());
                    out.extend(f);
                }
                Ok(_) => log::info!("shared mailbox {}: no folders", sm.address),
                Err(u) => log::warn!("shared mailbox {}: {}", sm.address, quatrelle_model::job::refusal_for_log(&u.error.to_string())),
            }
        }
        *self.shared_refused.borrow_mut() = refused;
        // The online archive, under a folder of its own after all the rest (named so it can't be
        // taken for a folder or a shared mailbox of the account). One that refuses, or whose
        // server is down, is passed over: the account's own folders are listed all the same.
        *self.archive.borrow_mut() = Default::default();
        // Autodiscover didn't answer: whether the account has an archive can't be told.
        if self.discovery().is_none() {
            missed.archive = true;
        }
        if let Some((name, address)) = self.online_archive() {
            let taken = out.iter().any(|m| m.parent.is_none() && m.name.eq_ignore_ascii_case(&name));
            let top = if taken { format!("{name} ({})", address.as_deref().unwrap_or(&self.email)) } else { name };
            let listed = self.archive_folders(&top);
            // Refused, or nothing under the folder named for it.
            if !listed.as_ref().is_ok_and(|f| f.len() > 1) {
                missed.archive = true;
            }
            match listed {
                Ok(f) if !f.is_empty() => {
                    log::info!("online archive: {} folders", f.len().saturating_sub(1));
                    // What isn't found in the account's own mailbox is asked for there too.
                    open.extend(address.filter(|a| a.contains('@') && !open.iter().any(|o| o.eq_ignore_ascii_case(a))));
                    out.extend(f);
                }
                Ok(_) => log::info!("online archive: no folders"),
                Err(e) => log::warn!("online archive: {e}"),
            }
        }
        *self.shared_open.borrow_mut() = open;
        Ok((out, missed))
    }

    /// A folder's (total, unread).
    /// A folder's counts, and when anything in it last changed (`PR_LOCAL_COMMIT_TIME_MAX`,
    /// empty when the server doesn't say): `(total, unread, stamp)`.
    pub(super) fn counts(&self, folder: &str) -> Result<(u32, u32, String)> {
        let m = self.call_one(&format!(
            "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
             <t:FieldURI FieldURI=\"folder:TotalCount\"/><t:FieldURI FieldURI=\"folder:UnreadCount\"/>\
             <t:ExtendedFieldURI PropertyTag=\"0x670A\" PropertyType=\"SystemTime\"/></t:AdditionalProperties></m:FolderShape>\
             <m:FolderIds><t:FolderId Id=\"{}\"/></m:FolderIds></m:GetFolder>",
            esc(folder)
        ))?;
        let f = m.folders().into_iter().next();
        let count = |k: &str| f.and_then(|f| f.text_of(k)).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
        let stamp = f.and_then(|f| extended_text(f, "0x670A")).map(|v| v.trim().to_string()).unwrap_or_default();
        Ok((count("TotalCount"), count("UnreadCount"), stamp))
    }

    /// The newest `limit` messages' ids and flags, a page of up to a thousand at a time (EWS
    /// pages by offset; it says when the last page is in); with `since`, only those received
    /// since then (Unix seconds), as Outlook keeps mail offline in Cached Exchange Mode.
    pub(super) fn newest(&self, folder: &str, limit: usize, since: Option<i64>) -> Result<Vec<(String, Flags)>> {
        self.newest_where(folder, limit, since, Only::All, 1000, id_and_flags)
    }

    /// [`Client::newest`], those carrying categories only (what Outlook put on them).
    pub(super) fn categorized(&self, folder: &str, limit: usize, since: Option<i64>) -> Result<Vec<(String, Flags)>> {
        self.newest_where(folder, limit, since, Only::Categorized, 1000, id_and_flags)
    }

    /// [`Client::newest`], the follow-ups marked complete only (`PidTagFlagStatus` 1), a page of
    /// `page` at a time.
    pub(super) fn completed(&self, folder: &str, limit: usize, since: Option<i64>, page: usize) -> Result<Vec<(String, Flags)>> {
        self.newest_where(folder, limit, since, Only::Completed, page, id_and_flags)
    }

    /// [`Client::newest`], those replied to or forwarded only (`PidTagLastVerbExecuted` from 102
    /// to 104: a reply, to all, a forward), a page of `page` at a time.
    pub(super) fn replied(&self, folder: &str, limit: usize, since: Option<i64>, page: usize) -> Result<Vec<(String, Flags)>> {
        self.newest_where(folder, limit, since, Only::Replied, page, id_and_flags)
    }

    /// [`Client::newest`], the flagged ones only (`PidTagFlagStatus` 2), with their follow-up
    /// dates and reminder read: the pass that reads what Outlook flagged before they were read
    /// here, a page of `page` at a time.
    pub(super) fn follow_ups(&self, folder: &str, limit: usize, since: Option<i64>, page: usize) -> Result<Vec<(String, Flags)>> {
        self.newest_where(folder, limit, since, Only::FollowUps, page, id_and_flags)
    }

    /// [`Client::newest`], `only` those, each read by `read` (one it reads nothing of is left out).
    pub(super) fn newest_where<T>(
        &self,
        folder: &str,
        limit: usize,
        since: Option<i64>,
        only: Only,
        page_max: usize,
        read: impl Fn(&El) -> Option<T>,
    ) -> Result<Vec<T>> {
        let limit = limit.clamp(1, MAX_KEPT);
        let page_max = page_max.clamp(1, 1000);
        let mut conditions = String::new();
        match only {
            Only::All => {}
            Only::Categorized => conditions.push_str("<t:Exists><t:FieldURI FieldURI=\"item:Categories\"/></t:Exists>"),
            Only::Completed => conditions.push_str(
                "<t:IsEqualTo><t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/>\
                 <t:FieldURIOrConstant><t:Constant Value=\"1\"/></t:FieldURIOrConstant></t:IsEqualTo>",
            ),
            Only::FollowUps => conditions.push_str(
                "<t:IsEqualTo><t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/>\
                 <t:FieldURIOrConstant><t:Constant Value=\"2\"/></t:FieldURIOrConstant></t:IsEqualTo>",
            ),
            Only::Replied => conditions.push_str(&format!(
                "<t:IsGreaterThanOrEqualTo><t:ExtendedFieldURI PropertyTag=\"0x1081\" PropertyType=\"Integer\"/>\
                 <t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsGreaterThanOrEqualTo>\
                 <t:IsLessThanOrEqualTo><t:ExtendedFieldURI PropertyTag=\"0x1081\" PropertyType=\"Integer\"/>\
                 <t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsLessThanOrEqualTo>",
                super::VERB_REPLY,
                super::VERB_FORWARD
            )),
            Only::Kinds => conditions.push_str(&super::marks::kinds_condition()),
        }
        if let Some(t) = since {
            conditions.push_str(&format!(
                "<t:IsGreaterThanOrEqualTo><t:FieldURI FieldURI=\"item:DateTimeReceived\"/><t:FieldURIOrConstant><t:Constant Value=\"{}\"/></t:FieldURIOrConstant></t:IsGreaterThanOrEqualTo>",
                crate::ews_pim::utc(t)
            ));
        }
        // One condition alone, two or more under an `And` (a range is two).
        let restriction = match (only, since.is_some()) {
            (Only::All, false) => String::new(),
            (Only::Categorized | Only::Completed | Only::FollowUps | Only::Kinds, false) | (Only::All, true) => {
                format!("<m:Restriction>{conditions}</m:Restriction>")
            }
            _ => format!("<m:Restriction><t:And>{conditions}</t:And></m:Restriction>"),
        };
        // What a message is, for the pass that reads it alone.
        let kind = if matches!(only, Only::Kinds) { KIND_FIELDS } else { "" };
        let mut out: Vec<T> = Vec::new();
        while out.len() < limit {
            let page = (limit - out.len()).min(page_max);
            let m = self.call_one(&format!(
                "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{FLAG_FIELDS}{kind}</t:AdditionalProperties></m:ItemShape>\
                 <m:IndexedPageItemView MaxEntriesReturned=\"{}\" Offset=\"{}\" BasePoint=\"Beginning\"/>{restriction}\
                 <m:SortOrder><t:FieldOrder Order=\"Descending\"><t:FieldURI FieldURI=\"item:DateTimeReceived\"/></t:FieldOrder></m:SortOrder>\
                 <m:ParentFolderIds><t:FolderId Id=\"{}\"/></m:ParentFolderIds></m:FindItem>",
                page,
                out.len(),
                esc(folder)
            ))?;
            let last = m.find("RootFolder").and_then(|r| r.attr("IncludesLastItemInRange")) != Some("false");
            let Some(items) = m.find("Items") else { break };
            let got: Vec<T> = items.kids.iter().filter_map(&read).collect();
            let n = got.len();
            out.extend(got);
            if last || n == 0 || n < page {
                break;
            }
        }
        Ok(out)
    }

    /// Of these messages, those still in a folder, with their flags.
    pub(crate) fn still_in(&self, folder: &str, ids: &[String]) -> Result<Vec<(String, Flags)>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(BATCH) {
            let list: String = chunk.iter().map(|id| format!("<t:ItemId Id=\"{}\"/>", esc(id))).collect();
            let doc = self.call(&format!(
                "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{FLAG_FIELDS}\
                 <t:FieldURI FieldURI=\"item:ParentFolderId\"/></t:AdditionalProperties></m:ItemShape><m:ItemIds>{list}</m:ItemIds></m:GetItem>"
            ))?;
            for m in messages(&doc).into_iter().filter(|m| m.attr("ResponseClass") != Some("Error")) {
                for it in m.child("Items").map(|i| i.kids.as_slice()).unwrap_or_default() {
                    let Some(id) = it.child("ItemId").and_then(|i| i.attr("Id")) else { continue };
                    if it.child("ParentFolderId").and_then(|p| p.attr("Id")).is_none_or(|p| p == folder) {
                        out.push((id.to_string(), flags(it)));
                    }
                }
            }
        }
        Ok(out)
    }

    /// What changed in a folder since `state` (`SyncFolderItems`; empty: from nothing, every
    /// message a creation), a page of up to [`CHANGES_PAGE`]: the changes, the state to ask from
    /// next, and whether that was all of them.
    pub(super) fn changes_since(&self, folder: &str, state: &str) -> Result<(Vec<Change>, String, bool)> {
        let since = if state.is_empty() { String::new() } else { format!("<m:SyncState>{}</m:SyncState>", esc(state)) };
        let m = self.call_one(&format!(
            "<m:SyncFolderItems><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{FLAG_FIELDS}</t:AdditionalProperties></m:ItemShape>\
             <m:SyncFolderId><t:FolderId Id=\"{}\"/></m:SyncFolderId>{since}<m:MaxChangesReturned>{CHANGES_PAGE}</m:MaxChangesReturned>\
             <m:SyncScope>NormalItems</m:SyncScope></m:SyncFolderItems>",
            esc(folder)
        ))?;
        changes_of(&m)
    }

    /// Messages' details, for the list.
    pub(super) fn headers(&self, ids: &[String]) -> Result<Vec<El>> {
        let mut out = Vec::new();
        for chunk in ids.chunks(BATCH) {
            for m in messages(&self.with_previews(|preview| self.ask_headers(chunk, preview))?) {
                if m.attr("ResponseClass") == Some("Error") {
                    continue;
                }
                if let Some(items) = m.child("Items") {
                    out.extend(items.kids.iter().cloned());
                }
            }
        }
        Ok(out)
    }

    /// One `GetItem` of messages' details, with one more field (`preview`) or none.
    fn ask_headers(&self, ids: &[String], preview: &str) -> Result<El> {
        let list: String = ids.iter().map(|id| format!("<t:ItemId Id=\"{}\"/>", esc(id))).collect();
        self.call(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{HEADER_FIELDS}{FLAG_FIELDS}{preview}</t:AdditionalProperties></m:ItemShape>\
             <m:ItemIds>{list}</m:ItemIds></m:GetItem>"
        ))
    }

    /// [`Client::headers`], each message with its own answer: its details, none for one the server
    /// says it no longer has (`ErrorItemNotFound`), or why it didn't say. An answer that isn't one
    /// for each asked says nothing of those it doesn't name.
    pub(super) fn headers_each(&self, ids: &[String]) -> Result<Vec<Result<Option<El>>>> {
        let unsaid = || NetError::Later(crate::jmap::UNSAID.into());
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH) {
            let doc = self.ask_headers(chunk, "")?;
            let answers = messages(&doc);
            let item = |m: &El| m.child("Items").and_then(|i| i.kids.first()).cloned();
            if answers.len() != chunk.len() {
                let items: Vec<El> = answers.iter().filter_map(|m| item(m)).collect();
                let named = |it: &&El, id: &String| it.child("ItemId").and_then(|i| i.attr("Id")) == Some(id.as_str());
                out.extend(chunk.iter().map(|id| items.iter().find(|it| named(it, id)).cloned().map(Some).ok_or_else(unsaid)));
                continue;
            }
            out.extend(answers.iter().map(|m| {
                let failed = m.attr("ResponseClass") == Some("Error");
                match m.text_of("ResponseCode").map(str::trim) {
                    Some("ErrorItemNotFound") if failed => Ok(None),
                    // Its own trouble, that passes.
                    Some("ErrorInternalServerError") if failed => Err(unsaid()),
                    _ => check_message(m).and_then(|()| item(m).map(Some).ok_or_else(unsaid)),
                }
            }));
        }
        Ok(out)
    }

    /// A message's MIME source.
    /// Several messages' sources in one request, each with its own answer (one the server won't
    /// give fails alone), in the order asked.
    pub(super) fn download_many(&self, ids: &[String]) -> Result<Vec<Result<Vec<u8>>>> {
        let list: String = ids.iter().map(|id| format!("<t:ItemId Id=\"{}\"/>", esc(id))).collect();
        let doc = self.call(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:IncludeMimeContent>true</t:IncludeMimeContent></m:ItemShape>\
             <m:ItemIds>{list}</m:ItemIds></m:GetItem>"
        ))?;
        let answers = messages(&doc);
        if answers.len() != ids.len() {
            return Err(NetError::Protocol(format!("{} answers for {} messages", answers.len(), ids.len())));
        }
        Ok(answers
            .into_iter()
            .map(|m| {
                check_message(m)?;
                let mime = m.find("MimeContent").ok_or_else(|| NetError::Protocol("the message has no source".into()))?;
                unb64(&mime.text).ok_or_else(|| NetError::Protocol("a damaged message source".into()))
            })
            .collect())
    }

    pub fn download(&self, id: &str) -> Result<Vec<u8>> {
        let m = self.call_one(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:IncludeMimeContent>true</t:IncludeMimeContent></m:ItemShape>\
             <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
            esc(id)
        ))?;
        let mime = m.find("MimeContent").ok_or_else(|| NetError::Protocol("the message has no source".into()))?;
        unb64(&mime.text).ok_or_else(|| NetError::Protocol("a damaged message source".into()))
    }

    /// Store a MIME message in a folder (as a draft when it's one); its id.
    pub fn create(&self, raw: &[u8], folder: &str, draft: bool) -> Result<String> {
        let flags = if draft {
            "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x0E07\" PropertyType=\"Integer\"/><t:Value>8</t:Value></t:ExtendedProperty>"
        } else {
            ""
        };
        let m = self.call_one(&format!(
            "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:FolderId Id=\"{}\"/></m:SavedItemFolderId>\
             <m:Items><t:Message><t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent>{flags}</t:Message></m:Items></m:CreateItem>",
            esc(folder),
            b64(raw)
        ))?;
        Ok(m.find("ItemId").and_then(|i| i.attr("Id")).unwrap_or_default().to_string())
    }

    /// Store a MIME message in a folder as mail received and read (not a draft).
    pub fn create_received(&self, raw: &[u8], folder: &str) -> Result<String> {
        let m = self.call_one(&format!(
            "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:FolderId Id=\"{}\"/></m:SavedItemFolderId>\
             <m:Items><t:Message><t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent><t:ExtendedProperty>\
             <t:ExtendedFieldURI PropertyTag=\"0x0E07\" PropertyType=\"Integer\"/><t:Value>1</t:Value></t:ExtendedProperty></t:Message></m:Items></m:CreateItem>",
            esc(folder),
            b64(raw)
        ))?;
        Ok(m.find("ItemId").and_then(|i| i.attr("Id")).unwrap_or_default().to_string())
    }

    /// Answer a message's voting buttons with `choice`: a reply to it (so it stays in the
    /// conversation), its subject the choice's, carrying the choice (`PidLidVerbResponse`) for the
    /// sender's mail client to count; sent, with a copy in Sent Items.
    pub fn vote(&self, id: &str, choice: &str, subject: &str) -> Result<()> {
        let item = |m: &El| {
            let i = m.find("ItemId");
            let id = i.and_then(|i| i.attr("Id")).unwrap_or_default().to_string();
            let ck = i.and_then(|i| i.attr("ChangeKey")).filter(|c| !c.is_empty()).map(|c| format!(" ChangeKey=\"{}\"", esc(c))).unwrap_or_default();
            (id, ck)
        };
        let original = self.call_one(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
            esc(id)
        ))?;
        let (oid, ock) = item(&original);
        let reply = self.call_one(&format!(
            "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:DistinguishedFolderId Id=\"drafts\"/></m:SavedItemFolderId>\
             <m:Items><t:ReplyToItem><t:ReferenceItemId Id=\"{}\"{ock}/></t:ReplyToItem></m:Items></m:CreateItem>",
            esc(&oid)
        ))?;
        let (rid, rck) = item(&reply);
        if rid.is_empty() {
            return Err(NetError::Protocol("Exchange didn't make the reply".into()));
        }
        let field =
            format!("<t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"{}\" PropertyType=\"String\"/>", voting::VERB_RESPONSE);
        let updated = self.call_one(&format!(
            "<m:UpdateItem MessageDisposition=\"SaveOnly\" ConflictResolution=\"AlwaysOverwrite\"><m:ItemChanges><t:ItemChange>\
             <t:ItemId Id=\"{}\"{rck}/><t:Updates>\
             <t:SetItemField><t:FieldURI FieldURI=\"item:Subject\"/><t:Message><t:Subject>{}</t:Subject></t:Message></t:SetItemField>\
             <t:SetItemField>{field}<t:Message><t:ExtendedProperty>{field}<t:Value>{}</t:Value></t:ExtendedProperty></t:Message></t:SetItemField>\
             </t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>",
            esc(&rid),
            esc(&voting::response_subject(choice, subject)),
            esc(choice)
        ))?;
        let (_, uck) = item(&updated);
        let ck = if uck.is_empty() { rck } else { uck };
        self.call_one(&format!(
            "<m:SendItem SaveItemToFolder=\"true\"><m:ItemIds><t:ItemId Id=\"{}\"{ck}/></m:ItemIds>\
             <m:SavedItemFolderId><t:DistinguishedFolderId Id=\"sentitems\"/></m:SavedItemFolderId></m:SendItem>",
            esc(&rid)
        ))
        .map(drop)
    }

    /// Send a MIME message, keeping a copy in Sent Items.
    ///
    /// `receipt`: Exchange is to report its delivery. Its copy goes to `copy`.
    pub fn send_mime(&self, raw: &[u8], receipt: bool, copy: CopyTo<'_>) -> Result<()> {
        let (raw, verbs, from) = self.outgoing(raw, receipt);
        let (disposition, folder) = match copy {
            CopyTo::SentItems => ("SendAndSaveCopy", "<t:DistinguishedFolderId Id=\"sentitems\"/>".to_string()),
            CopyTo::Folder(id) => ("SendAndSaveCopy", format!("<t:FolderId Id=\"{}\"/>", esc(id))),
            CopyTo::Nowhere => ("SendOnly", String::new()),
        };
        let folder = if folder.is_empty() { folder } else { format!("<m:SavedItemFolderId>{folder}</m:SavedItemFolderId>") };
        self.call_sending(&format!(
            "<m:CreateItem MessageDisposition=\"{disposition}\">{folder}\
             <m:Items><t:Message><t:MimeContent CharacterSet=\"UTF-8\">{}</t:MimeContent>{verbs}{from}</t:Message></m:Items></m:CreateItem>",
            b64(&raw)
        ))
        .map(drop)
    }

    /// A message's source as Exchange is to send it, and what goes with it: its voting buttons,
    /// as Exchange's verb stream ([MS-OXOMSG] PidLidVerbStream, which Outlook shows as buttons;
    /// the header that carried them here stays here), its sensitivity and expiry (Exchange's own
    /// fields, as its headers say them), whether its delivery is to be reported, and the address it's from when it isn't
    /// the account's (a shared mailbox, Outlook's Other E-mail Address): said to Exchange, which
    /// sends as it or on its behalf, as the account is allowed to, and files the copy in the
    /// account's own Sent Items, as Outlook leaves it. The verb stream is an `ExtendedProperty`,
    /// after `Sensitivity`; the receipt and `From` are fields after them, as the schema orders them.
    pub(super) fn outgoing(&self, raw: &[u8], receipt: bool) -> (Vec<u8>, String, String) {
        let (raw, choices) = mime::take_voting(raw);
        let verbs = if choices.is_empty() {
            String::new()
        } else {
            let names: Vec<&str> = choices.iter().map(String::as_str).collect();
            format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI DistinguishedPropertySetId=\"Common\" PropertyId=\"{}\" PropertyType=\"Binary\"/>\
                 <t:Value>{}</t:Value></t:ExtendedProperty>",
                voting::VERB_STREAM,
                b64(&voting::stream(&names))
            )
        };
        let (sensitivity, expires) = mime::written_properties(&raw);
        let sensitivity = if sensitivity.is_normal() { String::new() } else { format!("<t:Sensitivity>{}</t:Sensitivity>", sensitivity.exchange()) };
        let expiry = if expires == 0 {
            String::new()
        } else {
            format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{EXPIRY_TIME}\" PropertyType=\"SystemTime\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                crate::exchange::delayed::utc(expires)
            )
        };
        let verbs = format!("{sensitivity}{verbs}{expiry}");
        let receipt = if receipt { "<t:IsDeliveryReceiptRequested>true</t:IsDeliveryReceiptRequested>" } else { "" };
        let author = mime::summary_from_header(&raw, Default::default(), Default::default(), 0, 0).from;
        let from = if author.email.is_empty() || author.email.eq_ignore_ascii_case(&self.email) {
            String::new()
        } else {
            let name = if author.name.is_empty() { String::new() } else { format!("<t:Name>{}</t:Name>", esc(&author.name)) };
            format!("<t:From><t:Mailbox>{name}<t:EmailAddress>{}</t:EmailAddress></t:Mailbox></t:From>", esc(&author.email))
        };
        (raw, verbs, format!("{receipt}{from}"))
    }

    /// A request that sends a message, up once: on a connection opened for it (one kept may have
    /// been closed by the server meanwhile, which fails as an answer lost on the way does), and
    /// never again once it went out whole: with no answer of Exchange's, it may have gone
    /// (`Unconfirmed`).
    pub(super) fn call_sending(&self, body: &str) -> Result<El> {
        let m = self.call_sending_unchecked(body)?;
        check_message(&m)?;
        Ok(m)
    }

    /// [`Client::call_sending`], the server's response message as it came: a refusal's code is the
    /// caller's to read ([`Client::in_trouble`] says when a fault was none).
    pub(crate) fn call_sending_unchecked(&self, body: &str) -> Result<El> {
        *self.conn.borrow_mut() = None;
        self.once.set(true);
        let sent = self.call(body);
        self.once.set(false);
        let doc = sent.map_err(|e| if self.lost.get() { NetError::Unconfirmed(e.to_string()) } else { e })?;
        messages(&doc).first().map(|m| (*m).clone()).ok_or_else(|| NetError::Protocol("an empty answer".into()))
    }

    /// Whether the last request was answered by a SOAP fault that doesn't say whether it was done:
    /// the server's own trouble, not a refusal.
    pub(crate) fn in_trouble(&self) -> bool {
        self.troubled.get()
    }

    /// The automatic replies.
    pub fn vacation(&self) -> Result<quatrelle_model::job::Vacation> {
        self.oof().map(|(v, ..)| v)
    }

    /// The automatic replies, and their two messages as the server keeps them (HTML).
    fn oof(&self) -> Result<(quatrelle_model::job::Vacation, String, String)> {
        let doc = self.call(&format!(
            "<m:GetUserOofSettingsRequest><t:Mailbox><t:Address>{}</t:Address></t:Mailbox></m:GetUserOofSettingsRequest>",
            esc(&self.email)
        ))?;
        if let Some(rm) = doc.find("ResponseMessage") {
            check_message(rm)?;
        }
        let s = doc.find("OofSettings").ok_or_else(|| NetError::Protocol("no automatic reply settings".into()))?;
        let state = s.text_of("OofState").unwrap_or("Disabled");
        let scheduled = state == "Scheduled";
        // To the second, as Outlook schedules them (issue #330); the end is the moment after.
        let at = |name: &str| s.find(name).and_then(|e| jmap::utc_date(&e.text)).filter(|_| scheduled);
        let (start, end) = (at("StartTime"), at("EndTime"));
        let day = |t: i64| quatrelle_model::dates::day_string(t.div_euclid(86_400));
        let message = |which: &str| s.find(which).and_then(|r| r.child("Message")).map(|m| m.text.clone()).unwrap_or_default();
        let (inside, outside_html) = (message("InternalReply"), message("ExternalReply"));
        let (text, external) = (crate::exchange::reply_text(&inside), crate::exchange::reply_text(&outside_html));
        let outside = match s.text_of("ExternalAudience").unwrap_or("All") {
            "None" => "none",
            "Known" => "known",
            _ => "",
        };
        let v = quatrelle_model::job::Vacation {
            enabled: state != "Disabled",
            subject: String::new(),
            // Outside, the same unless it says something else (an empty one is the same).
            external: (!external.is_empty() && external != text).then_some(external),
            outside: outside.to_string(),
            text,
            from: start.map(day),
            until: end.map(|t| day(t.saturating_sub(1))),
            starts: start.map(quatrelle_model::dates::utc_stamp),
            ends: end.map(quatrelle_model::dates::utc_stamp),
            formatted: crate::exchange::reply_formatted(&inside) || crate::exchange::reply_formatted(&outside_html),
            html: crate::exchange::reply_formatted(&inside).then(|| inside.clone()),
            ..Default::default()
        };
        // The outside reply's HTML goes with its text, when it has one of its own and it's formatted.
        let v = quatrelle_model::job::Vacation {
            external_html: (v.external.is_some() && crate::exchange::reply_formatted(&outside_html)).then(|| outside_html.clone()),
            ..v
        };
        Ok((v, inside, outside_html))
    }

    pub fn set_vacation(&self, v: &quatrelle_model::job::Vacation) -> Result<()> {
        let bound = |exact: &Option<String>, day: &Option<String>, at: &str| {
            crate::exchange::reply_bound(exact.as_deref(), day.as_deref(), at).map(quatrelle_model::dates::utc_stamp)
        };
        let (start, end) = (bound(&v.starts, &v.from, "00:00:00"), bound(&v.ends, &v.until, "23:59:59"));
        let state = match (v.enabled, start.is_some() || end.is_some()) {
            (false, _) => "Disabled",
            (true, true) => "Scheduled",
            (true, false) => "Enabled",
        };
        let duration = format!(
            "<t:Duration><t:StartTime>{}</t:StartTime><t:EndTime>{}</t:EndTime></t:Duration>",
            start.unwrap_or_else(|| "2000-01-01T00:00:00Z".into()),
            end.unwrap_or_else(|| "2100-01-01T00:00:00Z".into())
        );
        // The messages as the server keeps them now: their formatting stays while their words do
        // (unread, nothing is written: they'd go as plain text). With no one outside answered and
        // no reply for outside given, the server's stays (inside's was written over it).
        let (_, inside, outside) = self.oof()?;
        // HTML, then escaped for the XML it goes in.
        let text = esc(&crate::exchange::reply_inside(v, &inside));
        let external = esc(&crate::exchange::reply_outside(v, &outside));
        let audience = match v.outside.as_str() {
            "none" => "None",
            "known" => "Known",
            _ => "All",
        };
        let doc = self.call(&format!(
            "<m:SetUserOofSettingsRequest><t:Mailbox><t:Address>{}</t:Address></t:Mailbox><t:UserOofSettings>\
             <t:OofState>{state}</t:OofState><t:ExternalAudience>{audience}</t:ExternalAudience>{duration}\
             <t:InternalReply><t:Message>{text}</t:Message></t:InternalReply><t:ExternalReply><t:Message>{external}</t:Message></t:ExternalReply>\
             </t:UserOofSettings></m:SetUserOofSettingsRequest>",
            esc(&self.email)
        ))?;
        match doc.find("ResponseMessage") {
            Some(rm) => check_message(rm),
            None => Ok(()),
        }
    }

    /// The picture the directory keeps for an address (`GetUserPhoto`, Exchange 2013 and later):
    /// its bytes and type. `No` when the mailbox has none, or the server predates it.
    pub fn user_photo(&self, email: &str) -> Result<(String, Vec<u8>)> {
        let asked =
            self.call(&format!("<m:GetUserPhoto><m:Email>{}</m:Email><m:SizeRequested>HR240x240</m:SizeRequested></m:GetUserPhoto>", esc(email)));
        match asked {
            Ok(doc) => photo_of(&doc),
            // Exchange says "no picture" (a shared mailbox's, often) with a bare HTTP 404: an
            // answer, not a broken connection (the account showed an error, and connected
            // again, at every start).
            Err(NetError::Protocol(m)) if m == requests::answered_http(404) => Err(NetError::No("no picture for this person".into())),
            Err(e) => Err(e),
        }
    }

    /// The files a contact item has as its picture (Outlook keeps a contact's photo as an
    /// attachment of the item, marked as the contact's picture), by their attachments' ids. A
    /// server that doesn't say which file is the picture (grommunio) still gives it the name
    /// Outlook gives it.
    pub(crate) fn contact_pictures(&self, id: &str) -> Result<Vec<String>> {
        let m = self.call_one(&format!(
            "<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape>\
             <t:AdditionalProperties><t:FieldURI FieldURI=\"item:Attachments\"/></t:AdditionalProperties></m:ItemShape>\
             <m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:GetItem>",
            esc(id)
        ))?;
        let is_picture = |f: &El| match f.text_of("IsContactPhoto") {
            Some(v) => v.trim() == "true",
            None => f.text_of("Name").and_then(|n| n.trim().get(..15)).is_some_and(|n| n.eq_ignore_ascii_case("ContactPicture.")),
        };
        let files = m.child("Items").and_then(|i| i.kids.first()).and_then(|i| i.child("Attachments"));
        Ok(files
            .iter()
            .flat_map(|l| l.children("FileAttachment"))
            .filter(|f| is_picture(f))
            .filter_map(|f| f.child("AttachmentId")?.attr("Id"))
            .filter(|a| !a.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// The picture a contact item carries: its bytes and type. `No` when the contact has none.
    pub fn contact_photo(&self, id: &str) -> Result<(String, Vec<u8>)> {
        let Some(att) = self.contact_pictures(id)?.into_iter().next() else { return Err(NetError::No("no picture for this person".into())) };
        let doc =
            self.call(&format!("<m:GetAttachment><m:AttachmentIds><t:AttachmentId Id=\"{}\"/></m:AttachmentIds></m:GetAttachment>", esc(&att)))?;
        let m = messages(&doc).first().copied().ok_or_else(|| NetError::Protocol("an empty answer".into()))?;
        check_message(m)?;
        // Inside the attachment, not directly under the response.
        let data = m.find("Content").map(|c| c.text.trim()).unwrap_or_default();
        if data.is_empty() {
            return Err(NetError::No("no picture for this person".into()));
        }
        let bytes = unb64(data).ok_or_else(|| NetError::Protocol("the picture isn't base64".into()))?;
        if bytes.is_empty() || bytes.len() > crate::MAX_PICTURE {
            return Err(NetError::No("no picture for this person".into()));
        }
        Ok((crate::picture_media(&bytes).to_string(), bytes))
    }
}
/// An item's list entry from its details (its marks, its header block, its received time), read
/// as hostile XML. For the fuzz target.
#[doc(hidden)]
pub fn summary_listed(it: &El) -> Summary {
    super::sync::item_summary(it, MessageKey::default())
}
