// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Bank account numbers in mail: the classic invoice fraud changes the RIB/IBAN in a message
//! from someone the victim already writes to. The module is pure: it pulls IBANs out of a
//! message's text, validates them (ISO 13616 length per country, mod-97 check digits), and
//! keeps, per correspondent, a salted hash of each IBAN seen plus its last four characters —
//! never the IBAN itself. A new IBAN for a known correspondent, or a text asking for a change
//! of bank details, is a finding; an outgoing message carrying an IBAN never sent before is
//! one too. Messages that vanish from the server without a local action are counted here as
//! well. PDF attachments are an extension point: nothing is extracted from them yet.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::organize::rulewatch::Severity;

#[cfg(test)]
mod tests;

/// The document's schema version.
pub const SCHEMA: u32 = 1;
/// At most this many IBANs read out of one message.
pub const MAX_IBANS_PER_MESSAGE: usize = 20;
/// Hashes kept per correspondent (the recent ones; older ones are forgotten).
const MAX_HASHES_PER_CORRESPONDENT: usize = 8;
/// Hashes kept of the IBANs seen in sent mail.
const MAX_SENT_HASHES: usize = 200;
/// Vanished-message records kept.
pub const MAX_VANISHED: usize = 500;
/// Kept findings (for the alert banner), most recent last.
pub const MAX_FINDINGS: usize = 50;
/// A burst of vanishings in Sent Items: this many recent messages in the last hour is a warning.
pub const BURST_COUNT: u32 = 5;
/// The burst window, in seconds.
pub const BURST_WINDOW_SECS: i64 = 3600;
/// A vanished message counts toward a burst only when it was sent this recently (seconds):
/// what an intruder hides is what they just sent, while archiving, retention policies and
/// clean-ups take old mail.
pub const RECENT_SECS: i64 = 7 * 86_400;

/// IBAN total length per country (ISO 13616), for the countries seen in mail. A country not
/// listed is none: two letters that aren't one, with words after them, pass the mod-97 check
/// once in 97 tries.
const LENGTHS: &[(&str, usize)] = &[
    ("AD", 24),
    ("AE", 23),
    ("AL", 28),
    ("AT", 20),
    ("AZ", 28),
    ("BA", 20),
    ("BE", 16),
    ("BG", 22),
    ("BH", 22),
    ("BR", 29),
    ("BY", 28),
    ("CH", 21),
    ("CR", 22),
    ("CY", 28),
    ("CZ", 24),
    ("DE", 22),
    ("DK", 18),
    ("DO", 28),
    ("EE", 20),
    ("EG", 29),
    ("ES", 24),
    ("FI", 18),
    ("FR", 27),
    ("GB", 22),
    ("GE", 22),
    ("GI", 23),
    ("GR", 27),
    ("GT", 28),
    ("HR", 21),
    ("HU", 28),
    ("IE", 22),
    ("IL", 23),
    ("IQ", 23),
    ("IS", 26),
    ("IT", 27),
    ("JO", 30),
    ("KW", 30),
    ("KZ", 20),
    ("LB", 28),
    ("LI", 21),
    ("LT", 20),
    ("LU", 20),
    ("LV", 21),
    ("MC", 27),
    ("MD", 24),
    ("ME", 22),
    ("MK", 19),
    ("MR", 27),
    ("MT", 31),
    ("MU", 30),
    ("NL", 18),
    ("NO", 15),
    ("PK", 24),
    ("PL", 28),
    ("PS", 29),
    ("PT", 25),
    ("QA", 29),
    ("RO", 24),
    ("RS", 22),
    ("SA", 24),
    ("SE", 24),
    ("SI", 19),
    ("SK", 24),
    ("SM", 27),
    ("TN", 24),
    ("TR", 26),
    ("UA", 29),
    ("VG", 24),
    ("XK", 20),
];

