// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options.

use quatrelle_engine::{MEETINGS_PROFILE, is_profile_dir};

use super::*;
use crate::BrowserProfile;

mod assistant;
mod scam;
mod teams;
mod webex;
mod webex_rooms;
mod work_hours;

pub(crate) use teams::{forget_sign_out, sign_out_asked};

pub(super) fn options(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    heading(ui, &t, "Options");
    ui.set_max_width(760.0);
    // A card per subject, one setting per row (the helpers Info and Open & Export use too).
    let group = |ui: &mut Ui, title: &str, about: Option<&str>, body: &mut dyn FnMut(&mut Ui)| card(ui, &t, title, about, |ui| body(ui));
    let setting = |ui: &mut Ui, first: bool, label: &str, about: Option<&str>, control: &mut dyn FnMut(&mut Ui)| {
        setting_row(ui, &t, first, name(&t, label), about.map(|a| note(&t, a)), |ui| control(ui));
    };
    let switch = |ui: &mut Ui, on: bool, label: &str, id: &'static str, acts: &mut Vec<Action>| {
        let mut v = on;
        if widgets::switch(ui, &t, &mut v, label).changed() {
            acts.push(Action::Run(id, json!({"on": v})));
        }
    };

    group(ui, tl!("General"), None, &mut |ui| {
        setting(ui, true, tl!("Theme"), None, &mut |ui| {
            let options = [tl!("System"), tl!("Light"), tl!("Dark")];
            let values = [None, Some(false), Some(true)];
            let now = values.iter().position(|v| *v == st.dark).unwrap_or(0);
            if let Some(i) = widgets::segmented(ui, &t, "theme", &options, now)
                && let Some(v) = values.get(i)
            {
                acts.push(Action::SetDark(*v));
            }
        });
        let mut accent = st.system_accent;
        if ui.checkbox(&mut accent, tl!("Use the system's accent colour")).changed() {
            acts.push(Action::SetSystemAccent(accent));
        }
        // Windows, Linux and the BSDs: the top bar is the window's title bar, or the system's is kept.
        if cfg!(any(windows, all(unix, not(target_os = "macos")))) {
            setting(ui, false, tl!("Use the system title bar"), Some(tl!("Applies when Quatrelle starts again")), &mut |ui| {
                switch(ui, s.prefs.system_title_bar, tl!("Use the system title bar"), "view.systemTitleBar", acts);
            });
        }
        setting(ui, false, tl!("Language"), None, &mut |ui| {
            let language = st.language.as_str();
            let current = crate::i18n::Lang::from_code(language).map_or_else(|| tl!("Same as the system").to_string(), |l| l.name().to_string());
            egui::ComboBox::from_id_salt("language").width(200.0).selected_text(current).show_ui(ui, |ui| {
                if ui.selectable_label(language == crate::i18n::AUTO, tl!("Same as the system")).clicked() {
                    acts.push(Action::SetLanguage(crate::i18n::AUTO.into()));
                }
                for l in crate::i18n::Lang::for_picker() {
                    if ui.selectable_label(language == l.code(), l.name()).clicked() {
                        acts.push(Action::SetLanguage(l.code().into()));
                    }
                }
            });
        });
        // The interface's text size (the comment on issue #267): the whole window larger or
        // smaller, as a browser zooms; the keys say the same.
        setting(
            ui,
            false,
            tl!("Text size"),
            Some(tl!("Everything in the window, larger or smaller. Ctrl and + or − change it too, and Ctrl+0 puts it back.")),
            &mut |ui| {
                use quatrelle_engine::TEXT_SIZES;
                let now = s.prefs.text_size;
                let shown = |p: u16| tf!("{percent}%", percent = p);
                egui::ComboBox::from_id_salt("text-size")
                    .width(90.0)
                    .selected_text(shown(now))
                    .show_ui(ui, |ui| {
                        for p in TEXT_SIZES {
                            if ui.selectable_label(now == p, shown(p)).clicked() {
                                acts.push(Action::Run("view.textSize", json!({"percent": p})));
                            }
                        }
                    })
                    .response
                    // The setting's name is beside it in the row, which doesn't hand it on.
                    .accessible_name(tl!("Text size"));
            },
        );
    });

    // Where the data files are (one per account, as Outlook's .pst files); movable as those are.
    if let Some((dir, movable)) = &st.data_folder {
        group(
            ui,
            tl!("Data files"),
            Some(tl!(
                "Each account's mail, contacts and calendar are kept in a Quatrelle data file (.quatrelle) in this folder, as Outlook keeps each account in a .pst in Outlook Files. An Outlook data file you open gets a .quatrelle file of its own here; Outlook's file is left as it was. To have a copy as a .pst, use Save as an Outlook data file under Info."
            )),
            &mut |ui| {
                let path = dir.display().to_string();
                setting(ui, true, tl!("Folder"), Some(&path), &mut |ui| {
                    if *movable && ui.button(tl!("Move…")).clicked() {
                        acts.push(Action::MoveDataFolder);
                    }
                    if ui.button(tl!("Open folder")).clicked() {
                        acts.push(Action::OpenFolder(dir.clone()));
                    }
                });
                // The account list, settings and log are in the app folder, not with the data
                // files (they're easy to look for in Documents).
                if let Some(app) = s.store.as_ref().map(|st| st.root().to_path_buf()).filter(|r| r != dir) {
                    let path = app.display().to_string();
                    setting(ui, false, tl!("Accounts and settings"), Some(&path), &mut |ui| {
                        if ui
                            .button(tl!("Open folder"))
                            .on_hover_text(tl!("The account list (no passwords), the window's settings and the log"))
                            .clicked()
                        {
                            acts.push(Action::OpenFolder(app.clone()));
                        }
                    });
                }
                if !*movable && st.pending_move.is_none() {
                    let why = if s.portable {
                        tl!("Portable: everything is kept in QuatrelleData beside Quatrelle, and passwords only until it closes.")
                    } else {
                        tl!("Chosen when Quatrelle was started (--data or QUATRELLE_DATA), so it can't be moved here.")
                    };
                    ui.label(RichText::new(why).color(t.faint).small());
                }
                if let Some(to) = &st.pending_move {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(tf!("Moves to {folder} the next time Quatrelle starts.", folder = to.display().to_string()))
                                .color(t.warn)
                                .small(),
                        );
                        if ui.small_button(tl!("Cancel")).clicked() {
                            acts.push(Action::CancelDataMove);
                        }
                    });
                }
                ui.add_space(8.0);
            },
        );
    }

    group(ui, tl!("Reading"), None, &mut |ui| {
        setting(ui, true, tl!("Reading pane"), None, &mut |ui| {
            let values = [(ReadingPane::Right, "right"), (ReadingPane::Bottom, "bottom"), (ReadingPane::Off, "off")];
            let now = values.iter().position(|(v, _)| *v == s.prefs.reading_pane).unwrap_or(0);
            if let Some(i) = widgets::segmented(ui, &t, "reading-pane", &[tl!("Right"), tl!("Bottom"), tl!("Off")], now)
                && let Some((_, code)) = values.get(i)
            {
                acts.push(Action::Run("view.readingPane", json!({"value": code})));
            }
        });
        setting(ui, false, tl!("Group messages by conversation"), None, &mut |ui| {
            switch(ui, s.prefs.conversations, tl!("Group messages by conversation"), "view.conversations", acts);
        });
        setting(ui, false, tl!("Show a line of each message in the list"), None, &mut |ui| {
            switch(ui, s.prefs.show_preview, tl!("Show a line of each message in the list"), "view.preview", acts);
        });
        setting(ui, false, tl!("Compact list"), None, &mut |ui| {
            switch(ui, s.prefs.compact, tl!("Compact list"), "view.compact", acts);
        });
        // The buttons a message in the list shows under the pointer (issue #274), each on or off,
        // as many as a row has room for.
        {
            use quatrelle_engine::{ROW_ACTIONS_MAX, RowAction};
            let chosen = &s.prefs.row_actions;
            let about = tf!("Shown when the pointer is over a message, up to {n}.", n = ROW_ACTIONS_MAX);
            setting(ui, false, tl!("Buttons on a message in the list"), Some(&about), &mut |ui| {
                ui.horizontal_wrapped(|ui| {
                    for a in RowAction::ALL {
                        let mut on = chosen.contains(&a);
                        let room = on || chosen.len() < ROW_ACTIONS_MAX;
                        if ui.add_enabled(room, egui::Checkbox::new(&mut on, tl!(a.label()))).changed() {
                            let mut now: Vec<RowAction> = chosen.iter().copied().filter(|x| *x != a).collect();
                            if on {
                                now.push(a);
                            }
                            acts.push(Action::Run("options.rowActions", json!({"actions": RowAction::tidy(now)})));
                        }
                    }
                });
            });
        }
        // When the reading pane marks mail read, as Outlook's Reading Pane options: when shown
        // (after a wait), once another message is chosen, or not at all (only a message opened
        // in its own window is then).
        let on = s.prefs.mark_read_on_open;
        setting(
            ui,
            false,
            tl!("Mark messages as read in the reading pane"),
            Some(tl!("A message opened in its own window (double-click) is always marked as read.")),
            &mut |ui| {
                let mut v = on;
                if widgets::switch(ui, &t, &mut v, tl!("Mark messages as read in the reading pane")).changed() {
                    acts.push(Action::Run("view.readingOptions", json!({"markRead": v})));
                }
            },
        );
        if on {
            ui.indent("read-when", |ui| {
                let shown = s.prefs.read_in_pane == quatrelle_engine::ReadInPane::Shown;
                ui.horizontal(|ui| {
                    if ui.radio(shown, tl!("When it's shown, after")).clicked() {
                        acts.push(Action::Run("view.readingOptions", json!({"when": "shown"})));
                    }
                    let mut secs = s.prefs.read_after_secs;
                    if ui.add_enabled(shown, egui::DragValue::new(&mut secs).range(0..=999).speed(0.2)).changed() {
                        acts.push(Action::Run("view.readingOptions", json!({"after": secs})));
                    }
                    ui.label(tl!("seconds"));
                });
                if ui.radio(!shown, tl!("When I choose another message")).clicked() {
                    acts.push(Action::Run("view.readingOptions", json!({"when": "left"})));
                }
            });
            ui.add_space(8.0);
            // The folders whose mail is left unread, from their own menus (issue #203).
            let left: Vec<String> = s.prefs.unread_folders.iter().filter_map(|r| s.folder(&r.account, &r.folder)).map(crate::i18n::folder).collect();
            if !left.is_empty() {
                let names = left.join(", ");
                ui.label(
                    egui::RichText::new(tf!("Not in {folders}: a folder's right-click menu turns it off and on.", folders = names))
                        .color(t.faint)
                        .small(),
                );
            }
        }
        // The size new messages are written in (issue #267): one the message's size box offers,
        // Quatrelle's own 11 points unless chosen.
        setting(
            ui,
            false,
            tl!("Font size for new messages"),
            Some(tl!("New messages, replies and forwards are written in it. Text you set a size on keeps its own.")),
            &mut |ui| {
                use quatrelle_engine::mime::rich::{DEFAULT_SIZE, SIZES};
                let now = s.prefs.compose_size.unwrap_or(DEFAULT_SIZE);
                egui::ComboBox::from_id_salt("compose-size")
                    .width(60.0)
                    .selected_text(now.to_string())
                    .show_ui(ui, |ui| {
                        for z in SIZES {
                            if ui.selectable_label(now == z, z.to_string()).clicked() {
                                acts.push(Action::Run("options.composeSize", json!({"size": z})));
                            }
                        }
                    })
                    .response
                    // The setting's name is beside it in the row, which doesn't hand it on.
                    .accessible_name(tl!("Font size for new messages"));
            },
        );
        setting(ui, false, tl!("Write new messages in a window of their own"), None, &mut |ui| {
            switch(ui, s.prefs.new_mail_window, tl!("Write new messages in a window of their own"), "view.newMailWindow", acts);
        });
        setting(ui, false, tl!("Write replies and forwards in a window of their own"), None, &mut |ui| {
            switch(ui, s.prefs.reply_window, tl!("Write replies and forwards in a window of their own"), "view.replyWindow", acts);
        });
        // Ctrl+Enter sends at once only when that's chosen: it asks first, by default.
        setting(ui, false, tl!("What Ctrl+Enter does in a message"), None, &mut |ui| {
            use quatrelle_engine::CtrlEnter;
            let ways = [(CtrlEnter::Ask, "ask"), (CtrlEnter::Send, "send"), (CtrlEnter::Nothing, "nothing")];
            let now = ways.iter().position(|(w, _)| *w == s.prefs.ctrl_enter).unwrap_or(0);
            if let Some(i) = widgets::segmented(ui, &t, "ctrl-enter", &[tl!("Ask first"), tl!("Send"), tl!("Does nothing")], now)
                && let Some((_, code)) = ways.get(i)
            {
                acts.push(Action::Run("options.ctrlEnter", json!({"does": code})));
            }
        });
        setting(ui, false, tl!("Check the spelling as you type"), None, &mut |ui| {
            switch(ui, s.prefs.spell_check, tl!("Check the spelling as you type"), "view.spelling", acts);
        });
        // Issue #327: a message being written is saved in Drafts this often while it changes, as
        // Outlook saves items not sent (every 3 minutes unless set). A number set another way is
        // shown among these.
        setting(
            ui,
            false,
            tl!("Save drafts as you write"),
            Some(tl!("A message being written is saved in Drafts this often while it changes")),
            &mut |ui| {
                let mut every = vec![0u32, 1, 3, 5, 10];
                let now = s.prefs.save_drafts_minutes.min(quatrelle_engine::SAVE_DRAFTS_MAX);
                if !every.contains(&now) {
                    every.push(now);
                    every.sort_unstable();
                }
                let labels: Vec<String> = every.iter().map(|n| if *n == 0 { tl!("Off").to_string() } else { tf!("{n} min", n = n) }).collect();
                let shown: Vec<&str> = labels.iter().map(String::as_str).collect();
                let at = every.iter().position(|n| *n == now).unwrap_or(0);
                if let Some(i) = widgets::segmented(ui, &t, "save-drafts", &shown, at)
                    && let Some(n) = every.get(i)
                {
                    acts.push(Action::Run("options.saveDrafts", json!({"minutes": n})));
                }
            },
        );
        // RFC 3676's delimiter before the signature: off, as Outlook adds none.
        let about = tl!("Some mail apps use it to tell the signature apart; Outlook adds none.");
        setting(ui, false, tl!("Put a “-- ” line before the signature"), Some(about), &mut |ui| {
            switch(ui, s.prefs.signature_dashes, tl!("Put a “-- ” line before the signature"), "view.signatureDashes", acts);
        });
        // The words added with "Add to dictionary", each taken back out here (they belong to the
        // preferences, so they stay between starts).
        if !s.prefs.spelling.is_empty() {
            setting(ui, false, tl!("Your words"), None, &mut |ui| {
                ui.horizontal_wrapped(|ui| {
                    for w in s.prefs.spelling.clone() {
                        let label = format!("{w}  ✕");
                        if ui.button(label).on_hover_text(tl!("Remove")).clicked() {
                            acts.push(Action::Run("spelling.remove", serde_json::json!({"word": w.clone()})));
                            crate::spellcheck::remove_word(&w);
                        }
                    }
                });
            });
        }
        // Every message as plain text, out of the way; one message's More actions (⋯) and Show
        // formatted switch that message alone (adapted from upstream ee0b46ad and 01208ca2).
        setting(
            ui,
            false,
            tl!("Read all mail as plain text"),
            Some(tl!("Formatting, colours and pictures are left out. Show formatted, above a message, shows that one as it was sent.")),
            &mut |ui| {
                let mut v = !s.prefs.show_html;
                if widgets::switch(ui, &t, &mut v, tl!("Read all mail as plain text")).changed() {
                    acts.push(Action::Run("view.html", json!({"on": !v})));
                }
            },
        );
    });

    // How much mail is kept on this computer, as Outlook's "Mail to keep offline" in Cached
    // Exchange Mode: what came in the last so long, whole.
    group(
        ui,
        tl!("Mail kept on this computer"),
        Some(tl!(
            "New mail always comes in. Mail kept here is downloaded whole, a little at a time; older mail stays on the server, where it can still be read."
        )),
        &mut |ui| {
            setting(ui, true, tl!("Keep mail from the last"), None, &mut |ui| {
                let choices: [(u32, &str); 10] = [
                    (3, tl!("3 days")),
                    (7, tl!("1 week")),
                    (14, tl!("2 weeks")),
                    (30, tl!("1 month")),
                    (91, tl!("3 months")),
                    (182, tl!("6 months")),
                    (365, tl!("1 year")),
                    (730, tl!("2 years")),
                    (1826, tl!("5 years")),
                    (0, tl!("All")),
                ];
                let days = s.prefs.keep_days;
                let current = choices.iter().find(|(d, _)| *d == days).map_or_else(|| tf!("{n} days", n = days), |(_, l)| (*l).to_string());
                egui::ComboBox::from_id_salt("keep-days").width(160.0).selected_text(current).show_ui(ui, |ui| {
                    for (d, label) in choices {
                        if ui.selectable_label(d == days, label).clicked() && d != days {
                            acts.push(Action::Run("account.keepMail", json!({"days": d})));
                        }
                    }
                });
            });
            // Issue #4: an account kept online only has none of its mail here.
            let servers: Vec<&quatrelle_engine::model::AccountConfig> =
                s.accounts.iter().map(|a| &a.config).filter(|c| c.can_be_online_only()).collect();
            for (i, c) in servers.iter().enumerate() {
                let label = tf!("Online only: {email}", email = c.email);
                setting(ui, false, &label, (i == 0).then(crate::dialogs::online_only_about), &mut |ui| {
                    let mut on = c.keeps_online();
                    if widgets::switch(ui, &t, &mut on, &label).changed() {
                        acts.push(Action::Run("account.onlineOnly", json!({"account": c.id, "on": on})));
                    }
                });
            }
        },
    );

    group(ui, tl!("Inbox and notifications"), None, &mut |ui| {
        setting(ui, true, tl!("Show a desktop notification when new mail arrives"), None, &mut |ui| {
            switch(ui, s.prefs.notify, tl!("Show a desktop notification when new mail arrives"), "view.notifications", acts);
        });
        setting(ui, false, tl!("Show an envelope in the notification area while new mail is unread"), None, &mut |ui| {
            switch(ui, s.prefs.envelope, tl!("Show an envelope in the notification area while new mail is unread"), "view.envelope", acts);
        });
        setting(
            ui,
            false,
            tl!("Keep Quatrelle running in the notification area when its window is closed"),
            Some(tl!("Its icon there brings the window back; File › Exit closes Quatrelle")),
            &mut |ui| {
                switch(
                    ui,
                    s.prefs.keep_running,
                    tl!("Keep Quatrelle running in the notification area when its window is closed"),
                    "view.keepRunning",
                    acts,
                );
            },
        );
        setting(
            ui,
            false,
            tl!("Show reminders on top of other windows"),
            Some(tl!("The Reminders window opens in a window of its own when a reminder comes, even while Quatrelle is minimized")),
            &mut |ui| {
                switch(ui, s.prefs.reminders_on_top, tl!("Show reminders on top of other windows"), "view.remindersOnTop", acts);
            },
        );
        setting(ui, false, tl!("Focused Inbox: put newsletters and automatic mail in Other"), None, &mut |ui| {
            switch(ui, s.prefs.focused_inbox, tl!("Focused Inbox: put newsletters and automatic mail in Other"), "view.focused", acts);
        });
        setting(
            ui,
            false,
            tl!("Ask before deleting for good"),
            Some(tl!("Shift+Delete deletes mail for good, as Delete does in Deleted Items")),
            &mut |ui| {
                switch(ui, s.prefs.confirm_permanent_delete, tl!("Ask before deleting for good"), "view.confirmDelete", acts);
            },
        );
        setting(
            ui,
            false,
            tl!("Play animations"),
            Some(tl!("Hovers, selections and panes ease into place; off, everything changes at once")),
            &mut |ui| {
                switch(ui, s.prefs.animations, tl!("Play animations"), "view.animations", acts);
            },
        );
    });

    // Online meetings: a Teams meeting for every meeting with guests (not in the browser, where
    // none is made), and the Webex rooms the appointment window's Webex Meeting offers, each box
    // saved once it's left (a link that isn't one says why and stays to be corrected).
    group(ui, tl!("Calendar"), None, &mut |ui| {
        let about = tl!("Also a cancellation once its meeting is removed from the calendar, and the meeting's earlier invitations.");
        setting(ui, true, tl!("Move meeting invitations to Deleted Items once answered"), Some(about), &mut |ui| {
            switch(
                ui,
                s.prefs.tidy_answered_invites,
                tl!("Move meeting invitations to Deleted Items once answered"),
                "view.tidyAnsweredInvites",
                acts,
            );
        });
        if !cfg!(target_arch = "wasm32") {
            let about = tl!("An appointment you organize gets a Teams meeting with its first guest");
            setting(ui, false, tl!("Make every meeting with guests a Teams meeting"), Some(about), &mut |ui| {
                switch(
                    ui,
                    s.prefs.teams_meeting_for_guests,
                    tl!("Make every meeting with guests a Teams meeting"),
                    "calendar.teamsMeetingForGuests",
                    acts,
                );
            });
        }
        work_hours::work_hours(ui, s, &t, acts);
        webex_rooms::webex_rooms(ui, s, &t, acts);
    });

    webex::webex(s, st, ui, acts);
    assistant::assistant(s, &t, ui, acts);

    // Junk Email: the blocked and safe senders, each list with a box to add to it.
    for (list, title, about) in [
        ("blocked", "Blocked senders", "Mail from these addresses and domains goes to Junk Email as it arrives."),
        ("safe", "Safe senders", "Mail from these addresses and domains is never treated as junk, and its pictures load."),
    ] {
        let entries = if list == "blocked" { &s.prefs.blocked_senders } else { &s.prefs.safe_senders };
        group(ui, tl!(title), Some(tl!(about)), &mut |ui| {
            let id = egui::Id::unique(("junk-add", list));
            let mut text: String = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
            let mut add = false;
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(tl!("name@example.com or @example.com")).desired_width(320.0));
                add |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                add |= ui.add_enabled(!text.trim().is_empty(), egui::Button::new(tl!("Add"))).clicked();
            });
            if add && !text.trim().is_empty() {
                acts.push(Action::Run("junk.edit", json!({"list": list, "entry": text.trim()})));
                // One that can't be added stays to be corrected (the reason shows as a notice).
                if quatrelle_engine::junk_entry(&text).is_some() {
                    text.clear();
                }
            }
            ui.data_mut(|d| d.insert_temp(id, text));
            if entries.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(tl!("No senders yet.")).color(t.faint).small());
                ui.add_space(8.0);
            }
            // A long list is shown in part: the first ones, and how many more.
            for (i, who) in entries.iter().take(200).enumerate() {
                setting(ui, i == 0, who, None, &mut |ui| {
                    if ui.button(tl!("Remove")).clicked() {
                        acts.push(Action::Run("junk.edit", json!({"list": list, "entry": who, "on": false})));
                    }
                });
            }
            if entries.len() > 200 {
                ui.label(RichText::new(tf!("And {n} more", n = entries.len() - 200)).color(t.faint).small());
            }
        });
    }

    group(ui, tl!("Safety"), None, &mut |ui| {
        setting(
            ui,
            true,
            tl!("Send where photos were taken"),
            Some(tl!("Off, the place a phone writes into a photo is taken out of JPEG and PNG files as they're sent")),
            &mut |ui| {
                switch(ui, s.prefs.keep_photo_location, tl!("Send where photos were taken"), "view.photoLocation", acts);
            },
        );
        setting(
            ui,
            false,
            tl!("Encrypt by itself when everyone can receive it"),
            Some(tl!(
                "A new message is encrypted while every recipient has a certificate or an OpenPGP key Quatrelle can encrypt to, until you choose Encrypt yourself"
            )),
            &mut |ui| {
                switch(ui, s.prefs.encrypt_when_possible, tl!("Encrypt by itself when everyone can receive it"), "view.encryptWhenPossible", acts);
            },
        );
        setting(
            ui,
            false,
            tl!("Open links without their tracking"),
            Some(tl!("A link opens where it really goes: out of redirects that carry the real address, without the tags that say who clicked")),
            &mut |ui| {
                switch(ui, s.prefs.clean_links, tl!("Open links without their tracking"), "view.cleanLinks", acts);
            },
        );
        setting(
            ui,
            false,
            tl!("Check whether certificates were withdrawn"),
            Some(tl!(
                "As signed mail is shown, its certificate's authority is asked whether it withdrew it. Its authority then learns whose mail you're reading"
            )),
            &mut |ui| {
                switch(ui, s.prefs.check_revocation, tl!("Check whether certificates were withdrawn"), "view.checkRevocation", acts);
            },
        );
        // Who mail is really from: both off at first, so the list keeps its usual look.
        setting(
            ui,
            false,
            tl!("Sender addresses in the message list"),
            Some(tl!("The address a message comes from, after the sender's name: a familiar name can come from anyone's address")),
            &mut |ui| {
                use quatrelle_engine::SenderAddresses as A;
                let options = [tl!("Never"), tl!("People you don't know"), tl!("Always")];
                let values = [A::Never, A::Strangers, A::Always];
                let now = values.iter().position(|v| *v == s.prefs.sender_addresses).unwrap_or(0);
                if let Some(i) = widgets::segmented(ui, &t, "sender-addresses", &options, now)
                    && let Some(v) = values.get(i)
                {
                    acts.push(Action::Run("view.senderAddresses", json!({"show": v.code()})));
                }
            },
        );
        setting(
            ui,
            false,
            tl!("Tag mail from outside your organisation"),
            Some(tl!("Messages from other domains are tagged External, in the list and above the message")),
            &mut |ui| {
                switch(ui, s.prefs.external_tag, tl!("Tag mail from outside your organisation"), "view.externalTag", acts);
            },
        );
        // Always shown: the signature check reads them too, with the tag off.
        let about = format!(
            "{} {}",
            tl!("Used for the External tag and the signature check."),
            tl!("Separated by commas. Left empty, the domains of your accounts, mail services such as Gmail left out")
        );
        setting(ui, false, tl!("Your organisation's domains"), Some(&about), &mut |ui| {
            let id = egui::Id::unique("org-domains");
            let saved = s.prefs.org_domains.join(", ");
            let mut text: String = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| saved.clone());
            // Left empty, the field says which domains count (none before the check is
            // first gathered: it can't tell yet).
            let hint = match s.organisation() {
                Some(own) if own.is_empty() => tl!("None: nothing is tagged").to_string(),
                Some(own) => own.iter().map(String::as_str).collect::<Vec<_>>().join(", "),
                None => String::new(),
            };
            let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(hint).desired_width(260.0));
            if r.lost_focus() && text.trim() != saved {
                acts.push(Action::Run("view.externalTag", json!({"domains": text.trim()})));
            }
            // Kept while it's typed in; the saved list shows again after.
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, text));
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
            }
        });
    });

    group(
        ui,
        tl!("Privacy"),
        Some(tl!(
            "A picture from the web can tell its sender that you read the message, and when. Mail in Junk Email waits to be asked, and tracking pictures never load."
        )),
        &mut |ui| {
            use quatrelle_engine::PictureLoading;
            let named = |p: PictureLoading| match p {
                PictureLoading::Ask => tl!("Only when I ask"),
                PictureLoading::Known => tl!("From my contacts and the senders I trust"),
                PictureLoading::Always => tl!("Always"),
            };
            setting(ui, true, tl!("Load pictures from the web"), None, &mut |ui| {
                let now = s.prefs.pictures;
                egui::ComboBox::from_id_salt("pictures").width(280.0).selected_text(named(now)).show_ui(ui, |ui| {
                    for p in PictureLoading::ALL {
                        if ui.selectable_label(p == now, named(p)).clicked() && p != now {
                            acts.push(Action::Run("view.pictures", json!({"value": p.code()})));
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(RichText::new(tl!("These senders' pictures always load:")).color(t.dim).small());
            if s.prefs.trusted_senders.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(tl!("No senders yet.")).color(t.faint).small());
                ui.add_space(8.0);
            }
            for who in &s.prefs.trusted_senders {
                setting(ui, false, who, None, &mut |ui| {
                    if ui.button(tl!("Remove")).clicked() {
                        acts.push(Action::Run("view.trustSender", json!({"address": who, "on": false})));
                    }
                });
            }
        },
    );

    // The browser Teams meetings open in: on the desktop only (in the browser, a meeting opens in
    // a tab of its own).
    if st.has_files {
        group(
            ui,
            tl!("Applications"),
            Some(tl!("Teams meetings open in a window of their own: Chrome, Chromium or Edge, which Teams needs for calls on Linux.")),
            &mut |ui| {
                let browsers = st.browsers.as_deref().unwrap_or_default();
                // What "Join meeting" will really use, the default browser being `None`.
                let now = crate::meeting_browser(s.prefs.meeting_browser.as_deref(), browsers);
                setting(ui, true, tl!("Open Teams meetings and calls in"), None, &mut |ui| {
                    let current = now.map_or_else(|| tl!("The default browser").to_string(), |(name, _)| name.clone());
                    // Choosing the entry already shown still writes it: the setting may be a stale path.
                    egui::ComboBox::from_id_salt("meeting-browser").width(280.0).selected_text(current).show_ui(ui, |ui| {
                        for b in browsers {
                            if ui.selectable_label(now == Some(b), &b.0).clicked() {
                                acts.push(Action::Run("view.meetingBrowser", json!({"path": b.1})));
                            }
                        }
                        if ui.selectable_label(now.is_none(), tl!("The default browser")).clicked() {
                            acts.push(Action::Run("view.meetingBrowser", json!({"path": ""})));
                        }
                    });
                });
                // The chosen browser's profiles, once they're read for it: the default browser has
                // none Quatrelle can name.
                let Some((_, program)) = now else { return };
                let Some((_, profiles)) = st.meeting_profiles.as_ref().filter(|(read, _)| read == program) else { return };
                let chosen = s.prefs.meeting_profile.as_deref();
                // What "Join meeting" will really use: a profile gone is the last one used.
                let profile = crate::meeting_profile(chosen, profiles);
                let has_own = profiles.iter().any(|p| p.dir == MEETINGS_PROFILE);
                let own = || tl!("Meetings profile (made by Quatrelle)").to_string();
                let label = |p: &BrowserProfile| {
                    if p.dir == MEETINGS_PROFILE {
                        own()
                    } else if p.account.is_empty() {
                        p.name.clone()
                    } else {
                        format!("{} ({})", p.name, p.account)
                    }
                };
                setting(
                    ui,
                    false,
                    tl!("Profile"),
                    Some(tl!("Teams needs the profile signed in to Microsoft 365, else it joins you as a guest.")),
                    &mut |ui| {
                        let current = match profile {
                            None => tl!("The last profile used").to_string(),
                            Some(dir) => profiles.iter().find(|p| p.dir == dir).map_or_else(own, label),
                        };
                        // Every click writes, as for the browser: the setting may name a profile gone.
                        egui::ComboBox::from_id_salt("meeting-profile").width(280.0).selected_text(current).show_ui(ui, |ui| {
                            if ui.selectable_label(profile.is_none(), tl!("The last profile used")).clicked() {
                                acts.push(Action::Run("view.meetingProfile", json!({"dir": null})));
                            }
                            // Only folders that are one name, whoever listed them.
                            for p in profiles.iter().filter(|p| is_profile_dir(&p.dir)) {
                                if ui.selectable_label(profile == Some(p.dir.as_str()), label(p)).clicked() {
                                    acts.push(Action::Run("view.meetingProfile", json!({"dir": p.dir})));
                                }
                            }
                            // Chosen, but not made yet: the browser makes it at the next meeting.
                            if !has_own && profile == Some(MEETINGS_PROFILE) && ui.selectable_label(true, own()).clicked() {
                                acts.push(Action::Run("view.meetingProfile", json!({"dir": MEETINGS_PROFILE})));
                            }
                        });
                    },
                );
                // A profile of its own for meetings, until there is one or it's chosen.
                if !has_own && chosen != Some(MEETINGS_PROFILE) {
                    let about =
                        tl!("Sign in to Microsoft 365 in the window that opens. The browser names the new profile itself; it can be renamed there.");
                    setting(ui, false, tl!("A profile for meetings"), Some(about), &mut |ui| {
                        if ui.button(tl!("Create a profile for meetings")).clicked() {
                            acts.push(Action::MakeMeetingProfile);
                        }
                    });
                }
            },
        );
    }
    teams::teams(s, st, ui, acts);
}
