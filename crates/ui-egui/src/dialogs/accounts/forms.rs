// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The account forms: adding an account (every kind of server), and an existing one's settings.

use super::kerberos::KerberosForm;
use super::*;

#[derive(Clone, Debug, Default)]
pub struct AccountForm {
    pub email: String,
    pub name: String,
    pub password: quatrelle_engine::model::Secret,
    pub advanced: bool,
    /// Server fields follow the address until the user edits them.
    pub servers_edited: bool,
    pub username: String,
    pub imap_host: String,
    pub imap_port: String,
    pub imap_security: Security,
    pub smtp_host: String,
    pub smtp_port: String,
    pub smtp_security: Security,
    /// The outgoing server's own user name and password.
    pub smtp_sign_in: SmtpSignIn,
    /// Syncs over JMAP instead of IMAP and SMTP, through this session address.
    pub jmap: bool,
    pub jmap_url: String,
    /// Exchange Online through Microsoft Graph (signs in with Microsoft in the browser).
    pub graph: bool,
    /// An organisation's own Exchange server through EWS, at this address or server name.
    pub ews: bool,
    pub ews_url: String,
    /// The User-Agent EWS requests name; empty for Quatrelle's.
    pub user_agent: String,
    /// Downloads mail over POP3 into folders on this computer (sends over SMTP).
    pub pop: bool,
    pub pop_host: String,
    pub pop_port: String,
    pub pop_security: Security,
    /// POP: when the server's copy of downloaded mail goes.
    pub pop_keep: PopKeep,
    /// POP: an existing data file (Outlook's `.pst` or Quatrelle's own `.quatrelle`) whose mail comes in first.
    pub pst: String,
    /// Keep none of its mail on this computer (issue #4; not for POP). Until it's chosen, as
    /// Quatrelle runs: on when portable.
    pub online_only: Option<bool>,
    pub error: Option<String>,
    /// The address whose looked-up settings are filled in, and where they came from.
    pub found_for: Option<String>,
    pub found_source: Option<String>,
    /// The kind of server (Microsoft 365, an Exchange server) is the one found for the address, not
    /// one picked: it goes with the address.
    pub kind_found: bool,
    /// The kind of server was picked by hand: nothing found changes it.
    pub kind_picked: bool,
    /// The user ticked that servers found through DNS alone are their provider's (asked for
    /// each address found: `Session::found_unconfirmed`).
    pub servers_confirmed: bool,
    /// Microsoft sign-in through the organisation's own app registration: its Application
    /// (client) ID and tenant (empty: the one built into this copy, at `common`).
    pub client_id: String,
    pub tenant: String,
    /// Sign in on the organisation's own OpenID Connect page instead of with a password (an
    /// Exchange server whose organisation runs its own sign-in): its issuer and the public
    /// client ID registered there.
    pub oidc: bool,
    pub oidc_issuer: String,
    pub oidc_client_id: String,
    /// EWS: the « logon security » — Kerberos under Negotiate, with the realm and the confirmed
    /// domain controllers. Hidden while signing in on the organisation's page.
    pub kerberos: KerberosForm,
    /// The organisation's page looked for by itself, for an Exchange server.
    pub page: PageSearch,
    /// Its settings checked before it's added (Connect).
    pub check: Check,
}

/// The outgoing server's own sign-in, as Outlook's "Log on using" for SMTP: for servers whose
/// user name and password aren't the incoming server's (issue #3).
#[derive(Clone, Debug, Default)]
pub struct SmtpSignIn {
    pub own: bool,
    pub username: String,
    pub password: quatrelle_engine::model::Secret,
    /// Its password is kept already (an account being changed): left empty, it stays.
    pub kept: bool,
}

impl SmtpSignIn {
    pub(crate) fn of(c: &AccountConfig) -> SmtpSignIn {
        SmtpSignIn {
            own: c.smtp_username.is_some(),
            username: c.smtp_username.clone().unwrap_or_default(),
            password: quatrelle_engine::model::Secret::field(),
            kept: c.smtp_username.is_some(),
        }
    }

