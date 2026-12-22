// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The folder pane: Favorites, then each account's folders as a tree with unread counts, and
//! after it the shared mailboxes it opens, each a mailbox of its own as Outlook shows them.
//! Messages dragged from the list drop onto a folder to move them; a folder dragged onto another
//! moves inside it; an account dragged onto another takes its place. Right-click a folder to
//! create, rename, copy, move, delete or pin it to Favorites. Favorites, accounts and folders
//! with folders in them collapse, and stay so from one start to the next ([`order`]: the tree's
//! order, A to Z or not).

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::model::{Folder, FolderRole};
use quatrelle_engine::{Session, View};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::list::DragKeys;
use crate::theme::{self, Tokens};
use crate::{Action, Dialog};

mod order;
use order::{ancestors, folder_key};

/// What a folder's row counts: the unread of the mail you receive, the items of Drafts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Count {
    Unread(u32),
    Items(u32),
}

impl From<u32> for Count {
    fn from(n: u32) -> Count {
        Count::Unread(n)
    }
}

impl Count {
    fn unread(self) -> u32 {
        match self {
            Count::Unread(n) => n,
            Count::Items(_) => 0,
        }
    }

    fn shown(self) -> u32 {
        match self {
            Count::Unread(n) | Count::Items(n) => n,
        }
    }

    /// Items go between brackets, as Outlook's Drafts.
    fn text(self) -> String {
        match self {
            Count::Unread(n) => n.to_string(),
            Count::Items(n) => format!("[{n}]"),
        }
    }
}

/// Unread counts matter for mail you receive, not for Sent, Trash or the archive; Drafts and the
/// server's Outbox show how many items they hold.
fn folder_count(f: &Folder) -> Count {
    match f.look() {
        FolderRole::Drafts | FolderRole::Outbox => Count::Items(f.total),
        FolderRole::Sent | FolderRole::Trash | FolderRole::Archive => Count::Unread(0),
        _ => Count::Unread(f.unread),
    }
}

fn role_icon(role: FolderRole) -> Icon {
    match role {
        FolderRole::Inbox => Icon::Inbox,
        FolderRole::Drafts => Icon::Drafts,
        FolderRole::Sent => Icon::Sent,
        FolderRole::Archive => Icon::Archive,
        FolderRole::Junk => Icon::Junk,
        FolderRole::Trash => Icon::Delete,
        FolderRole::Outbox => Icon::Outbox,
        FolderRole::Other => Icon::Folder,
    }
}

/// What a dragged folder carries.
pub struct DragFolder {
    pub account: String,
    pub path: String,
}

/// What a dragged account carries (its id).
pub struct DragAccount(pub String);

/// How long mail or a folder is held over a collapsed folder before it opens (upstream #437).
const OPEN_WHEN_HELD: f64 = 1.0;

/// Whether mail or a folder (another than this one) has been held over the row `resp` long
/// enough to open it (upstream #437, as Outlook opens a folder to drop into one inside it). The
/// time it came over is kept while it's there; one away, or a row not drawn in the pass before
/// (scrolled out), starts again.
fn held_over(ui: &Ui, resp: &egui::Response, path: &str) -> bool {
    let over = resp.dnd_hover_payload::<DragKeys>().is_some() || resp.dnd_hover_payload::<DragFolder>().is_some_and(|p| p.path != path);
    let id = resp.id.with("held-over");
    if !over {
        ui.data_mut(|d| d.remove::<(f64, u64)>(id));
        return false;
    }
    let now = ui.input(|i| i.time);
    let pass = ui.ctx().cumulative_pass_nr();
    let since = ui.data_mut(|d| {
        let since = match d.get_temp::<(f64, u64)>(id) {
            Some((since, seen)) if seen.saturating_add(1) >= pass => since,
            _ => now,
        };
        d.insert_temp(id, (since, pass));
        since
    });
    let left = OPEN_WHEN_HELD - (now - since);
    if left <= 0.0 {
        ui.data_mut(|d| d.remove::<(f64, u64)>(id));
        return true;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
    false
}

/// What was dropped on `resp`, if it is a `T`. egui's `dnd_release_payload::<T>()` takes the
/// payload before it tries the type, so asking for the wrong one loses the drop for the right
/// one: every drop in this pane asks through here.
fn dropped<T: std::any::Any + Send + Sync>(resp: &egui::Response) -> Option<std::sync::Arc<T>> {
    if egui::DragAndDrop::has_payload_of_type::<T>(&resp.ctx) { resp.dnd_release_payload::<T>() } else { None }
}

/// A section's heading that collapses it (Favorites), with its arrow; whether it was clicked.
fn section_header(ui: &mut Ui, t: &Tokens, label: &str, open: bool) -> bool {
    ui.add_space(2.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    crate::widgets::named(ui, &resp, tl!(label), true, Some(open));
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover_row);
    }
    let chev = egui::Rect::from_min_size(egui::pos2(rect.min.x + 2.0, rect.center().y - 6.0), vec2(12.0, 12.0));
    icons::paint(ui.painter(), chev, if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.faint);
    ui.painter().text(egui::pos2(rect.min.x + 18.0, rect.center().y), egui::Align2::LEFT_CENTER, tl!(label), theme::bold(12.0), t.faint);
    resp.clicked()
}

