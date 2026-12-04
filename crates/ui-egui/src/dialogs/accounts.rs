// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: accounts (adding one, its settings, its password, removing it), and closing Quatrelle.

use super::people_field::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field, egui_id};
use super::*;
use crate::look::people_field::input_id;

mod forms;

pub use forms::*;

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::AddAccount(f) => {
            ui.set_width(440.0);
            title(ui, t, "Add an email account");
            if s.jmap_only {
                // The browser: JMAP only, and its address is needed.
                (f.jmap, f.graph, f.ews, f.pop, f.advanced) = (true, false, false, false, true);
                ui.label(
                    RichText::new(tl!(
                        "In the browser, Quatrelle works with JMAP providers. Your password stays in this tab only and is only ever sent to your mail server."
                    ))
                    .color(t.dim)
                    .small(),
                );
            } else {
                ui.label(RichText::new(tl!("Works with any provider: IMAP or POP with SMTP, JMAP, or Exchange. Your password is kept in this computer's keychain and only ever sent to your mail server.")).color(t.dim).small());
            }
            ui.add_space(10.0);
            egui::Grid::new("acct").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
                ui.label(tl!("Email address"));
                let r = ui
                    .add(egui::TextEdit::singleline(&mut f.email).hint_text(tl!("you@example.com")).min_size(vec2(300.0, 26.0)).desired_width(300.0));
                if r.changed() {
                    // Another address: what was confirmed was the servers found for the last.
                    f.servers_confirmed = false;
                }
                if r.changed() && !f.servers_edited {
                    f.guess();
                    f.found_for = None;
                    f.found_source = None;
                }
                // Look the settings up once the address is typed (when the box is left).
                let email = f.email.trim().to_ascii_lowercase();
                if !s.jmap_only
                    && (r.lost_focus() || f.advanced)
                    && quatrelle_engine::model::addr::is_valid_email(&email)
                    && !s.discovered.contains_key(&email)
                {
                    acts.push(Action::Run("account.discover", json!({"email": email})));
                }
                if !f.servers_edited
                    && f.found_for.as_deref() != Some(email.as_str())
                    && let Some(Some((Some(c), source))) = s.discovered.get(&email)
                {
                    f.imap_host = c.imap.host.clone();
                    f.imap_port = c.imap.port.to_string();
                    f.imap_security = c.imap.security;
                    f.smtp_host = c.smtp.host.clone();
                    f.smtp_port = c.smtp.port.to_string();
                    f.smtp_security = c.smtp.security;
                    // The provider's POP server when it named one, else one named after the IMAP server.
                    match &c.pop {
                        Some(p) => {
                            f.pop_host = p.host.clone();
                            f.pop_port = p.port.to_string();
                            f.pop_security = p.security;
                        }
                        None => f.guess_pop(),
                    }
                    f.username = if c.username.eq_ignore_ascii_case(&email) { String::new() } else { c.username.clone() };
                    f.found_for = Some(email.clone());
                    f.found_source = Some(source.clone());
                    // Microsoft 365 hosts the domain's mail: Exchange Online through Graph
                    // rather than IMAP (often switched off there), unless another kind of
                    // server was picked; the IMAP settings stay under Server settings.
                    if c.graph.is_some() && !f.ews && !f.jmap && !f.pop {
                        f.graph = true;
                    }
                }
                ui.end_row();
                ui.label(tl!("Your name"));
                ui.add(
                    egui::TextEdit::singleline(&mut f.name).hint_text(tl!("Shown on mail you send")).min_size(vec2(300.0, 26.0)).desired_width(300.0),
                );
                ui.end_row();
                // Exchange signs in with Microsoft in the browser; so do Outlook.com, Hotmail and
                // Live, which take no passwords from mail apps (when this copy can sign in there).
                let browser_only = f.graph
                    || (!f.jmap
                        && !f.ews
                        && quatrelle_engine::model::microsoft_consumer(&f.email)
                        && s.oauth_available.iter().any(|p| p == "microsoft"));
                if !browser_only {
                    ui.label(tl!("Password"));
                    ui.add(egui::TextEdit::singleline(&mut f.password).password(true).min_size(vec2(300.0, 26.0)).desired_width(300.0));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            if !s.jmap_only {
                ui.checkbox(&mut f.advanced, tl!("Server settings"));
            }
            if f.advanced {
                egui::Frame::new().fill(t.chrome).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
                    let mut edited = false;
                    let w = ui.available_width();
                    // Fixed sizes: text boxes inside a Grid can't grow past last frame's column width.
                    let host_w = (w - 196.0).max(140.0);
                    let label = |ui: &mut Ui, s: &str| {
                        ui.label(RichText::new(tl!(s)).strong().small());
                    };
                    if !s.jmap_only {
                        let mut kind = if f.pop {
                            4
                        } else if f.ews {
                            3
                        } else if f.graph {
                            2
                        } else {
                            u8::from(f.jmap)
                        };
                        ui.horizontal_wrapped(|ui| {
                            label(ui, "Mail server");
                            ui.radio_value(&mut kind, 0, tl!("IMAP and SMTP"));
                            ui.radio_value(&mut kind, 4, tl!("POP and SMTP"));
                            ui.radio_value(&mut kind, 1, tl!("JMAP"));
                            ui.radio_value(&mut kind, 2, tl!("Exchange (Microsoft 365)"));
                            ui.radio_value(&mut kind, 3, tl!("Exchange server (EWS)"));
                        });
                        if kind == 4 && !f.pop && f.pop_host.is_empty() {
                            f.guess_pop();
                        }
                        (f.jmap, f.graph, f.ews, f.pop) = (kind == 1, kind == 2, kind == 3, kind == 4);
                    }
                    let built_in = s.oauth_available.iter().any(|p| p == "microsoft");
                    if f.graph {
                        ui.label(
                            RichText::new(tl!(
                                "Syncs through Microsoft Graph, for work and school accounts where IMAP is switched off. You sign in with Microsoft in the browser: no password is stored."
                            ))
                            .color(t.dim)
                            .small(),
                        );
                        microsoft_app(ui, t, w, &mut f.client_id, &mut f.tenant, built_in);
                        return;
                    }
                    if f.ews {
                        ui.label(
                            RichText::new(tl!(
                                "For Exchange servers run by your organisation, through Exchange Web Services. Signs in with your network user name and password."
                            ))
                            .color(t.dim)
                            .small(),
                        );
                        label(ui, "Exchange server");
                        ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.ews_url).hint_text(tl!("Found automatically when left empty")));
                        ui.add_space(4.0);
                        label(ui, "User name");
                        ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("DOMAIN\\user, or the email address")));
                        user_agent_field(ui, t, w, &mut f.user_agent);
                        return;
                    }
                    if f.jmap {
                        label(ui, "JMAP session address");
                        ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.jmap_url).hint_text("https://api.example.com/jmap/session"));
                        ui.add_space(4.0);
                        label(ui, "User name");
                        ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("Usually the email address")));
                        return;
                    }
                    if f.pop {
                        label(ui, "Incoming mail (POP)");
                        ui.horizontal(|ui| {
                            edited |=
                                ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.pop_host).hint_text("pop.example.com")).changed();
                            edited |= ui
                                .add_sized(
                                    [56.0, 26.0],
                                    egui::TextEdit::singleline(&mut f.pop_port).hint_text("995").align(egui::Align2::CENTER_TOP),
                                )
                                .changed();
                            security_combo(ui, "popsec", &mut f.pop_security);
                        });
                        f.pop_keep.ui(ui);
                    } else {
                        label(ui, "Incoming mail (IMAP)");
                        ui.horizontal(|ui| {
                            edited |=
                                ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.imap_host).hint_text("imap.example.com")).changed();
                            edited |= ui
                                .add_sized(
                                    [56.0, 26.0],
                                    egui::TextEdit::singleline(&mut f.imap_port).hint_text("993").align(egui::Align2::CENTER_TOP),
                                )
                                .changed();
                            security_combo(ui, "imapsec", &mut f.imap_security);
                        });
                    }
                    ui.add_space(4.0);
                    label(ui, "Outgoing mail (SMTP)");
                    ui.horizontal(|ui| {
                        edited |= ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com")).changed();
                        edited |= ui
                            .add_sized(
                                [56.0, 26.0],
                                egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP),
                            )
                            .changed();
                        security_combo(ui, "smtpsec", &mut f.smtp_security);
                    });
                    ui.add_space(4.0);
                    label(ui, "User name");
                    edited |=
                        ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("Usually the email address"))).changed();
                    f.smtp_sign_in.ui(ui, w);
                    f.servers_edited |= edited;
                    if f.signs_in_with_microsoft() {
                        microsoft_app(ui, t, w, &mut f.client_id, &mut f.tenant, built_in);
                    }
                    if f.pop {
                        // Outlook's "use an existing data file": mail kept from before comes in first.
                        ui.add_space(4.0);
                        label(ui, "Existing data file (optional)");
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [w - 90.0, 26.0],
                                egui::TextEdit::singleline(&mut f.pst).hint_text(tl!("Mail from an old .pst or .quatrelle file comes in first")),
                            );
                            if ui.button(tl!("Browse…")).clicked() {
                                acts.push(Action::PickAccountDataFile);
                            }
                        });
                    }
                    let incoming = if f.pop { f.pop_security } else { f.imap_security };
                    if incoming == Security::None || f.smtp_security == Security::None {
                        ui.label(
                            RichText::new(tl!("Without encryption your password travels in the clear. Use only for local test servers."))
                                .color(t.warn)
                                .small(),
                        );
                    }
                });
            } else if f.graph {
                ui.label(RichText::new(tl!("Exchange (Microsoft 365)")).color(t.faint).small());
                // Proposed from the domain's mail exchanger: said, with where IMAP went.
                let email = f.email.trim().to_ascii_lowercase();
                let found_graph = f.found_for.as_deref() == Some(email.as_str())
                    && matches!(s.discovered.get(&email), Some(Some((Some(c), _))) if c.graph.is_some());
                if found_graph {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tl!(
                                "Microsoft 365 hosts this domain's mail: Quatrelle connects through Microsoft Graph. To use IMAP and SMTP instead, pick them under Server settings."
                            ))
                            .color(t.dim)
                            .small(),
                        )
                        .wrap(),
                    );
                }
            } else if f.ews && !f.ews_url.trim().is_empty() {
                ui.label(RichText::new(tf!("Server: {url} (EWS)", url = f.ews_url.trim())).color(t.faint).small());
            } else if f.jmap && !f.jmap_url.trim().is_empty() {
                ui.label(RichText::new(tf!("Server: {url} (JMAP)", url = f.jmap_url.trim())).color(t.faint).small());
            } else if f.pop && !f.pop_host.is_empty() {
                ui.label(
                    RichText::new(tf!(
                        "Servers: {pop} (POP {pop_port}), {smtp} (SMTP {smtp_port})",
                        pop = f.pop_host,
                        pop_port = f.pop_port,
                        smtp = f.smtp_host,
                        smtp_port = f.smtp_port
                    ))
                    .color(t.faint)
                    .small(),
                );
            } else if !f.imap_host.is_empty() {
                ui.label(
                    RichText::new(tf!(
                        "Servers: {imap} (IMAP {imap_port}), {smtp} (SMTP {smtp_port})",
                        imap = f.imap_host,
                        imap_port = f.imap_port,
                        smtp = f.smtp_host,
                        smtp_port = f.smtp_port
                    ))
                    .color(t.faint)
                    .small(),
                );
            }
            let email = f.email.trim().to_ascii_lowercase();
            // Found through DNS records alone: shown, and nothing goes there until confirmed.
            let to_confirm = f.confirm_servers(ui, s, t);
            let confirmed = !to_confirm || f.servers_confirmed;
            match (&f.found_source, s.discovered.get(&email)) {
                (Some(_), _) if to_confirm => {}
                (Some(src), _) if f.found_for.as_deref() == Some(email.as_str()) => {
                    ui.label(RichText::new(tf!("Settings found: {source}", source = src)).color(t.ok).small());
                }
                (_, Some(None)) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tl!("Looking up the server settings…")).color(t.faint).small());
                    });
                }
                (_, Some(Some((None, _)))) => {
                    ui.label(
                        RichText::new(tl!("No published settings: the usual server names are filled in. Check them under Server settings."))
                            .color(t.faint)
                            .small(),
                    );
                }
                _ => {}
            }
            if !f.pop {
                let mut on = f.online_only.unwrap_or(s.portable);
                online_only(ui, t, &mut on);
                f.online_only = Some(on);
            }
            if let Some(e) = &f.error {
                ui.add_space(6.0);
                ui.label(RichText::new(e).color(t.danger));
            }
            // Providers that sign in through the browser (OAuth), when this copy can — or
            // when the account brings its own Microsoft registration.
            let own_app = quatrelle_engine::model::valid_oauth_client_id(f.client_id.trim());
            let provider = if f.graph { Some("microsoft") } else { quatrelle_engine::model::oauth_provider_for(&f.imap_host) }
                .filter(|p| s.oauth_available.iter().any(|a| a == p) || (*p == "microsoft" && own_app));
            // Outlook.com, Hotmail and Live take no passwords from mail apps any more: without
            // Microsoft sign-in in this copy, say so rather than take a password that can't work.
            let consumer = !f.jmap && !f.ews && quatrelle_engine::model::microsoft_consumer(&f.email);
            let blocked = consumer && provider.is_none();
            if blocked {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(tl!(
                            "Outlook.com, Hotmail and Live addresses only connect with Sign in with Microsoft: Microsoft no longer accepts passwords from mail apps. This copy of Quatrelle wasn't built with Microsoft sign-in, so it can't add this account."
                        ))
                        .color(t.warn)
                        .small(),
                    )
                    .wrap(),
                );
            } else if f.graph && provider.is_none() {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(tl!(
                            "Signing in with Microsoft isn't set up in this copy of Quatrelle: give your organisation's own application (client) ID under Server settings."
                        ))
                        .color(t.warn)
                        .small(),
                    )
                    .wrap(),
                );
            }
            if let Some(p) = provider {
                ui.add_space(6.0);
                let name = if p == "google" { "Google" } else { "Microsoft" };
                ui.horizontal(|ui| {
                    if widgets::accent_button(
                        ui,
                        crate::icons::Icon::Person,
                        &tf!("Sign in with {provider}", provider = name),
                        t,
                        !f.email.trim().is_empty() && confirmed,
                    )
                    .clicked()
                    {
                        f.error = None;
                        let mut params = f.params();
                        params["oauth"] = json!(p);
                        if let Some(o) = params.as_object_mut() {
                            o.remove("password");
                        }
                        acts.push(Action::Submit("account.add", params));
                    }
                    ui.label(RichText::new(tl!("in your browser: no password stored")).color(t.faint).small());
                });
            }
            let ready = !f.graph
                && !consumer
                && !f.email.trim().is_empty()
                && !f.password.is_empty()
                && (!f.jmap || !f.jmap_url.trim().is_empty())
                && confirmed;
            let (ok, cancel) = buttons(ui, t, "Connect", ready);
            if ok {
                if !f.jmap && !f.ews && f.imap_host.is_empty() {
                    f.guess();
                }
                if f.pop && f.pop_host.trim().is_empty() {
                    f.guess_pop();
                }
                f.error = None;
                acts.push(Action::Submit("account.add", f.params()));
            }
            !cancel
        }
        Dialog::Password { account, email, password } => {
            ui.set_width(380.0);
            title(ui, t, "Sign in again");
            ui.label(RichText::new(tf!("Enter the password for {email}.", email = email)).color(t.dim));
            ui.add_space(8.0);
            let r = ui.add(egui::TextEdit::singleline(password).password(true).desired_width(f32::INFINITY));
            // The one thing to type: ready for it.
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            let (ok, cancel) = buttons(ui, t, "Sign in", !password.is_empty());
            if ok {
                acts.push(Action::Run("account.setPassword", json!({"account": account, "password": password})));
                return false;
            }
            !cancel
        }
        Dialog::TrustDomain { account, site } => {
            ui.set_width(400.0);
            title(ui, t, "Allow another server?");
            // The account was removed (or the domain allowed some other way) while the question
            // waited: nothing to ask.
            let Some(a) = s.account(account).filter(|a| !a.config.trusted_domains.contains(site)) else { return false };
            ui.add(
                egui::Label::new(
                    RichText::new(tf!(
                        "The server proposes to set up {account} with {domain}. Your password or sign-in will be sent there. Allow it?",
                        account = a.config.email,
                        domain = site
                    ))
                    .color(t.dim),
                )
                .wrap(),
            );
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
        Dialog::MailboxClosed { account, email, error } => {
            ui.set_width(440.0);
            title(ui, t, "The mailbox won't open");
            ui.label(RichText::new(email.as_str()).strong());
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(tl!(error.as_str())).color(t.dim)).wrap());
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tl!(
                        "Microsoft Graph reaches the mailbox without IMAP, and brings its calendar and contacts too. The account starts again through it: its mail comes down from the server."
                    ))
                    .color(t.faint)
                    .small(),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            if ui.link(RichText::new(tl!("Turned IMAP on, or picked another account in the browser? Sign in again")).small()).clicked() {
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

/// A server setting that leaves the password in the clear is said where it's chosen.
fn clear_text_warning(ui: &mut Ui, t: &Tokens, on: bool) {
    if on {
        ui.label(RichText::new(tl!("Without encryption your password travels in the clear. Use only for local test servers.")).color(t.warn).small());
    }
}

pub(super) fn edit_account(ui: &mut Ui, f: &mut EditForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(480.0);
    title(ui, t, "Server settings");
    ui.label(RichText::new(&f.email).color(t.dim));
    ui.add_space(8.0);
    let w = ui.available_width();
    let host_w = (w - 196.0).max(140.0);
    let label = |ui: &mut Ui, s: &str| {
        ui.label(RichText::new(tl!(s)).strong().small());
    };
    label(ui, "Your name");
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.name).hint_text(tl!("Shown on mail you send")));
    ui.add_space(4.0);
    label(ui, "User name");
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("Usually the email address")));
    ui.add_space(6.0);
    if let Some(url) = f.ews.as_mut() {
        label(ui, "Exchange server");
        ui.add_sized([w, 26.0], egui::TextEdit::singleline(url).hint_text("mail.example.com"));
        user_agent_field(ui, t, w, &mut f.user_agent);
    } else if let Some((host, port, security)) = f.pop.as_mut() {
        label(ui, "Incoming mail (POP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(host).hint_text("pop.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(port).hint_text("995").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-popsec", security);
        });
        f.pop_keep.ui(ui);
        ui.add_space(4.0);
        label(ui, "Outgoing mail (SMTP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-smtpsec", &mut f.smtp_security);
        });
        f.smtp_sign_in.ui(ui, w);
        clear_text_warning(ui, t, *security == Security::None || f.smtp_security == Security::None);
    } else {
        ui.horizontal(|ui| {
            label(ui, "Mail server");
            ui.radio_value(&mut f.jmap, false, tl!("IMAP and SMTP"));
            ui.radio_value(&mut f.jmap, true, tl!("JMAP"));
        });
    }
    // (An Exchange server's address is all EWS needs.)
    if f.jmap && f.ews.is_none() {
        label(ui, "JMAP session address");
        ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.jmap_url).hint_text("https://api.example.com/jmap/session"));
    } else if f.ews.is_none() && f.pop.is_none() {
        label(ui, "Incoming mail (IMAP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.imap_host).hint_text("imap.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.imap_port).hint_text("993").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-imapsec", &mut f.imap_security);
        });
        ui.add_space(4.0);
        label(ui, "Outgoing mail (SMTP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-smtpsec", &mut f.smtp_security);
        });
        f.smtp_sign_in.ui(ui, w);
        clear_text_warning(ui, t, f.imap_security == Security::None || f.smtp_security == Security::None);
        root_folder_field(ui, t, w, &mut f.root_folder);
    }
    // Signed in with Microsoft: the organisation's own registration, or the built-in one.
    if f.oauth.as_deref() == Some("microsoft") {
        microsoft_app(ui, t, w, &mut f.client_id, &mut f.tenant, s.oauth_available.iter().any(|p| p == "microsoft"));
    }
    if f.pop.is_none() {
        online_only(ui, t, &mut f.online_only);
    }
    // Exchange: what of other mailboxes is kept here, as Outlook's Cached Exchange Mode.
    if f.ews.is_some() && !f.online_only {
        ui.add_space(6.0);
        ui.checkbox(&mut f.shared_kept, tl!("Keep shared mailboxes on this computer"));
        ui.checkbox(&mut f.public_favorites_kept, tl!("Keep the public folders in Favorites on this computer"));
        ui.add(egui::Label::new(RichText::new(tl!("Those not kept are read on the server when you open them.")).color(t.faint).small()).wrap());
    }
    other_servers(ui, t, f, s, acts);
    if let Some(e) = &f.error {
        ui.add_space(6.0);
        ui.label(RichText::new(e).color(t.danger));
    }
    let (ok, cancel) = buttons(ui, t, "Save", true);
    if ok {
        f.error = None;
        let typed = f.trust_add.trim();
        acts.push(if typed.is_empty() {
            Action::Submit("account.update", f.params())
        } else {
            Action::SaveWithDomain(json!({"account": f.account, "domain": typed}), f.params())
        });
    }
    !cancel
}

