// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's folder operations: a folder asked for, the folders listed (the mailbox's
//! root, a public folder's, a shared mailbox's, the archive's, the whole tree in pages), and a
//! folder made, moved, copied, renamed, deleted or emptied; and what a test scripts on those lists.

use super::*;

/// What a test scripts on the lists of folders beyond the account's own — a shared mailbox's, the
/// public folders', the online archive's — and on what finds them (Autodiscover, the directory):
/// a list refused, answered with no folder, in pages, not answered.
#[derive(Clone, Debug, Default)]
pub struct ZoneScript {
    /// Shared mailboxes (by address) whose folders' list is refused (`ErrorAccessDenied`): their
    /// folders and items are answered still.
    pub refused: Vec<String>,
    /// Shared mailboxes (by address) whose folders' list comes back with none.
    pub emptied: Vec<String>,
    /// Shared mailboxes (by address) whose root is refused with this code (a store unavailable,
    /// or any code the client doesn't know).
    pub shared_codes: Vec<(String, String)>,
    /// A shared mailbox's folders come in pages of this many at most (as many as asked, without).
    pub shared_page: Option<usize>,
    /// Shared mailboxes (by address) whose list's pages after the first come back with no
    /// response message.
    pub unanswered_pages: Vec<String>,
    /// The public folders' root is refused (`ErrorAccessDenied`), routed or not.
    pub public_refused: bool,
    /// The public folders' root is answered with this error, its code and its text, routed or
    /// not: a server's own words (grommunio announces a public folder mailbox, then refuses its
    /// root as `E-3136: cannot access target folder`), or a passing one (a store unavailable).
    pub public_root_error: Option<(String, String)>,
    /// The public folders' root has no folder under it.
    pub public_emptied: bool,
    /// The online archive's list comes back with no folder (refused: `ArchiveBox::refused`).
    pub archive_emptied: bool,
    /// The next Autodiscover requests about the account fail (HTTP 500), this many.
    pub discoveries_failing: usize,
    /// The Autodiscover requests about the account seen, failed or answered.
    pub discoveries: usize,
    /// `ResolveNames` goes unanswered (HTTP 500).
    pub directory_silent: bool,
    /// A public folder's folders come in pages of this many at most (as many as asked, without).
    pub public_page: Option<usize>,
    /// Public folders (by id) whose folders' list answers its first page at every `Offset`,
    /// never saying it's the last.
    pub public_repeated: Vec<String>,
    /// Public folders (by id) whose folders' list ignores `Offset`: every page is the first, said
    /// to be the last where the one asked for would be.
    pub public_offset_ignored: Vec<String>,
    /// Public folders (by id) whose folders' list is refused from its page `n` on (1: the first).
    pub public_failing: Vec<(String, usize)>,
    /// Public folders (by id) whose folders' list never ends: each page brings folders never
    /// seen, and says more follow.
    pub public_endless: Vec<String>,
    /// The pages of public folders' folders asked for: the folder (by id), and the `Offset`.
    pub public_asked: Vec<(String, usize)>,
}

impl ZoneScript {
    /// An Autodiscover request about the account, counted: whether it fails.
    pub(in crate::fakes::fake_ews) fn discovery_fails(&mut self) -> bool {
        self.discoveries = self.discoveries.saturating_add(1);
        let fails = self.discoveries_failing > 0;
        self.discoveries_failing = self.discoveries_failing.saturating_sub(1);
        fails
    }
}

/// Whether `list` names this mailbox.
fn names(list: &[String], address: &str) -> bool {
    list.iter().any(|a| a.eq_ignore_ascii_case(address))
}

