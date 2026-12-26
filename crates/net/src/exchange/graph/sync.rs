// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Graph: the sync — the folder list, one folder's messages brought up to date, the server searched, sources, and changes applied.

use std::collections::HashSet;

use quatrelle_model::job::SharedRefusal;
use quatrelle_model::job::transfer::TransferMarks;

use super::*;
use crate::exchange::file_names::Checked;

mod ahead;
mod delta;
mod named;
mod places;
mod whole;
pub use named::files_named;
pub(crate) use places::whereabouts;

/// Refresh the folder list (and the folder ids behind it), with the mailboxes of `shared` that
/// couldn't be listed this time ([`Listed::missed`]) and why ([`Listed::refused`]).
pub fn list_folders(c: &Client, st: &mut State, account: &str, shared: &[String]) -> Result<Listed> {
    let mut boxes = c.mailboxes()?;
    let mut missed = Missed::default();
    let mut refused = Vec::new();
    // Other mailboxes opened here, each under a folder named after it. One this account can't
    // open (no right to it, or gone) is left out, and said; the others still list.
    let mut owner_of_box: HashMap<String, String> = HashMap::new();
    for owner in shared {
        let theirs = c.shared_mailbox(owner);
        // Refused, or nothing under the folder named for it: its folders didn't list. Nothing of
        // it came back is what a mailbox without Full Access to it gives.
        if !theirs.as_ref().is_ok_and(|t| t.len() > 1) {
            missed.shared.push(owner.clone());
            refused.push((owner.clone(), theirs.as_ref().map_or_else(shared_refusal, |_| SharedRefusal::NoAccess)));
        }
        match theirs {
            Ok(theirs) => {
                for b in &theirs {
                    owner_of_box.insert(b.id.clone(), owner.clone());
                }
                boxes.extend(theirs);
            }
            Err(e) => log::warn!("{owner}'s mailbox: {}", quatrelle_model::job::refusal_for_log(&e.to_string())),
        }
    }
    let mut found = jmap::folders(account, &boxes);
    st.mailboxes = found.iter().map(|(f, id)| (f.path.clone(), id.clone())).collect();
    st.owners = found.iter().filter_map(|(f, id)| Some((f.path.clone(), owner_of_box.get(id)?.clone()))).collect();
    jmap::name_special(&mut found, &boxes);
    Ok(Listed { folders: found.into_iter().map(|(f, _)| f).collect(), missed, refused })
}

/// Why Microsoft 365 refused another mailbox, by its answer ([`status_error`]): 403, no right to
/// it (or the sign-in hasn't approved reading other people's mailboxes, which only what it granted
/// tells: [`shared_refusal_granted`]); 404, or no mailbox Graph can reach, no such mailbox.
pub(crate) fn shared_refusal(e: &NetError) -> SharedRefusal {
    match e {
        NetError::No(m) if m.starts_with("HTTP 403") => SharedRefusal::NoAccess,
        NetError::No(m) if m.starts_with("HTTP 404") || m == NO_MAILBOX => SharedRefusal::NotFound,
        _ => SharedRefusal::Unknown,
    }
}

/// A refusal for want of rights, told by what Microsoft's sign-in granted (its scopes, as the
/// token answer gives them): one that didn't grant reading other people's mailboxes
/// (`Mail.ReadWrite.Shared`) has a sign-in to approve. Nothing said granted tells nothing.
pub(crate) fn shared_refusal_granted(why: SharedRefusal, granted: &str) -> SharedRefusal {
    const SHARED: &str = "Mail.ReadWrite.Shared";
    let mut said = granted.split_whitespace().peekable();
    let approved = said.peek().is_none() || said.any(|g| g.rsplit('/').next().is_some_and(|g| g.eq_ignore_ascii_case(SHARED)));
    if why == SharedRefusal::NoAccess && !approved { SharedRefusal::ToApprove } else { why }
}

/// Now, in Unix seconds.
fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Bring one folder's cache up to date: its newest messages, those received in the time kept
/// ([`SyncOptions::since_days`]) when it's limited, as Outlook's Cached Exchange Mode keeps
/// them. Older mail goes, its source with it, at every sync (a folder nothing happened in
/// too), except what a search of the server found: that stays while the folder has it.
pub fn sync_folder(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, opts: &SyncOptions) -> Result<SyncReport> {
    sync_folder_then(c, st, store, account, folder, opts, &mut |_| true)
}

/// Told each time a big folder's list took more of it on the way (the numbers given till then
/// in the state); `false` stops the sync there.
pub type OnTheWay<'a> = dyn FnMut(&mut State) -> bool + 'a;

