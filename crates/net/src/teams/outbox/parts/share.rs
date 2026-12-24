// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's files shared with a chat's other members: each file with the organisation's people together
//! first, all the files, then with each person outside in a request of their own, so that who couldn't be given
//! it is known; nothing is posted unless all were. Outside last, so that what keeps a file from the user's
//! own colleagues has given nothing to anyone else.
//!
//! * Of the organisation: its people by their object id, its guests by their address. Outside: anyone
//!   else, by a plain address ([`outside_address`]), at most [`REFUSED_MAX`]; none when the user keeps
//!   files inside (File › Options › Teams). Someone with neither, or whom nothing names, and the file goes to
//!   nobody.
//! * The members are read from Graph for the share, never taken from the copy, and read again past
//!   [`MEMBERS_FRESH`]: whoever was given the file isn't asked for again. A chat another organisation
//!   made may keep its list to itself: it is then asked with the chat ([`assumed::MEMBERS_BY_EXPAND`]).
//! * Someone outside (a guest too) who wasn't in the chat, as the copy knew it, when the message was taken
//!   wasn't named to the user: nobody is given anything, and all those outside are said
//!   ([`Unsent::OutsideChanged`]). A Retry then goes to them.
//! * OneDrive refusing someone outside is noted, and the others asked for: all those it refuses are said
//!   at once, by their addresses, with the page of the file, where it can be shared by hand once
//!   ([`assumed::SHARED_ONCE_ON_THE_WEB`]); a Retry shares it again, never uploaded again. The files after it
//!   are given to nobody else outside. What was given stays so: OneDrive shows it, and takes it back.
//!
//! What is hostile here: the members (another organisation's word: their addresses are checked, and
//! counted), and the page Graph gives (kept only on the user's own OneDrive). Who was named, who was refused
//! and the page
//! are kept in memory for the run, never in the copy, which isn't taken at its word for any.

use quatrelle_model::pim::teams::outside::assumed;
use quatrelle_model::pim::teams::{
    ChatKind, OutsideAddress, REFUSED_MAX, SHARE_PEOPLE, is_internal, is_object_id, mentionable, outside_address, own_drive_page,
};

use super::*;
use crate::teams::graph::{Recipient, address_ok, member_of};
use crate::teams::sync::is_whole;

/// Members read for a share are read again when it goes later than this after them.
const MEMBERS_FRESH: Duration = Duration::from_secs(60);

/// How far the share of a message's files is, in memory only.
#[derive(Clone, Debug, Default)]
pub(super) struct Sharing {
    /// The chat's members as Graph gave them, and when.
    members: Option<(Instant, Vec<Member>)>,
    /// Their list was refused: they are asked for with the chat.
    with_chat: bool,
    /// Who was given which file so far: its place among the parts, and [`To`]'s keys.
    given: HashSet<(usize, String)>,
    /// The files the organisation's people all have, by their places.
    inside: HashSet<usize>,
    /// The addresses of the people outside OneDrive refused the file in hand to, and its first answer.
    refused: Vec<String>,
    code: Option<String>,
}

impl Sharing {
    /// Whether the organisation's people all have the file at place `at`.
    pub(super) fn is_inside(&self, at: usize) -> bool {
        self.inside.contains(&at)
    }
}

/// What this run knows of a message whose files go to people outside: whom the user was told, each file's page,
/// by its place among the parts, and whom the last one couldn't be shared with.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Outside {
    /// The addresses of the people outside the user was told the files go to, in small letters.
    told: HashSet<String>,
    pages: HashMap<usize, String>,
    /// As [`Outgoing::refused`].
    refused: Vec<String>,
    /// The place of the file they were refused.
    at: usize,
}

/// Whom a file goes to: the organisation's people, each with a key of their own, and those outside, each
/// address once. `named`: the addresses of all who aren't of the organisation, its guests too.
struct To<'a> {
    own: Vec<(String, Recipient<'a>)>,
    outside: Vec<OutsideAddress>,
    named: Vec<String>,
}

/// A person outside as the lists above name them.
fn key(a: &OutsideAddress) -> String {
    a.as_str().to_ascii_lowercase()
}

/// Whether another organisation than the user's made `chat`.
fn elsewhere(w: &Worker, chat: &str) -> bool {
    let tenant = &w.settings.tenant_id;
    let made_in = w.copy.as_ref().and_then(|c| c.chat(chat)).and_then(|r| r.chat.tenant_id);
    !tenant.is_empty() && made_in.is_some_and(|t| !t.eq_ignore_ascii_case(tenant))
}