/// One row (its label as shown, translated); returns its response.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    t: &Tokens,
    icon: Icon,
    label: &str,
    count: impl Into<Count>,
    depth: usize,
    selected: bool,
    drop_ok: bool,
    draggable: bool,
) -> egui::Response {
    // Plain names, no icons, as Outlook's folder pane.
    let _ = icon;
    let h = 26.0;
    let count = count.into();
    let unread = count.unread();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), if draggable { Sense::click_and_drag() } else { Sense::click() });
    // To a screen reader, a folder is one choice among the folders: its name, and its unread count.
    let spoken = match count {
        Count::Items(n) if n > 0 => format!("{label}, {}", tf!("Items: {n}", n = n)),
        _ if unread > 0 => format!("{label}, {}", tf!("Unread: {n}", n = unread)),
        _ => label.to_string(),
    };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, ui.is_enabled(), selected, &spoken));
    let hovering_drop = drop_ok && (resp.dnd_hover_payload::<DragKeys>().is_some() || resp.dnd_hover_payload::<DragFolder>().is_some());
    let ctx = ui.ctx().clone();
    let sel = crate::motion::toward(&ctx, resp.id.with("selected"), selected, crate::motion::NORMAL);
    let hover = crate::motion::toward(&ctx, resp.id.with("hover"), resp.hovered(), crate::motion::FAST);
    let fill = if hovering_drop { t.accent.gamma_multiply(0.3) } else { crate::motion::mix(t.hover_row.gamma_multiply(hover), t.accent_soft, sel) };
    ui.painter().rect_filled(rect, 6.0, fill);
    if sel > 0.0 {
        let full = h - 14.0;
        let bar = egui::Rect::from_center_size(egui::pos2(rect.min.x + 1.5, rect.center().y), vec2(3.0, full * sel));
        ui.painter().rect_filled(bar, 2.0, t.accent);
    }
    let x = rect.min.x + 10.0 + depth as f32 * 14.0;
    let font = if unread > 0 || selected { theme::bold(13.5) } else { theme::regular(13.5) };
    let text_right = rect.max.x - if count.shown() > 0 { 40.0 } else { 8.0 };
    // One line, as Outlook's: a name too long for the pane ends in "…" and is told whole under
    // the pointer ("All Inboxes" in French went on two lines and spilled out of its row).
    let galley = crate::widgets::one_line(ui, label, font, t.text, (text_right - x - 6.0).max(10.0));
    let cut = galley.elided;
    let gy = rect.center().y - galley.size().y / 2.0;
    ui.painter().with_clip_rect(egui::Rect::from_x_y_ranges(x..=text_right, rect.y_range())).galley(egui::pos2(x + 6.0, gy), galley, t.text);
    if count.shown() > 0 {
        ui.painter().text(egui::pos2(rect.max.x - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, count.text(), theme::bold(12.5), t.accent);
    }
    if cut { resp.on_hover_text(label) } else { resp }
}