/// [`sync_folder`], `on_the_way` told as a whole folder comes in.
pub fn sync_folder_then(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    folder: &str,
    opts: &SyncOptions,
    on_the_way: &mut OnTheWay,
) -> Result<SyncReport> {
    // Graph's delta query (issue #460): with a link kept from a sync before, only what changed
    // is asked; else the folder is listed whole, and a first round's link kept for the next.
    let (ask_first, mut report) = match delta::sync(c, st, store, account, folder, opts, on_the_way)? {
        delta::Way::Done(r) => return Ok(r),
        delta::Way::List { first, report } => (first, report),
    };
    let id = st.mailbox(folder)?.to_string();
    let owner = st.owner(folder).map(str::to_string);
    let owner = owner.as_deref();
    // The first delta round runs BEFORE the folder is listed whole: its link then says what
    // changed since before the listing, and the next round re-says what changed during it
    // (applying a change twice is harmless: a message already there is updated, one already
    // gone left alone).
    let first = if !ask_first {
        None
    } else {
        match delta::first_round(c, &id, opts.window, opts.since(now())) {
            // Only its link is kept for after the listing, not what it said.
            Ok(delta::Walk::Done { link, .. }) => Some(link),
            Ok(delta::Walk::Refused(why)) => {
                delta::refused(st, account, &why);
                None
            }
            Ok(delta::Walk::Gone) => None,
            Err(e) => {
                log::warn!("{account}: a first delta round on {folder} failed: {}", quatrelle_model::job::refusal_for_log(&e.to_string()));
                None
            }
        }
    };
    let since = opts.since(now());
    let (listed, (total, unread)) = c.newest(&id, opts.window, since, owner)?;
    let newest: Vec<(String, Flags)> = listed.iter().filter_map(|m| Some((m.get("id")?.as_str()?.to_string(), flags(m)))).collect();
    let mut fs = store.load_folder(account, folder)?;
    if fs.validity != VALIDITY && (fs.validity != 0 || !fs.messages.is_empty()) {
        store.clear_folder(account, folder)?;
        fs = FolderState::default();
        report.reset = true;
    }
    fs.validity = VALIDITY;
    fs.window = opts.window;
    let mut wanted: HashMap<u32, Flags> = newest.iter().map(|(id, f)| Ok((st.number(id)?, f.clone()))).collect::<Result<_>>()?;
    // What each says it is (nothing, when the server wasn't asked or refused to say).
    let said: HashMap<u32, &Value> = listed.iter().filter_map(|m| Some((st.known(m.get("id")?.as_str()?)?, m))).collect();
    // Found by a search of the server past the window: kept while still in the folder.
    let extra = st.found_outside(folder, &fs.messages, &wanted);
    for (found, f) in c.still_in(&id, &extra)? {
        wanted.insert(st.number(&found)?, f);
    }
    st.keep_found(folder, |n| wanted.contains_key(&n));
    // Summaries kept from before they had it learn when the server received them, the time
    // mail kept is measured by: a message whose own date is far older (a forward, mail imported)
    // is listed by the server and stays here, not let go and listed again at each sync.
    let received_of: HashMap<u32, i64> = listed.iter().filter_map(|m| Some((st.known(m.get("id")?.as_str()?)?, received(m)?))).collect();
    for m in fs.messages.iter_mut().filter(|m| m.received == 0) {
        if let Some(r) = received_of.get(&m.key.uid) {
            m.received = *r;
        }
    }
    // Past the window, or older than the time kept: gone, with its source.
    let old = |m: &Summary| since.is_some_and(|t| m.received_at() < t) && !st.was_found(folder, m.key.uid);
    let (kept, gone): (Vec<Summary>, Vec<Summary>) =
        std::mem::take(&mut fs.messages).into_iter().partition(|m| wanted.contains_key(&m.key.uid) && !old(m));
    for m in &gone {
        store.remove_body(&m.key);
    }
    report.removed += gone.len();
    fs.messages = kept;
    for m in &mut fs.messages {
        if let Some(f) = wanted.get(&m.key.uid) {
            report.changed += usize::from(take_flags(m, f));
        }
        if let Some(what) = said.get(&m.key.uid) {
            report.changed += usize::from(take_kind(m, kind_of(what)) | take_votes(m, what));
        }
    }
    let missing: Vec<String> = newest.iter().filter(|(id, _)| st.known(id).is_none_or(|n| fs.find(n).is_none())).map(|(id, _)| id.clone()).collect();
    // Small gap: per-message GETs with internet headers. Big gap: reuse the listing entries.
    let mut details = if missing.len() <= FEW { c.headers(&missing, owner)? } else { Vec::new() };
    // (One the server didn't give, too busy past its retries, comes as listed: a delta link past
    // it wouldn't say it again.)
    let came: HashSet<&str> = details.iter().filter_map(|m| m["id"].as_str()).collect();
    let as_listed: HashSet<&str> = missing.iter().map(String::as_str).filter(|i| !came.contains(i)).collect();
    let more: Vec<Value> = listed.iter().filter(|m| m["id"].as_str().is_some_and(|i| as_listed.contains(i))).cloned().collect();
    details.extend(more);
    for m in details {
        let Some(id) = m.get("id").and_then(Value::as_str) else { continue };
        let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity: VALIDITY, uid: st.number(id)? };
        if fs.find(key.uid).is_some() {
            continue;
        }
        fs.messages.push(message_summary(&m, key));
        report.new += 1;
    }
    sort_newest_first(&mut fs.messages);
    fs.uid_next = fs.messages.iter().map(|m| m.key.uid).max().unwrap_or(0).saturating_add(1);
    store.save_folder(account, folder, &fs)?;
    // The listing succeeded: the first round's link is kept for the next sync (before the
    // downloads: one that fails doesn't have the folder listed again).
    if let Some(link) = first {
        let of = (opts.window == usize::MAX).then_some(quatrelle_jmap::LinkOf::TimeKept);
        delta::keep_link(st, &id, link, opts.since_days, of);
    }
    report.fetched = prefetch(c, st, store, account, folder, &mut fs, opts)?;
    report.total = total;
    report.unread = unread;
    Ok(report)
}

