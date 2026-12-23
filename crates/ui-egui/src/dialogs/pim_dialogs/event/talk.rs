// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An appointment's Talk meeting, in its form: the Talk Meeting button of the window's ribbon and
//! its menu, the block written at the end of its notes (the line before the link, then the link),
//! found again whatever language wrote it; the place and Join the meeting brings; what removing it
//! takes out; and what the window leaves to delete when it goes without saving, or saves the
//! appointment without the meeting it had.
//!
//! What is hostile here: the notes, which anyone may have written (an invitation pasted in, a
//! block edited by hand). A block is a line that is the block's first line in one of the
//! catalogs' languages, followed by a Talk link on the server the block is looked for (same
//! scheme, host and port): a link on any other server is someone else's, never taken out, never
//! deleted. Only a meeting on one of the user's own servers is asked to be deleted, which the
//! engine checks again; a meeting is asked for one at a time, and only for an appointment the
//! user can keep one on.

use std::sync::OnceLock;

use quatrelle_engine::model::ical::CalEvent;
use quatrelle_engine::model::{NextcloudError, TalkMeeting, same_origin, talk_link_parts};

use super::*;

/// The block's first line, as the catalogs key it.
const JOIN: &str = "Join the Talk meeting:";

/// An appointment's Talk meeting in its window.
#[derive(Clone, Debug, Default)]
pub struct TalkForm {
    /// The meeting it holds (its link), from the event or made here.
    pub link: Option<String>,
    /// The creation being waited for: Save is off until its answer is in.
    pub wait: Option<u64>,
    /// That meeting was made from this window and isn't saved: leaving deletes it.
    pub fresh: bool,
    /// A Talk meeting made for it would be the user's to keep: a new one, or what
    /// [`Session::talk_can_hold`] says of the event.
    pub allowed: bool,
    /// The account whose Nextcloud server holds the meeting (made it, or has the saved one's).
    pub account: Option<String>,
    /// The meeting the saved appointment had as the window opened: saved without it, it's deleted.
    pub saved: Option<String>,
}

/// A Talk meeting's block found in the notes: its first line's number, and its link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub at: usize,
    pub link: String,
}

/// The block's first line in every catalog's language, read once: the catalogs don't change
/// while Quatrelle runs.
fn labels() -> &'static [String] {
    static LABELS: OnceLock<Vec<String>> = OnceLock::new();
    LABELS.get_or_init(|| crate::i18n::in_every_language(JOIN).into_iter().filter(|l| !l.trim().is_empty()).collect())
}

/// The link of a block starting at the first of `lines`: the first line's words, then a Talk link
/// on the server at `origin`, alone on its line.
fn block_at<'a>(lines: &[&'a str], origin: &str) -> Option<&'a str> {
    let first = lines.first()?.trim();
    if !labels().iter().any(|l| l.trim() == first) {
        return None;
    }
    let link = lines.get(1)?.trim();
    let (at, _) = talk_link_parts(link)?;
    same_origin(&at, origin).then_some(link)
}

/// The first block of the server at `origin` in the notes.
pub(crate) fn block_of(notes: &str, origin: &str) -> Option<Block> {
    let lines: Vec<&str> = notes.split('\n').collect();
    (0..lines.len()).find_map(|at| block_at(lines.get(at..)?, origin).map(|link| Block { at, link: link.to_string() }))
}

/// The notes without the blocks of the server at `origin`, two lines each; the blank lines left
/// doubled where one was go, and those at the end. Notes with none come back as they were.
pub(crate) fn without_block(notes: &str, origin: &str) -> String {
    crate::pim_dialogs::webex_rooms::without_blocks(notes, |lines| block_at(lines, origin).map(|_| 2))
}

