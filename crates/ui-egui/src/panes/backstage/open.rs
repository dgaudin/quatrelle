// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Open & Export — data files, contacts, and the rules as a file.

use super::*;

/// Open & Export: data files, contacts, and the rules as a file.
pub(super) fn open(s: &Session, st: &UiState, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    heading(ui, t, "Open & Export");
    ui.set_max_width(ui.available_width().min(760.0));
    let r = tile(
        ui,
        t,
        Icon::Folder,
        "Open data file",
        "Open a data file",
        "Bring in an Outlook data file (.pst) or a Quatrelle one (.quatrelle). It opens as a mailbox of its own, with its folders, kept on this computer.",
        |ui| {
            let files: Vec<&str> = s.accounts.iter().filter(|a| a.is_data_file()).map(|a| a.config.email.as_str()).collect();
            if !files.is_empty() {
                ui.label(RichText::new(tf!("Open now: {files}", files = files.join(", "))).color(t.faint).small());
            }
        },
    );
    if r.clicked() {
        acts.push(Action::OpenDataFile);
    }
    // Only where Quatrelle keeps its mail in data files (not the sample mailbox's cache).
    if s.store.as_ref().is_some_and(|st| st.data_files_dir().is_some()) {
        let r = tile(
            ui,
            t,
            Icon::Storage,
            "Make a data file",
            "New data file…",
            "An empty data file on this computer: a mailbox of its own, with no server. Mail you move or copy into it is kept here, off the server.",
            |_ui| {},
        );
        if r.clicked() {
            acts.push(Action::NewDataFile);
        }
    }
    // Outlook's Other User's Folder: another mailbox opened in an Exchange account (a shared
    // one, or someone's who made this account a delegate), its calendar beside it.
    let exchange: Vec<&AccountState> = s.accounts.iter().filter(|a| a.config.graph.is_some() || a.config.ews.is_some()).collect();
    if let Some(first) = exchange.first() {
        let into = s
            .current_account()
            .filter(|a| a.config.graph.is_some() || a.config.ews.is_some())
            .map_or_else(|| first.config.id.clone(), |a| a.config.id.clone());
        let r = tile(
            ui,
            t,
            Icon::People,
            "Other user's folder",
            "Open another mailbox",
            "A shared mailbox, or someone's who made you a delegate: its folders open under this account, as far as Exchange lets you in.",
            |ui| {
                let open: Vec<&str> = exchange.iter().flat_map(|a| a.config.shared_mailboxes.iter().map(String::as_str)).collect();
                if !open.is_empty() {
                    ui.label(RichText::new(tf!("Open now: {files}", files = open.join(", "))).color(t.faint).small());
                }
            },
        );
        if r.clicked() {
            acts.push(Action::Dialog(Dialog::OpenSharedMailbox {
                with: crate::dialogs::OpenWith::of(into, false),
                email: String::new(),
                calendar: true,
                error: None,
            }));
        }
    }
    let current = s.current_account().map(|a| a.config.id.clone());
    let r = tile(
        ui,
        t,
        Icon::Outbox,
        "Export",
        "Export to Outlook data file",
        "Write an account's mail, with its folders, to an Outlook data file (.pst) that Outlook and other mail apps can open. Mail that was never downloaded is left out.",
        |ui| {
            ui.label(RichText::new(tl!("Its contacts, calendar, notes and tasks go inside it too.")).color(t.faint).small());
            ui.horizontal_wrapped(|ui| {
                for a in &s.accounts {
                    if ui.button(RichText::new(&a.config.email).small()).clicked() {
                        acts.push(Action::ExportDataFile(a.config.id.clone()));
                    }
                }
            });
        },
    );
    if r.clicked()
        && let Some(id) = current.clone()
    {
        acts.push(Action::ExportDataFile(id));
    }
    // A .pst already there, added to: picked the Open way, as Save as would ask to replace it
    // though nothing in it is replaced.
    let r = tile(
        ui,
        t,
        Icon::Plus,
        "Add to file",
        "Add to an Outlook data file",
        "Add an account's mail, with its folders, to an Outlook data file (.pst) already there. What the file has stays, and a message it already has isn't written twice.",
        |ui| {
            ui.horizontal_wrapped(|ui| {
                for a in &s.accounts {
                    if ui.button(RichText::new(&a.config.email).small()).clicked() {
                        acts.push(Action::AddToDataFile(a.config.id.clone()));
                    }
                }
            });
        },
    );
    if r.clicked()
        && let Some(id) = current
    {
        acts.push(Action::AddToDataFile(id));
    }
    // Contacts in a file: the same confirmation as for one opened with Quatrelle; an export says how
    // many it has, and what keeps it from being everyone, before it's clicked.
    let scope = crate::ContactsScope::of_file_page(s, st);
    let people = crate::panes::people::shown_in(s, &scope.query, &scope.book).len();
    let about = "Bring in contacts from Outlook, Google Contacts or Thunderbird (CSV), or contact cards (.vcf). Yours go out as CSV for the same programs, or as one .vcf file that keeps everything they have.";
    tile(ui, t, Icon::People, "Contacts", "Contacts", about, |ui| {
        let count = tf!("Contacts to export: {n}.", n = people);
        let said: Vec<String> = std::iter::once(count).chain(scope.said(s)).collect();
        ui.label(RichText::new(said.join(" ")).color(t.faint).small());
        ui.horizontal_wrapped(|ui| {
            if ui.button(RichText::new(tl!("Import contacts")).small()).clicked() {
                acts.push(Action::ImportContacts);
            }
            if ui.add_enabled(people > 0, egui::Button::new(RichText::new(tl!("Export contacts (CSV)")).small())).clicked() {
                acts.push(Action::ExportContactsCsv(scope.clone()));
            }
            if ui.add_enabled(people > 0, egui::Button::new(RichText::new(tl!("Export contacts (.vcf)")).small())).clicked() {
                acts.push(Action::ExportContactsVcf(scope.clone()));
            }
        });
    });
    // Rules to a file and back, as Outlook's Import and Export Rules (the shared version's card,
    // drawn as the fork's tile).
    tile(
        ui,
        t,
        Icon::Inbox,
        "Rules",
        "Rules as a file",
        "Save your rules in a file, to keep them or to use them on another computer, and add the ones from a file saved by Quatrelle. A rule for an account this computer doesn't have comes in turned off.",
        |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!s.rules.is_empty(), egui::Button::new(RichText::new(tl!("Export…")).small())).clicked() {
                    acts.push(Action::ExportRules);
                }
                if ui.button(RichText::new(tl!("Import…")).small()).clicked() {
                    acts.push(Action::ImportRules);
                }
            });
        },
    );
}
