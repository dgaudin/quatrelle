// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: what a Microsoft 365 mailbox keeps of how its mail is sorted — each message's
//! categories, by name, and whether it's in Focused or Other.
//!
//! Until Quatrelle read them there, categories stayed on this computer. Those are neither lost
//! nor sent all at once: a message shows them with the mailbox's, and one the mailbox never said
//! goes to it when the user next changes that message's categories, or moves it (the list of the
//! folder it goes to is the mailbox's own, which wouldn't have it).

use quatrelle_model::{Flags, OTHER, PINNED, keyword_for};

use super::*;

impl Session {
    /// Whether the account is a Microsoft 365 one (through Graph).
    fn is_graph(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.graph.is_some() && !a.is_local())
    }

    /// `op`, with the changes that go with it in Microsoft 365: its category by the keyword its
    /// name reads back as, and the categories of its messages kept on this computer only.
    pub(in crate::session) fn with_categories_kept_here(&mut self, account: &str, op: Op) -> Vec<Op> {
        let named = match &op {
            Op::SetKeyword { keyword, name: Some(name), .. } if !keyword.eq_ignore_ascii_case(OTHER) => Some(name.clone()),
            Op::Move { .. } => None,
            _ => return vec![op],
        };
        if !self.is_graph(account) {
            return vec![op];
        }
        let mut marked: Vec<(MessageKey, Flags)> = Vec::new();
        let mut by_folder: HashMap<String, HashSet<u32>> = HashMap::new();
        for k in op.keys() {
            by_folder.entry(k.folder.clone()).or_default().insert(k.uid);
        }
        for (folder, uids) in by_folder {
            let st = self.folder_state(account, &folder);
            marked.extend(st.messages.iter().filter(|m| uids.contains(&m.key.uid) && only_here(&m.flags)).map(|m| (m.key.clone(), m.flags.clone())));
        }
        let mut ops = Vec::new();
        for c in self.prefs.categories.iter().filter(|_| !marked.is_empty()) {
            let alias = keyword_for(&c.name);
            let of = |which: &dyn Fn(&Flags) -> bool| marked.iter().filter(|(_, f)| which(f)).map(|(k, _)| k.clone()).collect::<Vec<_>>();
            let changed = named.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(&c.name));
            let keys = of(&|f| !changed && c.marks(f) && !f.server_says(&c.name));
            if !keys.is_empty() {
                ops.push(Op::SetKeyword { keys, keyword: alias.clone(), on: true, name: Some(c.name.clone()) });
            }
            // Under its name's keyword from now on: under its own (`$label2` for Work), it would
            // stay here once taken off in Outlook.
            let keys = of(&|f| f.has(&c.keyword));
            if c.keyword != alias && !keys.is_empty() {
                ops.push(Op::SetKeyword { keys, keyword: c.keyword.clone(), on: false, name: None });
            }
        }
        ops.push(match op {
            Op::SetKeyword { keys, on: true, name: Some(name), .. } => {
                Op::SetKeyword { keys, keyword: keyword_for(&name), on: true, name: Some(name) }
            }
            op => op,
        });
        ops
    }

    /// The mailbox refused a category: in the lists held in memory too, it's one kept on this
    /// computer only, not one the mailbox had (the network layer keeps it so on disk).
    pub(in crate::session) fn category_refused(&mut self, account: &str, op: &Op) {
        let Op::SetKeyword { keys, on: true, name: Some(name), keyword } = op else { return };
        if keyword.eq_ignore_ascii_case(OTHER) || !self.is_graph(account) {
            return;
        }
        for k in keys {
            if let Some(st) = self.cache.get_mut(&(account.to_string(), k.folder.clone())).filter(|st| st.validity == k.validity)
                && let Some(m) = st.messages.iter_mut().find(|m| m.key.uid == k.uid)
            {
                Arc::make_mut(m).flags.category_refused(name);
            }
        }
        if !self.patch_list(op) {
            self.refresh_list();
        }
    }

    /// Whether the mailbox sorts this message into Focused or Other itself: the account's own
    /// Inbox, once it was seen to put any mail in Other. (Graph doesn't say whether the mailbox
    /// has Focused Inbox turned off; all its mail is Focused then, and it's sorted here.)
    pub fn sorted_by_server(&self, key: &MessageKey) -> bool {
        self.prefs.server_sorted.contains(&key.account)
            && self.folder(&key.account, &key.folder).is_some_and(|f| f.role == FolderRole::Inbox && f.mailbox.is_none())
            && self.is_graph(&key.account)
    }

    /// The Inbox of a Microsoft 365 account changed: whether that shows, for the first time, that
    /// its mailbox sorts its mail.
    pub(in crate::session) fn note_server_sorts(&mut self, account: &str, folder: &str) -> bool {
        if self.prefs.server_sorted.contains(account) || !self.is_graph(account) {
            return false;
        }
        if !self.folder(account, folder).is_some_and(|f| f.role == FolderRole::Inbox && f.mailbox.is_none()) {
            return false;
        }
        if !self.folder_state(account, folder).messages.iter().any(|m| m.flags.has(OTHER)) {
            return false;
        }
        self.prefs.server_sorted.insert(account.to_string());
        true
    }

    /// Put these messages in Focused (or Other) in their mailbox; `always`, with a rule there for
    /// the mail to come from each sender.
    pub(super) fn sort_on_server(&mut self, these: &[Arc<Summary>], focused: bool, always: bool) -> Result<(), CmdError> {
        let mut by: BTreeMap<(String, Option<String>), Vec<MessageKey>> = BTreeMap::new();
        for m in these {
            let sender = m.from.email.trim().to_ascii_lowercase();
            if always && sender.is_empty() {
                return Err(CmdError::Failed("the sender has no address to go by".into()));
            }
            by.entry((m.key.account.clone(), always.then_some(sender))).or_default().push(m.key.clone());
        }
        for ((account, sender), keys) in by {
            // Those it changes, for Undo.
            let changed: Vec<MessageKey> =
                these.iter().filter(|m| keys.contains(&m.key) && m.flags.has(OTHER) == focused).map(|m| m.key.clone()).collect();
            // A sender's rule isn't undone with a message's place: no Undo that would seem to.
            if sender.is_none() && !changed.is_empty() {
                let undo = Op::SetKeyword { keys: changed, keyword: OTHER.into(), on: focused, name: None };
                self.remember(Undo::Ops { account: account.clone(), ops: vec![undo] });
            }
            self.apply_op(&account, Op::SetKeyword { keys, keyword: OTHER.into(), on: !focused, name: sender });
        }
        Ok(())
    }
}

/// Whether a message carries anything its mailbox never said (but what is Quatrelle's own).
fn only_here(f: &Flags) -> bool {
    let own = [PINNED, OTHER, quatrelle_model::FOLLOW_UP_COMPLETE, quatrelle_model::REPLIED_ALL];
    let said = f.server_categories.as_deref().unwrap_or_default();
    f.keywords.iter().any(|k| !own.iter().any(|o| o.eq_ignore_ascii_case(k)) && !said.iter().any(|o| o.eq_ignore_ascii_case(k)))
}
