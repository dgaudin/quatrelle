// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: accounts (adding one, its settings, its password, removing it), and closing Quatrelle.

use super::people_field::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field, egui_id};
use super::*;
use crate::look::people_field::input_id;

mod adding;
mod checking;
mod editing;
mod forms;
pub(crate) mod kerberos;
mod session;
pub(crate) use kerberos::note_for_error;
pub(crate) use session::{session_note, session_status};
mod naming;
mod nextcloud;

use adding::add_account;
pub use checking::{Check, Field};
use editing::edit_account;
pub use forms::*;
pub use nextcloud::NextcloudSignIn;

/// Whether `site` is the site of the account's Nextcloud server `base` (its host is the site or
/// under it).
fn on_nextcloud(base: Option<&str>, site: &str) -> bool {
    let host = base.and_then(|b| b.split_once("://")).map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default());
    let host = host
        .and_then(|h| h.rsplit('@').next())
        .map(|h| h.rsplit_once(':').filter(|(_, p)| p.bytes().all(|c| c.is_ascii_digit())).map_or(h, |(h, _)| h));
    host.is_some_and(|h| {
        h.eq_ignore_ascii_case(site) || h.len() > site.len() && h.to_ascii_lowercase().ends_with(&format!(".{}", site.to_ascii_lowercase()))
    })
}

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::AddAccount(f) => add_account(ui, f, s, t, acts),
        Dialog::Password { account, email, password } => {
            ui.set_width(380.0);
            title(ui, t, "Sign in again");
            ui.label(RichText::new(tf!("Enter the password for {email}.", email = email)).color(t.dim));
            ui.add_space(8.0);
            let r = crate::look::secret_box::add(ui, egui::TextEdit::singleline(&mut *password.0).desired_width(f32::INFINITY), None);
            // The one thing to type: ready for it.
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            let (ok, cancel) = buttons(ui, t, "Sign in", !password.0.is_empty());
            if ok {
                acts.push(Action::Run("account.setPassword", json!({"account": account, "password": password.0.as_str()})));
                return false;
            }
            !cancel
        }
        Dialog::NextcloudPassword(f) => nextcloud::draw(ui, f, t, acts),
        Dialog::TrustDomain { account, site } => {
            ui.set_width(400.0);
            title(ui, t, "Allow another server?");
            // The account was removed (or the domain allowed some other way) while the question
            // waited: nothing to ask.
            let Some(a) = s.account(account).filter(|a| !a.config.trusted_domains.contains(site)) else { return false };
            // The account's own Nextcloud server asks for its sign-in token: said as such.
            let text = if on_nextcloud(a.config.nextcloud.as_deref(), site) {
                tf!(
                    "Use the sign-in of {account} on the Nextcloud server {domain}? That server could then reach your mail with it too.",
                    account = a.config.email,
                    domain = site
                )
            } else {
                tf!(
                    "The server proposes to set up {account} with {domain}. Your password or sign-in will be sent there. Allow it?",
                    account = a.config.email,
                    domain = site
                )
            };
            ui.add(egui::Label::new(RichText::new(text).color(t.dim)).wrap());
            ui.add_space(10.0);
            let (mut allow, mut refuse) = (false, false);
            // The safe answer is the default button: a sign-in goes to another server only by a
            // click on Allow.
            button_row(ui, |ui| {
                allow = ui.button(tl!("Allow")).clicked();
                refuse = widgets::primary_button(ui, tl!("Don't allow"), t, true).clicked();
            });
            refuse |= !allow && enter(ui);
            if allow {
                acts.push(Action::Run("account.trustDomain", json!({"account": account, "domain": site})));
            } else if refuse {
                acts.push(Action::Run("account.refuseDomain", json!({"account": account, "domain": site})));
            }
            !(allow || refuse)
        }
        Dialog::ImportChanged { account } => {
            ui.set_width(400.0);
            title(ui, t, "The file has changed");
            // The account was removed while the question waited: nothing to ask.
            if s.account(account).is_none() {
                return false;
            }
            ui.add(egui::Label::new(RichText::new(tl!("The file has changed since the import began. Bring in what is new?")).color(t.dim)).wrap());
            ui.add_space(10.0);
            let (mut yes, mut no) = (false, false);
            button_row(ui, |ui| {
                yes = widgets::primary_button(ui, tl!("Yes"), t, true).clicked() || enter(ui);
                no = ui.button(tl!("No")).clicked();
            });
            if yes {
                acts.push(Action::Run("account.resumeImport", json!({"account": account, "allowChanged": true})));
            }
            !(yes || no)
        }
        Dialog::RenameAccount { account, name, error } => naming::draw(ui, account, name, error, s, t, acts),
        Dialog::RemoveAccount { account, email } => {
            ui.set_width(380.0);
            title(ui, t, "Remove account?");
            // As Outlook removes one: its data file stays, to open again from Open & Export.
            let file = s.store.as_ref().and_then(|st| st.data_file(account)).filter(|f| f.exists());
            // A mailbox with no server (an opened data file) has nothing there to keep.
            let local = s.account(account).is_some_and(|a| a.is_local());
            let text = match file.as_ref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()) {
                Some(file) if local => tf!(
                    "{email} will be removed from Quatrelle. Its data file, {file}, stays in your Quatrelle Files folder: open it from File › Open & Export to see its mail again.",
                    email = email,
                    file = file
                ),
                Some(file) => tf!(
                    "{email} will be removed from Quatrelle. Its data file, {file}, stays in your Quatrelle Files folder: open it from File › Open & Export to see its mail again. Nothing is deleted on the server.",
                    email = email,
                    file = file
                ),
                None if local => tf!("{email} will be removed from Quatrelle.", email = email),
                None => tf!("{email} will be removed from Quatrelle. Nothing is deleted on the server.", email = email),
            };
            ui.add(egui::Label::new(RichText::new(text).color(t.dim)).wrap());
            let (ok, cancel) = danger_buttons(ui, t, "Remove", true);
            if ok {
                acts.push(Action::Run("account.remove", json!({"account": account})));
                return false;
            }
            !cancel
        }
        Dialog::MailboxClosed { account, email, error, sending } => {
            ui.set_width(440.0);
            title(ui, t, if *sending { "Mail can't be sent" } else { "The mailbox won't open" });
            ui.label(RichText::new(email.as_str()).strong());
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(tl!(error.as_str())).color(t.dim)).wrap());
            ui.add_space(8.0);
            let graph = if *sending {
                tl!(
                    "Microsoft Graph sends mail without SMTP, and brings the account's calendar and contacts too. The account starts again through it: its mail comes down from the server, and what's waiting in the Outbox is sent through it."
                )
            } else {
                tl!(
                    "Microsoft Graph reaches the mailbox without IMAP, and brings its calendar and contacts too. The account starts again through it: its mail comes down from the server."
                )
            };
            ui.add(egui::Label::new(RichText::new(graph).color(t.faint).small()).wrap());
            ui.add_space(4.0);
            // Signing in again doesn't help where sending is what's off.
            if !*sending && ui.link(RichText::new(tl!("Turned IMAP on, or picked another account in the browser? Sign in again")).small()).clicked() {
                acts.push(Action::Run("account.signIn", json!({"account": account})));
                return false;
            }
            let (ok, cancel) = danger_buttons(ui, t, "Use Microsoft Graph", true);
            if ok {
                acts.push(Action::Run("account.useGraph", json!({"account": account})));
                return false;
            }
            !cancel
        }
        Dialog::GraphCalendar { account, email } => {
            ui.set_width(440.0);
            title(ui, t, "Calendars and contacts");
            ui.label(RichText::new(email.as_str()).strong());
            ui.add_space(4.0);
            let graph = tl!(
                "Microsoft Graph reaches the mailbox without IMAP, and brings its calendar and contacts too. The account starts again through it: its mail comes down from the server."
            );
            ui.add(egui::Label::new(RichText::new(graph).color(t.dim)).wrap());
            ui.add_space(8.0);
            let (ok, cancel) = buttons(ui, t, "Use Microsoft Graph", true);
            if ok {
                acts.push(Action::Run("account.useGraph", json!({"account": account})));
                return false;
            }
            !cancel
        }
        Dialog::EditAccount(f) => edit_account(ui, f, s, t, acts),
        Dialog::OpenSharedMailbox { account, email, calendar, error } => {
            ui.set_width(440.0);
            title(ui, t, "Open another mailbox");
            ui.add(
                egui::Label::new(
                    RichText::new(tl!(
                        "A shared mailbox, or someone's who made you a delegate: its folders open under this account, as far as Exchange lets you in."
                    ))
                    .color(t.dim),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            // A contacts field of one entry: a name typed is checked as OK goes (`dialog_ok`).
            let field = dialog_field(0, "mailbox");
            let input = input_id(egui_id(field));
            people.draw(ui, t, field, Some(account.as_str()), accepts_of(field.name), "", "support@example.com", email, false, false, false, acts);
            if ui.memory(|m| m.focused().is_none()) {
                ui.memory_mut(|m| m.request_focus(input));
            }
            // Which person a name means, when several fit (OK waits for the answer).
            people.choice_dialog(ui.ctx(), t, s, DIALOG_WINDOWS, &["mailbox"], acts);
            ui.add_space(4.0);
            ui.checkbox(calendar, tl!("Open its calendar too"));
            if let Some(e) = error {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
            }
            let held = people.holding(DIALOG_WINDOWS);
            if held {
                ui.add_space(4.0);
                ui.label(RichText::new(tl!("Checking names…")).color(t.faint).small());
            }
            // An entry its place refuses still lets OK go: it stops there, saying why.
            let ready = !held && (!people.pieces(field).is_empty() || !people.typing(field).trim().is_empty());
            let (ok, cancel) = buttons(ui, t, "Open", ready);
            if ok {
                acts.push(Action::DialogOk);
            }
            !cancel
        }
        // Every other kind is shown by its own group (`body`).
        _ => true,
    }
}

