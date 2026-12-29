// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Add an email account: the address (its settings looked up once it's typed), the name and the
//! password; the server settings, opened when they're wanted; then Connect, or signing in through
//! the browser where that's the way. Connect checks the settings first (`checking`): the account
//! is added once they pass, or anyway when what failed may not be them.

use super::page::{self, Page, PageFields};
use super::*;

pub(super) fn add_account(ui: &mut Ui, f: &mut AccountForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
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
    // Connect's check answered: the account added as it was checked, once it passed; Server
    // settings opened when what failed is there.
    if let Some((c, mut checked)) = f.check.fresh(s) {
        if c.passed() {
            acts.push(Action::Submit("account.add", checked));
        } else {
            crate::wipe_strings(&mut checked);
            if !s.jmap_only && f.check.said(s, f.smtp_sign_in.own).in_servers() {
                f.advanced = true;
            }
            checking::scroll_to_said(ui);
        }
    }
    let said = f.check.said(s, f.smtp_sign_in.own);
    let mut page = Page::None;
    egui::Grid::new("acct").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
        ui.label(tl!("Email address"));
        let r = ui.add(egui::TextEdit::singleline(&mut f.email).hint_text(tl!("you@example.com")).min_size(vec2(300.0, 26.0)).desired_width(300.0));
        if r.changed() {
            // Another address: what was confirmed was the servers found for the last.
            f.servers_confirmed = false;
            f.page_address_changed(s, acts);
            // Nor is its kind of server the last's, but for one picked by hand.
            if std::mem::take(&mut f.kind_found) {
                (f.graph, f.ews, f.oidc) = (false, false, false);
            }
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
        }
        // Microsoft 365 hosts the domain's mail: Exchange Online through Graph rather than IMAP (often
        // switched off there); or nothing is published, and an Exchange server answers for the domain:
        // that one. Unless a kind of server was picked, or while what's there is being checked; the
        // IMAP settings stay under Server settings.
        if !(f.kind_picked || f.servers_edited || f.graph || f.ews || f.jmap || f.pop)
            && !f.check.running(s)
            && let Some(Some((Some(c), _))) = s.discovered.get(&email)
            && (c.graph.is_some() || c.ews.is_some())
        {
            (f.graph, f.ews, f.kind_found) = (c.graph.is_some(), c.graph.is_none(), true);
            // A page typed by hand is still the one to sign in on; and what a check said of the
            // servers guessed until now is no longer about anything here.
            f.oidc = f.ews && !f.oidc_issuer.trim().is_empty();
            f.check.refused();
        }
        // The organisation's sign-in page, as it's known for the address as it is now; looked for
        // once it's typed, never at each letter.
        page = f.page(s);
        if !s.jmap_only && !r.has_focus() {
            f.look_for_page(ui, s, acts);
        }
        ui.end_row();
        ui.label(tl!("Your name"));
        ui.add(egui::TextEdit::singleline(&mut f.name).hint_text(tl!("Shown on mail you send")).min_size(vec2(300.0, 26.0)).desired_width(300.0));
        ui.end_row();
        // Exchange signs in with Microsoft in the browser; so do Outlook.com, Hotmail and
        // Live, which take no passwords from mail apps (when this copy can sign in there); and
        // an Exchange server whose organisation runs its own sign-in page takes none either, nor
        // does one signed in to with this computer's session.
        let browser_only = f.graph
            || f.oidc
            || f.on_session()
            || (!f.jmap && !f.ews && quatrelle_engine::model::microsoft_consumer(&f.email) && s.oauth_available.iter().any(|p| p == "microsoft"));
        // Nor is one asked while the organisation's page is looked for or shown, unless one is
        // being typed; where the server takes none, one typed before is put away with its box.
        let asked = page == Page::None || !f.page_alone(s, &page) && (f.page.in_password || !f.password.0.is_empty());
        f.page.in_password = false;
        if !browser_only && asked {
            ui.label(tl!("Password"));
            let edit = egui::TextEdit::singleline(&mut *f.password.0).min_size(vec2(300.0, 26.0)).desired_width(300.0);
            let r = crate::look::secret_box::add(ui, edit, None);
            if std::mem::take(&mut f.page.to_password) {
                r.request_focus();
            }
            f.page.in_password = r.has_focus();
            ui.end_row();
        }
    });
    f.page_ui(ui, s, t, &page, acts);
    checking::under(ui, t, &said, Field::Password);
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
                let (was_ews, was) = (f.ews, (f.jmap, f.graph, f.ews, f.pop));
                (f.jmap, f.graph, f.ews, f.pop) = (kind == 1, kind == 2, kind == 3, kind == 4);
                if was != (f.jmap, f.graph, f.ews, f.pop) {
                    (f.kind_found, f.kind_picked) = (false, true);
                }
                if !f.ews {
                    f.oidc = false;
                } else if !was_ews {
                    // Just chosen: its page is looked for from the next frame.
                    ui.ctx().request_repaint();
                }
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
                if !f.on_session() && !f.oidc && !page.found() {
                    ui.label(
                        RichText::new(tl!(
                            "For Exchange servers run by your organisation, through Exchange Web Services. Signs in with your network user name and password."
                        ))
                        .color(t.dim)
                        .small(),
                    );
                }
                label(ui, "Exchange server");
                ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.ews_url).hint_text(tl!("Found automatically when left empty")));
                ui.add_space(4.0);
                label(ui, "User name");
                ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("DOMAIN\\user, or the email address")));
                user_agent_field(ui, t, w, &mut f.user_agent);
                // The « logon security », hidden while signing in on the organisation's page.
                if !f.oidc && !page.found() {
                    let email = f.email.trim().to_ascii_lowercase();
                    let username = f.username.trim().to_string();
                    f.kerberos.ui(ui, t, w, s, acts, &email, &username);
                }
                let fields = PageFields {
                    on: &mut f.oidc,
                    issuer: &mut f.oidc_issuer,
                    client_id: &mut f.oidc_client_id,
                    search: &mut f.page,
                    email: &f.email,
                    shown_above: page.found(),
                };
                page::fields(ui, t, w, s, fields, acts);
                checking::under(ui, t, &said, Field::Incoming);
                return;
            }
            if f.jmap {
                label(ui, "JMAP session address");
                ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.jmap_url).hint_text("https://api.example.com/jmap/session"));
                ui.add_space(4.0);
                label(ui, "User name");
                ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("Usually the email address")));
                checking::under(ui, t, &said, Field::Incoming);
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
                        ).accessible_name(tl!("Port"))
                        .changed();
                    security_combo(ui, "popsec", &mut f.pop_security);
                });
                checking::under(ui, t, &said, Field::Incoming);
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
                        ).accessible_name(tl!("Port"))
                        .changed();
                    security_combo(ui, "imapsec", &mut f.imap_security);
                });
                checking::under(ui, t, &said, Field::Incoming);
            }
            ui.add_space(4.0);
            label(ui, "Outgoing mail (SMTP)");
            ui.horizontal(|ui| {
                edited |= ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com")).changed();
                edited |= ui
                    .add_sized(
                        [56.0, 26.0],
                        egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP),
                    ).accessible_name(tl!("Port"))
                    .changed();
                security_combo(ui, "smtpsec", &mut f.smtp_security);
            });
            checking::under(ui, t, &said, Field::Outgoing);
            ui.add_space(4.0);
            label(ui, "User name");
            edited |=
                ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("Usually the email address"))).changed();
            f.smtp_sign_in.ui(ui, w);
            checking::under(ui, t, &said, Field::SmtpPassword);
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
        let found_graph =
            f.found_for.as_deref() == Some(email.as_str()) && matches!(s.discovered.get(&email), Some(Some((Some(c), _))) if c.graph.is_some());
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
        if f.on_session() {
            ui.label(RichText::new(tl!("Signs in with this computer's session")).color(t.faint).small());
        } else if f.kerberos.security != quatrelle_engine::model::addr::kerberos::LogonSecurity::Ntlm && !f.oidc {
            ui.label(RichText::new(tf!("Signs in with Kerberos, realm {realm}", realm = f.kerberos.realm.trim().to_string())).color(t.faint).small());
        }
    } else if f.on_session() {
        ui.label(RichText::new(tl!("Signs in with this computer's session")).color(t.faint).small());
    } else if f.ews {
        ui.label(RichText::new(tl!("Exchange server (EWS)")).color(t.faint).small());
        // Proposed because one answers for the domain: said, with where IMAP went.
        if f.kind_found {
            ui.add(
                egui::Label::new(
                    RichText::new(tl!(
                        "An Exchange server answers for this domain: Quatrelle connects to it. To use IMAP and SMTP instead, pick them under Server settings."
                    ))
                    .color(t.dim)
                    .small(),
                )
                .wrap(),
            );
        }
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
    // Closed again: what failed there is still said.
    if !f.advanced {
        for field in [Field::Incoming, Field::Outgoing, Field::SmtpPassword] {
            checking::under(ui, t, &said, field);
        }
    }
    let email = f.email.trim().to_ascii_lowercase();
    // Found through DNS records alone: shown, and nothing goes there until confirmed.
    let to_confirm = f.confirm_servers(ui, s, t);
    let confirmed = !to_confirm || f.servers_confirmed;
    match (&f.found_source, s.discovered.get(&email)) {
        (Some(_), _) if to_confirm => {}
        // What's looked up is IMAP's settings and a Microsoft 365 account's.
        _ if f.ews || f.jmap => {}
        // An Exchange server was found, and IMAP picked all the same.
        (_, Some(Some((Some(c), _)))) if c.ews.is_some() => not_published(ui, t),
        (Some(src), _) if f.found_for.as_deref() == Some(email.as_str()) => {
            ui.label(RichText::new(tf!("Settings found: {source}", source = src)).color(t.ok).small());
        }
        (_, Some(None)) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tl!("Looking up the server settings…")).color(t.faint).small());
            });
        }
        (_, Some(Some((None, _)))) => not_published(ui, t),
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
                if let Some(mut password) = params.as_object_mut().and_then(|o| o.remove("password")) {
                    crate::wipe_strings(&mut password);
                }
                acts.push(Action::Submit("account.add", params));
            }
            ui.label(RichText::new(tl!("in your browser: no password stored")).color(t.faint).small());
        });
    }
    let running = f.check.running(s);
    let ready = !running
        && !f.graph
        && !consumer
        && !f.email.trim().is_empty()
        // A password, or the organisation's sign-in page with both its fields checked (typed: one
        // found has its own button, so that Enter never opens the browser there), or this
        // computer's session, which needs nothing more. No password where the server takes none.
        && (!f.password.0.is_empty() && !f.oidc && !f.page_alone(s, &page) || f.oidc_ready() && !page.found() || f.on_session())
        && (!f.jmap || !f.jmap_url.trim().is_empty())
        && confirmed;
    // Only while the form says what was checked: a field changed, Connect checks again.
    let anyway = (said.anyway && !running && f.check.still(f.params())).then_some(tl!("Add anyway"));
    let in_browser = page::waiting(f.oidc, &f.check, s);
    let (ok, add_anyway, cancel) =
        checking::buttons(ui, t, "Connect", ready, anyway, running && !in_browser, f.oidc && f.page.filled_in(&f.oidc_issuer));
    if ok {
        if !f.jmap && !f.ews && f.imap_host.is_empty() {
            f.guess();
        }
        if f.pop && f.pop_host.trim().is_empty() {
            f.guess_pop();
        }
        f.error = None;
        if s.jmap_only {
            // The browser has no way to check first: its page reaches only the JMAP server, as
            // the account does once added.
            acts.push(Action::Submit("account.add", f.params()));
        } else {
            // Checked first: added once it passes (above).
            f.check.ask(s, f.params(), acts);
        }
    }
    if add_anyway && let Some(p) = f.check.checked_params() {
        f.error = None;
        acts.push(Action::Submit("account.add", p));
    }
    !cancel
}

/// Nothing is published for IMAP: the servers' names are guesses.
fn not_published(ui: &mut Ui, t: &Tokens) {
    let said = tl!("No published settings: the usual server names are filled in. Check them under Server settings.");
    ui.label(RichText::new(said).color(t.faint).small());
}