pub fn show(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    // The scroll bar takes its own strip on the right of the pane instead of floating over the
    // rows (egui's default): a folder's unread count, drawn at the right of its line, stays whole
    // under it.
    crate::widgets::solid_scroll_bars(ui);
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        // Hidden altogether (View › Favorites), or collapsed to its heading.
        let favorites_open = s.prefs.show_favorites && !s.prefs.collapsed.contains("favorites");
        if s.prefs.show_favorites && section_header(ui, t, "Favorites", favorites_open) {
            acts.push(Action::Run("view.collapse", json!({"key": "favorites"})));
        }
        if favorites_open && s.accounts.len() > 1 {
            let unread: u32 = s.accounts.iter().filter_map(|a| a.folder(FolderRole::Inbox)).map(|f| f.unread).sum();
            let sel = s.view == View::Unified { role: FolderRole::Inbox } && s.search.is_none();
            if row(ui, t, Icon::Inbox, tl!("All Inboxes"), unread, 0, sel, false, false).clicked() {
                acts.push(Action::Run("folder.unified", json!({"role": "inbox"})));
            }
            let sel = s.view == View::Unified { role: FolderRole::Sent } && s.search.is_none();
            if row(ui, t, Icon::Sent, tl!("All Sent"), 0, 0, sel, false, false).clicked() {
                acts.push(Action::Run("folder.unified", json!({"role": "sent"})));
            }
        }
        for fav in s.favorites().into_iter().filter(|_| favorites_open) {
            if let Some(f) = s.folder(&fav.account, &fav.folder) {
                folder_row(s, t, ui, acts, f, 0, true, None);
            }
        }
        if !s.outbox.is_empty() {
            let sel = s.view == View::Outbox && s.search.is_none();
            let n = u32::try_from(s.outbox.len()).unwrap_or(u32::MAX);
            if row(ui, t, Icon::Outbox, tl!("Outbox"), n, 0, sel, false, false).on_hover_text(tl!("Messages waiting to be sent")).clicked() {
                acts.push(Action::Run("folder.outbox", json!({})));
            }
        }
        ui.add_space(8.0);
        // Accounts, and the shared mailboxes they open, each a mailbox of its own in the order
        // the user put them (issue #1).
        let sections = s.pane_sections();
        for (at, sec) in sections.iter().enumerate() {
            let Some(a) = s.account(&sec.account) else { continue };
            if let Some(top) = sec.mailbox.as_ref().and_then(|p| a.folders.iter().find(|f| &f.path == p)) {
                shared_section(s, t, ui, acts, a, top, &sections, at);
                continue;
            }
            let key = format!("account:{}", a.config.id);
            let open = !s.prefs.collapsed.contains(&key);
            // Dragged onto another mailbox, it takes its place (above or below it).
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
            if resp.hovered() || resp.dragged() {
                ui.painter().rect_filled(rect, 6.0, t.hover_row);
            }
            // Mail dropped on the Archives account itself is archived. (Asked first: taking a
            // payload of another type, as `section_drag` does, would drop this one.)
            if a.config.role == Some(quatrelle_engine::model::AccountRole::Archives) && egui::DragAndDrop::has_payload_of_type::<DragKeys>(ui.ctx()) {
                if resp.contains_pointer() {
                    ui.painter().rect_filled(rect, 6.0, t.accent.gamma_multiply(0.3));
                }
                if let Some(p) = dropped::<DragKeys>(&resp)
                    && p.0.iter().all(|k| k.account != a.config.id)
                {
                    acts.push(Action::Run("mail.move", p.onto(json!({"account": a.config.id, "folder": "-"}))));
                }
            }
            section_drag(ui, t, &resp, rect, &sections, at, acts);
            let chev = egui::Rect::from_min_size(rect.min + vec2(6.0, 9.0), vec2(12.0, 12.0));
            icons::paint(ui.painter(), chev, if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.dim);
            ui.painter().circle_filled(rect.min + vec2(26.0, 15.0), 4.0, theme::account_color(a.config.color));
            let label = if a.config.id == quatrelle_engine::SYNC_ISSUES {
                tl!("Sync Issues").to_string()
            } else if let Some(name) = a.own_name() {
                name.to_string()
            } else if a.config.role == Some(quatrelle_engine::model::AccountRole::Archives) {
                a.config.name.clone()
            } else if a.is_data_file() {
                a.config.email.clone()
            } else if a.is_local() {
                tf!("{email} (sample)", email = a.config.email)
            } else {
                a.config.email.clone()
            };
            crate::widgets::named(ui, &resp, &label, true, Some(open));
            ui.painter().with_clip_rect(rect).text(rect.min + vec2(36.0, 15.0), egui::Align2::LEFT_CENTER, label, theme::bold(13.0), t.text);
            if resp.clicked() {
                acts.push(Action::Run("view.collapse", json!({"key": key})));
            }
            // By a name of its own, its address is said on hover.
            let resp = if a.own_name().is_some() { resp.on_hover_text(a.config.email.as_str()) } else { resp };
            let config = a.config.clone();
            resp.context_menu(|ui| {
                if ui.button(tl!("Send / Receive")).clicked() {
                    acts.push(Action::Run("mail.sync", json!({})));
                    ui.close();
                }
                // A data file's import: stopped while it runs, gone on with when it isn't finished.
                if s.import_of(&config.id).is_some_and(|i| !i.stopping) {
                    if ui.button(tl!("Stop the import")).clicked() {
                        acts.push(Action::Run("account.stopImport", json!({"account": config.id})));
                        ui.close();
                    }
                } else if s.unfinished_import(&config.id).is_some() && ui.button(tl!("Go on with the import")).clicked() {
                    acts.push(Action::ResumeImport(config.id.clone()));
                    ui.close();
                }
                // A Microsoft account with a password (refused there) switches to Microsoft sign-in.
                let switch = quatrelle_engine::model::microsoft_password_account(&config)
                    && quatrelle_engine::model::microsoft_sign_in_possible(&config, &s.oauth_available);
                if !a.is_local() && ui.button(if switch { tl!("Sign in with Microsoft…") } else { tl!("Sign in again…") }).clicked() {
                    acts.push(Action::SignInAgain(config.id.clone()));
                    ui.close();
                }
                // The account's data file, as Outlook's Open File Location; its settings.
                if let Some(file) = s.store.as_ref().map(|store| store.account_path(&config.id)).filter(|p| p.exists())
                    && ui.button(tl!("Open file location")).clicked()
                {
                    let dir = if file.is_dir() { file.clone() } else { file.parent().map_or_else(|| file.clone(), std::path::Path::to_path_buf) };
                    acts.push(Action::OpenFolder(dir));
                    ui.close();
                }
                if !a.is_local() && ui.button(tl!("Account settings…")).clicked() {
                    acts.push(Action::Dialog(Dialog::edit_account(&config)));
                    ui.close();
                }
                if config.id != quatrelle_engine::SYNC_ISSUES && ui.button(tl!("Rename account…")).clicked() {
                    acts.push(Action::Dialog(Dialog::rename_account(&config)));
                    ui.close();
                }
                if ui.button(tl!("Signature…")).clicked() {
                    acts.push(Action::EditSignature { account: config.id.clone(), insert: false });
                    ui.close();
                }
                // Exchange: a shared mailbox, or someone's who made this account a delegate.
                if (config.graph.is_some() || config.ews.is_some()) && ui.button(tl!("Open another mailbox…")).clicked() {
                    acts.push(Action::Dialog(Dialog::OpenSharedMailbox {
                        account: config.id.clone(),
                        email: String::new(),
                        calendar: true,
                        error: None,
                    }));
                    ui.close();
                }
                if ui.button(tl!("New folder…")).clicked() {
                    // In the folder open now (as Outlook's New Folder starts), else at the top.
                    let here = match &s.view {
                        View::Folder { account, folder } if *account == config.id => Some(folder.as_str()),
                        _ => None,
                    };
                    acts.push(Action::Dialog(Dialog::new_folder(&config.id, here)));
                    ui.close();
                }
                // Its place among the mailboxes, as Outlook moves a mailbox up or down.
                move_items(ui, &sections, at, acts);
                ui.separator();
                if ui.button(RichText::new(tl!("Remove account…")).color(t.danger)).clicked() {
                    acts.push(Action::Dialog(Dialog::RemoveAccount { account: config.id.clone(), email: config.email.clone() }));
                    ui.close();
                }
            });
            // Folders with folders in them collapse; what's inside a collapsed one is hidden.
            let parents: std::collections::HashSet<String> = a.folders.iter().flat_map(ancestors).collect();
            let hidden = |f: &Folder| ancestors(f).iter().any(|up| s.prefs.collapsed.contains(&folder_key(&f.account, up)));
            if open {
                if a.folders.is_empty() {
                    ui.label(RichText::new(tl!("  Loading folders…")).color(t.faint).small());
                }
                for f in order::own_folders(ui, s, a) {
                    if hidden(f) {
                        continue;
                    }
                    let collapse = parents.contains(&f.path).then(|| s.prefs.collapsed.contains(&folder_key(&f.account, &f.path)));
                    folder_row(s, t, ui, acts, f, f.depth() + 1, false, collapse);
                }
                ui.add_space(6.0);
            }
        }
        search_folders(s, t, ui, acts);
    });
}

