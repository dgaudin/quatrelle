// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A rule: what it looks at (`judge` tells whether it holds for a message), what it does, where
//! it can run (`server`) and how it's kept (`stored`).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{FolderRole, Sensitivity};

mod judge;
mod server;
mod stored;

pub use judge::*;
pub use server::*;
pub use stored::*;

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
    /// The text of the message contains one of these.
    Body(Vec<String>),
    /// The subject or the text contains one of these.
    SubjectOrBody(Vec<String>),
    /// A header contains one of these: the one named, or any of them when `name` is empty (each
    /// looked at as it's written, `Name: value`).
    Header {
        #[serde(default)]
        name: String,
        any: Vec<String>,
    },
    /// Marked by its sender as of this importance: 1 high, 0 normal, -1 low.
    Importance(i8),
    /// Marked by its sender as normal, personal, private or confidential.
    Sensitivity(Sensitivity),
    /// Carrying this category (its name).
    Category(String),
    /// Of this size, in kilobytes (1,024 bytes): from `min`, to `max`, either left out.
    Size {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<u32>,
    },
    /// Received from `after` to `before` (Unix seconds), either left out.
    Received {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
    },
    /// The account's own address is the only one in To.
    OnlyToMe,
    /// The account's own address is in To.
    ToMe,
    /// The account's own address is in Cc.
    CcMe,
    /// The account's own address is in To or in Cc.
    ToOrCcMe,
    /// The account's own address isn't in To.
    NotToMe,
    /// An invitation to a meeting, or its update.
    MeetingRequest,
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
    /// Forward to these addresses, as one would by hand: from this account, with the original
    /// quoted and its files.
    Forward(Vec<String>),
    /// Forward to these addresses, the original attached whole.
    ForwardAsAttachment(Vec<String>),
    /// Send on to these addresses as it came: they see its own sender, and answer to them.
    Redirect(Vec<String>),
    /// Answer with a template (its title).
    Reply(String),
    /// Delete without going through Deleted Items.
    DeleteForGood,
    /// Put a copy in a folder (its path) of the same account.
    CopyTo(String),
    /// Mark as of this importance: 1 high, 0 normal, -1 low. A server alone does it.
    SetImportance(i8),
    /// Say so in a notification of its own, with these words (none: the rule's name).
    Notify(String),
}

/// What a rule kept on a server says when it would move mail into another account: the server
/// files mail in its own mailbox alone, so nothing is sent to it.
pub const ACROSS_ON_SERVER: &str = "a rule on the server can't move mail into another account";

/// The longest account id a rule's move into another account names, in bytes.
pub const MAX_RULE_ACCOUNT: usize = 256;
/// The longest folder path a rule's move into another account names, in bytes.
pub const MAX_RULE_FOLDER: usize = 2048;

/// The most addresses one action of a rule sends to.
pub const MAX_RULE_RECIPIENTS: usize = 50;
/// The longest text of a rule (words looked for, an address, a notification), in bytes.
pub const MAX_RULE_TEXT: usize = 2048;
/// The most conditions, exceptions or actions of a rule.
pub const MAX_RULE_PARTS: usize = 100;
/// The most values one condition of a rule looks for.
pub const MAX_RULE_VALUES: usize = 1000;

impl RuleAction {
    /// Whether what it names is within bounds: a move into another account names an account
    /// and a folder no longer than [`MAX_RULE_ACCOUNT`] / [`MAX_RULE_FOLDER`] bytes (a damaged
    /// rules file may say anything; one that names no account or folder there is moves
    /// nothing), a sending goes to [`MAX_RULE_RECIPIENTS`] at most.
    pub fn within_bounds(&self) -> bool {
        match self {
            RuleAction::MoveToAccount { account, folder } => account.len() <= MAX_RULE_ACCOUNT && folder.len() <= MAX_RULE_FOLDER,
            RuleAction::Forward(to) | RuleAction::ForwardAsAttachment(to) | RuleAction::Redirect(to) => {
                to.len() <= MAX_RULE_RECIPIENTS && to.iter().all(|a| a.len() <= MAX_RULE_TEXT)
            }
            RuleAction::Reply(t) | RuleAction::Notify(t) => t.len() <= MAX_RULE_TEXT,
            RuleAction::MoveTo(_)
            | RuleAction::MoveToRole(_)
            | RuleAction::MarkRead
            | RuleAction::Flag
            | RuleAction::Pin
            | RuleAction::Categorize(_)
            | RuleAction::Delete
            | RuleAction::DeleteForGood
            | RuleAction::CopyTo(_)
            | RuleAction::SetImportance(_) => true,
        }
    }

    /// Whether it makes a message leave by itself.
    pub fn sends(&self) -> bool {
        !self.recipients().is_empty() || matches!(self, RuleAction::Reply(_))
    }

    /// The addresses it sends to, as the rule names them (an answer goes to the sender).
    pub fn recipients(&self) -> &[String] {
        match self {
            RuleAction::Forward(to) | RuleAction::ForwardAsAttachment(to) | RuleAction::Redirect(to) => to,
            _ => &[],
        }
    }

    /// Whether doing it twice does something else than doing it once: a message sent, a copy
    /// made, a notification shown. What a server did isn't done again here.
    pub fn once(&self) -> bool {
        self.sends() || matches!(self, RuleAction::CopyTo(_) | RuleAction::Notify(_))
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
    /// It does nothing for mail any one of these holds for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<Condition>,
    /// Run on mail this account sends, once it's in Sent, instead of on mail that comes in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sent: bool,
    /// A rule another version of Quatrelle wrote with parts this one doesn't know, as it wrote
    /// it: it does nothing here and goes back to the file as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aside: Option<String>,
    /// What the person agreed it may do by itself (send to an address, delete for good), as the
    /// engine writes it. Kept in the file of the rules ([`KeptRules`]) and nowhere else: neither a
    /// command, nor a file brought in, nor a server's script says it for them.
    #[serde(skip)]
    pub agreed: BTreeSet<String>,
}

impl Default for Rule {
    fn default() -> Rule {
        Rule {
            name: String::new(),
            enabled: true,
            account: None,
            conditions: Vec::new(),
            match_all: true,
            actions: Vec::new(),
            stop: false,
            server: false,
            remote_id: None,
            priority: None,
            refused: None,
            exceptions: Vec::new(),
            sent: false,
            aside: None,
            agreed: BTreeSet::new(),
        }
    }
}

fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests;
