// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The mail providers Quatrelle knows by their servers — who signs in through the browser
//! rather than with a password, Microsoft's own addresses and its rules — and what Exchange
//! Online needs: Graph's address, Autodiscover, and an account's own app registration.

use crate::{AccountConfig, Security, ServerConfig};

/// The EWS address of an account whose Exchange server Autodiscover finds when it connects.
pub const EWS_AUTODISCOVER: &str = "autodiscover";

/// The account document that keeps the EWS address Autodiscover found.
pub const EWS_FOUND_DOC: &str = "ews.json";

/// Microsoft Graph's address, for Exchange Online accounts.
pub const GRAPH_URL: &str = "https://graph.microsoft.com/v1.0";

/// The OAuth provider that runs an IMAP server, when it's one Quatrelle knows.
pub fn oauth_provider_for(imap_host: &str) -> Option<&'static str> {
    let h = imap_host.trim().to_ascii_lowercase();
    if h == "imap.gmail.com" || h == "imap.googlemail.com" {
        Some("google")
    } else if h == "outlook.office365.com" || h.ends_with(".outlook.com") || h == "imap-mail.outlook.com" {
        Some("microsoft")
    } else {
        None
    }
}

/// Whether this is a Google mailbox, read by its servers. Its calendars and address books answer
/// only OAuth with their own permissions, which Quatrelle doesn't ask for: signed in by password,
/// looking for them finds nothing and only asks the user about `google.com`.
pub fn google_mailbox(imap_host: &str, smtp_host: &str) -> bool {
    let at = |host: &str, names: [&str; 2]| names.contains(&host.trim().trim_end_matches('.').to_ascii_lowercase().as_str());
    at(imap_host, ["imap.gmail.com", "imap.googlemail.com"]) || at(smtp_host, ["smtp.gmail.com", "smtp.googlemail.com"])
}

/// Whether the mail service at this IMAP server is known to keep no ManageSieve (RFC 5804):
/// Gmail's, Microsoft's, Yahoo's, iCloud's and AOL's. Its port isn't tried: Gmail's drops what
/// it's sent, and reading the rules waited the whole connect timeout (29 s) while the first
/// sync's folders waited behind it.
pub fn without_managesieve(imap_host: &str) -> bool {
    let h = imap_host.trim().trim_end_matches('.').to_ascii_lowercase();
    matches!(
        h.as_str(),
        "imap.gmail.com" | "imap.googlemail.com" | "outlook.office365.com" | "imap.mail.yahoo.com" | "imap.mail.me.com" | "imap.aol.com"
    ) || h.ends_with(".outlook.com")
}

/// Microsoft's own addresses (Outlook.com, Hotmail, Live, MSN). Since September 2024 they
/// take no passwords from other mail apps over IMAP, POP or SMTP: only Microsoft sign-in.
pub fn microsoft_consumer(email: &str) -> bool {
    let domain = email.trim().rsplit_once('@').map(|(_, d)| d.to_ascii_lowercase()).unwrap_or_default();
    let name = domain.split('.').next().unwrap_or_default();
    matches!(name, "outlook" | "hotmail" | "live" | "msn" | "windowslive" | "passport") && domain.contains('.')
}

/// Whether Microsoft sign-in can be offered for this account: a registration is built into this
/// copy (`available` lists the providers with one), or the account brings its own.
pub fn microsoft_sign_in_possible(a: &AccountConfig, available: &[String]) -> bool {
    available.iter().any(|p| p == "microsoft") || a.own_oauth_app()
}

/// Whether this could be an Application (client) ID of a Microsoft app registration (a GUID; any
/// short token of letters, digits, dashes and dots is taken, for test registrations).
pub fn valid_oauth_client_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
}

/// Whether the loopback may be an issuer at all: only this crate's own tests, and builds with
/// the `oidc-loopback` feature on (the net crate's tests, whose in-memory provider serves on
/// 127.0.0.1 — a dev-dependency only). A production build never enables it: only https issuers.
fn loopback_issuer_allowed() -> bool {
    cfg!(test) || cfg!(feature = "oidc-loopback")
}

/// A port as an issuer may name one: digits only, and a real u16 above zero.
fn real_port(port: &str) -> bool {
    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0)
}

