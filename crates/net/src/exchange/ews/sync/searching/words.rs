// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: a search's words asked of the fields themselves, for a server that doesn't search by
//! words (`QueryString`): each word looked for in the subject or the addresses (`Contains`,
//! [MS-OXWSSRCH]), and what the server gives back checked against the same words, so a server
//! that ignored the condition too can't make a whole folder come in as found. The body isn't
//! asked (such a server was seen to refuse it there): a word only for the body is left to the
//! search of what this computer has.

use super::*;

/// The most words one search asks, and the longest word.
const MAX_TERMS: usize = 16;
const MAX_WORD: usize = 200;

/// Where a word is looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Any,
    From,
    To,
    Subject,
    Body,
    /// The name of a file attached.
    Attachment,
}

/// One word (or quoted words) of a search, as the search box's query gives it to Exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Term {
    pub not: bool,
    pub field: Field,
    /// In lower case.
    pub text: String,
}

/// A search's words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Terms(pub Vec<Term>);

impl Terms {
    /// The words of a query in Exchange's words (`from:ana subject:"short film" NOT budget`, as
    /// [`aqs_of`] and [`crate::sync::word_query`] write it), at most [`MAX_TERMS`] of them.
    pub fn of(aqs: &str) -> Terms {
        let mut tokens: Vec<String> = Vec::new();
        let (mut cur, mut quoted) = (String::new(), false);
        for c in aqs.chars() {
            match c {
                '"' => {
                    quoted = !quoted;
                    cur.push(c);
                }
                c if c.is_whitespace() && !quoted => {
                    if !cur.is_empty() {
                        tokens.push(std::mem::take(&mut cur));
                    }
                }
                c => cur.push(c),
            }
        }
        if !cur.is_empty() {
            tokens.push(cur);
        }
        let mut out = Vec::new();
        let mut not = false;
        for t in tokens {
            if t == "NOT" {
                not = true;
                continue;
            }
            let lower = t.to_lowercase();
            let (field, rest) = [
                ("from:", Field::From),
                ("to:", Field::To),
                ("subject:", Field::Subject),
                ("body:", Field::Body),
                ("attachment:", Field::Attachment),
            ]
            .iter()
            .find(|(p, _)| lower.starts_with(p))
            .map_or((Field::Any, lower.as_str()), |(p, f)| (*f, lower.get(p.len()..).unwrap_or_default()));
            let text: String = rest.trim_matches('"').trim().chars().take(MAX_WORD).collect();
            if !text.is_empty() && out.len() < MAX_TERMS {
                out.push(Term { not, field, text });
            }
            not = false;
        }
        Terms(out)
    }

    /// The condition that finds the words in the fields a server searches (`None` when there is
    /// none to ask, or a word is only for the body; one for a file's name is left out, the names
    /// being checked in what's found for the others): each word in its field (anywhere: the
    /// subject, the sender, the people it went to; `narrow`: the subject and the sender only, for
    /// a server that won't take the others), every word needed.
    pub fn condition(&self, narrow: bool) -> Option<String> {
        let mut parts = Vec::new();
        for t in &self.0 {
            let fields: &[&str] = match (t.field, narrow) {
                (Field::Attachment, _) => continue,
                (Field::Body, _) if t.not => continue,
                (Field::Body, _) => return None,
                (Field::Subject, _) => &["item:Subject"],
                (Field::From, _) => &["message:From"],
                (Field::To, false) => &["item:DisplayTo", "item:DisplayCc"],
                (Field::To, true) if t.not => continue,
                (Field::To, true) => return None,
                (Field::Any, false) => &["item:Subject", "message:From", "item:DisplayTo"],
                (Field::Any, true) => &["item:Subject", "message:From"],
            };
            let each: Vec<String> = fields
                .iter()
                .map(|f| {
                    format!(
                        "<t:Contains ContainmentMode=\"Substring\" ContainmentComparison=\"IgnoreCase\"><t:FieldURI FieldURI=\"{f}\"/>\
                         <t:Constant Value=\"{}\"/></t:Contains>",
                        esc(&t.text)
                    )
                })
                .collect();
            let one = if each.len() == 1 { each.concat() } else { format!("<t:Or>{}</t:Or>", each.concat()) };
            parts.push(if t.not { format!("<t:Not>{one}</t:Not>") } else { one });
        }
        match parts.len() {
            0 => None,
            1 => parts.pop(),
            _ => Some(format!("<t:And>{}</t:And>", parts.concat())),
        }
    }

