// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The top bar (search, sync, settings), the status bar, its progress window, and notices
//! ([`toasts`]).

use crate::*;

use super::caption;

mod held;
pub(crate) mod importing;
pub(crate) mod merging;
mod passwords;
pub(crate) mod peek;
mod progress;
mod replies;
mod toasts;
pub(crate) use progress::ProgressWindow;

impl MailApp {
    /// The bar at the top of the window: Quatrelle's mark, quick access, the search box, dark mode
    /// and settings. When the window has no title bar of the system's
    /// ([`crate::Services::own_title_bar`]) it is the window's title bar: its free space drags the
    /// window and the window's buttons are at its end, the rest kept clear of them.
    pub(crate) fn top_bar(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        let t = self.ui.tokens;
        let own = self.services.own_title_bar();
        let inner = ui.max_rect();
        // The panel's whole rect, its margins too: the window's buttons sit flush with its corner.
        let bar = inner.expand2(vec2(f32::from(caption::TOP_BAR_MARGIN.0), f32::from(caption::TOP_BAR_MARGIN.1)));
        let room = if own { caption::title_bar(ui, &t, bar) } else { inner };
        // What isn't the bar's free space: the next frame's drag keeps off it.
        let mut controls = Vec::new();
        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| self.top_bar_row(ui, bar, own, &mut controls, acts));
        if own {
            caption::note_bar(ui.ctx(), bar, caption::top_row(bar), controls);
        }
    }

    /// The top bar's row of controls, in `ui`'s room (`bar` the whole bar): where each is, in
    /// `controls`.
    fn top_bar_row(&mut self, ui: &mut Ui, bar: egui::Rect, own: bool, controls: &mut Vec<egui::Rect>, acts: &mut Vec<Action>) {
        let t = self.ui.tokens;
        ui.horizontal_centered(|ui| {
            // The app's own mark, the only colour up here: the bar itself is plain, as the title
            // bars around it are.
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            ui.painter().rect_filled(r, 4.0, t.accent);
            icons::paint(ui.painter(), icons::centered(r, 14.0), Icon::Unread, t.on_accent);
            controls.push(r);
            ui.add_space(4.0);
            // Quick access, as Outlook's title bar: Send / Receive all folders, and Undo the last
            // move, delete, flag or category (Ctrl+Z).
            let can_sync = self.session.registry().get("mail.sync").is_some_and(|c| (c.enabled)(&self.session).is_none());
            if can_sync {
                let b = widgets::bar_icon_button(ui, Icon::Sync, tl!("Send / Receive all folders (F9)"), &t);
                controls.push(b.rect);
                if b.clicked() {
                    acts.push(Action::Run("mail.sync", json!({})));
                }
            }
            if !self.session.undo.is_empty() {
                let b = widgets::bar_icon_button(ui, Icon::Undo, tl!("Undo (Ctrl+Z)"), &t);
                controls.push(b.rect);
                if b.clicked() {
                    acts.push(Action::Run("edit.undo", json!({})));
                }
            }
            ui.add_space(10.0);
            // Centred in the window, whatever is left of it (the window's own buttons' room
            // included, when it has them: the box stays in the middle of the window).
            let avail = ui.available_width();
            let search_w = (avail * 0.45).clamp(220.0, 620.0);
            let (start, left) = (ui.min_rect().left(), ui.min_rect().width());
            let mid = if own { bar.center().x } else { start + (left + avail) / 2.0 };
            // Short of the buttons at the end, by the box's width as drawn (its menu and its
            // buttons can make it wider than asked in a narrow window): in the room the window's
            // own buttons leave, the bar's would have run into them.
            let width_id = egui::Id::unique("top-bar-search-width");
            let drawn = ui.ctx().data(|d| d.get_temp::<f32>(width_id)).unwrap_or(search_w);
            ui.add_space((mid - search_w / 2.0 - start - left).clamp(0.0, (avail - search_w.max(drawn) - 80.0).max(0.0)));
            let frame = egui::Frame::new()
                .fill(if t.dark { t.surface } else { Color32::WHITE })
                .stroke(egui::Stroke::new(1.0, t.border))
                .corner_radius(4)
                .inner_margin(Margin::symmetric(8, 3));
            // Conversations and Talk have their own box, over their list; Webex's spaces aren't searched.
            if !matches!(self.session.module, Module::Conversations | Module::Talk | Module::Webex) {
                let boxed = frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        icons::paint(ui.painter(), r, Icon::Search, t.dim);
                        // In the Calendar, People, Tasks and Notes it searches those (as Outlook's box
                        // searches where you are).
                        let module = self.session.module;
                        if matches!(module, Module::Calendar | Module::People | Module::Tasks | Module::Notes) {
                            let focus = std::mem::take(&mut self.ui.focus_search);
                            let (query, hint) = match module {
                                Module::Calendar => (&mut self.ui.cal_search.query, tl!("Search calendar (location:, organizer:, after:…)")),
                                Module::People => (&mut self.ui.people_query, tl!("Search people")),
                                Module::Tasks => (&mut self.ui.tasks.query, tl!("Search tasks")),
                                _ => (&mut self.ui.notes_query, tl!("Search notes")),
                            };
                            let resp = ui.add(
                                egui::TextEdit::singleline(query)
                                    .hint_text(hint)
                                    .frame(egui::Frame::NONE)
                                    .align(egui::Align2::LEFT_CENTER)
                                    .desired_width(search_w - 60.0)
                                    .text_color(t.text),
                            );
                            if focus {
                                resp.request_focus();
                            }
                            // Escape empties the calendar's (the shortcuts' Escape, wherever the focus is).
                            if !query.is_empty() && widgets::tiny_icon_button(ui, Icon::Close, "Clear search", &t).clicked() {
                                query.clear();
                            }
                            return;
                        }
                        self.search_box(ui, search_w, acts);
                    });
                });
                controls.push(boxed.response.rect);
                let width = boxed.response.rect.width();
                if (width - drawn).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(width_id, width));
                    ui.ctx().request_repaint();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dark = t.dark;
                let (icon, tip) = if dark { (Icon::Sun, tl!("Switch to light mode")) } else { (Icon::Moon, tl!("Switch to dark mode")) };
                let b = widgets::bar_icon_button(ui, icon, tip, &t);
                controls.push(b.rect);
                if b.clicked() {
                    acts.push(Action::SetDark(Some(!dark)));
                }
                let b = widgets::bar_icon_button(ui, Icon::Gear, "Accounts and settings", &t);
                controls.push(b.rect);
                if b.clicked() {
                    acts.push(Action::Backstage(backstage::Page::Info));
                }
            });
        });
    }

    pub(crate) fn status_bar(&mut self, ui: &mut Ui) {
        let t = self.ui.tokens;
        let s = &self.session;
        let mut again: Option<String> = None;
        let mut restart = false;
        let mut zoom_to: Option<u16> = None;
        let mut stop_imports: Vec<String> = Vec::new();
        let mut stop_merge = None;
        ui.horizontal_centered(|ui| {
            // The items of what's shown: the list's mail, or (in People) the contacts.
            if s.module == Module::People {
                ui.label(RichText::new(tf!("Items: {n}", n = people::shown(s, &self.ui).len())).color(t.dim).small());
            } else if s.module == Module::Mail {
                let unread = s.list.iter().filter(|m| !m.flags.seen).count();
                ui.label(RichText::new(tf!("Items: {n}", n = s.list.len())).color(t.dim).small());
                if unread > 0 {
                    ui.label(RichText::new(tf!("Unread: {n}", n = unread)).color(t.dim).small());
                }
            }
            // A search's index is still being built: say so, as Outlook's search does, rather
            // than showing a short list with no word about it.
            if s.search_pending {
                ui.label(RichText::new(tl!("Searching…")).color(t.accent).small());
            }
            // Download all, as Outlook's status bar shows it while mail comes down.
            if let Some((done, total, _)) = s.download_progress() {
                ui.label(RichText::new(tf!("Downloading {done} of {total}", done = done, total = total)).color(t.accent).small());
            }
            // A data file coming in: where it is, how far, and a way to stop it.
            stop_imports = importing::import_lines(ui, s, &t);
            // A mail merge on its way: how many went, and a way to stop the rest.
            stop_merge = merging::merge_lines(ui, s, &t);
            if !s.outbox.is_empty() {
                ui.label(RichText::new(tf!("Outbox: {n}", n = s.outbox.len())).color(t.warn).small());
            }
            if s.prefs.work_offline {
                ui.label(RichText::new(tl!("Working offline")).color(t.warn).small());
            }
            // A test build's next version: how far it's downloaded, then restart into it.
            restart = self.update_status(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // The message read's zoom, at the far right as in Outlook's status bar.
                if s.module == Module::Mail && s.reading.is_some() {
                    zoom_to = zoom_control(ui, &t, s.prefs.reading_zoom);
                    ui.add_space(12.0);
                }
                let dot = |ui: &mut Ui, color: egui::Color32| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, color);
                };
                // One account: its own status. Several: one status for them all (a line per
                // account didn't fit), with each on hover; only those that need you stand out.
                if s.accounts.len() <= 1 {
                    for a in &s.accounts {
                        let (color, text) = account_status(s, &t, a);
                        // "Password needed" is a link: click it to enter the password again.
                        if needs_you(a) {
                            if ui.link(RichText::new(text).color(t.danger).small()).on_hover_text(why(a)).clicked() {
                                again = Some(a.config.id.clone());
                            }
                        } else {
                            ui.label(RichText::new(text).color(t.dim).small()).on_hover_text(&a.config.email);
                        }
                        dot(ui, color);
                    }
                    return;
                }
                let each: Vec<String> =
                    s.accounts.iter().map(|a| tf!("{account}: {status}", account = a.config.email, status = account_status(s, &t, a).1)).collect();
                let each = each.join("\n");
                let busy = s.accounts.iter().any(|a| matches!(a.status, SyncStatus::Syncing { .. }));
                let connecting = s.accounts.iter().any(|a| matches!(a.status, SyncStatus::Connecting));
                let failed = s.accounts.iter().filter(|a| matches!(a.status, SyncStatus::Error { .. }) && !needs_you(a)).count();
                let online = s.accounts.iter().any(|a| matches!(a.status, SyncStatus::Online { .. }));
                let (color, text) = if busy {
                    (t.accent, tl!("Updating…").to_string())
                } else if connecting {
                    (t.accent, tl!("Connecting…").to_string())
                } else if failed > 0 {
                    (t.warn, tf!("{n} accounts disconnected", n = failed))
                } else if online {
                    (t.ok, tl!("All folders are up to date").to_string())
                } else {
                    (t.faint, tl!("Offline").to_string())
                };
                ui.label(RichText::new(text).color(t.dim).small()).on_hover_text(&each);
                dot(ui, color);
                // Accounts waiting for you: a link each (it signs in again), as many as fit beside
                // the counts on the left; the rest as "+N", each on hover (a dozen of them ran over
                // "Items" and "Unread").
                let waiting: Vec<&quatrelle_engine::AccountState> = s.accounts.iter().rev().filter(|a| needs_you(a)).collect();
                let mut shown = 0;
                for a in &waiting {
                    let text = tf!("{account}: {status}", account = a.config.email, status = account_status(s, &t, a).1);
                    let width = ui.painter().layout_no_wrap(text.clone(), egui::TextStyle::Small.resolve(ui.style()), t.danger).size().x;
                    // Room for this one and a "+N" after it.
                    if ui.available_width() < width + 70.0 {
                        break;
                    }
                    ui.add_space(10.0);
                    if ui.link(RichText::new(text).color(t.danger).small()).on_hover_text(why(a)).clicked() {
                        again = Some(a.config.id.clone());
                    }
                    dot(ui, t.danger);
                    shown += 1;
                }
                let rest: Vec<&&quatrelle_engine::AccountState> = waiting.iter().skip(shown).collect();
                if let Some(first) = rest.first() {
                    ui.add_space(10.0);
                    let each: Vec<String> =
                        rest.iter().map(|a| tf!("{account}: {status}", account = a.config.email, status = account_status(s, &t, a).1)).collect();
                    if ui
                        .link(RichText::new(format!("+{}", rest.len())).color(t.danger).small())
                        .on_hover_text(each.join(
                            "
",
                        ))
                        .clicked()
                    {
                        again = Some(first.config.id.clone());
                    }
                    dot(ui, t.danger);
                }
            });
        });
        if let Some(id) = again {
            self.sign_in_again(&id);
        }
        for account in stop_imports {
            self.act(Action::Run("account.stopImport", json!({"account": account})));
        }
        if let Some(id) = stop_merge {
            self.act(Action::Run("outbox.stopMerge", json!({"id": id})));
        }
        if restart {
            self.act(Action::RestartToUpdate);
        }
        if let Some(percent) = zoom_to {
            self.act(Action::Run("view.zoom", json!({"percent": percent})));
        }
        // Send / Receive › Show progress, over the window while it's open.
        self.progress_window(ui.ctx());
    }
}

