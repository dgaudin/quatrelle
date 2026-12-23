// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An Exchange account's Kerberos settings: the `logonSecurity` / `kerberosRealm` /
//! `kerberosKdcs` params of `account.add` and `account.update`, and `account.findKdcs`, which
//! asks the network layer what a Kerberos sign-in would need for an address — asked of the
//! Autodiscover candidates with no credential sent. An OpenID Connect account ignores the
//! Kerberos params (it signs in on its organisation's page).

use super::*;
use quatrelle_model::addr::kerberos::{KerberosConfig, LogonSecurity, SESSION_SIGN_IN, kdc_target, kerberos_name, realm_of};

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec::new("account.findKdcs", "Find the domain controllers", "File › Accounts", find_kdcs).params(
        r#"{"account": string} or {"email": string, "username"?: string, "ews"?: string}: asks what a Kerberos sign-in would need for the address — the realm proposed and the controllers its DNS names — without any credential being sent; returns {"findKdcs": number}, and the answer comes as the session's `KdcsProposed` event"#,
    ).asks()]
}

/// `account.findKdcs`: queue the lookup; the answer (`Event::KdcsProposed`) is kept as the
/// session's latest proposal for the address.
fn find_kdcs(s: &mut Session, v: &Value) -> CmdResult {
    let (email, user, account) = if let Some(id) = p::str(v, "account") {
        let a = s.account(id).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{id}`")))?;
        let user = if a.username.is_empty() { a.email.clone() } else { a.username.clone() };
        (a.email.clone(), user, a)
    } else {
        let email = p::req_str(v, "email")?.to_string();
        let mut config = AccountConfig::guess(&email);
        if let Some(u) = p::str(v, "username").map(str::trim).filter(|u| !u.is_empty()) {
            config.username = u.to_string();
        }
        if let Some(u) = p::str(v, "ews").map(str::trim).filter(|u| !u.is_empty()) {
            config.ews = Some(ews_url(u));
        }
        let user = if config.username.is_empty() { email.clone() } else { config.username.clone() };
        (email, user, config)
    };
    let n = s.find_kdcs(email, user, account);
    Ok(json!({ "findKdcs": n }))
}

/// The Kerberos settings of `account.add` / `account.update`'s params, for an EWS account whose
/// sign-in isn't an organisation's page. `Ok(None)` when none of the three params is given (the
/// setting stays as `existing`); `Ok(Some(None))` to clear it (a null); `Ok(Some(Some(_)))` the
/// settings, checked — `logonSecurity: "ntlm"` keeps the realm and controllers as they are, and so
/// does `"session"` (the ticket of this computer's own session: neither is needed). Refused: a `logonSecurity` that isn't one
/// of the four, a realm that isn't one, a controller that doesn't parse, and — when the
/// security is Négocier or Kerberos and a realm is given — a login name that isn't of the realm
/// (saved now, not at the first sign-in).
pub(super) fn kerberos_params(v: &Value, username: &str, existing: Option<KerberosConfig>) -> Result<Option<Option<KerberosConfig>>, CmdError> {
    let mut session = None;
    let security = match v.get("logonSecurity") {
        None => None,
        Some(Value::Null) => return Ok(Some(None)),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "session" => {
                // An account already so (its folder brought from another computer) keeps it.
                if !SESSION_SIGN_IN && !existing.as_ref().is_some_and(|k| k.session) {
                    return Err(CmdError::Params(
                        "`logonSecurity`: signing in with this computer's session works on Windows, Linux and FreeBSD only".into(),
                    ));
                }
                session = Some(true);
                Some(LogonSecurity::Kerberos)
            }
            "negotiate" => Some(LogonSecurity::Negotiate),
            "ntlm" => Some(LogonSecurity::Ntlm),
            "kerberos" => Some(LogonSecurity::Kerberos),
            other => return Err(CmdError::Params(format!("`logonSecurity`: `{other}` isn't one of negotiate, ntlm, kerberos, session"))),
        },
        Some(_) => return Err(CmdError::Params("`logonSecurity`: a string is expected".into())),
    };
    if security.is_none() && v.get("kerberosRealm").is_none() && v.get("kerberosKdcs").is_none() {
        return Ok(None);
    }
    if security == Some(LogonSecurity::Ntlm) {
        // NTLM keeps the realm and the controllers as they are (even empty), so the account
        // can go back to Négocier without typing them again (the design's « logon security »
        // rule). With nothing kept before, there is nothing to keep: no settings at all.
        return Ok(match existing {
            Some(k) => Some(Some(KerberosConfig { security: LogonSecurity::Ntlm, realm: k.realm, kdcs: k.kdcs, session: false }.checked())),
            None => Some(None),
        });
    }
    let had_existing = existing.is_some();
    let mut k = existing.unwrap_or_default();
    if let Some(s) = security {
        k.security = s;
        k.session = session.unwrap_or(false);
    }
    match v.get("kerberosRealm") {
        None => {}
        Some(Value::Null) => k.realm = String::new(),
        Some(Value::String(r)) => {
            let r = r.trim();
            // Empty: not set (the form sends it empty when no realm is given).
            if !r.is_empty() {
                // Typed in any case: kept in capitals.
                let Some(realm) = realm_of(r) else {
                    return Err(CmdError::Params(format!(
                        "`kerberosRealm`: `{r}` isn't a realm (letters, digits, `.` and `-`, no dot at either end)"
                    )));
                };
                k.realm = realm;
            }
        }
        Some(_) => return Err(CmdError::Params("`kerberosRealm`: a string is expected".into())),
    }
    match v.get("kerberosKdcs") {
        None => {}
        Some(Value::Null) => k.kdcs = Vec::new(),
        Some(Value::Array(items)) => {
            let mut kdcs = Vec::new();
            for item in items {
                let Some(e) = item.as_str() else { return Err(CmdError::Params("`kerberosKdcs`: strings are expected".into())) };
                let e = e.trim();
                if kdc_target(e).is_none() {
                    return Err(CmdError::Params(format!("`kerberosKdcs`: `{e}` isn't a controller (`host` or `host:port`)")));
                }
                kdcs.push(e.to_string());
            }
            k.kdcs = kdcs;
        }
        Some(_) => return Err(CmdError::Params("`kerberosKdcs`: an array of strings is expected".into())),
    }
    let k = k.checked();
    // Nothing was set before and nothing complete is given now: no Kerberos settings kept (the
    // sign-in falls back to NTLM under Negotiate as it did without them).
    if k.incomplete() && !had_existing {
        return Ok(Some(None));
    }
    if matches!(k.security, LogonSecurity::Negotiate | LogonSecurity::Kerberos)
        && !k.session
        && !k.realm.is_empty()
        && let Err(problem) = kerberos_name(username, &k.realm)
    {
        return Err(CmdError::Params(format!("the user name isn't of the realm {} ({problem:?}): use REALM\\user or user@REALM", k.realm)));
    }
    Ok(Some(Some(k)))
}

/// An account that signs in with this computer's session, as it's about to be saved or checked:
/// a password given with it is refused rather than left unused, and so is an address in plain
/// `http://` (the ticket goes over a secure connection only).
pub(super) fn session_checked(config: &AccountConfig, password: Option<&quatrelle_model::Secret>) -> Result<(), CmdError> {
    if !config.signs_in_with_session() {
        return Ok(());
    }
    if password.is_some_and(|p| !p.0.is_empty()) {
        return Err(CmdError::Params(NO_PASSWORD.into()));
    }
    let ews = config.ews.as_deref().unwrap_or_default();
    let secure = ews.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"));
    if ews != quatrelle_model::EWS_AUTODISCOVER && !secure {
        return Err(CmdError::Params("signing in with this computer's session needs an https address".into()));
    }
    Ok(())
}

/// Said when a password is given for such an account.
pub(super) const NO_PASSWORD: &str = "this account signs in with this computer's session: it takes no password";