/// The mod-97 check (ISO 7064): the IBAN with its first four characters moved to the end,
/// letters as A=10..Z=35, must be 1 modulo 97.
pub fn mod97(iban: &str) -> bool {
    if iban.len() < 5 || !iban.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let rotated: String = iban.chars().cycle().skip(4).take(iban.len()).collect();
    let mut rem: u32 = 0;
    for c in rotated.chars() {
        let v: u32 = if c.is_ascii_digit() {
            c.to_digit(10).unwrap_or(0)
        } else if c.is_ascii_uppercase() {
            u32::from(c as u8 - b'A') + 10
        } else {
            return false;
        };
        // rem = (rem*10 + d) % 97, one decimal digit at a time; a letter (10..=35) is two.
        if v < 10 {
            rem = (rem * 10 + v) % 97;
        } else {
            rem = (rem * 10 + v / 10) % 97;
            rem = (rem * 10 + v % 10) % 97;
        }
    }
    rem == 1
}

/// Whether `iban` is well-formed: a listed country's two capital letters, two check digits,
/// that country's length and the mod-97 check.
pub fn valid(iban: &str) -> bool {
    let b = iban.as_bytes();
    if b.len() < 15 || b.len() > 34 || !b[..2].iter().all(u8::is_ascii_uppercase) || !b[2..4].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let country = &iban[..2];
    match LENGTHS.iter().find(|(c, _)| *c == country) {
        Some((_, l)) if *l == b.len() => mod97(iban),
        _ => false,
    }
}

/// Whether a word, as written, can start an IBAN: two capital letters, then two digits
/// (`FR76`, `FR7630006…`). Ordinary words don't (« at 12 … », « on 12 March … »).
fn starts_iban(word: &str) -> bool {
    let b = word.as_bytes();
    b.len() >= 4 && b[..2].iter().all(u8::is_ascii_uppercase) && b[2..4].iter().all(u8::is_ascii_digit)
}

/// The IBANs in a text, normalized (upper-case, no spaces), valid ones only, in order of
/// appearance, each once. A candidate is a run of letters, digits and spaces that starts with a
/// word written as an IBAN starts ([`starts_iban`]). Hostile input is bounded: one pass, capped
/// count.
pub fn extract(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // Runs of letters, digits and spaces; within a run, the consecutive words from one that
    // starts like an IBAN, as long as their compacted length stays within the IBAN bounds, are
    // candidates (so "Payez sur FR76 3000 …" reads the IBAN, and a lone word does too).
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let flush_run = |words: &mut Vec<String>, word: &mut String, out: &mut Vec<String>| {
        if !word.is_empty() {
            words.push(std::mem::take(word));
        }
        // Hostile input is bounded: a punctuation-free blob can't make the work grow past this.
        words.truncate(256);
        for start in 0..words.len() {
            if !words.get(start).is_some_and(|w| starts_iban(w)) {
                continue;
            }
            let mut compact = String::new();
            for w in &words[start..] {
                // A word that would make it too long ends the candidate (the words are ASCII).
                if compact.len() + w.len() > 34 {
                    break;
                }
                compact.extend(w.chars().map(|c| c.to_ascii_uppercase()));
                if (15..=34).contains(&compact.len()) && valid(&compact) && !out.contains(&compact) {
                    out.push(compact.clone());
                    if out.len() >= MAX_IBANS_PER_MESSAGE {
                        words.clear();
                        return;
                    }
                }
            }
        }
        words.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else if c.is_whitespace() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            flush_run(&mut words, &mut word, &mut out);
        }
    }
    flush_run(&mut words, &mut word, &mut out);
    out
}

/// Texts that ask for a change of bank details, matched on the accent-stripped, lower-case
/// text. French and English; the list is meant to grow.
const CHANGE_PHRASES: &[&str] = &[
    "nouveau rib",
    "nouveaux rib",
    "nouveau compte bancaire",
    "nouvel iban",
    "changement de rib",
    "changement de coordonnees bancaires",
    "coordonnees bancaires changees",
    "modification de vos coordonnees bancaires",
    "mise a jour de vos coordonnees bancaires",
    "veuillez utiliser ce nouveau rib",
    "merci de prendre en compte ce nouveau rib",
    "new bank details",
    "new bank account",
    "new iban",
    "change of bank details",
    "changed our bank account",
    "bank account has changed",
    "updated bank details",
    "please use this new account",
    "wire the payment to the new account",
    "wire to the new account",
];

