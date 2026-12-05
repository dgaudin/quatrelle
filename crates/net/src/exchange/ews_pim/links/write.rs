// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Outlook's Calendar pane groups written back: the navigation shortcuts of the Common Views
//! folder made, renamed, deleted and moved ([MS-OXOCFG] 2.2.9). Only the Calendar section's
//! shortcuts this reads whole are touched: a group header ([MS-OXOCFG] 2.2.9.3, 2.2.9.5 type 4)
//! and the entries under it (types 0 and 2). Other sections' shortcuts, and any shortcut that
//! doesn't read as one, are left as they are.

use rand_core::Rng as _;

use super::*;
use crate::NetError;

/// A Calendar-section shortcut as the server keeps it, with the item id it's changed by.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shortcut {
    id: String,
    change_key: String,
    section: Option<i64>,
    kind: Option<i64>,
    name: String,
    group_name: String,
    group_id: Vec<u8>,
    header_id: Vec<u8>,
    ordinal: Vec<u8>,
    flags: i64,
    save_stamp: Option<i64>,
    entry_id: Vec<u8>,
    store_id: Vec<u8>,
    folder_type: Vec<u8>,
    address_book: Vec<u8>,
}

/// The Calendar section's shortcuts' items, page by page, read whole.
fn read_pages(c: &Client) -> Result<Vec<El>> {
    let Some(views) = super::common_views(c)? else {
        return Err(NetError::No("the server doesn't show its Common Views folder".into()));
    };
    let props: String = PROPS.iter().map(|(tag, kind)| format!("<t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"{kind}\"/>")).collect();
    let mut out = Vec::new();
    let mut complete = false;
    for page in 0..MAX_PAGES {
        let offset = page * PAGE;
        let m = c.call_one(&format!(
            "<m:FindItem Traversal=\"Associated\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape>\
             <t:AdditionalProperties>{props}</t:AdditionalProperties></m:ItemShape>\
             <m:IndexedPageItemView MaxEntriesReturned=\"{PAGE}\" Offset=\"{offset}\" BasePoint=\"Beginning\"/>\
             {WLINK_RESTRICTION}\
             <m:ParentFolderIds><t:FolderId Id=\"{}\"/></m:ParentFolderIds></m:FindItem>",
            esc(&views)
        ))?;
        let batch: Vec<El> = m.find("Items").map(|i| i.kids.clone()).unwrap_or_default();
        let last = m.find("RootFolder").and_then(|r| r.attr("IncludesLastItemInRange")).is_some_and(|v| v.eq_ignore_ascii_case("true"));
        out.extend(batch);
        if last {
            complete = true;
            break;
        }
    }
    if !complete {
        return Err(NetError::No("the server's navigation shortcuts weren't read whole".into()));
    }
    Ok(out)
}

/// The Calendar section's shortcuts, read page by page for a write. Only the shortcuts this
/// understands are returned; the others are left alone.
fn read_raw(c: &Client) -> Result<Vec<Shortcut>> {
    Ok(read_pages(c)?.iter().filter_map(shortcut_of).collect())
}

/// Whether the production write parser reads this item as a shortcut; for the fuzz target.
pub(super) fn shortcut_checked(it: &El) -> bool {
    shortcut_of(it).is_some()
}

/// One shortcut, when its message class is the navigation shortcut's.
fn shortcut_of(it: &El) -> Option<Shortcut> {
    let class = ext_text(it, "0x001A")?.trim();
    if !class.eq_ignore_ascii_case(WLINK_CLASS) {
        return None;
    }
    let id = it.find("ItemId")?.attr("Id")?.to_string();
    if id.is_empty() {
        return None;
    }
    let change_key = it.find("ItemId").and_then(|i| i.attr("ChangeKey")).unwrap_or_default().to_string();
    let section = int_prop(it, "0x6852");
    let kind = int_prop(it, "0x6849");
    let name = clean(ext_text(it, "0x0E1D").unwrap_or_default());
    let group_name = clean(ext_text(it, "0x6851").unwrap_or_default());
    let group_id = bin_prop(it, "0x6850").unwrap_or_default();
    let header_id = bin_prop(it, "0x6842").unwrap_or_default();
    let ordinal = bin_prop(it, "0x684B").unwrap_or_default();
    let address_book = bin_prop(it, "0x6854").unwrap_or_default();
    if ordinal.len() > 16 || (!group_id.is_empty() && group_id.len() != 16) {
        return None;
    }
    let calendar = section == Some(CALENDAR_SECTION);
    let usable = match kind {
        // Outlook's team group's header (undocumented, never written) is read for its place.
        Some(WLINK_HEADER | WLINK_RO_HEADER) => calendar && !name.is_empty() && header_id.len() == 16,
        Some(WLINK_OWN) => calendar && !name.is_empty(),
        Some(WLINK_SHARED) => calendar && address_book_dn(&address_book).is_some(),
        _ => false,
    };
    if !usable {
        return None;
    }
    Some(Shortcut {
        id,
        change_key,
        section,
        kind,
        name,
        group_name,
        group_id,
        header_id,
        ordinal,
        flags: int_prop(it, "0x684A").unwrap_or(0),
        save_stamp: int_prop(it, "0x6847"),
        entry_id: bin_prop(it, "0x684C").unwrap_or_default(),
        store_id: bin_prop(it, "0x684E").unwrap_or_default(),
        folder_type: bin_prop(it, "0x684F").unwrap_or_default(),
        address_book,
    })
}

