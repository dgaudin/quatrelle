// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Organising mail: categories (colour-coded keywords), inbox rules, snoozing, and the
//! Focused/Other split of the Inbox. Pure data and matching: the engine applies them.

use serde::{Deserialize, Serialize};

use crate::dates::{Clock, civil_from_days};
use crate::{FolderRole, Summary, keyword_for};

pub mod edited_subjects;
pub mod rulewatch;
pub mod sent_follow_up;

/// A category: a name and colour shown on messages, stored on the server as a keyword so other
/// clients (and other computers) see it too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub name: String,
    pub keyword: String,
    /// An index into the UI's category palette.
    #[serde(default)]
    pub color: u8,
}

impl Category {
    pub fn new(name: &str, color: u8) -> Category {
        Category { name: name.trim().to_string(), keyword: keyword_for(name), color }
    }

    /// Whether a message carries it: by its keyword, or by its name as Exchange keeps it (read
    /// back as [`keyword_for`] the name: `Important` is `$label1` here, `important` there).
    pub fn marks(&self, f: &crate::Flags) -> bool {
        !f.keywords.is_empty() && (f.has(&self.keyword) || f.has(&keyword_for(&self.name)))
    }
}

/// The longest name of a category, in characters (as Outlook's).
const CATEGORY_CHARS: usize = 255;

/// A category's name as a server or a message says it, fit to be shown: one line, not too long,
/// with nothing that turns the text around it (bidi embeddings, overrides, isolates). `None`
/// otherwise: changed to fit, it would name another category.
pub fn category_name(said: &str) -> Option<&str> {
    let name = said.trim();
    let turns = |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}');
    let fits = !name.is_empty() && name.chars().nth(CATEGORY_CHARS).is_none() && !name.chars().any(|c| c.is_control() || turns(c));
    fits.then_some(name)
}

/// The colours a category can have: Quatrelle's first eight, then the rest of Outlook's 25, so
/// a category made in Outlook keeps its colour here.
pub const CATEGORY_COLORS: u8 = 26;

/// Quatrelle's colour for an Outlook category colour, as Exchange's master category list numbers
/// them (MS-OXOCFG: 0 red, 1 orange, 2 peach, 3 yellow, 4 green, 5 teal, 6 olive, 7 blue,
/// 8 purple, 9 maroon, 10 steel, 11 dark steel, 12 gray, 13 dark gray, 14 black, then 15 to 24
/// the dark red to dark maroon); `None` for none (-1) or one unknown.
pub fn outlook_color(preset: i32) -> Option<u8> {
    const COLORS: [u8; 25] = [0, 1, 8, 5, 2, 6, 9, 3, 4, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25];
    usize::try_from(preset).ok().and_then(|i| COLORS.get(i)).copied()
}

/// What only this computer keeps of an account's mail, which an export to an Outlook data file
/// writes beside each message: when flagged messages are due and completed ones were done
/// (local days, by [`Summary::follow_up_id`]), and the categories' names (a message keeps a
/// category by its keyword).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportMarks {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub due: std::collections::BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub done: std::collections::BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
}

impl Summary {
    /// What a follow-up date is kept under: the Message-ID, or (without one) the message's place.
    pub fn follow_up_id(&self) -> String {
        if self.message_id.trim().is_empty() { self.key.to_id() } else { self.message_id.trim().to_string() }
    }
}

/// The categories a new profile starts with. Their keywords are the ones Thunderbird uses for its
/// five default tags, so tags made there show here and back.
pub fn default_categories() -> Vec<Category> {
    [("Important", "$label1", 0), ("Work", "$label2", 1), ("Personal", "$label3", 2), ("To do", "$label4", 3), ("Later", "$label5", 4)]
        .into_iter()
        .map(|(n, k, c)| Category { name: n.into(), keyword: k.into(), color: c })
        .collect()
}

/// What a rule looks at. Text tests are case-insensitive "contains".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "if", content = "value", rename_all = "camelCase")]
pub enum Condition {
    /// The sender's name or address.
    From(String),
    /// Any To or Cc recipient.
    To(String),
    Subject(String),
    /// Subject, sender or recipients.
    AnyText(String),
    HasAttachment,
    /// Newsletters, lists, automatic mail.
    Bulk,
    /// The mailing list it came through (`List-Id`: its id, or its name, issue #288).
    ListId(String),
    /// The sender is one of these (Exchange keeps "from these people" as a list).
    FromAny(Vec<String>),
    /// Sent to one of these addresses (Exchange's "sent to people or groups").
    ToAny(Vec<String>),
    /// The subject contains one of these.
    SubjectAny(Vec<String>),
}

