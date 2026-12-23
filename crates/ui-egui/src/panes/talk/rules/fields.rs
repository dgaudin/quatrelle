// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The lines of the window of a conversation's settings: what each is, what changes it, and under it
//! why it can't be changed or wasn't. Only what the conversation has is drawn
//! ([`RuleState::Absent`]); nothing is shown changed before the server says so, and while one
//! change is on its way the others wait for it.

use egui::{Align, Label, Layout, RichText, TextEdit, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::dates;
use quatrelle_engine::model::job::Secret;
use quatrelle_engine::model::pim::talk::{
    EXPIRE_CHOICES, FixedBy, MentionAll, OpenTo, ROOM_PASSWORD, RuleError, RuleKey, RuleState, Rules, TalkRoom,
};
use quatrelle_engine::model::pim::teams::{ChatKind, MAX_CHAT_NAME, MAX_DESCRIPTION, check_description, check_name};
use serde_json::json;

use super::{RulesForm, note};
use crate::icons::{self, Icon};
use crate::theme::Tokens;
use crate::{Action, widgets};

/// How wide the lists of choices are.
const CHOICES: f32 = 200.0;
/// How tall a line is, at least.
const LINE: f32 = 26.0;
/// How tall the description's box is, at most: a longer one scrolls.
const ABOUT: f32 = 58.0;

/// Whether setting `key` can be changed.
pub(super) fn can(rules: &Rules, key: RuleKey) -> bool {
    rules.of(key) == RuleState::Possible
}

/// What a line is drawn with.
struct Line<'a> {
    s: &'a Session,
    room: &'a TalkRoom,
    rules: &'a Rules,
    going: Option<RuleKey>,
    t: &'a Tokens,
}

impl Line<'_> {
    /// Whether the conversation has setting `key`: it is drawn only then.
    fn has(&self, key: RuleKey) -> bool {
        self.rules.of(key) != RuleState::Absent
    }

    /// `label`, and at the end of the line what `control` draws (given the label's id), which acts
    /// only when `key` can be changed and nothing is on its way.
    fn draw<R>(&self, ui: &mut Ui, key: RuleKey, label: &str, icon: Option<Icon>, control: impl FnOnce(&mut Ui, egui::Id) -> R) -> R {
        let room = ui.available_width();
        ui.horizontal(|ui| {
            // The label wraps in what the control leaves it.
            let wide = (room - CHOICES - 24.0).max(120.0);
            let named = ui.allocate_ui_with_layout(vec2(wide, LINE), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(wide);
                if let Some(icon) = icon {
                    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                    icons::paint(ui.painter(), rect, icon, self.t.accent);
                }
                ui.add(Label::new(RichText::new(label).color(self.t.text)).wrap()).id
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let open = can(self.rules, key) && self.going.is_none();
                let r = ui.add_enabled_ui(open, |ui| control(ui, named.inner)).inner;
                if self.going == Some(key) {
                    ui.add(egui::Spinner::new().size(14.0));
                }
                r
            })
            .inner
        })
        .inner
    }

    /// Under the line of `key`: what keeps it as it is, and why it wasn't changed.
    fn why(&self, ui: &mut Ui, f: &RulesForm, key: RuleKey) {
        // Who moderates nothing here is told once, for all of them.
        if let RuleState::Fixed(by) = self.rules.of(key)
            && by != FixedBy::NotModerator
        {
            locked(ui, tl!(by.said(key)), self.t);
        }
        if let Some(why) = f.error.as_ref().filter(|_| f.asked == Some(key)) {
            note(ui, why, self.t.danger);
        } else if let Some((_, why)) = self.s.talk_rule_refused(&f.chat).filter(|(k, _)| *k == key) {
            match why {
                RuleError::Forced | RuleError::Preserved => locked(ui, &crate::panes::talk::rule_text(why), self.t),
                why => note(ui, &crate::panes::talk::rule_text(why), self.t.danger),
            }
        }
    }
}

/// `text` after a lock: what nobody can change from here.
fn locked(ui: &mut Ui, text: &str, t: &Tokens) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
        icons::paint(ui.painter(), rect, Icon::Lock, t.dim);
        note(ui, text, t.dim);
    });
}

/// A password's box, `wide` points wide at most.
pub(super) fn password_box(ui: &mut Ui, password: &mut Secret, wide: f32) -> egui::Response {
    crate::look::secret_box::add(ui, TextEdit::singleline(&mut *password.0).char_limit(ROOM_PASSWORD).desired_width(wide), None)
}