/// The Calendar section's group headers, in Outlook's order.
fn headers(all: &[Shortcut]) -> Vec<&Shortcut> {
    let mut out: Vec<&Shortcut> =
        all.iter().filter(|s| s.section == Some(CALENDAR_SECTION) && s.kind == Some(WLINK_HEADER) && !s.name.is_empty()).collect();
    out.sort_by(|a, b| a.ordinal.cmp(&b.ordinal));
    out
}

/// The Calendar section's group headers as the pane shows them, those of the undocumented type
/// Outlook keeps its team group with ([`WLINK_RO_HEADER`], never written) among them: what a
/// move counts its neighbours in.
fn shown_headers(all: &[Shortcut]) -> Vec<&Shortcut> {
    let mut out: Vec<&Shortcut> = all
        .iter()
        .filter(|s| s.section == Some(CALENDAR_SECTION) && matches!(s.kind, Some(WLINK_HEADER | WLINK_RO_HEADER)) && !s.name.is_empty())
        .collect();
    out.sort_by(|a, b| a.ordinal.cmp(&b.ordinal));
    out
}

/// The group a shortcut is in, as its header names it (else as the shortcut says).
fn group_of(s: &Shortcut, all: &[Shortcut]) -> String {
    if !s.group_id.is_empty()
        && let Some(h) = all
            .iter()
            .find(|h| h.section == Some(CALENDAR_SECTION) && h.kind == Some(WLINK_HEADER) && h.header_id == s.group_id && !h.name.is_empty())
    {
        return h.name.clone();
    }
    s.group_name.clone()
}

fn group_named<'a>(all: &'a [Shortcut], name: &str) -> Option<&'a Shortcut> {
    headers(all).into_iter().find(|h| h.name.eq_ignore_ascii_case(name))
}

fn members_of<'a>(all: &'a [Shortcut], group: &Shortcut) -> Vec<&'a Shortcut> {
    all.iter()
        .filter(|s| s.section == Some(CALENDAR_SECTION) && matches!(s.kind, Some(WLINK_OWN | WLINK_SHARED)))
        // The header's id is what Outlook points at; a member that carries no id falls back to
        // the header's exact name, never to a case-insensitive one that another group could
        // share.
        .filter(|s| if s.group_id.is_empty() { !s.group_name.is_empty() && s.group_name == group.name } else { s.group_id == group.header_id })
        .collect()
}

/// An item the read can't parse but that still points at `header`: deleting the header would
/// leave it behind, pointing at a group that no longer exists.
fn unreadable_member(pages: &[El], header: &Shortcut) -> Option<String> {
    pages.iter().find_map(|it| {
        if shortcut_of(it).is_some() || int_prop(it, "0x6852") != Some(CALENDAR_SECTION) {
            return None;
        }
        if !matches!(int_prop(it, "0x6849"), Some(WLINK_OWN | WLINK_SHARED)) {
            return None;
        }
        let id = bin_prop(it, "0x6850").unwrap_or_default();
        let group = ext_text(it, "0x6851").map(clean).unwrap_or_default();
        let mine = if id.is_empty() { !group.is_empty() && group == header.name } else { id == header.header_id };
        if !mine {
            return None;
        }
        let shown = ext_text(it, "0x0E1D").map(clean).unwrap_or_default();
        Some(if shown.is_empty() { "a calendar this can't read".to_string() } else { shown })
    })
}

