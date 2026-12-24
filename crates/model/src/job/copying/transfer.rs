// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail moved or copied from one account to another: the carnet (one [`TransferLot`] per 500
//! messages at most, kept with the source account), its steps and its limits, and the jobs and
//! events that carry them ([`crate::Job::Transfer`], [`crate::Event::Transfer`]).
//!
//! A message is read where it is and set aside on this computer, filed in the target account,
//! checked there, and only then, for a move, deleted where it was. Each state is written before
//! what it announces is done, so a cut or a restart goes on from where it was. A carnet read
//! back from the disk is hostile until [`TransferLot::check`] has passed it.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{AccountConfig, FOLLOW_UP_COMPLETE, FollowUp, MAX_ARCHIVE_BATCH, MessageKey, Summary, is_keyword};

mod limits;
pub use limits::{SIZE_LIMITS_DOC, SIZE_LIMITS_FOLDERS, SIZE_LIMITS_MAX_BYTES, SizeLimits};

/// The most messages one step reads or files, so an opened message goes between two steps.
pub const TRANSFER_STEP_MESSAGES: usize = 20;
/// The most bytes one step reads or files (one message at least, whatever its size).
pub const TRANSFER_STEP_BYTES: u64 = 16 << 20;
/// The largest message that goes from one account to another.
pub const TRANSFER_MAX_BYTES: u64 = 64 << 20;
/// The largest carnet file read back.
pub const TRANSFER_LOT_MAX_BYTES: usize = 4 << 20;
/// The most copies of a message, already in the target folder, that an entry names.
pub const TRANSFER_BEFORE_MAX: usize = 100;
/// How many times a message is filed when the server's answer is lost and no copy is found.
pub const TRANSFER_TRIES: u8 = 3;

/// The most keywords a message takes along, and the longest one or its category's name, in bytes.
const KEYWORDS_MAX: usize = 64;
const KEYWORD_BYTES: usize = 255;
/// The longest title of a follow-up, in bytes (255 characters), and the last second of a date.
const TITLE_BYTES: usize = 1020;
const LAST_SECOND: i64 = 253_402_300_799;
/// The longest reason kept, in bytes: a server's words may be any length.
const WHY_BYTES: usize = 500;
/// The most times a message handed over is looked for without an answer before its original comes
/// back, and the longest it waits for one, in seconds (its account may never be connected again).
pub const TRANSFER_LOOKS_MAX: u8 = 5;
pub const TRANSFER_UNANSWERED_MAX: i64 = 86_400;
/// The longest id a server's copy, a folder or an account has in a carnet, in bytes.
const ID_BYTES: usize = 4096;