/// Every line, in the order they are read.
pub(super) fn lines(ui: &mut Ui, f: &mut RulesForm, s: &Session, room: &TalkRoom, rules: &Rules, t: &Tokens, acts: &mut Vec<Action>) {
    let l = Line { s, room, rules, going: s.talk_rule_going(&f.chat), t };
    if RuleKey::ALL.into_iter().all(|k| matches!(rules.of(k), RuleState::Absent | RuleState::Fixed(FixedBy::NotModerator))) {
        locked(ui, tl!("Only a moderator can change this"), t);
    }
    // What was refused before it was a line's.
    if let Some(why) = f.error.as_ref().filter(|_| f.asked.is_none()) {
        note(ui, why, t.danger);
    }
    if l.has(RuleKey::Expire) {
        expiring(ui, f, &l, acts);
        ui.separator();
    }
    if l.has(RuleKey::Name) {
        name(ui, f, &l, acts);
    }
    if l.has(RuleKey::Description) {
        description(ui, f, &l, acts);
    }
    if l.has(RuleKey::Name) || l.has(RuleKey::Description) {
        ui.separator();
    }
    if l.has(RuleKey::Guests) {
        guests(ui, f, &l, acts);
    }
    if l.has(RuleKey::Password) {
        password(ui, f, &l, acts);
    } else if !f.opening {
        f.password = None;
    }
    if l.has(RuleKey::OpenTo) {
        open_to(ui, f, &l, acts);
    }
    if l.has(RuleKey::ReadOnly) {
        read_only(ui, f, &l, acts);
    }
    if l.has(RuleKey::Lobby) {
        waiting_room(ui, f, &l, acts);
    }
    if l.has(RuleKey::MentionAll) {
        mention_all(ui, f, &l, acts);
    }
}

/// A list of choices, `shown` the one there is: the one picked, when it is another.
fn choices<T: PartialEq + Copy>(
    ui: &mut Ui,
    id: &str,
    label: egui::Id,
    now: T,
    all: impl IntoIterator<Item = T>,
    said: impl Fn(T) -> String,
) -> Option<T> {
    let mut picked = None;
    let list = egui::ComboBox::from_id_salt(("talk-rules", id)).width(CHOICES).selected_text(said(now)).show_ui(ui, |ui| {
        for one in all {
            if ui.selectable_label(one == now, said(one)).clicked() && one != now {
                picked = Some(one);
            }
        }
    });
    list.response.labelled_by(label);
    picked
}

fn expiring(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let now = l.room.expire_after;
    let picked = l.draw(ui, RuleKey::Expire, tl!("Messages expire after"), Some(Icon::Clock), |ui, label| {
        choices(ui, "expire", label, now, EXPIRE_CHOICES, lasting)
    });
    if let Some(secs) = picked {
        f.ask(RuleKey::Expire, json!({"expiration": secs}), acts);
    }
    l.why(ui, f, RuleKey::Expire);
}

/// A text's box, drawn by `edit` given its width, and Save at the end of its line; what `edit`
/// returned, and whether Save was pressed.
fn with_save<R>(ui: &mut Ui, open: bool, ready: bool, edit: impl FnOnce(&mut Ui, f32) -> R) -> (R, bool) {
    ui.add_enabled_ui(open, |ui| {
        ui.horizontal_top(|ui| {
            // The button's outline is counted too: the line ends where the others do.
            let save = widgets::plain_button_w(ui, "Save") + 2.0;
            let wide = (ui.available_width() - save - ui.spacing().item_spacing.x).max(80.0);
            let r = ui.allocate_ui_with_layout(vec2(wide, 0.0), Layout::top_down(Align::Min), |ui| edit(ui, wide)).inner;
            (r, ui.add_enabled(ready, egui::Button::new(tl!("Save"))).clicked())
        })
        .inner
    })
    .inner
}

/// The name: changed as from its menu.
fn name(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    f.title.follow(&l.room.name);
    let open = can(l.rules, RuleKey::Name);
    let label = ui.label(RichText::new(tl!("Name")).color(l.t.dim)).id;
    let ready = f.title.changed() && check_name(&f.title.text).is_ok();
    let (r, saved) = with_save(ui, open, ready, |ui, wide| {
        ui.add(TextEdit::singleline(&mut f.title.text).char_limit(MAX_CHAT_NAME).desired_width(wide)).labelled_by(label)
    });
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if saved || (ready && entered) {
        acts.push(Action::Run("talk.rename", json!({"chat": f.chat, "name": f.title.text.trim()})));
    }
    l.why(ui, f, RuleKey::Name);
}