impl Data {
    /// The refusal of another mailbox's root asked for by its address (`msgfolderroot` with a
    /// `Mailbox`): the code scripted for a shared one ([`ZoneScript::shared_codes`]), or no such
    /// mailbox for an address the server has none for, in the dialect's code (Exchange's
    /// `ErrorNonExistentMailbox`, grommunio's `ErrorCannotFindUser`).
    fn mailbox_root_error(&self, f: &El) -> Option<String> {
        if f.name != "DistinguishedFolderId" || f.attr("Id") != Some("msgfolderroot") {
            return None;
        }
        let who = f.find("Mailbox").and_then(|m| m.text_of("EmailAddress"))?.trim().to_ascii_lowercase();
        if let Some((_, code)) = self.zones.shared_codes.iter().find(|(a, _)| a.eq_ignore_ascii_case(&who)) {
            return Some(code.clone());
        }
        let known = self.shared.iter().any(|b| b.address.eq_ignore_ascii_case(&who));
        (!known).then(|| if self.grommunio.cannot_find_user { "ErrorCannotFindUser" } else { "ErrorNonExistentMailbox" }.to_string())
    }

    /// A folder operation answered; `None` for any other, which `route` answers.
    pub(super) fn folder_route(&mut self, op: &El) -> Option<Vec<String>> {
        let ok = |inner: String| format!("<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>{inner}</m:R>");
        let err =
            |code: &str| format!("<m:R ResponseClass=\"Error\"><m:MessageText>{code}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>");
        // grommunio numbers its own words in the message text ("E-3167: …"); the response code
        // stays the one the client reads.
        let err_text = |code: &str, text: &str| {
            format!("<m:R ResponseClass=\"Error\"><m:MessageText>{text}</m:MessageText><m:ResponseCode>{code}</m:ResponseCode></m:R>")
        };
        let ids = |el: Option<&El>| -> Vec<String> {
            el.map(|e| e.kids.iter().filter_map(|k| k.attr("Id").map(str::to_string)).collect()).unwrap_or_default()
        };
        let mut out = Vec::new();
        match op.name.as_str() {
            "GetFolder" => {
                for f in op.child("FolderIds").map(|f| f.kids.clone()).unwrap_or_default() {
                    // Someone else's calendar: what this account may do there.
                    if let Some(who) = self.folder_id(&f).and_then(|id| id.strip_prefix("mailbox:").map(str::to_string)) {
                        let edit = self.editors.contains(&who) && !self.item_rights_only;
                        let asked = self.asked_version == "Exchange2013";
                        let private = self.sees_private.as_ref().filter(|_| asked).map(|s| s.contains(&who));
                        let private = private.map(|p| format!("<t:ViewPrivateItems>{p}</t:ViewPrivateItems>")).unwrap_or_default();
                        out.push(ok(format!(
                            "<m:Folders><t:CalendarFolder><t:FolderId Id=\"mailbox:{who}\"/><t:EffectiveRights><t:CreateAssociated>false</t:CreateAssociated>\
                             <t:CreateContents>{edit}</t:CreateContents><t:CreateHierarchy>false</t:CreateHierarchy><t:Delete>{edit}</t:Delete>\
                             <t:Modify>false</t:Modify><t:Read>true</t:Read>{private}</t:EffectiveRights></t:CalendarFolder></m:Folders>"
                        )));
                        continue;
                    }
                    if matches!(self.shared_of(&f), Some(Err(()))) || self.folder_unreadable(&f) {
                        out.push(err("ErrorAccessDenied"));
                        continue;
                    }
                    if let Some(code) = self.mailbox_root_error(&f) {
                        out.push(err(&code));
                        continue;
                    }
                    if let Some(code) = self.archive_error(&f) {
                        out.push(err(code));
                        continue;
                    }
                    let root = f.attr("Id") == Some("publicfoldersroot");
                    if root && self.zones.public_refused {
                        out.push(err("ErrorAccessDenied"));
                        continue;
                    }
                    if let Some((code, text)) = self.zones.public_root_error.as_ref().filter(|_| root) {
                        out.push(format!(
                            "<m:R ResponseClass=\"Error\"><m:MessageText>{}</m:MessageText><m:ResponseCode>{}</m:ResponseCode></m:R>",
                            esc(text),
                            esc(code)
                        ));
                        continue;
                    }
                    match self.folder_id(&f).and_then(|id| self.folders.iter().find(|x| x.id == id).cloned()) {
                        // The root is the hierarchy's; any other public folder, its content's.
                        Some(fo) if root && self.unrouted_hierarchy(&fo.id) => out.push(err("ErrorFolderNotFound")),
                        Some(fo) if !root && self.unrouted(&fo.id) => out.push(err("ErrorFolderNotFound")),
                        Some(fo) => out.push(ok(format!("<m:Folders>{}</m:Folders>", self.folder_xml(&fo)))),
                        None => out.push(err("ErrorFolderNotFound")),
                    }
                }
            }
            // The mailbox's own root (above the mail folders): its Common Views folder, named in
            // the mailbox's language.
            "FindFolder"
                if op.attr("Traversal") == Some("Shallow")
                    && op.child("ParentFolderIds").and_then(|p| p.kids.first()).is_some_and(|f| f.attr("Id") == Some("root")) =>
            {
                let name = if self.common_views_name.is_empty() { "Common Views" } else { &self.common_views_name };
                out.push(ok(format!(
                    "<m:RootFolder IncludesLastItemInRange=\"true\"><t:Folders><t:Folder><t:FolderId Id=\"COMMON-VIEWS\"/>\
                     <t:DisplayName>{}</t:DisplayName></t:Folder><t:Folder><t:FolderId Id=\"FINDER\"/><t:DisplayName>Finder</t:DisplayName>\
                     </t:Folder></t:Folders></m:RootFolder>",
                    esc(name)
                )));
            }
            // Shallow (public folders): the folders right under the one asked for, in the pages
            // asked for (or scripted).
            "FindFolder" if op.attr("Traversal") == Some("Shallow") => {
                let parent = op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_default();
                if self.unrouted_hierarchy(&parent) {
                    out.push(err("ErrorFolderNotFound"));
                    return Some(out);
                }
                let view = op.child("IndexedPageFolderView");
                let offset: usize = view.and_then(|v| v.attr("Offset")).and_then(|o| o.parse().ok()).unwrap_or(0);
                let asked: usize = view.and_then(|v| v.attr("MaxEntriesReturned")).and_then(|o| o.parse().ok()).unwrap_or(1000);
                match self.public_page(&parent, offset, asked) {
                    Ok(page) => out.push(ok(page)),
                    Err(code) => out.push(err(code)),
                }
            }
            "FindFolder" if op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| self.shared_of(f)).is_some() => {
                // Deep, in a shared mailbox: refused without access to it.
                let Some(Ok(owner)) = op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| self.shared_of(f)) else {
                    out.push(err("ErrorAccessDenied"));
                    return Some(out);
                };
                if names(&self.zones.refused, &owner) {
                    out.push(err("ErrorAccessDenied"));
                    return Some(out);
                }
                // In the pages asked for (or scripted); a later one scripted unanswered has no
                // response message at all.
                let view = op.child("IndexedPageFolderView");
                let offset: usize = view.and_then(|v| v.attr("Offset")).and_then(|o| o.parse().ok()).unwrap_or(0);
                if offset > 0 && names(&self.zones.unanswered_pages, &owner) {
                    return Some(out);
                }
                let asked: usize = view.and_then(|v| v.attr("MaxEntriesReturned")).and_then(|o| o.parse().ok()).unwrap_or(1000);
                let max = asked.min(self.zones.shared_page.unwrap_or(usize::MAX)).max(1);
                let emptied = names(&self.zones.emptied, &owner);
                let all: Vec<&Fo> = self
                    .folders
                    .iter()
                    .filter(|f| !emptied && f.owner == owner && f.known.as_deref() != Some("msgfolderroot") && self.listed_to_others(f))
                    .collect();
                let page: String = all.iter().skip(offset).take(max).map(|f| self.folder_xml(f)).collect();
                let last = offset.saturating_add(max) >= all.len();
                out.push(ok(format!("<m:RootFolder IncludesLastItemInRange=\"{last}\"><t:Folders>{page}</t:Folders></m:RootFolder>")));
            }
            // Deep, in the online archive: refused without one, or by one that refuses.
            "FindFolder"
                if op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| f.attr("Id")).is_some_and(super::archive::is_archive_id) =>
            {
                match op.child("ParentFolderIds").and_then(|p| p.kids.first()).and_then(|f| self.archive_error(f)) {
                    Some(code) => out.push(err(code)),
                    None if self.zones.archive_emptied => {
                        out.push(ok("<m:RootFolder IncludesLastItemInRange=\"true\"><t:Folders></t:Folders></m:RootFolder>".into()))
                    }
                    None => out.push(self.archive_tree(op)),
                }
            }
            "FindFolder" => {
                // Deep: everything under the root (the mailbox's, not the public folders), in pages.
                let view = op.child("IndexedPageFolderView");
                let offset: usize = view.and_then(|v| v.attr("Offset")).and_then(|o| o.parse().ok()).unwrap_or(0);
                let max: usize = view.and_then(|v| v.attr("MaxEntriesReturned")).and_then(|o| o.parse().ok()).unwrap_or(1000).min(3);
                let public = self.public_ids();
                let all: Vec<Fo> = self.folders.iter().filter(|f| f.id != "ROOT" && f.owner.is_empty() && !public.contains(&f.id)).cloned().collect();
                let page: Vec<String> = all.iter().skip(offset).take(max).map(|f| self.with_folder_policy(op, &f.id, self.folder_xml(f))).collect();
                let last = offset + max >= all.len();
                out.push(ok(format!(
                    "<m:RootFolder TotalItemsInView=\"{}\" IncludesLastItemInRange=\"{last}\"><t:Folders>{}</t:Folders></m:RootFolder>",
                    all.len(),
                    page.concat()
                )));
            }
            "CreateFolder" => {
                let parent = op.child("ParentFolderId").and_then(|p| p.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_else(|| "ROOT".into());
                let name = op.find("DisplayName").map(|d| d.text.clone()).unwrap_or_default();
                let id = self.folder(&name, Some(&parent), None, "IPF.Note");
                out.push(ok(format!("<m:Folders><t:Folder><t:FolderId Id=\"{id}\"/></t:Folder></m:Folders>")));
            }
            "MoveFolder" => {
                let to = op.child("ToFolderId").and_then(|t| t.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_else(|| "ROOT".into());
                for id in ids(op.child("FolderIds")) {
                    if self.grommunio.refuses_copy_move_folder {
                        out.push(err_text("ErrorAccessDenied", "E-3167: The delegate has no right to make folders in that folder"));
                        continue;
                    }
                    if self.within(&to, &id) {
                        out.push(self.copied_into_itself());
                        continue;
                    }
                    if let Some(f) = self.folders.iter_mut().find(|f| f.id == id) {
                        f.parent = to.clone();
                    }
                    out.push(ok(format!("<m:Folders><t:Folder><t:FolderId Id=\"{id}\"/></t:Folder></m:Folders>")));
                }
            }
            // Copy Folder: the folder, every folder in it and their items, under the folder named;
            // refused beside one of the same name, as Exchange refuses it.
            "CopyFolder" => {
                let to = op.child("ToFolderId").and_then(|t| t.kids.first()).and_then(|f| self.folder_id(f)).unwrap_or_else(|| "ROOT".into());
                for id in ids(op.child("FolderIds")) {
                    if self.grommunio.refuses_copy_move_folder {
                        out.push(err_text("ErrorAccessDenied", "E-3167: The delegate has no right to make folders in that folder"));
                        continue;
                    }
                    if self.within(&to, &id) {
                        out.push(self.copied_into_itself());
                        continue;
                    }
                    match self.folders.iter().find(|f| f.id == id).map(|f| f.name.clone()) {
                        None => out.push(err("ErrorFolderNotFound")),
                        Some(name) if self.folders.iter().any(|f| f.parent == to && f.name.eq_ignore_ascii_case(&name)) => {
                            out.push(err("ErrorFolderExists"))
                        }
                        Some(_) => {
                            let new = self.copy_tree(&id, &to);
                            out.push(ok(format!("<m:Folders><t:Folder><t:FolderId Id=\"{new}\"/></t:Folder></m:Folders>")));
                        }
                    }
                }
            }
            "UpdateFolder" => {
                for ch in op.child("FolderChanges").map(|c| c.kids.clone()).unwrap_or_default() {
                    let id = ch.child("FolderId").and_then(|i| i.attr("Id")).unwrap_or_default().to_string();
                    let name = ch.find("DisplayName").map(|d| d.text.clone()).unwrap_or_default();
                    if let Some(f) = self.folders.iter_mut().find(|f| f.id == id) {
                        f.name = name;
                    }
                    out.push(ok(String::new()));
                }
            }
            "DeleteFolder" => {
                for id in ids(op.child("FolderIds")) {
                    self.folders.retain(|f| f.id != id);
                    out.push(ok(String::new()));
                }
            }
            "EmptyFolder" => {
                for id in ids(op.child("FolderIds")) {
                    self.take_items(op, |i| i.folder == id);
                    out.push(ok(String::new()));
                }
            }
            _ => return None,
        }
        Some(out)
    }
}

