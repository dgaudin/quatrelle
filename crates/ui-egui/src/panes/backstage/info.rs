// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Info — the account's settings, its automatic replies, the space it uses and
//! its rules.

use super::sections::Section;
use super::*;
use quatrelle_engine::model::job::{ServerTls, SharedRefusal};

/// The sections of Info: those of the account shown (a data file has no S/MIME or OpenPGP to set,
/// nor, with the archived mail, a Nextcloud server; the web app signs in to none).
pub(super) fn sections(s: &Session, b: &Backstage) -> Vec<Section> {
    let Some(a) = shown(s, b) else { return Vec::new() };
    let mut out = vec![
        Section { id: "account", title: tl!("Account"), icon: None },
        Section { id: "replies", title: tl!("Automatic replies"), icon: None },
        Section { id: "mailbox", title: tl!("Mailbox"), icon: None },
        Section { id: "rules", title: tl!("Rules"), icon: None },
    ];
    if !a.is_data_file() {
        out.push(Section { id: "security", title: tl!("Security"), icon: None });
    }
    if nextcloud_here(a) {
        out.push(Section { id: "nextcloud", title: tl!("Nextcloud"), icon: None });
    }
    out
}

/// Whether the account has a Nextcloud section: one with a calendar of its own, in the desktop app.
fn nextcloud_here(a: &AccountState) -> bool {
    !cfg!(target_arch = "wasm32") && !a.is_data_file() && a.config.role != Some(quatrelle_engine::model::AccountRole::Archives)
}

/// The account Info shows: the one picked, else the first.
fn shown<'a>(s: &'a Session, b: &Backstage) -> Option<&'a AccountState> {
    b.account.as_deref().and_then(|id| s.account(id)).or_else(|| s.accounts.first())
}

/// The page: the account picker, which holds for every section, and the cards of the section `at`.
/// `has_files`: files can be saved and opened here; `agents`: what AI agents asked lately.
pub(super) fn info(
    s: &Session,
    t: &Tokens,
    (has_files, agents): (bool, &crate::app::Agents),
    ui: &mut Ui,
    b: &mut Backstage,
    at: &str,
    acts: &mut Vec<Action>,
) {
    heading(ui, t, "Account information");
    ui.set_max_width(ui.available_width().min(760.0));
    let Some(a) = shown(s, b) else {
        ui.label(RichText::new(tl!("Add an email account")).color(t.dim));
        if ui.button(tl!("Add account…")).clicked() {
            acts.push(Action::Dialog(Dialog::add_account()));
        }
        return;
    };
    let id = a.config.id.clone();
    // The account picker.
    ui.horizontal(|ui| {
        let current = picker_line(a);
        egui::ComboBox::from_id_salt("backstage-account").width(420.0).selected_text(current).show_ui(ui, |ui| {
            for x in &s.accounts {
                if ui.selectable_label(x.config.id == id, picker_line(x)).clicked() {
                    b.account = Some(x.config.id.clone());
                }
            }
        });
        if widgets::pill_button(ui, Icon::Plus, "Add account…", t).clicked() {
            acts.push(Action::Dialog(Dialog::add_account()));
        }
    });
    ui.add_space(16.0);
    if !a.is_local() && b.asked.insert(id.clone()) {
        acts.push(Action::Run("account.vacation", json!({"account": id})));
    }

    match at {
        "replies" => replies(t, ui, a, &s.clock, acts),
        "mailbox" => mailbox(s, t, has_files, ui, b, a, acts),
        "rules" => rules(s, t, ui, a, acts),
        // S/MIME and OpenPGP, for accounts that send mail.
        "security" if !a.is_data_file() => {
            super::security::security(s, t, ui, a, acts);
            super::pgp::pgp(s, t, ui, a, acts);
        }
        "nextcloud" if nextcloud_here(a) => super::nextcloud::nextcloud(s, t, ui, a, acts),
        _ => account(s, t, ui, a, acts),
    }

    // What AI agents asked lately, whichever account (upstream #255).
    super::options::agents_log(s, t, agents, ui);
}