/// The flags the server says of a message kept here; whether they changed. Its categories as
/// [`quatrelle_model::Flags::take_server_categories`] takes them; replied to (to all, or not) or forwarded, the last of them, once the server
/// says one (as over EWS).
fn take_flags(m: &mut Summary, f: &Flags) -> bool {
    let mut next = m.flags.clone();
    next.seen = f.seen;
    next.flagged = f.flagged;
    next.draft = f.draft;
    // Graph's one flag status: complete, and when; its dates too, which Graph keeps
    // (`message.flag.startDateTime`, `dueDateTime`), and no reminder.
    next.set_keyword(quatrelle_model::FOLLOW_UP_COMPLETE, f.follow_up_complete());
    next.completed = f.completed;
    next.follow_up = f.follow_up.clone();
    if f.answered || f.forwarded {
        (next.answered, next.forwarded, next.acted) = (f.answered, f.forwarded, f.acted);
        next.set_keyword(quatrelle_model::REPLIED_ALL, f.replied_all());
    }
    super::sorting::take(&mut next, f);
    let changed = next != m.flags;
    m.flags = next;
    changed
}

/// What the server says a message is, for mail kept from before it was read here; whether that
/// changed. Ordinary, or not said, never undoes one.
fn take_kind(m: &mut Summary, (kind, smime): (MessageKind, Smime)) -> bool {
    let next = (m.kind.told_by_server(kind), if m.smime.is_none() { smime } else { m.smime });
    let changed = next != (m.kind, m.smime);
    (m.kind, m.smime) = next;
    changed
}

/// A message's list entry from its details.
pub(super) fn message_summary(m: &Value, key: MessageKey) -> Summary {
    let received = m.get("receivedDateTime").and_then(Value::as_str).and_then(jmap::utc_date).unwrap_or(0);
    let mut s = mime::summary_from_header(&header_block(m), key, flags(m), 0, received);
    s.preview = m.get("bodyPreview").and_then(Value::as_str).map(mime::preview).unwrap_or_default();
    s.has_attachments = m.get("hasAttachments").and_then(Value::as_bool).unwrap_or(false);
    s.voting = voting_choices(m);
    s.vote = vote_of(m);
    let number = extended(m, "0x0036").and_then(|n| n.trim().parse::<i64>().ok());
    s.sensitivity = number.map(Sensitivity::from_number).unwrap_or(s.sensitivity);
    s.expires = extended(m, "0x0015").and_then(jmap::utc_date).map(expiry).filter(|t| *t != 0).unwrap_or(s.expires);
    let (kind, smime) = kind_of(m);
    s.kind = kind;
    if s.smime.is_none() {
        s.smime = smime;
    }
    s
}

/// The messages of `folder` the server finds for a search (issue #4), the newest `cap` of them:
/// its words through `$search` (KQL), or, with none, its read and flag conditions through
/// `$filter`. Those not kept yet come into its list and stay there past the window while the
/// folder has them; one found by its files' names, once they say so ([`named`]). Their keys, how
/// many came in, and the names told.
pub fn find_on_server(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    folder: &str,
    query: &WordQuery,
    cap: usize,
) -> Result<(Vec<MessageKey>, usize, Checked)> {
    let id = st.mailbox(folder)?.to_string();
    if store.load_folder(account, folder)?.validity != VALIDITY {
        return Ok(Default::default());
    }
    let cap = cap.min(jmap::FOUND_MAX);
    let ask = if query.text.is_empty() {
        let mut f = Vec::new();
        if let Some(u) = query.unread {
            f.push(format!("isRead eq {}", !u));
        }
        if let Some(on) = query.flagged {
            f.push(format!("flag/flagStatus {} 'flagged'", if on { "eq" } else { "ne" }));
        }
        if let Some(a) = query.attachment {
            f.push(format!("hasAttachments eq {a}"));
        }
        format!("$filter={}", http::pct(&f.join(" and ")))
    } else {
        format!("$search={}", http::pct(&format!("\"{}\"", query.text.replace('"', "\\\""))))
    };
    let list = format!("/me/mailFolders/{}/messages?{ask}&$select={HEADER_FIELDS}", seg(&id));
    let (found, names) = match &query.names {
        Some(asked) => named::find(c, st, store, (account, folder), &list, query, asked, cap)?,
        None => {
            let mut found = c.all(&format!("{list}&$top={}", cap.clamp(1, 1000)), cap)?;
            found.retain(|m| query.admits(&flags(m), m.get("hasAttachments").and_then(Value::as_bool).unwrap_or(false)));
            (found, Checked::default())
        }
    };
    let (keys, new) = bring_in(st, store, account, folder, &found)?;
    Ok((keys, new, names))
}