impl Data {
    /// A folder copied under `to` with every folder in it and their items (Copy Folder): the
    /// copy's id. A thousand folders at most (a copy into itself would go on).
    /// Whether the folder `id` is `top` or inside it, by the parents the server has now.
    fn within(&self, id: &str, top: &str) -> bool {
        let mut at = id.to_string();
        for _ in 0..64 {
            if at == top {
                return true;
            }
            match self.folders.iter().find(|f| f.id == at) {
                Some(f) if !f.parent.is_empty() => at = f.parent.clone(),
                _ => return false,
            }
        }
        false
    }

    /// The answer to a folder copied or moved into itself or a folder inside it: refused, as
    /// Exchange does; a server that leaves the check to its clients takes it (nothing done here
    /// but noted).
    fn copied_into_itself(&mut self) -> String {
        if self.takes_into_itself {
            self.took_into_itself = true;
            return "<m:R ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode></m:R>".into();
        }
        "<m:R ResponseClass=\"Error\"><m:MessageText>The move or copy operation failed.</m:MessageText>\
         <m:ResponseCode>ErrorMoveCopyFailed</m:ResponseCode></m:R>"
            .into()
    }

    fn copy_tree(&mut self, id: &str, to: &str) -> String {
        let mut todo = vec![(id.to_string(), to.to_string())];
        let mut top = String::new();
        let mut made = Vec::new();
        while let Some((from, parent)) = todo.pop() {
            let Some(f) = self.folders.iter().find(|f| f.id == from).cloned().filter(|_| made.len() < 1000) else { continue };
            let new = self.id("F");
            if top.is_empty() {
                top.clone_from(&new);
            }
            made.push(new.clone());
            self.folders.push(Fo { id: new.clone(), parent, known: None, ..f });
            let items: Vec<It> = self.items.iter().filter(|i| i.folder == from).cloned().collect();
            for mut it in items {
                it.id = self.id("I");
                it.folder.clone_from(&new);
                self.items.push(it);
            }
            let kids: Vec<String> = self.folders.iter().filter(|k| k.parent == from && !made.contains(&k.id)).map(|k| k.id.clone()).collect();
            todo.extend(kids.into_iter().map(|k| (k, new.clone())));
        }
        top
    }

