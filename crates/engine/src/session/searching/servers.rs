// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The session: what the servers found for a search, checked here before it's listed. A server is
//! asked some of a query, and answers its own way (Exchange's `attachment:` looks inside the
//! files too): what it was surely asked is taken at its word, the rest is read in what came with
//! the find, a file's name in the names it told ([`Event::FileNames`]).

use quatrelle_model::job::FileNames;
use quatrelle_model::search::Doc;

use super::*;

/// The most messages whose files' names are remembered (each search tells of a thousand at most,
/// and a new one forgets them).
const MOST_NAMED: usize = 20_000;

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
    /// Whether the query looks for files' names, and whether it leaves messages out by one.
    names: (bool, bool),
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
    /// a file's name is always checked. And where the search looks: an answer to the same words
    /// asked of more folders may come late.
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
        ServerCheck { by_lists: trusting(true), by_words: trusting(false), awaiting, folders, narrow, names: full.asks_names(), full }
    }

    /// Whether a server's find is listed: it's where the search looks, and answers the dates and
    /// the parts the server wasn't surely asked, read in what came with it (its subject,
    /// addresses and preview, its files' names; nothing vouches for them, as the index does for
    /// what it found). One only its body, not here, would answer is left out, rather than every
    /// find shown.
    ///
    /// Its files' names are read in its source once that's here (it was opened), whatever the
    /// server said they were: what an Exchange server alone found is in no folder's list, so the
    /// index will never have it. The other parts are read as before it was opened: a message
    /// doesn't leave the results for being read. A message in its folder's list (`listed`, as
    /// everything another kind of server finds is put there) is the index's to find by its files,
    /// its source being here.
    pub(crate) fn server_find_holds(&mut self, check: &ServerCheck, m: &Summary, listed: bool) -> bool {
        if !check.asked(&m.key) {
            return false;
        }
        // As each kind of server was asked it.
        let exchange = self.account(&m.key.account).is_some_and(|x| x.config.ews.is_some() || x.config.graph.is_some());
        let part = if exchange { &check.by_words } else { &check.by_lists };
        if !check.full.dates_hold(m) {
            return false;
        }
        if check.names.0 && self.has_source(&m.key) {
            if listed || !exchange {
                return false;
            }
            let Some(words) = self.words_of(&m.key) else { return false };
            return self.holds_as_told(part, check, m, Some(words.names()));
        }
        self.holds_as_told(part, check, m, self.server_names.get(&m.key).map(String::as_str))
    }

    /// Whether a message read on the server for its folder's list ([`Session::older`]) answers a
    /// search: nothing asked about it, all of the query is read in what's known of it.
    pub(crate) fn older_answers(&self, check: &ServerCheck, m: &Summary) -> bool {
        check.searched(&m.key) && self.holds_as_told(&check.full, check, m, self.server_names.get(&m.key).map(String::as_str))
    }

    /// Whether what came with a find answers `query`, its files having these names (`None`: not
    /// known).
    fn holds_as_told(&self, query: &Query, check: &ServerCheck, m: &Summary, names: Option<&str>) -> bool {
        query.matches(&Doc { summary: m, body: None, names, files: None, indexed: false, awaiting: check.awaiting.contains(&m.key) })
    }

    /// The messages found here, less those whose source isn't here and whose files, a server
    /// says, have a name the query leaves out (`-attachment:`): the index couldn't tell.
    pub(crate) fn drop_by_told_names(&self, check: &ServerCheck, found: &mut Vec<Arc<Summary>>) {
        if !check.names.1 || self.server_names.is_empty() {
            return;
        }
        found.retain(|m| match self.server_names.get(&m.key) {
            Some(names) => check.full.names_may_hold(names) || self.has_source(&m.key),
            None => true,
        });
    }

    fn has_source(&self, key: &MessageKey) -> bool {
        self.store.as_ref().is_some_and(|s| s.has_body(key))
    }

    /// A server found more for this search than was checked ([`Event::SearchCut`]).
    pub(crate) fn search_cut_short(&mut self, query: &str) {
        self.search_cut |= self.search.as_ref().is_some_and(|(q, _)| q == query);
    }

    /// Whether the search on screen may miss older messages: the servers found more than was
    /// checked by their files' names. Said under the list.
    pub fn search_is_cut(&self) -> bool {
        self.search.is_some() && self.search_cut
    }

    /// The names of files a server told for a search's finds, for the answer that follows.
    pub(crate) fn file_names_told(&mut self, names: FileNames) {
        if self.server_names.len().saturating_add(names.len()) > MOST_NAMED {
            self.server_names.clear();
        }
        self.server_names.extend(names.into_iter().take(MOST_NAMED));
    }
}

/// Whether a search term looks for words a server was surely asked, and answers as they're read
/// here: a word or phrase anywhere or in the senders, recipients or subject, alone or as a list of
/// them (IMAP's OR, JMAP's) when `lists` says the server is asked a list — not Exchange, which
/// never is; a group is never asked. Never a file's name: Exchange's search alone has a word for
/// it, and finds what's in the files too; nor what the files say, asked of none.
fn asks_field_words(t: &quatrelle_model::search::Term, lists: bool) -> bool {
    use quatrelle_model::search::{Field, Term};
    let field = |f: &Field| !matches!(f, Field::Attachment | Field::Files);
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