impl Condition {
    pub fn matches(&self, m: &Summary) -> bool {
        let has = |hay: &str, needle: &str| !needle.trim().is_empty() && hay.to_lowercase().contains(&needle.trim().to_lowercase());
        let addr = |a: &crate::EmailAddress| format!("{} {}", a.name, a.email);
        match self {
            Condition::From(t) => has(&addr(&m.from), t),
            Condition::To(t) => m.to.iter().chain(&m.cc).any(|a| has(&addr(a), t)),
            Condition::Subject(t) => has(&m.subject, t),
            Condition::AnyText(t) => has(&m.subject, t) || has(&addr(&m.from), t) || m.to.iter().chain(&m.cc).any(|a| has(&addr(a), t)),
            Condition::HasAttachment => m.has_attachments,
            Condition::Bulk => m.bulk,
            Condition::ListId(t) => has(&m.list_id, t),
            Condition::FromAny(any) => any.iter().any(|t| has(&addr(&m.from), t)),
            Condition::ToAny(any) => any.iter().any(|t| m.to.iter().chain(&m.cc).any(|a| has(&addr(a), t))),
            Condition::SubjectAny(any) => any.iter().any(|t| has(&m.subject, t)),
        }
    }
}

/// What a rule does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", content = "value", rename_all = "camelCase")]
pub enum RuleAction {
    /// Move to a folder (its path) of the same account.
    MoveTo(String),
    /// Move to a folder (its path) of another account, as Outlook's rules can: a copy filed
    /// there, then deleted where it came (`{"do": "moveToAccount", "value": {"account",
    /// "folder"}}`). A move within the account stays a [`RuleAction::MoveTo`], so the rules
    /// written before read and run as they did.
    MoveToAccount {
        account: String,
        folder: String,
    },
    /// Move to the folder with this role (Archive, Junk…).
    MoveToRole(FolderRole),
    MarkRead,
    Flag,
    Pin,
    /// Add a category (its name).
    Categorize(String),
    /// Move to Deleted Items.
    Delete,
}

/// What a rule kept on a server says when it would move mail into another account: the server
/// files mail in its own mailbox alone, so nothing is sent to it.
pub const ACROSS_ON_SERVER: &str = "a rule on the server can't move mail into another account";

/// The longest account id a rule's move into another account names, in bytes.
pub const MAX_RULE_ACCOUNT: usize = 256;
/// The longest folder path a rule's move into another account names, in bytes.
pub const MAX_RULE_FOLDER: usize = 2048;

impl RuleAction {
    /// Whether what it names is within bounds: a move into another account names an account
    /// and a folder no longer than [`MAX_RULE_ACCOUNT`] / [`MAX_RULE_FOLDER`] bytes (a damaged
    /// rules file may say anything; one that names no account or folder there is moves
    /// nothing). Any other action is.
    pub fn within_bounds(&self) -> bool {
        match self {
            RuleAction::MoveToAccount { account, folder } => account.len() <= MAX_RULE_ACCOUNT && folder.len() <= MAX_RULE_FOLDER,
            RuleAction::MoveTo(_)
            | RuleAction::MoveToRole(_)
            | RuleAction::MarkRead
            | RuleAction::Flag
            | RuleAction::Pin
            | RuleAction::Categorize(_)
            | RuleAction::Delete => true,
        }
    }
}

/// An inbox rule, run on mail as it arrives in an Inbox (the client applies it, like Outlook's
/// client-side rules).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Only this account's mail (`None`: every account).
    #[serde(default)]
    pub account: Option<String>,
    pub conditions: Vec<Condition>,
    /// All conditions must match (`false`: any one).
    #[serde(default = "yes")]
    pub match_all: bool,
    pub actions: Vec<RuleAction>,
    /// Don't run later rules on a message this one matched.
    #[serde(default)]
    pub stop: bool,
    /// Also run on the server (Exchange's inbox rules), so mail is filed while Quatrelle is
    /// closed. Only what the server can express goes there: see [`Rule::server_blockers`].
    #[serde(default)]
    pub server: bool,
    /// The id the server gave this rule, kept to change or remove it there (never set by hand).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
    /// The place the server gives it among its rules (Exchange's `Priority`), kept when changing
    /// it so that the other rules keep theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u32>,
    /// Why the server refused it the last time it was sent there (Exchange keeps Outlook's own
    /// copy of the rules and changes none while it's there, say). A refused rule isn't sent
    /// again by itself on every connection: it goes again once it's changed here (which clears
    /// this), or when the user sends the rules again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

