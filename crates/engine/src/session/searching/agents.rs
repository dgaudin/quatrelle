// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Search for AI agents (upstream #255, their `search_mail`): the query as the search box reads
//! it, over the folders' lists and the text of the messages downloaded, apart from the search
//! box's own search: the window's list, selection, reading pane and search stay as they are.
//! What a message's summary settles is settled from it; what needs its words is read from its
//! text, the newest first, as many as [`TEXTS_READ`].

use std::cmp::Reverse;
use std::sync::Arc;

use quatrelle_model::Summary;
use quatrelle_model::search::{Doc, Query};

use super::*;

/// The most messages whose text one search reads.
pub(crate) const TEXTS_READ: usize = 1_000;

/// The most bytes of one message's source an agent's read loads: the most a sync can write
/// (IMAP's literals are capped at 64 MiB, which the store can't name: it mustn't depend on the
/// network layer). A body past it is treated as absent, never read whole.
pub(crate) const BODY_READ_MAX: u64 = 64 << 20;

/// What a search for agents found.
pub(crate) struct AgentFound {
    /// The newest first.
    pub hits: Vec<Arc<Summary>>,
    /// Messages whose text settled it (and those it would have, past [`TEXTS_READ`]).
    pub texts_read: usize,
    pub texts_left: usize,
}

impl Session {
    /// The message's source as kept on this computer, at most [`BODY_READ_MAX`] bytes, or `None`.
    pub(crate) fn body_raw(&self, key: &quatrelle_model::MessageKey) -> Option<Vec<u8>> {
        self.store.as_ref().and_then(|s| s.read_body_within(key, BODY_READ_MAX))
    }

    /// Search `folders` (account, path) for `query`, as the search box does.
    pub(crate) fn agent_search_in(&mut self, query: &str, folders: &[(String, String)]) -> AgentFound {
        let q = Query::parse(query);
        // An agent has no index to settle a word looked for anywhere with: the text is read
        // (the preview alone doesn't answer for the body), and counted.
        let wants_body = wants_body(&q);
        let (names, leaves_out) = asks_names(&q);
        let mut hits: Vec<Arc<Summary>> = Vec::new();
        // With whether they answer as long as their files' names aren't known.
        let mut unsure: Vec<(Arc<Summary>, bool)> = Vec::new();
        for (a, f) in folders {
            for m in self.folder_state(a, f).messages.iter().filter(|m| !m.flags.deleted) {
                let doc = Doc { summary: m, body: if wants_body { Some("") } else { None }, names: None, indexed: false, awaiting: false };
                if q.matches(&doc) && leaves_out && m.has_attachments {
                    // Unless it has a file of a name left out: its source says.
                    unsure.push((m.clone(), true));
                } else if q.matches(&doc) {
                    hits.push(m.clone());
                } else if wants_body || q.needs_body() {
                    // Its words decide it: read the text where it's kept.
                    unsure.push((m.clone(), false));
                }
            }
        }
        unsure.sort_by_key(|(m, _)| Reverse(m.date));
        let texts_left = unsure.len().saturating_sub(TEXTS_READ);
        let mut texts_read = 0;
        for (m, otherwise) in unsure.drain(..unsure.len().min(TEXTS_READ)) {
            let Some((raw, text)) = self.body_raw(&m.key).and_then(|raw| quatrelle_mime::parse(&raw).map(|p| (raw, p.text))) else {
                if otherwise {
                    hits.push(m);
                }
                continue;
            };
            texts_read += 1;
            let names = names.then(|| quatrelle_mime::index_doc(&raw).names.join("\n"));
            let doc = Doc { summary: &m, body: Some(&text), names: names.as_deref(), indexed: false, awaiting: false };
            if q.matches(&doc) {
                hits.push(m);
            }
        }
        // Past the most read: as far as is known here, these answer.
        hits.extend(unsure.into_iter().filter(|(_, otherwise)| *otherwise).map(|(m, _)| m));
        hits.sort_by_key(|m| Reverse(m.date));
        AgentFound { hits, texts_read, texts_left }
    }
}

/// Whether the query has words or a phrase looked for in the whole message (any field, or the
/// body): with no index, those are settled by reading the body.
fn wants_body(q: &Query) -> bool {
    use quatrelle_model::search::{Field, Term};
    fn any(t: &Term) -> bool {
        match t {
            Term::Phrase(Field::Any | Field::Body, _) | Term::Words(Field::Any | Field::Body, _) => true,
            Term::AnyOf(ts) => ts.iter().any(any),
            Term::All(cs) => cs.iter().any(|c| any(&c.term)),
            _ => false,
        }
    }
    q.clauses.iter().any(|c| any(&c.term))
}

/// Whether the query looks for the names of files (`attachment:`), and whether it leaves
/// messages out by one (`-attachment:`): what a summary alone would let through.
fn asks_names(q: &Query) -> (bool, bool) {
    use quatrelle_model::search::{Field, Term};
    fn look(t: &Term, negated: bool, out: &mut (bool, bool)) {
        match t {
            Term::Phrase(Field::Attachment, _) | Term::Words(Field::Attachment, _) => *out = (true, out.1 || negated),
            Term::AnyOf(ts) => ts.iter().for_each(|t| look(t, negated, out)),
            Term::All(cs) => cs.iter().for_each(|c| look(&c.term, negated != c.negated, out)),
            _ => {}
        }
    }
    let mut out = (false, false);
    q.clauses.iter().for_each(|c| look(&c.term, c.negated, &mut out));
    out
}
