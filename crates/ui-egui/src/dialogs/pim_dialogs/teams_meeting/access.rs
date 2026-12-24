// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Teams Meeting menu's **People outside** and **Who can present**: who comes in without waiting, and who
//! presents, for a meeting to make or one there already. For one to make, what is chosen goes with it (the
//! options' default, unless another is chosen here); one there is read when the menu opens and changed as
//! soon as another is chosen, the window saying what Teams didn't take. Also what the window says of guests
//! outside the organisation who may wait, and the button to the meeting's conversation.
//!
//! What is hostile here: the guests' addresses and the appointment's link, a stranger's. The menu shows what
//! Teams answered, never what was asked of it; no choice is made, nor sent, without a click; anyone let in
//! directly is one of the choices, said in full, and never the default unless the user made it theirs.

use quatrelle_engine::model::addr;
use quatrelle_engine::model::pim::teams::outside::assumed;
use quatrelle_engine::model::pim::teams::{Lobby, MeetingAccess, MeetingRef, Presenters, outside_address, own_domains};

use super::*;

/// Why nothing can be chosen, and what Teams didn't do, as the catalogs key them.
const AT_SAVE: &str = "Microsoft 365 makes the meeting when the appointment is saved: choose then";
const OTHER_ACCOUNT: &str = "Sign in to Teams with this calendar's account to choose who comes in";
const NOT_READ: &str = "Teams didn't say who comes in to this meeting";
const NOT_TAKEN: &str = "Teams didn't take this choice: the meeting stays as it was";
const MADE_WITHOUT: &str = "Teams made the meeting without your choices of who comes in and who presents";

/// How wide the menu's reason is, before it goes on another line.
const WHY_W: f32 = 280.0;

/// Who comes in to the window's Teams meeting and who presents, as far as the window knows.
#[derive(Clone, Debug, Default)]
pub struct TeamsAccess {
    /// Chosen here for a meeting to make; none: the options' default.
    pub(crate) chosen: Option<MeetingAccess>,
    /// Asked of Teams, the answer not in: its number, the meeting, and the change (none: read).
    wait: Option<(u64, MeetingRef, Option<MeetingAccess>)>,
    /// What Teams said of a meeting.
    known: Option<(MeetingRef, MeetingAccess)>,
    /// One Teams didn't say it of: not asked again until the menu is opened again.
    unread: Option<MeetingRef>,
    /// The meeting made here was made without what was chosen.
    without: bool,
    /// What Teams didn't do, and why.
    said: Option<(&'static str, TeamsMeetingError)>,
}

/// What the menu's choices are about.
enum About {
    /// A meeting to make.
    ToMake,
    /// The meeting there is.
    There(MeetingRef),
    /// Nothing can be chosen: why.
    Off(String),
}

/// The Teams meeting the appointment holds, as Teams is asked of it: by its id, or, one Exchange Online
/// made, by the link to join it (none until the server gave it).
fn held(f: &EventForm) -> Option<MeetingRef> {
    if f.teams_online {
        let url = f.join.clone().filter(|_| f.teams_online_saved).filter(|l| teams_meeting_url(l))?;
        return Some(MeetingRef::Link { url });
    }
    f.teams_meeting_id.clone().map(|id| MeetingRef::Id { id })
}

/// What Teams said of the meeting the appointment holds now.
fn known(f: &EventForm) -> Option<MeetingAccess> {
    let (of, access) = f.teams_access.known.as_ref()?;
    (held(f).as_ref() == Some(of)).then_some(*access)
}

/// What goes with a meeting to make: chosen in the window, else the options' default.
pub(super) fn to_make(f: &EventForm, s: &Session) -> MeetingAccess {
    f.teams_access.chosen.unwrap_or(s.prefs.teams_meeting_access)
}

/// A meeting is asked for with `access`: what an earlier one was, or wasn't, is forgotten.
pub(super) fn asked(f: &mut EventForm, access: MeetingAccess) {
    f.teams_access = TeamsAccess { chosen: Some(access), ..Default::default() };
}

fn about(f: &EventForm, s: &Session, state: TeamsButton, path: TeamsMeetingPath) -> Option<About> {
    match state {
        TeamsButton::Add if path == TeamsMeetingPath::Mailbox => Some(About::Off(tl!(AT_SAVE).to_string())),
        TeamsButton::Add => Some(About::ToMake),
        TeamsButton::Has => Some(match held(f) {
            None => About::Off(tl!(AT_SAVE).to_string()),
            Some(MeetingRef::Link { .. }) if !s.teams_is_signed_in_as(&f.account_id()) => About::Off(tl!(OTHER_ACCOUNT).to_string()),
            Some(meeting) => match s.teams_meetings_usable() {
                Ok(()) => About::There(meeting),
                Err(e) => About::Off(error_text(&e)),
            },
        }),
        TeamsButton::Working | TeamsButton::Off(_) => None,
    }
}

/// `event.teamsMeeting`'s params to ask who comes in to `meeting`, or change it to `set`.
fn params(meeting: &MeetingRef, set: Option<MeetingAccess>) -> Value {
    let mut p = json!(set.unwrap_or_default());
    match meeting {
        MeetingRef::Id { id } => p["meeting"] = json!(id),
        MeetingRef::Link { url } => p["joinUrl"] = json!(url),
    }
    json!({ "access": p })
}

fn lobby_text(l: Option<Lobby>) -> &'static str {
    match l {
        None => tl!("What my organization decides"),
        Some(Lobby::Organization) => tl!("People outside wait in the lobby"),
        Some(Lobby::Trusted) => tl!("Signed-in people come in directly"),
        Some(Lobby::Everyone) => tl!("Anyone with the link comes in directly"),
        Some(Lobby::OnlyMe) => tl!("Everyone waits for me"),
    }
}

