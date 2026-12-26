// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Notifications: what shows on the desktop, in one place. Do not disturb
//! first (a silence for a while, quiet hours, what goes through them), then what the desktop
//! itself does with the notifications and one to try, then a card per source: the mail, the
//! reminders, Talk, Teams and Webex when they're used. Every change is a command (`notify.…`).

use quatrelle_engine::model::pim::teams::NotifyOf;
use quatrelle_engine::model::{FolderRole, dates};
use quatrelle_engine::{AccountState, ChatService, MailButton, MailOf, SilenceFor, WORK_STEP, time_of_day_text};

use super::work_days::{WEEKDAYS, in_reading_order};
use super::*;
use crate::NoticesHidden;

pub(super) fn notifications(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    silence(s, &t, ui, acts);
    desktop(st, &t, ui, acts);
    mail(s, &t, ui, acts);
    reminders(s, &t, ui, acts);
    if s.talk_available() {
        chats(s, &t, ui, ChatService::Talk, acts);
    }
    if s.prefs.teams.on && !cfg!(target_arch = "wasm32") {
        chats(s, &t, ui, ChatService::Teams, acts);
    }
    if s.prefs.webex_chat.on && !cfg!(target_arch = "wasm32") {
        chats(s, &t, ui, ChatService::Webex, acts);
    }
}

/// The way here from the pages the settings used to be on.
pub(super) fn link_row(t: &Tokens, ui: &mut Ui, first: bool, acts: &mut Vec<Action>) {
    setting_row(ui, t, first, name(t, tl!("Desktop notifications")), None, |ui| {
        if ui.link(tl!("Notifications settings")).clicked() {
            acts.push(Action::NotificationsOptions);
        }
    });
}

/// Until when the silence that holds lasts, in words; none while nothing is silenced.
pub(crate) fn silent_until(s: &Session) -> Option<String> {
    let silence = s.silence()?;
    let Some(until) = silence.until else { return Some(tl!("Until I turn it off").to_string()) };
    let at = dates::civil(until, &s.clock);
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    Some(match s.clock.local(until).div_euclid(86_400).saturating_sub(dates::today(&s.clock)) {
        0 => tf!("Until {time}", time = time),
        1 => tf!("Until tomorrow at {time}", time = time),
        _ => tf!("Until {time}", time = format!("{} {time}", crate::i18n::date(&dates::day_label(s.clock.local(until).div_euclid(86_400))))),
    })
}

fn how_long(f: SilenceFor) -> &'static str {
    match f {
        SilenceFor::HalfHour => tl!("For 30 minutes"),
        SilenceFor::Hour => tl!("For 1 hour"),
        SilenceFor::Tomorrow => tl!("Until tomorrow at 8:00"),
        SilenceFor::UntilEnded => tl!("Until I turn it off"),
    }
}

