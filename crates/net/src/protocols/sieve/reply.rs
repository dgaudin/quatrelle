// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How our script sends the automatic replies (issue #330): when, to the second, in UTC, so the
//! server's own clock and zone don't move them; how often to one sender; for which of the
//! account's addresses; and never to lists or bulk mail.

use quatrelle_model::job::Vacation;

use super::sieve_str;

/// Days before a sender is answered again (RFC 5230 `:days`: its default, and SOGo's). It was one,
/// a reply a day to someone writing every day.
pub(super) const DAYS: u32 = 7;

/// The most addresses named.
const MAX_ADDRESSES: usize = 50;

/// Bulk mail, as Quatrelle tells it (`mime::is_bulk`): a list's headers, a precedence of bulk,
/// list or junk, mail sent automatically, or from a no-reply address. Automatic replies never
/// answer it, whatever the server skips by itself (Pigeonhole answers a no-reply sender). Base
/// Sieve only (RFC 5228): no extension to ask for.
pub(super) const BULK: &str = "anyof(exists \"list-id\", exists \"list-unsubscribe\", header :is \"precedence\" [\"bulk\", \"list\", \"junk\"], \
     allof(exists \"auto-submitted\", not header :is \"auto-submitted\" \"no\"), \
     address :localpart :is \"from\" [\"noreply\", \"no-reply\", \"donotreply\"])";

/// The `vacation` action: its interval, the account's `addresses` (mail to any is answered: the
/// server answers only mail naming the address it was delivered to otherwise, so an alias's got
/// none), its subject and its text. No `:from`: the server replies from the address written to.
pub(super) fn action(v: &Vacation, addresses: &[String]) -> String {
    let mut named: Vec<String> = Vec::new();
    for a in addresses.iter().take(MAX_ADDRESSES.saturating_mul(4)).map(|a| a.trim().to_ascii_lowercase()) {
        let fits = a.contains('@') && a.len() <= 320 && !a.chars().any(|c| c.is_control() || c.is_whitespace());
        if fits && !named.contains(&a) && named.len() < MAX_ADDRESSES {
            named.push(a);
        }
    }
    let addresses =
        if named.is_empty() { String::new() } else { format!(":addresses [{}] ", named.iter().map(|a| sieve_str(a)).collect::<Vec<_>>().join(", ")) };
    let subject = if v.subject.trim().is_empty() { String::new() } else { format!(":subject {} ", sieve_str(v.subject.trim())) };
    format!("vacation :days {DAYS} {addresses}{subject}{};\r\n", sieve_str(&v.text))
}

/// A test that the moment `t` has come (`after`), or hasn't yet: `currentdate` in UTC (RFC 5260,
/// `:zone "+0000"`), its day, then its time on that day (`date` and `time` compare as text).
pub(super) fn moment_test(t: i64, after: bool) -> String {
    let day = sieve_str(&quatrelle_model::dates::day_string(t.div_euclid(86_400)));
    let s = t.rem_euclid(86_400);
    let time = sieve_str(&format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60));
    let (beyond, on) = if after { ("gt", "ge") } else { ("lt", "lt") };
    let now = "currentdate :zone \"+0000\"";
    format!("anyof({now} :value \"{beyond}\" \"date\" {day}, allof({now} \"date\" {day}, {now} :value \"{on}\" \"time\" {time}))")
}

#[cfg(test)]
mod tests {
    use super::super::{Settings, read_script, script};
    use quatrelle_model::job::Vacation;

