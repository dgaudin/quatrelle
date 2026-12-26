// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Checking a message against a [`Query`]: the words the index narrows by, and each clause.
//! Both sides are read [folded](fold_word): `resume` finds "Résumé", `résumé` "resume".

use super::fold::fold_spaced;
use super::*;

impl Query {
    /// Whether checking a message found through the index needs what its files say, as
    /// [`needs_body`](Query::needs_body) reads it for its body.
    pub fn needs_files(&self) -> bool {
        fn needs(t: &Term, negated: bool, either: bool) -> bool {
            match t {
                Term::Phrase(Field::Any | Field::Files, _) => true,
                Term::Words(Field::Any | Field::Files, ws) => negated || either || ws.iter().any(|w| w.contains(['@', '.'])),
                Term::AnyOf(ts) => ts.iter().any(|t| needs(t, negated, true)),
                Term::All(cs) => cs.iter().any(|c| needs(&c.term, negated != c.negated, either)),
                _ => false,
            }
        }
        self.clauses.iter().any(|c| needs(&c.term, c.negated, false))
    }

    /// Whether the query looks for what the files say by name (`infile:`).
    pub fn asks_files(&self) -> bool {
        fn asks(t: &Term) -> bool {
            match t {
                Term::Phrase(f, _) | Term::Words(f, _) => *f == Field::Files,
                Term::AnyOf(ts) => ts.iter().any(asks),
                Term::All(cs) => cs.iter().any(|c| asks(&c.term)),
                _ => false,
            }
        }
        self.clauses.iter().any(|c| asks(&c.term))
    }

    /// The words every message answering the query has, [folded](fold_word) as the index holds
    /// them: those of its positive text clauses, in positive groups too, never an `OR`'s (either
    /// side may be the one there). The index narrows by an `OR` as well, by either side
    /// ([`Index::candidates`]).
    pub fn index_words(&self) -> Vec<String> {
        fn words_of(cs: &[Clause], v: &mut Vec<String>) {
            for c in cs.iter().filter(|c| !c.negated) {
                match &c.term {
                    Term::All(cs) => words_of(cs, v),
                    t => v.extend(text_words(t)),
                }
            }
        }
        let mut v = Vec::new();
        words_of(&self.clauses, &mut v);
        v
    }

    /// Whether a message meets the query's dates (`received:`, `after:`, `before:`, `sent:`, once
    /// [resolved](Query::resolve)); a query without any holds for every message. What a server
    /// found for the query's words is checked by this, as the servers aren't asked the dates.
    pub fn dates_hold(&self, m: &Summary) -> bool {
        fn holds(t: &Term, negated: bool, m: &Summary) -> bool {
            match t {
                Term::Date(spec) => spec.holds(if spec.sent { m.date } else { m.received_at() }).unwrap_or(false) != negated,
                Term::AnyOf(ts) => ts.iter().any(|t| holds(t, negated, m)),
                Term::All(cs) => cs.iter().all(|c| holds(&c.term, negated != c.negated, m)),
                _ => true,
            }
        }
        self.clauses.iter().all(|c| holds(&c.term, c.negated, m))
    }

    /// Whether a file of this name is one the query's `attachment:` looks for: a list of files
    /// narrowed as the mail they're in is. Holds for every name when the query asks for none.
    pub fn file_name_holds(&self, name: &str) -> bool {
        self.clauses.iter().all(|c| files_may_hold(&c.term, c.negated, &[name]))
    }

    /// Whether a message whose files have these names, a line each, may answer the query,
    /// whatever its other parts say (they're taken as holding): `attachment:` read as
    /// [`matches`](Query::matches) reads it, alone, in a list, an `OR` or a group, left out by a
    /// `-`. What a server found for a file's name, or for the rest of the query, is checked by
    /// this once the names are known.
    pub fn names_may_hold(&self, names: &str) -> bool {
        let names: Vec<&str> = names.lines().collect();
        self.clauses.iter().all(|c| files_may_hold(&c.term, c.negated, &names))
    }