/// Search Folders, after the mailboxes: each a saved search, opened with a click; New Search
/// Folder from the heading's menu (or the row when there are none).
fn search_folders(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    if s.accounts.is_empty() {
        return;
    }
    let open = !s.prefs.collapsed.contains("searchFolders");
    ui.add_space(4.0);
    let new = |ui: &mut Ui, acts: &mut Vec<Action>| {
        if ui.button(tl!("New Search Folder…")).clicked() {
            acts.push(Action::Dialog(Dialog::SearchFolder(Box::new(crate::dialogs::SearchFolderForm::new()))));
            ui.close();
        }
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    crate::widgets::named(ui, &resp, tl!("Search Folders"), true, Some(open));
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, t.hover_row);
    }
    let chev = egui::Rect::from_min_size(egui::pos2(rect.min.x + 2.0, rect.center().y - 6.0), vec2(12.0, 12.0));
    icons::paint(ui.painter(), chev, if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.faint);
    ui.painter().text(egui::pos2(rect.min.x + 18.0, rect.center().y), egui::Align2::LEFT_CENTER, tl!("Search Folders"), theme::bold(12.0), t.faint);
    if resp.clicked() {
        acts.push(Action::Run("view.collapse", json!({"key": "searchFolders"})));
    }
    resp.context_menu(|ui| new(ui, acts));
    if !open {
        return;
    }
    if s.prefs.search_folders.is_empty() {
        if row(ui, t, Icon::Plus, tl!("New Search Folder…"), 0, 0, false, false, false).clicked() {
            acts.push(Action::Dialog(Dialog::SearchFolder(Box::new(crate::dialogs::SearchFolderForm::new()))));
        }
        return;
    }
    let showing = s.open_search_folder_name();
    for f in &s.prefs.search_folders {
        let selected = showing == Some(f.name.as_str());
        let r = row(ui, t, Icon::Search, &f.name, 0, 0, selected, false, false).on_hover_text(&f.query);
        if r.clicked() {
            acts.push(Action::Run("searchFolder.open", json!({"name": f.name})));
        }
        r.context_menu(|ui| {
            if ui.button(tl!("Customize this Search Folder…")).clicked() {
                acts.push(Action::Dialog(Dialog::SearchFolder(Box::new(crate::dialogs::SearchFolderForm::edit(f)))));
                ui.close();
            }
            new(ui, acts);
            ui.separator();
            // Only the search goes; its mail stays where it is, so no question is asked.
            if ui.button(RichText::new(tl!("Delete Search Folder")).color(t.danger)).clicked() {
                acts.push(Action::Run("searchFolder.delete", json!({"name": f.name})));
                ui.close();
            }
        });
    }
}