fn yes() -> bool {
    true
}

/// Where a rule can run besides this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKind {
    /// Exchange's inbox rules (EWS, Microsoft Graph): conditions combined with AND, no "any
    /// text", no newsletters, no flag or pin.
    Exchange,
    /// The IMAP account's Sieve script: everything but a look at the attachments and at
    /// newsletters, for which no extension a server is sure to have exists.
    Sieve,
}

impl Rule {
    /// What keeps this rule from running on `kind`, in words (`[]` when it can go there).
    pub fn server_blockers_for(&self, kind: ServerKind) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        if kind == ServerKind::Exchange && !self.match_all {
            out.push("mail matching any one of its conditions");
        }
        for c in &self.conditions {
            match c {
                Condition::AnyText(_) if kind == ServerKind::Exchange => out.push("looking in the subject, sender and recipients at once"),
                Condition::Bulk => out.push("newsletters and automatic mail"),
                Condition::ListId(_) if kind == ServerKind::Exchange => out.push("telling a mailing list by its List-Id"),
                Condition::HasAttachment if kind == ServerKind::Sieve => out.push("checking for attachments"),
                Condition::From(_)
                | Condition::ListId(_)
                | Condition::To(_)
                | Condition::Subject(_)
                | Condition::AnyText(_)
                | Condition::HasAttachment
                | Condition::FromAny(_)
                | Condition::ToAny(_)
                | Condition::SubjectAny(_) => {}
            }
        }
        for a in &self.actions {
            match a {
                // A server files mail in its own mailbox alone.
                RuleAction::MoveToAccount { .. } => out.push("moving mail into another account"),
                RuleAction::Flag if kind == ServerKind::Exchange => out.push("flagging"),
                RuleAction::Pin if kind == ServerKind::Exchange => out.push("pinning"),
                RuleAction::Flag
                | RuleAction::Pin
                | RuleAction::MoveTo(_)
                | RuleAction::MoveToRole(_)
                | RuleAction::MarkRead
                | RuleAction::Categorize(_)
                | RuleAction::Delete => {}
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// What keeps this rule from running on Exchange (see [`Rule::server_blockers_for`]).
    pub fn server_blockers(&self) -> Vec<&'static str> {
        self.server_blockers_for(ServerKind::Exchange)
    }

    /// Whether `kind` can run this rule as it is.
    pub fn server_ready_for(&self, kind: ServerKind) -> bool {
        self.server_blockers_for(kind).is_empty()
    }

    /// Whether Exchange can run this rule as it is.
    pub fn server_ready(&self) -> bool {
        self.server_blockers_for(ServerKind::Exchange).is_empty()
    }

    /// Whether an IMAP account's Sieve can run this rule as it is.
    pub fn sieve_ready(&self) -> bool {
        self.server_ready_for(ServerKind::Sieve)
    }

    pub fn matches(&self, m: &Summary) -> bool {
        if !self.enabled || self.conditions.is_empty() || self.actions.is_empty() {
            return false;
        }
        if self.account.as_ref().is_some_and(|a| *a != m.key.account) {
            return false;
        }
        if self.match_all { self.conditions.iter().all(|c| c.matches(m)) } else { self.conditions.iter().any(|c| c.matches(m)) }
    }
}

/// The actions of every enabled rule that matches `m`, in rule order.
pub fn actions_for(rules: &[Rule], m: &Summary) -> Vec<RuleAction> {
    let mut out = Vec::new();
    for r in rules.iter().filter(|r| r.matches(m)) {
        out.extend(r.actions.iter().cloned());
        if r.stop {
            break;
        }
    }
    out
}

/// A rule Quatrelle didn't make but the account's server runs (Outlook's own, the server's web
/// page, a Sieve script the user wrote): listed as it is, never changed from here — whoever made
/// it owns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignRule {
    pub account: String,
    /// The id the server knows it by: what turns it off or removes it there.
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Quatrelle knows every condition and action of it, so it can run it here.
    pub runnable: bool,
    /// The rule in Quatrelle's terms, when it can be run here.
    pub rule: Option<Rule>,
    /// What it does, as parts the interface says in its own language (the server's own words
    /// where Quatrelle has none are values in them, cleaned).
    #[serde(default)]
    pub summary: RuleSummary,
}

