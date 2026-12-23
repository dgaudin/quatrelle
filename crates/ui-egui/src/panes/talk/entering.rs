// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window of the conversations a server opens to its users (`talk.openRooms`): all of them as
//! it opens, looked for by name, and joined at a click (`talk.joinRoom`), a password asked for
//! first where there is one. It closes once the conversation is open; closed before, why it wasn't
//! joined is said by a notice ([`each_wake`]), as for the note to oneself.
//!
//! What is hostile here: the names and descriptions are strangers': on one line, cut, never a
//! link. Nothing is joined by reading them, the button that joins is where no name is drawn, and a
//! list that has just changed takes no click: it was meant for what was there ([`TOO_SOON`]). A
//! password is typed in a box that keeps no copy, wiped once sent, and goes with its command alone.

use egui::{Color32, Key, Modifiers, Rect, RichText, Sense, TextEdit, Ui, pos2, vec2};
use quatrelle_engine::model::job::Secret;
use quatrelle_engine::model::pim::talk::{LISTED_MAX, LISTED_TERM, ListedRoom, NotEntered, ROOM_PASSWORD, call_link, row_id};
use quatrelle_engine::model::pim::teams::one_line;
use quatrelle_engine::{Session, TalkEntering, TalkListed};
use serde_json::json;

use crate::dialogs::{button_row, buttons, title};
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, UiState, widgets};

/// How wide the window is, inside: as wide as a dialog gets by itself, or what the app's window
/// has room for.
const WIDTH: f32 = 556.0;
/// How long after the last key the search is asked, in seconds.
const WAIT: f64 = 0.3;
/// A row's height, and how tall the list is: the window doesn't move as one searches.
const ROW_H: f32 = 48.0;
const TALL: f32 = ROW_H * 6.5;
/// How soon after the list changed a click isn't for what is in it now, in seconds.
const TOO_SOON: f64 = 0.4;
/// The most characters of a name in the title of the question about its password.
const SAID: usize = 60;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct EnteringForm {
    /// The account whose server is looked through.
    pub(crate) account: String,
    pub(crate) error: Option<String>,
    /// What is typed in the search, and when it is asked (the window's clock), after a key.
    pub(crate) query: String,
    due: Option<f64>,
    /// The account and the words last asked.
    sent: Option<(String, String)>,
    /// The conversation (its token) being joined from here, and why the last one wasn't.
    pub(crate) joining: Option<String>,
    failed: Option<NotEntered>,
    /// The conversation whose password is asked, in the list's place.
    pub(crate) asking: Option<String>,
    pub(crate) password: Secret,
    /// The keyboard goes to the password at the next frame.
    focus: bool,
    /// The conversation the server didn't keep the user in: joined in the browser.
    browser: Option<String>,
    /// The conversations in the list as it was last drawn (their tokens), and since when (the window's
    /// clock).
    shown: Vec<String>,
    since: f64,
}

/// What opens the window; nothing where no server opens conversations.
pub(crate) fn open(s: &Session) -> Option<Action> {
    let account = s.talk_open_rooms_on().first().map(|a| a.to_string())?;
    Some(Action::Dialog(Dialog::TalkEntering(Box::new(EnteringForm { account, ..EnteringForm::default() }))))
}