/// Why a message, or a whole gesture, stays where it is.
pub const TRANSFER_OUTBOX: &str = "mail in the Outbox stays there until it is sent";
pub const TRANSFER_EVENT: &str = "an appointment doesn't go from one calendar to another yet";
pub const TRANSFER_NOT_MAIL: &str = "it isn't a message";
pub const BROWSER_TRANSFER: &str = "mail goes between accounts in the desktop app";
pub const TRANSFER_TOO_BIG: &str = "it is larger than 64 MB";
/// With the size its server allows, for `{error}`.
pub const TRANSFER_TOO_LARGE: &str = "it is too large for its new folder, largest message allowed: {error}";
pub const TRANSFER_GRAPH_TOO_BIG: &str = "it is larger than its Microsoft 365 mailbox takes";
pub const TRANSFER_GRAPH_TEXT: &str = "its text alone is larger than Microsoft 365 takes";
pub const TRANSFER_GRAPH_FILES: &str = "it has more attachments than Microsoft 365 takes";
pub const TRANSFER_GRAPH_SHARED: &str = "Microsoft 365 takes attachments of 3 MB or more only in the account's own mailbox";
pub const TRANSFER_GRAPH_ELSEWHERE: &str = "the address given for its attachments isn't one of Microsoft's";
pub const TRANSFER_GRAPH_PROTECTED: &str = "Microsoft 365 wouldn't keep this signed or encrypted message as it is";
pub const TRANSFER_GRAPH_BUSY: &str = "Microsoft 365 keeps asking to wait before it takes more mail";
pub const TRANSFER_GRAPH_STALLED: &str = "the connection to Microsoft 365 kept failing as its attachments were sent";
pub const TRANSFER_QUOTA: &str = "the target mailbox is full";
pub const TRANSFER_DISK_FULL: &str = "this computer's disk is full";
pub const TRANSFER_TARGET_CHANGED: &str = "the target account's server changed in the meantime";
pub const TRANSFER_SOURCE_CHANGED: &str = "their account's server changed in the meantime";
pub const TRANSFER_MAYBE_TWICE: &str = "a copy may also be in the target folder";
/// [`TRANSFER_MAYBE_TWICE`] in Microsoft 365, where a message is made among the deleted ones first.
pub const TRANSFER_GRAPH_LEFT: &str = "a copy may also be in the target folder, or an unfinished one in Deleted Items";
pub const TRANSFER_CANCELLED: &str = "cancelled";
pub const TRANSFER_UNCONFIRMED: &str = "the server didn't say whether it kept it";
pub const TRANSFER_ARCHIVE_TARGET: &str = "the online archive can only be read here";
pub const TRANSFER_NOT_LISTED: &str = "the message read isn't the one in the list";
pub const TRANSFER_LOST: &str = "its transfer is no longer on this computer";
pub const TRANSFER_UNDO_CHANGED: &str = "they were moved, deleted or changed since";
pub const TRANSFER_UNDO_LATER: &str = "their account can't be asked where they are now; undo again once it is connected";
pub const TRANSFER_UNDO_LAST: &str = "their originals are no longer where they were, so these copies stay";
pub const TRANSFER_UNDO_NO_PLACE: &str = "the folder they would go to is no longer there";
pub const TRANSFER_TOO_MANY: &str = "more than 50,000 messages at once";
pub const JMAP_ONE_PER_MESSAGE_ID: &str = "this server keeps one message for each Message-ID";

/// Every reason above, for the interface to have each in its languages.
pub const TRANSFER_REFUSALS: &[&str] = &[
    TRANSFER_OUTBOX,
    TRANSFER_EVENT,
    TRANSFER_NOT_MAIL,
    BROWSER_TRANSFER,
    TRANSFER_TOO_BIG,
    TRANSFER_TOO_LARGE,
    TRANSFER_GRAPH_TOO_BIG,
    TRANSFER_GRAPH_TEXT,
    TRANSFER_GRAPH_FILES,
    TRANSFER_GRAPH_SHARED,
    TRANSFER_GRAPH_ELSEWHERE,
    TRANSFER_GRAPH_PROTECTED,
    TRANSFER_GRAPH_BUSY,
    TRANSFER_GRAPH_STALLED,
    TRANSFER_QUOTA,
    TRANSFER_DISK_FULL,
    TRANSFER_TARGET_CHANGED,
    TRANSFER_SOURCE_CHANGED,
    TRANSFER_MAYBE_TWICE,
    TRANSFER_GRAPH_LEFT,
    TRANSFER_CANCELLED,
    TRANSFER_UNCONFIRMED,
    TRANSFER_ARCHIVE_TARGET,
    TRANSFER_NOT_LISTED,
    TRANSFER_LOST,
    TRANSFER_TOO_MANY,
    TRANSFER_UNDO_CHANGED,
    TRANSFER_UNDO_LATER,
    TRANSFER_UNDO_LAST,
    TRANSFER_UNDO_NO_PLACE,
    JMAP_ONE_PER_MESSAGE_ID,
];

/// Whether `why` is one of them, an amount in it or not.
pub fn is_transfer_refusal(why: &str) -> bool {
    TRANSFER_REFUSALS.iter().any(|r| r.strip_suffix("{error}").map_or(*r == why, |head| why.starts_with(head)))
}