/// Whether this could be an OpenID Connect issuer: an https URL of 8 to 512 bytes, with no
/// user info in its authority, no query or fragment, and a real port when it names one (an IPv6
/// literal in brackets may carry one after its `]`). The one exception outside production
/// builds is the loopback (`http://127.0.0.1:<port>`, port a real one), where the tests' in-memory
/// providers serve: a real issuer is never there, and one there could only talk to this
/// computer — discovery still checks the document against it and the ID token against the
/// account. Whether the loopback is allowed at all is [`valid_oidc_issuer_with`]'s second
/// argument, so a test can prove the production rule in any build, feature unification
/// included.
pub fn valid_oidc_issuer(s: &str) -> bool {
    valid_oidc_issuer_with(s, loopback_issuer_allowed())
}

/// [`valid_oidc_issuer`] with the loopback allowance given: `false` is what every production
/// build uses (https issuers only), `true` what the tests' in-memory providers need.
pub fn valid_oidc_issuer_with(s: &str, allow_loopback: bool) -> bool {
    if s.len() < 8 || s.len() > 512 || s.contains(['?', '#']) {
        return false;
    }
    let (rest, loopback) = if let Some(r) = s.strip_prefix("https://") {
        (r, false)
    } else if allow_loopback && let Some(r) = s.strip_prefix("http://127.0.0.1:") {
        (r, true)
    } else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if loopback {
        // The loopback's authority is its port: a real one.
        return real_port(authority);
    }
    // An IPv6 literal in brackets, with its port after the `]` when it names one.
    if let Some(inner) = authority.strip_prefix('[') {
        return match inner.split_once(']') {
            Some((addr, rest)) => {
                !addr.is_empty()
                    && addr.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')
                    && match rest.strip_prefix(':') {
                        Some(port) => real_port(port),
                        None => rest.is_empty(),
                    }
            }
            None => false,
        };
    }
    // An explicit port, when there is one, is a real one too.
    match authority.split_once(':') {
        Some((host, port)) => !host.is_empty() && real_port(port),
        None => true,
    }
}

/// An OpenID Connect issuer as the user typed it: surrounding whitespace gone, and one
/// trailing slash removed (`https://auth.example.org/realms/demo/` becomes
/// `https://auth.example.org/realms/demo`). Two slashes keep one, which discovery then
/// refuses (the issuer it publishes has none).
pub fn oidc_issuer_typed(s: &str) -> String {
    let t = s.trim();
    match t.strip_suffix('/') {
        Some(one_less) => one_less.to_string(),
        None => t.to_string(),
    }
}

/// Whether this could be a public client ID at an OpenID Connect provider: 1 to 100 ASCII
/// letters, digits, dashes, dots or underscores.
pub fn valid_oidc_client_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
}

/// Whether this could be a Microsoft sign-in tenant: `common`, `organizations`, `consumers`, a
/// directory's id (a GUID) or its domain (`contoso.onmicrosoft.com`).
pub fn valid_oauth_tenant(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && !s.starts_with(['.', '-'])
        && !s.ends_with('.')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
}

/// Why a Microsoft account signing in with a password can't connect (its status starts with this).
pub const MICROSOFT_NO_PASSWORDS: &str = "Microsoft doesn't accept passwords from mail apps for this account: it needs Sign in with Microsoft";

/// Why an account signed in with Microsoft can't open its mailbox over IMAP: Microsoft took the
/// sign-in, then its server said "User is authenticated but not connected". The status starts
/// with this, so the UI can offer what helps (signing in again, or Microsoft Graph).
pub const MICROSOFT_IMAP_CLOSED: &str = "Microsoft signed you in, but its mail server won't open this mailbox over IMAP";

/// Why mail from a Microsoft account wasn't sent: its organisation has turned off signing in to
/// send over SMTP (Microsoft's "535 5.7.139 … SmtpClientAuthentication is disabled", issue
/// #403), which signing in again never clears. The error starts with this, followed by `: ` and
/// Microsoft's own words (cut short); free of `: ` itself, so the interface can say it in its
/// language, and offer Microsoft Graph, which sends without SMTP.
pub const MICROSOFT_SMTP_CLOSED: &str = "Microsoft won't take mail to send from this account over SMTP; its organisation has turned that off";