/// A new group's ordinal, after the last group's ([MS-OXOCFG] 2.2.9.7: a final byte other than
/// 0 or 255 keeps room to insert before and after).
fn after_last_ordinal(all: &[Shortcut]) -> Vec<u8> {
    let mut out = headers(all).last().map(|h| h.ordinal.clone()).unwrap_or_default();
    if out.len() >= 16 {
        out.truncate(15);
        out.push(0x7f);
    } else {
        out.push(0x80);
    }
    out
}

/// The ordinal for an entry added after `group`'s entries, `except` left out.
fn after_group(all: &[Shortcut], group: &Shortcut, except: Option<&str>) -> Vec<u8> {
    let mut last = Vec::new();
    for m in members_of(all, group) {
        if except.is_some_and(|id| id == m.id) {
            continue;
        }
        if m.ordinal > last {
            last = m.ordinal.clone();
        }
    }
    if last.len() >= 16 {
        last.truncate(15);
        last.push(0x7f);
    } else {
        last.push(0x80);
    }
    last
}

/// CLSID_CalendarFolder ([MS-OXOCFG] 2.2.9.11, the value [MS-OXCDATA] 2.2.5.2 gives) as 16 bytes, its
/// first three fields little-endian ([MS-DTYP] 2.3.4); the property is PtypBinary: the
/// folder class a calendar shortcut points at.
const CALENDAR_FOLDER: [u8; 16] = [0x02, 0x78, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46];

/// An ordinal that sorts strictly between `low` and `high` (`None`: no bound on that side), at
/// most 16 bytes ([MS-OXOCFG] 2.2.9.7: shortcuts sort by their ordinals, byte by byte). `None`
/// when there is none: the two are equal, `high` is empty (nothing sorts under it), or they leave
/// no 16-byte value between them. The first length that has room is taken, so ordinals stay short.
fn ordinal_between(low: Option<&[u8]>, high: Option<&[u8]>) -> Option<Vec<u8>> {
    let low = low.unwrap_or_default();
    if low.len() > 16 || high.is_some_and(|h| h.len() > 16 || h.is_empty()) {
        return None;
    }
    let number =
        |bytes: &[u8], n: usize| -> u128 { bytes.iter().chain(std::iter::repeat(&0u8)).take(n).fold(0u128, |acc, b| (acc << 8) | u128::from(*b)) };
    for n in low.len().max(high.map_or(0, <[u8]>::len)).max(1)..=16 {
        let lo = number(low, n);
        let hi = match high {
            Some(h) => number(h, n),
            None if n == 16 => u128::MAX,
            None => 1u128 << (8 * n),
        };
        if hi.checked_sub(lo).is_some_and(|gap| gap >= 2) {
            let mid = lo.checked_add((hi - lo) / 2)?;
            return Some(mid.to_be_bytes().get(16 - n..)?.to_vec());
        }
    }
    None
}

/// A new GUID for a group header ([MS-OXOCFG] 2.2.9.3).
fn new_guid() -> [u8; 16] {
    let mut out = [0u8; 16];
    rand_core::UnwrapErr(getrandom::SysRng).fill_bytes(&mut out);
    out
}

/// An extended property of a new shortcut.
fn ext(tag: &str, kind: &str, value: &str) -> String {
    format!("<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"{kind}\"/><t:Value>{value}</t:Value></t:ExtendedProperty>")
}

/// A shortcut created in the Common Views folder: an associated item ([MS-OXOCFG] 2.2.9: a
/// group header, type 4, section 3).
fn create_group_xml(views: &str, name: &str, id: &[u8], ordinal: &[u8], stamp: u32) -> String {
    let guid = crate::imap::base64(id);
    let folder_type = crate::imap::base64(&CALENDAR_FOLDER);
    let ordinal = crate::imap::base64(ordinal);
    format!(
        "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:FolderId Id=\"{}\"/></m:SavedItemFolderId>\
         <m:Items><t:Message><t:ItemClass>{WLINK_CLASS}</t:ItemClass><t:Subject>{}</t:Subject>{}{}{}{}{}{}{}\
         <t:IsAssociated>true</t:IsAssociated></t:Message></m:Items></m:CreateItem>",
        esc(views),
        esc(name),
        ext("0x6842", "Binary", &guid),
        ext("0x6847", "Integer", &stamp.to_string()),
        ext("0x6849", "Integer", "4"),
        ext("0x684A", "Integer", "0"),
        ext("0x684B", "Binary", &ordinal),
        ext("0x684F", "Binary", &folder_type),
        ext("0x6852", "Integer", "3"),
    )
}

