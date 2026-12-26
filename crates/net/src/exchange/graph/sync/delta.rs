// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A folder brought up to date by Graph's delta queries (issue #460): its first sync lists its
//! newest window through one, whose link then says what changed since, each sync (nothing, most
//! of the time), where every sync listed the whole window again: minutes at each start on a big
//! mailbox, and a change elsewhere seen only once the sync came round to its folder.

use std::collections::{HashMap, HashSet};

use quatrelle_jmap::LinkOf;

use super::*;

/// Preferences sent with a delta query's pages: [`PREFER`]'s, and pages as big as a listing's
/// (Graph's own are of 10 messages).
const DELTA_PREFER: &str = "IdType=\"ImmutableId\", outlook.timezone=\"UTC\", odata.maxpagesize=1000";
/// Pages of one delta round, at most: a bound on the round's time (a big window's first round
/// is in pages of 10).
const DELTA_PAGES: usize = 1_000;
/// Changes one delta round says, at most (four times the window, the most a filtered round
/// brings in): past it, this folder alone is listed again — the delta queries aren't cut for
/// the whole account.
const DELTA_MAX: usize = 20_000;
/// The biggest window a first round brings in: a delta query filtered by when mail came says
/// 5,000 messages at most (Microsoft's documentation). A bigger one is listed whole, as before,
/// but for Keep all messages (no window, [`usize::MAX`]): one round of the whole folder,
/// unfiltered, which a delta query says however big ([`whole`]).
pub(super) const DELTA_WINDOW: usize = 5_000;

/// How a delta round ended.
#[derive(Debug)]
pub(super) enum Walk {
    /// What it said: the messages new or changed, the ids of those gone, and the link to ask
    /// next.
    Done { items: Vec<Value>, gone: Vec<String>, link: String },
    /// The link is no longer good (Graph forgets them): the folder is listed again.
    Gone,
    /// The server doesn't do delta queries as asked, and why: its folders are listed whole.
    Refused(String),
}

/// How a folder is brought up to date.
pub(super) enum Way {
    /// It was, by what a delta query said.
    Done(SyncReport),
    /// It's to be listed, after a first delta round when `first`; what `report` has came in
    /// already.
    List { first: bool, report: SyncReport },
}

/// [`super::sync_folder`]'s work by a delta query. When a link is kept for the folder, what
/// changed is applied to the cache, and the link to ask next kept; a folder that keeps every
/// message is brought in by one round of all of it ([`whole`]). Otherwise the folder is listed.
pub(super) fn sync(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    folder: &str,
    opts: &SyncOptions,
    on_the_way: &mut OnTheWay,
) -> Result<Way> {
    let id = st.mailbox(folder)?.to_string();
    let every = opts.window == usize::MAX;
    if !every {
        st.drop_round(&id);
    }
    let list = |first| Way::List { first, report: SyncReport::default() };
    if st.delta_refused || (opts.window > DELTA_WINDOW && !every) || st.owner(folder).is_some() {
        // (A link of a smaller window's, from before, isn't asked of the list kept now. A
        // folder of another mailbox is listed whole, as before: its id is not under `/me`.)
        st.drop_delta(&id);
        return Ok(list(false));
    }
    // What changed is asked of a list filled from this server, as big as is wanted now, and with
    // the age of mail kept then (a folder asked to keep more, or another age, is listed again).
    let fs = store.load_folder(account, folder)?;
    let of = st.delta_of.get(&id).copied();
    let kept_then = st.delta_since.get(&id).copied();
    let covers = match of {
        None => !every && kept_then == Some(opts.since_days),
        Some(of) => {
            // (Less time kept: what's older now leaves the list.)
            let within = kept_then.is_some_and(|was| was == opts.since_days || (opts.since_days != 0 && (was == 0 || was > opts.since_days)));
            every && fs.window == usize::MAX && within && (of == LinkOf::Whole || fs.messages.len() <= DELTA_WINDOW)
        }
    };
    // A list from before summaries knew when the server received its mail (received 0), with an
    // age kept, is listed whole once to learn them — a delta round says only what changed.
    let learned = opts.since_days == 0 || of == Some(LinkOf::Whole) || fs.messages.iter().all(|m| m.received != 0);
    // (Nor does a link kept before categories and Other were asked for say them.)
    let learned = learned && st.delta_sorts.contains(&id);
    let current =
        fs.validity == VALIDITY && fs.window >= opts.window && (every || fs.window != usize::MAX) && covers && learned && !st.lost_any(&fs.messages);
    drop(fs);
    if let Some(link) = st.deltas.get(&id).filter(|_| current).cloned() {
        match walk(c, link)? {
            Walk::Done { items, gone, link } => {
                if let Some(r) = apply(c, st, store, account, folder, &id, opts, items, gone, (link, of))? {
                    return Ok(Way::Done(r));
                }
                // Mail left a window older mail would fill: listed whole, a new link kept.
            }
            Walk::Gone => {}
            Walk::Refused(why) => {
                refused(st, account, &why);
                return Ok(list(false));
            }
        }
    }
    st.drop_delta(&id);
    // Every message of the time kept, few enough for a round to say by date: only those are asked
    // for. Otherwise the whole folder is, once.
    if !every || time_kept_is_small(c, &id, opts.since(super::now()))? {
        return Ok(list(true));
    }
    let mut report = SyncReport::default();
    match whole::sync(c, st, store, whole::Place { account, folder, id: &id }, opts, &mut report, on_the_way)? {
        Some(()) => Ok(Way::Done(report)),
        None => Ok(Way::List { first: false, report }),
    }
}

