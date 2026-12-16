// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the CLI says besides a command's own output: the log on stderr, a line for each event
//! a command waiting on the network hears, and a sender warning in a line.

use std::io::Write;

use quatrelle_engine::model::{Event, SyncStatus};
use serde_json::Value;

/// A minimal logger: `RUST_LOG=debug` (or `info`, `quatrelle_net=debug`, …) shows the workers'
/// log lines on stderr. Without it, warnings and errors only: a command's own output stays
/// what it was.
pub(crate) struct CliLogger;

/// Whether a line is written, given `RUST_LOG`'s value (`want`). What the Kerberos libraries
/// say (`sspi`, `picky`) and Client Push's WebSocket library (`tungstenite`) never goes below the
/// warnings, whatever `want` says: at the trace level they write what they return, keys
/// included, and the frames sent, payload and all.
fn wanted(want: &str, target: &str, level: log::Level) -> bool {
    if target.starts_with("sspi") || target.starts_with("picky") || target.starts_with("tungstenite") {
        return level <= log::Level::Warn;
    }
    if want.is_empty() {
        return level <= log::Level::Warn;
    }
    for part in want.split(',') {
        let (t, l) = match part.split_once('=') {
            Some((t, l)) => (t.trim(), l.trim().to_ascii_lowercase()),
            None => ("", part.trim().to_ascii_lowercase()),
        };
        let max = match l.as_str() {
            "error" => log::LevelFilter::Error,
            "warn" => log::LevelFilter::Warn,
            "info" => log::LevelFilter::Info,
            "debug" => log::LevelFilter::Debug,
            "trace" => log::LevelFilter::Trace,
            "off" => log::LevelFilter::Off,
            _ => continue,
        };
        if (t.is_empty() || target.starts_with(t)) && level <= max {
            return true;
        }
    }
    false
}

impl log::Log for CliLogger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        wanted(&std::env::var("RUST_LOG").unwrap_or_default(), m.target(), m.level())
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            errln!("[{}] {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

/// What a command that waits on the network says about an event, on stderr.
pub(crate) fn progress(e: &Event) -> Option<String> {
    Some(match e {
        Event::Status { status, .. } => match status {
            SyncStatus::Connecting => "connecting…".to_string(),
            SyncStatus::Syncing { folder } => format!("updating {}…", quatrelle_engine::model::utf7::decode(folder)),
            SyncStatus::Online { .. } => "up to date".to_string(),
            SyncStatus::NeedsPassword { error } => format!("sign-in failed: {error}"),
            SyncStatus::NeedsTrust { site } => format!("{site} isn't allowed for this account"),
            SyncStatus::Error { error } => format!("error: {error}"),
            SyncStatus::Offline => return None,
        },
        // A calendar's discovery stopped at another site: the mail goes on, and nothing else says it.
        Event::TrustAsked { site, .. } => format!("{site} isn't allowed for this account"),
        Event::Notice { message, .. } => format!("note: {message}"),
        Event::OpFailed { error, .. } => format!("change refused: {error}"),
        Event::DavSynced { account, sync } => {
            if sync.errors.is_empty() && sync.pushed_events.is_empty() && sync.pushed_cards.is_empty() {
                return None;
            }
            let mut s = format!("dav {account}: {} pushed", sync.pushed_events.len() + sync.pushed_cards.len() + sync.pushed_notes.len());
            for e in &sync.errors {
                s.push_str(&format!("; error: {e}"));
            }
            s
        }
        _ => return None,
    })
}

/// A sender warning (`message.read`'s `warning`) said in a line.
pub(crate) fn sender_warning_text(w: &Value) -> String {
    let f = |k: &str| w[k].as_str().unwrap_or("").to_string();
    match w["kind"].as_str().unwrap_or("") {
        "lookalike" => format!("this comes from {}, which looks like {} but isn't it.", f("domain"), f("like")),
        "nameShowsOther" => format!("the sender's name shows {}, but this comes from {}.", f("shown"), f("real")),
        "nameOfKnownPerson" => format!("you know {} as {}, but this comes from {}.", f("name"), f("known"), f("real")),
        "signatureShowsOther" => format!("the signature gives {}, but this comes from {}.", f("shown"), f("real")),
        other => format!("the sender doesn't add up ({}).", other.chars().take(40).collect::<String>()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `RUST_LOG=trace` does not write what `sspi` and `picky` trace (their returned values hold keys).
    #[test]
    fn the_kerberos_libraries_stay_at_warnings() {
        use log::Level::{Error, Trace, Warn};
        assert!(wanted("trace", "quatrelle_net::worker", Trace));
        assert!(!wanted("trace", "sspi::kerberos", Trace));
        assert!(!wanted("sspi=trace", "sspi::kerberos::client::generators", Trace));
        assert!(!wanted("trace", "picky_krb::crypto", log::Level::Debug));
        assert!(wanted("trace", "sspi::kerberos", Warn) && wanted("trace", "picky_krb", Error));
        assert!(!wanted("", "quatrelle_net", log::Level::Info) && wanted("", "quatrelle_net", Warn));
    }

    /// `RUST_LOG=trace` does not write what `tungstenite` traces (the frames it sends, payload and all).
    #[test]
    fn tungstenite_stays_at_warnings() {
        use log::Level::{Trace, Warn};
        assert!(!wanted("trace", "tungstenite::protocol", Trace));
        assert!(!wanted("tungstenite=trace", "tungstenite::protocol", log::Level::Debug));
        assert!(wanted("trace", "tungstenite::protocol", Warn));
    }

    /// A calendar's discovery stopped at another site says so, as a connection stopped there does.
    #[test]
    fn a_site_to_allow_is_said_however_it_comes() {
        let status = Event::Status { account: "a1".into(), status: SyncStatus::NeedsTrust { site: "icloud.com".into() } };
        let asked = Event::TrustAsked { account: "a1".into(), site: "icloud.com".into() };
        assert_eq!(progress(&status).as_deref(), Some("icloud.com isn't allowed for this account"));
        assert_eq!(progress(&asked), progress(&status));
    }

    /// Each sender warning `message.read` gives is said in a line, one not known yet too.
    #[test]
    fn sender_warnings_are_said() {
        let w = json!({"kind": "nameOfKnownPerson", "name": "Ana Exemple", "known": "ana@corp.example", "real": "ana.exemple.fictive@gmail.com"});
        assert_eq!(sender_warning_text(&w), "you know Ana Exemple as ana@corp.example, but this comes from ana.exemple.fictive@gmail.com.");
        let w = json!({"kind": "signatureShowsOther", "shown": "corp.example", "real": "ana.exemple.fictive@gmail.com"});
        assert_eq!(sender_warning_text(&w), "the signature gives corp.example, but this comes from ana.exemple.fictive@gmail.com.");
        assert_eq!(sender_warning_text(&json!({"kind": 5})), "the sender doesn't add up ().");
    }
}