    /// A page of the folders right under a public folder (`parent`, by id), from `offset`, `asked`
    /// at most: the answer's `RootFolder`, or the code it's refused with. As scripted: pages of
    /// [`ZoneScript::public_page`], one repeated, `Offset` ignored, a page refused, no end.
    fn public_page(&mut self, parent: &str, offset: usize, asked: usize) -> std::result::Result<String, &'static str> {
        self.zones.public_asked.push((parent.to_string(), offset));
        let max = asked.min(self.zones.public_page.unwrap_or(usize::MAX)).max(1);
        let page_number = (offset / max).saturating_add(1);
        if self.zones.public_failing.iter().any(|(p, from)| p == parent && page_number >= *from) {
            return Err("ErrorAccessDenied");
        }
        let folders =
            |page: String, last: bool| format!("<m:RootFolder IncludesLastItemInRange=\"{last}\"><t:Folders>{page}</t:Folders></m:RootFolder>");
        if self.zones.public_endless.iter().any(|p| p == parent) {
            let page: String = (offset..offset.saturating_add(max))
                .map(|n| {
                    format!(
                        "<t:Folder><t:FolderId Id=\"{parent}-E{n}\"/><t:ParentFolderId Id=\"{parent}\"/><t:FolderClass>IPF.Note</t:FolderClass>\
                         <t:DisplayName>Endless {n}</t:DisplayName><t:TotalCount>0</t:TotalCount><t:ChildFolderCount>0</t:ChildFolderCount>\
                         <t:UnreadCount>0</t:UnreadCount></t:Folder>"
                    )
                })
                .collect();
            return Ok(folders(page, false));
        }
        let emptied = self.zones.public_emptied && self.folders.iter().any(|f| f.id == parent && f.known.as_deref() == Some("publicfoldersroot"));
        let kids: Vec<&Fo> = self.folders.iter().filter(|f| !emptied && f.parent == parent).collect();
        let repeated = self.zones.public_repeated.iter().any(|p| p == parent);
        let from = if repeated || self.zones.public_offset_ignored.iter().any(|p| p == parent) { 0 } else { offset };
        let page: String = kids
            .iter()
            .skip(from)
            .take(max)
            .map(|f| {
                let n = self.folders.iter().filter(|x| x.parent == f.id).count();
                self.folder_xml(f).replace("<t:ChildFolderCount>0</t:ChildFolderCount>", &format!("<t:ChildFolderCount>{n}</t:ChildFolderCount>"))
            })
            .collect();
        let last = !repeated && offset.saturating_add(max) >= kids.len();
        Ok(folders(page, last))
    }
}