/// Why a conversation wasn't joined, or the note opened, at every wake: for the window that asked,
/// else said by a notice.
pub(crate) fn each_wake(s: &mut Session, ui: &mut UiState) {
    let Some((token, why)) = s.take_talk_not_entered() else { return };
    match &mut ui.dialog {
        Some(Dialog::TalkEntering(f)) if token.is_some() && f.joining == token => f.failed = Some(why),
        _ => s.notice(super::why_text(why.said()), true),
    }
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut EnteringForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(ui.available_width().min(WIDTH));
    if joined(f, s) {
        return false;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ui.ctx()) && f.asking.take().is_some() {
        f.password = Secret::default();
        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    }
    let list = s.talk_chats.entering.listed.as_ref().filter(|l| l.account == f.account);
    let asked = f.asking.clone();
    if let Some(room) = asked.and_then(|token| list?.rooms.iter().find(|r| r.token == token)) {
        question(ui, f, room, t, acts);
        return true;
    }
    if f.asking.take().is_some() {
        f.password = Secret::default();
    }
    title(ui, t, "Open conversations");
    note(ui, tl!("You become a participant, and the others see it"), t.dim);
    ui.add_space(4.0);
    let busy = f.joining.is_some() || matches!(s.talk_chats.entering.going, Some(TalkEntering::Waiting { .. }));
    whose(ui, f, s, busy);
    search(ui, f, acts);
    if let Some(e) = &f.error {
        note(ui, e, t.danger);
    }
    in_browser(ui, f, s, acts);
    ui.add_space(4.0);
    let wide = ui.available_width();
    ui.allocate_ui(vec2(wide, TALL), |ui| {
        ui.set_min_size(vec2(wide, TALL));
        found(ui, f, s, list, busy, t, acts);
    });
    button_row(ui, |ui| {
        let stays = !ui.button(tl!("Close")).clicked();
        if busy {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| waiting(ui, tl!("Joining…"), t));
        }
        stays
    })
}

/// How joining went, if it is over: whether the conversation is there (the window is done).
fn joined(f: &mut EnteringForm, s: &Session) -> bool {
    let Some(token) = f.joining.clone() else { return false };
    if let Some(why) = f.failed.take() {
        f.joining = None;
        f.error = Some(super::why_text(why.said()));
        match why {
            NotEntered::Password => ask_password(f, token),
            NotEntered::NotKept => f.browser = Some(token),
            _ => {}
        }
        return false;
    }
    if f.error.is_none() && matches!(&s.talk_chats.entering.going, Some(TalkEntering::Waiting { token: Some(w), .. }) if *w == token) {
        return false;
    }
    f.joining = None;
    f.error.is_none() && s.talk_chats.row(&row_id(&f.account, &token)).is_some()
}

/// The password of `token` asked for, in an empty box.
fn ask_password(f: &mut EnteringForm, token: String) {
    f.password = super::room_password();
    (f.asking, f.focus) = (Some(token), true);
}

/// "This conversation asks for a password", in the list's place.
fn question(ui: &mut Ui, f: &mut EnteringForm, room: &ListedRoom, t: &Tokens, acts: &mut Vec<Action>) {
    title(ui, t, &widgets::shorten(&one_line(&room.name), SAID));
    let asks = tl!("This conversation asks for a password");
    note(ui, asks, t.text);
    let edit = TextEdit::singleline(&mut *f.password.0).hint_text(tl!("Password")).char_limit(ROOM_PASSWORD).desired_width(f32::INFINITY);
    let r = crate::look::secret_box::add(ui, edit, None);
    if std::mem::take(&mut f.focus) {
        r.request_focus();
    }
    // Why it is asked again, or anything else: the first ask is said above already.
    if let Some(e) = f.error.as_ref().filter(|e| *e != asks) {
        note(ui, e, t.danger);
    }
    let (join, cancel) = buttons(ui, t, "Join", !f.password.0.is_empty());
    if join {
        let params = json!({"account": f.account, "token": room.token, "password": f.password.0.as_str()});
        start(f, &room.token, params, acts);
    }
    if join || cancel {
        (f.asking, f.password) = (None, Secret::default());
    }
}

/// `token` asked to be joined.
fn start(f: &mut EnteringForm, token: &str, params: serde_json::Value, acts: &mut Vec<Action>) {
    (f.error, f.browser, f.joining) = (None, None, Some(token.to_string()));
    acts.push(Action::Run("talk.joinRoom", params));
}

