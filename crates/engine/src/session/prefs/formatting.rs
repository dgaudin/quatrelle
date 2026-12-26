// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Conditional formatting: how a message looks in the list by what it is, by rules of the
//! person's in an order: the same tests as a mail rule's, those the list entry alone answers, and
//! what comes and goes with time and reading (unread, flagged, overdue, expired). Every rule that
//! holds counts, the first that gives a colour keeping it. Quatrelle's own looks (unread in bold,
//! expired struck) come under them, and can be turned off.
//!
//! A rule that would need a message's source is refused, wherever it comes from: the list would
//! read every message shown for it.

use quatrelle_model::organize::{CATEGORY_COLORS, Condition, MAX_RULE_TEXT, Seen};

use super::*;

/// The most rules kept, and tests in one: each is looked at for every row drawn anew.
pub const FORMATTING_MAX: usize = 50;
const TESTS_MAX: usize = 20;
/// All its tests as written, at most, in bytes: what's looked for in every row.
const TESTS_BYTES_MAX: usize = 16 * MAX_RULE_TEXT;

/// What a message is at the moment, beside what a mail rule looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MailState {
    Unread,
    Flagged,
    /// Flagged, and due before today.
    Overdue,
    Expired,
}

impl MailState {
    pub const ALL: [MailState; 4] = [MailState::Unread, MailState::Flagged, MailState::Overdue, MailState::Expired];

    pub fn label(self) -> &'static str {
        match self {
            MailState::Unread => "Unread",
            MailState::Flagged => "Flagged",
            MailState::Overdue => "Overdue",
            MailState::Expired => "Expired",
        }
    }
}

/// How a message is shown: the colours by their place among the categories', which each theme
/// has its own shades of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FormatLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    /// A pale ground.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<u8>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
}

/// A rule: every state and every condition must hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "Written")]
pub struct FormatRule {
    pub name: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub states: BTreeSet<MailState>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
    pub look: FormatLook,
}

/// A rule as written, before it's known to be one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Written {
    name: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    states: BTreeSet<MailState>,
    #[serde(default)]
    conditions: Vec<Condition>,
    #[serde(default)]
    look: FormatLook,
}

impl TryFrom<Written> for FormatRule {
    type Error = &'static str;

    fn try_from(w: Written) -> Result<Self, Self::Error> {
        let r = FormatRule { name: w.name.trim().to_string(), enabled: w.enabled, states: w.states, conditions: w.conditions, look: w.look };
        match r.problem() {
            Some(p) => Err(p),
            None => Ok(r),
        }
    }
}

/// Whether the list entry alone answers `c`.
pub fn list_answers(c: &Condition) -> bool {
    !matches!(c, Condition::Body(_) | Condition::SubjectOrBody(_) | Condition::Header { .. } | Condition::MeetingRequest)
}

impl FormatRule {
    /// Why it can't be kept, when it can't.
    fn problem(&self) -> Option<&'static str> {
        let within = || serde_json::to_vec(&self.conditions).is_ok_and(|v| v.len() <= TESTS_BYTES_MAX);
        let known = |c: Option<u8>| c.is_none_or(|c| c < CATEGORY_COLORS);
        if self.name.is_empty() || self.name.len() > MAX_RULE_TEXT {
            Some("a rule needs a name")
        } else if self.states.is_empty() && self.conditions.is_empty() || self.conditions.iter().any(Condition::says_nothing) {
            Some("a rule needs something to look at")
        } else if !self.conditions.iter().all(list_answers) {
            Some("the list can't look at a message's text or headers")
        } else if self.conditions.len() > TESTS_MAX || !within() {
            Some("this rule is too long")
        } else if !known(self.look.color) || !known(self.look.fill) {
            Some("there is no such color")
        } else if self.look == FormatLook::default() {
            Some("a rule needs a look to give")
        } else {
            None
        }
    }
}

/// The rules as saved, [`FORMATTING_MAX`] at most (the items that don't read are set aside before,
/// in `saved.rs`).
pub(super) fn checked<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<FormatRule>, D::Error> {
    let mut rules = Vec::<FormatRule>::deserialize(d)?;
    rules.truncate(FORMATTING_MAX);
    Ok(rules)
}

/// What the rules that hold for a message give it, and their names, for whoever doesn't see it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowStyle {
    pub look: FormatLook,
    pub names: Vec<String>,
}

impl Session {
    /// Whether a rule of the person's is on: with none, no row has anything to look up.
    pub fn formats_rows(&self) -> bool {
        self.prefs.formatting.iter().any(|r| r.enabled)
    }