/// Whom `members`, those of `chat`, make a file of the user's go to; else why it goes to nobody: who is
/// there isn't known ([`Unsent::MembersUnknown`]: the list isn't all of them ([`is_whole`]), or some of a
/// chat made elsewhere can't be reached), or it can't be shared with all of them ([`Unsent::NotShared`]:
/// nobody else, someone without an address, too many, or someone outside when files stay inside).
fn to<'a>(w: &Worker, chat: &str, members: &'a [Member]) -> Result<To<'a>, Unsent> {
    let (me, tenant) = (&w.settings.object_id, &w.settings.tenant_id);
    let kind = w.copy.as_ref().and_then(|c| c.chat(chat)).map_or(ChatKind::Group, |r| r.chat.kind);
    if !is_whole(&kind, members, me) {
        return Err(Unsent::MembersUnknown);
    }
    let unknown = || if elsewhere(w, chat) { Unsent::MembersUnknown } else { Unsent::NotShared };
    let others: Vec<&Member> = members.iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me)).collect();
    if others.len() > SHARE_PEOPLE {
        return Err(Unsent::NotShared);
    }
    if others.is_empty() {
        return Err(unknown());
    }
    // The organisation's guests are people outside it too.
    let stays = !w.settings.files_outside && others.iter().any(|m| !is_internal(m, tenant));
    let mut to = To { own: Vec::new(), outside: Vec::new(), named: Vec::new() };
    for m in others {
        let id = m.user_id.to_ascii_lowercase();
        if !is_internal(m, tenant) && !to.named.iter().any(|a| a.eq_ignore_ascii_case(&m.address)) {
            to.named.push(m.address.clone());
        }
        if is_internal(m, tenant) && is_object_id(&m.user_id) {
            to.own.push((id, Recipient::Id(&m.user_id)));
        } else if mentionable(m, tenant) && address_ok(&m.address) {
            to.own.push((id, Recipient::Address(&m.address)));
        } else {
            let a = outside_address(&m.address).filter(|a| a.as_str() == m.address).ok_or_else(unknown)?;
            if !to.outside.iter().any(|o| key(o) == key(&a)) {
                to.outside.push(a);
            }
        }
    }
    if stays || to.outside.len() > REFUSED_MAX { Err(Unsent::NotShared) } else { Ok(to) }
}

/// Whether a file can be taken for `chat`, by its members as the copy knows them, who are those the window
/// shows: the addresses of those outside the organisation; else why not.
pub(super) fn shareable(w: &Worker, chat: &str) -> Result<Vec<String>, Unsent> {
    let members = w.copy.as_ref().and_then(|c| c.chat(chat)).map(|r| r.chat.members).unwrap_or_default();
    to(w, chat, &members).map(|to| to.named)
}

/// Message `seq` was taken, its files to go to these people outside, whom the user was told.
pub(in super::super) fn told(w: &mut Worker, seq: u64, addresses: Vec<String>) {
    let told = addresses.iter().map(|a| a.to_ascii_lowercase()).collect();
    w.outbox.outside.insert(seq, Outside { told, ..Outside::default() });
}

/// `op` is sent again: its files, whoever has them already, are shared with everyone there then. Only a message
/// this run took: of one read back from the copy, no file is.
pub(in super::super) fn from_the_start(w: &Worker, op: &mut OpRecord) {
    if !w.outbox.outside.contains_key(&op.seq) {
        return;
    }
    for part in &mut op.parts {
        if let PartRecord::File { up: Some(up), .. } = part {
            up.shared = false;
        }
    }
}

/// Those of `to` outside the organisation, when the user wasn't told of one: whom they weren't told of first.
fn untold(w: &Worker, seq: u64, to: &To<'_>) -> Option<Vec<String>> {
    let known = |a: &&String| w.outbox.outside.get(&seq).is_some_and(|o| o.told.contains(&a.to_ascii_lowercase()));
    let (told, new): (Vec<&String>, Vec<&String>) = to.named.iter().partition(known);
    (!new.is_empty()).then(|| new.into_iter().chain(told).cloned().collect())
}

/// The page of the file at place `at` of message `seq`, kept when it is on the user's own OneDrive.
pub(super) fn page_known(w: &mut Worker, seq: u64, at: usize, page: Option<String>) {
    let own = |p: &String| w.settings.drive_host.as_deref().is_some_and(|host| own_drive_page(p, host));
    if let Some(page) = page.filter(own) {
        w.outbox.outside.entry(seq).or_default().pages.insert(at, page);
    }
}

