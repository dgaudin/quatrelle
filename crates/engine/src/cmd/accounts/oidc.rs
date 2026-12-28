// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's own sign-in page (OpenID Connect): the `oidcIssuer` / `oidcClientId`
//! pair as `account.add` and `account.update` take it — both or neither, on an Exchange
//! server's account; and `account.findSignInPage`, which looks for the page an address's Exchange
//! server announces.

use super::*;
use quatrelle_model::addr::sign_in_page::{OIDC_CLIENT_ID, page_shown};

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec::new("account.findSignInPage", "Find the organisation's sign-in page", "File › Accounts", find_sign_in_page).params(
        r#"{"email": string, "again"?: bool} or {"stop": true}: asks the address's Exchange server which page its organisation signs in on (OpenID Connect), with no credential and without the address, and the page itself nothing; asks once, or anew with "again"; call again for the answer: {"pending": true}, {"found": false}, or {"found": true, "issuer", "clientId" (the one usually registered), "host", "off"?: the address's domain when the page isn't on it, "imitates": bool}. Nothing is set: account.add or account.update takes the pair. "stop" leaves the search under way"#,
    ).asks()]
}

/// `account.findSignInPage`: the answer when it's known, else the search begun.
fn find_sign_in_page(s: &mut Session, v: &Value) -> CmdResult {
    if p::bool(v, "stop") == Some(true) {
        s.stop_finding_sign_in_page();
        return Ok(json!({}));
    }
    let email = p::req_str(v, "email")?.trim().to_ascii_lowercase();
    if !quatrelle_model::addr::is_valid_email(&email) {
        return Err(CmdError::Params(format!("`{email}` is not an email address")));
    }
    let again = p::bool(v, "again") == Some(true);
    if s.sign_in_page_sought() == Some(email.as_str()) {
        return Ok(json!({"pending": true}));
    }
    match s.sign_in_page(&email).filter(|_| !again) {
        Some(Some(issuer)) => {
            let Some(shown) = page_shown(&email, issuer) else { return Ok(json!({"found": false})) };
            Ok(json!({"found": true, "issuer": issuer, "clientId": OIDC_CLIENT_ID, "host": shown.host, "off": shown.off, "imitates": shown.imitates}))
        }
        Some(None) => Ok(json!({"found": false})),
        None => {
            s.find_sign_in_page(&email);
            Ok(json!({"pending": true}))
        }
    }
}

/// `oidcIssuer` / `oidcClientId`: the organisation's OpenID Connect sign-in page and the public
/// client id, each checked by `valid` (which returns the value to keep). `None` when not given;
/// `Some(None)` when null or empty (none kept).
pub(super) fn oidc_setting(v: &Value, key: &str, valid: fn(&str) -> Option<String>) -> Result<Option<Option<String>>, CmdError> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) => {
            let s = s.trim();
            if s.is_empty() {
                Ok(Some(None))
            } else {
                valid(s).map(|x| Some(Some(x))).ok_or_else(|| CmdError::Params(format!("{key}: `{s}` isn't one")))
            }
        }
        Some(_) => Err(CmdError::Params(format!("{key}: a string is expected"))),
    }
}

/// The pair on `account.add`: both fields checked and returned, and `oauth` becomes `oidc`
/// when they are set — an OpenID Connect account is an Exchange server's, so `ews` is required.
/// One of the two alone is refused: a half pair signs in nowhere.
pub(super) fn oidc_pair_on_add(v: &Value, has_ews: bool, oauth: &mut Option<String>) -> Result<(Option<String>, Option<String>), CmdError> {
    let issuer = oidc_setting(v, "oidcIssuer", |s| {
        let t = quatrelle_model::oidc_issuer_typed(s);
        quatrelle_model::valid_oidc_issuer(&t).then_some(t)
    })?
    .flatten();
    let client = oidc_setting(v, "oidcClientId", |s| quatrelle_model::valid_oidc_client_id(s).then(|| s.to_string()))?.flatten();
    if client.is_some() && issuer.is_none() {
        return Err(CmdError::Params("`oidcIssuer` goes with `oidcClientId`".into()));
    }
    if issuer.is_some() {
        if client.is_none() {
            return Err(CmdError::Params("`oidcClientId` goes with `oidcIssuer`".into()));
        }
        // An OpenID Connect account is an Exchange server's: IMAP has no `Bearer` to carry.
        if !has_ews {
            return Err(CmdError::Params("`oidcIssuer`/`oidcClientId` need `ews`: an OpenID Connect account is an Exchange server's".into()));
        }
        *oauth = Some("oidc".to_string());
    }
    Ok((issuer, client))
}

/// The pair on `account.update`, applied to the account: both set, the account signs in on that
/// page (`oauth` becomes `oidc`). Both null or empty: an OIDC account goes back to its password
/// (`oauth` removed, the pair cleared — the sign-in kept is forgotten and the password asked
/// again, `Session` does that); any other provider keeps its mode. One alone: refused. An OIDC
/// account is an Exchange server's, with a complete checked pair.
pub(super) fn oidc_pair_on_update(v: &Value, c: &mut AccountConfig) -> Result<(), CmdError> {
    let issuer = oidc_setting(v, "oidcIssuer", |s| {
        let t = quatrelle_model::oidc_issuer_typed(s);
        quatrelle_model::valid_oidc_issuer(&t).then_some(t)
    })?;
    let client = oidc_setting(v, "oidcClientId", |s| quatrelle_model::valid_oidc_client_id(s).then(|| s.to_string()))?;
    match (issuer, client) {
        (Some(i), Some(k)) => match (i, k) {
            (Some(i), Some(k)) => {
                c.oidc_issuer = Some(i);
                c.oidc_client_id = Some(k);
                c.oauth = Some("oidc".into());
            }
            (None, None) => {
                c.oidc_issuer = None;
                c.oidc_client_id = None;
                // Only an OIDC account goes back to its password: another provider (microsoft,
                // google) keeps its mode, a script sending the two nulls must not turn the
                // account into a password one that can no longer sign in.
                if c.oauth.as_deref() == Some("oidc") {
                    c.oauth = None;
                }
            }
            _ => return Err(CmdError::Params("`oidcIssuer` and `oidcClientId` go together: both set, or both null".into())),
        },
        (None, None) => {}
        _ => return Err(CmdError::Params("`oidcIssuer` and `oidcClientId` go together: both set, or both null".into())),
    }
    // An OpenID Connect account is an Exchange server's, with a complete checked pair.
    if c.oauth.as_deref() == Some("oidc") {
        if c.ews.is_none() {
            return Err(CmdError::Params("an OpenID Connect account needs an Exchange server (`ews`)".into()));
        }
        if c.oidc().is_none() {
            return Err(CmdError::Params("an OpenID Connect account needs a checked `oidcIssuer` and `oidcClientId`".into()));
        }
    }
    Ok(())
}