/// An account that waits for you to do something: sign in (again, or with Microsoft rather than
/// a password), answer whether another domain may get its sign-in, or choose what to do about a
/// mailbox Microsoft won't open over IMAP.
pub(crate) fn needs_you(a: &quatrelle_engine::AccountState) -> bool {
    match &a.status {
        SyncStatus::NeedsPassword { .. } | SyncStatus::NeedsTrust { .. } => true,
        SyncStatus::Error { error } => {
            error.starts_with(quatrelle_engine::model::MICROSOFT_IMAP_CLOSED) || error.starts_with(quatrelle_engine::model::MICROSOFT_NO_PASSWORDS)
        }
        _ => false,
    }
}

/// An account's address, and what's wrong with it when something is (for hovering its status).
pub(crate) fn why(a: &quatrelle_engine::AccountState) -> String {
    match &a.status {
        SyncStatus::Error { error } | SyncStatus::NeedsPassword { error } if !error.is_empty() => {
            format!("{}\n{}", a.config.email, i18n::error(error))
        }
        _ => a.config.email.clone(),
    }
}

/// An account's status for the status bar: its colour and words.
pub(crate) fn account_status(s: &Session, t: &Tokens, a: &quatrelle_engine::AccountState) -> (egui::Color32, String) {
    match &a.status {
        SyncStatus::Error { error } if error.starts_with(quatrelle_engine::model::MICROSOFT_NO_PASSWORDS) => {
            (t.danger, tl!("Sign in with Microsoft").to_string())
        }
        SyncStatus::Error { error } if error.starts_with(quatrelle_engine::model::MICROSOFT_IMAP_CLOSED) => {
            (t.danger, tl!("Mailbox won't open").to_string())
        }
        // The password is right: the proxy in front of Exchange is what has to change (issue #372).
        SyncStatus::Error { error } if error.starts_with(quatrelle_engine::model::PROXY_SPLIT) => {
            (t.warn, tl!("Sign-in split by the proxy").to_string())
        }
        // Signed in with this computer's session, which has to be seen to: what, in a few words.
        SyncStatus::Error { error } if let Some(what) = crate::dialogs::session_status(error) => (t.warn, what.to_string()),
        SyncStatus::Online { at } => (t.ok, tf!("Updated {time}", time = i18n::date(&quatrelle_engine::model::dates::list_time(*at, &s.clock)))),
        SyncStatus::Syncing { .. } if a.is_data_file() => (t.accent, tf!("Opening {file}…", file = a.config.email)),
        SyncStatus::Syncing { folder } => {
            (t.accent, tf!("Updating {folder}…", folder = s.folder(&a.config.id, folder).map(i18n::folder).unwrap_or_default()))
        }
        SyncStatus::Connecting => (t.accent, tl!("Connecting…").to_string()),
        SyncStatus::Offline if a.config.id == quatrelle_engine::SYNC_ISSUES => (t.faint, tl!("On this computer only").to_string()),
        SyncStatus::Offline if a.is_data_file() => (t.faint, tl!("Outlook data file").to_string()),
        SyncStatus::Offline if a.is_local() => (t.faint, tl!("Sample mailbox (offline)").to_string()),
        SyncStatus::Offline => (t.faint, tl!("Offline").to_string()),
        // An account that signs in in the browser has no password to ask for.
        SyncStatus::NeedsPassword { .. } if a.config.oauth.is_some() => (t.danger, tl!("Sign in again").to_string()),
        SyncStatus::NeedsPassword { .. } => (t.danger, tl!("Password needed").to_string()),
        // Refused: what it can't do, and why. The link (`sign_in_again`) brings the question back.
        SyncStatus::NeedsTrust { site } if s.trust_refused(&a.config.id, site) => {
            (t.warn, tf!("{domain} wasn't allowed: {account} won't use it", domain = site, account = a.config.email))
        }
        SyncStatus::NeedsTrust { site } => (t.warn, tf!("{domain} is waiting for your answer", domain = site)),
        SyncStatus::Error { error } => (t.warn, tf!("Disconnected: {error}", error = widgets::shorten(error, 60))),
    }
}

