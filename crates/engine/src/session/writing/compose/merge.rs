// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge: the message being written goes to each person of a list, a message of its own
//! each, its fields (`«First name»`) filled in with what's known of them
//! ([`quatrelle_model::merge`]). The people are those in its To, as contacts know them, or the
//! rows of a file. Nobody sees anybody else's address, nobody gets it twice, and nobody is left
//! out without it being said.
//!
//! What it comes to is worked out as the message changes ([`MergeNow`]), and said whole before it
//! goes (`sending.rs`): Send answers with that first, and only what was agreed to goes. The
//! messages are then made on a thread of their own and put in the Outbox, all of them or none
//! (`building.rs`), where they're sent as any other mail (`session/outbox/mailings.rs`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use quatrelle_model::merge::{self, List, PEOPLE_MAX, Rows};

use super::*;

mod building;
mod filling;
mod refusals;
mod sending;
mod starting;
pub use building::MergeWork;
pub(in crate::session) use refusals::HIDDEN_ALREADY;
pub use refusals::MERGE_REFUSALS;
pub use sending::MergeSummary;

/// What makes a message being written a mail merge.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Merge {
    /// What this message calls the fields of a contact: the names of the language it was begun in.
    pub names: merge::Names,
    /// What's written in place of a field that says nothing of someone, by its name.
    pub instead: BTreeMap<String, String>,
    /// The list, when it's a file's rather than the people in To.
    pub file: Option<Arc<Rows>>,
    /// The file the message's draft was written for, to be taken again: a draft doesn't keep it.
    pub file_gone: Option<String>,
    /// The contacts it was begun with that have no address: nobody writes to them.
    pub without: Vec<String>,
    /// Who was in To before the file took their place: back there once the merge is turned off.
    pub to_before: String,
    /// The person whose message is shown rather than the text being written.
    #[serde(skip)]
    pub preview: Option<usize>,
    /// Why the file chosen last isn't a list.
    #[serde(skip)]
    pub problem: Option<String>,
}

/// Why a mail merge can't go as it stands. Its words are a command's error; the window says them in
/// the person's language, as they come up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeStop {
    /// A reply or a forward: its thread is between the people in it.
    Answer,
    /// Someone in Cc or Bcc: they'd get every message.
    Copies,
    /// To be signed or encrypted.
    Sealed,
    /// The draft's list was a file's, which it doesn't keep.
    FileGone,
    /// People in To beside the file's.
    BothLists,
    /// Nobody has an address.
    NoOne,
    /// More than [`PEOPLE_MAX`].
    TooMany,
    /// More than [`merge::BYTES_MAX`] together.
    TooBig,
}

impl MergeStop {
    pub fn words(self) -> &'static str {
        match self {
            MergeStop::Answer => refusals::ANSWER,
            MergeStop::Copies => refusals::COPIES,
            MergeStop::Sealed => refusals::SEALED,
            MergeStop::FileGone => refusals::FILE_GONE,
            MergeStop::BothLists => refusals::BOTH_LISTS,
            MergeStop::NoOne => refusals::NO_ONE,
            MergeStop::TooMany => refusals::TOO_MANY,
            MergeStop::TooBig => refusals::TOO_BIG,
        }
    }
}

/// A field the message uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsedField {
    pub name: String,
    /// How many people the list says nothing of for it.
    pub missing: usize,
    /// What's written in its place for them.
    pub instead: String,
}

/// What a mail merge comes to, as its message stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeNow {
    pub list: Arc<List>,
    /// The contact groups in To, whose people aren't there yet: they come in as it's sent.
    pub groups: usize,
    pub used: Vec<UsedField>,
    /// What's written as a field is and names none: it goes as it is.
    pub strays: Vec<String>,
    /// The fields in the address of a link, where they aren't filled in: they go as they are.
    pub in_links: Vec<String>,
    /// About how much its messages come to together.
    pub bytes: u64,
    pub stop: Option<MergeStop>,
}