/// Why an on-premises Exchange account can't sign in although its password is right: a proxy in
/// front of Exchange passes the two halves of each NTLM sign-in to different servers (issue
/// #372). The status starts with this, followed by `: ` and the two servers' names as they call
/// themselves; free of `: ` itself, so the interface can say it in its language.
pub const PROXY_SPLIT: &str = "the proxy in front of Exchange passes the two halves of a sign-in to different servers, which refuse the right password; it has to keep each connection on one server. Servers involved";

/// An account that signs in to Microsoft's servers with a password rather than Microsoft
/// sign-in, which those servers refuse.
pub fn microsoft_password_account(a: &AccountConfig) -> bool {
    a.oauth.is_none()
        && a.graph.is_none()
        && a.ews.is_none()
        && (oauth_provider_for(&a.imap.host) == Some("microsoft") || microsoft_consumer(&a.email))
}

impl AccountConfig {
    /// Whose mailbox a folder is in, when it's another one opened here (`None`: this account's
    /// own): its top folder is named after the mailbox's address.
    pub fn folder_owner(&self, path: &str) -> Option<&str> {
        self.shared_mailboxes
            .iter()
            .find(|m| {
                path.eq_ignore_ascii_case(m)
                    || path.get(..m.len()).is_some_and(|p| p.eq_ignore_ascii_case(m)) && path.get(m.len()..).is_some_and(|r| r.starts_with('/'))
            })
            .map(String::as_str)
    }

    /// Server settings guessed from an address, the way most hosts are laid out (`mail.<domain>`,
    /// IMAPS 993, SMTPS 465). The account dialog shows them for the user to correct.
    pub fn guess(email: &str) -> AccountConfig {
        let email = email.trim();
        let domain = email.rsplit_once('@').map(|(_, d)| d.to_ascii_lowercase()).unwrap_or_default();
        let (imap_host, smtp_host) = match domain.as_str() {
            "gmail.com" | "googlemail.com" => ("imap.gmail.com".to_string(), "smtp.gmail.com".to_string()),
            _ if microsoft_consumer(email) => ("outlook.office365.com".to_string(), "smtp.office365.com".to_string()),
            "yahoo.com" => ("imap.mail.yahoo.com".to_string(), "smtp.mail.yahoo.com".to_string()),
            "icloud.com" | "me.com" => ("imap.mail.me.com".to_string(), "smtp.mail.me.com".to_string()),
            "fastmail.com" => ("imap.fastmail.com".to_string(), "smtp.fastmail.com".to_string()),
            "" => (String::new(), String::new()),
            d => (format!("mail.{d}"), format!("mail.{d}")),
        };
        let smtp = if smtp_host.ends_with("office365.com") || smtp_host.ends_with("me.com") {
            ServerConfig { host: smtp_host, port: 587, security: Security::StartTls }
        } else {
            ServerConfig { host: smtp_host, port: 465, security: Security::Tls }
        };
        AccountConfig {
            id: String::new(),
            name: email.split('@').next().unwrap_or_default().to_string(),
            email: email.to_string(),
            account_name: String::new(),
            username: email.to_string(),
            imap: ServerConfig { host: imap_host, port: 993, security: Security::Tls },
            smtp,
            smtp_username: None,
            signature: String::new(),
            signature_html: String::new(),
            signature_styles: String::new(),
            signature_raw_html: String::new(),
            signature_pictures: Vec::new(),
            signature_not_new: false,
            signature_not_replies: false,
            signature_id: String::new(),
            signature_replies_id: String::new(),
            read_receipt: false,
            color: 0,
            oauth: None,
            jmap: None,
            graph: None,
            ews: None,
            pop: None,
            pop_delete: false,
            pop_keep_days: None,
            pop_delete_with_trash: false,
            oauth_user: None,
            shared_mailboxes: Vec::new(),
            send_from: Vec::new(),
            user_agent: None,
            online_only: false,
            hidden_folders: Vec::new(),
            subscribed_only: false,
            shared_online: false,
            public_favorites_kept: false,
            oauth_client_id: None,
            oauth_tenant: None,
            oidc_issuer: None,
            oidc_client_id: None,
            kerberos: None,
            trusted_domains: Vec::new(),
            withdrawn_domains: Vec::new(),
            role: None,
            archive_local: false,
            archive_after_months: None,
            root_folder: None,
            nextcloud: None,
            nextcloud_user: None,
        }
    }