/// What a foreign rule does, as parts: `when` is the test, `then` the actions in their order,
/// `stop` whether the script `stop`s after them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSummary {
    pub when: RulePart,
    pub then: Vec<RulePart>,
    pub stop: bool,
}

/// One part of what a foreign rule does, as the interface can say it in its own language. The
/// script's own words (a subject, a folder's name, a header's name, an unknown command) are
/// values, cleaned of what would only spoof the text shown — they aren't labels.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
// Not externally tagged on purpose: an internally tagged enum whose variants nest (Not, All,
// Any) makes serde's derives recurse without end in the trait solver (E0275) once a test
// serializes one to a Vec<u8>.
#[serde(rename_all = "camelCase")]
pub enum RulePart {
    /// An `if` with no test: every message.
    #[default]
    EveryMessage,
    /// The `else` block: otherwise.
    Otherwise,
    /// A `not` around another part.
    Not(Box<RulePart>),
    /// `allof`: every part of it.
    All(Vec<RulePart>),
    /// `anyof`: any part of it.
    Any(Vec<RulePart>),
    /// A `header :contains` test Quatrelle can say: the field, the values it looks for, and
    /// whether they were written as a list (a list is "one of these", even with one value).
    Field { field: HeaderField, values: Vec<String>, list: bool },
    /// A `header` test Quatrelle can't say: its fields and values as the script wrote them.
    Header { fields: Vec<String>, values: Vec<String>, list: bool },
    /// A word of the script the parser doesn't know (a command of an extension, a bare atom);
    /// empty when there was no test at all.
    Word(String),
    /// `fileinto` a mailbox.
    FileInto(String),
    /// `fileinto` with a tag (`:copy`…) Quatrelle can't do.
    FileIntoTagged(String),
    /// `addflag "\\Seen"`: mark as read.
    MarkRead,
    /// `addflag "\\Flagged"`: flag.
    Flag,
    /// `addflag` the pinned keyword: pin.
    Pin,
    /// `addflag` one of the account's category keywords.
    Categorise(String),
    /// `addflag` some other keyword.
    AddFlag(String),
    /// `discard`: delete.
    Delete,
    /// The message has an attachment.
    HasAttachment,
    /// A rule the server runs that gave no words for it (Microsoft 365's list has none).
    Unsaid,
}

/// Which header(s) a `header` test looks in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeaderField {
    From,
    To,
    Subject,
    AnyText,
}

/// A snoozed message: it waits in the Snoozed folder and comes back to `back_to` at `until`.
/// Found again by Message-ID, since moving gives it a new UID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snooze {
    pub account: String,
    pub message_id: String,
    /// The Snoozed folder's path.
    pub folder: String,
    pub back_to: String,
    pub until: i64,
    #[serde(default)]
    pub subject: String,
}

/// Snooze choices, as the menu offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnoozeUntil {
    /// In three hours.
    LaterToday,
    /// 8:00 tomorrow.
    Tomorrow,
    /// 8:00 next Saturday.
    Weekend,
    /// 8:00 next Monday.
    NextWeek,
}

impl SnoozeUntil {
    pub const ALL: [SnoozeUntil; 4] = [SnoozeUntil::LaterToday, SnoozeUntil::Tomorrow, SnoozeUntil::Weekend, SnoozeUntil::NextWeek];