/// The account whose Nextcloud server `link` is on: of `first`, then of every account, those
/// that have that server; one signed in to it before one that isn't (two accounts may have the
/// same server), else the first. `None` for a link on none of the user's servers.
fn owner(s: &Session, first: &[Option<&str>], link: &str) -> Option<String> {
    let ids: Vec<&str> =
        first.iter().flatten().copied().chain(s.accounts.iter().map(|a| a.config.id.as_str())).filter(|id| on_server(s, id, link)).collect();
    let signed_in = |id: &&&str| s.nextcloud_signed_in(id);
    ids.iter().find(signed_in).or_else(|| ids.first()).map(|id| id.to_string())
}

/// Whether account `id`'s Nextcloud server is the one `link` is on.
fn on_server(s: &Session, id: &str, link: &str) -> bool {
    let Some((origin, _)) = talk_link_parts(link) else { return false };
    s.account(id).and_then(|a| a.config.nextcloud.as_deref()).is_some_and(|server| same_origin(&origin, server))
}

/// The Talk meeting of event `e`, of `account`'s, as its window opens.
pub(crate) fn opened(s: &Session, account: &str, e: &CalEvent, theirs: bool) -> TalkForm {
    let allowed = theirs && s.talk_can_hold(e);
    let link = e.talk_link.clone().filter(|l| talk_link_parts(l).is_some());
    let mine = link.as_deref().and_then(|l| owner(s, &[Some(account)], l));
    let saved = link.clone().filter(|_| allowed && mine.is_some());
    TalkForm { link, wait: None, fresh: false, allowed, account: mine, saved }
}

/// The meeting's link until Remove the Talk meeting takes it out; `""` then. Its text erased from
/// the place and the notes, by hand or cut with notes too long, the appointment keeps it: only
/// the menu deletes a meeting.
pub(crate) fn link_param(f: &EventForm) -> &str {
    f.talk.link.as_deref().unwrap_or_default()
}

/// Whether the appointment holds a Talk meeting (until Remove takes it out), or waits for one.
pub(crate) fn has_talk(f: &EventForm) -> bool {
    f.talk.wait.is_some() || !link_param(f).is_empty()
}

/// Talk's answer in the appointment: its block at the end of the notes, in place of a block of the
/// same server's; its link as the place when that's empty or the replaced meeting's (one typed
/// stays); Join; made in this window and not saved yet.
pub(crate) fn take_meeting(f: &mut EventForm, m: &TalkMeeting) {
    let Some((origin, _)) = talk_link_parts(&m.link) else { return };
    let replaced = f.talk.link.clone().or_else(|| block_of(&f.description, &origin).map(|b| b.link));
    let notes = without_block(&f.description, &origin);
    let notes = notes.trim_end();
    let gap = if notes.is_empty() { "" } else { "\n\n" };
    // As it is, the link on its own line: what a guest's calendar shows as a link to open.
    f.description = format!("{notes}{gap}{}\n{}\n", tl!("Join the Talk meeting:"), m.link);
    let place = f.location.trim();
    if place.is_empty() || replaced.as_deref() == Some(place) {
        f.location = m.link.clone();
    }
    f.join = Some(m.link.clone());
    f.talk.link = Some(m.link.clone());
    f.talk.fresh = true;
}

/// Takes the meeting out of the form: its block, the place when it's the meeting's link (one typed
/// stays), Join. One made in this window and never saved is deleted at once: `talk.deleteMeeting`'s
/// params for it. The saved appointment's is deleted once the appointment is saved without it
/// ([`saved_without`]).
pub(crate) fn remove(f: &mut EventForm) -> Option<Value> {
    let link = f.talk.link.take()?;
    let fresh = std::mem::take(&mut f.talk.fresh);
    if let Some((origin, _)) = talk_link_parts(&link) {
        f.description = without_block(&f.description, &origin);
    }
    if f.location.trim() == link {
        f.location.clear();
    }
    if f.join.as_deref() == Some(link.as_str()) {
        f.join = None;
    }
    let account = f.talk.account.clone().filter(|_| fresh)?;
    Some(json!({"account": account, "link": link}))
}