/// A `SetItemField` setting the shortcut's name (its normalized subject, [MS-OXOCFG] 2.2.9.2).
fn set_subject(name: &str) -> String {
    format!("<t:SetItemField><t:FieldURI FieldURI=\"item:Subject\"/><t:Message><t:Subject>{}</t:Subject></t:Message></t:SetItemField>", esc(name))
}

/// A `SetItemField` setting an extended property.
fn set_ext(tag: &str, kind: &str, value: &str) -> String {
    let uri = format!("<t:ExtendedFieldURI PropertyTag=\"{tag}\" PropertyType=\"{kind}\"/>");
    format!("<t:SetItemField>{uri}<t:Message><t:ExtendedProperty>{uri}<t:Value>{value}</t:Value></t:ExtendedProperty></t:Message></t:SetItemField>")
}

fn update(c: &Client, s: &Shortcut, updates: &[String]) -> Result<()> {
    let updates = updates.concat();
    c.call_one(&format!(
        "<m:UpdateItem MessageDisposition=\"SaveOnly\" ConflictResolution=\"AutoResolve\"><m:ItemChanges><t:ItemChange>\
         <t:ItemId Id=\"{}\" ChangeKey=\"{}\"/><t:Updates>{updates}</t:Updates>\
         </t:ItemChange></m:ItemChanges></m:UpdateItem>",
        esc(&s.id),
        esc(&s.change_key)
    ))
    .map(drop)
}

/// A shortcut deleted for good (`HardDelete`): Exchange refuses any other way for an associated
/// item ("The DisposalType must be set to HardDelete when deleting associated items").
fn delete(c: &Client, s: &Shortcut) -> Result<()> {
    c.call_one(&format!(
        "<m:DeleteItem DeleteType=\"HardDelete\"><m:ItemIds><t:ItemId Id=\"{}\" ChangeKey=\"{}\"/></m:ItemIds></m:DeleteItem>",
        esc(&s.id),
        esc(&s.change_key)
    ))
    .map(drop)
}

/// `groups_are` checks the read-back names, in Outlook's order.
fn groups_are(c: &Client, expected: &[String]) -> Result<()> {
    groups_in_order(c, expected, headers)
}

/// [`groups_are`], the headers taken by `pick`.
fn groups_in_order(c: &Client, expected: &[String], pick: fn(&[Shortcut]) -> Vec<&Shortcut>) -> Result<()> {
    let after = read_raw(c)?;
    let mut seen: Vec<String> = Vec::new();
    for h in pick(&after) {
        if !seen.iter().any(|n| n.eq_ignore_ascii_case(&h.name)) {
            seen.push(h.name.clone());
        }
    }
    let mut wanted: Vec<&String> = Vec::new();
    for name in expected {
        if !wanted.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            wanted.push(name);
        }
    }
    let same = seen.len() == wanted.len() && seen.iter().zip(wanted).all(|(a, b)| a.eq_ignore_ascii_case(b));
    if same { Ok(()) } else { Err(NetError::No("the server's calendar groups aren't the ones written".into())) }
}

/// Make a group called `name`.
pub(crate) fn create_calendar_group(c: &Client, name: &str) -> Result<()> {
    let name = clean(name);
    if name.is_empty() {
        return Err(NetError::No("a calendar group needs a name".into()));
    }
    let before = read_raw(c)?;
    if group_named(&before, &name).is_some() {
        return Err(NetError::No("a calendar group with that name is there already".into()));
    }
    let Some(views) = super::common_views(c)? else {
        return Err(NetError::No("the server doesn't show its Common Views folder".into()));
    };
    let id = new_guid();
    let ordinal = after_last_ordinal(&before);
    let made = c.call_one(&create_group_xml(&views, &name, &id, &ordinal, crate::ews::group_stamp(&id)))?;
    let created = made.find("ItemId").and_then(|i| i.attr("Id")).filter(|i| !i.is_empty()).map(str::to_string);
    let mut expected: Vec<String> = headers(&before).into_iter().map(|h| h.name.clone()).collect();
    expected.push(name);
    if let Err(e) = groups_are(c, &expected) {
        // The server made the header but its read-back doesn't show it: take it out again, so a
        // failed make leaves nothing behind.
        if let Some(id) = created {
            let _ =
                c.call_one(&format!("<m:DeleteItem DeleteType=\"HardDelete\"><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:DeleteItem>", esc(&id)));
        }
        return Err(e);
    }
    Ok(())
}