    /// Whether the query looks for the names of files (`attachment:`), and whether it leaves
    /// messages out by one (`-attachment:`): what a summary alone would let through.
    pub fn asks_names(&self) -> (bool, bool) {
        fn look(t: &Term, negated: bool, out: &mut (bool, bool)) {
            match t {
                Term::Phrase(Field::Attachment, _) | Term::Words(Field::Attachment, _) => *out = (true, out.1 || negated),
                Term::AnyOf(ts) => ts.iter().for_each(|t| look(t, negated, out)),
                Term::All(cs) => cs.iter().for_each(|c| look(&c.term, negated != c.negated, out)),
                _ => {}
            }
        }
        let mut out = (false, false);
        self.clauses.iter().for_each(|c| look(&c.term, c.negated, &mut out));
        out
    }

    pub fn matches(&self, doc: &Doc<'_>) -> bool {
        self.clauses.iter().all(|c| clause_matches(&c.term, doc, doc.indexed && !c.negated) != c.negated)
    }

    /// Whether checking a message found through the index needs its body: a phrase, words in the
    /// body alone, a file's name, words that must be missing, words on one side of an `OR` (the index doesn't
    /// say which side it found), or addresses (matched inside words). Plain words looked for
    /// anywhere, outside an `OR`, are settled by the index.
    pub fn needs_body(&self) -> bool {
        fn needs(t: &Term, negated: bool, either: bool) -> bool {
            match t {
                Term::Phrase(Field::Any | Field::Body | Field::Attachment, _) | Term::Words(Field::Body | Field::Attachment, _) => true,
                Term::Words(Field::Any, ws) => negated || either || ws.iter().any(|w| w.contains(['@', '.'])),
                Term::AnyOf(ts) => ts.iter().any(|t| needs(t, negated, true)),
                Term::All(cs) => cs.iter().any(|c| needs(&c.term, negated != c.negated, either)),
                _ => false,
            }
        }
        self.clauses.iter().any(|c| needs(&c.term, c.negated, false))
    }
}

/// A text term's words as the index holds them ([folded](fold_word), none that fold to
/// nothing): what it narrows by. Other terms have none.
pub(super) fn text_words(t: &Term) -> Vec<String> {
    match t {
        Term::Words(_, w) => w.iter().map(|w| fold_word(w).into_owned()).filter(|w| !w.is_empty()).collect(),
        Term::Phrase(_, p) => tokens(p).map(Cow::into_owned).collect(),
        _ => Vec::new(),
    }
}

/// The texts a term's words are looked for in, each on its own: a field's one text, or the name
/// or the text of each file (two files put together aren't one).
fn field_texts(field: &Field, doc: &Doc<'_>) -> Vec<String> {
    match field {
        Field::Attachment => doc.names.unwrap_or_default().lines().map(str::to_string).collect(),
        Field::Files => files_said(doc),
        Field::Any if doc.files.is_some_and(|f| !f.is_empty()) => {
            let mut all = files_said(doc);
            all.insert(0, field_text(field, doc));
            all
        }
        f => vec![field_text(f, doc)],
    }
}

fn files_said(doc: &Doc<'_>) -> Vec<String> {
    doc.files.unwrap_or_default().iter().map(|f| f.text.clone()).collect()
}

/// Whether a term (left out, when `negated`) may hold for files of these names, whatever isn't
/// about their names taken as holding.
fn files_may_hold(t: &Term, negated: bool, names: &[&str]) -> bool {
    match t {
        Term::Words(Field::Attachment, ws) => names.iter().any(|n| has_words(n, ws)) != negated,
        Term::Phrase(Field::Attachment, p) => names.iter().any(|n| has_phrase(n, p)) != negated,
        Term::AnyOf(ts) if negated => ts.iter().all(|t| files_may_hold(t, negated, names)),
        Term::AnyOf(ts) => ts.iter().any(|t| files_may_hold(t, negated, names)),
        Term::All(cs) if negated => cs.iter().any(|c| files_may_hold(&c.term, !c.negated, names)),
        Term::All(cs) => cs.iter().all(|c| files_may_hold(&c.term, c.negated, names)),
        _ => true,
    }
}

/// Whether a text has a phrase, folded a letter at a time on both sides, white space as one space.
pub(super) fn has_phrase(text: &str, p: &str) -> bool {
    fold_spaced(text).contains(fold_spaced(p).as_str())
}

