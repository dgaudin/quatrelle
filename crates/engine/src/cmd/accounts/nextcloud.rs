// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: an account's Nextcloud server and its sign-in (File › Info). The engine only asks:
//! the worker's thread calls Nextcloud and keeps the app password in the keychain, and its
//! answers come back as events ([`Session::nextcloud_of`]). The password a user types never goes
//! anywhere but the job that trades it for an app password: agents may not give one.

use quatrelle_model::Job;
use quatrelle_model::job::Secret;

use super::*;

/// The longest login name and typed password taken in.
const LOGIN_MAX: usize = 255;
const PASSWORD_MAX: usize = 1024;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("nextcloud.settings", "Nextcloud server", "File › Info › Nextcloud", |s, v| {
            let account = named_account(s, v)?;
            s.nextcloud_settings(&account, p::req_str(v, "server")?)
        })
        .params(r#"{"account": string, "server": string (the account's Nextcloud server, its https address: `https://cloud.example.org`; "" for none, which signs out of the one before)} (the server is then asked what it offers)"#)
        .asks(),
        CommandSpec::new("nextcloud.signIn", "Sign in to Nextcloud", "File › Info › Nextcloud", sign_in)
            .params(r#"{"account": string} (opens the browser on the server's sign-in page; who signed in comes back after)"#)
            .asks(),
        CommandSpec::new("nextcloud.cancelSignIn", "Stop signing in to Nextcloud", "File › Info › Nextcloud", |s, v| {
            let account = named_account(s, v)?;
            s.nextcloud.accounts.entry(account.clone()).or_default().signing_in = false;
            s.push_job(Job::NextcloudCancelSignIn { account });
            Ok(json!({}))
        })
        .params(r#"{"account": string} (stops waiting for the browser)"#),
        CommandSpec::new("nextcloud.signInPassword", "Sign in to Nextcloud with a password", "File › Info › Nextcloud", sign_in_password)
            .params(r#"{"account": string, "login": string, "password": string} (the window's own, never an agent's: what the user typed, traded at once for an app password and never kept)"#)
            .asks(),
        CommandSpec::new("nextcloud.signOut", "Sign out of Nextcloud", "File › Info › Nextcloud", |s, v| {
            let account = named_account(s, v)?;
            s.nextcloud_sign_out(&account)
        })
        .params(r#"{"account": string} (the app password is revoked on the server and forgotten here)"#)
        .asks(),
    ]
}

/// The account named, which must be there.
fn named_account(s: &Session, v: &Value) -> Result<String, CmdError> {
    let id = p::req_str(v, "account")?;
    if s.account(id).is_none() {
        return Err(CmdError::Params(format!("no account `{id}`")));
    }
    Ok(id.to_string())
}

/// The account's settings, when it has a Nextcloud server.
fn with_server(s: &Session, account: &str) -> Result<AccountConfig, CmdError> {
    s.account(account)
        .map(|a| a.config.clone())
        .filter(|c| c.nextcloud.is_some())
        .ok_or_else(|| CmdError::Disabled("set the account's Nextcloud server in File › Info first".into()))
}

/// A sign-out of the account not answered yet: no sign-in starts, or the sign-out would forget
/// (and revoke at the server it left) the app password the sign-in keeps.
fn not_signing_out(s: &Session, account: &str) -> Result<(), CmdError> {
    if s.nextcloud_of(account).is_some_and(|n| n.signing_out > 0) {
        return Err(CmdError::Disabled("still signing out of Nextcloud: sign in again once that's done".into()));
    }
    Ok(())
}

fn sign_in(s: &mut Session, v: &Value) -> CmdResult {
    let account = named_account(s, v)?;
    let config = with_server(s, &account)?;
    not_signing_out(s, &account)?;
    let n = s.nextcloud.accounts.entry(account).or_default();
    if n.signing_in {
        return Err(CmdError::Disabled("already signing in to Nextcloud: finish in the browser, or stop".into()));
    }
    n.signing_in = true;
    n.error = None;
    s.push_job(Job::NextcloudSignIn { account: config });
    Ok(json!({}))
}

fn sign_in_password(s: &mut Session, v: &Value) -> CmdResult {
    let account = named_account(s, v)?;
    let login = p::req_str(v, "login")?.trim();
    if login.is_empty() || login.chars().count() > LOGIN_MAX {
        return Err(CmdError::Params("type the login the Nextcloud server knows you by".into()));
    }
    // The password is never said back, whatever it is.
    let password = p::str(v, "password").filter(|x| !x.is_empty() && x.len() <= PASSWORD_MAX);
    let Some(password) = password else { return Err(CmdError::Params("type the password".into())) };
    let config = with_server(s, &account)?;
    not_signing_out(s, &account)?;
    // A sign-in waiting for the browser stops: the worker stops it as this one starts.
    let n = s.nextcloud.accounts.entry(account).or_default();
    n.signing_in = false;
    n.error = None;
    s.push_job(Job::NextcloudSignInPassword { account: config, login: login.to_string(), password: Secret(password.to_string()) });
    Ok(json!({}))
}