/// Rename the group `group` to `name`, its entries with it.
pub(crate) fn rename_calendar_group(c: &Client, group: &str, name: &str) -> Result<()> {
    let name = clean(name);
    if name.is_empty() {
        return Err(NetError::No("a calendar group needs a name".into()));
    }
    let before = read_raw(c)?;
    let header = group_named(&before, group).cloned().ok_or_else(|| NetError::No("no calendar group with that name".into()))?;
    // Any group read whole, Outlook's too, as its own pane renames one: a group made here becomes
    // "Outlook's" as soon as Outlook saves its shortcut (its save stamp is per session).
    if header.name.eq_ignore_ascii_case(&name) {
        return Ok(());
    }
    if group_named(&before, &name).is_some() {
        return Err(NetError::No("a calendar group with that name is there already".into()));
    }
    let members: Vec<Shortcut> = members_of(&before, &header).into_iter().cloned().collect();
    let flags = header.flags | 0x2000;
    update(
        c,
        &header,
        &[
            set_subject(&name),
            set_ext("0x6847", "Integer", &crate::ews::group_stamp(&header.header_id).to_string()),
            set_ext("0x684A", "Integer", &flags.to_string()),
        ],
    )?;
    let mut done: Vec<Shortcut> = Vec::new();
    for m in &members {
        if let Err(e) = update(c, m, &[set_ext("0x6851", "String", &esc(&name))]) {
            // Put back what was changed, best effort, so the server isn't left half renamed.
            let _ = update(c, &header, &[set_subject(&header.name)]);
            for d in &done {
                let _ = update(c, d, &[set_ext("0x6851", "String", &esc(&header.name))]);
            }
            return Err(e);
        }
        done.push(m.clone());
    }
    // A header with the same name isn't the one renamed unless it is the same header; names
    // aren't unique in Outlook's pane.
    let expected: Vec<String> =
        headers(&before).into_iter().map(|h| if h.header_id == header.header_id { name.clone() } else { h.name.clone() }).collect();
    groups_are(c, &expected)?;
    // The entries read back under the new name (the header's name is what the read uses).
    let after = read_raw(c)?;
    let Some(after_header) = group_named(&after, &name) else {
        return Err(NetError::No("the server didn't keep the renamed group".into()));
    };
    let still_old = after.iter().any(|s| {
        s.section == Some(CALENDAR_SECTION)
            && matches!(s.kind, Some(WLINK_OWN | WLINK_SHARED))
            && s.group_id == after_header.header_id
            && !group_of(s, &after).eq_ignore_ascii_case(&name)
    });
    if still_old {
        return Err(NetError::No("the server kept some of the group's entries in the old group".into()));
    }
    Ok(())
}

/// Delete the group `group`, once it holds no calendar (they're moved out first).
pub(crate) fn delete_calendar_group(c: &Client, group: &str) -> Result<()> {
    let pages = read_pages(c)?;
    let before: Vec<Shortcut> = pages.iter().filter_map(shortcut_of).collect();
    let header = group_named(&before, group).cloned().ok_or_else(|| NetError::No("no calendar group with that name".into()))?;
    let members: Vec<Shortcut> = members_of(&before, &header).into_iter().cloned().collect();
    // No group goes while it holds calendars, whoever made it: those are moved out first.
    if !members.is_empty() {
        return Err(NetError::No("a calendar group can't be deleted while it holds calendars".into()));
    }
    if let Some(name) = unreadable_member(&pages, &header) {
        return Err(NetError::No(format!("the calendar group still holds {name}, which this can't read")));
    }
    delete(c, &header)?;
    if group_named(&read_raw(c)?, group).is_some() {
        return Err(NetError::No("the server kept the calendar group".into()));
    }
    Ok(())
}

/// Move the group `group` up or down among the groups, by its ordinal ([MS-OXOCFG] 2.2.9.7).
pub(crate) fn move_calendar_group(c: &Client, group: &str, up: bool) -> Result<()> {
    let before = read_raw(c)?;
    // Its neighbours as the pane shows them (Outlook's team group among them); it is one of
    // the documented headers itself, the only one written.
    let list = shown_headers(&before);
    let at = list
        .iter()
        .position(|h| h.name.eq_ignore_ascii_case(group) && h.kind == Some(WLINK_HEADER))
        .ok_or_else(|| NetError::No("no calendar group with that name".into()))?;
    let there = if up {
        at.checked_sub(1).ok_or_else(|| NetError::No("it's the first calendar group already".into()))?
    } else {
        at.checked_add(1).filter(|n| *n < list.len()).ok_or_else(|| NetError::No("it's the last calendar group already".into()))?
    };
    // Only the moved header is written, given an ordinal between the two groups it ends up
    // between ([MS-OXOCFG] 2.2.9.7): the other headers are never touched. It goes before `there`
    // when moving up, after it when moving down.
    let (below, above) = if up { (at.checked_sub(2), Some(there)) } else { (Some(there), there.checked_add(1)) };
    let ordinal_of = |i: Option<usize>| i.and_then(|i| list.get(i)).map(|h| h.ordinal.as_slice());
    let (low, high) = (ordinal_of(below), ordinal_of(above));
    let new = ordinal_between(low, high).ok_or_else(|| NetError::No("there is no room between the two calendar groups to put this one".into()))?;
    update(c, list[at], &[set_ext("0x684B", "Binary", &crate::imap::base64(&new))])?;
    let mut expected: Vec<String> = list.iter().map(|h| h.name.clone()).collect();
    expected.swap(at, there);
    groups_in_order(c, &expected, shown_headers)
}