/// A switch that runs `command` with `param` set to what it was put to.
fn switch(
    ui: &mut Ui,
    t: &Tokens,
    on: bool,
    label: &str,
    (command, mut params, param): (&'static str, serde_json::Value, &str),
    acts: &mut Vec<Action>,
) {
    let mut v = on;
    if widgets::switch(ui, t, &mut v, label).changed() {
        params[param] = json!(v);
        acts.push(Action::Run(command, params));
    }
}

fn silence(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let o = Rows(t);
    let q = &s.prefs.notifying.quiet;
    let about = tl!("Nothing shows on the desktop and nothing sounds. The badges and counts go on.");
    o.group(ui, tl!("Do not disturb"), Some(about), &mut |ui| {
        let held = s.silence();
        let until = silent_until(s).map(|u| if held.is_some_and(|h| h.hours) { tf!("Quiet hours: {until}", until = u) } else { u });
        o.setting(ui, true, tl!("Silence everything"), until.as_deref(), &mut |ui| {
            // How long the switch asks for, as last chosen here.
            let id = egui::Id::unique("options-silence-for");
            let chosen = ui.data(|d| d.get_temp::<&'static str>(id)).and_then(SilenceFor::from_code).unwrap_or(SilenceFor::Hour);
            let mut on = held.is_some();
            if widgets::switch(ui, t, &mut on, tl!("Silence everything")).changed() {
                acts.push(Action::Run("notify.silence", json!({"for": if on { chosen.code() } else { "end" }})));
            }
            egui::ComboBox::from_id_salt("options-silence").width(190.0).selected_text(how_long(chosen)).show_ui(ui, |ui| {
                for f in SilenceFor::ALL {
                    if ui.selectable_label(f == chosen, how_long(f)).clicked() {
                        ui.data_mut(|d| d.insert_temp(id, f.code()));
                        // Silent already: for that long from now.
                        if held.is_some() {
                            acts.push(Action::Run("notify.silence", json!({"for": f.code()})));
                        }
                    }
                }
            });
        });
        o.setting(ui, false, tl!("Quiet hours"), Some(tl!("Every day at the same time, on the days chosen")), &mut |ui| {
            switch(ui, t, q.hours, tl!("Quiet hours"), ("notify.quietHours", json!({}), "on"), acts);
        });
        if q.hours {
            hours(s, t, ui, acts);
        }
        o.setting(ui, false, tl!("Reminders still come through"), None, &mut |ui| {
            switch(ui, t, !q.reminders, tl!("Reminders still come through"), ("notify.through", json!({}), "reminders"), acts);
        });
        if s.talk_available() {
            o.setting(ui, false, tl!("Talk calls still ring"), None, &mut |ui| {
                switch(ui, t, !q.calls, tl!("Talk calls still ring"), ("notify.through", json!({}), "calls"), acts);
            });
        }
    });
}

/// The quiet hours: from, to, and the days they begin on.
fn hours(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let q = &s.prefs.notifying.quiet;
    let (from, to) = q.times();
    let overnight = (to <= from).then(|| note(t, tl!("They end the next day")));
    setting_row(ui, t, false, name(t, tl!("From and to")), overnight, |ui| {
        in_reading_order(ui, |ui| {
            time(ui, "from", from, acts);
            ui.label(RichText::new(tl!("to")).color(t.dim));
            time(ui, "to", to, acts);
        });
    });
    setting_row(ui, t, false, name(t, tl!("Days")), Some(note(t, tl!("The days they begin on"))), |ui| {
        in_reading_order(ui, |ui| {
            for d in dates::week_days(s.clock.first_day) {
                let day = WEEKDAYS.get(d as usize).copied().unwrap_or("");
                let mut on = q.days.contains(&d);
                if widgets::checkbox_wrapped(ui, &mut on, tl!(day)).changed() {
                    let days: Vec<u32> = (0..7).filter(|x| if *x == d { on } else { q.days.contains(x) }).collect();
                    acts.push(Action::Run("notify.quietHours", json!({"days": days})));
                }
            }
        });
    });
}

/// A time of day picked by the half hour.
fn time(ui: &mut Ui, what: &'static str, now: u16, acts: &mut Vec<Action>) {
    egui::ComboBox::from_id_salt(("options-quiet", what)).width(80.0).selected_text(time_of_day_text(now)).show_ui(ui, |ui| {
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for m in (0..24 * 60 / WORK_STEP).map(|i| i * WORK_STEP) {
                if ui.selectable_label(m == now, time_of_day_text(m)).clicked() {
                    acts.push(Action::Run("notify.quietHours", json!({ what: time_of_day_text(m) })));
                }
            }
        });
    });
}

/// What the desktop says it does with the notifications, when it hides them; and one to try.
fn desktop(st: &UiState, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let hidden = st.desktop_look.hidden.map(|h| match h {
        NoticesHidden::DoNotDisturb => tl!("Your desktop is in Do Not Disturb: it hides notifications"),
        NoticesHidden::TurnedOff => tl!("Your desktop's settings hide Quatrelle's notifications"),
    });
    Rows(t).group(ui, tl!("Your desktop"), None, &mut |ui| {
        if let Some(why) = hidden {
            egui::Frame::new().fill(t.warn.gamma_multiply(0.12)).corner_radius(6).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    crate::look::icons::paint(ui.painter(), r, Icon::Warning, t.warn);
                    ui.add(egui::Label::new(RichText::new(why).color(t.text)).wrap());
                });
            });
            ui.add_space(4.0);
        }
        setting_row(ui, t, true, name(t, tl!("Show a notification now")), Some(note(t, tl!("To see where your desktop puts them"))), |ui| {
            if ui.button(tl!("Try it")).clicked() {
                acts.push(Action::TryNotification);
            }
        });
    });
}