/// Whether mail kept for a time is no more than a delta query asked by date says.
fn time_kept_is_small(c: &Client, id: &str, since: Option<i64>) -> Result<bool> {
    if since.is_none_or(|t| t <= 0) {
        return Ok(false);
    }
    match c.has_beyond(id, DELTA_WINDOW, since) {
        Err(NetError::No(_)) => Ok(false),
        r => r.map(|beyond| !beyond),
    }
}

/// The server doesn't do delta queries as asked: its folders are listed whole on this run.
pub(super) fn refused(st: &mut State, account: &str, why: &str) {
    log::info!("{account}: Microsoft Graph refused a delta query ({why}); folders are listed whole");
    st.refuse_deltas();
}

/// The link to ask folder `id` next, kept with the age of mail kept then and what it says the
/// changes of; those of folders no longer listed forgotten.
pub(super) fn keep_link(st: &mut State, id: &str, link: String, since_days: u32, of: Option<LinkOf>) {
    st.keep_delta(id, link, since_days, of);
    let listed: HashSet<String> = st.mailboxes.values().cloned().collect();
    st.deltas.retain(|folder, _| listed.contains(folder));
    st.delta_since.retain(|folder, _| listed.contains(folder));
    st.delta_of.retain(|folder, _| listed.contains(folder));
    st.delta_sorts.retain(|folder| listed.contains(folder));
}