impl Shortcut {
    /// The item's name or address, for an error (never logged).
    fn owner_said(&self) -> &str {
        if self.name.is_empty() { self.group_name.as_str() } else { self.name.as_str() }
    }
}

/// The shortcut of the calendar `calendar` (its id), by the name the account gives it. Someone
/// else's is found by their address (the entry id's X.500 name, resolved once a session), a
/// shared name only when it is the only one; an own calendar's EWS folder id
/// is not the shortcut's MAPI entry id, so it is found by its name, and only when only one
/// shortcut has it.
fn find_member<'a>(c: &Client, all: &'a [Shortcut], calendar: &str, name: &str) -> Option<&'a Shortcut> {
    if let Some(owner) = calendar.strip_prefix("shared:") {
        let mut named: Vec<&Shortcut> = Vec::new();
        for s in all.iter().filter(|s| s.section == Some(CALENDAR_SECTION) && s.kind == Some(WLINK_SHARED)) {
            let mut known_other = false;
            if let Some(dn) = address_book_dn(&s.address_book) {
                let email = resolve(c, &dn, &[]);
                if email.as_ref().is_some_and(|e| e.eq_ignore_ascii_case(owner)) {
                    return Some(s);
                }
                // An address that resolved to someone else is never a name fallback: that
                // would move the other person's calendar.
                known_other = email.is_some();
            }
            if !known_other && s.name.eq_ignore_ascii_case(name) {
                named.push(s);
            }
        }
        return if named.len() == 1 { named.first().copied() } else { None };
    }
    let mut named =
        all.iter().filter(|s| s.section == Some(CALENDAR_SECTION) && s.kind == Some(WLINK_OWN)).filter(|s| s.name.eq_ignore_ascii_case(name));
    let first = named.next()?;
    if named.next().is_some() { None } else { Some(first) }
}

/// Put the calendar `calendar` in the group `group` (empty: My Calendars): its shortcut's group
/// id, name and ordinal ([MS-OXOCFG] 2.2.9.7, 2.2.9.12, 2.2.9.13) change; its folder is untouched.
pub(crate) fn move_calendar_to_group(c: &Client, calendar: &str, name: &str, group: &str) -> Result<()> {
    let before = read_raw(c)?;
    let target = group_named(&before, group).cloned().ok_or_else(|| NetError::No("no calendar group with that name".into()))?;
    let Some(member) = find_member(c, &before, calendar, name).cloned() else {
        // Someone else's calendar no group holds yet (opened by their address): put in it, as
        // Outlook adds one to a group from the address book.
        if let Some(owner) = calendar.strip_prefix("shared:") {
            return add_shared(c, &before, owner, name, &target);
        }
        return Err(NetError::No("this calendar isn't in Outlook's calendar groups yet".into()));
    };
    if group_of(&member, &before).eq_ignore_ascii_case(&target.name) {
        return Ok(());
    }
    if target.header_id.is_empty() {
        return Err(NetError::No("the calendar group has no id to put a calendar under".into()));
    }
    let ordinal = after_group(&before, &target, Some(&member.id));
    update(
        c,
        &member,
        &[
            set_ext("0x6850", "Binary", &crate::imap::base64(&target.header_id)),
            set_ext("0x6851", "String", &esc(&target.name)),
            set_ext("0x684B", "Binary", &crate::imap::base64(&ordinal)),
        ],
    )?;
    let after = read_raw(c)?;
    let moved = after.iter().find(|s| s.id == member.id).ok_or_else(|| NetError::No("the server lost the calendar's shortcut".into()))?;
    if !group_of(moved, &after).eq_ignore_ascii_case(&target.name) {
        return Err(NetError::No(format!("the server kept {} in another group", member.owner_said())));
    }
    Ok(())
}