/// `o` with whom its file couldn't be shared with outside, and the page of that file while it helps
/// ([`assumed::SHARED_ONCE_ON_THE_WEB`]), or with whom it goes to now, when that is why it wasn't sent.
pub(in super::super) fn unshared_with(w: &Worker, mut o: Outgoing) -> Outgoing {
    if let OutState::NotSent { reason: reason @ (Unsent::OutsideNotShared | Unsent::OutsideChanged), .. } = o.state
        && let Some(outside) = w.outbox.outside.get(&o.seq)
    {
        o.refused.clone_from(&outside.refused);
        let page = outside.pages.get(&outside.at).filter(|_| assumed::SHARED_ONCE_ON_THE_WEB && reason == Unsent::OutsideNotShared);
        o.page = page.cloned();
    }
    o
}

/// Whether OneDrive refused to share a file with the one person outside asked for: Graph answered, and not
/// that the file itself is no longer there.
fn of_the_person(e: &NetError) -> bool {
    let again = busy(e) || of_the_network(e) || matches!(e, NetError::Auth(_));
    !again && status_of(e).is_some_and(|s| (400..500).contains(&s) && s != 404)
}

/// Part `at`'s file, the item `item`, shared with the chat's other members as Graph gives them now
/// ([`members_now`], read first), a request a step: the organisation's together, then, their turn come (`last`:
/// every file was given inside), each person outside.
/// Shared with every one of them, or the message is "Not sent": someone outside the user wasn't told of
/// ([`Unsent::OutsideChanged`], nobody given anything), or refused
/// ([`Unsent::OutsideNotShared`], once all of them were asked for), or anyone else ([`Unsent::NotShared`]).
pub(super) fn share(w: &mut Worker, op: &mut OpRecord, at: usize, item: &str, last: bool, now: Instant) -> Ready {
    let hash = w.hashed(&op.chat);
    let mut sharing = w.outbox.uploads.get_mut(&op.seq).map(|u| std::mem::take(&mut u.share)).unwrap_or_default();
    let fresh = |read: &Instant| now.saturating_duration_since(*read) <= MEMBERS_FRESH;
    let Some((read, members)) = sharing.members.take().filter(|(read, _)| fresh(read)) else {
        return members_now(w, op, sharing, now);
    };
    let to = match to(w, &op.chat, &members) {
        Ok(to) => to,
        Err(why) => {
            log::warn!("teams: a file for conversation {hash} can't be shared with everyone in it ({why:?}): not sent");
            return not_sent(w, op, why, None);
        }
    };
    if let Some(all) = untold(w, op.seq, &to) {
        log::warn!("teams: a file for conversation {hash} would go to someone outside who came since: not sent");
        let outside = w.outbox.outside.entry(op.seq).or_default();
        // Said now, they are known when it is sent again.
        outside.told.extend(all.iter().map(|a| a.to_ascii_lowercase()));
        (outside.refused, outside.at) = (all.into_iter().take(REFUSED_MAX).collect(), at);
        return not_sent(w, op, Unsent::OutsideChanged, None);
    }
    let asked_for = |s: &Sharing, a: &OutsideAddress| s.given.contains(&(at, key(a))) || s.refused.contains(&key(a));
    let own: Vec<&(String, Recipient<'_>)> = to.own.iter().filter(|(key, _)| !sharing.given.contains(&(at, key.clone()))).collect();
    if !own.is_empty() {
        let who: Vec<Recipient<'_>> = own.iter().map(|(_, r)| *r).collect();
        let shared = match w.request(Route::Drive, now, |c| c.invite(item, &who)) {
            Ok(shared) => shared,
            Err(e) => {
                sharing.members = Some((read, members.clone()));
                hold(w, op.seq, sharing);
                return failed(w, op, &e, Unsent::NotShared, now);
            }
        };
        answered(w, op);
        if shared.failed > 0 {
            log::warn!("teams: a file for conversation {hash} was shared with {} of {}: not sent", shared.granted, who.len());
            return not_sent(w, op, Unsent::NotShared, None);
        }
        sharing.given.extend(own.iter().map(|(key, _)| (at, key.clone())));
    } else if last && let Some(a) = to.outside.iter().find(|a| !asked_for(&sharing, a)) {
        match w.request(Route::Drive, now, |c| c.invite(item, &[Recipient::Address(a.as_str())])) {
            Ok(shared) if shared.failed == 0 => {
                sharing.given.insert((at, key(a)));
            }
            Ok(_) => sharing.refused.push(key(a)),
            Err(e) if of_the_person(&e) => {
                log::warn!("teams: a file for conversation {hash} was refused to someone outside ({})", kind(&e));
                sharing.refused.push(key(a));
                sharing.code = sharing.code.or_else(|| code_of(&e));
            }
            Err(e) => {
                sharing.members = Some((read, members.clone()));
                hold(w, op.seq, sharing);
                return failed(w, op, &e, Unsent::NotShared, now);
            }
        }
        answered(w, op);
    }
    sharing.inside.insert(at);
    if to.outside.iter().any(|a| !asked_for(&sharing, a)) {
        sharing.members = Some((read, members.clone()));
        hold(w, op.seq, sharing);
        return Ready::Busy;
    }
    // Whoever left since isn't said.
    let refused: Vec<String> = to.outside.iter().filter(|a| sharing.refused.contains(&key(a))).map(|a| a.as_str().to_string()).collect();
    if !refused.is_empty() {
        log::warn!("teams: a file for conversation {hash} was refused to {} of {} people outside: not sent", refused.len(), to.outside.len());
        let outside = w.outbox.outside.entry(op.seq).or_default();
        (outside.refused, outside.at) = (refused, at);
        return not_sent(w, op, Unsent::OutsideNotShared, sharing.code);
    }
    log::info!("teams: a file for conversation {hash} shared with {} people, {} of them outside", to.own.len() + to.outside.len(), to.outside.len());
    // Whoever came since a file before was shared is given that one too.
    let everyone: Vec<String> = to.own.iter().map(|(key, _)| key.clone()).chain(to.outside.iter().map(key)).collect();
    for (n, part) in op.parts.iter_mut().enumerate() {
        let PartRecord::File { up: Some(up), .. } = part else { continue };
        if n == at {
            up.shared = true;
        } else if up.shared && !everyone.iter().all(|who| sharing.given.contains(&(n, who.clone()))) {
            up.shared = false;
            sharing.inside.remove(&n);
        }
    }
    sharing.members = Some((read, members.clone()));
    hold(w, op.seq, sharing);
    kept(w, op, now)
}

/// How far the share of message `seq`'s file is, kept for its next step.
fn hold(w: &mut Worker, seq: u64, sharing: Sharing) {
    if let Some(upload) = w.outbox.uploads.get_mut(&seq) {
        upload.share = sharing;
    }
}

/// The chat's members read from Graph for the share that comes next, a request on its own step: their
/// list, or, when it is refused for a chat another organisation made (or has the user alone), with the chat
/// itself. A chat Graph
/// doesn't know (404) or refuses is "Not sent", nothing shared, and so is one it says some of the members of
/// only, or one of whose members can't be read; no answer is held back as any request of a file's is
/// ([`failed`]).
fn members_now(w: &mut Worker, op: &mut OpRecord, mut sharing: Sharing, now: Instant) -> Ready {
    if !w.may(Route::Members, now) {
        hold(w, op.seq, sharing);
        return Ready::Busy;
    }
    let (chat, with_chat, elsewhere) = (op.chat.clone(), sharing.with_chat, elsewhere(w, &op.chat));
    let read = w.request(Route::Members, now, |c| if with_chat { c.members_with_chat(&chat) } else { c.members_all(&chat).map(|m| (m, true)) });
    let another_way = elsewhere && !with_chat && assumed::MEMBERS_BY_EXPAND;
    match read {
        Ok((values, all)) => {
            let read: Vec<Member> = values.iter().filter_map(member_of).take(MAX_MEMBERS).collect();
            let me = &w.settings.object_id;
            if another_way && read.iter().all(|m| m.user_id.eq_ignore_ascii_case(me)) {
                sharing.with_chat = true;
            } else if !all || read.len() != values.len() {
                log::warn!("teams: a file for conversation {} can't be shared: some of its members aren't said: not sent", w.hashed(&chat));
                return not_sent(w, op, Unsent::MembersUnknown, None);
            } else {
                sharing.members = Some((now, read));
            }
        }
        Err(e) if another_way && matches!(status_of(&e), Some(403 | 404)) => sharing.with_chat = true,
        Err(e) => {
            hold(w, op.seq, sharing);
            return failed(w, op, &e, if elsewhere { Unsent::MembersUnknown } else { Unsent::NotShared }, now);
        }
    }
    answered(w, op);
    hold(w, op.seq, sharing);
    Ready::Busy
}