fn presenters_text(p: Option<Presenters>) -> &'static str {
    match p {
        None => tl!("What my organization decides"),
        Some(Presenters::Everyone) => tl!("Everyone"),
        Some(Presenters::Organization) => tl!("My organization"),
        Some(Presenters::OnlyMe) => tl!("Only me"),
    }
}

/// Each choice, in the order shown, with its words; the organisation's own first, which only a meeting to
/// make can be left to: Teams has no word to give one there back to it.
pub(crate) fn lobbies() -> [(Option<Lobby>, &'static str); 5] {
    [None, Some(Lobby::Organization), Some(Lobby::Trusted), Some(Lobby::Everyone), Some(Lobby::OnlyMe)].map(|l| (l, lobby_text(l)))
}

pub(crate) fn presenters() -> [(Option<Presenters>, &'static str); 4] {
    [None, Some(Presenters::Everyone), Some(Presenters::Organization), Some(Presenters::OnlyMe)].map(|p| (p, presenters_text(p)))
}

/// One of the two lists: `now` lit, another's click its new value. `there`: the meeting's own, where one Teams
/// has in another way than offered here is said to be so.
fn list<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &Tokens,
    title: &str,
    of: &[(Option<T>, &str)],
    now: Option<Option<T>>,
    there: bool,
) -> Option<Picked<T>> {
    ui.label(RichText::new(title).color(t.dim).small());
    let mut picked = None;
    for (value, label) in of.iter().filter(|(v, _)| !there || v.is_some()) {
        if ui.radio(now == Some(*value) && !(there && value.is_none()), *label).clicked() && now != Some(*value) {
            picked = Some(Picked(*value));
        }
    }
    if there && now == Some(None) {
        ui.label(RichText::new(tl!("Chosen in Teams: see Meeting options")).color(t.dim).small());
    }
    ui.add_space(4.0);
    picked
}

/// What a list's click chose (none of them: what the organisation decides).
struct Picked<T>(Option<T>);

/// The menu's two lists, under its commands. The meeting there is asked about once the menu is open.
pub(super) fn choices(ui: &mut Ui, t: &Tokens, f: &mut EventForm, s: &Session, state: TeamsButton, path: TeamsMeetingPath, acts: &mut Vec<Action>) {
    let Some(about) = about(f, s, state, path) else { return };
    ui.separator();
    let waits = f.teams_access.wait.is_some();
    let (now, there) = match &about {
        About::ToMake => (Some(to_make(f, s)), false),
        About::There(_) => (known(f), true),
        About::Off(why) => {
            ui.scope(|ui| {
                ui.set_max_width(WHY_W);
                ui.add(egui::Label::new(RichText::new(why).color(t.dim).small()).wrap());
            });
            (None, false)
        }
    };
    let on = now.is_some() && !waits;
    let (lobby, presenter) = ui
        .add_enabled_ui(on, |ui| {
            (
                list(ui, t, tl!("People outside"), &lobbies(), now.map(|a| a.lobby), there),
                list(ui, t, tl!("Who can present"), &presenters(), now.map(|a| a.presenters), there),
            )
        })
        .inner;
    match about {
        About::ToMake => {
            if let Some(a) = now.filter(|_| lobby.is_some() || presenter.is_some()) {
                f.teams_access.chosen =
                    Some(MeetingAccess { lobby: lobby.map_or(a.lobby, |l| l.0), presenters: presenter.map_or(a.presenters, |p| p.0) });
            }
        }
        About::There(meeting) => {
            if waits {
                ui.add(egui::Spinner::new().size(12.0).color(t.accent));
            } else if now.is_none() && f.teams_access.unread.as_ref() != Some(&meeting) {
                acts.push(Action::ForTeamsMeeting(f.window, params(&meeting, None)));
            } else if lobby.is_some() || presenter.is_some() {
                // The one chosen alone: the other stays as Teams has it.
                let set = MeetingAccess { lobby: lobby.and_then(|l| l.0), presenters: presenter.and_then(|p| p.0) };
                acts.push(Action::ForTeamsMeeting(f.window, params(&meeting, Some(set))));
            }
            if f.teams_access.unread.as_ref() == Some(&meeting) {
                ui.label(RichText::new(tl!(NOT_READ)).color(t.danger).small());
            }
        }
        About::Off(_) => {}
    }
}

/// The menu is closed: opened again, it asks again for what Teams didn't say.
pub(super) fn closed(f: &mut EventForm) {
    f.teams_access.unread = None;
}

/// Whether Teams was asked for this window, and hasn't answered.
pub(crate) fn waiting(f: &EventForm) -> Option<u64> {
    f.teams_access.wait.as_ref().map(|w| w.0)
}

/// The window's ask (`event.teamsMeeting`'s `access`), as the engine took it, or not.
pub(crate) fn sent(f: &mut EventForm, p: &Value, answer: Result<Option<u64>, String>) {
    let Some(meeting) = held(f) else { return };
    let set: Option<MeetingAccess> = serde_json::from_value(p.clone()).ok().filter(|a: &MeetingAccess| !a.is_unset());
    // A choice Teams didn't take stays said while the meeting is read again, until another is made.
    if set.is_some() {
        f.teams_access.said = None;
    }
    match answer {
        Ok(Some(ask)) => f.teams_access.wait = Some((ask, meeting, set)),
        Ok(None) => f.teams_access.unread = Some(meeting),
        Err(why) => {
            f.teams_access.unread = Some(meeting);
            f.error = Some(why);
        }
    }
}

/// Whether what was chosen is what the meeting has.
fn as_chosen(chosen: &MeetingAccess, got: &MeetingAccess) -> bool {
    (chosen.lobby.is_none() || chosen.lobby == got.lobby) && (chosen.presenters.is_none() || chosen.presenters == got.presenters)
}

/// Teams' answer to the window's ask: what the meeting has now, or why it isn't known, or stays as it was.
/// The permission or the sign-in missing is asked for in the window, as for a meeting to make.
pub(crate) fn answered(f: &mut EventForm, answer: Result<MeetingAccess, TeamsMeetingError>) {
    let Some((_, meeting, set)) = f.teams_access.wait.take() else { return };
    match answer {
        Ok(got) => {
            if set.is_some_and(|chosen| !as_chosen(&chosen, &got)) {
                f.teams_access.said = Some((NOT_TAKEN, TeamsMeetingError::NotAllowed));
            } else if f.teams_access.said.as_ref().is_some_and(|(said, _)| *said == NOT_READ) {
                f.teams_access.said = None;
            }
            f.teams_access.known = Some((meeting, got));
        }
        Err(e) => {
            match e {
                TeamsMeetingError::Consent => f.teams_prompt = Some(TeamsPrompt::Consent),
                TeamsMeetingError::SignIn => f.teams_prompt = Some(TeamsPrompt::SignIn),
                _ => {}
            }
            f.teams_access.said = Some((if set.is_some() { NOT_TAKEN } else { NOT_READ }, e));
            if set.is_none() {
                f.teams_access.unread = Some(meeting);
            } else {
                // The change may have been made, its answer lost: read again rather than supposed.
                f.teams_access.known = None;
            }
        }
    }
}

/// The meeting just put in the appointment was made otherwise than chosen (`with`: what it has, or why):
/// the window says so.
pub(crate) fn made_without(f: &mut EventForm, with: Result<MeetingAccess, TeamsMeetingError>) {
    f.teams_access.without = true;
    f.teams_access.said = Some((MADE_WITHOUT, with.as_ref().err().cloned().unwrap_or(TeamsMeetingError::NotAllowed)));
    f.teams_access.known = held(f).zip(with.ok());
}

/// What the window says under its ribbon: what Teams didn't do of who comes in, and that guests outside the
/// organisation may wait.
pub(super) fn lines(ui: &mut Ui, t: &Tokens, f: &EventForm, s: &Session) {
    if let Some((said, why)) = &f.teams_access.said {
        // Graph's own refusal has its status and code, for who looks after Teams.
        let said = match why {
            TeamsMeetingError::Refused { .. } => format!("{} ({})", tl!(said), error_text(why)),
            _ => tl!(said).to_string(),
        };
        ui.label(RichText::new(said).color(t.danger));
        ui.add_space(4.0);
    }
    if may_wait(f, s) {
        ui.label(RichText::new(tl!("Guests outside your organization may have to wait in the lobby")).color(t.dim).small());
        ui.add_space(4.0);
    }
}

/// Whether a guest is outside the organisation, and nothing lets them in to the appointment's Teams meeting as
/// far as is known: nothing chosen for the one made here (or on its way, or that Exchange Online is to make),
/// or the organisation's people alone, as Teams said. Of one there that Teams wasn't asked about, nothing is.
pub(crate) fn may_wait(f: &EventForm, s: &Session) -> bool {
    if !f.can_invite || !f.teams_allowed {
        return false;
    }
    let undecided = match known(f) {
        Some(a) => a.lobby == Some(Lobby::Organization),
        None if f.teams_online => !f.teams_online_saved,
        None => (f.teams_fresh || f.teams_wait.is_some()) && (f.teams_access.without || to_make(f, s).lobby.is_none()),
    };
    undecided && guest_outside(f, s)
}

/// Whether a guest's address is of another organisation than the user's: the one Teams is signed in to; in a
/// Microsoft 365 mailbox's calendar, the mailbox's. None known, no guest is said to be outside.
fn guest_outside(f: &EventForm, s: &Session) -> bool {
    let mut own = own_domains(&s.prefs.teams);
    if f.teams_online {
        let mailbox = s.account(&f.account_id()).and_then(|a| outside_address(&a.config.email));
        own.extend(mailbox.map(|a| a.domain().to_string()).filter(|d| !assumed::personal(d)));
    }
    let outside = |entry: &str| {
        let domain = addr::parse_one(entry).and_then(|a| outside_address(&a.email)).map(|a| a.domain().to_string());
        domain.is_some_and(|d| !own.iter().any(|o| o.eq_ignore_ascii_case(&d)))
    };
    !own.is_empty() && [&f.guests, &f.optional].into_iter().any(|line| addr::split_entries(line).into_iter().any(outside))
}

/// Conversation, beside Join, when Teams lists the meeting's: it opens in the main window.
pub(crate) fn conversation_button(ui: &mut Ui, t: &Tokens, f: &EventForm, s: &Session, acts: &mut Vec<Action>) {
    let teams = &s.prefs.teams;
    let link = f.join.as_deref().filter(|l| teams.on && teams.signed_in && teams_meeting_url(l));
    let Some(chat) = link.and_then(|l| s.teams_chat_of_meeting(l)) else { return };
    if widgets::big_button(ui, Icon::Teams, "Conversation", t, true).on_hover_text(tl!("The meeting's conversation")).clicked() {
        acts.push(Action::Run("view.module", json!({"name": quatrelle_engine::ChatService::Teams.module()})));
        acts.push(Action::Run("teams.open", json!({ "chat": chat })));
        acts.push(Action::FocusMain);
    }
}