/// Of the messages `ids`, those still in `folder`, brought into its list past the window as a
/// search does ([`find_on_server`]), [`jmap::FOUND_MAX`] at most: their keys.
pub(crate) fn bring_still_in(c: &Client, st: &mut State, store: &Store, account: &str, folder: &str, ids: &[String]) -> Result<Vec<MessageKey>> {
    let at = st.mailbox(folder)?.to_string();
    let owner = st.owner(folder).map(str::to_string);
    let still = c.still_in_of(&who(owner.as_deref()), &at, ids.get(..jmap::FOUND_MAX).unwrap_or(ids))?;
    let there = c.headers(&still.into_iter().map(|(id, _)| id).collect::<Vec<_>>(), owner.as_deref())?;
    Ok(bring_in(st, store, account, folder, &there)?.0)
}

/// The messages `found` of `folder` put in its list when they aren't yet: their keys, and how
/// many came in.
fn bring_in(st: &mut State, store: &Store, account: &str, folder: &str, found: &[Value]) -> Result<(Vec<MessageKey>, usize)> {
    let mut fs = store.load_folder(account, folder)?;
    if fs.validity != VALIDITY {
        return Ok((Vec::new(), 0));
    }
    let mut numbers = Vec::new();
    let mut new = 0;
    for m in found {
        let Some(mid) = m.get("id").and_then(Value::as_str) else { continue };
        let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity: VALIDITY, uid: st.number(mid)? };
        numbers.push(key.uid);
        if fs.find(key.uid).is_none() {
            fs.messages.push(message_summary(m, key));
            new += 1;
        }
    }
    st.add_found(folder, &numbers);
    if new > 0 {
        sort_newest_first(&mut fs.messages);
        fs.uid_next = fs.messages.iter().map(|m| m.key.uid).max().unwrap_or(0).saturating_add(1);
        store.save_folder(account, folder, &fs)?;
    }
    Ok((numbers.iter().filter_map(|n| fs.find(*n).map(|m| m.key.clone())).collect(), new))
}

/// The newest sources, downloaded with the folder's list; how many came.
fn prefetch(c: &Client, st: &State, store: &Store, account: &str, folder: &str, fs: &mut FolderState, opts: &SyncOptions) -> Result<usize> {
    let cap = ahead_cap(opts);
    let wanted: Vec<(MessageKey, String)> = fs
        .messages
        .iter()
        .take(opts.prefetch)
        .filter(|m| worth_ahead(m, opts, cap) && !store.has_body(&m.key))
        .filter_map(|m| Some((m.key.clone(), st.sure_id(m.key.uid)?)))
        .collect();
    if wanted.is_empty() {
        return Ok(0);
    }
    // The same messages the sync just kept, a few of them filled in.
    ahead::download_into(c, st, store, (account, folder), fs, &wanted, (cap, ahead::lanes_beside(opts.parallel)))
}

/// The largest source kept ahead of reading: none when every message kept is downloaded whole.
fn ahead_cap(opts: &SyncOptions) -> Option<usize> {
    (!opts.full).then(|| usize::try_from(opts.prefetch_max_bytes).unwrap_or(usize::MAX))
}

/// Whether a message's source is downloaded ahead of reading. Graph lists no sizes: unless all
/// of it is downloaded in the end, mail with attachments waits until it's opened, and so does
/// one already found larger than `cap`.
fn worth_ahead(m: &Summary, opts: &SyncOptions, cap: Option<usize>) -> bool {
    opts.full || (!m.has_attachments && cap.is_none_or(|cap| m.size == 0 || usize::try_from(m.size).is_ok_and(|s| s <= cap)))
}

