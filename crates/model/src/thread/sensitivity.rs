// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How its sender asked for a message to be treated (RFC 2156's `Sensitivity`), and until when
//! it's worth reading (its `Expires`). Both are words, not locks: whoever receives the message
//! can do what they like with it, and nothing here ever deletes one.

use serde::{Deserialize, Serialize};

/// A message's sensitivity, as its sender chose it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sensitivity {
    #[default]
    Normal,
    Personal,
    Private,
    Confidential,
}

impl Sensitivity {
    /// All four, in Exchange's order ([`Sensitivity::number`]).
    pub const ALL: [Sensitivity; 4] = [Sensitivity::Normal, Sensitivity::Personal, Sensitivity::Private, Sensitivity::Confidential];

    pub fn is_normal(&self) -> bool {
        *self == Sensitivity::Normal
    }

    /// Its word in a command's parameters.
    pub fn code(self) -> &'static str {
        match self {
            Sensitivity::Normal => "normal",
            Sensitivity::Personal => "personal",
            Sensitivity::Private => "private",
            Sensitivity::Confidential => "confidential",
        }
    }

    pub fn from_code(code: &str) -> Option<Sensitivity> {
        Sensitivity::ALL.into_iter().find(|s| s.code() == code)
    }

    /// Its `Sensitivity:` header (RFC 2156 §2): none for a normal message.
    pub fn header(self) -> Option<&'static str> {
        match self {
            Sensitivity::Normal => None,
            Sensitivity::Personal => Some("Personal"),
            Sensitivity::Private => Some("Private"),
            Sensitivity::Confidential => Some("Company-Confidential"),
        }
    }

    /// What a `Sensitivity:` header says; a word that isn't one of the three is a normal message.
    pub fn from_header(value: &str) -> Sensitivity {
        let value = value.trim();
        Sensitivity::ALL.into_iter().find(|s| s.header().is_some_and(|h| h.eq_ignore_ascii_case(value))).unwrap_or_default()
    }

    /// Its Exchange Web Services word (`t:SensitivityChoicesType`).
    pub fn exchange(self) -> &'static str {
        match self {
            Sensitivity::Normal => "Normal",
            Sensitivity::Personal => "Personal",
            Sensitivity::Private => "Private",
            Sensitivity::Confidential => "Confidential",
        }
    }

    pub fn from_exchange(value: &str) -> Sensitivity {
        Sensitivity::ALL.into_iter().find(|s| s.exchange().eq_ignore_ascii_case(value.trim())).unwrap_or_default()
    }

    /// Its number in Exchange's property 0x0036 (PidTagSensitivity).
    pub fn number(self) -> i32 {
        match self {
            Sensitivity::Normal => 0,
            Sensitivity::Personal => 1,
            Sensitivity::Private => 2,
            Sensitivity::Confidential => 3,
        }
    }

    pub fn from_number(n: i64) -> Sensitivity {
        Sensitivity::ALL.into_iter().find(|s| i64::from(s.number()) == n).unwrap_or_default()
    }
}

/// A value this version doesn't know (a newer one's, a damaged disk's) reads as normal: the page
/// it's in still reads.
pub(crate) fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Sensitivity, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(Sensitivity::deserialize(v).unwrap_or_default())
}

/// The last second an expiry may say (the end of the year 9999).
pub const LAST_EXPIRY: i64 = 253_402_300_799;

/// An expiry as kept (Unix seconds): 0, none, for a time that isn't one (before 1970, past the
/// year 9999).
pub fn expiry(t: i64) -> i64 {
    if (1..=LAST_EXPIRY).contains(&t) { t } else { 0 }
}

/// Whether a message that expires at `expires` (0: never) has, at `now`.
pub fn expired(expires: i64, now: i64) -> bool {
    expires != 0 && expires <= now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_writing_it_comes_back() {
        for s in Sensitivity::ALL {
            assert_eq!(Sensitivity::from_code(s.code()), Some(s));
            assert_eq!(Sensitivity::from_exchange(s.exchange()), s);
            assert_eq!(Sensitivity::from_number(i64::from(s.number())), s);
            assert_eq!(Sensitivity::from_header(s.header().unwrap_or("")), s);
        }
        assert_eq!(Sensitivity::from_header(" company-CONFIDENTIAL "), Sensitivity::Confidential);
        assert_eq!(Sensitivity::from_header("Top secret"), Sensitivity::Normal);
        assert_eq!(Sensitivity::from_number(i64::MIN), Sensitivity::Normal);
        assert_eq!(Sensitivity::from_code("Private"), None);
    }

    #[test]
    fn a_time_that_isnt_one_never_expires_a_message() {
        for t in [i64::MIN, -1, 0, LAST_EXPIRY + 1, i64::MAX] {
            assert_eq!(expiry(t), 0);
            assert!(!expired(expiry(t), i64::MAX));
        }
        assert!(expired(100, 100) && !expired(101, 100));
    }

    /// A summary kept by another version still reads, whatever it calls the sensitivity.
    #[test]
    fn a_summary_with_a_word_unknown_here_still_reads() {
        let mut v = serde_json::to_value(crate::Summary { subject: "Plans".into(), ..Default::default() }).unwrap();
        assert!(v.get("sensitivity").is_none() && v.get("expires").is_none(), "nothing written for ordinary mail");
        for odd in [serde_json::json!("secret"), serde_json::json!(4), serde_json::json!(null)] {
            v["sensitivity"] = odd;
            let m: crate::Summary = serde_json::from_value(v.clone()).unwrap();
            assert_eq!((m.subject.as_str(), m.sensitivity), ("Plans", Sensitivity::Normal));
        }
    }
}