/// A batch of messages on their way from `source` to a folder of another account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferLot {
    /// Its number, which names its file: from a counter, never the clock.
    pub lot: u64,
    /// The account the messages are in.
    pub source: String,
    pub to_account: String,
    pub to_folder: String,
    /// The target's server when the user asked ([`target_server`]): nothing is filed on another.
    pub target_server: String,
    /// The source's server then: a message is read and deleted on that one only. Empty in a carnet
    /// from before it was kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_server: String,
    /// The originals stay.
    pub copy: bool,
    /// Sent by a rule, not by the user.
    #[serde(default)]
    pub by_rule: bool,
    /// Since when one of its messages is handed over with no answer (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unanswered_since: Option<i64>,
    pub entries: Vec<TransferEntry>,
}

/// One message of a lot. Its Message-ID and SHA-256 are known once it has been read; its size
/// before that is what the list says, for a step's limits only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferEntry {
    pub key: MessageKey,
    pub marks: TransferMarks,
    /// What the list says its Message-ID is, when it can be told: the message read is this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed_id: Option<String>,
    /// Without angle brackets; none when it has none that can be searched for as it is.
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
    /// How many times it was looked for in the target, once handed over.
    #[serde(default)]
    pub looks: u8,
    pub state: TransferState,
}

/// What goes along with a message besides its source.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferMarks {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub forwarded: bool,
    pub draft: bool,
    /// When its server received it (Unix seconds).
    pub received: Option<i64>,
    /// Its follow-up: its days (floating midnights), its reminder and its title.
    #[serde(skip_serializing_if = "FollowUp::is_none")]
    pub follow_up: FollowUp,
    /// When that was done (Unix seconds), once it is marked complete; 0: not known.
    #[serde(skip_serializing_if = "is_zero")]
    pub completed: i64,
    /// Its keywords, each with its category's name (empty: not a category), for the servers that
    /// keep categories by name.
    pub categories: Vec<(String, String)>,
}

/// Where a message is on its way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "camelCase")]
pub enum TransferState {
    /// To be read.
    Waiting,
    /// Read and set aside on this computer.
    Staged,
    /// Written before it is handed to the target: the copies its folder had already, and the UID
    /// it would give next (IMAP).
    Sending {
        #[serde(default)]
        before: Vec<String>,
        #[serde(default)]
        uid_next: Option<u32>,
        #[serde(default)]
        tries: u8,
    },
    /// In the target and checked there.
    Filed { id: String },
    /// It stays where it was.
    Kept { why: String },
}

/// Which entries a step takes ([`TransferLot::step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOf {
    Waiting,
    Staged,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl TransferMarks {
    /// Whether its follow-up is marked complete.
    pub fn complete(&self) -> bool {
        self.categories.iter().any(|(k, _)| k.eq_ignore_ascii_case(FOLLOW_UP_COMPLETE))
    }

    /// What the list knows of a message. The names of its categories and its follow-up are the caller's to give.
    pub fn of(m: &Summary) -> TransferMarks {
        TransferMarks {
            seen: m.flags.seen,
            flagged: m.flags.flagged,
            answered: m.flags.answered,
            forwarded: m.flags.forwarded,
            draft: m.flags.draft,
            follow_up: FollowUp::default(),
            completed: 0,
            received: [m.received, m.date].into_iter().find(|t| *t > 0),
            categories: m
                .flags
                .keywords
                .iter()
                .filter(|k| is_keyword(k) && !k.eq_ignore_ascii_case(crate::OTHER))
                .take(KEYWORDS_MAX)
                .map(|k| (k.clone(), String::new()))
                .collect(),
        }
    }
}

impl TransferEntry {
    pub fn waiting(m: &Summary) -> TransferEntry {
        TransferEntry {
            key: m.key.clone(),
            marks: TransferMarks::of(m),
            listed_id: plain_message_id(&m.message_id).map(str::to_string),
            message_id: None,
            size: (m.size > 0).then_some(u64::from(m.size)),
            sha256: None,
            looks: 0,
            state: TransferState::Waiting,
        }
    }

    /// Leave the message where it is, saying why (cut to what a carnet holds).
    pub fn keep(&mut self, why: &str) {
        self.state = TransferState::Kept { why: why.get(..why.floor_char_boundary(WHY_BYTES)).unwrap_or_default().to_string() };
    }