/// A source's rows with a switch: what it's called, more about it, whether it's on, its param.
fn rows(t: &Tokens, ui: &mut Ui, source: &str, first: bool, list: &[(&str, Option<&str>, bool, &str)], acts: &mut Vec<Action>) {
    for (i, (label, about, on, param)) in list.iter().enumerate() {
        setting_row(ui, t, first && i == 0, name(t, label), about.map(|a| note(t, a)), |ui| {
            switch(ui, t, *on, label, ("notify.source", json!({"source": source}), param), acts);
        });
    }
}

fn mail(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let (p, n) = (&s.prefs, &s.prefs.notifying);
    let o = Rows(t);
    o.group(ui, tl!("Mail"), None, &mut |ui| {
        rows(t, ui, "mail", true, &[(tl!("Show a desktop notification when new mail arrives"), None, p.notify, "show")], acts);
        if p.notify {
            let sound = tl!("The sound the system has for new mail, at the system's volume");
            let list = [
                (tl!("Play the system's new mail sound"), Some(sound), p.notify_sound, "sound"),
                (tl!("Show the subject"), Some(tl!("When off, only who wrote")), n.mail_text, "text"),
            ];
            rows(t, ui, "mail", false, &list, acts);
            which_mail(s, t, ui, acts);
            // macOS shows none without unsafe code, and a page of the web has no such notification.
            if !cfg!(any(target_os = "macos", target_arch = "wasm32")) {
                mail_buttons(s, t, ui, acts);
            }
        }
        let label = tl!("Show an envelope in the notification area while new mail is unread");
        o.setting(ui, false, label, None, &mut |ui| o.switch(ui, p.envelope, label, "view.envelope", acts));
    });
}

/// Which new mail is told: for them all, then an account apart where there are several.
fn which_mail(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let words = |of| match of {
        MailOf::All => tl!("All new mail"),
        MailOf::Inbox => tl!("What stays in the Inbox"),
        MailOf::Focused => tl!("Focused only"),
        MailOf::People => tl!("My contacts and favorites"),
        MailOf::None => tl!("None"),
    };
    let n = &s.prefs.notifying;
    // `account`: none for them all.
    let mut choose = |ui: &mut Ui, account: Option<&str>, own: Option<MailOf>| {
        let shown = own.map_or(tl!("As above"), words);
        egui::ComboBox::from_id_salt(("options-notify-mail", account)).width(230.0).selected_text(shown).show_ui(ui, |ui| {
            if account.is_some() && ui.selectable_label(own.is_none(), tl!("As above")).clicked() {
                acts.push(Action::Run("notify.mail", json!({"account": account, "of": "default"})));
            }
            for of in MailOf::ALL {
                if ui.selectable_label(own == Some(of), words(of)).clicked() {
                    acts.push(Action::Run("notify.mail", json!({"account": account, "of": of.code()})));
                }
            }
        });
    };
    let about = tl!("A message a rule files in another folder is told with all new mail only");
    setting_row(ui, t, false, name(t, tl!("For which mail")), Some(note(t, about)), |ui| choose(ui, None, Some(n.mail_of)));
    // (The Archives account and its like get no new mail.)
    let told: Vec<&AccountState> = s.accounts.iter().filter(|a| a.folder(FolderRole::Inbox).is_some()).collect();
    if told.len() < 2 && n.mail_accounts.is_empty() {
        return;
    }
    for a in told {
        let id = a.config.id.as_str();
        setting_row(ui, t, false, name(t, a.shown_name()), None, |ui| choose(ui, Some(id), n.mail_accounts.get(id).copied()));
    }
}