/// The account whose server is looked through: chosen where several open conversations, else not said
/// (its address isn't what the others see, nor the server's).
fn whose(ui: &mut Ui, f: &mut EnteringForm, s: &Session, busy: bool) {
    let all = s.talk_open_rooms_on();
    if all.len() < 2 {
        return;
    }
    let email = |id: &str| s.account(id).map(|a| a.config.email.clone()).unwrap_or_default();
    let before = f.account.clone();
    ui.horizontal(|ui| {
        let label = ui.label(tl!("With the account"));
        ui.add_enabled_ui(!busy, |ui| {
            let shown = egui::ComboBox::from_id_salt("talk-entering-account").selected_text(email(&f.account)).show_ui(ui, |ui| {
                for id in all {
                    ui.selectable_value(&mut f.account, id.to_string(), email(id));
                }
            });
            shown.response.labelled_by(label.id);
        });
    });
    if f.account != before {
        (f.error, f.browser) = (None, None);
    }
}

/// The search, asked [`WAIT`] after the last key, at once with Enter, as the window opens and for
/// another account.
fn search(ui: &mut Ui, f: &mut EnteringForm, acts: &mut Vec<Action>) {
    let now = ui.input(|i| i.time);
    // Its own id: the choice of an account, shown over it once a second server is known, doesn't take the
    // keyboard from it.
    let r = ui.add(
        TextEdit::singleline(&mut f.query)
            .id_salt("talk-entering-search")
            .hint_text(tl!("Search"))
            .char_limit(LISTED_TERM)
            .desired_width(f32::INFINITY),
    );
    widgets::named(ui, &r, tl!("Search"), true, None);
    if f.sent.is_none() {
        r.request_focus();
    }
    if r.changed() {
        f.due = Some(now + WAIT);
    }
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if enter {
        r.request_focus();
    }
    let elsewhere = f.sent.as_ref().is_none_or(|(account, _)| *account != f.account);
    let due = f.due.is_some_and(|at| at <= now);
    if let Some(at) = f.due.filter(|_| !due) {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((at - now).max(0.0)));
    }
    if !(enter || elsewhere || due) {
        return;
    }
    f.due = None;
    let ask = (f.account.clone(), f.query.trim().to_string());
    if !enter && f.sent.as_ref() == Some(&ask) {
        return;
    }
    if f.sent.is_some() {
        (f.error, f.browser) = (None, None);
    }
    acts.push(Action::Run("talk.openRooms", json!({"account": ask.0, "query": ask.1})));
    f.sent = Some(ask);
}

/// "Join it in the browser", for the conversation the server didn't keep the user in.
fn in_browser(ui: &mut Ui, f: &EnteringForm, s: &Session, acts: &mut Vec<Action>) {
    let base = s.account(&f.account).and_then(|a| a.config.nextcloud.as_deref());
    if let (Some(token), Some(base)) = (&f.browser, base)
        && ui.button(tl!("Join it in the browser")).clicked()
    {
        acts.push(Action::OpenUrl(call_link(base, token)));
    }
}

/// What the search found, or where it stands.
fn found(ui: &mut Ui, f: &mut EnteringForm, s: &Session, list: Option<&TalkListed>, busy: bool, t: &Tokens, acts: &mut Vec<Action>) {
    if let Some(why) = list.and_then(|l| l.error.as_deref()) {
        // The same is said once.
        let said = super::why_text(why);
        if f.error.as_ref() != Some(&said) {
            note(ui, &said, t.danger);
        }
    }
    let rooms = list.map(|l| l.rooms.as_slice()).unwrap_or_default();
    if rooms.is_empty() {
        f.shown.clear();
        match list {
            Some(l) if l.waiting.is_none() && l.error.is_none() => note(ui, tl!("No open conversation found"), t.dim),
            Some(l) if l.waiting.is_some() => waiting(ui, if l.term.is_empty() { tl!("Loading…") } else { tl!("Searching…") }, t),
            _ => {}
        }
        return;
    }
    if rooms.len() >= LISTED_MAX {
        note(ui, &tf!("Only the first {n} are listed here: search for another by its name", n = widgets::count_text(LISTED_MAX as u64)), t.dim);
    }
    let now = ui.input(|i| i.time);
    if !rooms.iter().map(|r| r.token.as_str()).eq(f.shown.iter().map(String::as_str)) {
        f.shown = rooms.iter().map(|r| r.token.clone()).collect();
        f.since = now;
    }
    let meant = now - f.since >= TOO_SOON;
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = egui::ScrollArea::vertical().id_salt("talk-entering").auto_shrink([false, false]);
    area.show_rows(ui, ROW_H, rooms.len(), |ui, range| {
        for r in rooms.get(range).unwrap_or_default() {
            if row(ui, r, s.talk_chats.row(&row_id(&f.account, &r.token)).is_some(), busy, t) && meant {
                (f.error, f.browser) = (None, None);
                if r.password && s.talk_chats.row(&row_id(&f.account, &r.token)).is_none() {
                    ask_password(f, r.token.clone());
                } else {
                    let params = json!({"account": f.account, "token": r.token});
                    start(f, &r.token, params, acts);
                }
            }
        }
    });
}