    /// Whether how it went is known: in the target, or staying.
    pub fn settled(&self) -> bool {
        matches!(self.state, TransferState::Filed { .. } | TransferState::Kept { .. })
    }

    /// Whether its source set aside is still needed.
    pub fn needs_source(&self) -> bool {
        matches!(self.state, TransferState::Staged | TransferState::Sending { .. })
    }

    fn check(&self, source: &str) -> Result<(), String> {
        let refuse = |what: &str| Err(format!("a transfer entry has {what}"));
        if self.key.account != source {
            return refuse("a message of another account");
        }
        if self.key.folder.is_empty() || self.key.folder.len() > ID_BYTES {
            return refuse("no folder, or one too long");
        }
        if [&self.message_id, &self.listed_id].into_iter().flatten().any(|m| plain_message_id(m) != Some(m)) {
            return refuse("a Message-ID that isn't plain");
        }
        if self.sha256.as_deref().is_some_and(|s| !is_sha256(s)) {
            return refuse("a damaged fingerprint");
        }
        if self.marks.categories.len() > KEYWORDS_MAX
            || self.marks.categories.iter().any(|(k, n)| !is_keyword(k) || n.len() > KEYWORD_BYTES || n.chars().any(char::is_control))
        {
            return refuse("too many categories, or a damaged one");
        }
        let f = &self.marks.follow_up;
        if [f.start, f.due, f.reminder, self.marks.completed].iter().any(|t| !(0..=LAST_SECOND).contains(t))
            || f.title.len() > TITLE_BYTES
            || f.title.chars().any(char::is_control)
        {
            return refuse("a damaged follow-up");
        }
        match &self.state {
            TransferState::Sending { before, tries, .. } => {
                if before.len() > TRANSFER_BEFORE_MAX || before.iter().any(|b| b.len() > ID_BYTES) || *tries > TRANSFER_TRIES {
                    return refuse("too many copies before it, or too many tries");
                }
            }
            TransferState::Filed { id } if id.len() > ID_BYTES => return refuse("an id too long"),
            TransferState::Kept { why } if why.len() > WHY_BYTES => return refuse("a reason too long"),
            _ => {}
        }
        if self.needs_source() && (self.sha256.is_none() || self.size.is_none()) {
            return refuse("no fingerprint of its source");
        }
        Ok(())
    }
}

impl TransferLot {
    /// A lot read back from the disk: refused when it's too large, damaged or past a limit.
    pub fn from_json(bytes: &[u8]) -> Result<TransferLot, String> {
        if bytes.len() > TRANSFER_LOT_MAX_BYTES {
            return Err("the transfer file is too large".into());
        }
        let lot: TransferLot = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        lot.check()?;
        Ok(lot)
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Whether every limit holds, and each entry is one Quatrelle could have written.
    pub fn check(&self) -> Result<(), String> {
        if self.entries.len() > MAX_ARCHIVE_BATCH {
            return Err("too many messages in a transfer".into());
        }
        if self.source.is_empty() || self.to_account.is_empty() || self.source == self.to_account {
            return Err("a transfer needs two accounts".into());
        }
        if self.to_folder.is_empty()
            || [&self.source, &self.to_account, &self.to_folder, &self.target_server, &self.source_server].iter().any(|s| s.len() > ID_BYTES)
        {
            return Err("a transfer has no folder to go to, or a name too long".into());
        }
        let mut seen = BTreeSet::new();
        for e in &self.entries {
            e.check(&self.source)?;
            if !seen.insert(&e.key) {
                return Err("a transfer has the same message twice".into());
            }
        }
        Ok(())
    }

    /// The entries (their places in the lot) of the next step: twenty messages or 16 MB, one at
    /// least when any is left.
    pub fn step(&self, from: StepOf) -> Vec<usize> {
        let mut taken = Vec::new();
        let mut bytes = 0u64;
        for (i, e) in self.entries.iter().enumerate() {
            let next = match from {
                StepOf::Waiting => e.state == TransferState::Waiting,
                StepOf::Staged => e.state == TransferState::Staged,
            };
            if !next {
                continue;
            }
            bytes = bytes.saturating_add(e.size.unwrap_or(0));
            if !taken.is_empty() && bytes > TRANSFER_STEP_BYTES {
                break;
            }
            taken.push(i);
            if taken.len() >= TRANSFER_STEP_MESSAGES {
                break;
            }
        }
        taken
    }

    /// Whether the account the messages are in is still on the server they were listed from.
    pub fn is_source(&self, account: &AccountConfig) -> bool {
        self.source_server.is_empty() || self.source_server == target_server(account)
    }

    /// Why a message whose answer never came stays: where a copy of it may be.
    pub fn maybe_twice(&self) -> &'static str {
        // As [`target_server`] writes it: the account may be gone.
        if self.target_server.starts_with("graph ") { TRANSFER_GRAPH_LEFT } else { TRANSFER_MAYBE_TWICE }
    }