impl Data {
    /// Whether another mailbox's folder is listed to the account: one it may read, or (on
    /// Exchange) one on the way to a folder it may; grommunio lists them all.
    fn listed_to_others(&self, f: &Fo) -> bool {
        if self.grommunio.lists_unreadable_folders || !self.no_read.contains(&f.id) {
            return true;
        }
        let mut below: Vec<&str> = vec![f.id.as_str()];
        let mut seen = 0;
        while let Some(at) = below.pop() {
            seen += 1;
            if seen > self.folders.len() {
                return false;
            }
            for k in self.folders.iter().filter(|k| k.parent == at && k.id != at) {
                if !self.no_read.contains(&k.id) {
                    return true;
                }
                below.push(&k.id);
            }
        }
        false
    }

    /// A request reading a folder of another mailbox the account may not read ([`Data::no_read`]):
    /// its items or its changes. Refused, and counted.
    pub(in crate::fakes::fake_ews) fn reads_unreadable(&mut self, op: &El) -> bool {
        let named = match op.name.as_str() {
            "FindItem" => op.child("ParentFolderIds"),
            "SyncFolderItems" => op.child("SyncFolderId"),
            _ => None,
        };
        let refused = named.is_some_and(|n| n.kids.iter().filter_map(|f| self.folder_id(f)).any(|id| self.no_read.contains(&id)));
        if refused {
            self.denied = self.denied.saturating_add(1);
        }
        refused
    }

