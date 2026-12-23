// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Kerberos sign-in for an on-premises Exchange account: the "logon security" choice, the
//! Kerberos realm and the domain controllers the user confirmed. Pure data and checks —
//! portable, no I/O.

use serde::{Deserialize, Serialize};

/// How the account's Exchange server is signed in to (Outlook's "Logon network security").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogonSecurity {
    /// Kerberos first; NTLM when Kerberos could not be tried.
    #[default]
    Negotiate,
    /// NTLM or Basic, as the server proposes — today's behaviour.
    Ntlm,
    /// Kerberos only, never a fallback.
    Kerberos,
}

/// At most this many domain controllers are kept for an account.
pub const MAX_KDCS: usize = 5;

/// The port a domain-controller entry uses when it names none.
pub const KDC_PORT: u16 = 88;

/// The account's Kerberos settings. `realm` is the Kerberos realm in capitals (`EXAMPLE.ORG`);
/// `kdcs` are the confirmed controllers, each `host` or `host:port`. With `session`, neither is
/// needed: the computer's own sign-in has the ticket.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KerberosConfig {
    pub security: LogonSecurity,
    pub realm: String,
    pub kdcs: Vec<String>,
    /// Signed in with the Kerberos ticket of this computer's own session, no password asked nor
    /// kept. Left out of the file when it isn't so; `security` is then [`LogonSecurity::Kerberos`],
    /// so that a version that doesn't know this one finds the settings incomplete and sends
    /// nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session: bool,
}

/// Whether this system can lend the ticket of its own session ([`KerberosConfig::session`]):
/// Windows, and Linux and FreeBSD through their GSS-API library.
pub const SESSION_SIGN_IN: bool = cfg!(any(windows, target_os = "linux", target_os = "freebsd"));

/// Why Kerberos could not be used for an account. Carried to the interface by an event, so it
/// serializes. A refused password is not one of these: it goes through `NetError::Auth`, which
/// makes the account ask for the password again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KerberosProblem {
    /// No valid realm or no controller recorded.
    Incomplete,
    /// The login name's suffix is not the realm: the name must be `REALM\user` or `user@REALM`.
    NameNotInRealm,
    /// No recorded controller answered.
    NoKdc,
    /// The realm doesn't know this user.
    UnknownUser,
    /// The computer's clock and the realm's differ by more than five minutes.
    Skew,
    /// The account is locked, disabled or expired on the realm.
    AccountLocked,
    /// The server has no Kerberos name (`HTTP/<host>`): ask the administrator, or use NTLM.
    NoServiceName,
    /// The realm offers only RC4, which is never used.
    Rc4Only,
    /// The server refused the ticket.
    TicketRefused,
    /// The realm sent the account to another realm: not in this lot.
    OtherRealm,
    /// The answer could not be read.
    BadAnswer,
    /// This computer's session has no ticket (nobody signed in to the domain, or it ran out).
    NoTicket,
    /// This computer can't lend its session's ticket (the system, or a library it lacks).
    Unsupported,
}

/// A Kerberos realm as it is written: 1 to 253 characters of capitals, digits, `.` and `-`,
/// no dot at either end, never two in a row.
pub fn valid_realm(realm: &str) -> bool {
    (1..=253).contains(&realm.len())
        && realm.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && !realm.starts_with('.')
        && !realm.ends_with('.')
        && !realm.contains("..")
}

/// A realm as the user typed it, as it is kept: trimmed and in capitals (a realm is its domain in
/// capitals, and Windows takes it in any case). `None` when it still isn't one.
pub fn realm_of(typed: &str) -> Option<String> {
    let up = typed.trim().to_ascii_uppercase();
    valid_realm(&up).then_some(up)
}

/// One confirmed domain controller, as `host` or `host:port` (an IPv6 literal in brackets,
/// `[2001:db8::1]:88`): the host in lower case and its port, 88 when none is named.
/// `None` for anything else (`""`, a space, a port out of range…).
pub fn kdc_target(entry: &str) -> Option<(String, u16)> {
    let e = entry.trim();
    if e.is_empty() {
        return None;
    }
    let (raw_host, port) = if let Some(rest) = e.strip_prefix('[') {
        let end = rest.find(']')?;
        let after = rest.get(end + 1..)?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().ok().filter(|p| *p >= 1)?,
            None if after.is_empty() => KDC_PORT,
            _ => return None,
        };
        (rest.get(..end)?, port)
    } else {
        match e.rfind(':') {
            Some(at) => {
                let port = e.get(at + 1..)?.parse::<u16>().ok().filter(|p| *p >= 1)?;
                (e.get(..at)?, port)
            }
            None => (e, KDC_PORT),
        }
    };
    let host = raw_host.to_ascii_lowercase();
    let ok = if e.starts_with('[') {
        !host.is_empty() && host.bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
    } else {
        !host.is_empty()
            && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
            && !host.starts_with('-')
            && !host.ends_with('-')
            && !host.starts_with('.')
            && !host.ends_with('.')
            && !host.contains("..")
    };
    ok.then_some((host, port))
}