/// Whole downloads in the background, a few at a time while nothing else is asked: at most
/// `budget` sources of the folder's cached messages not downloaded yet, the newest first. With
/// [`SyncOptions::full`] every one comes, whatever its size, mail with attachments too; without
/// it, those the folder's sync would download ahead ([`worth_ahead`]). How many of its cached
/// messages are still to download after it (one the server won't give stays among them).
pub(crate) fn download_ahead(c: &Client, st: &State, store: &Store, account: &str, folder: &str, opts: &SyncOptions, budget: usize) -> Result<usize> {
    let mut fs = store.load_folder(account, folder)?;
    if fs.validity != VALIDITY {
        return Ok(0);
    }
    let cap = ahead_cap(opts);
    // One look at the folder's sources, not one per message (a folder may keep 100,000).
    let mut have: HashSet<u32> = store.cached_bodies(account, folder, VALIDITY).into_iter().collect();
    let to_get = |m: &Summary, have: &HashSet<u32>| !have.contains(&m.key.uid) && worth_ahead(m, opts, cap) && st.sure_id(m.key.uid).is_some();
    let wanted: Vec<(MessageKey, String)> =
        fs.messages.iter().filter(|m| to_get(m, &have)).take(budget).filter_map(|m| Some((m.key.clone(), st.sure_id(m.key.uid)?))).collect();
    if !wanted.is_empty() {
        ahead::download_into(c, st, store, (account, folder), &mut fs, &wanted, (cap, ahead::LANES))?;
        have.extend(wanted.iter().filter(|(k, _)| store.has_body(k)).map(|(k, _)| k.uid));
    }
    Ok(fs.messages.iter().filter(|m| to_get(m, &have)).count())
}

/// Download one message's source (and cache it), with its summary as its folder now has it, filled
/// from it ([`crate::sync::keep_source`]); one cached already comes as it is, with no summary.
pub fn fetch_body(c: &Client, st: &State, store: &Store, key: &MessageKey) -> Result<(Vec<u8>, Option<Summary>)> {
    if let Some(raw) = store.read_body(key) {
        return Ok((raw, None));
    }
    let id = st.id(key.uid).filter(|_| key.validity == VALIDITY).ok_or_else(|| NetError::No("the message is no longer on the server".into()))?;
    let raw = c.download(&id, st.owner(&key.folder))?;
    let filled = crate::sync::keep_source(store, key, &raw)?;
    Ok((raw, filled))
}

/// What the server says these messages of one mailbox are ([`State::checked`]), and why it didn't
/// say of the first it said nothing sure of.
pub fn marks(c: &Client, ids: &[String], owner: Option<&str>) -> Result<(quatrelle_jmap::Said, Option<NetError>)> {
    let key = MessageKey { account: String::new(), folder: String::new(), validity: VALIDITY, uid: 0 };
    let (mut said, mut unsaid) = (quatrelle_jmap::Said::new(), None);
    for (id, (status, body)) in ids.iter().zip(c.headers_each(ids, owner)?) {
        if status == 200 && body.get("id").is_some_and(Value::is_string) {
            said.push((id.clone(), Some(jmap::mark_of(&message_summary(&body, key.clone())))));
        } else if places::not_there(status, &body) {
            said.push((id.clone(), None));
        } else {
            unsaid.get_or_insert(places::untold(status, &body));
        }
    }
    Ok((said, unsaid))
}

/// The voting buttons on a message (its `PidLidVerbStream`, when asked for).
fn voting_choices(m: &Value) -> Vec<String> {
    m.get("singleValueExtendedProperties")
        .and_then(Value::as_array)
        .and_then(|props| props.iter().find(|p| p.get("id").and_then(Value::as_str).is_some_and(|id| id.to_ascii_lowercase().ends_with("id 0x8520"))))
        .and_then(|p| p.get("value").and_then(Value::as_str))
        .and_then(|v| crate::ews::unb64(v.trim()))
        .map(|b| voting::choices(&b))
        .unwrap_or_default()
}

/// The choice a vote carries (its `PidLidVerbResponse`, when asked for).
fn vote_of(m: &Value) -> String {
    m.get("singleValueExtendedProperties")
        .and_then(Value::as_array)
        .and_then(|props| props.iter().find(|p| p.get("id").and_then(Value::as_str).is_some_and(|id| id.to_ascii_lowercase().ends_with("id 0x8524"))))
        .and_then(|p| p.get("value").and_then(Value::as_str))
        .map(voting::answer)
        .unwrap_or_default()
}

/// The voting buttons and the vote the server says of mail kept from before they were asked for
/// with a listing; whether that changed. Not said, what's kept stays.
fn take_votes(m: &mut Summary, said: &Value) -> bool {
    let (voting, vote) = (voting_choices(said), vote_of(said));
    let changed = (m.voting.is_empty() && !voting.is_empty()) || (m.vote.is_empty() && !vote.is_empty());
    if m.voting.is_empty() {
        m.voting = voting;
    }
    if m.vote.is_empty() {
        m.vote = vote;
    }
    changed
}

/// Vote on a message (see [`Client::vote`]).
pub fn vote(c: &Client, st: &State, key: &MessageKey, choice: &str, subject: &str) -> Result<()> {
    let id = st.id(key.uid).filter(|_| key.validity == VALIDITY).ok_or_else(|| NetError::No("the message is no longer on the server".into()))?;
    c.vote(&id, choice, subject, st.owner(&key.folder))
}