/// `talk.deleteMeeting`'s params for what the window leaves unsaved: the meeting it made, or the
/// one on its way. Never the saved appointment's.
pub(crate) fn leaving(f: &EventForm) -> Option<Value> {
    match (&f.talk.link, f.talk.wait, &f.talk.account) {
        (Some(link), _, Some(account)) if f.talk.fresh => Some(json!({"account": account, "link": link})),
        (_, Some(ask), _) => Some(json!({"ask": ask})),
        _ => None,
    }
}

/// `talk.deleteMeeting`'s params for each meeting the appointment no longer holds once saved with
/// params `p` (Remove the Talk meeting took it out): the saved one's, the one made here, when `p`
/// keeps another or none, each deleted by the account that made it (or followed it) while that
/// one's server is still the link's. Those on none of the user's servers any more are only taken
/// out. `p` without `talkLink` keeps what it had.
pub(crate) fn saved_without(f: &EventForm, s: &Session, p: &Value) -> Vec<Value> {
    let Some(kept) = p.get("talkLink").and_then(Value::as_str) else { return Vec::new() };
    let mut gone: Vec<&str> = f.talk.saved.as_deref().filter(|l| *l != kept).into_iter().collect();
    if let Some(link) = f.talk.link.as_deref().filter(|l| f.talk.fresh && *l != kept && !gone.contains(l)) {
        gone.push(link);
    }
    let account = f.account_id();
    let by = |link: &str| f.talk.account.clone().filter(|id| on_server(s, id, link)).or_else(|| owner(s, &[Some(account.as_str())], link));
    gone.into_iter().filter_map(|link| by(link).map(|account| json!({"account": account, "link": link}))).collect()
}

/// Why Talk didn't make the meeting, as the window says it.
pub(crate) fn error_text(e: &NextcloudError) -> String {
    match e {
        NextcloudError::SignIn => tl!("Sign in to Nextcloud again").to_string(),
        NextcloudError::NoTalk => tl!("Talk isn't installed on this Nextcloud server").to_string(),
        NextcloudError::Refused { status, message } => tf!("Nextcloud answered {status}: {message}", status = status, message = message),
        NextcloudError::PasswordRefused => tl!(
            "Nextcloud refused this user name or password. If your account has two-step verification, use Sign in, or an app password from Nextcloud's security settings"
        )
        .to_string(),
        NextcloudError::Network(why) | NextcloudError::Failed(why) | NextcloudError::LinkLeftOpen { message: why, .. } => crate::i18n::error(why),
        // The chat's own cases, in the words the Talk screen says them in.
        NextcloudError::Gone => tl!("This conversation is no longer there").to_string(),
        NextcloudError::ThreadGone => tl!("This thread is no longer there").to_string(),
        NextcloudError::TooLong => tl!("This message is longer than the server takes").to_string(),
        NextcloudError::TooBig => tl!("This file is bigger than Quatrelle takes").to_string(),
        NextcloudError::Busy { .. } => tl!("The Nextcloud server is busy; try again in a moment").to_string(),
    }
}

/// `talk.createMeeting`'s params: what the appointment says of itself, made on `account`'s server.
fn params(f: &EventForm, account: &str) -> Value {
    let p = f.params();
    json!({"account": account, "summary": p["summary"], "start": p["start"], "end": p["end"], "allDay": p["allDay"], "repeat": p["repeat"]})
}

/// New Talk meeting on `account`'s server, the button's click or its menu's: a title and a start
/// first, then File › Info at the account's Nextcloud until it's signed in; otherwise the window
/// asks.
fn new_meeting(f: &mut EventForm, s: &Session, account: &str, acts: &mut Vec<Action>) {
    if f.summary.trim().is_empty() || f.date.trim().is_empty() {
        f.error = Some(tl!("A meeting needs a title and a start").to_string());
    } else if !s.nextcloud_signed_in(account) {
        acts.push(Action::NextcloudInfo(account.to_string()));
    } else {
        f.error = None;
        acts.push(Action::ForTalk(f.window, params(f, account)));
    }
}