    /// A folder of another mailbox asked for itself, which the account may not read: refused,
    /// but for the mailbox's root, which "folder visible" lets be seen. (Not counted: a mailbox's
    /// special folders are asked for together, each refused in its place, once a listing.)
    fn folder_unreadable(&self, f: &El) -> bool {
        self.folder_id(f)
            .is_some_and(|id| self.no_read.contains(&id) && self.folders.iter().any(|x| x.id == id && x.known.as_deref() != Some("msgfolderroot")))
    }

    /// A folder as the server's answers give it: its counts, its size, the properties Quatrelle
    /// reads of it, in the element of its kind.
    pub(in crate::fakes::fake_ews) fn folder_xml(&self, f: &Fo) -> String {
        let total = self.items.iter().filter(|i| i.folder == f.id).count() + self.pim.iter().filter(|(_, x, _)| *x == f.id).count();
        let unread = self.items.iter().filter(|i| i.folder == f.id && !i.read).count();
        // Public folders name the mailbox holding their content (a GUID, as ASCII, NUL-ended).
        let replica = if self.pf_mailbox.is_some() && self.public_ids().contains(&f.id) {
            format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x6698\" PropertyType=\"Binary\"/><t:Value>{}</t:Value></t:ExtendedProperty>",
                crate::imap::base64(format!("{PF_GUID}\0").as_bytes())
            )
        } else {
            String::new()
        };
        // Hidden folders (0x10f4, PidTagAttributeHidden), as either list marks them.
        let replica = if self.flagged_hidden.contains(&f.id) || self.hidden.contains(&f.id) {
            format!(
                "{replica}<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x10f4\" PropertyType=\"Boolean\"/><t:Value>true</t:Value></t:ExtendedProperty>"
            )
        } else {
            replica
        };
        // When anything in it last changed (PR_LOCAL_COMMIT_TIME_MAX): here a digest of what it
        // holds, which changes as Exchange's time does (unless told to leave it out).
        let replica = if self.no_commit_time {
            replica
        } else {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for i in self.items.iter().filter(|i| i.folder == f.id) {
                (&i.id, i.read, i.flagged, i.complete, &i.complete_time, &i.verb, i.draft, &i.categories, &i.follow_up).hash(&mut h);
            }
            format!(
                "{replica}<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x670a\" PropertyType=\"SystemTime\"/><t:Value>2026-01-01T00:00:00.{:x}Z</t:Value></t:ExtendedProperty>",
                h.finish()
            )
        };
        // The bytes its items take (PidTagMessageSizeExtended), and on the root the mailbox's
        // limits (PidTagStorageQuotaLimit, PidTagProhibitSendQuota, PidTagProhibitReceiveQuota).
        let bytes: usize = self.items.iter().filter(|i| i.folder == f.id).map(|i| i.raw.len()).sum();
        let prop = |tag: &str, kind: &str, v: u64| {
            format!(
                "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"{kind}\"/><t:Value>{v}</t:Value></t:ExtendedProperty>"
            )
        };
        let mut replica = format!("{replica}{}", prop("0xe08", "Long", bytes as u64));
        if let (Some((warning, send, receive)), Some("msgfolderroot")) = (self.limits, f.known.as_deref()) {
            replica.push_str(&format!(
                "{}{}{}",
                prop("0x3ff5", "Integer", warning),
                prop("0x666e", "Integer", send),
                prop("0x666a", "Integer", receive)
            ));
        }
        // As Exchange answers: each folder in an element of its kind (EWS's folder array).
        let kind = match f.class.as_str() {
            c if c.starts_with("IPF.Contact") => "ContactsFolder",
            c if c.starts_with("IPF.Appointment") => "CalendarFolder",
            c if c.starts_with("IPF.Task") => "TasksFolder",
            _ => "Folder",
        };
        // Another mailbox's folder: what the account may do there (read it, or not).
        if !f.owner.is_empty() && !self.rights_unsaid {
            let read = !self.no_read.contains(&f.id);
            replica.push_str(&format!(
                "<t:EffectiveRights><t:CreateAssociated>false</t:CreateAssociated><t:CreateContents>{read}</t:CreateContents>\
                 <t:CreateHierarchy>false</t:CreateHierarchy><t:Delete>{read}</t:Delete><t:Modify>{read}</t:Modify><t:Read>{read}</t:Read>\
                 </t:EffectiveRights>"
            ));
        }
        format!(
            "<t:{kind}><t:FolderId Id=\"{}\"/><t:ParentFolderId Id=\"{}\"/><t:FolderClass>{}</t:FolderClass><t:DisplayName>{}</t:DisplayName><t:TotalCount>{total}</t:TotalCount><t:ChildFolderCount>0</t:ChildFolderCount><t:UnreadCount>{unread}</t:UnreadCount>{replica}</t:{kind}>",
            f.id,
            f.parent,
            f.class,
            esc(&f.name)
        )
    }
}