/// Why a received message's subject wasn't changed on Microsoft 365 (issue #392): from 31
/// December 2026 Microsoft asks for a permission an administrator grants.
pub const SUBJECT_REFUSED: &str =
    "Microsoft 365 needs an administrator's permission before Quatrelle can change a received message's subject; the message is as it was";
/// Why it wasn't changed when Microsoft 365 refuses the change itself.
pub const SUBJECT_UNCHANGEABLE: &str = "Microsoft 365 wouldn't change this message's subject; the message is as it was";

/// Copy one message into the folder `to` of its mailbox, asked once: an answer lost on the way is
/// [`NetError::Unconfirmed`]. One gone from the server is passed over; into another mailbox,
/// refused as a move is ([`between`]).
pub(crate) fn copy_message(c: &Client, st: &State, key: &MessageKey, to: &str) -> Result<()> {
    let dest = st.mailbox(to)?.to_string();
    if !between::one_mailbox(st.owner(&key.folder), st.owner(to)) {
        return Err(NetError::Refused(between::COPY_BETWEEN_REFUSED.into()));
    }
    let id = st.id(key.uid).filter(|_| key.validity == VALIDITY).ok_or_else(|| NetError::No("a message is no longer on the server".into()))?;
    let body = serde_json::to_vec(&json!({"destinationId": dest})).map_err(|e| NetError::Protocol(e.to_string()))?;
    match c.post_item_once(&format!("{}/messages/{}/copy", who(st.owner(&key.folder)), seg(&id)), body) {
        Err(NetError::Gone(_)) => Ok(()),
        r => r.map(drop),
    }
}

/// The messages of the folder `path` with the Message-ID `mid` (no angle brackets), a hundred at
/// most, with what tells them apart.
pub(crate) fn like(c: &Client, st: &State, path: &str, mid: &str) -> Result<Vec<jmap::Found>> {
    c.like(&who(st.owner(path)), st.mailbox(path)?, &format!("<{mid}>"))
}

