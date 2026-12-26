// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks' Folder tab: a task list made in an account, one of the account's other lists renamed
//! or deleted (always asked first), the list shown chosen, someone else's tasks opened, and who
//! may see or change a list. Each greyed, with why, where it can't be done.

use quatrelle_engine::TaskList;

use super::*;

/// Folder: New, Actions (rename, delete), Task lists (the one shown), Share (another's tasks).
pub(crate) fn folder(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let accounts: Vec<&quatrelle_engine::AccountState> = s.accounts.iter().collect();
    let makes: Vec<&quatrelle_engine::AccountState> = accounts.iter().copied().filter(|a| s.task_list_create_refused(&a.config.id).is_ok()).collect();
    let r = widgets::big_button(ui, Icon::Tasks, "New task list", &t, !makes.is_empty());
    let r = match accounts.first().map(|a| s.task_list_create_refused(&a.config.id)) {
        Some(Err(why)) if makes.is_empty() => r.on_disabled_hover_text(tl!(why.reason())),
        None => r.on_disabled_hover_text(tl!(quatrelle_engine::TaskListRefusal::NoAccount.reason())),
        _ => r,
    };
    match makes.as_slice() {
        [one] => {
            if r.clicked() {
                acts.push(Action::Dialog(Dialog::new_task_list(&one.config.id)));
            }
        }
        several => {
            egui::Popup::menu(&r).show(|ui| {
                for a in several {
                    if ui.button(a.config.email.as_str()).clicked() {
                        acts.push(Action::Dialog(Dialog::new_task_list(&a.config.id)));
                        ui.close();
                    }
                }
            });
        }
    }
    groups.end(ui, &t, "New");
    let lists = s.task_lists();
    let own: Vec<&TaskList> = lists.iter().filter(|l| s.task_list_change(&l.id).is_ok()).collect();
    let why = tl!("Only the lists you made: not an account's own, the To-Do List, the online archive's or a shared mailbox's");
    list_menu(s, &t, ui, Icon::Rename, "Rename task list", &own, why, acts, |_, l| Dialog::rename_task_list(l));
    list_menu(s, &t, ui, Icon::Delete, "Delete task list", &own, why, acts, Dialog::delete_task_list);
    groups.end(ui, &t, "Actions");
    shown_list(s, st, ui);
    groups.end(ui, &t, "Task lists");
    // Someone else's Tasks, read-only, from an Exchange account; and who may see or change a list.
    let can = s.accounts.iter().any(|a| a.config.ews.is_some() && a.config.graph.is_none() && !a.is_local());
    let r = widgets::big_button(ui, Icon::SharedMailbox, "Open shared tasks", &t, can);
    let r = if can { r } else { r.on_disabled_hover_text(tl!("Someone else's tasks open from an Exchange account")) };
    if r.clicked() {
        acts.push(Action::Dialog(Dialog::open_shared(crate::dialogs::OpenWhat::Tasks)));
    }
    let (items, why) = permission_lists(s);
    sharing::button(ui, &t, Icon::Lock, "Task list permissions", &items, why, false, false, acts);
    groups.last(ui, &t, "Share");
}

/// The account's own task lists on a server that shares them (Exchange: its Tasks, and the other
/// lists there; a CalDAV server) whose permissions can be read now, and why none can when that's so.
fn permission_lists(s: &Session) -> (Vec<sharing::Offered>, Option<&'static str>) {
    let candidates = s.task_lists().into_iter().filter_map(|l| {
        let account = l.account.clone()?;
        let id = match &l.list {
            None if l.id == account => String::new(),
            Some(id) if id.starts_with("ews:tasks:") || quatrelle_engine::model::pim::is_dav_task_list(id) => id.clone(),
            _ => return None,
        };
        let name = crate::tasks::list_label(s, &l);
        Some(sharing::Offered { account, folder: quatrelle_engine::model::job::PermissionFolder::Tasks { id }, name })
    });
    sharing::offered(s, candidates.collect())
}

/// A large button whose menu lists `lists` by name, a click opening `dialog` for the one picked;
/// greyed when there's none (`why` then said).
#[allow(clippy::too_many_arguments)]
fn list_menu(
    s: &Session,
    t: &theme::Tokens,
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    lists: &[&TaskList],
    why: &str,
    acts: &mut Vec<Action>,
    dialog: impl Fn(&Session, &TaskList) -> Dialog,
) {
    let r = widgets::big_button(ui, icon, label, t, !lists.is_empty());
    let r = if lists.is_empty() { r.on_disabled_hover_text(why) } else { r };
    egui::Popup::menu(&r).show(|ui| {
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for l in lists {
                if ui.button(crate::tasks::list_label(s, l)).clicked() {
                    acts.push(Action::Dialog(dialog(s, l)));
                    ui.close();
                }
            }
        });
    });
}

/// The list shown, as a click in the side pane chooses it (My Tasks).
fn shown_list(s: &Session, st: &mut UiState, ui: &mut Ui) {
    let t = st.tokens;
    let lists = s.task_lists();
    let r = widgets::big_button(ui, Icon::ListBullet, "Task list", &t, lists.len() > 1);
    egui::Popup::menu(&r).show(|ui| {
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            let chosen = st.tasks.list_shown().to_string();
            for list in &lists {
                if ui.radio(list.id == chosen, crate::tasks::list_label(s, list)).clicked() {
                    st.tasks.show_list(&list.id);
                    ui.close();
                }
            }
        });
    });
}
