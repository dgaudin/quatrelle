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
            errln!("{}", line(&stamp(), r.level(), r.target(), &r.args().to_string()));
        }
    }
    fn flush(&self) {}
}

/// A log line as the CLI writes it: when (the local time), how serious, where from, what.
fn line(stamp: &str, level: log::Level, target: &str, msg: &str) -> String {
    format!("{stamp} [{level}] {target}: {msg}")
}

thread_local! {
    /// Whether this thread is finding the system's time zone for a log line: a line the time
    /// zone library logs meanwhile (its zone not found) takes UTC, never looks for it again (and
    /// again, without end).
    static FINDING_ZONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Now, as `14:03:07.250` (the local time, to the millisecond: how soon a server's answer comes
/// is a matter of a few hundred).
fn stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = i64::try_from(now.as_secs()).unwrap_or(0);
    let offset = if FINDING_ZONE.replace(true) {
        0
    } else {
        let offset = jiff::Timestamp::from_second(secs).map_or(0, |at| i64::from(jiff::tz::TimeZone::system().to_offset(at).seconds()));
        FINDING_ZONE.set(false);
        offset
    };
    stamp_at(secs, now.subsec_millis(), offset)
}

/// `secs` (Unix seconds and `millis`) as `HH:MM:SS.mmm`, `offset` seconds from UTC.
fn stamp_at(secs: i64, millis: u32, offset: i64) -> String {
    let t = secs.saturating_add(offset).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}.{:03}", t / 3600, t % 3600 / 60, t % 60, millis.min(999))
}

/// The words for a sign-in with this computer's session that didn't work (`session: <problem>`,
/// as the network side names it), or `None` for any other error.
pub(crate) fn session_said(error: &str) -> Option<&'static str> {
    Some(match error.strip_prefix("session: ")? {
        "NoTicket" if cfg!(windows) => "this computer's session has no Kerberos ticket: sign in to Windows with your domain account",
        "NoTicket" => "this computer's session has no Kerberos ticket: get one with kinit",
        "NoKdc" => "your organisation's domain didn't answer: check that this computer is on its network",
        "Skew" => "this computer's clock and the domain's are too far apart",
        "Unsupported" => "this computer can't sign in with its session (on Linux, install krb5-libs or libgssapi-krb5-2)",
        "AccountLocked" => "your organisation's domain refuses this computer's session: its password was changed elsewhere, or the account is locked",
        "NoServiceName" => "your organisation's domain doesn't know this Exchange server",
        "TicketRefused" => "the Exchange server refused this computer's session",
        _ => "signing in with this computer's session didn't work",
    })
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
            SyncStatus::Error { error } => format!("error: {}", session_said(error).unwrap_or(error)),
            SyncStatus::Offline => return None,
        },
        // A calendar's discovery stopped at another site: the mail goes on, and nothing else says it.
        Event::TrustAsked { site, .. } => format!("{site} isn't allowed for this account"),
        Event::Notice { message, .. } => format!("note: {message}"),
        Event::MailingWaits { error, .. } => format!("a mail merge waits: {error}"),
        Event::OpFailed { op, .. } if op.is_tidying() => return None,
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
    use quatrelle_engine::model::job::Op;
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

    /// Each log line starts with the local time, to the millisecond.
    #[test]
    fn a_log_line_starts_with_the_local_time() {
        // 2026-12-21 13:05:09 UTC, an hour east of it.
        let at = 1_797_858_309;
        assert_eq!(stamp_at(at, 42, 3600), "14:05:09.042");
        assert_eq!(stamp_at(at, 999, -14 * 3600), "23:05:09.999", "the day before, west of it");
        let l = line(&stamp(), log::Level::Debug, "quatrelle_net::worker", "rules read");
        let (time, rest) = l.split_once(' ').unwrap();
        assert_eq!(rest, "[DEBUG] quatrelle_net::worker: rules read");
        let b = time.as_bytes();
        assert!(time.len() == 12 && b[2] == b':' && b[5] == b':' && b[8] == b'.', "{time}");
        assert!(time.chars().filter(char::is_ascii_digit).count() == 9, "{time}");
    }

    /// A calendar's discovery stopped at another site says so, as a connection stopped there does.
    #[test]
    fn a_site_to_allow_is_said_however_it_comes() {
        let status = Event::Status { account: "a1".into(), status: SyncStatus::NeedsTrust { site: "icloud.com".into() } };
        let asked = Event::TrustAsked { account: "a1".into(), site: "icloud.com".into() };
        assert_eq!(progress(&status).as_deref(), Some("icloud.com isn't allowed for this account"));
        assert_eq!(progress(&asked), progress(&status));
    }

    /// A deletion refused is said, not Quatrelle's own tidying of Drafts.
    #[test]
    fn a_tidying_that_failed_is_not_said() {
        let failed = |tidy| Event::OpFailed { account: "a1".into(), op: Op::Expunge { keys: Vec::new(), tidy }, error: "no".into() };
        assert_eq!((progress(&failed(true)), progress(&failed(false))), (None, Some("change refused: no".into())));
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

    /// A sign-in with this computer's session that didn't work is said in words with what to do,
    /// never by the name the network side gives it; other errors stay as they came.
    #[test]
    fn a_sessions_trouble_is_said_in_words() {
        let said =
            |error: &str| progress(&Event::Status { account: "a1".into(), status: SyncStatus::Error { error: error.into() } }).unwrap_or_default();
        for problem in ["NoTicket", "NoKdc", "Skew", "Unsupported", "NoServiceName", "AccountLocked", "TicketRefused", "BadAnswer"] {
            let line = said(&format!("session: {problem}"));
            assert!(line.starts_with("error: ") && !line.contains(problem), "{line}");
        }
        assert!(said("session: NoTicket").contains(if cfg!(windows) { "Windows" } else { "kinit" }));
        assert_eq!(said("network: refused"), "error: network: refused");
    }
}