/// Apply what a delta round said to the folder's cache: those gone out, those new or changed in
/// (their flags, what they are), the counts, the newest sources brought in ahead. The link to ask
/// next is kept; those of folders no longer listed forgotten. `None`, the cache untouched: mail
/// left a window the server has older mail to fill, which the link never says (it asks from the
/// window's oldest on): the folder is to be listed whole.
fn apply(
    c: &Client,
    st: &mut State,
    store: &Store,
    account: &str,
    folder: &str,
    id: &str,
    opts: &SyncOptions,
    items: Vec<Value>,
    gone: Vec<String>,
    (link, of): (String, Option<LinkOf>),
) -> Result<Option<SyncReport>> {
    let mut fs = store.load_folder(account, folder)?;
    let mut report = SyncReport::default();
    if fs.validity != VALIDITY && (fs.validity != 0 || !fs.messages.is_empty()) {
        store.clear_folder(account, folder)?;
        fs = FolderState::default();
        report.reset = true;
    }
    fs.validity = VALIDITY;
    let (total, unread) = c.counts(id)?;
    // Mail older than the age kept goes, as a full listing lets it go (a find of the server
    // stays while the folder has it).
    let since = opts.since(super::now());
    let found_here: HashSet<u32> = fs.messages.iter().filter(|m| st.was_found(folder, m.key.uid)).map(|m| m.key.uid).collect();
    // (A message whose received time isn't known isn't judged here: a full listing tells it.)
    let old = |m: &Summary| since.is_some_and(|t| m.received != 0 && m.received < t) && !found_here.contains(&m.key.uid);
    // What the round said: each message's id and flags, and each item by its number (one lookup
    // per message of the cache, not a scan of the round's items for each).
    let said: Vec<(String, Flags)> = items.iter().filter_map(|m| Some((m.get("id")?.as_str()?.to_string(), flags(m)))).collect();
    let mut wanted: HashMap<u32, Flags> = said.iter().map(|(id, f)| Ok((st.number(id)?, f.clone()))).collect::<Result<_>>()?;
    let by_uid: HashMap<u32, &Value> = items.iter().filter_map(|m| Some((st.known(m.get("id")?.as_str()?)?, m))).collect();
    // Found by a search of the server past the window: kept while still in the folder.
    let extra = st.found_outside(folder, &fs.messages, &wanted);
    let extra_numbers: Vec<u32> = extra.iter().filter_map(|i| st.known(i)).collect();
    for (found, f) in c.still_in(id, &extra)? {
        wanted.insert(st.number(&found)?, f);
    }
    // What leaves: what the round said went, and the finds it no longer has there.
    let mut gone_uids: HashSet<u32> = gone.iter().filter_map(|g| st.known(g)).collect();
    gone_uids.extend(extra_numbers.iter().filter(|n| !wanted.contains_key(n)));
    gone_uids.extend(fs.messages.iter().filter(|m| old(m)).map(|m| m.key.uid));
    // Older than the time kept, and not here: not brought in (a link of the whole folder says it).
    let too_old = |m: &Value| since.is_some_and(|t| received(m).is_none_or(|r| r < t));
    // Mail left: what stays, with what comes in, of the time kept (a find of the server older
    // than it isn't what a listing gives), is it still the window, or all the server has of it?
    // Short of both, a full listing makes it up with older mail, as it would have.
    // (Every message kept, there's no more to fill it with.)
    if opts.window != usize::MAX && fs.messages.iter().any(|m| gone_uids.contains(&m.key.uid)) {
        let of_time = |m: &Summary| !since.is_some_and(|t| m.received != 0 && m.received < t);
        let stay = fs.messages.iter().filter(|m| !gone_uids.contains(&m.key.uid) && of_time(m)).count();
        let come = items
            .iter()
            .filter(|m| !too_old(m) && m.get("id").and_then(Value::as_str).and_then(|i| st.known(i)).is_some_and(|n| fs.find(n).is_none()))
            .count();
        let after = stay.saturating_add(come);
        if after < opts.window && usize::try_from(total).unwrap_or(usize::MAX) > after && c.has_beyond(id, after, since)? {
            return Ok(None);
        }
    }
    st.keep_found(folder, |n| !gone_uids.contains(&n));
    let (kept, removed): (Vec<Summary>, Vec<Summary>) = std::mem::take(&mut fs.messages).into_iter().partition(|m| !gone_uids.contains(&m.key.uid));
    for m in &removed {
        store.remove_body(&m.key);
    }
    report.removed = removed.len();
    fs.messages = kept;
    for m in &mut fs.messages {
        // Flags and what it is, as a full listing says them (sync_folder's merge).
        if let Some(f) = wanted.get(&m.key.uid) {
            report.changed += usize::from(take_flags(m, f));
        }
        if let Some(item) = by_uid.get(&m.key.uid) {
            report.changed += usize::from(take_kind(m, kind_of(item)) | take_votes(m, item));
        }
    }
    // New or changed: those the cache doesn't have come in whole.
    for m in &items {
        let Some(gid) = m.get("id").and_then(Value::as_str) else { continue };
        let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity: VALIDITY, uid: st.number(gid)? };
        if fs.find(key.uid).is_none() && !too_old(m) {
            fs.messages.push(message_summary(m, key));
            report.new += 1;
        }
    }
    sort_newest_first(&mut fs.messages);
    // Back to the window wanted: the newest stay, and past it what a search of the server
    // found (as a full listing keeps); the rest goes, its source with it.
    if fs.messages.len() > opts.window {
        let split = opts.window.min(fs.messages.len());
        let (head, tail) = fs.messages.split_at(split);
        let mut rest: Vec<Summary> = tail.iter().filter(|m| st.was_found(folder, m.key.uid)).cloned().collect();
        let dropped: Vec<&Summary> = tail.iter().filter(|m| !st.was_found(folder, m.key.uid)).collect();
        for m in &dropped {
            store.remove_body(&m.key);
        }
        report.removed += dropped.len();
        fs.messages = head.to_vec();
        fs.messages.append(&mut rest);
    }
    fs.uid_next = fs.messages.iter().map(|m| m.key.uid).max().unwrap_or(0).saturating_add(1);
    store.save_folder(account, folder, &fs)?;
    keep_link(st, id, link, opts.since_days, of);
    report.fetched = prefetch(c, st, store, account, folder, &mut fs, opts)?;
    report.total = total;
    report.unread = unread;
    Ok(Some(report))
}