    pub fn code(self) -> &'static str {
        match self {
            SnoozeUntil::LaterToday => "later",
            SnoozeUntil::Tomorrow => "tomorrow",
            SnoozeUntil::Weekend => "weekend",
            SnoozeUntil::NextWeek => "nextWeek",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SnoozeUntil::LaterToday => "Later today",
            SnoozeUntil::Tomorrow => "Tomorrow",
            SnoozeUntil::Weekend => "This weekend",
            SnoozeUntil::NextWeek => "Next week",
        }
    }

    pub fn from_code(s: &str) -> Option<SnoozeUntil> {
        SnoozeUntil::ALL.into_iter().find(|p| p.code().eq_ignore_ascii_case(s))
    }

    /// When, in Unix seconds, for a user at `clock` (local time).
    pub fn at(self, clock: &Clock) -> i64 {
        let day = clock.local(clock.now).div_euclid(86_400);
        // A clock at the ends of time (a damaged one) stays there rather than overflowing.
        let morning = |days_on: i64| clock.utc(day.saturating_add(days_on).saturating_mul(86_400).saturating_add(8 * 3600));
        // 1970-01-01 was a Thursday: 0 = Monday … 6 = Sunday.
        let weekday = (day + 3).rem_euclid(7);
        match self {
            SnoozeUntil::LaterToday => {
                let t = clock.now.saturating_add(3 * 3600);
                // The next whole hour.
                t.saturating_add((3600 - t.rem_euclid(3600)).rem_euclid(3600))
            }
            SnoozeUntil::Tomorrow => morning(1),
            SnoozeUntil::Weekend => morning(if weekday < 5 { 5 - weekday } else { 7 - weekday + 5 }),
            SnoozeUntil::NextWeek => morning(7 - weekday),
        }
    }
}