/// `text` with its accents folded to plain letters and lower-cased, for phrase matching.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let f = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'A',
            'Ç' => 'C',
            'È' | 'É' | 'Ê' | 'Ë' => 'E',
            'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
            'Ñ' => 'N',
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
            'Ý' => 'Y',
            other => other,
        };
        out.push(f.to_ascii_lowercase());
    }
    out
}

/// Whether `text` asks for a change of bank details (a new RIB/IBAN), in French or English.
pub fn asks_change(text: &str) -> bool {
    let folded = fold(text);
    CHANGE_PHRASES.iter().any(|p| folded.contains(p))
}

/// FNV-1a of the salt and the IBAN: what's kept instead of the IBAN itself.
pub fn hash(salt: u64, iban: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ salt;
    for b in iban.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// What's kept of one correspondent: the hashes of the IBANs their mail carried, the last four
/// characters of the latest one (for display), and when they were first seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Correspondent {
    #[serde(default)]
    pub hashes: Vec<u64>,
    #[serde(default)]
    pub last4: String,
    #[serde(default)]
    pub first_seen: i64,
    #[serde(default)]
    pub seen: u64,
    /// When the newest message read from them came to the server (its clock, never the date a
    /// sender writes): a number in older mail read after it (a first sync, newest first) is
    /// their history, not a change.
    #[serde(default)]
    pub latest: i64,
    /// The numbers of the oldest message read from them, while nothing older was: mail read
    /// newest first makes it their baseline, and an older message read after it, without its
    /// numbers, finds the change reading in order would have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unchecked: Option<Unchecked>,
}

/// The numbers of a correspondent's oldest message read, not yet compared with an older one
/// ([`Correspondent::unchecked`]): their hashes, the last four characters of its last one,
/// whether it asked for a change of bank details, and when it came to the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unchecked {
    #[serde(default)]
    pub hashes: Vec<u64>,
    #[serde(default)]
    pub last4: String,
    #[serde(default)]
    pub asked: bool,
    #[serde(default)]
    pub came: i64,
}

/// A message vanished from a folder on the server without a local action: when, which folder,
/// and whether it was recent mail (sent within [`RECENT_SECS`]). Never any of its content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vanished {
    pub at: i64,
    pub folder: String,
    #[serde(default)]
    pub recent: bool,
}

/// A finding of the client-side fraud watch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FraudFinding {
    /// `who`'s mail carries a bank account number never seen from them (`last4` shown; the
    /// number itself is never kept). `asked` when the text asks for the change: critical.
    NewBankDetails { who: String, last4: String, asked: bool },
    /// An outgoing message carries a bank account number never seen in sent mail.
    UnknownOutgoing { last4: String },
    /// Messages vanished from `folder` without a local action. No longer a finding (mail
    /// deleted on another device vanishes the same way): read from documents written before.
    Vanished { folder: String, count: u32 },
    /// A burst of recent messages vanishing from `folder` (Sent Items) within the last hour: a
    /// warning, since deleting them on another device looks the same.
    VanishedBurst { folder: String, count: u32 },
}

impl FraudFinding {
    pub fn severity(&self) -> Severity {
        match self {
            FraudFinding::NewBankDetails { asked: true, .. } => Severity::Critical,
            _ => Severity::Warning,
        }
    }

    /// A stable key, so a finding is notified once.
    pub fn key(&self) -> String {
        match self {
            FraudFinding::NewBankDetails { who, last4, asked } => format!("iban:{who}:{last4}:{asked}"),
            FraudFinding::UnknownOutgoing { last4 } => format!("iban-out:{last4}"),
            FraudFinding::Vanished { folder, count } => format!("vanished:{folder}:{count}"),
            FraudFinding::VanishedBurst { folder, count } => format!("vanished-burst:{folder}:{count}"),
        }
    }
}