/// Apply one change on the server.
pub fn apply_remote(c: &Client, st: &State, op: &Op) -> Result<()> {
    // Each message by its id, in its own mailbox (another one opened here is under `/users`).
    let ids = |keys: &[MessageKey]| -> Vec<(String, String)> {
        keys.iter().filter(|k| k.validity == VALIDITY).filter_map(|k| Some((st.id(k.uid)?, k.folder.clone()))).collect()
    };
    let at = |folder: &str| who(st.owner(folder));
    let patch_all = |keys: &[MessageKey], patch: Value| -> Result<()> {
        let reqs: Vec<(&str, String, Option<Value>)> =
            ids(keys).into_iter().map(|(id, f)| ("PATCH", format!("{}/messages/{}", at(&f), seg(&id)), Some(patch.clone()))).collect();
        flags::patch_all(c, reqs)
    };
    match op {
        Op::SetKeyword { keys, keyword, on, name } if keyword.eq_ignore_ascii_case(quatrelle_model::OTHER) => {
            super::sorting::set_other(c, ids(keys).into_iter().map(|(id, f)| (at(&f), id)).collect(), *on, name.as_deref())
        }
        Op::SetKeyword { keys, on, name: Some(name), .. } => {
            super::sorting::set_category(c, ids(keys).into_iter().map(|(id, f)| (at(&f), id)).collect(), name, *on)
        }
        Op::SetFlag { keys, .. } | Op::SetKeyword { keys, .. } | Op::SetFollowUp { keys, .. } => match flag_patch(op) {
            Some(patch) => patch_all(keys, patch),
            // Answered and forwarded are Exchange's to set; a pin stays on this computer; and a
            // follow-up's reminder has nowhere to go (it stays here).
            None => Ok(()),
        },
        // Within one mailbox, Graph moves it; into another, the whole move is refused before
        // anything moves: no copy Graph files there is the message ([`between`]).
        Op::Move { keys, to } => {
            let dest = st.mailbox(to)?.to_string();
            let (within, between): (Vec<_>, Vec<_>) =
                ids(keys).into_iter().filter(|(_, from)| from != to).partition(|(_, from)| between::one_mailbox(st.owner(from), st.owner(to)));
            between::refuse_between(&between)?;
            let reqs: Vec<(&str, String, Option<Value>)> = within
                .into_iter()
                .map(|(id, f)| ("POST", format!("{}/messages/{}/move", at(&f), seg(&id)), Some(json!({"destinationId": dest}))))
                .collect();
            c.batch_ok(&reqs)
        }
        // Changed where it is, as Exchange does (issue #392); refused (403) where Microsoft asks
        // for the permission an administrator grants, or (400) where it won't change it: said in
        // Quatrelle's words (translated), what the server said only in the log.
        Op::SetSubject { key, subject, .. } => patch_all(std::slice::from_ref(key), json!({ "subject": crate::ews::exchange_subject(subject) }))
            .map_err(|e| match e {
                NetError::No(m) if m.starts_with("HTTP 403") => {
                    log::warn!("{}: subject refused: {m}", key.account);
                    NetError::No(SUBJECT_REFUSED.into())
                }
                NetError::No(m) if m.starts_with("HTTP 400") => {
                    log::warn!("{}: subject refused: {m}", key.account);
                    NetError::No(SUBJECT_UNCHANGEABLE.into())
                }
                e => e,
            }),
        // `DELETE` leaves it recoverable, Quatrelle's own tidying of drafts too (`tidy`): where
        // EWS purges that, Graph's `permanentDelete` would, but it isn't used yet.
        // Not asked of Graph (its mail deleted in another mailbox goes as it always has): nothing
        // goes, and the engine asks before deleting it for good.
        Op::MoveToDeletedItems { .. } => Err(NetError::No("only Exchange puts mail in another mailbox's Deleted Items".into())),
        // The worker's go by `copy_mail`, which finds a lost answer's copies.
        Op::Copy { keys, to, .. } => keys.iter().try_for_each(|k| copy_message(c, st, k, to)),
        Op::Expunge { keys, .. } => {
            let reqs: Vec<(&str, String, Option<Value>)> =
                ids(keys).into_iter().map(|(id, f)| ("DELETE", format!("{}/messages/{}", at(&f), seg(&id)), None)).collect();
            c.batch_ok(&reqs)
        }
        Op::CreateFolder { path } => {
            let (parent, name) = split_path(st, path)?;
            let me = at(path);
            let url = parent.map_or_else(|| format!("{me}/mailFolders"), |p| format!("{me}/mailFolders/{}/childFolders", seg(&p)));
            c.post(&url, &json!({"displayName": name})).map(|_| ())
        }
        Op::RenameFolder { from, to } => {
            let id = st.mailbox(from)?.to_string();
            let (old_parent, _) = split_path(st, from)?;
            let (parent, name) = split_path(st, to)?;
            let mut id = id;
            if parent != old_parent {
                let dest = parent.clone().unwrap_or_else(|| "msgfolderroot".into());
                let moved = c.post(&format!("{}/mailFolders/{}/move", at(from), seg(&id)), &json!({"destinationId": dest}))?;
                id = moved.get("id").and_then(Value::as_str).unwrap_or(&id).to_string();
            }
            let body = serde_json::to_vec(&json!({"displayName": name})).map_err(|e| NetError::Protocol(e.to_string()))?;
            c.send_raw("PATCH", &format!("{}/mailFolders/{}", at(from), seg(&id)), "application/json", body).map(|_| ())
        }
        Op::DeleteFolder { path } => {
            let id = st.mailbox(path)?.to_string();
            c.send_raw("DELETE", &format!("{}/mailFolders/{}", at(path), seg(&id)), "application/json", Vec::new()).map(|_| ())
        }
        Op::EmptyFolder { path } => c.empty(st.mailbox(path)?, st.owner(path)),
        // An archive policy is on-premises Exchange's (EWS).
        Op::SetArchiveTag { .. } => Ok(()),
        // The account's own calendars, by the ids the server gave them; the calendars are read
        // again after (the worker's journal does it).
        Op::CreateCalendar { name } => c.post("/me/calendars", &json!({"name": name})).map(drop),
        Op::RenameCalendar { calendar, name } => {
            let calendar = graph_calendar(calendar)?;
            let body = serde_json::to_vec(&json!({"name": name})).map_err(|e| NetError::Protocol(e.to_string()))?;
            c.send_raw("PATCH", &format!("/me/calendars/{}", seg(calendar)), "application/json", body).map(drop)
        }
        // Gone already (deleted in Outlook meanwhile): what was asked is done.
        Op::DeleteCalendar { calendar } => match c.delete_item(&format!("/me/calendars/{}", seg(graph_calendar(calendar)?))) {
            Err(e) if crate::gone(&e) => Ok(()),
            r => r.map(drop),
        },
        // Microsoft 365's calendar groups: made, renamed and deleted there. Graph keeps no order
        // for them, and can't move an existing calendar from one to another: those are refused
        // with the reason, and the pane greys them.
        Op::CreateCalendarGroup { name } => c.post("/me/calendarGroups", &json!({"name": name})).map(drop),
        Op::RenameCalendarGroup { group, name } => {
            let id = graph_group(c, group)?;
            let body = serde_json::to_vec(&json!({"name": name})).map_err(|e| NetError::Protocol(e.to_string()))?;
            c.send_raw("PATCH", &format!("/me/calendarGroups/{}", seg(&id)), "application/json", body).map(drop)
        }
        Op::DeleteCalendarGroup { group } => {
            let id = graph_group(c, group)?;
            // What Graph makes of a non-empty group's calendars on a real account isn't known:
            // nothing is risked, as the pane refuses it too.
            let calendars = c.all(&format!("/me/calendarGroups/{}/calendars?$top=1&$select=id", seg(&id)), 1)?;
            if !calendars.is_empty() {
                return Err(NetError::No("a calendar group that still holds calendars can't be deleted here".into()));
            }
            match c.delete_item(&format!("/me/calendarGroups/{}", seg(&id))) {
                Err(e) if crate::gone(&e) => Ok(()),
                r => r.map(drop),
            }
        }
        Op::MoveCalendarGroup { .. } => Err(NetError::No("Microsoft 365 keeps no order for calendar groups".into())),
        Op::MoveCalendarToGroup { .. } => Err(NetError::No("Microsoft 365 can't move a calendar between groups".into())),
    }
}

