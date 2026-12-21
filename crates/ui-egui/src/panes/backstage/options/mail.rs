// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Mail: reading and writing, the inbox and its notifications.

use super::*;

pub(super) fn mail(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    o.group(ui, tl!("Reading"), None, &mut |ui| {
        o.setting(ui, true, tl!("Reading pane"), None, &mut |ui| {
            let values = [(ReadingPane::Right, "right"), (ReadingPane::Bottom, "bottom"), (ReadingPane::Off, "off")];
            let now = values.iter().position(|(v, _)| *v == s.prefs.reading_pane).unwrap_or(0);
            if let Some(i) = widgets::segmented(ui, &t, "reading-pane", &[tl!("Right"), tl!("Bottom"), tl!("Off")], now)
                && let Some((_, code)) = values.get(i)
            {
                acts.push(Action::Run("view.readingPane", json!({"value": code})));
            }
        });
        o.setting(ui, false, tl!("Group messages by conversation"), None, &mut |ui| {
            o.switch(ui, s.prefs.conversations, tl!("Group messages by conversation"), "view.conversations", acts);
        });
        let about = tl!("Your replies in Sent Items and messages filed in other folders, each with its folder's name");
        o.setting(ui, false, tl!("Show messages from other folders"), Some(about), &mut |ui| {
            o.switch(ui, s.prefs.conversation_folders, tl!("Show messages from other folders"), "view.conversationFolders", acts);
        });
        o.setting(ui, false, tl!("Show a line of each message in the list"), None, &mut |ui| {
            o.switch(ui, s.prefs.show_preview, tl!("Show a line of each message in the list"), "view.preview", acts);
        });
        o.setting(ui, false, tl!("Compact list"), None, &mut |ui| {
            o.switch(ui, s.prefs.compact, tl!("Compact list"), "view.compact", acts);
        });
        o.setting(ui, false, tl!("Shade every other message"), None, &mut |ui| {
            o.switch(ui, s.prefs.striped_list, tl!("Shade every other message"), "view.stripedList", acts);
        });
        o.setting(ui, false, tl!("Show category names in the list"), None, &mut |ui| {
            o.switch(ui, s.prefs.category_names, tl!("Show category names in the list"), "view.categoryNames", acts);
        });
        o.setting(
            ui,
            false,
            tl!("Tint messages in their category's colour"),
            Some(tl!("The first category's, when a message has several")),
            &mut |ui| {
                o.switch(ui, s.prefs.category_tint, tl!("Tint messages in their category's colour"), "view.categoryTint", acts);
            },
        );
        // The buttons a message in the list shows under the pointer (issue #274), each on or off,
        // as many as a row has room for.
        {
            use quatrelle_engine::{ROW_ACTIONS_MAX, RowAction};
            let chosen = &s.prefs.row_actions;
            let about = tf!("Shown when the pointer is over a message, up to {n}.", n = ROW_ACTIONS_MAX);
            o.setting(ui, false, tl!("Buttons on a message in the list"), Some(&about), &mut |ui| {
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
        o.setting(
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
        o.setting(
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
        // Upstream issue #305: HTML even with nothing formatted, so what the mail server adds on
        // the way out (an Exchange signature written in HTML) keeps its look. On, as Outlook
        // writes mail in HTML.
        o.setting(
            ui,
            false,
            tl!("Always send messages as HTML"),
            Some(tl!("Even with nothing formatted, so that a signature your mail server adds keeps its look.")),
            &mut |ui| {
                o.switch(ui, s.prefs.compose_html, tl!("Always send messages as HTML"), "options.composeHtml", acts);
            },
        );
        // Upstream issue #406: held before sending when the text says a file goes and none does.
        o.setting(
            ui,
            false,
            tl!("Remind me of attachments I mention"),
            Some(tl!("A message that says something is attached, such as “see attached”, asks before it's sent with nothing attached.")),
            &mut |ui| {
                o.switch(ui, s.prefs.attachment_reminder, tl!("Remind me of attachments I mention"), "options.attachmentReminder", acts);
            },
        );
        o.setting(ui, false, tl!("Write new messages in a window of their own"), None, &mut |ui| {
            o.switch(ui, s.prefs.new_mail_window, tl!("Write new messages in a window of their own"), "view.newMailWindow", acts);
        });
        o.setting(ui, false, tl!("Write replies and forwards in a window of their own"), None, &mut |ui| {
            o.switch(ui, s.prefs.reply_window, tl!("Write replies and forwards in a window of their own"), "view.replyWindow", acts);
        });
        // Ctrl+Enter sends at once only when that's chosen: it asks first, by default.
        o.setting(ui, false, tl!("What Ctrl+Enter does in a message"), None, &mut |ui| {
            use quatrelle_engine::CtrlEnter;
            let ways = [(CtrlEnter::Ask, "ask"), (CtrlEnter::Send, "send"), (CtrlEnter::Nothing, "nothing")];
            let now = ways.iter().position(|(w, _)| *w == s.prefs.ctrl_enter).unwrap_or(0);
            if let Some(i) = widgets::segmented(ui, &t, "ctrl-enter", &[tl!("Ask first"), tl!("Send"), tl!("Does nothing")], now)
                && let Some((_, code)) = ways.get(i)
            {
                acts.push(Action::Run("options.ctrlEnter", json!({"does": code})));
            }
        });
        o.setting(ui, false, tl!("Check the spelling as you type"), None, &mut |ui| {
            o.switch(ui, s.prefs.spell_check, tl!("Check the spelling as you type"), "view.spelling", acts);
        });
        // Issue #327: a message being written is saved in Drafts this often while it changes, as
        // Outlook saves items not sent (every 3 minutes unless set). A number set another way is
        // shown among these.
        o.setting(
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
        o.setting(ui, false, tl!("Put a “-- ” line before the signature"), Some(about), &mut |ui| {
            o.switch(ui, s.prefs.signature_dashes, tl!("Put a “-- ” line before the signature"), "view.signatureDashes", acts);
        });
        // The words added with "Add to dictionary", each taken back out here (they belong to the
        // preferences, so they stay between starts).
        if !s.prefs.spelling.is_empty() {
            o.setting(ui, false, tl!("Your words"), None, &mut |ui| {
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
        o.setting(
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

    o.group(ui, tl!("Inbox and notifications"), None, &mut |ui| {
        o.setting(ui, true, tl!("Show a desktop notification when new mail arrives"), None, &mut |ui| {
            o.switch(ui, s.prefs.notify, tl!("Show a desktop notification when new mail arrives"), "view.notifications", acts);
        });
        // The system's new mail sound with each (issue #308), while there are notifications.
        if s.prefs.notify {
            let (label, about) = (tl!("Play the system's new mail sound"), tl!("The sound the system has for new mail, at the system's volume"));
            o.setting(ui, false, label, Some(about), &mut |ui| {
                o.switch(ui, s.prefs.notify_sound, label, "view.notifySound", acts);
            });
        }
        o.setting(ui, false, tl!("Show an envelope in the notification area while new mail is unread"), None, &mut |ui| {
            o.switch(ui, s.prefs.envelope, tl!("Show an envelope in the notification area while new mail is unread"), "view.envelope", acts);
        });
        o.setting(
            ui,
            false,
            tl!("Keep Quatrelle running in the notification area when its window is closed"),
            Some(tl!("Its icon there brings the window back; File › Exit closes Quatrelle")),
            &mut |ui| {
                o.switch(
                    ui,
                    s.prefs.keep_running,
                    tl!("Keep Quatrelle running in the notification area when its window is closed"),
                    "view.keepRunning",
                    acts,
                );
            },
        );
        o.setting(
            ui,
            false,
            tl!("Show reminders on top of other windows"),
            Some(tl!("The Reminders window opens in a window of its own when a reminder comes, even while Quatrelle is minimized")),
            &mut |ui| {
                o.switch(ui, s.prefs.reminders_on_top, tl!("Show reminders on top of other windows"), "view.remindersOnTop", acts);
            },
        );
        o.setting(ui, false, tl!("Focused Inbox: put newsletters and automatic mail in Other"), None, &mut |ui| {
            o.switch(ui, s.prefs.focused_inbox, tl!("Focused Inbox: put newsletters and automatic mail in Other"), "view.focused", acts);
        });
        o.setting(
            ui,
            false,
            tl!("Ask before deleting for good"),
            Some(tl!("Shift+Delete deletes mail for good, as Delete does in Deleted Items")),
            &mut |ui| {
                o.switch(ui, s.prefs.confirm_permanent_delete, tl!("Ask before deleting for good"), "view.confirmDelete", acts);
            },
        );
        o.setting(
            ui,
            false,
            tl!("Play animations"),
            Some(tl!("Hovers, selections and panes ease into place; off, everything changes at once")),
            &mut |ui| {
                o.switch(ui, s.prefs.animations, tl!("Play animations"), "view.animations", acts);
            },
        );
    });

    // Which accounts' mail asks for a read receipt (issue #418: each account its own, as a work
    // account's may and a home one's not), as each message's Options can.
    let sending: Vec<&quatrelle_engine::model::AccountConfig> =
        s.accounts.iter().map(|a| &a.config).filter(|c| s.send_block(&c.id).is_none()).collect();
    if !sending.is_empty() {
        let about = tl!(
            "New messages, replies and forwards from these accounts ask for a read receipt. You can turn it off for one message as you write it."
        );
        o.group(ui, tl!("Read receipts"), Some(about), &mut |ui| {
            for (i, c) in sending.iter().enumerate() {
                o.setting(ui, i == 0, &c.email, None, &mut |ui| {
                    let mut on = c.read_receipt;
                    if widgets::switch(ui, &t, &mut on, &c.email).changed() {
                        acts.push(Action::Run("account.readReceipt", json!({"account": c.id, "on": on})));
                    }
                });
            }
        });
    }
}