/// A folder's first delta round (`id`, newest `window` messages): its pages are walked only for
/// the link to ask next — the folder's cache is listed whole by the caller. How the round ended.
/// The round asks from when the window's oldest message came, or the age of mail kept, whichever
/// is newer.
pub(super) fn first_round(c: &Client, id: &str, window: usize, since: Option<i64>) -> Result<Walk> {
    let oldest = if window == usize::MAX {
        Value::Null
    } else {
        c.get(&format!(
            "/me/mailFolders/{}/messages?$top=1&$skip={}&$orderby=receivedDateTime%20desc&$select=receivedDateTime",
            seg(id),
            window.max(1) - 1
        ))?
    };
    let oldest = oldest
        .get("value")
        .and_then(Value::as_array)
        .and_then(|v| v.first())
        .and_then(|m| m.get("receivedDateTime"))
        .and_then(Value::as_str)
        .and_then(jmap::utc_date);
    let at = match (oldest, since.filter(|t| *t > 0)) {
        (Some(a), Some(s)) => Some(a.max(s)),
        (a, s) => a.or(s),
    };
    // The round's messages are asked with the listing's fields and properties, so what changed
    // comes whole (flags, what it is); a server that refused the longer `$expand` still does
    // delta queries, by the shorter one (as a listing is asked then).
    let path = |plain: bool| {
        let filter = at.map(|at| format!("&$filter=receivedDateTime%20ge%20{}", http::pct(&super::super::utc(at))));
        url_of(c, id, plain) + &filter.unwrap_or_default()
    };
    if c.plain_expand.load(std::sync::atomic::Ordering::Relaxed) {
        return walk(c, path(true));
    }
    match walk(c, path(false)) {
        Ok(Walk::Refused(_)) => {
            // Asked again without the kinds: only if that one goes through was the refusal the
            // kinds' (a delta query refused anyway leaves the listings asking them).
            let plain = walk(c, path(true));
            if matches!(plain, Ok(Walk::Done { .. })) {
                c.plain_expand.store(true, std::sync::atomic::Ordering::Relaxed);
                log::warn!("Graph refused asking what messages are in a delta query; not asked again in this session");
            }
            plain
        }
        other => other,
    }
}

/// The address of folder `id`'s first delta round, with no date to filter by: the whole folder,
/// asked by the shorter `$expand` when `plain`.
pub(super) fn url_of(c: &Client, id: &str, plain: bool) -> String {
    let expand = if plain { VERB_EXPAND } else { KINDS_VERB_EXPAND };
    format!("{}/me/mailFolders/{}/messages/delta?$select={LIST_FIELDS}&{expand}", c.base, seg(id))
}

/// A delta round from `url` (a delta link, or a first round's address): its pages followed, on
/// the same server only, to the link it ends with.
fn walk(c: &Client, mut url: String) -> Result<Walk> {
    // Each message as the round last said it: changed, or gone (a later page wins).
    let mut last: HashMap<String, Option<Value>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut bytes = 0usize;
    for _ in 0..DELTA_PAGES {
        let (items, next, size) = match page(c, &url)? {
            Page::Said(items, next, size) => (items, next, size),
            Page::Stop(stop) => return Ok(stop),
        };
        // Past the bytes a round may bring in: given up as one past its count is.
        bytes = bytes.saturating_add(size);
        if bytes > c.round_bytes {
            return Ok(Walk::Gone);
        }
        for m in items {
            let Some(id) = m.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
            let now = if m.get("@removed").is_some() { None } else { Some(m) };
            if last.insert(id.clone(), now).is_none() {
                order.push(id);
            }
        }
        // Past the round's bound: this folder alone is listed again (the delta queries aren't
        // cut for the whole account).
        if last.len() > DELTA_MAX {
            return Ok(Walk::Gone);
        }
        match next {
            Next::Link(link) => {
                let (mut items, mut gone) = (Vec::new(), Vec::new());
                for id in order {
                    match last.remove(&id) {
                        Some(Some(m)) => items.push(m),
                        Some(None) => gone.push(id),
                        None => {}
                    }
                }
                return Ok(Walk::Done { items, gone, link });
            }
            Next::Page(next) => url = next,
        }
    }
    // A round this long is past its time bound: this folder alone is listed again.
    Ok(Walk::Gone)
}