    /// Friday 14:00 to Monday 08:30:05 (UTC): the day after the first, or that day from its time;
    /// the day before the last, or that day before its time. The days aren't tested as well.
    #[test]
    fn times_of_day_are_tested_to_the_second_in_utc() {
        let v = Vacation {
            enabled: true,
            text: "Away".into(),
            from: Some("2026-12-04".into()),
            until: Some("2026-12-07".into()),
            starts: Some("2026-12-04T14:00:00Z".into()),
            ends: Some("2026-12-07T08:30:05Z".into()),
            ..Default::default()
        };
        let s = script(&Settings { vacation: v.clone(), ..Default::default() }, None, &[]);
        assert!(s.contains(r#"require ["vacation", "date", "relational"];"#), "{s}");
        assert!(
            s.contains(
                r#"anyof(currentdate :zone "+0000" :value "gt" "date" "2026-12-04", allof(currentdate :zone "+0000" "date" "2026-12-04", currentdate :zone "+0000" :value "ge" "time" "14:00:00"))"#
            ),
            "{s}"
        );
        assert!(
            s.contains(
                r#"anyof(currentdate :zone "+0000" :value "lt" "date" "2026-12-07", allof(currentdate :zone "+0000" "date" "2026-12-07", currentdate :zone "+0000" :value "lt" "time" "08:30:05"))"#
            ),
            "{s}"
        );
        assert!(!s.contains(r#":value "ge" "date""#), "the days aren't tested as well: {s}");
        assert_eq!(read_script(&s), Some(v.clone()), "read back as written");
        // A moment that isn't one (a server's script, edited) is left out, the day tested instead.
        let odd = Vacation { starts: Some("2026-12-04T14:00:00\" ; discard".into()), ..v };
        let s = script(&Settings { vacation: odd, ..Default::default() }, None, &[]);
        assert!(s.contains(r#"currentdate :value "ge" "date" "2026-12-04""#) && !s.contains("discard;"), "{s}");
    }

    /// Moments alone, without their days, are tested too (and need the same extensions).
    #[test]
    fn moments_without_days_are_tested() {
        let v = Vacation { enabled: true, text: "Away".into(), ends: Some("2026-12-07T23:00:00Z".into()), ..Default::default() };
        let s = script(&Settings { vacation: v, ..Default::default() }, None, &[]);
        assert!(s.contains(r#"require ["vacation", "date", "relational"];"#), "{s}");
        assert!(s.contains(r#":value "lt" "time" "23:00:00""#), "{s}");
    }

    /// A sender answered once a week, not every day; mail to any of the account's addresses
    /// answered (each once, junk left out); a list's, bulk mail and mail sent automatically never,
    /// with no extension asked for that.
    #[test]
    fn replies_go_weekly_to_every_address_and_never_to_lists() {
        let v = Vacation { enabled: true, subject: "Away".into(), text: "Back on Monday".into(), ..Default::default() };
        let addresses =
            ["ann@studio.example".to_string(), " Alias@STUDIO.example ".into(), "ann@studio.example".into(), "not an address".into(), String::new()];
        let s = script(&Settings { vacation: v.clone(), ..Default::default() }, None, &addresses);
        assert!(s.contains(r#"vacation :days 7 :addresses ["ann@studio.example", "alias@studio.example"] :subject "Away" "Back on Monday";"#), "{s}");
        assert!(s.contains(r#"if allof(not anyof(exists "list-id", exists "list-unsubscribe""#), "{s}");
        assert!(s.contains(r#"require ["vacation"];"#), "{s}");
        let none = script(&Settings { vacation: v.clone(), ..Default::default() }, None, &[]);
        assert!(none.contains(r#"vacation :days 7 :subject "Away""#), "{none}");
        // An address can't break out of its string; a line break leaves it out.
        let evil = script(&Settings { vacation: v.clone(), ..Default::default() }, None, &["a\"@x;discard".to_string(), "b@x\r\nkeep;".into()]);
        assert!(evil.contains(r#":addresses ["a\"@x;discard"]"#) && !evil.contains("keep;"), "{evil}");
        // However many addresses come, at most fifty are named.
        let many: Vec<String> = (0..10_000).map(|i| format!("a{i}@studio.example")).collect();
        let s = script(&Settings { vacation: v, ..Default::default() }, None, &many);
        assert_eq!(s.matches("@studio.example").count(), 50, "{}", s.len());
    }
}