/// The per-account document: the correspondents' IBAN hashes, the sent mail's, the vanished
/// messages and the recent findings. Schema-versioned; no message content, no full IBAN, no
/// secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FraudDoc {
    pub schema: u32,
    #[serde(default)]
    pub salt: u64,
    #[serde(default)]
    pub correspondents: BTreeMap<String, Correspondent>,
    #[serde(default)]
    pub sent_hashes: Vec<u64>,
    #[serde(default)]
    pub vanished: Vec<Vanished>,
    #[serde(default)]
    pub findings: Vec<FraudFinding>,
    /// The prints of the messages with a bank account number already read ([`print`]), the
    /// recent ones: a source written again (downloaded anew, moved) isn't read twice.
    #[serde(default)]
    pub read: Vec<u64>,
}

/// The prints of messages read kept ([`FraudDoc::read`]).
pub const MAX_READ: usize = 2000;

/// A message's print: FNV-1a of its whole source, what [`FraudDoc::read`] keeps instead of it.
pub fn print(raw: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in raw {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl FraudDoc {
    /// Whether the message of this print was read, noting it as read when it wasn't.
    pub fn read_before(&mut self, print: u64) -> bool {
        if self.read.contains(&print) {
            return true;
        }
        self.read.push(print);
        if self.read.len() > MAX_READ {
            let drop = self.read.len() - MAX_READ;
            self.read.drain(..drop);
        }
        false
    }

    pub fn new(salt: u64) -> Self {
        FraudDoc { schema: SCHEMA, salt, ..Default::default() }
    }

    fn keep_finding(&mut self, f: FraudFinding) {
        self.findings.push(f);
        if self.findings.len() > MAX_FINDINGS {
            let drop = self.findings.len() - MAX_FINDINGS;
            self.findings.drain(..drop);
        }
    }
}

/// An incoming message's text, from `from`: the valid IBANs in it are recorded under the
/// correspondent; a new one for a correspondent already known is a finding (critical when the
/// text asks for the change). The numbers of a correspondent's first message are the baseline,
/// however many, and a number the user sent (quoted back in a reply) is none of theirs.
/// Answers the findings, and whether anything was recorded (the document is to be kept).
pub fn audit_incoming(doc: &mut FraudDoc, now: i64, from: &str, text: &str) -> (Vec<FraudFinding>, bool) {
    let ibans = extract(text);
    let asked = !ibans.is_empty() && asks_change(text);
    audit_found(doc, now, now, from, &ibans, asked)
}

/// [`audit_incoming`] for what was read out of a message already ([`extract`], [`asks_change`]),
/// and `came`, when it came to the server: a number new for a known correspondent in a message
/// older than the newest read from them is recorded, not a finding. A message older than all
/// read from them is compared the other way: the oldest one read before it ([`Unchecked`]) is a
/// finding when it carries a number this one doesn't, as reading in order would have found
/// (mail read newest first, its downloads apart, gives what mail read in order does).
pub fn audit_found(doc: &mut FraudDoc, now: i64, came: i64, from: &str, ibans: &[String], asked: bool) -> (Vec<FraudFinding>, bool) {
    let who = from.trim().to_lowercase();
    if who.is_empty() {
        return (Vec::new(), false);
    }
    let salt = doc.salt;
    let found: Vec<(u64, String)> = ibans
        .iter()
        .take(MAX_IBANS_PER_MESSAGE)
        .map(|iban| (hash(salt, iban), iban.get(iban.len().saturating_sub(4)..).unwrap_or_default().to_string()))
        .filter(|(h, _)| !doc.sent_hashes.contains(h))
        .collect();
    if found.is_empty() {
        return (Vec::new(), false);
    }
    // Met for the first time: everything this message carries is the baseline.
    let fresh = !doc.correspondents.contains_key(&who);
    let older = doc.correspondents.get(&who).is_some_and(|c| came < c.latest);
    // Older than every message read from them: the oldest of those is compared with it.
    let earliest = doc.correspondents.get(&who).and_then(|c| c.unchecked.as_ref()).filter(|u| came < u.came);
    let changed = earliest.filter(|u| u.hashes.iter().any(|h| !found.iter().any(|(f, _)| f == h))).map(|u| (u.last4.clone(), u.asked));
    let baseline = (fresh || earliest.is_some()).then(|| Unchecked {
        hashes: found.iter().map(|(h, _)| *h).collect(),
        last4: found.last().map(|(_, l)| l.clone()).unwrap_or_default(),
        asked,
        came,
    });
    let mut out = Vec::new();
    let mut recorded = false;
    if let Some((last4, asked)) = changed {
        out.push(FraudFinding::NewBankDetails { who: who.clone(), last4, asked });
    }
    for (h, last4) in found {
        let rec = doc.correspondents.entry(who.clone()).or_insert_with(|| Correspondent {
            hashes: Vec::new(),
            last4: last4.clone(),
            first_seen: now,
            seen: 0,
            latest: came,
            unchecked: None,
        });
        rec.seen = rec.seen.saturating_add(1);
        rec.latest = rec.latest.max(came);
        if !rec.hashes.contains(&h) {
            if !fresh && !older {
                out.push(FraudFinding::NewBankDetails { who: who.clone(), last4: last4.clone(), asked });
            }
            rec.hashes.push(h);
            if rec.hashes.len() > MAX_HASHES_PER_CORRESPONDENT {
                let drop = rec.hashes.len() - MAX_HASHES_PER_CORRESPONDENT;
                rec.hashes.drain(..drop);
            }
            recorded = true;
        }
        if !older {
            rec.last4 = last4;
        }
    }
    if let Some(u) = baseline
        && let Some(rec) = doc.correspondents.get_mut(&who)
    {
        rec.unchecked = Some(u);
        recorded = true;
    }
    for f in &out {
        doc.keep_finding(f.clone());
    }
    (out, recorded)
}

/// An outgoing message's text: an IBAN never seen in sent mail is a finding (a warning; the
/// message still goes out — the user confirms by phone). The IBANs are then recorded as sent.
pub fn audit_outgoing(doc: &mut FraudDoc, text: &str) -> Vec<FraudFinding> {
    let mut out = Vec::new();
    for iban in extract(text) {
        let h = hash(doc.salt, &iban);
        if !doc.sent_hashes.contains(&h) {
            let last4 = iban.get(iban.len().saturating_sub(4)..).unwrap_or_default().to_string();
            out.push(FraudFinding::UnknownOutgoing { last4 });
            doc.sent_hashes.push(h);
            if doc.sent_hashes.len() > MAX_SENT_HASHES {
                let drop = doc.sent_hashes.len() - MAX_SENT_HASHES;
                doc.sent_hashes.drain(..drop);
            }
        }
    }
    for f in &out {
        doc.keep_finding(f.clone());
    }
    out
}

/// A sync removed messages from `folder` that the user didn't remove on this computer: `gone`
/// of them, `recent` of which were sent within [`RECENT_SECS`]. Each is recorded (for the
/// report); a finding comes only when the recent ones vanished from Sent Items within the last
/// hour reach [`BURST_COUNT`], once per burst, as a warning.
pub fn audit_vanished(doc: &mut FraudDoc, now: i64, folder: &str, is_sent_items: bool, gone: usize, recent: usize) -> Vec<FraudFinding> {
    let recent = recent.min(gone);
    let in_window =
        |doc: &FraudDoc| doc.vanished.iter().filter(|v| v.recent && v.folder == folder && now.saturating_sub(v.at) <= BURST_WINDOW_SECS).count();
    let before = in_window(doc);
    for i in 0..gone.min(MAX_VANISHED) {
        doc.vanished.push(Vanished { at: now, folder: folder.to_string(), recent: i < recent });
    }
    if doc.vanished.len() > MAX_VANISHED {
        let drop = doc.vanished.len() - MAX_VANISHED;
        doc.vanished.drain(..drop);
    }
    let mut out = Vec::new();
    let after = in_window(doc);
    let threshold = BURST_COUNT as usize;
    if is_sent_items && before < threshold && after >= threshold {
        out.push(FraudFinding::VanishedBurst { folder: folder.to_string(), count: u32::try_from(after).unwrap_or(u32::MAX) });
    }
    for f in &out {
        doc.keep_finding(f.clone());
    }
    out
}