/// A shared mailbox an account opens, as a mailbox of its own (issue #1): its top folder `top`
/// is its heading, its folders are under it as an account's are, and it moves among the
/// mailboxes as an account does.
#[allow(clippy::too_many_arguments)]
fn shared_section(
    s: &Session,
    t: &Tokens,
    ui: &mut Ui,
    acts: &mut Vec<Action>,
    a: &quatrelle_engine::AccountState,
    top: &Folder,
    sections: &[quatrelle_engine::PaneSection],
    at: usize,
) {
    let key = folder_key(&a.config.id, &top.path);
    let open = !s.prefs.collapsed.contains(&key);
    if shared_header(t, ui, acts, a, top, open, sections, at) {
        acts.push(Action::Run("view.collapse", json!({"key": key})));
    }
    if !open {
        return;
    }
    let parents: std::collections::HashSet<String> = a.folders.iter().flat_map(ancestors).collect();
    let hidden = |f: &Folder| ancestors(f).iter().any(|up| s.prefs.collapsed.contains(&folder_key(&f.account, up)));
    for f in a.folders.iter().filter(|f| f.mailbox == top.mailbox && f.depth() > 0) {
        if hidden(f) {
            continue;
        }
        let collapse = parents.contains(&f.path).then(|| s.prefs.collapsed.contains(&folder_key(&f.account, &f.path)));
        folder_row(s, t, ui, acts, f, f.depth(), false, collapse);
    }
    ui.add_space(6.0);
}

/// A mailbox's heading dragged onto another's: it takes its place (above or below it).
fn section_drag(
    ui: &Ui,
    t: &Tokens,
    resp: &egui::Response,
    rect: egui::Rect,
    sections: &[quatrelle_engine::PaneSection],
    at: usize,
    acts: &mut Vec<Action>,
) {
    let Some(me) = sections.get(at) else { return };
    if resp.drag_started() {
        resp.dnd_set_drag_payload(DragAccount(me.key.clone()));
    }
    let below = ui.ctx().pointer_interact_pos().is_some_and(|p| p.y > rect.center().y);
    if resp.dnd_hover_payload::<DragAccount>().is_some_and(|d| d.0 != me.key) {
        let y = if below { rect.bottom() } else { rect.top() };
        ui.painter().line_segment([egui::pos2(rect.left() + 4.0, y), egui::pos2(rect.right() - 4.0, y)], egui::Stroke::new(2.0, t.accent));
    }
    if let Some(dragged) = dropped::<DragAccount>(resp)
        && let Some(from) = sections.iter().position(|x| x.key == dragged.0)
        && dragged.0 != me.key
    {
        let before = if below { at + 1 } else { at };
        let to = if from < before { before - 1 } else { before };
        if to != from {
            acts.push(Action::Run("folderPane.move", json!({"key": dragged.0, "by": to as i64 - from as i64})));
        }
    }
}

/// Move up and Move down in a mailbox's menu.
fn move_items(ui: &mut Ui, sections: &[quatrelle_engine::PaneSection], at: usize, acts: &mut Vec<Action>) {
    let Some(me) = sections.get(at) else { return };
    if sections.len() < 2 {
        return;
    }
    ui.separator();
    if ui.add_enabled(at > 0, egui::Button::new(tl!("Move up"))).clicked() {
        acts.push(Action::Run("folderPane.move", json!({"key": me.key, "by": -1})));
        ui.close();
    }
    if ui.add_enabled(at + 1 < sections.len(), egui::Button::new(tl!("Move down"))).clicked() {
        acts.push(Action::Run("folderPane.move", json!({"key": me.key, "by": 1})));
        ui.close();
    }
}