    /// Whether the account brings its own Microsoft app registration (an Application (client)
    /// ID of its own), so it can sign in with Microsoft whether or not this copy has one built in.
    pub fn own_oauth_app(&self) -> bool {
        self.oauth_client_id.as_deref().is_some_and(valid_oauth_client_id)
    }

    /// The organisation's OpenID Connect provider, when the account signs in through one (its
    /// `oauth` is `oidc`): the issuer and the public client ID, both checked. A value from a
    /// file that doesn't check is read as absent.
    pub fn oidc(&self) -> Option<(&str, &str)> {
        if self.oauth.as_deref() != Some("oidc") {
            return None;
        }
        let issuer = self.oidc_issuer.as_deref().filter(|s| valid_oidc_issuer(s))?;
        let client = self.oidc_client_id.as_deref().filter(|s| valid_oidc_client_id(s))?;
        Some((issuer, client))
    }

    /// Whether the account signs in with the Kerberos ticket of this computer's own session: an
    /// Exchange account (not one that signs in on its organisation's page) set so. No password is
    /// asked for, read from the keychain nor sent for it.
    pub fn signs_in_with_session(&self) -> bool {
        self.ews.is_some() && self.oauth.is_none() && self.kerberos.as_ref().is_some_and(|k| k.session)
    }

    /// Whether the account's mail is kept online only: asked for, and on a server that keeps it.
    pub fn keeps_online(&self) -> bool {
        self.online_only && self.can_be_online_only()
    }

    /// Whether the account can be kept online only: its mail lives on a server (IMAP, JMAP,
    /// Graph, EWS), not only here (POP downloads it; the sample mailbox has no server).
    pub fn can_be_online_only(&self) -> bool {
        !self.is_local() && self.pop.is_none()
    }

    /// Kept on this computer only, with no server (the sample mailbox).
    pub fn is_local(&self) -> bool {
        self.imap.host.trim().is_empty() && self.jmap.is_none() && self.graph.is_none() && self.ews.is_none() && self.pop.is_none()
    }

    /// Whether the account works through a web API (JMAP, Graph or EWS) rather than IMAP and
    /// SMTP.
    pub fn is_api(&self) -> bool {
        self.jmap.is_some() || self.graph.is_some() || self.ews.is_some()
    }

    /// Whether the account syncs over IMAP and SMTP (not a web API, POP, or only here).
    pub fn is_imap(&self) -> bool {
        !self.is_local() && !self.is_api() && self.pop.is_none()
    }

    /// Whether the account's server keeps a message sent with Delay Delivery until its time, as
    /// Outlook leaves it to Exchange: Microsoft 365 (Graph) and Exchange (EWS, the message
    /// submitted through MAPI over HTTP) hold it in the account's Outbox on the server, so it
    /// goes even while Quatrelle is closed. An Exchange account's server may refuse to: the
    /// message then waits in Quatrelle's own Outbox, as on the other accounts, sent from there
    /// once its time comes.
    pub fn server_holds_delayed(&self) -> bool {
        self.graph.is_some() || self.ews.is_some()
    }