/// A calendar id Graph gave: someone else's by address, a public folder's, one kept on this
/// computer or one subscribed to by its link refused without asking the server.
fn graph_calendar(calendar: &str) -> Result<&str> {
    use quatrelle_model::pim::{LOCAL, is_web_calendar, shared_calendar_owner};
    let foreign = calendar.is_empty() || calendar == LOCAL || calendar.starts_with("public:") || is_web_calendar(calendar);
    if foreign || shared_calendar_owner(calendar).is_some() {
        return Err(NetError::No("that calendar isn't one Microsoft 365 keeps for the account".into()));
    }
    Ok(calendar)
}

/// A calendar group's id, from the name Graph gives it.
fn graph_group(c: &Client, name: &str) -> Result<String> {
    let groups = c.all("/me/calendarGroups?$top=50&$select=id,name", 50)?;
    groups
        .iter()
        .find(|g| g.get("name").and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(name)))
        .and_then(|g| g.get("id").and_then(Value::as_str))
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or_else(|| NetError::No("no calendar group with that name".into()))
}

/// The parent folder id (`None` at the top) and the leaf name of a folder path.
fn split_path(st: &State, path: &str) -> Result<(Option<String>, String)> {
    match path.rsplit_once('/') {
        Some((parent, leaf)) => Ok((Some(st.mailbox(parent)?.to_string()), utf7::decode(leaf))),
        None => Ok((None, utf7::decode(path))),
    }
}

/// Store a draft in a folder.
pub fn append(c: &Client, st: &State, folder: &str, raw: &[u8]) -> Result<String> {
    c.import(raw, Some(st.mailbox(folder)?), st.owner(folder))
}

/// File a message in a folder as mail received and read (not a draft).
pub fn append_received(c: &Client, st: &State, folder: &str, raw: &[u8]) -> Result<String> {
    c.import_received(raw, st.mailbox(folder)?, st.owner(folder))
}

/// A message brought from another account filed in `folder` with its marks, as received when it
/// was: its id, or how it goes on (`going`: what was begun).
pub(crate) fn file_transfer(
    c: &Client,
    st: &State,
    folder: &str,
    raw: &[u8],
    marks: &TransferMarks,
    going: &mut super::Going,
) -> Result<super::Filing> {
    c.import_transfer(raw, st.mailbox(folder)?, st.owner(folder), marks, going)
}

/// Whether nothing unfinished is left of the message `raw` brought to `folder`, now it's given up.
pub(crate) fn tidied(c: &Client, st: &State, folder: &str, raw: &[u8]) -> bool {
    st.mailbox(folder).is_ok_and(|to| c.tidied(raw, to, st.owner(folder)))
}

/// Whether `folder` has the message `id`, with this Message-ID when it has one, and not as a
/// draft unless it is one.
pub(crate) fn filed_there(c: &Client, st: &State, folder: &str, id: &str, mid: Option<&str>, draft: bool) -> Result<bool> {
    c.is_there(st.mailbox(folder)?, st.owner(folder), id, mid, draft)
}

/// How many files the message `id` of `folder` has.
pub(crate) fn files_there(c: &Client, st: &State, folder: &str, id: &str) -> Result<usize> {
    c.files_in(&format!("{}/messages/{}", who(st.owner(folder)), seg(id)))
}

/// The source of the message `id` of `folder`, as the server writes it.
pub(crate) fn source_there(c: &Client, st: &State, folder: &str, id: &str) -> Result<Vec<u8>> {
    c.download(id, st.owner(folder))
}

/// Send a message. The MIME source names the recipients for Exchange, so anyone only on the
/// envelope (Bcc) goes into a `Bcc:` header, which Exchange removes before delivery.
///
/// With something Graph has a field of its own for ([`options::asked`]), it's made as a draft,
/// given it, and sent once.
pub fn send(c: &Client, raw: &[u8], recipients: &[String], receipt: bool) -> Result<()> {
    let raw = crate::exchange::delayed::with_bcc(raw, recipients)?;
    match options::asked(&raw, receipt) {
        Some(asked) => options::send(c, &raw, &asked),
        None => c.send_mime(&raw),
    }
}