/// What was worked out last for a message, and what of.
struct Kept {
    of_list: u64,
    /// The list, the groups in To, and whether To has more people than a merge writes to.
    list: (Arc<List>, usize, bool),
    of_text: u64,
    now: Arc<MergeNow>,
}

/// The session's side of the mail merges: those being written, and those on their way.
#[derive(Default)]
pub(crate) struct Merges {
    /// The names of a contact's fields in the window's language (English without one).
    names: Option<merge::Names>,
    /// What each message being written comes to, by its id.
    kept: HashMap<u64, Kept>,
    at_work: building::AtWork,
    /// Those in the Outbox (`session/outbox/mailings.rs`).
    pub(in crate::session) outbox: crate::session::outbox::InOutbox,
}

fn digest(of: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::hash::DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

impl Compose {
    /// Its mail merge into its fingerprint: nothing for any other message.
    pub(super) fn hash_merge(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if let Some(m) = &self.merge {
            ("mail merge", &m.instead, &m.file_gone, m.file.as_ref().map(|f| (&f.name, f.rows.len(), f.address))).hash(h);
        }
    }
}

impl Session {
    /// The names a contact's fields have in the messages begun from now on: the window's, in the
    /// person's language.
    pub fn set_merge_names(&mut self, names: merge::Names) {
        self.merges.names = Some(names);
    }

    /// What the mail merge being written comes to; `None` when the message isn't one. Worked out
    /// again only once something it depends on changed: asked each frame.
    pub fn merge_now(&mut self) -> Option<Arc<MergeNow>> {
        let c = self.compose.take()?;
        let now = self.merge_of(&c);
        self.compose = Some(c);
        now
    }

    pub(super) fn merge_of(&mut self, c: &Compose) -> Option<Arc<MergeNow>> {
        let m = c.merge.as_ref()?;
        let file = m.file.as_ref().map(|f| (Arc::as_ptr(f).addr(), f.address));
        let of_list = digest((&c.to, &m.names, file, self.pim_revision));
        let files: Vec<usize> = c.attachments.iter().map(|a| a.data.len()).chain(c.inline.iter().map(|p| p.data.len())).collect();
        let stops = (c.mode.is_some() || c.quote.is_some(), c.sign || c.encrypt, &m.file_gone);
        let links: Vec<&Option<String>> = c.styles.palette.iter().map(|s| &s.link).collect();
        let of_text = digest((of_list, &c.subject, &c.body, links, &c.cc, &c.bcc, &m.instead, files, stops));
        if let Some(k) = self.merges.kept.get(&c.id).filter(|k| k.of_text == of_text) {
            return Some(k.now.clone());
        }
        let list = match self.merges.kept.get(&c.id).filter(|k| k.of_list == of_list) {
            Some(k) => k.list.clone(),
            None => self.people_of(c, m),
        };
        let now = Arc::new(what_it_comes_to(c, m, &list));
        // A message closed leaves its own behind: let go of here, there being few.
        let open: Vec<u64> = self.all_composes().map(|c| c.id).chain([c.id]).collect();
        self.merges.kept.retain(|id, _| open.contains(id));
        self.merges.kept.insert(c.id, Kept { of_list, list, of_text, now: now.clone() });
        Some(now)
    }

    /// Who `c` writes to: the file's people, else those in To with what their contacts say of
    /// them; the groups in To; and whether they're too many.
    fn people_of(&self, c: &Compose, m: &Merge) -> (Arc<List>, usize, bool) {
        if let Some(rows) = &m.file {
            let wanted = rows.rows.iter().filter_map(|row| row.get(rows.address)).flat_map(|cell| addr::parse_valid(cell)).map(|a| a.email);
            let cards = self.cards_of(wanted);
            let list = List::of_rows(rows, &m.names, |email| cards.get(&email.to_lowercase()).copied());
            return (Arc::new(list), 0, false);
        }
        let (mut people, mut groups) = (Vec::new(), 0usize);
        let entries = addr::split_entries(&c.to);
        let too_many = entries.len() > PEOPLE_MAX;
        for entry in entries.into_iter().take(PEOPLE_MAX) {
            match addr::parse_one(entry) {
                Some(who) => people.push(who),
                None => groups = groups.saturating_add(usize::from(group_entry(entry).is_some())),
            }
        }
        let cards = self.cards_of(people.iter().map(|p| p.email.clone()));
        let with_cards = people.into_iter().map(|who| {
            let card = cards.get(&who.email.trim().to_lowercase()).copied();
            (who, card)
        });
        let mut list = List::of_people(with_cards, &m.names);
        list.left_out.extend(m.without.iter().map(|who| merge::LeftOut { who: who.clone(), why: merge::Why::NoAddress }));
        (Arc::new(list), groups, too_many)
    }

    /// The contacts' cards with one of the addresses `wanted`, by it in lower case: the first by
    /// name when several have it, as [`Session::person_by_email`]. The books are gone through once.
    fn cards_of(&self, wanted: impl Iterator<Item = String>) -> HashMap<String, &quatrelle_model::vcard::Card> {
        let wanted: HashSet<String> = wanted.map(|e| e.trim().to_lowercase()).collect();
        let mut out: HashMap<String, &quatrelle_model::vcard::Card> = HashMap::new();
        for card in self.pim.values().flat_map(|p| p.cards.iter().map(|c| &c.card)).filter(|c| !c.is_group()) {
            for email in card.emails.iter().map(|e| e.value.trim().to_lowercase()).filter(|e| wanted.contains(e)) {
                match out.get(&email) {
                    Some(old) if old.display().to_lowercase() <= card.display().to_lowercase() => {}
                    _ => {
                        out.insert(email, card);
                    }
                }
            }
        }
        out
    }
}

/// `c`, a merge `m` writing to `list` (with the groups in To, and whether they're too many).
fn what_it_comes_to(c: &Compose, m: &Merge, (list, groups, too_many): &(Arc<List>, usize, bool)) -> MergeNow {
    let places = filling::Places::of(c, list);
    let used = places.used();
    let mut now =
        MergeNow { list: list.clone(), groups: *groups, strays: places.strays.clone(), in_links: places.in_links.clone(), ..Default::default() };
    now.used = used
        .iter()
        .filter_map(|(field, _)| {
            let name = list.fields.get(*field)?.name.clone();
            Some(UsedField { missing: list.missing(*field), instead: m.instead.get(&name).cloned().unwrap_or_default(), name })
        })
        .collect();
    let each = c.estimated_size();
    now.bytes = (0..list.people.len()).fold(0u64, |all, n| {
        let said = used.iter().fold(0usize, |s, (field, times)| s.saturating_add(list.say(n, *field, &m.instead).len().saturating_mul(*times)));
        all.saturating_add(each).saturating_add(u64::try_from(said).unwrap_or(u64::MAX))
    });
    let empty = |field: &str| field.trim_matches(|c: char| c.is_whitespace() || matches!(c, ';' | ',')).is_empty();
    now.stop = if c.mode.is_some() || c.quote.is_some() {
        Some(MergeStop::Answer)
    } else if !empty(&c.cc) || !empty(&c.bcc) {
        Some(MergeStop::Copies)
    } else if c.sign || c.encrypt {
        Some(MergeStop::Sealed)
    } else if m.file.is_none() && m.file_gone.is_some() && empty(&c.to) {
        Some(MergeStop::FileGone)
    } else if m.file.is_some() && !empty(&c.to) {
        Some(MergeStop::BothLists)
    } else if *too_many || list.people.len() > PEOPLE_MAX {
        Some(MergeStop::TooMany)
    } else if list.people.is_empty() && *groups == 0 {
        Some(MergeStop::NoOne)
    } else if now.bytes > merge::BYTES_MAX {
        Some(MergeStop::TooBig)
    } else {
        None
    };
    now
}