impl KerberosConfig {
    /// What a file keeps: the realm in capitals, one that doesn't validate becomes empty, controllers that don't
    /// parse are dropped, the list is cut to [`MAX_KDCS`]; the security choice is kept. An
    /// incomplete setting (empty realm or no controller) makes `Negotiate` sign in as NTLM and
    /// `Kerberos` fail with [`KerberosProblem::Incomplete`].
    pub fn checked(mut self) -> Self {
        self.realm = realm_of(&self.realm).unwrap_or_default();
        self.kdcs.retain(|k| kdc_target(k).is_some());
        self.kdcs.truncate(MAX_KDCS);
        if self.session {
            self.security = LogonSecurity::Kerberos;
        }
        self
    }

    /// Whether what the sign-in needs is missing: the realm or the controllers, unless the
    /// computer's session has the ticket.
    pub fn incomplete(&self) -> bool {
        !self.session && (self.realm.is_empty() || self.kdcs.is_empty())
    }
}

/// The principal `sspi` is given for a login name and a realm (§4.2): `REALM\user` and a bare
/// `user` become `user@REALM`; `user@suffix` is kept as is when its suffix is the realm
/// (whatever the case); any other `user@suffix` is refused — Quatrelle does not guess a login
/// name for another domain.
pub fn kerberos_name(username: &str, realm: &str) -> Result<String, KerberosProblem> {
    let u = username.trim();
    if realm.is_empty() {
        return Err(KerberosProblem::Incomplete);
    }
    if let Some((_, name)) = u.split_once('\\') {
        let name = name.trim();
        return if name.is_empty() { Err(KerberosProblem::NameNotInRealm) } else { Ok(format!("{name}@{realm}")) };
    }
    if let Some((_, suffix)) = u.split_once('@') {
        return if suffix.eq_ignore_ascii_case(realm) { Ok(u.to_string()) } else { Err(KerberosProblem::NameNotInRealm) };
    }
    if u.is_empty() { Err(KerberosProblem::NameNotInRealm) } else { Ok(format!("{u}@{realm}")) }
}

/// What a Kerberos sign-in would need for an account, asked without any credential being
/// sent: the realm proposed for the account, and the controllers the realm's DNS names
/// (`_kerberos._tcp.<realm>`), most preferred first, each `host` or `host:port`. The password
/// goes to them only once the user confirms them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KerberosProposal {
    pub realm: String,
    pub kdcs: Vec<String>,
}

