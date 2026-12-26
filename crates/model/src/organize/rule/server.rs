// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What each kind of server can run of a rule. What it can't, this computer does.

use super::{Condition, Rule, RuleAction};

/// Where a rule can run besides this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKind {
    /// Exchange's inbox rules (EWS): conditions combined with AND, no "any text", no
    /// newsletters, no flag or pin.
    Exchange,
    /// The same rules as Microsoft Graph lists them, which knows no dates.
    Graph,
    /// The IMAP account's Sieve script: everything but a look at the attachments, at the text
    /// and at newsletters, for which no extension a server is sure to have exists.
    Sieve,
}

/// One of the account's own rules on its server, among the others in the order they have here:
/// what tells where a new one goes there, and which rules there are Quatrelle's.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleOrder {
    /// Its id there; none for one still to be made.
    pub id: Option<String>,
    /// Its place among the rules the change writes, when it's one of them.
    pub sent: Option<usize>,
    /// Whether it goes to another place among the others.
    pub moved: bool,
}

impl ServerKind {
    /// Whether the rules there are Exchange's inbox rules.
    pub fn is_exchange(self) -> bool {
        matches!(self, ServerKind::Exchange | ServerKind::Graph)
    }
}

impl Condition {
    /// What keeps `kind` from looking at it, in words.
    pub fn server_blocker(&self, kind: ServerKind) -> Option<&'static str> {
        let (exchange, sieve) = (kind.is_exchange(), kind == ServerKind::Sieve);
        match self {
            Condition::AnyText(_) if exchange => Some("looking in the subject, sender and recipients at once"),
            Condition::Bulk => Some("newsletters and automatic mail"),
            Condition::ListId(_) if exchange => Some("telling a mailing list by its List-Id"),
            Condition::HasAttachment if sieve => Some("checking for attachments"),
            Condition::Body(_) | Condition::SubjectOrBody(_) if sieve => Some("looking in the text of the message"),
            Condition::Header { name, .. } if exchange && !name.trim().is_empty() => Some("looking in one header by its name"),
            Condition::Header { name, .. } if sieve && !is_header_name(name) => Some("looking in every header at once"),
            Condition::Category(_) if sieve => Some("telling a category"),
            Condition::OnlyToMe if sieve => Some("telling that you are the only recipient"),
            Condition::MeetingRequest if sieve => Some("telling a meeting request"),
            Condition::Received { .. } if kind == ServerKind::Graph => Some("telling when a message was received"),
            Condition::From(_)
            | Condition::ListId(_)
            | Condition::To(_)
            | Condition::Subject(_)
            | Condition::AnyText(_)
            | Condition::HasAttachment
            | Condition::FromAny(_)
            | Condition::ToAny(_)
            | Condition::SubjectAny(_)
            | Condition::Body(_)
            | Condition::SubjectOrBody(_)
            | Condition::Header { .. }
            | Condition::Importance(_)
            | Condition::Sensitivity(_)
            | Condition::Category(_)
            | Condition::Size { .. }
            | Condition::Received { .. }
            | Condition::OnlyToMe
            | Condition::ToMe
            | Condition::CcMe
            | Condition::ToOrCcMe
            | Condition::NotToMe
            | Condition::MeetingRequest => None,
        }
    }
}

/// Whether `name` can be a header's (RFC 5322 §2.2: printable US-ASCII, no colon).
pub fn is_header_name(name: &str) -> bool {
    let name = name.trim().trim_end_matches(':');
    !name.is_empty() && name.len() <= 100 && name.bytes().all(|b| b.is_ascii_graphic() && b != b':' && b != b'"' && b != b'\\')
}

impl RuleAction {
    /// What keeps `kind` from doing it, in words.
    pub fn server_blocker(&self, kind: ServerKind) -> Option<&'static str> {
        let (exchange, sieve) = (kind.is_exchange(), kind == ServerKind::Sieve);
        match self {
            // A server files mail in its own mailbox alone.
            RuleAction::MoveToAccount { .. } => Some("moving mail into another account"),
            RuleAction::Flag if exchange => Some("flagging"),
            RuleAction::Pin if exchange => Some("pinning"),
            RuleAction::Forward(_) | RuleAction::ForwardAsAttachment(_) if sieve => Some("forwarding (this server can only redirect)"),
            RuleAction::Reply(_) => Some("answering with a template"),
            RuleAction::SetImportance(_) if sieve => Some("changing the importance"),
            RuleAction::Notify(_) => Some("showing a notification"),
            RuleAction::Flag
            | RuleAction::Pin
            | RuleAction::MoveTo(_)
            | RuleAction::MoveToRole(_)
            | RuleAction::MarkRead
            | RuleAction::Categorize(_)
            | RuleAction::Delete
            | RuleAction::Forward(_)
            | RuleAction::ForwardAsAttachment(_)
            | RuleAction::Redirect(_)
            | RuleAction::DeleteForGood
            | RuleAction::CopyTo(_)
            | RuleAction::SetImportance(_) => None,
        }
    }
}

impl Rule {
    /// What keeps this rule from running on `kind`, in words (`[]` when it can go there).
    pub fn server_blockers_for(&self, kind: ServerKind) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        if kind.is_exchange() && !self.match_all {
            out.push("mail matching any one of its conditions");
        }
        if self.sent {
            out.push("mail you send");
        }
        // The script tells the person by the addresses known here.
        if kind == ServerKind::Sieve && self.loses_by_absence() {
            out.push("deleting for good by whether it's sent to you");
        }
        out.extend(self.conditions.iter().chain(&self.exceptions).filter_map(|c| c.server_blocker(kind)));
        out.extend(self.actions.iter().filter_map(|a| a.server_blocker(kind)));
        if kind.is_exchange() {
            // One list of words for each test, and one folder for the copies: two of the same
            // test would become either of them.
            if self.doubled(&self.conditions, false) || self.doubled(&self.exceptions, true) {
                out.push("the same test twice");
            }
            if self.actions.iter().filter(|a| matches!(a, RuleAction::CopyTo(_))).count() > 1 {
                out.push("copying to several folders");
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether `tests` has two of one that Exchange keeps once, and what it would make of them is
    /// something else. `either`: any of them is enough (exceptions), as any word of a list is.
    /// Two tests of the sender, the recipients or the subject have always become one list: still
    /// so, but where the mail would then leave, or be lost.
    fn doubled(&self, tests: &[Condition], either: bool) -> bool {
        let grave = self.sends() || self.actions.contains(&RuleAction::DeleteForGood);
        let kind = |c: &Condition| match c {
            Condition::From(_) | Condition::FromAny(_) if !either && grave => Some(0),
            Condition::To(_) | Condition::ToAny(_) if !either && grave => Some(1),
            Condition::Subject(_) | Condition::SubjectAny(_) if !either && grave => Some(2),
            Condition::Body(_) if !either => Some(3),
            Condition::SubjectOrBody(_) if !either => Some(4),
            Condition::Header { .. } if !either => Some(5),
            Condition::Importance(_) => Some(6),
            Condition::Sensitivity(_) => Some(7),
            Condition::Category(_) => Some(8),
            Condition::Size { .. } => Some(9),
            Condition::Received { .. } => Some(10),
            _ => None,
        };
        let mut seen = Vec::new();
        tests.iter().filter_map(kind).any(|k| {
            let again = seen.contains(&k);
            seen.push(k);
            again
        })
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
        self.server_ready_for(ServerKind::Exchange)
    }

    /// Whether an IMAP account's Sieve can run this rule as it is.
    pub fn sieve_ready(&self) -> bool {
        self.server_ready_for(ServerKind::Sieve)
    }
}