/// The Exchange address book's provider ([MS-OXCDATA] 2.2.5.2).
const ADDRESS_BOOK: [u8; 16] = [0xDC, 0xA7, 0x40, 0xC8, 0xC0, 0x42, 0x10, 0x1A, 0xB4, 0xB9, 0x08, 0x00, 0x2B, 0x2F, 0xE1, 0x82];

/// The address book entry id of someone by their X.500 name ([MS-OXCDATA] 2.2.5.2): no flags, the
/// address book's provider, version 1, a local mail user (type 0), then the name, ending in zero.
fn address_book_entry(dn: &str) -> Vec<u8> {
    [&[0u8; 4][..], &ADDRESS_BOOK, &1u32.to_le_bytes(), &0u32.to_le_bytes(), dn.as_bytes(), &[0]].concat()
}

/// Someone's calendar folder's entry id and its store's, which Outlook's shortcut opens it by
/// ([MS-OXOCFG] 2.2.9.8 and 2.2.9.9), as the server gives them (`GetFolder`'s `PR_ENTRYID` and
/// `PR_STORE_ENTRYID`); empty when it gives none (the shortcut still names its owner).
fn calendar_entry_ids(c: &Client, owner: &str) -> (Vec<u8>, Vec<u8>) {
    let asked = c.call_one(&format!(
        "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>\
         <t:ExtendedFieldURI PropertyTag=\"0x0FFF\" PropertyType=\"Binary\"/><t:ExtendedFieldURI PropertyTag=\"0x0FFB\" PropertyType=\"Binary\"/>\
         </t:AdditionalProperties></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"calendar\"><t:Mailbox>\
         <t:EmailAddress>{}</t:EmailAddress></t:Mailbox></t:DistinguishedFolderId></m:FolderIds></m:GetFolder>",
        esc(&c.address_of(owner))
    ));
    match asked {
        Ok(m) => {
            let folder = m.find("Folders").and_then(|f| f.kids.first());
            let bin = |tag: &str| folder.and_then(|f| bin_prop(f, tag)).filter(|b| b.len() <= 1024).unwrap_or_default();
            (bin("0x0FFF"), bin("0x0FFB"))
        }
        Err(e) => {
            log::info!("navigation shortcuts: a colleague's calendar's entry ids weren't given ({e}): the shortcut names its owner only");
            (Vec::new(), Vec::new())
        }
    }
}