    /// `smtpUsername` (null: the incoming server's sign-in) and `smtpPassword`.
    pub(crate) fn params(&self, p: &mut serde_json::Value) {
        if self.own {
            p["smtpUsername"] = json!(self.username.trim());
            if !self.password.0.is_empty() {
                p["smtpPassword"] = json!(self.password.0.as_str());
            }
        } else {
            p["smtpUsername"] = serde_json::Value::Null;
        }
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, w: f32) {
        widgets::checkbox_wrapped(ui, &mut self.own, tl!("The outgoing server has its own user name and password"));
        if self.own {
            ui.horizontal(|ui| {
                let half = ((w - 30.0) / 2.0).max(100.0);
                ui.add_space(22.0);
                ui.add_sized([half, 26.0], egui::TextEdit::singleline(&mut self.username).hint_text(tl!("Its user name")));
                let hint = if self.kept { tl!("Password (unchanged when empty)") } else { tl!("Its password") };
                crate::look::secret_box::add(ui, egui::TextEdit::singleline(&mut *self.password.0).hint_text(hint), Some(egui::vec2(half, 26.0)));
            });
        }
    }
}

/// When a POP server's copy of downloaded mail goes: kept (for so many days, or until it's deleted
/// here for good), or removed at once.
#[derive(Clone, Debug)]
pub struct PopKeep {
    pub keep: bool,
    pub for_days: bool,
    pub days: String,
    pub until_deleted: bool,
}

impl Default for PopKeep {
    /// A copy stays on the server for 14 days.
    fn default() -> Self {
        PopKeep { keep: true, for_days: true, days: "14".into(), until_deleted: false }
    }
}

impl PopKeep {
    pub(crate) fn of(c: &AccountConfig) -> PopKeep {
        PopKeep {
            keep: !c.pop_delete,
            for_days: c.pop_keep_days.is_some(),
            days: c.pop_keep_days.unwrap_or(14).to_string(),
            until_deleted: c.pop_delete_with_trash,
        }
    }

    /// `popDelete`, `popKeepDays` (0: for good) and `popDeleteWithTrash`.
    pub(crate) fn params(&self, p: &mut serde_json::Value) {
        let days = if self.keep && self.for_days { self.days.trim().parse::<u32>().ok().filter(|d| *d > 0).unwrap_or(14) } else { 0 };
        p["popDelete"] = json!(!self.keep);
        p["popKeepDays"] = json!(days);
        p["popDeleteWithTrash"] = json!(self.keep && self.until_deleted);
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.keep, tl!("Keep a copy of downloaded mail on the server"));
        ui.add_enabled_ui(self.keep, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.checkbox(&mut self.for_days, tl!("Remove it from the server after"));
                ui.add_enabled(self.for_days, egui::TextEdit::singleline(&mut self.days).desired_width(36.0).align(egui::Align2::CENTER_TOP));
                ui.label(tl!("days"));
            });
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.checkbox(&mut self.until_deleted, tl!("Remove it from the server once it's deleted from Deleted Items"));
            });
        });
    }
}

impl AccountForm {
    pub(crate) fn guess(&mut self) {
        let g = AccountConfig::guess(&self.email);
        self.imap_host = g.imap.host;
        self.imap_port = g.imap.port.to_string();
        self.imap_security = g.imap.security;
        self.smtp_host = g.smtp.host;
        self.smtp_port = g.smtp.port.to_string();
        self.smtp_security = g.smtp.security;
        self.guess_pop();
    }

    /// The POP server named after the IMAP one (pop.example.com for imap.example.com).
    pub(crate) fn guess_pop(&mut self) {
        self.pop_host = match self.imap_host.strip_prefix("imap.") {
            Some(rest) => format!("pop.{rest}"),
            None => self.imap_host.clone(),
        };
        self.pop_port = "995".into();
        self.pop_security = Security::Tls;
    }

    /// The incoming server the account would use, by the kind of server picked.
    pub(crate) fn incoming_host(&self) -> &str {
        if self.pop { &self.pop_host } else { &self.imap_host }
    }