/// Mail, Calendar, People, Tasks and Notes down the window's edge, as Outlook's: the module shown
/// lit, with a bar at its edge. Conversations too with Teams on, Talk and Webex, their unread messages in
/// a badge over their icon and the service's name under it: all are speech, told apart by it.
pub(crate) fn module_rail(ui: &mut Ui, t: &Tokens, s: &Session, peek: &mut peek::Peek, acts: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let module = s.module;
    // The web app doesn't offer Teams (signing in needs a browser on this computer), but the sample's.
    let teams = (s.prefs.teams.on && (s.sample_teams() || !cfg!(target_arch = "wasm32"))).then_some((
        Module::Conversations,
        Icon::Teams,
        "Conversations",
        "conversations",
    ));
    // Talk with an account signed in to a Nextcloud server that chats.
    let talk = (s.talk_available() && (s.sample_talks() || !cfg!(target_arch = "wasm32"))).then_some((Module::Talk, Icon::Talk, "Talk", "talk"));
    // Webex's spaces once its messaging is switched on, allowed yet or not.
    let webex =
        (s.prefs.webex_chat.on && (s.sample_webex() || !cfg!(target_arch = "wasm32"))).then_some((Module::Webex, Icon::Webex, "Webex", "webex"));
    for (m, icon, label, code) in [
        (Module::Mail, Icon::Unread, "Mail", "mail"),
        (Module::Calendar, Icon::Calendar, "Calendar", "calendar"),
        (Module::People, Icon::People, "People", "people"),
        (Module::Tasks, Icon::Tasks, "Tasks", "tasks"),
        (Module::Notes, Icon::Note, "Notes", "notes"),
    ]
    .into_iter()
    .chain(teams)
    .chain(talk)
    .chain(webex)
    {
        let under = service_name(m);
        let (r, resp) = ui.allocate_exact_size(if under.is_some() { vec2(40.0, 46.0) } else { vec2(38.0, 38.0) }, Sense::click());
        let on = m == module;
        // The services by their whole name: what is written under the icon is part of it.
        let shown = match m {
            Module::Conversations => "Teams",
            Module::Talk => "Nextcloud Talk",
            _ => tl!(label),
        };
        let count = match m {
            Module::Conversations => s.teams.unread_badge(s.prefs.teams.show_unreadable),
            Module::Talk => s.talk_chats.unread_badge(),
            Module::Webex => s.webex_badge(),
            _ => None,
        };
        // To a screen reader, the badge is said with the name.
        let said = match &count {
            Some(n) => tf!("{module}, unread: {n}", module = shown, n = n),
            None => shown.to_string(),
        };
        widgets::named(ui, &resp, &said, true, Some(on));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 4.0, if on { t.accent_soft } else { t.hover });
        }
        if on {
            let edge = if i18n::current().rtl() { r.right() - 3.0 } else { r.left() };
            ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(edge, r.top() + 8.0), vec2(3.0, r.height() - 16.0)), 1.5, t.accent);
        }
        let ink = if on { t.accent } else { t.dim };
        let above = under.map_or(r, |_| r.with_max_y(r.bottom() - 13.0));
        icons::paint(ui.painter(), icons::centered(above, 22.0), icon, ink);
        if let Some(name) = under {
            // Never wider than its button, whatever the font.
            let galley = ui.painter().layout_no_wrap(name.to_string(), theme::regular(10.0), ink);
            let fits = (r.width() / galley.size().x.max(1.0)).min(1.0);
            let galley = if fits < 1.0 { ui.painter().layout_no_wrap(name.to_string(), theme::regular(10.0 * fits), ink) } else { galley };
            ui.painter().galley(egui::pos2(r.center().x - galley.size().x / 2.0, r.bottom() - 2.0 - galley.size().y), galley, ink);
        }
        if let Some(n) = &count {
            badge(ui, t, above, n);
        }
        // Its peek, once the pointer rests on it, says its name.
        let resp = if peek.button(ui, s, m, &resp) { resp } else { resp.on_hover_text(shown) };
        if resp.clicked() {
            // Signed out, Conversations can't be shown: File › Options, where Teams is signed in.
            if m == Module::Conversations && !s.prefs.teams.signed_in {
                acts.push(Action::Backstage(backstage::Page::Options));
            } else if m == Module::Webex && s.webex_unavailable().is_some() {
                acts.push(Action::WebexOptions);
            } else {
                acts.push(Action::Run("view.module", json!({"name": code})));
            }
        }
    }
    silenced(ui, t, s, acts);
}