/// Why a Talk meeting can't be added on `server`'s Nextcloud (an account's id; `None`: not chosen
/// yet), in the interface's language; `Some("")` while one is on its way, with nothing to say.
fn off(f: &EventForm, s: &Session, server: Option<&str>) -> Option<&'static str> {
    if f.talk.wait.is_some() {
        return Some("");
    }
    if has_talk(f) {
        return Some(tl!("This appointment already has its Talk meeting"));
    }
    if !f.can_invite || !f.talk.allowed {
        return Some(tl!("A Talk meeting can only be added to an appointment you organize"));
    }
    if f.has_teams_meeting() || f.teams_wait.is_some() {
        return Some(crate::pim_dialogs::webex_rooms::teams_holds_it());
    }
    if crate::pim_dialogs::teams_meeting::has_webex(f) || f.webex_wait.is_some() {
        return Some(tl!("This appointment has a Webex meeting or room: remove it first"));
    }
    let no_talk = |id: &str| s.nextcloud_of(id).and_then(|n| n.caps.as_ref()).is_some_and(|c| !c.talk);
    if server.is_some_and(no_talk) {
        return Some(tl!("Talk isn't installed on this Nextcloud server"));
    }
    None
}

/// The account to make the meeting on, in a menu: each account with a Nextcloud server, by its
/// address. `true` once one is chosen: the menu closes.
fn servers_menu(ui: &mut Ui, f: &mut EventForm, s: &Session, busy: bool, acts: &mut Vec<Action>) -> bool {
    for (id, email) in s.talk_servers() {
        let why = off(f, s, Some(&id));
        let r = ui.add_enabled(!busy && why.is_none(), egui::Button::new(tf!("New Talk meeting on {account}", account = email)));
        let r = match why.filter(|w| !w.is_empty()) {
            Some(w) => r.on_disabled_hover_text(w),
            None => r,
        };
        if r.clicked() {
            new_meeting(f, s, &id, acts);
            return true;
        }
    }
    false
}

/// Talk Meeting, after Teams Meeting, once an account has a Nextcloud server: a click makes a
/// meeting on the appointment's account's server, or on the only one there is; with several to
/// choose from, it lists them. The menu beside it offers that, and Remove the Talk meeting
/// (`busy`: names being checked or a meeting on its way, and the button waits). Not in the
/// browser, where Nextcloud isn't signed in to.
pub(crate) fn button(ui: &mut Ui, t: &Tokens, f: &mut EventForm, s: &Session, busy: bool, acts: &mut Vec<Action>) {
    if cfg!(target_arch = "wasm32") || s.talk_servers().is_empty() {
        return;
    }
    let server = s.talk_server_for(&f.account_id());
    let why = off(f, s, server.as_deref());
    let adds = !busy && why.is_none();
    let r = widgets::big_button(ui, Icon::Video, "Talk Meeting", t, adds);
    let r = match why.filter(|w| !w.is_empty()) {
        Some(w) => r.on_disabled_hover_text(w),
        None => r,
    };
    match &server {
        Some(server) => {
            if r.clicked() {
                new_meeting(f, s, server, acts);
            }
        }
        None => {
            egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                if servers_menu(ui, f, s, busy, acts) {
                    ui.close();
                }
            });
        }
    }
    let r = ui.add_enabled_ui(!busy, |ui| widgets::big_more(ui, "Talk Meeting menu", t)).inner;
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        match &server {
            Some(server) => {
                let r = ui.add_enabled(adds, egui::Button::new(tl!("New Talk meeting")));
                let r = match why.filter(|w| !w.is_empty()) {
                    Some(w) => r.on_disabled_hover_text(w),
                    None => r,
                };
                if r.clicked() {
                    new_meeting(f, s, server, acts);
                    ui.close();
                }
            }
            None => {
                if servers_menu(ui, f, s, busy, acts) {
                    ui.close();
                }
            }
        }
        let has = f.talk.link.is_some() && f.can_invite && f.talk.allowed;
        if ui.add_enabled(has, egui::Button::new(tl!("Remove the Talk meeting"))).clicked() {
            if let Some(p) = remove(f) {
                acts.push(Action::Run("talk.deleteMeeting", p));
            }
            ui.close();
        }
    });
}