    /// Whether the servers in the form were found through DNS alone and still wait for the
    /// user's word: nothing is sent to them until then. (Exchange and JMAP name their own.)
    pub(crate) fn servers_to_confirm(&self, s: &Session) -> bool {
        !self.graph && !self.ews && !self.jmap && s.found_unconfirmed(&self.email, self.incoming_host(), &self.smtp_host)
    }

    /// The servers found through DNS alone, shown with what that means and a box to tick:
    /// whether they wait for it (`servers_to_confirm`).
    pub(crate) fn confirm_servers(&mut self, ui: &mut Ui, s: &Session, t: &Tokens) -> bool {
        let to_confirm = self.servers_to_confirm(s);
        if to_confirm {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tf!(
                        "These servers were found through the domain's DNS records, which nothing vouches for: {incoming} (incoming mail) and {smtp} (outgoing mail). Your password will be sent to them. Check that they are your mail provider's.",
                        incoming = self.incoming_host(),
                        smtp = self.smtp_host
                    ))
                    .color(t.warn)
                    .small(),
                )
                .wrap(),
            );
            ui.checkbox(&mut self.servers_confirmed, tl!("These are my mail provider's servers"));
        }
        to_confirm
    }

    pub(crate) fn params(&self) -> serde_json::Value {
        let mut p = self.server_params();
        if self.servers_confirmed {
            p["serversConfirmed"] = json!(true);
        }
        if self.online_only == Some(true) && !self.pop {
            p["onlineOnly"] = json!(true);
        }
        // The organisation's own Microsoft registration, when one was given.
        if !self.client_id.trim().is_empty() {
            p["oauthClientId"] = json!(self.client_id.trim());
        }
        if !self.tenant.trim().is_empty() {
            p["oauthTenant"] = json!(self.tenant.trim());
        }
        p
    }

    /// Whether the organisation's sign-in page as typed checks: both fields valid. Connect waits
    /// for this instead of a password when it's chosen.
    pub(crate) fn oidc_ready(&self) -> bool {
        self.oidc
            && quatrelle_engine::model::valid_oidc_issuer(&quatrelle_engine::model::oidc_issuer_typed(self.oidc_issuer.trim()))
            && quatrelle_engine::model::valid_oidc_client_id(self.oidc_client_id.trim())
    }

    /// Whether the account signs in with this computer's session: no password to type.
    pub(crate) fn on_session(&self) -> bool {
        self.ews && !self.oidc && self.kerberos.session
    }

    /// Whether the account would sign in with Microsoft: Exchange Online, or an IMAP server of
    /// Microsoft's (so its own registration can be given).
    pub(crate) fn signs_in_with_microsoft(&self) -> bool {
        self.graph
            || (!self.jmap
                && !self.ews
                && !self.pop
                && (quatrelle_engine::model::oauth_provider_for(&self.imap_host) == Some("microsoft")
                    || quatrelle_engine::model::microsoft_consumer(&self.email)))
    }

    pub(crate) fn server_params(&self) -> serde_json::Value {
        let port = |s: &str| s.trim().parse::<u64>().unwrap_or(0);
        if self.graph {
            return json!({"email": self.email.trim(), "name": self.name.trim(), "graph": true});
        }
        if self.ews {
            let mut p = json!({
                "email": self.email.trim(),
                "name": self.name.trim(),
                "password": self.password.0.as_str(),
                "username": if self.username.trim().is_empty() { self.email.trim() } else { self.username.trim() },
                // No server named: Autodiscover finds it.
                "ews": if self.ews_url.trim().is_empty() { json!(true) } else { json!(self.ews_url.trim()) },
                "userAgent": self.user_agent.trim(),
            });
            if self.oidc {
                p["oidcIssuer"] = json!(quatrelle_engine::model::oidc_issuer_typed(self.oidc_issuer.trim()));
                p["oidcClientId"] = json!(self.oidc_client_id.trim());
                // A password typed before the page was chosen never goes with it.
                if let Some(mut password) = p.as_object_mut().and_then(|o| o.remove("password")) {
                    crate::wipe_strings(&mut password);
                }
            }
            self.kerberos.params(&mut p);
            return p;
        }
        if self.jmap {
            return json!({
                "email": self.email.trim(),
                "name": self.name.trim(),
                "password": self.password.0.as_str(),
                "username": if self.username.trim().is_empty() { self.email.trim() } else { self.username.trim() },
                "jmap": self.jmap_url.trim(),
            });
        }
        if self.pop {
            let mut p = json!({
                "email": self.email.trim(),
                "name": self.name.trim(),
                "password": self.password.0.as_str(),
                "username": if self.username.trim().is_empty() { self.email.trim() } else { self.username.trim() },
                "pop": true,
                "popHost": self.pop_host.trim(),
                "popPort": port(&self.pop_port),
                "popSecurity": self.pop_security.code(),
                "smtpHost": self.smtp_host.trim(),
                "smtpPort": port(&self.smtp_port),
                "smtpSecurity": self.smtp_security.code(),
            });
            self.pop_keep.params(&mut p);
            self.smtp_sign_in.params(&mut p);
            if !self.pst.trim().is_empty() {
                p["pst"] = json!(self.pst.trim());
            }
            return p;
        }
        let mut p = json!({
            "email": self.email.trim(),
            "name": self.name.trim(),
            "password": self.password.0.as_str(),
            "username": if self.username.trim().is_empty() { self.email.trim() } else { self.username.trim() },
            "imapHost": self.imap_host.trim(),
            "imapPort": port(&self.imap_port),
            "imapSecurity": self.imap_security.code(),
            "smtpHost": self.smtp_host.trim(),
            "smtpPort": port(&self.smtp_port),
            "smtpSecurity": self.smtp_security.code(),
        });
        self.smtp_sign_in.params(&mut p);
        p
    }
}