/// An account in the picker: its own name when it has one, its address and its kind.
fn picker_line(a: &AccountState) -> String {
    match a.own_name() {
        Some(name) => format!("{name}   ·   {}   ·   {}", a.config.email, tl!(kind(a))),
        None => format!("{}   ·   {}", a.config.email, tl!(kind(a))),
    }
}

/// Account settings: where it connects, and every change to it, each with its own button.
fn account(s: &Session, t: &Tokens, ui: &mut Ui, a: &AccountState, acts: &mut Vec<Action>) {
    let id = a.config.id.clone();
    let archives = a.config.role == Some(quatrelle_engine::model::AccountRole::Archives);
    let servers = if archives {
        tl!("Archived mail, kept on this computer only").to_string()
    } else if a.is_data_file() {
        tl!("Opened from an Outlook data file, kept on this computer only").to_string()
    } else if a.is_local() {
        tl!("Sample mailbox, kept on this computer only").to_string()
    } else if let Some(u) = &a.config.graph {
        tf!("Server: {url} (Microsoft Graph)", url = u)
    } else if let Some(u) = &a.config.jmap {
        tf!("Server: {url} (JMAP)", url = u)
    } else if let Some(u) = &a.config.ews {
        tf!("Server: {url} (EWS)", url = u)
    } else if let Some(p) = &a.config.pop {
        tf!(
            "Servers: {pop} (POP {pop_port}), {smtp} (SMTP {smtp_port})",
            pop = p.host,
            pop_port = p.port,
            smtp = a.config.smtp.host,
            smtp_port = a.config.smtp.port
        )
    } else {
        tf!(
            "Servers: {imap} (IMAP {imap_port}), {smtp} (SMTP {smtp_port})",
            imap = a.config.imap.host,
            imap_port = a.config.imap.port,
            smtp = a.config.smtp.host,
            smtp_port = a.config.smtp.port
        )
    };
    card(ui, t, tl!("Account settings"), Some(tl!("Change this account's name, servers and sign-in, or its signature.")), |ui| {
        setting_row(ui, t, true, name(t, &a.config.email), Some(note(t, &servers)), |ui| {
            // One that signs in with this computer's session has no password to change.
            if !a.is_local()
                && !a.config.signs_in_with_session()
                && ui.button(tl!(if a.config.oauth.is_some() { "Sign in again…" } else { "Password…" })).clicked()
            {
                acts.push(Action::SignInAgain(id.clone()));
            }
            if !a.is_local() && a.config.graph.is_none() && ui.button(tl!("Server settings…")).clicked() {
                acts.push(Action::Dialog(Dialog::edit_account(&a.config)));
            }
        });
        if a.config.id != quatrelle_engine::SYNC_ISSUES {
            let called = match a.own_name() {
                Some(n) => tf!("The folder pane shows it as {name}.", name = n),
                None => tl!("The folder pane shows its address.").to_string(),
            };
            setting_row(ui, t, false, name(t, tl!("Account name")), Some(note(t, &called)), |ui| {
                if ui.button(tl!("Rename…")).clicked() {
                    acts.push(Action::Dialog(Dialog::rename_account(&a.config)));
                }
            });
        }
        if !a.connections.is_empty() {
            connections(t, ui, &a.connections);
        }
        setting_row(ui, t, false, name(t, tl!("Signature")), None, |ui| {
            if ui.button(tl!("Signatures…")).clicked() {
                acts.push(Action::EditSignature { account: id.clone(), insert: false });
            }
        });
        // Exchange and Microsoft 365: the other mailboxes it opens.
        if !a.is_local() && (a.config.ews.is_some() || a.config.graph.is_some()) {
            shared_mailboxes(t, ui, a, acts);
            delegates(s, t, ui, a, acts);
        }
        // IMAP only: the other kinds of account have no Archive folder to leave for this computer.
        if s.is_imap(&id) {
            let about = tl!(
                "Archive and Backspace file the mail into the Archives account on this computer, and delete it on the server only once the copy here has been checked."
            );
            setting_row(ui, t, false, name(t, tl!("Archive")), Some(note(t, about)), |ui| {
                let mut on = a.config.archive_local;
                if ui.checkbox(&mut on, tl!("Archive on this computer")).changed() {
                    acts.push(Action::Run("archive.settings", json!({"account": id, "local": on})));
                }
            });
            // By age: off by default; the bar asks before anything goes.
            setting_row(ui, t, false, name(t, tl!("Archive by age")), None, |ui| {
                let months = a.config.archive_after_months;
                let mut on = months.is_some();
                let shown = months.unwrap_or(12);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, tl!("Archive mail older than")).changed() {
                        acts.push(Action::Run("archive.settings", json!({"account": id, "afterMonths": if on { Some(shown) } else { None }})));
                    }
                    let mut choices = vec![1u32, 2, 3, 6, 9, 12, 18, 24, 36, 48, 60, 120];
                    if !choices.contains(&shown) {
                        choices.push(shown);
                        choices.sort_unstable();
                    }
                    ui.add_enabled_ui(on, |ui| {
                        egui::ComboBox::from_id_salt(("archive-months", id.as_str())).width(56.0).selected_text(shown.to_string()).show_ui(
                            ui,
                            |ui| {
                                for m in choices {
                                    if ui.selectable_label(m == shown, m.to_string()).clicked() && m != shown {
                                        acts.push(Action::Run("archive.settings", json!({"account": id, "afterMonths": m})));
                                    }
                                }
                            },
                        );
                    });
                    ui.label(tl!("months"));
                });
            });
        }
        setting_row(ui, t, false, name(t, tl!("Remove account")), None, |ui| {
            if ui.button(RichText::new(tl!("Remove account…")).color(t.danger)).clicked() {
                acts.push(Action::Dialog(Dialog::RemoveAccount { account: id.clone(), email: a.config.email.clone() }));
            }
        });
    });
}