fn description(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    f.about.follow(&l.room.description);
    let open = can(l.rules, RuleKey::Description);
    let label = ui.label(RichText::new(tl!("Description")).color(l.t.dim)).id;
    // What the server takes; one longer already isn't cut by its being looked at.
    let account = l.s.talk_chats.account_of(&f.chat).and_then(|a| l.s.nextcloud.accounts.get(a));
    let said = account.and_then(|n| n.caps.as_ref()).map_or(0, |c| usize::try_from(c.description_max).unwrap_or(0));
    let most = if said == 0 { MAX_DESCRIPTION } else { said.min(MAX_DESCRIPTION) };
    let ready = f.about.changed() && f.about.text.chars().count() <= most && check_description(&f.about.text).is_ok();
    let ((), saved) = with_save(ui, open, ready, |ui, wide| {
        egui::ScrollArea::vertical().id_salt("talk-rules-about").max_height(ABOUT).min_scrolled_height(ABOUT).show(ui, |ui| {
            ui.add(TextEdit::multiline(&mut f.about.text).desired_rows(2).desired_width(wide)).labelled_by(label);
        });
    });
    if saved {
        acts.push(Action::Run("talk.describe", json!({"chat": f.chat, "text": f.about.text.trim()})));
    }
    l.why(ui, f, RuleKey::Description);
}

/// The switch of guests: on, it asks first; off, it is asked at once.
fn guests(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let label = tl!("Guests can join with the link");
    let mut on = l.room.kind == ChatKind::Public;
    if l.draw(ui, RuleKey::Guests, label, None, |ui, _| widgets::switch(ui, l.t, &mut on, label).changed()) {
        if on {
            (f.opening, f.password, f.error) = (true, None, None);
        } else {
            f.ask(RuleKey::Guests, json!({"guests": false}), acts);
        }
    }
    l.why(ui, f, RuleKey::Guests);
}

/// The password of a conversation guests can join: whether there is one, never which.
fn password(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let set = l.room.has_password;
    let mut asked = None;
    let label = if set { tl!("Password: set") } else { tl!("Password: none") };
    ui.indent("talk-rules-password", |ui| {
        if f.password.is_none() {
            let (change, off) = l.draw(ui, RuleKey::Password, label, None, |ui, _| {
                let off = set && !l.rules.password_needed && ui.button(tl!("Take off")).clicked();
                (ui.button(if set { tl!("Change…") } else { tl!("Set a password…") }).clicked(), off)
            });
            if change {
                f.password = Some(crate::panes::talk::room_password());
                ui.data_mut(|d| d.insert_temp(typing_id(), true));
            }
            if off {
                asked = Some(json!({"password": null}));
            }
            return;
        }
        let named = ui.label(tl!("Password")).id;
        let open = can(l.rules, RuleKey::Password) && l.going.is_none();
        ui.horizontal(|ui| {
            let Some(typed) = f.password.as_mut() else { return };
            let r = password_box(ui, typed, CHOICES).labelled_by(named);
            if ui.data_mut(|d| d.remove_temp::<bool>(typing_id())).is_some() {
                r.request_focus();
            }
            let ready = open && !typed.0.is_empty();
            let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let set = ui.add_enabled(ready, egui::Button::new(tl!("Set"))).clicked() || (ready && entered);
            if set {
                asked = f.password.take().map(|p| json!({"password": p.0.as_str()}));
            } else if ui.button(tl!("Cancel")).clicked() {
                f.password = None;
            }
        });
        if l.rules.password_needed {
            note(ui, tl!("This server wants a password here"), l.t.dim);
        }
    });
    if let Some(params) = asked {
        f.ask(RuleKey::Password, params, acts);
    }
    l.why(ui, f, RuleKey::Password);
}

/// Where it is noted that the password's box just appeared: it takes the keyboard.
fn typing_id() -> egui::Id {
    egui::Id::unique("talk-rules-typing")
}

fn open_to(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let now = l.room.open_to;
    // Nothing says whether the server has accounts for guests: that choice is shown when it is made.
    let all = OpenTo::ALL.into_iter().filter(|o| *o != OpenTo::Everyone || now == OpenTo::Everyone);
    let said = |o| {
        match o {
            OpenTo::Participants => tl!("Participants only"),
            OpenTo::Users => tl!("Users of this server"),
            OpenTo::Everyone => tl!("Users of this server and guest accounts"),
        }
        .to_string()
    };
    let picked = l.draw(ui, RuleKey::OpenTo, tl!("Open to"), None, |ui, label| choices(ui, "open-to", label, now, all, said));
    if let Some(who) = picked {
        f.ask(RuleKey::OpenTo, json!({"openTo": who.code()}), acts);
    }
    l.why(ui, f, RuleKey::OpenTo);
}