/// The server settings of an existing account.
#[derive(Clone, Debug, Default)]
pub struct EditForm {
    pub account: String,
    pub email: String,
    pub name: String,
    pub username: String,
    pub jmap: bool,
    pub jmap_url: String,
    /// An Exchange server's EWS address (EWS accounts only).
    pub ews: Option<String>,
    /// The User-Agent its EWS requests name; empty for Quatrelle's.
    pub user_agent: String,
    /// The folder the IMAP server keeps the others in (issue #353, Outlook's Root folder path);
    /// empty: INBOX when every folder is under it.
    pub root_folder: String,
    /// A POP account's POP3 server (host, port, security).
    pub pop: Option<(String, String, Security)>,
    /// POP: when the server's copy of downloaded mail goes.
    pub pop_keep: PopKeep,
    pub imap_host: String,
    pub imap_port: String,
    pub imap_security: Security,
    pub smtp_host: String,
    pub smtp_port: String,
    pub smtp_security: Security,
    /// The outgoing server's own user name and password.
    pub smtp_sign_in: SmtpSignIn,
    /// Keep none of its mail on this computer (issue #4; not for POP).
    pub online_only: bool,
    /// Exchange, as Outlook's Cached Exchange Mode: shared mailboxes kept on this computer, and
    /// the public folders among the Favorites.
    pub shared_kept: bool,
    pub public_favorites_kept: bool,
    /// The provider it signs in with in the browser (`microsoft`: its own registration can be
    /// given below), when it does.
    pub oauth: Option<String>,
    /// Microsoft sign-in through the organisation's own app registration: its Application
    /// (client) ID and tenant (empty: the one built into this copy, at `common`).
    pub client_id: String,
    pub tenant: String,
    /// Sign in on the organisation's own OpenID Connect page (the account's `oauth` is `oidc`):
    /// its issuer and the public client ID registered there, changed here.
    pub oidc: bool,
    pub oidc_issuer: String,
    pub oidc_client_id: String,
    /// The organisation's page looked for once the box is ticked.
    pub page: PageSearch,
    /// EWS: the « logon security » — Kerberos under Negotiate, with the realm and the confirmed
    /// domain controllers. Hidden while signing in on the organisation's page.
    pub kerberos: KerberosForm,
    /// The domain typed to allow for this account (Other servers allowed); the list itself is the
    /// account's, read from the session.
    pub trust_add: String,
    pub error: Option<String>,
    /// Changed servers checked before they're saved (Save), and what they were when it opened.
    pub check: Check,
    pub original: serde_json::Value,
}