    pub fn entry_mut(&mut self, key: &MessageKey) -> Option<&mut TransferEntry> {
        self.entries.iter_mut().find(|e| e.key == *key)
    }
}

/// Whether `s` is a SHA-256 as the carnet writes it (it names a file): 64 lowercase hex digits.
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A Message-ID that can be looked for as it is, without its angle brackets: not empty (`<>` says
/// a message has none), 998 bytes at most (a header line's limit), no control character.
pub fn plain_message_id(s: &str) -> Option<&str> {
    let id = s.trim_matches(['<', '>']).trim();
    (!id.is_empty() && id.len() <= 998 && !id.chars().any(char::is_control)).then_some(id)
}

/// Which mailbox on which server an account is, to see that it hasn't changed since: never a
/// secret (an address given with a password in it is left out of it).
pub fn target_server(c: &AccountConfig) -> String {
    let url = |kind: &str, url: &str| {
        // `https://name:password@host/…`: what comes before the `@` stays out of the file.
        let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
        let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
        let path = path.split(['?', '#']).next().unwrap_or_default();
        format!("{kind} {scheme}://{host}{path} {}", c.username)
    };
    let text = if let Some(u) = &c.jmap {
        url("jmap", u)
    } else if let Some(u) = &c.ews {
        url("ews", u)
    } else if let Some(u) = &c.graph {
        format!("{} {}", url("graph", u), c.oauth_tenant.as_deref().unwrap_or_default())
    } else if let Some(p) = &c.pop {
        format!("pop {}:{} {}", p.host, p.port, c.username)
    } else if c.is_local() {
        "local".to_string()
    } else {
        format!("imap {}:{} {}", c.imap.host, c.imap.port, c.username)
    };
    text.get(..text.floor_char_boundary(ID_BYTES)).unwrap_or_default().to_string()
}

/// What to do with a message whose filing was announced and never answered ([`sending_verdict`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The one new copy, ours if it is this message: its id.
    Filed(String),
    /// Nothing arrived: file it again.
    Again,
    /// It can't be told: the message stays where it was.
    Kept(&'static str),
}

/// What the target folder says of a message being filed: the copies it had `before`, those it has
/// `now` (their ids), and how many times it was filed. The one new copy is still to be looked at:
/// only what's in it says it is this message.
pub fn sending_verdict(before: &[String], now: &[String], tries: u8) -> Verdict {
    let mut new = now.iter().filter(|id| !before.contains(id));
    match (new.next(), new.next()) {
        // A folder with as many copies as an entry can name may hide the new one.
        (None, _) if now.len() >= TRANSFER_BEFORE_MAX => Verdict::Kept(TRANSFER_MAYBE_TWICE),
        (None, _) if tries < TRANSFER_TRIES => Verdict::Again,
        (None, _) => Verdict::Kept(TRANSFER_UNCONFIRMED),
        (Some(id), None) => Verdict::Filed(id.clone()),
        _ => Verdict::Kept(TRANSFER_MAYBE_TWICE),
    }
}

/// A step of a transfer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Job {
    /// Read the next messages of a lot and set them aside (`account`: the source).
    Read { account: String, lot: u64 },
    /// File the next messages set aside and check them (`account`: the target). `local`: the
    /// target has no server, so it is done with the changes to the cache.
    File {
        account: String,
        from: String,
        lot: u64,
        #[serde(default)]
        local: bool,
    },
    /// Take finished entries out of the carnet, after the changes made before it (`account`: the
    /// source).
    Settle { account: String, lot: u64, keys: Vec<MessageKey> },
    /// Where the copies with these ids ([`TransferState::Filed`]) are in `folder` of the target
    /// `account` now, for `undo` to take them back: its folder is read again first, when its
    /// server can be reached. `local`: as for [`Job::File`].
    Find {
        account: String,
        folder: String,
        undo: u64,
        ids: Vec<String>,
        #[serde(default)]
        local: bool,
    },
    /// Whether the messages `keys` are still in `folder` of the source `account`, for `undo` to
    /// delete for good the copies made of them: read again as for [`Job::Find`].
    Check { account: String, folder: String, undo: u64, keys: Vec<MessageKey> },
}

