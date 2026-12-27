// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › General: the look, the language and the text size, and the browser Teams meetings open in.

use super::*;
use crate::BrowserProfile;
use quatrelle_engine::{MEETINGS_PROFILE, is_profile_dir};

mod starting;

pub(super) fn general(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    o.group(ui, tl!("General"), None, &mut |ui| {
        o.setting(ui, true, tl!("Theme"), None, &mut |ui| {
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
        // Asked for by the system it's on already, and can't be off here.
        let asked = t.contrast && !st.high_contrast;
        let about =
            if asked { tl!("On: your system asks for it") } else { tl!("Colours that stand well apart. Also on whenever your system asks for it.") };
        o.setting(ui, false, tl!("High contrast"), Some(about), &mut |ui| {
            let mut on = t.contrast;
            if ui.add_enabled_ui(!asked, |ui| widgets::switch(ui, &t, &mut on, tl!("High contrast"))).inner.changed() {
                acts.push(Action::SetHighContrast(on));
            }
        });
        // Windows, Linux and the BSDs: the top bar is the window's title bar, or the system's is kept.
        if cfg!(any(windows, all(unix, not(target_os = "macos")))) {
            o.setting(ui, false, tl!("Use the system title bar"), Some(tl!("Applies when Quatrelle starts again")), &mut |ui| {
                o.switch(ui, s.prefs.system_title_bar, tl!("Use the system title bar"), "view.systemTitleBar", acts);
            });
        }
        // A build that updates itself: whether it looks for a newer version and downloads it
        // without being asked (File › About's Download works either way).
        if st.updates_itself {
            o.switch(ui, s.prefs.update_automatically, tl!("Update Quatrelle automatically"), "options.updateAutomatically", acts);
        }
        o.setting(ui, false, tl!("Language"), None, &mut |ui| {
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
        o.setting(ui, false, tl!("Keyboard shortcuts"), None, &mut |ui| {
            let r = ui.button(tl!("Show"));
            r.ctx.accesskit_node_builder(r.id, |n| n.set_label(tl!("Keyboard shortcuts")));
            if r.clicked() {
                acts.push(Action::Dialog(Dialog::Shortcuts(Box::new(crate::dialogs::ShortcutList::new(s, &st.keymap)))));
            }
        });
        // The interface's text size (the comment on issue #267): the whole window larger or
        // smaller, as a browser zooms; the keys say the same.
        o.setting(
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

    starting::card(ui, s, &t, acts);

    // The browser Teams meetings open in: on the desktop only (in the browser, a meeting opens in
    // a tab of its own).
    if st.has_files {
        o.group(
            ui,
            tl!("Applications"),
            Some(tl!("Teams meetings open in a window of their own: Chrome, Chromium or Edge, which Teams needs for calls on Linux.")),
            &mut |ui| {
                let browsers = st.browsers.as_deref().unwrap_or_default();
                // What "Join meeting" will really use, the default browser being `None`.
                let now = crate::meeting_browser(s.prefs.meeting_browser.as_deref(), browsers);
                o.setting(ui, true, tl!("Open Teams meetings and calls in"), None, &mut |ui| {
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
                o.setting(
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
                    o.setting(ui, false, tl!("A profile for meetings"), Some(about), &mut |ui| {
                        if ui.button(tl!("Create a profile for meetings")).clicked() {
                            acts.push(Action::MakeMeetingProfile);
                        }
                    });
                }
            },
        );
    }
}