/// Put `owner`'s calendar (shown as `name`) in the group `target`: a new shortcut to another
/// user's folder ([MS-OXOCFG] 2.2.9.5 type 2) under the group's header, naming its owner by their
/// address book entry ([MS-OXOCFG] 2.2.9.16, their X.500 name as the server's Autodiscover says
/// it), with the folder's entry ids when the server gives them. Read back after; taken out again
/// when the server doesn't keep it in the group.
fn add_shared(c: &Client, before: &[Shortcut], owner: &str, name: &str, target: &Shortcut) -> Result<()> {
    let owner = owner.trim().to_ascii_lowercase();
    if owner.is_empty() || owner.eq_ignore_ascii_case(c.email()) {
        return Err(NetError::No("only someone else's calendar is added to a calendar group this way".into()));
    }
    if target.header_id.is_empty() {
        return Err(NetError::No("the calendar group has no id to put a calendar under".into()));
    }
    let dn = c.legacy_dn_of(&owner).ok_or_else(|| {
        NetError::No("the server doesn't say who this calendar's owner is in its directory, so it can't go into a calendar group".into())
    })?;
    let Some(views) = super::common_views(c)? else {
        return Err(NetError::No("the server doesn't show its Common Views folder".into()));
    };
    let (entry, store) = calendar_entry_ids(c, &owner);
    let b64 = crate::imap::base64;
    let mut props = vec![
        ext("0x6849", "Integer", &WLINK_SHARED.to_string()),
        ext("0x684A", "Integer", "0"),
        ext("0x684B", "Binary", &b64(&after_group(before, target, None))),
        ext("0x684F", "Binary", &b64(&CALENDAR_FOLDER)),
        ext("0x6850", "Binary", &b64(&target.header_id)),
        ext("0x6851", "String", &esc(&target.name)),
        ext("0x6852", "Integer", &CALENDAR_SECTION.to_string()),
        ext("0x6854", "Binary", &b64(&address_book_entry(&dn))),
    ];
    if !entry.is_empty() {
        props.push(ext("0x684C", "Binary", &b64(&entry)));
    }
    if !store.is_empty() {
        props.push(ext("0x684E", "Binary", &b64(&store)));
    }
    let shown = match clean(name) {
        n if n.is_empty() => owner.clone(),
        n => n,
    };
    let made = c.call_one(&format!(
        "<m:CreateItem MessageDisposition=\"SaveOnly\"><m:SavedItemFolderId><t:FolderId Id=\"{}\"/></m:SavedItemFolderId>\
         <m:Items><t:Message><t:ItemClass>{WLINK_CLASS}</t:ItemClass><t:Subject>{}</t:Subject>{}\
         <t:IsAssociated>true</t:IsAssociated></t:Message></m:Items></m:CreateItem>",
        esc(&views),
        esc(&shown),
        props.concat()
    ))?;
    let created = made.find("ItemId").and_then(|i| i.attr("Id")).filter(|i| !i.is_empty()).map(str::to_string);
    // The shortcut is the owner's, whatever the directory makes of the name this session (a
    // server may not resolve X.500 names).
    c.keep_resolved_name(&dn, Some(owner.clone()));
    let after = read_raw(c)?;
    let kept = after.iter().any(|s| {
        s.kind == Some(WLINK_SHARED)
            && address_book_dn(&s.address_book).is_some_and(|d| d.eq_ignore_ascii_case(&dn))
            && group_of(s, &after).eq_ignore_ascii_case(&target.name)
    });
    if !kept {
        if let Some(id) = created {
            let _ =
                c.call_one(&format!("<m:DeleteItem DeleteType=\"HardDelete\"><m:ItemIds><t:ItemId Id=\"{}\"/></m:ItemIds></m:DeleteItem>", esc(&id)));
        }
        return Err(NetError::No("the server didn't keep the calendar in the group".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone's address book entry is read back as the X.500 name it was written with.
    #[test]
    fn an_address_book_entry_reads_back_as_its_name() {
        let dn = "/o=Contoso/ou=Exchange Administrative Group/cn=Recipients/cn=ana";
        assert_eq!(address_book_dn(&address_book_entry(dn)).as_deref(), Some(dn));
    }

    /// The folder type is binary ([MS-OXOCFG] 2.2.9.11, PtypBinary), read and written as such: the
    /// 16 bytes of CLSID_CalendarFolder, little-endian ([MS-DTYP] 2.3.4), in base64.
    #[test]
    fn the_folder_type_is_read_and_written_as_binary() {
        let read = PROPS.iter().find(|(tag, _)| *tag == "0x684F").map(|(_, kind)| *kind);
        let written = create_group_xml("F", "G", &[0u8; 16], &[0x80], 1);
        assert_eq!(read, Some("Binary"), "the read asks the type the write uses");
        let value = crate::imap::base64(&CALENDAR_FOLDER);
        assert_eq!(value, "AngGAAAAAADAAAAAAAAARg==");
        assert!(written.contains(&format!("PropertyTag=\"0x684F\" PropertyType=\"Binary\"/><t:Value>{value}</t:Value>")), "{written}");
    }

    /// An ordinal between two others sorts strictly between them, byte by byte, in at most 16
    /// bytes; none is made where there is no room.
    #[test]
    fn an_ordinal_is_made_between_two_others() {
        let cases: [(Option<&[u8]>, Option<&[u8]>); 8] = [
            (None, Some(&[0x10])),
            (Some(&[0x10]), None),
            (Some(&[0x10]), Some(&[0x30])),
            (Some(&[0x10]), Some(&[0x11])),
            (Some(&[0xff]), None),
            (Some(&[0x7f, 0xff]), Some(&[0x80])),
            (None, Some(&[0x00, 0x01])),
            (Some(&[]), Some(&[0x01])),
        ];
        for (low, high) in cases {
            let x = ordinal_between(low, high).unwrap_or_default();
            assert!(!x.is_empty() && x.len() <= 16, "{low:?} {high:?} gave {x:?}");
            assert!(low.is_none_or(|l| l < x.as_slice()) && high.is_none_or(|h| x.as_slice() < h), "{low:?} {high:?} gave {x:?}");
        }
        assert_eq!(ordinal_between(Some(&[0x10]), Some(&[0x10])), None);
        assert_eq!(ordinal_between(None, Some(&[])), None);
        assert_eq!(ordinal_between(Some(&[0x20]), Some(&[0x10])), None);
        assert_eq!(ordinal_between(Some(&[0u8; 17]), None), None);
        assert_eq!(ordinal_between(Some(&[0xff; 16]), None), None);
    }
}