impl EditForm {
    pub(crate) fn params(&self) -> serde_json::Value {
        let mut p = self.server_params();
        if self.pop.is_none() {
            p["onlineOnly"] = json!(self.online_only);
        }
        if self.ews.is_some() {
            p["sharedOnline"] = json!(!self.shared_kept);
            p["publicFavoritesKept"] = json!(self.public_favorites_kept);
        }
        // Its own Microsoft registration, as given (emptied: the built-in one again).
        if self.oauth.as_deref() == Some("microsoft") {
            p["oauthClientId"] = json!(self.client_id.trim());
            p["oauthTenant"] = json!(self.tenant.trim());
        }
        p
    }

    /// Whether Save has its servers or how they're signed in to to check: not when only its name,
    /// root folder or how long POP keeps mail changed. Leaving the organisation's page isn't
    /// checked either, nor is leaving this computer's session — the form has no password field,
    /// the Start without one asks for it — but
    /// entering the page, changing it while on it, or changing another server setting (the
    /// Exchange address, the user name, the User-Agent) of a page account is.
    pub(crate) fn sign_in_changed(&self) -> bool {
        // Without the settings that don't sign in: the name, the root folder, how long POP keeps mail.
        let servers = |p: &serde_json::Value| {
            let mut p = p.clone();
            if let Some(o) = p.as_object_mut() {
                for key in ["name", "rootFolder", "popDelete", "popKeepDays", "popDeleteWithTrash"] {
                    o.remove(key);
                }
            }
            p
        };
        // The same, and the page pair aside, judged on its own below.
        let rest = |p: &serde_json::Value| {
            let mut p = servers(p);
            if let Some(o) = p.as_object_mut() {
                o.remove("oidcIssuer");
                o.remove("oidcClientId");
            }
            p
        };
        let pair = |p: &serde_json::Value| (p.get("oidcIssuer").cloned(), p.get("oidcClientId").cloned());
        let set = |v: &Option<serde_json::Value>| v.as_ref().is_some_and(|v| !v.is_null());
        let cur = self.server_params();
        let (cur_pair, orig_pair) = (pair(&cur), pair(&self.original));
        let on_session = |p: &serde_json::Value| p["logonSecurity"] == "session";
        if self.oauth.is_none() && on_session(&self.original) && !on_session(&cur) && !self.oidc {
            return false;
        }
        if self.oauth.is_none() {
            return servers(&cur) != servers(&self.original);
        }
        // Already signing in through a page.
        let (cur_set, orig_set) = (set(&cur_pair.0) && set(&cur_pair.1), set(&orig_pair.0) && set(&orig_pair.1));
        if cur_set && orig_set {
            // Still on a page: a change of the page itself is checked (the browser sign-in is),
            // and so is any other server setting of the page account.
            return cur_pair != orig_pair || rest(&cur) != rest(&self.original);
        }
        if cur_set != orig_set {
            // Entering the page: checked (the browser sign-in). Leaving it: saved as it is,
            // even when another server setting changes in the same Save — the check would run
            // in password mode with no password; the Start without one asks for it and checks
            // the new servers then.
            return cur_set;
        }
        // No page either way: the other server settings are checked too.
        rest(&cur) != rest(&self.original)
    }