    /// Whether a message's subject, sender and recipients (as [`heard`] reads them) hold the
    /// words: those for the body or a file's name aren't checked here (the body is never asked,
    /// the files' names are checked after).
    pub fn admits(&self, (subject, from, to): &(String, String, String)) -> bool {
        self.0.iter().all(|t| {
            let has = match t.field {
                Field::Subject => subject.contains(&t.text),
                Field::From => from.contains(&t.text),
                Field::To => to.contains(&t.text),
                Field::Any => subject.contains(&t.text) || from.contains(&t.text) || to.contains(&t.text),
                Field::Body | Field::Attachment => return true,
            };
            has != t.not
        })
    }
}

/// The fields a check of the words needs (`FindItem` gives them all).
pub(super) const WORD_FIELDS: &str = "<t:FieldURI FieldURI=\"item:Subject\"/><t:FieldURI FieldURI=\"message:From\"/>\
<t:FieldURI FieldURI=\"item:DisplayTo\"/><t:FieldURI FieldURI=\"item:DisplayCc\"/>";

/// A listed item's subject, sender (name and address) and recipients (the names `DisplayTo` and
/// `DisplayCc` give, and any address listed), each in lower case.
pub(super) fn heard(it: &El) -> (String, String, String) {
    let mailbox = |m: &El| format!("{} {}", m.text_of("Name").unwrap_or_default(), m.text_of("EmailAddress").unwrap_or_default());
    let subject = it.text_of("Subject").unwrap_or_default().to_lowercase();
    let from = it.child("From").and_then(|f| f.child("Mailbox")).map(mailbox).unwrap_or_default().to_lowercase();
    let mut to = [it.text_of("DisplayTo"), it.text_of("DisplayCc")].into_iter().flatten().collect::<Vec<_>>().join(" ");
    for list in ["ToRecipients", "CcRecipients"] {
        for m in it.child(list).map(|l| l.children("Mailbox").collect::<Vec<_>>()).unwrap_or_default().into_iter().take(500) {
            to.push(' ');
            to.push_str(&mailbox(m));
        }
    }
    (subject, from, to.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words as the search box gives them to Exchange, read back: fields, quotes, negations.
    #[test]
    fn a_searchs_words_are_read_back() {
        let t = Terms::of("from:Ana subject:\"Short Film\" NOT budget riche");
        let said: Vec<(bool, Field, &str)> = t.0.iter().map(|t| (t.not, t.field, t.text.as_str())).collect();
        assert_eq!(
            said,
            [(false, Field::From, "ana"), (false, Field::Subject, "short film"), (true, Field::Any, "budget"), (false, Field::Any, "riche")]
        );
        assert_eq!(Terms::of("\"\" subject: NOT").0, [], "nothing to look for");
        assert_eq!(Terms::of(&"w ".repeat(100)).0.len(), MAX_TERMS);
    }

    /// Each word in its fields, every word needed; one only for the body isn't asked, and a
    /// narrow condition leaves the recipients out.
    #[test]
    fn the_words_are_asked_of_their_fields() {
        let c = Terms::of("subject:riche from:ana").condition(false).unwrap_or_default();
        assert!(c.starts_with("<t:And>") && c.contains("item:Subject") && c.contains("message:From"), "{c}");
        assert!(!c.contains("item:Body"));
        let any = Terms::of("riche").condition(false).unwrap_or_default();
        assert!(any.starts_with("<t:Or>") && any.contains("item:DisplayTo"), "{any}");
        assert!(!Terms::of("riche").condition(true).unwrap_or_default().contains("DisplayTo"));
        assert_eq!(Terms::of("body:riche").condition(false), None, "the body isn't asked");
        assert_eq!(Terms::of("to:ana").condition(true), None);
        assert!(Terms::of("riche NOT body:x").condition(false).is_some(), "a word kept out of the body is left to the local search");
        assert_eq!(Terms::of("attachment:riche").condition(false), None, "nor a file's name alone");
        assert_eq!(Terms::of("attachment:x ana").condition(false), Terms::of("ana").condition(false), "with a word, the word alone");
        assert!(Terms::of("a&b\"").condition(false).unwrap_or_default().contains("a&amp;b"), "escaped");
    }

    /// What comes back is checked against the words.
    #[test]
    fn what_comes_back_is_checked_against_the_words() {
        let heard = (String::from("essai riche"), String::from("ana ana@studio.example"), String::from("bob"));
        assert!(Terms::of("riche").admits(&heard));
        assert!(Terms::of("from:ana subject:essai").admits(&heard));
        assert!(!Terms::of("subject:ana").admits(&heard));
        assert!(!Terms::of("riche NOT bob").admits(&heard));
        assert!(!Terms::of("pauvre").admits(&heard));
    }
}
