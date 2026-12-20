// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: S/MIME (File › Info › Security), and how the message being written is signed and
//! encrypted, with S/MIME or OpenPGP.

use super::*;
use crate::Scheme;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("security.import", "Import certificate", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            let password = p::str(v, "password").unwrap_or_default().to_string();
            if p::bool(v, "kept") == Some(true) {
                return s.import_identity_data(&account, Vec::new(), &password);
            }
            if let Some(data) = p::bytes(v, "data", 1 << 20)? {
                return s.import_identity_data(&account, data, &password);
            }
            let path = p::req_str(v, "path")?.trim().to_string();
            s.import_identity(&account, &path, &password)
        })
        .params(
            r#"{"path": string (a .p12 or .pfx file), "data"?: [bytes] (the file itself, in place of path), "kept"?: bool (the one the browser keeps, unlocked), "password"?: string, "account"?: string}"#,
        ).asks(),
        CommandSpec::new("security.findKeys", "Use a smart card", "File › Info › Security", |s, v| {
            let module = if p::bool(v, "keychain") == Some(true) { None } else { Some(p::req_str(v, "module")?.to_string()) };
            s.find_held_keys(module, p::str(v, "pin").map(str::to_string))
        })
        .params(r#"{"module"?: string (the card's PKCS #11 module: a .dll, .so or .dylib), "keychain"?: bool (the system's keychain instead: macOS), "pin"?: string}"#).asks_when(|_, v| v.get("module").is_some()),
        CommandSpec::new("security.useKey", "Use this certificate", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            let index = p::u64(v, "index").ok_or_else(|| CmdError::Params("`index`: which certificate security.findKeys found".into()))?;
            s.use_held_key(&account, usize::try_from(index).unwrap_or(usize::MAX), p::str(v, "pin").map(str::to_string))
        })
        .params(r#"{"index": number (of what security.findKeys found), "pin"?: string (the card's, given again: the search's isn't kept), "account"?: string}"#).asks(),
        CommandSpec::new("security.forget", "Remove certificate", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            match p::str(v, "older") {
                Some(fingerprint) => s.forget_older_identity(&account, fingerprint),
                None => s.forget_identity(&account),
            }
        })
        .params(r#"{"older"?: string (an older certificate's SHA-256, AB:CD:…, from security.certificates; else the one in use), "account"?: string}"#).asks(),
        CommandSpec::new("security.useOlder", "Use for sending", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            s.use_older_identity(&account, p::req_str(v, "older")?)
        })
        .params(r#"{"older": string (an older certificate's SHA-256, from security.certificates), "account"?: string}"#).asks(),
        CommandSpec::new("security.certificates", "Certificates", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            let show = |i: quatrelle_smime::CertInfo| {
                json!({ "name": i.name, "emails": i.emails, "issuer": i.issuer, "notBefore": i.not_before, "notAfter": i.not_after, "fingerprint": i.fingerprint })
            };
            Ok(json!({ "inUse": s.identity(&account).map(show), "older": s.older_identities(&account).into_iter().map(show).collect::<Vec<_>>() }))
        })
        .params(r#"{"account"?: string}"#),
        CommandSpec::new("security.defaults", "Sign or encrypt new messages", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            s.set_smime_defaults(&account, p::bool(v, "sign"), p::bool(v, "encrypt"), p::bool(v, "keepSubject"))
        })
        .params(r#"{"sign"?: bool, "encrypt"?: bool, "keepSubject"?: bool (encrypted mail shows its subject on the way, not "[...]"), "account"?: string}"#).asks(),
        CommandSpec::new("compose.security", "Sign and encrypt", "Message › Options", |s, v| {
            let c = s.compose.as_ref().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            let (smime, pgp) = (s.identity(&c.account).is_some(), s.pgp_active(&c.account));
            let wants = p::bool(v, "sign") == Some(true) || p::bool(v, "encrypt") == Some(true);
            if wants && !smime && !pgp {
                return Err(CmdError::Disabled("import a certificate or make an OpenPGP key for the account first (File › Info › Security)".into()));
            }
            let scheme = match p::str(v, "scheme") {
                None => None,
                Some("auto") => Some(Scheme::Auto),
                Some("smime") if smime => Some(Scheme::Smime),
                Some("pgp") if pgp => Some(Scheme::Pgp),
                Some("smime") => return Err(CmdError::Disabled("this account has no certificate".into())),
                Some("pgp") => return Err(CmdError::Disabled("this account has no OpenPGP key".into())),
                Some(other) => return Err(CmdError::Params(format!("`scheme`: auto, smime or pgp (not `{other}`)"))),
            };
            let c = s.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
            if let Some(on) = p::bool(v, "sign") {
                c.sign = on;
            }
            if let Some(on) = p::bool(v, "encrypt") {
                c.encrypt = on;
                // Chosen: it no longer follows the recipients.
                c.encrypt_auto = false;
            }
            if let Some(sc) = scheme {
                c.scheme = sc;
            }
            let (sign, encrypt, chosen) = (c.sign, c.encrypt, c.scheme);
            let uses = s.compose.as_ref().and_then(|c| s.scheme_for(c));
            Ok(json!({ "sign": sign, "encrypt": encrypt, "scheme": chosen, "uses": uses }))
        })
        .params(r#"{"sign"?: bool, "encrypt"?: bool, "scheme"?: "auto" | "smime" | "pgp" (with both a certificate and an OpenPGP key: which one; auto, the one every recipient can receive, or a reply's)}"#).asks(),
        CommandSpec::new("compose.encryption", "Can it be encrypted?", "Message › Options", |s, _| {
            if s.compose.is_none() {
                return Err(CmdError::Disabled("no message is being written".into()));
            }
            let reach = s.encryption_reach();
            let encrypt = s.compose.as_ref().is_some_and(|c| c.encrypt);
            Ok(match reach {
                None => json!({ "can": false, "setUp": false, "missing": [], "encrypt": encrypt }),
                Some(r) => {
                    let short: Vec<_> = r.short.iter().map(|(email, bits)| json!({"email": email, "bits": bits})).collect();
                    json!({ "can": r.everyone(), "setUp": true, "scheme": r.scheme, "missing": r.missing, "short": short, "recipients": r.recipients, "encrypt": encrypt })
                }
            })
        })
        .params("{}"),
        CommandSpec::new("compose.attachPublicKey", "Attach my public key", "Message › Options", |s, _| s.attach_public_key()).params("{}"),
        CommandSpec::new("security.rules.audit", "Audit the server's mail rules", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            s.watch_report(&account)
        })
        .params(r#"{"account"?: string} (default: the current one; a fresh read is queued, the answer is the last audit's state and findings)"#),
        CommandSpec::new("security.rules.accept", "Accept the rules as they are", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            s.watch_accept(&account)
        })
        .params(r#"{"account"?: string} (« this is me »: the rules as last read become the baseline the audit compares to)"#).asks(),
        CommandSpec::new("security.rules.trustedDomains", "Trusted domains of the account", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            let domains = v
                .get("domains")
                .and_then(|d| serde_json::from_value::<Vec<String>>(d.clone()).ok())
                .ok_or_else(|| CmdError::Params("`domains` is required: a list of domains".into()))?;
            s.watch_set_trusted(&account, domains)
        })
        .params(r#"{"domains": [string], "account"?: string} (extra domains of the organisation, so a rule forwarding within them isn't reported)"#).asks(),
        CommandSpec::new("security.rules.journal", "The rule watch's audit journal", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            s.watch_journal_report(&account)
        })
        .params(r#"{"account"?: string}"#),
        CommandSpec::new("security.watch.rules", "Watch the server's rules for signs of a compromised mailbox", "File › Info › Security", |s, v| {
            s.set_watch_server_rules(p::bool(v, "on"))
        })
        .params(r#"{"on"?: bool} (on by default; without `on`, the current value is returned; the periodic read stops, an explicit audit still works)"#).asks(),
        CommandSpec::new("security.watch.fraud", "Watch bank account numbers and vanished messages", "File › Info › Security", |s, v| {
            s.set_watch_fraud(p::bool(v, "on"))
        })
        .params(r#"{"on"?: bool} (on by default; without `on`, the current value is returned)"#).asks(),
        CommandSpec::new("security.fraud.report", "The fraud watch's findings (bank account numbers, vanished messages)", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            Ok(s.fraud_snapshot(&account))
        })
        .params(r#"{"account"?: string} (the findings and vanishings kept for the account; nothing is queued)"#),
        CommandSpec::new("security.rules.associatedRules", "Read the Inbox's hidden rule items (experimental)", "File › Info › Security", |s, v| {
            let account = account_param(s, v)?;
            let on = p::bool(v, "on").unwrap_or(true);
            s.watch_set_associated(&account, on)
        })
        .params(r#"{"on"?: bool (default true), "account"?: string} (FindItem Traversal=Associated for IPM.Rule.*; off by default)"#)
        // Off, the rules the server hides are no longer watched.
        .asks_when(|_, v| p::bool(v, "on") == Some(false)),
    ]
}