/// Who acts for the user in this mailbox (Outlook's Delegate Access): on Exchange, read and changed
/// from here; for a Microsoft 365 account, why not, and where in Outlook.
fn delegates(s: &Session, t: &Tokens, ui: &mut Ui, a: &AccountState, acts: &mut Vec<Action>) {
    let id = &a.config.id;
    let refused = s.delegates_refused(id);
    let about = match refused {
        Some(why) if a.config.graph.is_some() => crate::i18n::error(why),
        _ => tl!("People who read, write and answer for you in this mailbox, such as an assistant").to_string(),
    };
    setting_row(ui, t, false, name(t, tl!("Delegates")), Some(note(t, &about)), |ui| {
        if a.config.graph.is_some() {
            return;
        }
        let manage = ui.add_enabled(refused.is_none(), egui::Button::new(tl!("Manage delegates…")));
        let manage = match refused {
            Some(why) => manage.on_disabled_hover_text(crate::i18n::error(why)),
            None => manage,
        };
        if manage.clicked() {
            crate::dialogs::open_delegates(id, acts);
        }
    });
}

/// The shared mailboxes added to an Exchange or Microsoft 365 account, as Outlook's list of
/// mailboxes to open besides the account's own: one more opened from here, each one closed
/// from its row (one that couldn't be opened has no folder to close it from), and why one
/// couldn't be opened, in Quatrelle's words (the server's go to the log only).
fn shared_mailboxes(t: &Tokens, ui: &mut Ui, a: &AccountState, acts: &mut Vec<Action>) {
    let id = a.config.id.clone();
    let about = tl!("Other mailboxes this account opens, such as a team's");
    setting_row(ui, t, false, name(t, tl!("Shared mailboxes")), Some(note(t, about)), |ui| {
        if ui.button(tl!("Open another mailbox…")).clicked() {
            acts.push(Action::Dialog(Dialog::OpenSharedMailbox {
                with: crate::dialogs::OpenWith::of(&id, true),
                email: String::new(),
                calendar: true,
                error: None,
            }));
        }
    });
    for address in &a.config.shared_mailboxes {
        let refused = a.shared_refused.iter().find(|(who, _)| who.eq_ignore_ascii_case(address)).map(|(_, why)| *why);
        let why = refused.map(|why| RichText::new(tf!("Couldn't be opened: {reason}", reason = refusal(why))).color(t.warn).size(12.0));
        setting_row(ui, t, false, name(t, address), why, |ui| {
            if ui.button(RichText::new(tl!("Close this mailbox")).color(t.danger)).clicked() {
                acts.push(Action::Run("account.closeMailbox", json!({"account": id, "email": address})));
            }
            if refused == Some(SharedRefusal::ToApprove) && ui.button(tl!("Sign in again…")).clicked() {
                acts.push(Action::SignInAgain(id.clone()));
            }
        });
    }
}