/// A page of a delta round.
pub(super) enum Page {
    /// What it said (messages, and those gone, `@removed`), what to ask next, and its bytes.
    Said(Vec<Value>, Next, usize),
    /// The round ends otherwise.
    Stop(Walk),
}

/// What a page of a round ends with.
pub(super) enum Next {
    Page(String),
    /// The round is whole: the link that says what changed since.
    Link(String),
}

/// The page of a delta round at `url`, asked of the account's own server only, as is what it
/// says to ask next.
pub(super) fn page(c: &Client, url: &str) -> Result<Page> {
    let origin = http::Url::parse(&c.base)?.origin();
    let same = |link: &str| http::Url::parse(link).is_ok_and(|u| u.origin() == origin);
    if !same(url) {
        return Ok(Page::Stop(Walk::Gone));
    }
    let r = c.authorized(Request::get(url, MAX_JSON))?.header("Accept", "application/json").header("Prefer", DELTA_PREFER);
    let resp = c.send_through_limits(&r)?;
    let body: Option<Value> = serde_json::from_slice(&resp.body).ok();
    if let Some(stop) = stopped(resp.status, body.as_ref()) {
        return Ok(Page::Stop(stop));
    }
    status_error_of(resp.status, body.as_ref())?;
    let mut page = body.ok_or_else(|| NetError::Protocol("Graph: a delta page that isn't JSON".into()))?;
    let link = |k: &str| page.get(k).and_then(Value::as_str).map(str::to_string);
    let next = match (link("@odata.deltaLink"), link("@odata.nextLink")) {
        (Some(link), _) if same(&link) => Next::Link(link),
        (Some(_), _) => return Ok(Page::Stop(Walk::Refused("a delta link to another server".into()))),
        (None, Some(next)) if same(&next) => Next::Page(next),
        _ => return Ok(Page::Stop(Walk::Refused("a round that ended without a delta link".into()))),
    };
    let items = match page.get_mut("value").map(Value::take) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    Ok(Page::Said(items, next, resp.body.len()))
}

/// How an answer ends a round, other than with its pages: a link Graph no longer knows (410
/// Gone, or a sync state it lost: "a 40X-series error" with a code such as `syncStateNotFound`,
/// Microsoft's documentation says, so a 404 too, which failed the folder at every sync), or a
/// query it doesn't take (400). `None`: go on.
fn stopped(status: u16, body: Option<&Value>) -> Option<Walk> {
    let error = body.and_then(|v| v.get("error"));
    let field = |k: &str| error.and_then(|e| e.get(k)).and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
    let code = field("code");
    let lost = ["syncstate", "resyncrequired", "deltatoken", "synctoken"].iter().any(|w| code.contains(w));
    match status {
        410 => Some(Walk::Gone),
        // (Not the sign-in's or the limits' answers, which are the account's.)
        400..=499 if lost && !matches!(status, 401 | 403 | 429) => Some(Walk::Gone),
        400 | 501 => Some(Walk::Refused(format!("HTTP {status} {code} {}", field("message")).trim().to_string())),
        _ => None,
    }
}

impl Client {
    /// Whether a folder has more than `count` messages, of those received since `since` when the
    /// age of mail kept is limited: one message asked past them, as a listing sorts them.
    fn has_beyond(&self, folder: &str, count: usize, since: Option<i64>) -> Result<bool> {
        let filter = since
            .filter(|t| *t > 0)
            .map(|t| format!("$filter={}&", http::pct(&format!("receivedDateTime ge {}", super::super::utc(t)))))
            .unwrap_or_default();
        let past =
            self.get(&format!("/me/mailFolders/{}/messages?{filter}$top=1&$skip={count}&$orderby=receivedDateTime%20desc&$select=id", seg(folder)))?;
        Ok(past.get("value").and_then(Value::as_array).is_some_and(|v| !v.is_empty()))
    }

    /// A folder's (total, unread).
    pub(super) fn counts(&self, folder: &str) -> Result<(u32, u32)> {
        let f = self.get(&format!("/me/mailFolders/{}?$select=totalItemCount,unreadItemCount", seg(folder)))?;
        let count = |k: &str| f.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        Ok((count("totalItemCount"), count("unreadItemCount")))
    }
}