/// A conversation: its name, its description on one line (the tip has the rest), a lock where it
/// has a password, and Join, or Open for one the user is in (`there`). Whether that was clicked.
fn row(ui: &mut Ui, r: &ListedRoom, there: bool, busy: bool, t: &Tokens) -> bool {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW_H));
    let resp = ui.interact(rect, egui::Id::unique(("talk-open-room", r.token.as_str())), Sense::hover());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover_row);
    }
    let (name, about) = (one_line(&r.name), one_line(&r.description));
    let label = if there { "Open" } else { "Join" };
    let wide = widgets::plain_button_w(ui, label) + 16.0;
    let place = Rect::from_center_size(pos2(rect.right() - 10.0 - wide / 2.0, rect.center().y), vec2(wide, 26.0));
    let mut end = place.left() - 10.0;
    if r.password && !there {
        let lock = Rect::from_center_size(pos2(end - 8.0, rect.center().y), vec2(16.0, 16.0));
        icons::paint(ui.painter(), lock, Icon::Lock, t.dim);
        end = lock.left() - 8.0;
    }
    let (x, room) = (rect.left() + 8.0, (end - rect.left() - 8.0).max(1.0));
    let g = widgets::one_line(ui, &name, theme::regular(13.5), t.text, room);
    let under = (!about.is_empty()).then(|| widgets::one_line(ui, &about, theme::regular(12.0), t.dim, room));
    let tall = g.size().y + under.as_ref().map_or(0.0, |u| u.size().y + 2.0);
    let top = rect.center().y - tall / 2.0;
    let cut = g.elided || under.as_ref().is_some_and(|u| u.elided);
    let below = top + g.size().y + 2.0;
    ui.painter().galley(pos2(x, top), g, t.text);
    if let Some(u) = under {
        ui.painter().galley(pos2(x, below), u, t.dim);
    }
    if cut {
        resp.on_hover_text(if r.description.is_empty() { name.clone() } else { format!("{name}\n{}", r.description) });
    }
    let button = ui.push_id(("talk-open-room-go", r.token.as_str()), |ui| {
        ui.add_enabled_ui(!busy, |ui| ui.put(place, egui::Button::new(tl!(label)).wrap_mode(egui::TextWrapMode::Extend))).inner
    });
    let button = button.inner;
    // Named by what it joins, its password said, for a screen reader.
    let password = if r.password && !there { format!(", {}", tl!("This conversation asks for a password")) } else { String::new() };
    let about = if about.is_empty() { about } else { format!(", {about}") };
    widgets::named(ui, &button, &format!("{}: {name}{about}{password}", tl!(label)), !busy, None);
    if button.gained_focus() {
        // With the rows beside it, so that Tab always has one to go to.
        ui.scroll_to_rect_animation(rect.expand2(vec2(0.0, ROW_H)), None, egui::style::ScrollAnimation::none());
    }
    button.clicked()
}

/// A line of the window, as long as it needs.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).wrap());
}

/// Something waited for.
fn waiting(ui: &mut Ui, text: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.0));
        ui.label(RichText::new(text).size(12.5).color(t.dim));
    });
}