/// What the connections to the account's servers showed of their encryption since Quatrelle
/// started, a line each, in neutral words: their key exchange, protected against future
/// decryption or classic; under it, what an authority on P-256 in the chain means. Nothing for a
/// server not joined yet.
fn connections(t: &Tokens, ui: &mut Ui, servers: &[ServerTls]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, t.border.gamma_multiply(0.6));
    ui.add_space(7.0);
    ui.label(name(t, tl!("Connections since Quatrelle started")));
    for c in servers {
        ui.add(egui::Label::new(note(t, &connection(c))).wrap());
        if c.p256_authority {
            let about = tl!(
                "An authority in this server's certificate chain has an ECDSA P-256 key. Chrome will stop trusting such authorities on 15 March 2027; Quatrelle still accepts them. The server's administrator can take a certificate from an authority with a P-384 or RSA key."
            );
            ui.add(egui::Label::new(note(t, about)).wrap());
        }
    }
    ui.add_space(7.0);
}

/// A server's line in [`connections`]: its name as the account has it, never its certificate's.
fn connection(c: &ServerTls) -> String {
    let (server, protocol) = (c.host.as_str(), c.role.protocol());
    if c.post_quantum {
        tf!(
            "{server} ({protocol}): connection protected against future decryption ({exchange} key exchange)",
            server = server,
            protocol = protocol,
            exchange = c.exchange
        )
    } else if c.exchange.is_empty() {
        tf!("{server} ({protocol}): classic key exchange", server = server, protocol = protocol)
    } else {
        tf!("{server} ({protocol}): classic key exchange ({exchange})", server = server, protocol = protocol, exchange = c.exchange)
    }
}

/// Why a shared mailbox couldn't be opened, in Quatrelle's words.
fn refusal(why: SharedRefusal) -> &'static str {
    match why {
        SharedRefusal::NoAccess => tl!("this account has no Full Access to it; whoever manages the mailbox can grant it"),
        SharedRefusal::ToApprove => tl!("Microsoft's sign-in hasn't yet allowed opening other people's mailboxes; sign in again to allow it"),
        SharedRefusal::NotFound => tl!("the server knows no mailbox at this address; check how it's written"),
        SharedRefusal::Unknown => tl!("the server didn't open it; it's tried again at each sync"),
    }
}