/// The realm proposed for an account: the part after `@`, or before `\`, of the login name when
/// it has a dot, else the address's domain, in capitals. `None` when neither has one.
pub fn proposed_realm(username: &str, email: &str) -> Option<String> {
    let u = username.trim();
    let from_name = if let Some((dom, _)) = u.split_once('\\') { Some(dom) } else { u.split_once('@').map(|(_, dom)| dom) };
    let dom = from_name.filter(|d| d.contains('.')).or_else(|| email.split_once('@').map(|(_, d)| d))?;
    if !dom.contains('.') {
        return None;
    }
    let up = dom.to_ascii_uppercase();
    valid_realm(&up).then_some(up)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AccountConfig;

    const PLAIN: &str =
        r#"{"id":"a1","name":"Zoe","email":"zoe@example.org","username":"zoe@example.org","imap":{"host":"","port":0},"smtp":{"host":"","port":0}}"#;

    #[test]
    fn an_account_without_kerberos_reads_as_before() {
        let kept: AccountConfig = serde_json::from_str(PLAIN).unwrap();
        assert_eq!(kept.kerberos, None);
        assert!(!serde_json::to_string(&kept).unwrap().contains("kerberos"), "left out when there's none");
    }

    #[test]
    fn kerberos_settings_round_trip() {
        let mut a: AccountConfig = serde_json::from_str(PLAIN).unwrap();
        a.kerberos = Some(KerberosConfig {
            security: LogonSecurity::Kerberos,
            realm: "EXAMPLE.ORG".into(),
            kdcs: vec!["kdc1.example.org".into(), "kdc2.example.org:750".into()],
            session: false,
        });
        let text = serde_json::to_string(&a).unwrap();
        assert!(text.contains("\"kerberos\"") && !text.contains("session"), "left out when it isn't so: {text}");
        let back: AccountConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back.kerberos, a.kerberos);
        assert_eq!(back.kerberos.as_ref().map(|k| k.security), Some(LogonSecurity::Kerberos));
    }

    #[test]
    fn a_forged_file_keeps_only_valid_settings() {
        let forged = r#"{"id":"a1","name":"Zoe","email":"zoe@example.org","username":"zoe@example.org","imap":{"host":"","port":0},"smtp":{"host":"","port":0},"kerberos":{"security":"negotiate","realm":"EX AMPLE","kdcs":["kdc1.example.org","x:99999","","a b","kdc2.example.org:750","kdc3.example.org","kdc4.example.org","kdc5.example.org","kdc6.example.org"]}}"#;
        let kept: AccountConfig = serde_json::from_str(forged).unwrap();
        assert_eq!(
            kept.kerberos,
            Some(KerberosConfig {
                security: LogonSecurity::Negotiate,
                realm: String::new(),
                kdcs: vec![
                    "kdc1.example.org".to_string(),
                    "kdc2.example.org:750".to_string(),
                    "kdc3.example.org".to_string(),
                    "kdc4.example.org".to_string(),
                    "kdc5.example.org".to_string(),
                ],
                session: false,
            })
        );
    }

    /// The session's sign-in round trips; written as Kerberos only, it's incomplete for a version
    /// that doesn't know it when nothing else was typed (nothing is sent then); a forged file that
    /// says otherwise is put right.
    #[test]
    fn the_session_round_trips_and_an_older_version_sends_nothing() {
        let mut a: AccountConfig = serde_json::from_str(PLAIN).unwrap();
        a.ews = Some("https://mail.example.org/EWS/Exchange.asmx".into());
        assert!(!a.signs_in_with_session());
        a.kerberos = Some(KerberosConfig { session: true, ..Default::default() }.checked());
        let text = serde_json::to_string(&a).unwrap();
        assert!(text.contains(r#""security":"kerberos""#) && text.contains(r#""session":true"#), "{text}");
        let back: AccountConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back, a);
        assert!(back.signs_in_with_session());
        assert!(!back.kerberos.as_ref().unwrap().incomplete());
        let older = KerberosConfig { session: false, ..back.kerberos.clone().unwrap() };
        assert!(older.incomplete() && older.security == LogonSecurity::Kerberos);

        let forged = text.replace(r#""security":"kerberos""#, r#""security":"negotiate""#);
        let read: AccountConfig = serde_json::from_str(&forged).unwrap();
        assert_eq!(read.kerberos.as_ref().map(|k| k.security), Some(LogonSecurity::Kerberos));
        // Only an Exchange server is signed in to this way, and the organisation's page wins.
        assert!(!AccountConfig { ews: None, ..back.clone() }.signs_in_with_session());
        assert!(!AccountConfig { oauth: Some("oidc".into()), ..back }.signs_in_with_session());
    }

    #[test]
    fn names_become_principals_of_the_realm() {
        assert_eq!(kerberos_name("EXAMPLE\\ana", "EXAMPLE.ORG"), Ok("ana@EXAMPLE.ORG".to_string()));
        assert_eq!(kerberos_name("ana@example.org", "EXAMPLE.ORG"), Ok("ana@example.org".to_string()));
        assert_eq!(kerberos_name("ana", "EXAMPLE.ORG"), Ok("ana@EXAMPLE.ORG".to_string()));
        assert_eq!(kerberos_name("ana@example.com", "EXAMPLE.ORG"), Err(KerberosProblem::NameNotInRealm));
    }

    #[test]
    fn the_realm_proposed() {
        assert_eq!(proposed_realm("ana@corp.example.org", "ana@example.com"), Some("CORP.EXAMPLE.ORG".to_string()));
        assert_eq!(proposed_realm("EXAMPLE\\ana", "ana@example.org"), Some("EXAMPLE.ORG".to_string()));
        assert_eq!(kdc_target("[2001:db8::1]:88"), Some(("2001:db8::1".to_string(), 88)));
        assert_eq!(kdc_target("kdc2.example.org:750"), Some(("kdc2.example.org".to_string(), 750)));
        assert_eq!(kdc_target("KDC1.Example.ORG"), Some(("kdc1.example.org".to_string(), KDC_PORT)));
        assert_eq!(kdc_target("x:99999"), None);
        assert_eq!(kdc_target(""), None);
        assert_eq!(kdc_target("a b"), None);
        assert!(valid_realm("EXAMPLE.ORG"));
        assert!(!valid_realm("EX AMPLE"));
        assert!(!valid_realm(".EXAMPLE.ORG"));
        assert!(!valid_realm("EXAMPLE..ORG"));
        assert!(!valid_realm(""));
        assert_eq!(realm_of(" test.com "), Some("TEST.COM".to_string()));
        assert_eq!(realm_of("Corp-1.Example.ORG"), Some("CORP-1.EXAMPLE.ORG".to_string()));
        assert_eq!(realm_of("bad realm!"), None);
        assert_eq!(realm_of("ex\u{e9}.org"), None);
        assert_eq!(realm_of("  "), None);
    }
}
