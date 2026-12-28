// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! `account.check`: an account's settings checked before it's added or saved, as Connect and
//! Save in its windows do, so a mistake is said there rather than after.

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![CommandSpec::new("account.check", "Check account settings", "File › Accounts", check_account).params(
        r#"{…account.add's params} or {"account": string, …account.update's params, "password"?: string (a new one; else the one kept)}: each server signed in to once, nothing sent or kept; returns {"check": number}, and the session's account check says how it went"#,
    )
    // It signs in with the password kept, to the servers the params name.
    .asks(),
    CommandSpec::new("account.stopCheck", "Stop checking account settings", "File › Accounts", |s, _| {
        s.stop_account_check();
        Ok(json!({}))
    })
    .params("{}: leaves the check under way: its sign-in page isn't waited for any more")]
}

fn check_account(s: &mut Session, v: &Value) -> CmdResult {
    let (config, password, smtp_password) = if p::str(v, "account").is_some() {
        let (config, smtp_password) = updated_account(s, v)?;
        let password = p::secret(v, "password").filter(|p| !p.0.is_empty());
        (config, password, smtp_password)
    } else {
        let NewAccount { config, password, smtp_password, .. } = new_account(s, v)?;
        (config, password, smtp_password)
    };
    // A page signs in: a password typed before it was chosen goes no further.
    let password = password.filter(|_| config.oauth.as_deref() != Some("oidc"));
    let check = s.check_settings(config, password, smtp_password);
    Ok(json!({"check": check}))
}