/// Automatic replies: on or off, and a button to change them where the server has them.
fn replies(t: &Tokens, ui: &mut Ui, a: &AccountState, clock: &quatrelle_engine::model::dates::Clock, acts: &mut Vec<Action>) {
    let id = a.config.id.clone();
    let archives = a.config.role == Some(quatrelle_engine::model::AccountRole::Archives);
    let (color, status) = match &a.vacation {
        _ if archives => (t.faint, tl!("Not available: archived mail has no server.").to_string()),
        _ if a.is_data_file() => (t.faint, tl!("Not available: a data file has no server.").to_string()),
        _ if a.is_local() => (t.faint, tl!("Not available: the sample mailbox has no server.").to_string()),
        VacationState::Unknown | VacationState::Loading => (t.faint, tl!("Checking with the server…").to_string()),
        // Another program's filters on the server (issue #243): their replies, or theirs running
        // in place of Quatrelle's.
        VacationState::Loaded(v) if v.enabled && v.sent_by.is_some() => {
            (t.ok, tf!("On, sent by your other filters on the server (“{name}”)", name = v.sent_by.as_deref().unwrap_or_default()))
        }
        VacationState::Loaded(v) if v.instead.is_some() => {
            (t.warn, tf!("Off: another program's filters (“{name}”) run in place of Quatrelle's", name = v.instead.as_deref().unwrap_or_default()))
        }
        VacationState::Loaded(v) if v.enabled && v.also.is_some() => (
            t.warn,
            tf!(
                "On, and your other filters on the server (“{name}”) send one too: turn one of them off",
                name = v.also.as_deref().unwrap_or_default()
            ),
        ),
        // Past their last moment (issue #330): the server sends no more, though they're still on.
        VacationState::Loaded(v) if v.enabled && crate::dialogs::replies_ended(v, clock) => {
            (t.dim, tf!("Ended {when}", when = crate::dialogs::shown_when(v, clock).1.unwrap_or_default()))
        }
        VacationState::Loaded(v) if v.enabled => (
            t.ok,
            // Their moments in this computer's zone, as the dialog shows them (issue #330).
            match crate::dialogs::shown_when(v, clock) {
                (Some(f), Some(u)) => tf!("On from {from} until {until}", from = f, until = u),
                (Some(f), None) => tf!("On from {from}", from = f),
                (None, Some(u)) => tf!("On until {until}", until = u),
                (None, None) => tl!("On").to_string(),
            },
        ),
        VacationState::Loaded(_) => (t.dim, tl!("Off").to_string()),
        VacationState::Failed(e) => (t.warn, tf!("Not available: {error}", error = tl!(e))),
    };
    let can_change = !a.is_local() && !matches!(a.vacation, VacationState::Failed(_));
    card(
        ui,
        t,
        tl!("Automatic replies"),
        Some(tl!("Tell people you're away: each sender gets one reply while they're on, even when this computer is off.")),
        |ui| {
            setting_row(ui, t, true, RichText::new(&status).color(color), None, |ui| {
                if ui.add_enabled(can_change, egui::Button::new(tl!("Change…"))).clicked() {
                    let current = match &a.vacation {
                        VacationState::Loaded(v) => (**v).clone(),
                        _ => Default::default(),
                    };
                    // Exchange keeps one reply for inside the organisation and one for outside.
                    let exchange = a.config.ews.is_some() || a.config.graph.is_some();
                    // Exchange and JMAP keep the replies formatted (every server keeps their moments).
                    let rich = exchange || a.config.jmap.is_some();
                    let mut d = Dialog::vacation(&id, &current, exchange, rich, clock);
                    // IMAP: Quatrelle's own Sieve script sends them.
                    if let Dialog::Vacation(f) = &mut d {
                        f.sieve = !exchange && a.config.jmap.is_none() && a.config.pop.is_none();
                    }
                    acts.push(Action::Dialog(d));
                }
                if matches!(a.vacation, VacationState::Loading) {
                    ui.spinner();
                }
            });
        },
    );
}

