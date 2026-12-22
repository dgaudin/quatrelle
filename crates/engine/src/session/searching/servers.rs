// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: what the servers found for a search, checked here before it's listed. A server is
//! asked some of a query: what it was surely asked is taken at its word, the rest is read in what
//! came with the find.

use quatrelle_model::search::Doc;

use super::*;

/// What a search's finds are checked against ([`Session::server_check`]).
pub(crate) struct ServerCheck {
    /// The query as the index reads it.
    full: Query,
    /// What of it an IMAP or JMAP server's finds are checked against, and an Exchange one's.
    by_lists: Query,
    by_words: Query,
    /// The messages waiting for a reply, when the query asks about them.
    awaiting: HashSet<MessageKey>,
    /// The folders searched, by account; none when no folder is on view (every account's server
    /// is asked then).
    folders: HashMap<String, HashSet<String>>,
    /// Whether it's a folder's search (with those inside it), not a mailbox's.
    narrow: bool,
}

impl ServerCheck {
    /// Whether a server's find is where the search looks: in its folder, or for a mailbox's in
    /// its account (the server was asked which folders it has).
    fn asked(&self, key: &MessageKey) -> bool {
        self.folders.is_empty() || self.folders.get(&key.account).is_some_and(|f| !self.narrow || f.contains(&key.folder))
    }

    /// Whether a folder is one the search looks in.
    fn searched(&self, key: &MessageKey) -> bool {
        self.folders.get(&key.account).is_some_and(|f| f.contains(&key.folder))
    }
}

impl Session {
    /// The parts of a query a server's finds are checked against here: [`Self::search_query`]
    /// less what was surely asked of an IMAP or JMAP server (a word list as its OR is), and less
    /// what was asked of an Exchange one (never a list or a group, its search leaves them out);
    /// and where the search looks: an answer to the same words asked of more folders may come late.
    pub(crate) fn server_check(&mut self, q: &str, scope: SearchScope) -> ServerCheck {
        let full = self.search_query(q);
        let trusting = |lists: bool| {
            let mut query = full.clone();
            query.clauses.retain(|c| c.negated || !asks_field_words(&c.term, lists));
            query
        };
        let mut folders: HashMap<String, HashSet<String>> = HashMap::new();
        for (a, f) in self.scope_folders(scope) {
            folders.entry(a).or_default().insert(f);
        }
        let awaiting = if awaiting_wanted(q).is_some() { self.awaiting_now() } else { HashSet::new() };
        let narrow = matches!(scope, SearchScope::Current | SearchScope::Subfolders);
        ServerCheck { by_lists: trusting(true), by_words: trusting(false), awaiting, folders, narrow, full }
    }

    /// Whether a server's find is listed: it's where the search looks, and answers the dates and
    /// the parts the server wasn't surely asked, read in what came with it (its subject,
    /// addresses and preview; nothing vouches for them, as the index does for what it found). One
    /// only its body, not here, would answer is left out, rather than every find shown.
    pub(crate) fn server_find_holds(&self, check: &ServerCheck, m: &Summary) -> bool {
        if !check.asked(&m.key) {
            return false;
        }
        // As each kind of server was asked it.
        let exchange = self.account(&m.key.account).is_some_and(|x| x.config.ews.is_some() || x.config.graph.is_some());
        let part = if exchange { &check.by_words } else { &check.by_lists };
        check.full.dates_hold(m) && holds_as_told(part, check, m)
    }

    /// Whether a message read on the server for its folder's list ([`Session::older`]) answers a
    /// search: nothing asked about it, all of the query is read in what's known of it.
    pub(crate) fn older_answers(&self, check: &ServerCheck, m: &Summary) -> bool {
        check.searched(&m.key) && holds_as_told(&check.full, check, m)
    }
}

fn holds_as_told(query: &Query, check: &ServerCheck, m: &Summary) -> bool {
    query.matches(&Doc { summary: m, body: None, names: None, indexed: false, awaiting: check.awaiting.contains(&m.key) })
}

/// Whether a search term looks for words a server was surely asked: a file's name (Exchange's
/// search alone has a word for it), a word or phrase anywhere or in the senders, recipients or
/// subject, alone or as a list of them (IMAP's OR, JMAP's) when `lists` says the server is asked
/// a list — not Exchange, which never is; a group is never asked.
fn asks_field_words(t: &quatrelle_model::search::Term, lists: bool) -> bool {
    use quatrelle_model::search::{Field, Term};
    let field = |f: &Field| *f != Field::Attachment || !lists;
    match t {
        Term::Words(f, _) | Term::Phrase(f, _) => field(f),
        // As `net::sync::imap_criteria` asks one: each a word or a phrase, sixteen at most.
        Term::AnyOf(any) => {
            lists
                && !any.is_empty()
                && any.len() <= 16
                && any.iter().all(|t| match t {
                    Term::Words(f, w) => w.len() == 1 && field(f),
                    Term::Phrase(f, p) => !p.is_empty() && field(f),
                    _ => false,
                })
        }
        _ => false,
    }
}