/// Microsoft sign-in through an organisation's own app registration (a single-tenant one its
/// administrator approved, say), in place of the one built into this copy: its Application
/// (client) ID and tenant. Optional when one is built in (`built_in`); needed when none is.
fn microsoft_app(ui: &mut Ui, t: &Tokens, w: f32, client_id: &mut String, tenant: &mut String, built_in: bool) {
    ui.add_space(6.0);
    ui.label(RichText::new(tl!("Microsoft sign-in: your organisation's own app registration (optional)")).strong().small());
    let id_w = ((w - 6.0) * 0.62).max(120.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(tl!("Application (client) ID")).color(t.dim).small());
            let hint = if built_in { tl!("Built into this copy when left empty") } else { tl!("Needed: this copy of Quatrelle has none built in") };
            ui.add_sized([id_w, 26.0], egui::TextEdit::singleline(client_id).hint_text(hint));
        });
        ui.vertical(|ui| {
            ui.label(RichText::new(tl!("Tenant")).color(t.dim).small());
            ui.add_sized([(w - id_w - 6.0).max(80.0), 26.0], egui::TextEdit::singleline(tenant).hint_text("common"));
        });
    });
    ui.label(
        RichText::new(tl!("The tenant is common (any account), organizations, or your directory's domain or id, as the registration allows."))
            .color(t.faint)
            .small(),
    );
    if !built_in && !client_id.trim().is_empty() && !quatrelle_engine::model::valid_oauth_client_id(client_id.trim()) {
        ui.label(RichText::new(tl!("That isn't an application (client) ID.")).color(t.warn).small());
    }
}