/// The other domains the account may send its password or sign-in to (`trusted_domains`): each
/// with Remove, and a field with Add. They go through the account's trust commands, which
/// normalise, cap and save them and start the account again at once (not on Save, which only
/// adds what is still typed): the form never edits the field itself. The list is the account's,
/// read each frame.
fn other_servers(ui: &mut Ui, t: &Tokens, f: &mut EditForm, s: &Session, acts: &mut Vec<Action>) {
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("Other servers allowed")).strong().small());
    let allowed: Vec<String> = s.account(&f.account).map(|a| a.config.trusted_domains.clone()).unwrap_or_default();
    for domain in &allowed {
        ui.horizontal(|ui| {
            ui.label(RichText::new(domain).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tl!("Remove")).clicked() {
                    acts.push(Action::Run("account.distrustDomain", json!({"account": f.account, "domain": domain})));
                }
            });
        });
    }
    let typed = !f.trust_add.trim().is_empty();
    let mut add = false;
    ui.horizontal(|ui| {
        // Add at the right edge, as each Remove is; the field takes the rest.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            add = ui.add_enabled(typed, egui::Button::new(tl!("Add"))).clicked();
            let width = ui.available_width().max(140.0);
            let r = ui.add_sized([width, 26.0], egui::TextEdit::singleline(&mut f.trust_add).hint_text("example.com").char_limit(300));
            // Enter there adds it, and is taken: it doesn't press Save too.
            add |= r.lost_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        });
    });
    if add && typed {
        acts.push(Action::Run("account.trustDomain", json!({"account": f.account, "domain": f.trust_add.trim()})));
        f.trust_add.clear();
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

/// The User-Agent an Exchange account's requests name: for a server that lets in only the
/// clients it knows. Said in place when it can't be used.
/// The folder an IMAP server keeps the others in (issue #353, Outlook's Root folder path): for a
/// server whose folders show inside the Inbox when not every one is in it.
pub(super) fn root_folder_field(ui: &mut Ui, t: &Tokens, w: f32, root: &mut String) {
    ui.add_space(4.0);
    ui.label(RichText::new(tl!("Root folder path (optional)")).strong().small());
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(root).hint_text(tl!("Left empty: found by itself")).char_limit(200));
    let note = tl!("Only if your folders show inside the Inbox: the folder your server keeps them in, such as INBOX.");
    ui.add(egui::Label::new(RichText::new(note).color(t.faint).small()).wrap());
}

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
        });
}
