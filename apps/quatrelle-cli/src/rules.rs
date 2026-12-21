// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! `quatrelle-cli rules audit [--account X] [--json] [--timeout N]`: the server's rules and the
//! other signals read, and what the rules watch and the fraud watch found in them said.

use std::io::Write;

use quatrelle_engine::Session;
use quatrelle_engine::model::{Event, SyncStatus};
use quatrelle_engine::store::Store;
use serde_json::json;

use crate::{Args, drive, finish, pick_account, print, start};

pub(crate) const RULES_USAGE: &str = "usage: quatrelle-cli rules audit [--account X] [--json] [--timeout N]";

/// The audit run and said: whether a finding is critical (the CLI then ends with 2, for
/// scripts).
pub(crate) fn audit(s: &mut Session, store: &Store, args: &Args) -> Result<bool, String> {
    let account = pick_account(s, args)?;
    let mut pool = start(s, store, &account)?;
    // Queues the read; the answer here is the last audit's.
    s.run("security.rules.audit", &json!({"account": account})).map_err(|e| e.to_string())?;
    let timeout = args.timeout(120);
    let acc = account.clone();
    // Both reads answer: the rules' and the other signals' (whichever comes first).
    let (mut rules_read, mut signals_read) = (false, false);
    let answered = drive(s, &mut pool, timeout, |e| {
        match e {
            Event::ServerRules { account, .. } if *account == acc => rules_read = true,
            Event::SignalsFetched { account, .. } if *account == acc => signals_read = true,
            Event::Status { status: SyncStatus::NeedsPassword { error }, .. } => return Some(Err(format!("sign-in failed: {error}"))),
            Event::Status { status: SyncStatus::NeedsTrust { site }, .. } => {
                return Some(Err(format!("{site} isn't allowed for this account")));
            }
            _ => {}
        }
        (rules_read && signals_read).then_some(Ok(()))
    });
    // The account's thread is waited for before the CLI ends, whatever the answer.
    finish(pool);
    answered?;
    let report = s.run("security.rules.audit", &json!({"account": account})).map_err(|e| e.to_string())?;
    // The fraud watch's findings (bank account numbers, vanished messages) too.
    let fraud = s.run("security.fraud.report", &json!({"account": account})).map_err(|e| e.to_string())?;
    if args.flag("--json") {
        let mut report = report.clone();
        report["fraud"] = fraud.clone();
        print(&report);
    } else {
        outln!("account {account}: {} rules on the server, watch {}", report["rules"], report["state"]);
        if let Some(err) = report["lastError"].as_str() {
            outln!("  last error: {err}");
        }
        let findings = report["findings"].as_array().cloned().unwrap_or_default();
        for f in &findings {
            outln!(
                "  {} {} \"{}\": {}",
                f["severity"].as_str().unwrap_or("?"),
                f["change"].as_str().unwrap_or("?"),
                f["ruleName"].as_str().unwrap_or(""),
                f["reasons"]
            );
        }
        if let Some(states) = report["signalStates"].as_object() {
            for (signal, state) in states {
                outln!("  signal {signal}: {state}");
            }
        }
        let signal_findings = report["signalFindings"].as_array().cloned().unwrap_or_default();
        for f in &signal_findings {
            outln!(
                "  {} {} [{}] {}",
                f["severity"].as_str().unwrap_or("?"),
                f["change"].as_str().unwrap_or("?"),
                f["signal"].as_str().unwrap_or(""),
                f["reason"]
            );
        }
        let fraud_findings = fraud["findings"].as_array().cloned().unwrap_or_default();
        for f in &fraud_findings {
            outln!("  {} fraud: {}", f["severity"].as_str().unwrap_or("?"), f["kind"]);
        }
        for v in fraud["vanished"].as_array().into_iter().flatten() {
            outln!("  vanished: {} from {}", v["at"], v["folder"]);
        }
        if findings.is_empty() && signal_findings.is_empty() && fraud_findings.is_empty() {
            outln!("  no finding");
        }
    }
    // A Critical finding means a non-zero exit, for scripts.
    let critical = |fs: &serde_json::Value| fs.as_array().is_some_and(|fs| fs.iter().any(|f| f["severity"] == "critical"));
    Ok(critical(&report["findings"]) || critical(&report["signalFindings"]) || critical(&fraud["findings"]))
}
