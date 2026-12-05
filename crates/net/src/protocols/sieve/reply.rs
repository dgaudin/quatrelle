// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How our script says when the automatic replies go (issue #330): to the second, in UTC, so the
//! server's own clock and zone don't move them.

use super::sieve_str;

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
        let s = script(&Settings { vacation: v.clone(), ..Default::default() }, None);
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
        let s = script(&Settings { vacation: odd, ..Default::default() }, None);
        assert!(s.contains(r#"currentdate :value "ge" "date" "2026-12-04""#) && !s.contains("discard;"), "{s}");
    }

    /// Moments alone, without their days, are tested too (and need the same extensions).
    #[test]
    fn moments_without_days_are_tested() {
        let v = Vacation { enabled: true, text: "Away".into(), ends: Some("2026-12-07T23:00:00Z".into()), ..Default::default() };
        let s = script(&Settings { vacation: v, ..Default::default() }, None);
        assert!(s.contains(r#"require ["vacation", "date", "relational"];"#), "{s}");
        assert!(s.contains(r#":value "lt" "time" "23:00:00""#), "{s}");
    }
}