fn read_only(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let (label, mut on) = (tl!("Read-only: no one can write or call"), l.room.read_only);
    if l.draw(ui, RuleKey::ReadOnly, label, None, |ui, _| widgets::switch(ui, l.t, &mut on, label).changed()) {
        f.ask(RuleKey::ReadOnly, json!({"readOnly": on}), acts);
    }
    l.why(ui, f, RuleKey::ReadOnly);
}

/// The waiting room, and when it ends: a day and a time as they are written, local.
fn waiting_room(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let (label, mut on) = (tl!("Waiting room: only moderators come in"), l.room.lobby);
    if l.draw(ui, RuleKey::Lobby, label, None, |ui, _| widgets::switch(ui, l.t, &mut on, label).changed()) {
        f.until = None;
        f.ask(RuleKey::Lobby, json!({"lobby": on}), acts);
    }
    if l.room.lobby {
        ui.indent("talk-rules-until", |ui| until(ui, f, l, acts));
    } else {
        f.until = None;
    }
    l.why(ui, f, RuleKey::Lobby);
}

/// When the waiting room ends.
fn until(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let clock = &l.s.clock;
    let ends = l.room.lobby_until;
    let Some((day, time)) = f.until.as_mut() else {
        let said = if ends > 0 {
            tf!("until {when}", when = crate::i18n::date(&dates::full_time(ends, clock)))
        } else {
            tl!("until it is taken off").to_string()
        };
        if l.draw(ui, RuleKey::Lobby, &said, None, |ui, _| ui.button(tl!("Change…")).clicked()) {
            let at = dates::civil(if ends > clock.now { ends } else { clock.now.saturating_add(3600) }, clock);
            f.until = Some((format!("{:04}-{:02}-{:02}", at.year, at.month, at.day), format!("{:02}:{:02}", at.hour, at.minute)));
        }
        return;
    };
    let mut asked = None;
    let mut leave = false;
    let when = crate::reading::parse_local(day, time).map(|(d, m)| clock.utc(d.saturating_mul(86_400).saturating_add(m * 60)));
    let ahead = when.filter(|w| *w > clock.now);
    let open = can(l.rules, RuleKey::Lobby) && l.going.is_none();
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(tl!("Date")).id;
        ui.add(TextEdit::singleline(day).desired_width(90.0).hint_text(tl!("YYYY-MM-DD"))).labelled_by(label);
        let label = ui.label(tl!("Time")).id;
        ui.add(TextEdit::singleline(time).desired_width(50.0).hint_text("HH:MM")).labelled_by(label);
        if ui.add_enabled(open && ahead.is_some(), egui::Button::new(tl!("Set"))).clicked() {
            asked = ahead;
        }
        // Back to a waiting room with no end.
        if ends > 0 && ui.add_enabled(open, egui::Button::new(tl!("until it is taken off"))).clicked() {
            asked = Some(0);
        }
        leave = ui.button(tl!("Cancel")).clicked();
    });
    if when.is_some() && ahead.is_none() {
        note(ui, tl!("Pick a time in the future."), l.t.danger);
    }
    if let Some(at) = asked {
        f.until = None;
        f.ask(RuleKey::Lobby, if at > 0 { json!({"lobby": true, "until": at}) } else { json!({"lobby": true}) }, acts);
    } else if leave {
        f.until = None;
    }
}

fn mention_all(ui: &mut Ui, f: &mut RulesForm, l: &Line<'_>, acts: &mut Vec<Action>) {
    let said = |m| {
        match m {
            MentionAll::Everyone => tl!("Everyone"),
            MentionAll::Moderators => tl!("Moderators only"),
        }
        .to_string()
    };
    let now = MentionAll::of_room(l.room);
    let picked =
        l.draw(ui, RuleKey::MentionAll, tl!("Who can write @all"), None, |ui, label| choices(ui, "mention-all", label, now, MentionAll::ALL, said));
    if let Some(who) = picked {
        f.ask(RuleKey::MentionAll, json!({"mentionAll": who.code()}), acts);
    }
    l.why(ui, f, RuleKey::MentionAll);
}

/// How long messages last, in words: the choices the window offers have their own, any other the
/// server says is told in the largest unit that says it whole.
pub(crate) fn lasting(secs: u32) -> String {
    match secs {
        0 => tl!("Never").to_string(),
        3_600 => tl!("1 hour").to_string(),
        28_800 => tl!("8 hours").to_string(),
        86_400 => tl!("1 day").to_string(),
        604_800 => tl!("1 week").to_string(),
        2_419_200 => tl!("4 weeks").to_string(),
        n if n % 86_400 == 0 => tf!("{n} days", n = n / 86_400),
        n if n % 3_600 == 0 => tf!("{n} hours", n = n / 3_600),
        n => tf!("{n} minutes", n = n.div_ceil(60)),
    }
}