    /// Whether calendars are made, renamed and deleted on the account's server from here:
    /// Microsoft 365's (Graph) and Exchange's (EWS, folders under its Calendar); the other servers
    /// keep no such thing for Quatrelle to change.
    pub fn makes_calendars(&self) -> bool {
        self.graph.is_some() || self.ews.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_mailboxes_are_told_apart() {
        for (imap, smtp) in [("imap.gmail.com", ""), ("IMAP.GMAIL.COM.", ""), ("imap.googlemail.com", ""), ("pop.gmail.com", "smtp.gmail.com")] {
            assert!(google_mailbox(imap, smtp), "{imap}");
        }
        for (imap, smtp) in [("imap.gmail.com.example", "smtp.example"), ("mail.studio.example", "smtp.studio.example")] {
            assert!(!google_mailbox(imap, smtp), "{imap}");
        }
    }

    #[test]
    fn microsofts_own_addresses_need_its_sign_in() {
        for e in ["a@outlook.com", "a@hotmail.com", "a@hotmail.co.uk", "a@live.nl", "a@msn.com", "A@Outlook.FR"] {
            assert!(microsoft_consumer(e), "{e}");
        }
        for e in ["a@outlook-studio.example", "a@studio.example", "a@hotmail", "hotmail.com", ""] {
            assert!(!microsoft_consumer(e), "{e}");
        }
        let mut a = AccountConfig::guess("someone@hotmail.com");
        assert!(microsoft_password_account(&a));
        assert_eq!(AccountConfig::guess("a@live.nl").imap.host, "outlook.office365.com");
        a.oauth = Some("microsoft".into());
        assert!(!microsoft_password_account(&a));
        assert!(!microsoft_password_account(&AccountConfig::guess("zoe@studio.example")));
        // A work address on Microsoft 365's servers, signing in with a password.
        let mut work = AccountConfig::guess("zoe@contoso.example");
        work.imap.host = "outlook.office365.com".into();
        assert!(microsoft_password_account(&work));
    }

    /// An OIDC account on a Microsoft consumer address stays on its own page: the provider is
    /// the account's `oauth`, whatever the address's domain says. outlook.com is Microsoft's
    /// own — the one exception to the example.org test-domain rule, and what this is about.
    #[test]
    fn an_oidc_account_on_a_microsoft_address_is_no_password_account() {
        let mut c = AccountConfig::guess("ana@outlook.com");
        assert!(microsoft_password_account(&c), "a plain outlook.com account: Microsoft's sign-in, not a password");
        c.oauth = Some("oidc".into());
        c.oidc_issuer = Some("https://auth.example.org/realms/mail".into());
        c.oidc_client_id = Some("quatrelle".into());
        assert!(!microsoft_password_account(&c), "with the page set, it signs in there");
    }

    /// What a production build sees, whatever the cargo invocation: the loopback allowance is
    /// the second argument here, so this holds under feature unification too (a doc test would
    /// be compiled out when the net crate's tests turn `oidc-loopback` on). An IPv6 literal in
    /// brackets is an issuer like any host, with a real port after its `]` when it names one.
    #[test]
    fn a_production_build_refuses_the_loopback_and_takes_an_ipv6_literal() {
        for s in ["http://127.0.0.1:8080/realms/demo", "http://127.0.0.1:abc/x", "http://localhost/x"] {
            assert!(!valid_oidc_issuer_with(s, false), "{s}");
        }
        assert!(valid_oidc_issuer_with("http://127.0.0.1:8080/realms/demo", true), "the tests' allowance");
        assert!(valid_oidc_issuer_with("https://auth.example.org/realms/demo", false));
        assert!(valid_oidc_issuer_with("https://[::1]:8443/realms/demo", false));
        assert!(valid_oidc_issuer_with("https://[2001:db8::1]/realms/demo", false));
        assert!(!valid_oidc_issuer_with("https://[::1]:abc/x", false));
        assert!(!valid_oidc_issuer_with("https://[::1]:0/x", false));
        assert!(!valid_oidc_issuer_with("https://[gg::1]/x", false));
        assert!(!valid_oidc_issuer_with("https://[::1/x", false));
    }

    #[test]
    fn the_big_services_keep_no_managesieve() {
        for h in [
            "imap.gmail.com",
            "IMAP.GMAIL.COM.",
            " imap.googlemail.com",
            "outlook.office365.com",
            "imap-mail.outlook.com",
            "imap.mail.yahoo.com",
            "imap.mail.me.com",
        ] {
            assert!(without_managesieve(h), "{h}");
        }
        for h in ["imap.fastmail.com", "mail.studio.example", "imap.gmail.com.example", "outlook.com.example", ""] {
            assert!(!without_managesieve(h), "{h}");
        }
        assert_eq!(AccountConfig::guess("someone@gmail.com").imap.host, "imap.gmail.com", "what the account is given");
    }
}