/// The buttons a new mail notification has.
fn mail_buttons(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let n = &s.prefs.notifying;
    let about = if n.mail_text {
        tl!("They act on the message it shows, where the desktop shows buttons")
    } else {
        tl!("They act on the message it shows, where the desktop shows buttons. The subject hidden, there are none while the computer is locked.")
    };
    setting_row(ui, t, false, name(t, tl!("Buttons on the notification")), Some(note(t, about)), |ui| {
        in_reading_order(ui, |ui| {
            for b in MailButton::ALL {
                let mut on = n.mail_buttons.contains(&b);
                if widgets::checkbox_wrapped(ui, &mut on, crate::app::mail_button_words(b)).changed() {
                    let buttons: Vec<&str> =
                        MailButton::ALL.into_iter().filter(|x| if *x == b { on } else { n.mail_buttons.contains(x) }).map(MailButton::code).collect();
                    acts.push(Action::Run("notify.mail", json!({"buttons": buttons})));
                }
            }
        });
    });
}

fn reminders(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let (p, n) = (&s.prefs, &s.prefs.notifying);
    let o = Rows(t);
    o.group(ui, tl!("Reminders"), None, &mut |ui| {
        rows(t, ui, "reminders", true, &[(tl!("Show a notification when a reminder comes"), None, n.reminders, "show")], acts);
        if n.reminders {
            let list = [
                (tl!("Play a sound"), None, n.reminders_sound, "sound"),
                (tl!("Show what it's about"), Some(tl!("When off, only that there is one, and when")), n.reminders_text, "text"),
            ];
            rows(t, ui, "reminders", false, &list, acts);
        }
        let label = tl!("Show reminders on top of other windows");
        let about = tl!("The Reminders window opens in a window of its own when a reminder comes, even while Quatrelle is minimized");
        o.setting(ui, false, label, Some(about), &mut |ui| o.switch(ui, p.reminders_on_top, label, "view.remindersOnTop", acts));
    });
}

/// Talk's, Teams' or Webex's card: another messaging service gets one the same way.
fn chats(s: &Session, t: &Tokens, ui: &mut Ui, service: ChatService, acts: &mut Vec<Action>) {
    let own = s.prefs.chat_notify(service);
    let (source, title, about) = match service {
        ChatService::Talk => {
            ("talk", tl!("Talk"), tl!("What a conversation is set to on the Nextcloud server comes before what is chosen here: its bell changes it."))
        }
        ChatService::Teams => {
            ("teams", tl!("Teams"), tl!("What a conversation is set to in Quatrelle comes before what is chosen here: its bell changes it."))
        }
        ChatService::Webex => {
            ("webex", tl!("Webex"), tl!("What a conversation is set to in Quatrelle comes before what is chosen here: its bell changes it."))
        }
    };
    Rows(t).group(ui, title, Some(about), &mut |ui| {
        rows(t, ui, source, true, &[(tl!("Show a notification for new messages"), None, own.show, "show")], acts);
        if !own.show {
            return;
        }
        setting_row(ui, t, false, name(t, tl!("For which messages")), None, |ui| {
            let words = |of| match of {
                NotifyOf::All => tl!("All messages"),
                NotifyOf::Direct => tl!("Direct messages and mentions"),
                NotifyOf::None => tl!("None"),
            };
            egui::ComboBox::from_id_salt(("options-notify-of", source)).width(230.0).selected_text(words(own.of)).show_ui(ui, |ui| {
                for of in NotifyOf::ALL {
                    if ui.selectable_label(of == own.of, words(of)).clicked() {
                        acts.push(Action::Run("notify.source", json!({"source": source, "of": of.code()})));
                    }
                }
            });
        });
        let text = (tl!("Show what is written"), Some(tl!("When off, only who wrote and in which conversation")), own.text, "text");
        rows(t, ui, source, false, &[(tl!("Play a sound"), None, own.sound, "sound"), text], acts);
        if service == ChatService::Talk {
            rows(t, ui, source, false, &[(tl!("Ring when a call comes in"), None, s.prefs.talk_rings(), "ring")], acts);
        }
    });
}