/// Whether a text has every one of these words, as the beginning of one of its own.
pub(super) fn has_words(text: &str, ws: &[String]) -> bool {
    // A word, as one of the parts of one too (`word` in "site.word"), as the index has it.
    let have: Vec<Cow<'_, str>> = words_and_parts(text).collect();
    // An address is also found inside a word (`ana@studio.example` in `<ana@…>`).
    let inside = ws.iter().any(|w| w.contains(['@', '.'])).then(|| fold_word(text));
    ws.iter().all(|w| {
        let w = fold_word(w);
        have.iter().any(|h| h.starts_with(w.as_ref())) || (w.contains(['@', '.']) && inside.as_ref().is_some_and(|t| t.contains(w.as_ref())))
    })
}

fn field_text(field: &Field, doc: &Doc<'_>) -> String {
    let m = doc.summary;
    match field {
        Field::From => addr_text(std::slice::from_ref(&m.from)),
        Field::To => {
            let mut s = addr_text(&m.to);
            s.push_str(&addr_text(&m.cc));
            s
        }
        Field::Subject => m.subject.clone(),
        Field::Attachment => doc.names.unwrap_or_default().to_string(),
        Field::Files => files_said(doc).join("\n"),
        Field::Body => doc.body.unwrap_or(&m.preview).to_string(),
        Field::Any => {
            let mut s = String::with_capacity(256);
            s.push_str(&m.subject);
            s.push(' ');
            s.push_str(&addr_text(std::slice::from_ref(&m.from)));
            s.push_str(&addr_text(&m.to));
            s.push_str(&addr_text(&m.cc));
            s.push_str(doc.body.unwrap_or(&m.preview));
            s
        }
    }
}

/// Whether a term holds for a message; `vouched`: the index found the message for this term's
/// words (a positive clause of the query, in a positive group: never a side of an `OR`).
fn clause_matches(term: &Term, doc: &Doc<'_>, vouched: bool) -> bool {
    let m = doc.summary;
    match term {
        Term::HasAttachment(b) => m.has_attachments == *b,
        Term::Unread(b) => m.flags.seen != *b,
        Term::Flagged(b) => m.flags.flagged == *b,
        Term::Keyword(k) => m.flags.has(k) || m.flags.has(&crate::keyword_for(k)),
        Term::Complete => m.flags.follow_up_complete(),
        Term::Important => m.importance > 0,
        Term::Awaiting => doc.awaiting,
        // `received:` (`after:`, `before:`) reads when it came, `sent:` and `date:` its Date:;
        // nothing holds before it's placed.
        Term::Date(spec) => spec.holds(if spec.sent { m.date } else { m.received_at() }).unwrap_or(false),
        Term::Categorized(ks) if ks.is_empty() => m.flags.keywords.iter().any(|k| !k.starts_with('$')),
        Term::Categorized(ks) => ks.iter().any(|k| m.flags.has(k)),
        Term::Size(true, b) => u64::from(m.size) > *b,
        Term::Size(false, b) => u64::from(m.size) < *b,
        Term::AnyOf(ts) => ts.iter().any(|t| clause_matches(t, doc, false)),
        Term::All(cs) => cs.iter().all(|c| clause_matches(&c.term, doc, vouched && !c.negated) != c.negated),
        // The phrase's signs stay as typed, and a line break in the text is a space.
        Term::Phrase(f, p) => field_texts(f, doc).iter().any(|text| has_phrase(text, p)),
        // Found through the index for these words: they're there (summary or body).
        Term::Words(Field::Any, ws) if vouched && doc.body.is_none() && ws.iter().all(|w| !w.contains(['@', '.'])) => true,
        Term::Words(Field::Files, ws) if vouched && doc.files.is_none() && ws.iter().all(|w| !w.contains(['@', '.'])) => true,
        // One word in a file, the other in the message or in another file: as the index finds them.
        Term::Words(f @ (Field::Any | Field::Files), ws) => {
            let texts = field_texts(f, doc);
            ws.iter().all(|w| texts.iter().any(|text| has_words(text, std::slice::from_ref(w))))
        }
        Term::Words(f, ws) => field_texts(f, doc).iter().any(|text| has_words(text, ws)),
    }
}