/// The name written under a service's icon in the rail: a proper name, the same in every language.
fn service_name(m: Module) -> Option<&'static str> {
    match m {
        Module::Conversations => Some("Teams"),
        Module::Talk => Some("NC Talk"),
        Module::Webex => Some("Webex"),
        _ => None,
    }
}

/// While Do not disturb holds: a bell struck through under the modules, which says until when; a
/// click ends it.
fn silenced(ui: &mut Ui, t: &Tokens, s: &Session, acts: &mut Vec<Action>) {
    let Some(until) = backstage::silent_until(s) else { return };
    // Drawn again when it ends by itself, so that the bell goes then.
    if let Some(left) = s.silence().and_then(|q| q.until).and_then(|end| u64::try_from(end.saturating_sub(s.clock.now)).ok()) {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(left.min(86_400).saturating_add(1)));
    }
    ui.add_space(6.0);
    let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
    let said = tl!("Do not disturb");
    widgets::named(ui, &resp, said, true, Some(true));
    if resp.hovered() {
        ui.painter().rect_filled(r, 4.0, t.hover);
    }
    icons::paint(ui.painter(), icons::centered(r, 20.0), Icon::ReminderOff, t.warn);
    let resp = resp.on_hover_ui(|ui| {
        ui.label(RichText::new(said).strong());
        ui.label(&until);
        ui.label(tl!("Click to show notifications again"));
    });
    if resp.clicked() {
        acts.push(Action::Run("notify.silence", json!({"for": "end"})));
    }
}