    pub(crate) fn server_params(&self) -> serde_json::Value {
        let port = |s: &str| s.trim().parse::<u64>().unwrap_or(0);
        if let Some(u) = &self.ews {
            let mut v = json!({
                "account": self.account,
                "name": self.name.trim(),
                "username": self.username.trim(),
                "ews": u.trim(),
                "userAgent": self.user_agent.trim(),
            });
            // The sign-in mode is the pair, sent as it is: both set when the page is chosen,
            // both null when it isn't (so unchecking switches the account back to its password).
            if self.oidc {
                v["oidcIssuer"] = json!(quatrelle_engine::model::oidc_issuer_typed(self.oidc_issuer.trim()));
                v["oidcClientId"] = json!(self.oidc_client_id.trim());
            } else {
                v["oidcIssuer"] = serde_json::Value::Null;
                v["oidcClientId"] = serde_json::Value::Null;
            }
            self.kerberos.params(&mut v);
            return v;
        }
        if self.jmap {
            return json!({"account": self.account, "name": self.name.trim(), "username": self.username.trim(), "jmap": self.jmap_url.trim()});
        }
        if let Some((host, p, security)) = &self.pop {
            let mut v = json!({
                "account": self.account,
                "name": self.name.trim(),
                "username": self.username.trim(),
                "popHost": host.trim(),
                "popPort": port(p),
                "popSecurity": security.code(),
                "smtpHost": self.smtp_host.trim(),
                "smtpPort": port(&self.smtp_port),
                "smtpSecurity": self.smtp_security.code(),
            });
            self.pop_keep.params(&mut v);
            self.smtp_sign_in.params(&mut v);
            return v;
        }
        let mut v = json!({
            "account": self.account,
            "name": self.name.trim(),
            "username": self.username.trim(),
            "jmap": null,
            "imapHost": self.imap_host.trim(),
            "imapPort": port(&self.imap_port),
            "imapSecurity": self.imap_security.code(),
            "smtpHost": self.smtp_host.trim(),
            "smtpPort": port(&self.smtp_port),
            "smtpSecurity": self.smtp_security.code(),
        });
        if !self.jmap {
            self.smtp_sign_in.params(&mut v);
            v["rootFolder"] = json!(self.root_folder.trim());
        }
        v
    }
}

// The account dialogs as they open.
impl Dialog {
    pub fn add_account() -> Dialog {
        Dialog::AddAccount(Box::default())
    }

    /// The add-account dialog with the address filled in (servers guessed from it).
    pub fn add_account_with(email: &str, advanced: bool) -> Dialog {
        let mut f = AccountForm { email: email.trim().to_string(), advanced, ..Default::default() };
        if !f.email.is_empty() {
            f.guess();
        }
        Dialog::AddAccount(Box::new(f))
    }

    pub fn edit_account(a: &AccountConfig) -> Dialog {
        let mut f = EditForm {
            account: a.id.clone(),
            email: a.email.clone(),
            name: a.name.clone(),
            username: a.username.clone(),
            jmap: a.jmap.is_some(),
            jmap_url: a.jmap.clone().unwrap_or_default(),
            ews: a.ews.clone(),
            user_agent: a.user_agent.clone().unwrap_or_default(),
            root_folder: a.root_folder.clone().unwrap_or_default(),
            pop: a.pop.as_ref().map(|p| (p.host.clone(), p.port.to_string(), p.security)),
            pop_keep: PopKeep::of(a),
            imap_host: a.imap.host.clone(),
            imap_port: a.imap.port.to_string(),
            imap_security: a.imap.security,
            smtp_host: a.smtp.host.clone(),
            smtp_port: a.smtp.port.to_string(),
            smtp_security: a.smtp.security,
            smtp_sign_in: SmtpSignIn::of(a),
            online_only: a.online_only,
            shared_kept: !a.shared_online,
            public_favorites_kept: a.public_favorites_kept,
            oauth: a.oauth.clone(),
            client_id: a.oauth_client_id.clone().unwrap_or_default(),
            tenant: a.oauth_tenant.clone().unwrap_or_default(),
            oidc: a.oauth.as_deref() == Some("oidc"),
            oidc_issuer: a.oidc_issuer.clone().unwrap_or_default(),
            oidc_client_id: a.oidc_client_id.clone().unwrap_or_default(),
            page: PageSearch::default(),
            kerberos: KerberosForm::of(a),
            trust_add: String::new(),
            error: None,
            check: Check::default(),
            original: serde_json::Value::Null,
        };
        // What its servers are, to check only what's changed before it's saved.
        f.original = f.server_params();
        Dialog::EditAccount(Box::new(f))
    }

    /// The question a server's proposal of another domain raises (`Session::ask_trust`).
    pub fn trust_domain(account: &str, site: &str) -> Dialog {
        Dialog::TrustDomain { account: account.to_string(), site: site.to_string() }
    }

    pub fn password(a: &AccountConfig) -> Dialog {
        Dialog::Password { account: a.id.clone(), email: a.email.clone(), password: quatrelle_engine::model::Secret::field() }
    }
}