/// A shared mailbox's heading (its top folder `top`): its name, an arrow that collapses it, and
/// a menu. Whether it was clicked.
#[allow(clippy::too_many_arguments)]
fn shared_header(
    t: &Tokens,
    ui: &mut Ui,
    acts: &mut Vec<Action>,
    a: &quatrelle_engine::AccountState,
    top: &Folder,
    open: bool,
    sections: &[quatrelle_engine::PaneSection],
    at: usize,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
    section_drag(ui, t, &resp, rect, sections, at, acts);
    // The online archive takes nothing dropped on it: it is read-only.
    let dropping = !top.archive && (resp.dnd_hover_payload::<DragKeys>().is_some() || resp.dnd_hover_payload::<DragFolder>().is_some());
    if resp.hovered() || dropping {
        ui.painter().rect_filled(rect, 6.0, if dropping { t.accent.gamma_multiply(0.3) } else { t.hover_row });
    }
    let chev = egui::Rect::from_min_size(rect.min + vec2(6.0, 9.0), vec2(12.0, 12.0));
    icons::paint(ui.painter(), chev, if open { Icon::ChevronDown } else { Icon::ChevronRight }, t.dim);
    let ir = egui::Rect::from_min_size(rect.min + vec2(20.0, 8.0), vec2(14.0, 14.0));
    icons::paint(ui.painter(), ir, if top.archive { Icon::Archive } else { Icon::People }, t.dim);
    let name = crate::i18n::folder(top);
    crate::widgets::named(ui, &resp, &name, true, Some(open));
    // Its unread mail, as Outlook shows a collapsed mailbox's Inbox.
    let unread: u32 =
        if open { 0 } else { a.folders.iter().filter(|f| f.mailbox == top.mailbox && f.mailbox_role == FolderRole::Inbox).map(|f| f.unread).sum() };
    let right = rect.max.x - if unread > 0 { 40.0 } else { 8.0 };
    ui.painter().with_clip_rect(egui::Rect::from_x_y_ranges(rect.min.x..=right, rect.y_range())).text(
        rect.min + vec2(40.0, 15.0),
        egui::Align2::LEFT_CENTER,
        &name,
        theme::bold(13.0),
        t.text,
    );
    if unread > 0 {
        ui.painter().text(
            egui::pos2(rect.max.x - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            unread.to_string(),
            theme::bold(12.5),
            t.accent,
        );
    }
    let address = top.mailbox.clone().unwrap_or_default();
    // The online archive is another mailbox of the account, read-only: its menu is the account's
    // refresh and its place among the mailboxes, nothing of a shared mailbox's.
    if top.archive {
        let resp = resp.on_hover_text(tf!("Online archive of {email}, read-only in this version", email = a.config.email));
        resp.context_menu(|ui| {
            if ui.button(tl!("Send / Receive")).clicked() {
                acts.push(Action::Run("mail.sync", json!({})));
                ui.close();
            }
            move_items(ui, sections, at, acts);
        });
        return resp.clicked();
    }
    let resp = resp.on_hover_text(tf!("Shared mailbox {address}, opened by {email}", address = address, email = a.config.email));
    // Dropped messages or folders go into its top folder, as onto a folder.
    if let Some(p) = dropped::<DragKeys>(&resp)
        && p.0.iter().all(|k| k.account == top.account)
    {
        acts.push(Action::Run("mail.move", p.onto(json!({"folder": top.path}))));
    }
    if let Some(p) = dropped::<DragFolder>(&resp)
        && p.account == top.account
    {
        acts.push(Action::Run("folder.move", json!({"account": top.account, "folder": p.path, "parent": top.path})));
    }
    let added = a.config.shared_mailboxes.iter().any(|m| m.eq_ignore_ascii_case(&address));
    let account = a.config.id.clone();
    let path = top.path.clone();
    resp.context_menu(|ui| {
        if ui.button(tl!("Send / Receive")).clicked() {
            acts.push(Action::Run("mail.sync", json!({})));
            ui.close();
        }
        if ui.button(tl!("New folder…")).clicked() {
            acts.push(Action::Dialog(Dialog::new_folder(&account, Some(&path))));
            ui.close();
        }
        ui.separator();
        // One added by hand is closed here; one the server opens is the server's to stop.
        if added {
            if ui.button(RichText::new(tl!("Close this mailbox")).color(t.danger)).clicked() {
                acts.push(Action::Run("account.closeMailbox", json!({"account": account, "email": address})));
                ui.close();
            }
        } else {
            ui.add_enabled(false, egui::Button::new(tl!("Opened by the server for your access to it")));
        }
        if ui.button(tl!("Add shared mailbox…")).clicked() {
            acts.push(Action::Dialog(Dialog::OpenSharedMailbox { account: account.clone(), email: String::new(), calendar: false, error: None }));
            ui.close();
        }
        move_items(ui, sections, at, acts);
    });
    resp.clicked()
}

/// A folder's row; `collapse` is whether it's collapsed, for one with folders in it (it gets
/// an arrow).
#[allow(clippy::too_many_arguments)]
fn folder_row(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>, f: &Folder, depth: usize, favorite: bool, collapse: Option<bool>) {
    let selected = s.search.is_none() && matches!(&s.view, View::Folder { account, folder } if *account == f.account && *folder == f.path);
    // In Favorites, a shared mailbox's folder says whose it is (its Inbox isn't the account's).
    let shared_top = f.mailbox.as_ref().and_then(|_| {
        let top = f.delimiter.and_then(|d| f.path.split(d).next()).unwrap_or(&f.path);
        s.folder(&f.account, top).map(crate::i18n::folder)
    });
    let name = match s.account(&f.account) {
        _ if favorite && let Some(top) = shared_top => format!("{} · {top}", crate::i18n::folder(f)),
        Some(a) if favorite && s.accounts.len() > 1 => {
            format!("{} · {}", crate::i18n::folder(f), a.short_name())
        }
        _ => crate::i18n::folder(f),
    };
    let count = folder_count(f);
    // Another mailbox opened here (Graph: its folders aren't marked with `mailbox`): its folders
    // stay in it (Exchange moves folders within a mailbox), and its top folder closes it.
    let owner = s.account(&f.account).and_then(|a| a.config.folder_owner(&f.path)).map(str::to_string);
    // The online archive is read-only: nothing is dropped on its folders, none is dragged or edited.
    let user_folder = !f.is_fixed() && owner.is_none() && !f.archive;
    let resp = row(ui, t, role_icon(f.look()), &name, count, depth, selected, f.selectable && !f.archive, user_folder && !favorite);
    if let Some(collapsed) = collapse {
        let x = resp.rect.min.x + 10.0 + depth as f32 * 14.0 - 14.0;
        let chev = egui::Rect::from_min_size(egui::pos2(x, resp.rect.center().y - 6.0), vec2(12.0, 12.0));
        let c = ui.interact(chev.expand(4.0), resp.id.with("collapse"), Sense::click());
        crate::widgets::named(ui, &c, &format!("{name}: {}", tl!(if collapsed { "Expand" } else { "Collapse" })), true, None);
        icons::paint(ui.painter(), chev, if collapsed { Icon::ChevronRight } else { Icon::ChevronDown }, if c.hovered() { t.text } else { t.dim });
        if c.clicked() {
            acts.push(Action::Run("view.collapse", json!({"key": folder_key(&f.account, &f.path)})));
        } else if collapsed && held_over(ui, &resp, &f.path) {
            acts.push(Action::Run("view.collapse", json!({"key": folder_key(&f.account, &f.path), "collapsed": false})));
        }
    }
    if f.selectable && resp.clicked() {
        acts.push(Action::Run("folder.open", json!({"account": f.account, "folder": f.path})));
    }
    if f.selectable
        && !f.archive
        && let Some(p) = dropped::<DragKeys>(&resp)
    {
        // Into a folder of the account, or of another one: onto the Archives account's folder it
        // archives, onto an IMAP account's folder archived mail is put back there.
        if p.0.iter().all(|k| k.account == f.account) {
            acts.push(Action::Run("mail.move", p.onto(json!({"folder": f.path}))));
        } else if p.0.iter().all(|k| k.account != f.account) {
            acts.push(Action::Run("mail.move", p.onto(json!({"account": f.account, "folder": f.path}))));
        }
    }
    if let Some(p) = dropped::<DragFolder>(&resp)
        && !f.archive
        && p.account == f.account
        && p.path != f.path
    {
        acts.push(Action::Run("folder.move", json!({"account": f.account, "folder": p.path, "parent": f.path})));
    }
    if user_folder && !favorite && resp.drag_started() {
        resp.dnd_set_drag_payload(DragFolder { account: f.account.clone(), path: f.path.clone() });
    }
    let path = f.path.clone();
    let account = f.account.clone();
    let is_favorite = s.favorites().iter().any(|r| r.account == f.account && r.folder == f.path);
    resp.context_menu(|ui| {
        if let Some(o) = owner.as_deref().filter(|o| o.eq_ignore_ascii_case(&path)) {
            if ui.button(tl!("Close this mailbox")).clicked() {
                acts.push(Action::Run("account.closeMailbox", json!({"account": account, "email": o})));
                ui.close();
            }
            return;
        }
        if ui.button(tl!("Open")).clicked() {
            acts.push(Action::Run("folder.open", json!({"account": account, "folder": path})));
            ui.close();
        }
        if ui.button(tl!("Update folder")).clicked() {
            acts.push(Action::Run("folder.open", json!({"account": account, "folder": path})));
            acts.push(Action::Run("folder.sync", json!({})));
            ui.close();
        }
        if ui.button(tl!("Mark all as read")).clicked() {
            acts.push(Action::Run("folder.open", json!({"account": account, "folder": path})));
            acts.push(Action::Run("mail.markAllRead", json!({})));
            ui.close();
        }
        // Its mail, and its subfolders', left unread when shown in the reading pane (issue #203:
        // a shared mailbox, where unread mail is what nobody has dealt with yet). Off on a folder
        // above it, it's greyed: that folder's to change. Greyed too while the reading pane marks
        // nothing read (File › Options › Mail).
        let own = s.prefs.unread_folders.iter().any(|r| r.account == account && r.folder == path);
        let above = !own && s.unread_folder_of(&account, &path).is_some();
        let mut on = !own && !above;
        let r = ui.add_enabled(s.prefs.mark_read_on_open && !above, egui::Checkbox::new(&mut on, tl!("Mark as read in the reading pane")));
        let r = if above { r.on_disabled_hover_text(tl!("Turned off for a folder it's in")) } else { r };
        if r.changed() {
            acts.push(Action::Run("folder.markReadWhenShown", json!({"account": account, "folder": path, "on": on})));
            ui.close();
        }
        // Delete All, as Outlook's: Deleted Items and Junk are emptied for good, any other
        // folder's mail goes to Deleted Items.
        if f.selectable && !f.archive && ui.button(tl!("Delete all…")).clicked() {
            acts.push(Action::Dialog(Dialog::ConfirmEmpty {
                account: account.clone(),
                folder: path.clone(),
                name: crate::i18n::folder(f),
                for_good: matches!(f.look(), FolderRole::Trash | FolderRole::Junk),
                exchange: crate::dialogs::is_exchange(s, &account),
            }));
            ui.close();
        }
        // What the server keeps of the mail deleted for good, on Deleted Items.
        if f.selectable && f.look() == FolderRole::Trash {
            let blocked = crate::dialogs::recover_blocked(s, &account);
            let r = ui.add_enabled(blocked.is_none(), egui::Button::new(tl!("Recover deleted items…")));
            let r = match blocked {
                Some(why) => r.on_disabled_hover_text(why),
                None => r,
            };
            if r.clicked() {
                crate::dialogs::open_recovery(&account, acts);
                ui.close();
            }
        }
        if owner.is_none() && f.mailbox.is_none() && f.selectable {
            super::policy::policy_menu(ui, s, acts, super::policy::PolicyFor::Folder(&account, &path));
        }
        ui.separator();
        if !f.archive && ui.button(tl!("New folder…")).clicked() {
            acts.push(Action::Dialog(Dialog::new_folder(&account, Some(&path))));
            ui.close();
        }
        if user_folder {
            if ui.button(tl!("Rename folder…")).clicked() {
                acts.push(Action::Dialog(Dialog::rename_folder(f)));
                ui.close();
            }
            let refused = s.folder_copy_refused(&f.account);
            if ui.add_enabled(refused.is_none(), egui::Button::new(tl!("Copy folder…"))).clicked() {
                acts.push(Action::Dialog(Dialog::copy_folder(f)));
                ui.close();
            }
            if ui.button(tl!("Move folder…")).clicked() {
                acts.push(Action::Dialog(Dialog::move_folder(f)));
                ui.close();
            }
            if ui.button(RichText::new(tl!("Delete folder…")).color(t.danger)).clicked() {
                acts.push(Action::Dialog(Dialog::delete_folder(s, f)));
                ui.close();
            }
        }
        ui.separator();
        let label = tl!(if is_favorite { "Remove from Favorites" } else { "Show in Favorites" });
        if ui.button(label).clicked() {
            acts.push(Action::Run("folder.favorite", json!({"account": account, "folder": path, "on": !is_favorite})));
            ui.close();
        }
        ui.separator();
        if ui.button(tl!("Properties…")).clicked() {
            acts.push(Action::Dialog(Dialog::folder_properties(s, f)));
            ui.close();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Upstream issue #52: Drafts shows how many items it holds, between brackets, even read
    /// ones; the other folders keep their unread.
    #[test]
    fn drafts_counts_its_items_and_the_others_their_unread() {
        let drafts = Folder { role: FolderRole::Drafts, unread: 0, total: 3, ..Folder::default() };
        assert_eq!(folder_count(&drafts), Count::Items(3));
        assert_eq!(folder_count(&drafts).text(), "[3]");
        let inbox = Folder { role: FolderRole::Inbox, unread: 2, total: 40, ..Folder::default() };
        assert_eq!(folder_count(&inbox), Count::Unread(2));
        assert_eq!(folder_count(&inbox).text(), "2");
        let sent = Folder { role: FolderRole::Sent, unread: 1, total: 9, ..Folder::default() };
        assert_eq!(folder_count(&sent).shown(), 0);
    }
}