/// Sign in on the organisation's own OpenID Connect page (an Exchange server whose organisation
/// runs its own sign-in, grommunio in `oidc` mode, a Keycloak of its own…): its issuer's address
/// and the public client ID registered there. Ticked, no password is asked; Connect waits for
/// both fields to check (`AccountForm::oidc_ready`).
pub(super) fn oidc_fields(ui: &mut Ui, t: &Tokens, w: f32, on: &mut bool, issuer: &mut String, client_id: &mut String) {
    ui.add_space(6.0);
    widgets::checkbox_wrapped(ui, on, tl!("Sign in on your organisation's own page (OpenID Connect)"));
    if *on {
        ui.add(
            egui::Label::new(
                RichText::new(tl!("The organisation's sign-in page: you sign in there in the browser, and no password is stored."))
                    .color(t.faint)
                    .small(),
            )
            .wrap(),
        );
        ui.label(RichText::new(tl!("Sign-in page address")).color(t.dim).small());
        ui.add_sized([w, 26.0], egui::TextEdit::singleline(issuer).hint_text("https://login.example.com/realms/mail"));
        if !issuer.trim().is_empty() && !quatrelle_engine::model::valid_oidc_issuer(&quatrelle_engine::model::oidc_issuer_typed(issuer.trim())) {
            ui.label(RichText::new(tl!("That isn't a sign-in page address (https://…).")).color(t.warn).small());
        }
        ui.label(RichText::new(tl!("Application (client) ID")).color(t.dim).small());
        ui.add_sized([w, 26.0], egui::TextEdit::singleline(client_id).hint_text("quatrelle"));
    }
}