/// The calendar date of a day number (for tests and labels).
pub fn date_of(day: i64) -> (i64, u32, u32) {
    civil_from_days(day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EmailAddress, MessageKey};

    fn m(from: &str, subject: &str, bulk: bool) -> Summary {
        Summary {
            key: MessageKey { account: "a1".into(), ..Default::default() },
            from: EmailAddress::new("", from),
            to: vec![EmailAddress::new("Me", "me@x.example")],
            subject: subject.into(),
            bulk,
            ..Default::default()
        }
    }

    #[test]
    fn a_rule_can_look_at_a_list_of_people_or_subjects() {
        let r = Rule {
            name: "Alerts".into(),
            enabled: true,
            account: None,
            conditions: vec![Condition::FromAny(vec!["nagios@".into(), "zabbix@".into()])],
            match_all: true,
            actions: vec![RuleAction::MoveTo("Alerts".into())],
            stop: false,
            server: false,
            remote_id: None,
            priority: None,
            refused: None,
        };
        assert!(r.matches(&m("nagios@asp.example", "disk", false)), "the first of them");
        assert!(r.matches(&m("ZABBIX@asp.example", "disk", false)), "the other, case aside");
        assert!(!r.matches(&m("someone@asp.example", "disk", false)));
        let subjects = Condition::SubjectAny(vec!["disk full".into(), "raid".into()]);
        assert!(subjects.matches(&m("x@y", "RAID degraded", false)));
        assert!(!subjects.matches(&m("x@y", "hello", false)));
        let to = Condition::ToAny(vec!["team@x.example".into()]);
        assert!(!to.matches(&m("x@y", "hello", false)), "the message goes to me@x.example, not to that list");
    }

    /// Issue #288: a rule can be for one mailing list, by its `List-Id`'s id or name, in any
    /// case; mail from no list isn't.
    #[test]
    fn a_rule_can_be_for_one_mailing_list() {
        let listed = Summary { list_id: "Debian developers <debian-devel.lists.debian.org>".into(), ..m("x@y", "", true) };
        assert!(Condition::ListId("debian-devel.lists".into()).matches(&listed));
        assert!(Condition::ListId("DEBIAN DEVELOPERS".into()).matches(&listed));
        assert!(!Condition::ListId("debian-user".into()).matches(&listed));
        assert!(!Condition::ListId("debian".into()).matches(&m("x@y", "", true)));
        assert!(!Condition::ListId(" ".into()).matches(&listed), "nothing to look for");
    }

    /// A move into another account's folder is written apart (`moveToAccount`, the account and
    /// the folder); a rule written before, moving mail within its account, reads and writes as
    /// it did. No server runs one (each files mail in its own mailbox), and what it names is
    /// bounded.
    #[test]
    fn a_move_into_another_account_is_written_apart() {
        let before = r#"{"name":"Projects","enabled":true,"account":"a1","conditions":[{"if":"from","value":"dev@"}],"matchAll":true,"actions":[{"do":"moveTo","value":"Projects"}],"stop":false,"server":true}"#;
        let old: Rule = serde_json::from_str(before).unwrap_or_else(|e| panic!("a rule written before reads: {e}"));
        assert_eq!(old.actions, [RuleAction::MoveTo("Projects".into())]);
        let again = serde_json::to_value(&old).unwrap_or_default();
        assert_eq!(again, serde_json::from_str::<serde_json::Value>(before).unwrap_or_default(), "written back as it was");
        assert!(old.server_ready() && old.sieve_ready());
        let across = RuleAction::MoveToAccount { account: "a2".into(), folder: "Kept".into() };
        let json = serde_json::to_value(&across).unwrap_or_default();
        assert_eq!(json, serde_json::json!({"do": "moveToAccount", "value": {"account": "a2", "folder": "Kept"}}));
        assert_eq!(serde_json::from_value::<RuleAction>(json).ok(), Some(across.clone()));
        let r = Rule { actions: vec![RuleAction::MarkRead, across.clone()], ..old };
        assert_eq!(r.server_blockers_for(ServerKind::Exchange), ["moving mail into another account"]);
        assert_eq!(r.server_blockers_for(ServerKind::Sieve), ["moving mail into another account"]);
        // Bounded: what a damaged file says is too long to be a folder's or an account's.
        assert!(across.within_bounds());
        assert!(RuleAction::MoveToAccount { account: String::new(), folder: String::new() }.within_bounds(), "names nothing: moves nothing");
        assert!(!RuleAction::MoveToAccount { account: "a2".into(), folder: "x".repeat(MAX_RULE_FOLDER + 1) }.within_bounds());
        assert!(!RuleAction::MoveToAccount { account: "a".repeat(MAX_RULE_ACCOUNT + 1), folder: "Kept".into() }.within_bounds());
        // Not an object, or no folder: not a rule's action.
        assert!(serde_json::from_str::<RuleAction>(r#"{"do":"moveToAccount","value":"Kept"}"#).is_err());
        assert!(serde_json::from_str::<RuleAction>(r#"{"do":"moveToAccount","value":{"account":"a2"}}"#).is_err());
    }

    #[test]
    fn rules_match_and_stop() {
        let news = Rule {
            name: "News".into(),
            enabled: true,
            account: None,
            conditions: vec![Condition::Bulk, Condition::From("letters".into())],
            match_all: true,
            actions: vec![RuleAction::MoveTo("News".into()), RuleAction::MarkRead],
            stop: true,
            server: false,
            remote_id: None,
            priority: None,
            refused: None,
        };
        let flag = Rule {
            name: "Boss".into(),
            conditions: vec![Condition::From("boss@".into())],
            actions: vec![RuleAction::Flag],
            stop: false,
            ..news.clone()
        };
        let rules = vec![news.clone(), flag.clone()];
        assert_eq!(actions_for(&rules, &m("letters@shop.example", "Sale", true)), vec![RuleAction::MoveTo("News".into()), RuleAction::MarkRead]);
        assert!(actions_for(&rules, &m("letters@shop.example", "Hi", false)).is_empty(), "all conditions must hold");
        assert_eq!(actions_for(&rules, &m("BOSS@x.example", "Now", false)), vec![RuleAction::Flag]);
        let any = Rule { match_all: false, ..news.clone() };
        assert!(any.matches(&m("x@y.example", "Hi", true)));
        assert!(!Rule { enabled: false, ..news.clone() }.matches(&m("letters@x", "", true)));
        assert!(!Rule { account: Some("a2".into()), ..news }.matches(&m("letters@x", "", true)));
        assert!(Condition::To("me@".into()).matches(&m("a@b", "", false)));
        assert!(!Condition::Subject("  ".into()).matches(&m("a@b", "anything", false)), "an empty test matches nothing");
        // Rules round-trip through JSON (rules.json, the CLI).
        let json = serde_json::to_string(&rules).unwrap();
        assert!(json.contains("\"if\":\"bulk\""), "{json}");
        assert_eq!(serde_json::from_str::<Vec<Rule>>(&json).unwrap(), rules);
    }

    /// Exchange's inbox rules combine their conditions with AND and know no "any text", no
    /// newsletters, no flag and no pin: a rule says what keeps it from running there.
    #[test]
    fn a_rule_knows_what_exchange_can_run() {
        let base = Rule {
            name: "R".into(),
            enabled: true,
            account: Some("a1".into()),
            conditions: vec![Condition::Subject("invoice".into())],
            match_all: true,
            actions: vec![RuleAction::MoveTo("Invoices".into())],
            stop: false,
            server: false,
            remote_id: None,
            priority: None,
            refused: None,
        };
        assert!(base.server_ready(), "a subject test and a move: Exchange does that");
        for (change, why) in [
            (Rule { conditions: vec![Condition::AnyText("x".into())], ..base.clone() }, "looking in the subject"),
            (Rule { conditions: vec![Condition::Bulk], ..base.clone() }, "newsletters"),
            (Rule { match_all: false, ..base.clone() }, "any one of its conditions"),
            (Rule { actions: vec![RuleAction::Flag], ..base.clone() }, "flagging"),
            (Rule { actions: vec![RuleAction::Pin], ..base.clone() }, "pinning"),
        ] {
            let blockers = change.server_blockers();
            assert!(blockers.iter().any(|b| b.contains(why)), "{why}: {blockers:?}");
            assert!(!change.server_ready());
        }
        assert!(Rule { actions: vec![RuleAction::MoveToRole(FolderRole::Archive)], ..base.clone() }.server_ready());
        assert!(Rule { actions: vec![RuleAction::Categorize("Blue".into())], ..base }.server_ready());
    }

    /// Rules kept before the marker came in read as they were; one marked keeps its reason.
    #[test]
    fn a_rule_remembers_why_the_server_refused_it() {
        let mut r: Rule = serde_json::from_str(r#"{"name":"x","conditions":[],"actions":[]}"#).unwrap();
        assert_eq!((r.refused.as_deref(), r.enabled, r.match_all), (None, true, true));
        r.refused = Some("the server refused: no".into());
        let back: Rule = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back.refused.as_deref(), Some("the server refused: no"));
        r.refused = None;
        assert!(!serde_json::to_string(&r).unwrap().contains("refused"), "left out when there's none");
    }

    #[test]
    fn snooze_times_are_local() {
        // Wednesday 2026-10-14 15:20 UTC, in UTC+2 (17:20 local).
        let clock = Clock::new(1_791_991_200 + 20 * 60, 7200);
        let local_day = |t: i64| date_of((t + 7200).div_euclid(86_400));
        let local_hour = |t: i64| (t + 7200).rem_euclid(86_400) / 3600;
        let later = SnoozeUntil::LaterToday.at(&clock);
        assert!(later > clock.now + 3 * 3600 - 1 && later % 3600 == 0);
        let t = SnoozeUntil::Tomorrow.at(&clock);
        assert_eq!((local_day(t), local_hour(t)), ((2026, 10, 15), 8));
        let w = SnoozeUntil::Weekend.at(&clock);
        assert_eq!((local_day(w), local_hour(w)), ((2026, 10, 17), 8), "Saturday");
        let n = SnoozeUntil::NextWeek.at(&clock);
        assert_eq!((local_day(n), local_hour(n)), ((2026, 10, 19), 8), "Monday");
        // On a Sunday, "this weekend" is next Saturday and "next week" is tomorrow.
        let sunday = Clock::new(1_792_324_800, 0); // 2026-10-18 12:00 UTC
        assert_eq!(date_of(sunday.now.div_euclid(86_400)), (2026, 10, 18));
        assert_eq!(date_of(SnoozeUntil::NextWeek.at(&sunday).div_euclid(86_400)), (2026, 10, 19));
        assert_eq!(date_of(SnoozeUntil::Weekend.at(&sunday).div_euclid(86_400)), (2026, 10, 24));
        assert_eq!(SnoozeUntil::from_code("NEXTWEEK"), Some(SnoozeUntil::NextWeek));
    }

    /// A clock at either end of time (a damaged one) gives a time, not an overflow.
    #[test]
    fn snoozing_at_the_ends_of_time() {
        for now in [i64::MAX - 5, i64::MIN + 5] {
            let clock = Clock::new(now, 0);
            for s in [SnoozeUntil::LaterToday, SnoozeUntil::Tomorrow, SnoozeUntil::Weekend, SnoozeUntil::NextWeek] {
                let _ = s.at(&clock);
            }
        }
        assert_eq!(SnoozeUntil::LaterToday.at(&Clock::new(i64::MAX - 5, 0)), i64::MAX);
    }

    #[test]
    fn default_categories_use_shared_keywords() {
        let c = default_categories();
        assert_eq!(c[0].keyword, "$label1");
        assert_eq!(Category::new(" Clients ", 6), Category { name: "Clients".into(), keyword: "clients".into(), color: 6 });
    }
}