/// Mailbox: space used on the server and here, where the data file is, compacting it, emptying.
fn mailbox(s: &Session, t: &Tokens, has_files: bool, ui: &mut Ui, b: &mut Backstage, a: &AccountState, acts: &mut Vec<Action>) {
    let id = a.config.id.clone();
    // Its size is looked at again once it's been compacted.
    if s.compacting.as_deref() == Some(id.as_str()) {
        b.cached.remove(&id);
    }
    let cached = *b.cached.entry(id.clone()).or_insert_with(|| s.cache_size(&id));
    let size = |n: u64| widgets::human_size(usize::try_from(n).unwrap_or(usize::MAX));
    card(ui, t, tl!("Mailbox settings"), Some(tl!("See how much space your mail takes, and empty Deleted Items and Junk Email.")), |ui| {
        let mut first = true;
        if !a.is_local() {
            let (line, frac) = match a.quota {
                Some((used, limit)) if limit > 0 => (
                    tf!("{free} free of {total}", free = size(limit.saturating_sub(used)), total = size(limit)),
                    Some((used as f32 / limit as f32).clamp(0.0, 1.0)),
                ),
                Some((used, _)) => (tf!("{used} used on the server", used = size(used)), None),
                None => (tl!("The server doesn't say how much space is used.").to_string(), None),
            };
            setting_row(ui, t, true, name(t, tl!("On the server")), Some(note(t, &line)), |ui| {
                if ui.button(tl!("Folder Size…")).on_hover_text(tl!("How much space each folder takes, here and on the server")).clicked() {
                    acts.push(Action::Run("account.folderSizes", json!({"account": id})));
                    acts.push(Action::Dialog(Dialog::folder_size(s, &id)));
                }
                if let Some(frac) = frac {
                    widgets::meter(ui, t, frac, 200.0);
                }
            });
            first = false;
        }
        // Where, as Outlook shows a data file's place; and a copy as one.
        let online = a.config.keeps_online();
        let file = if has_files && !online { s.store.as_ref().map(|store| store.account_path(&id)) } else { None };
        let mut here = match &file {
            _ if online => tl!("Online only: none of this account's mail is kept on this computer.").to_string(),
            Some(f) => format!("{}\n{}", tf!("Kept on this computer: {size}", size = size(cached)), f.display()),
            None => tf!("Kept on this computer: {size}", size = size(cached)),
        };
        if let Some(c) = s.compacted.as_ref().filter(|c| c.account == id) {
            here.push('\n');
            here.push_str(&tf!("Compacted from {before} to {after}", before = size(c.before), after = size(c.after)));
            if c.recompressed > 0 {
                here.push_str(", ");
                here.push_str(&tf!("{saved} of it from attachments made smaller", saved = size(c.recompressed)));
            }
        }
        // Compact Now's first step, which leaves the window free: how far it has come.
        let recompressing = match s.compact_phase {
            quatrelle_engine::CompactPhase::Recompressing { done, total } if s.compacting.as_deref() == Some(id.as_str()) => {
                Some(if total == 0 { 1.0 } else { done as f32 / total as f32 })
            }
            _ => None,
        };
        if let Some(frac) = recompressing {
            here.push('\n');
            here.push_str(&tf!(
                "Making attachments kept here smaller: {percent}% (you can keep working meanwhile)",
                percent = (frac * 100.0).floor() as u32
            ));
        }
        setting_row(ui, t, first, name(t, tl!("On this computer")), Some(note(t, &here)), |ui| {
            // An account without a server has the button here.
            if first && !online && ui.button(tl!("Folder Size…")).on_hover_text(tl!("How much space each folder takes on this computer")).clicked()
            {
                acts.push(Action::Run("account.folderSizes", json!({"account": id})));
                acts.push(Action::Dialog(Dialog::folder_size(s, &id)));
            }
            if let Some(frac) = recompressing {
                widgets::meter(ui, t, frac, 200.0);
                // The next frame shows how far it has come.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
            if let Some(file) = &file {
                let busy = s.compacting.is_some();
                if ui
                    .add_enabled(!busy, egui::Button::new(tl!("Compact Now")))
                    .on_hover_text(tl!("Give the space freed inside the data file back to the disk"))
                    .clicked()
                {
                    acts.push(Action::Run("account.compact", json!({"account": id})));
                }
                if ui.button(tl!("Save as an Outlook data file…")).clicked() {
                    acts.push(Action::ExportDataFile(id.clone()));
                }
                // A .pst already there, opened rather than saved over: Save as would ask to
                // replace it, though the export only adds to it.
                if ui.button(tl!("Add to an Outlook data file…")).on_hover_text(tl!("Add an account's mail, with its folders, to an Outlook data file (.pst) already there. What the file has stays, and a message it already has isn't written twice.")).clicked() {
                    acts.push(Action::AddToDataFile(id.clone()));
                }
                if ui.button(tl!("Open folder")).clicked() {
                    // The folder the data file is in (or the account's own folder).
                    let dir = if file.is_dir() { file.clone() } else { file.parent().map_or_else(|| file.clone(), Path::to_path_buf) };
                    acts.push(Action::OpenFolder(dir));
                }
            }
        });
        setting_row(ui, t, false, name(t, tl!("Clean up")), None, |ui| {
            for (role, label) in [
                (quatrelle_engine::model::FolderRole::Junk, "Empty Junk Email…"),
                (quatrelle_engine::model::FolderRole::Trash, "Empty Deleted Items…"),
            ] {
                if let Some(f) = a.folder(role)
                    && ui.add_enabled(f.total > 0 || a.is_local(), egui::Button::new(tl!(label))).clicked()
                {
                    acts.push(Action::Dialog(Dialog::ConfirmEmpty {
                        account: id.clone(),
                        folder: f.path.clone(),
                        name: crate::i18n::folder(f),
                        for_good: true,
                        exchange: crate::dialogs::is_exchange(s, &id),
                    }));
                }
            }
        });
    });
}

/// The rules (issue #243: they were hard to find): Quatrelle's, each by name and whether it's
/// on, then those the account's server runs, and Manage rules.
fn rules(s: &Session, t: &Tokens, ui: &mut Ui, a: &AccountState, acts: &mut Vec<Action>) {
    let n = s.rules.len();
    card(ui, t, tl!("Rules"), Some(tl!("Sort new mail as it arrives: move it, flag it, categorize it.")), |ui| {
        let count = if n == 0 { tl!("No rules yet.").to_string() } else { tf!("Rules: {n}", n = n) };
        setting_row(ui, t, true, name(t, &count), None, |ui| {
            if ui.button(tl!("Manage rules")).clicked() {
                acts.push(Action::Dialog(Dialog::Rules));
            }
        });
        for r in s.rules.iter().take(SHOWN_RULES) {
            listed_rule(ui, t, &r.name, r.enabled);
        }
        if n > SHOWN_RULES {
            ui.label(RichText::new(tf!("and {n} more", n = n - SHOWN_RULES)).color(t.dim).small());
        }
        // What the account's server runs: Quatrelle's rules there, and those made elsewhere.
        let id = &a.config.id;
        if a.is_local() || s.server_kind(id).is_none() {
            return;
        }
        let ours: Vec<(&str, bool)> =
            s.rules.iter().filter(|r| r.server && r.account.as_deref() == Some(id.as_str())).map(|r| (r.name.as_str(), r.enabled)).collect();
        let theirs = s.foreign_rules.iter().filter(|r| r.account == *id).map(|r| (r.name.as_str(), r.enabled));
        let on_server: Vec<(&str, bool)> = ours.into_iter().chain(theirs).collect();
        let stopped = s.rules_not_running.contains(id);
        if on_server.is_empty() && !stopped {
            return;
        }
        ui.add_space(8.0);
        ui.label(RichText::new(tf!("On the server: {account}", account = a.config.email)).color(t.text).strong());
        if stopped {
            ui.add(
                egui::Label::new(
                    RichText::new(tl!(
                        "These rules aren't running: another program made its own filters the ones that run. Run them again here, with that program's."
                    ))
                    .color(t.warn)
                    .small(),
                )
                .wrap(),
            );
            if ui.button(tl!("Run my rules again")).clicked() {
                acts.push(Action::Run("rules.server.resume", json!({"account": id})));
            }
        }
        for (rule, on) in on_server.iter().take(SHOWN_RULES) {
            listed_rule(ui, t, rule, *on);
        }
        if on_server.len() > SHOWN_RULES {
            ui.label(RichText::new(tf!("and {n} more", n = on_server.len() - SHOWN_RULES)).color(t.dim).small());
        }
    });
}

/// The most rules named in a list here: Manage rules has them all.
const SHOWN_RULES: usize = 8;

/// A rule by name, and whether it's on.
fn listed_rule(ui: &mut Ui, t: &Tokens, rule: &str, on: bool) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(rule).color(if on { t.text } else { t.dim }));
        ui.label(RichText::new(tl!(if on { "On" } else { "Off" })).color(t.dim).small());
    });
}