    /// How the rules show `m` (`unread`: its row is, a conversation's when any of it is). It looks
    /// at every rule: for a row drawn anew, not for each frame.
    pub fn row_style(&self, m: &Summary, unread: bool) -> RowStyle {
        let mut out = RowStyle::default();
        let mut on = self.prefs.formatting.iter().filter(|r| r.enabled).peekable();
        if on.peek().is_none() {
            return out;
        }
        let me = self.addresses_of(&m.key.account);
        let seen = Seen { me: &me, categories: &self.prefs.categories, ..Seen::of(m) };
        let today = quatrelle_model::dates::today(&self.clock);
        let is = |s: &MailState| match s {
            MailState::Unread => unread,
            MailState::Flagged => m.flags.flagged,
            MailState::Overdue => self.follow_up_due(m).is_some_and(|d| d < today),
            MailState::Expired => quatrelle_model::expired(m.expires, self.clock.now),
        };
        for r in on.filter(|r| r.states.iter().all(is) && r.conditions.iter().all(|c| c.judge(&seen) == Some(true))) {
            let l = &mut out.look;
            l.color = l.color.or(r.look.color);
            l.fill = l.fill.or(r.look.fill);
            l.bold |= r.look.bold;
            l.italic |= r.look.italic;
            l.strike |= r.look.strike;
            out.names.push(r.name.clone());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn red(states: Value, conditions: Value) -> Value {
        json!({"name": "x", "states": states, "conditions": conditions, "look": {"color": 0}})
    }

    /// What isn't a rule here is refused, whatever it lacks or holds; a list keeps the others,
    /// and gives back as it was what it couldn't read.
    #[test]
    fn hostile_rules_are_set_aside_one_by_one() {
        let good = red(json!(["unread"]), json!([{"if": "from", "value": "zoe"}]));
        let long = "a".repeat(TESTS_BYTES_MAX);
        let bad = [
            json!(7),
            json!({"name": "x"}),
            red(json!([]), json!([])),
            red(json!(["asleep"]), json!([])),
            red(json!([]), json!([{"if": "from", "value": " "}])),
            red(json!([]), json!([{"if": "body", "value": ["secret"]}])),
            red(json!([]), json!([{"if": "subjectOrBody", "value": ["secret"]}])),
            red(json!([]), json!([{"if": "header", "value": {"name": "", "any": ["x"]}}])),
            red(json!([]), json!([{"if": "meetingRequest"}])),
            red(json!([]), json!([{"if": "subject", "value": long}])),
            red(json!([]), json!(vec![json!({"if": "hasAttachment"}); TESTS_MAX + 1])),
            json!({"name": " ", "states": ["unread"], "look": {"bold": true}}),
            json!({"name": "x", "states": ["unread"], "look": {"color": 200}}),
            json!({"name": "x", "states": ["unread"], "look": {}}),
        ];
        for b in &bad {
            assert!(serde_json::from_value::<FormatRule>(b.clone()).is_err(), "{b}");
        }
        let mut items = vec![good.clone()];
        items.extend(bad.iter().cloned());
        items.push(good.clone());
        let saved = json!({"formatting": items, "keepDays": 250});
        let (p, unread) = Prefs::from_saved(&saved).unwrap();
        assert_eq!((p.formatting.len(), p.keep_days, unread.len()), (2, 250, bad.len()), "{unread:?}");
        assert!(unread.iter().all(|u| !u.contains("secret")), "what they say is not logged: {unread:?}");
        let again = p.to_saved()["formatting"].as_array().unwrap().clone();
        assert_eq!(again.len(), bad.len() + 2);
        assert_eq!(again[1..=bad.len()], bad, "given back as they were");
        // Too many: the first ones.
        let (p, _) = Prefs::from_saved(&json!({"formatting": vec![good; 300]})).unwrap();
        assert_eq!(p.formatting.len(), FORMATTING_MAX);
        for odd in [json!("x"), json!(3), json!({"a": 1})] {
            let (p, _) = Prefs::from_saved(&json!({"formatting": odd, "expiredLook": "no", "keepDays": 250})).unwrap();
            assert!(p.formatting.is_empty() && p.expired_look && p.keep_days == 250, "{odd}");
        }
        let plain = Prefs::default().to_saved();
        assert!(["formatting", "unreadLook", "expiredLook"].iter().all(|k| plain.get(k).is_none()), "nothing kept until it's asked");
    }
}