/// The folder an IMAP server keeps the others in (issue #353): for a server whose folders show
/// inside the Inbox when not every one is in it.
pub(super) fn root_folder_field(ui: &mut Ui, t: &Tokens, w: f32, root: &mut String) {
    ui.add_space(4.0);
    ui.label(RichText::new(tl!("Folder holding the others (optional)")).strong().small());
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(root).hint_text(tl!("Left empty: found by itself")).char_limit(200));
    let note = tl!("Only if your folders show inside the Inbox: the folder your server keeps them in, such as INBOX.");
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
}

/// The User-Agent an Exchange account's requests name: for a server that lets in only the
/// clients it knows. Said in place when it can't be used.
pub(super) fn user_agent_field(ui: &mut Ui, t: &Tokens, w: f32, agent: &mut String) {
    ui.add_space(4.0);
    ui.label(RichText::new(tl!("User-Agent (optional)")).strong().small());
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(agent).hint_text(tl!("Left empty: Quatrelle's own")).char_limit(300));
    let note = if !agent.trim().is_empty() && quatrelle_engine::model::user_agent(agent).is_none() {
        RichText::new(tl!("Only letters, digits, spaces and punctuation, up to 256 characters.")).color(t.danger)
    } else {
        RichText::new(tl!("Only if your organisation's server refuses Quatrelle: the name of a mail program it lets in.")).color(t.faint)
    };
    ui.add(egui::Label::new(note.small()).wrap());
}

/// Online only (issue #4), as an account is added or changed: none of its mail on this computer.
pub(super) fn online_only(ui: &mut Ui, t: &Tokens, on: &mut bool) {
    ui.add_space(6.0);
    widgets::checkbox_wrapped(ui, on, tl!("Online only: keep none of this account's mail on this computer"));
    if *on {
        ui.add(egui::Label::new(RichText::new(online_only_about()).color(t.faint).small()).wrap());
    }
}

/// What online only means, said where it's chosen.
pub(crate) fn online_only_about() -> &'static str {
    tl!(
        "Its mail stays on the server and is held in memory only while Quatrelle runs: none of it is written to this computer, and each message downloads when you open it. Mail you send goes straight to the server; only mail that can't go yet (while offline) waits, and it's lost with changes made offline if Quatrelle closes first (you're asked). Calendars, contacts and notes on a server stay there; those kept only in Quatrelle are lost when it closes."
    )
}

pub(super) fn security_combo(ui: &mut Ui, id: &str, v: &mut Security) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(match v {
            Security::Tls => "SSL/TLS",
            Security::StartTls => "STARTTLS",
            Security::None => tl!("None (unsafe)"),
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(v, Security::Tls, "SSL/TLS");
            ui.selectable_value(v, Security::StartTls, "STARTTLS");
            ui.selectable_value(v, Security::None, tl!("None (unsafe)"));
        })
        .response
        .accessible_name(tl!("Security"));
}