/// A count over a rail icon's top corner (the far one from the window's edge): in the app colour
/// and bold, as the folder pane's unread counts, on a pill of the rail's colour so it reads over
/// the icon.
fn badge(ui: &Ui, t: &Tokens, cell: egui::Rect, n: &str) {
    let font = theme::bold(10.5);
    let galley = ui.painter().layout_no_wrap(n.to_string(), font, t.accent);
    let size = vec2((galley.size().x + 6.0).max(14.0), 14.0);
    let corner = if i18n::current().rtl() {
        egui::pos2(cell.left() + size.x / 2.0, cell.top() + 7.0)
    } else {
        egui::pos2(cell.right() - size.x / 2.0, cell.top() + 7.0)
    };
    let pill = egui::Rect::from_center_size(corner, size);
    ui.painter().rect(pill, 7.0, t.chrome, egui::Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
    ui.painter().galley(pill.center() - galley.size() / 2.0, galley, t.accent);
}

/// The status bar's zoom of the message read (drawn right to left: +, the percent, −); what it
/// was changed to. The percent goes back to 100.
fn zoom_control(ui: &mut Ui, t: &Tokens, percent: u16) -> Option<u16> {
    let (low, high) = (*quatrelle_engine::READING_ZOOM.start(), *quatrelle_engine::READING_ZOOM.end());
    let button = |text: String| egui::Button::new(RichText::new(text).color(t.dim).small()).frame_when_inactive(false);
    let tens = percent.saturating_add(5) / 10;
    let mut to = None;
    if ui.add_enabled(percent < high, button("+".into())).on_hover_text(tl!("Zoom in")).clicked() {
        to = Some(tens.saturating_add(1).saturating_mul(10));
    }
    if ui.add(button(tf!("{percent}%", percent = percent))).on_hover_text(tl!("Message zoom: click for 100%")).clicked() {
        to = Some(100);
    }
    if ui.add_enabled(percent > low, button("−".into())).on_hover_text(tl!("Zoom out")).clicked() {
        to = Some(tens.saturating_sub(1).saturating_mul(10));
    }
    to.map(|n| n.clamp(low, high)).filter(|n| *n != percent)
}