impl Job {
    pub fn account(&self) -> &str {
        match self {
            Job::Read { account, .. }
            | Job::File { account, .. }
            | Job::Settle { account, .. }
            | Job::Find { account, .. }
            | Job::Check { account, .. } => account,
        }
    }

    /// The answer of a place that transfers nothing (the browser), `why` in its words: the rest
    /// of the lot stays where it is. None for a step that only follows another.
    pub fn refused(self, why: &str) -> Option<Event> {
        self.halted(Halt::Refuse { why: why.to_string() })
    }

    /// The answer when the account can't do its step now: nothing changed, it goes again later.
    pub fn waits(self, why: &str) -> Option<Event> {
        self.halted(Halt::Wait { why: why.to_string() })
    }

    fn halted(self, halt: Halt) -> Option<Event> {
        let halt = Some(halt);
        match self {
            Job::Read { account, lot } => Some(Event::Staged { account, lot, staged: Vec::new(), kept: Vec::new(), more: false, halt }),
            Job::File { account, from, lot, .. } => {
                Some(Event::Filed { account, from, lot, filed: Vec::new(), numbers: Vec::new(), kept: Vec::new(), more: false, halt })
            }
            Job::Settle { .. } => None,
            Job::Find { account, folder, undo, ids, .. } => Some(Event::Found { account, folder, undo, asked: ids, found: Vec::new(), read: false }),
            Job::Check { account, folder, undo, keys } => Some(Event::Checked { account, folder, undo, asked: keys, there: Vec::new(), read: false }),
        }
    }
}

/// Why a step stopped before its end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "halt", rename_all = "camelCase")]
pub enum Halt {
    /// Nothing changes: it goes on once the account is connected.
    Wait { why: String },
    /// The rest of the lot stays where it is.
    Refuse { why: String },
}

/// What a step came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "was", rename_all = "camelCase")]
pub enum Event {
    /// `more`: messages are left to read.
    Staged { account: String, lot: u64, staged: Vec<MessageKey>, kept: Vec<(MessageKey, String)>, more: bool, halt: Option<Halt> },
    /// Each message filed with its copy's id; `more`: messages set aside are left to file.
    /// `numbers`: the number each of these ids has in the lists of an account whose ids aren't
    /// numbers, given before anything lists it.
    Filed {
        account: String,
        from: String,
        lot: u64,
        filed: Vec<(MessageKey, String)>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        numbers: Vec<(String, u32)>,
        kept: Vec<(MessageKey, String)>,
        more: bool,
        halt: Option<Halt>,
    },
    /// `done`: the lot has no entry left.
    Settled { account: String, lot: u64, done: bool },
    /// The copies still in the folder, each its id and its message there. `read`: the folder was
    /// read again, so one of those `asked` about that isn't named is no longer there; else that
    /// isn't known. It says nothing of the others.
    Found {
        account: String,
        folder: String,
        undo: u64,
        #[serde(default)]
        asked: Vec<String>,
        found: Vec<(String, MessageKey)>,
        read: bool,
    },
    /// Those of the messages `asked` about still in the folder. `read`: as for [`Event::Found`].
    Checked { account: String, folder: String, undo: u64, asked: Vec<MessageKey>, there: Vec<MessageKey>, read: bool },
}

#[cfg(test)]
mod tests;
