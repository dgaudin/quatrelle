// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! IMAP's subscriptions: which of the server's folders an account shows here.
//!
//! A folder is on the server whether it's subscribed to or not (RFC 3501 §6.3.6): unsubscribing
//! deletes nothing. Every folder is shown as long as the user hasn't unsubscribed from one here,
//! or asked for the subscribed ones alone: many servers subscribe to nothing by themselves, and
//! an account set up before would lose its folders otherwise. For the same reason, a server that
//! says none of its folders is subscribed to is taken to say nothing of them.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{AccountConfig, Folder, FolderRole, rebase_path};

/// The most folders a window lists or a change names; a server may say any number.
pub const SERVER_FOLDERS_MAX: usize = 20_000;

/// A folder as its server lists it, shown here or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerFolder {
    pub path: String,
    pub delimiter: Option<char>,
    pub role: FolderRole,
    pub subscribed: bool,
}

/// Whether two names are the same folder's: Inbox's is the same whatever its case (RFC 3501 §5.1).
fn same(a: &str, b: &str) -> bool {
    a == b || (a.eq_ignore_ascii_case("INBOX") && b.eq_ignore_ascii_case("INBOX"))
}

/// Whether `path` is among the names the server says are subscribed to.
pub fn is_subscribed(subscribed: &HashSet<String>, path: &str) -> bool {
    subscribed.contains(path) || (path.eq_ignore_ascii_case("INBOX") && subscribed.iter().any(|s| same(s, path)))
}

/// Which of the server's `folders` are shown here by themselves, those `hidden` here left out and,
/// with `only`, those not subscribed to; not one that would only stay as the place of others.
pub fn boxes(folders: &[ServerFolder], hidden: &HashSet<&str>, only: bool) -> Vec<bool> {
    let says = folders.iter().any(|f| f.subscribed);
    folders.iter().map(|f| f.role != FolderRole::Other || f.subscribed || !(hidden.contains(f.path.as_str()) || (only && says))).collect()
}

impl AccountConfig {
    /// Whether some folder may not be shown: the server's subscriptions are asked for then.
    pub fn hides_folders(&self) -> bool {
        self.is_imap() && (self.subscribed_only || !self.hidden_folders.is_empty())
    }

    /// The server took these changes (`true`: subscribed to).
    pub fn folders_subscribed(&mut self, done: &[(String, bool)]) {
        for (path, on) in done {
            self.hidden_folders.retain(|h| h != path);
            if !on && self.hidden_folders.len() < SERVER_FOLDERS_MAX {
                self.hidden_folders.push(path.clone());
            }
        }
    }

    /// Those hidden here that aren't on the server any more, given all it lists (nothing listed is
    /// no answer): they needn't be remembered.
    pub fn hidden_gone(&self, folders: &[Folder]) -> Vec<String> {
        if self.hidden_folders.is_empty() || folders.is_empty() {
            return Vec::new();
        }
        let there: HashSet<&str> = folders.iter().map(|f| f.path.as_str()).collect();
        self.hidden_folders.iter().filter(|h| !there.contains(h.as_str())).cloned().collect()
    }

    /// A folder was renamed or moved: those hidden inside it have their new paths. Whether any did.
    pub fn hidden_folders_follow(&mut self, from: &str, to: &str, delimiter: Option<char>) -> bool {
        let mut any = false;
        for h in &mut self.hidden_folders {
            if let Some(new) = rebase_path(h, from, to, delimiter) {
                *h = new;
                any = true;
            }
        }
        any
    }

    /// What of the server's `folders` is shown here, given the names `subscribed` to (`None`: the
    /// server didn't say; those unsubscribed from here stay hidden, no other). Inbox and the
    /// folders with a role (Sent, Drafts…) always are: mail is filed there. One not shown that
    /// holds some that are stays as their place in the tree, with no mail of its own.
    pub fn shown_folders(&self, folders: Vec<Folder>, subscribed: Option<&HashSet<String>>) -> Vec<Folder> {
        let hidden: HashSet<&str> = self.hidden_folders.iter().map(String::as_str).collect();
        let subscribed = subscribed.filter(|s| folders.iter().any(|f| is_subscribed(s, &f.path)));
        let shown = |f: &Folder| {
            f.role != FolderRole::Other
                || match subscribed {
                    Some(s) => is_subscribed(s, &f.path) || !(self.subscribed_only || hidden.contains(f.path.as_str())),
                    None => !hidden.contains(f.path.as_str()),
                }
        };
        let mut above: HashSet<String> = HashSet::new();
        for f in folders.iter().filter(|f| shown(f)) {
            let Some(d) = f.delimiter else { continue };
            for (at, _) in f.path.match_indices(d) {
                if let Some(p) = f.path.get(..at) {
                    above.insert(p.to_string());
                }
            }
        }
        folders
            .into_iter()
            .filter_map(|mut f| {
                if !shown(&f) {
                    if !above.contains(&f.path) {
                        return None;
                    }
                    f.selectable = false;
                }
                Some(f)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> AccountConfig {
        let imap = crate::ServerConfig { host: "imap.example.org".into(), ..Default::default() };
        AccountConfig { id: "a1".into(), imap, ..Default::default() }
    }

    fn folders(paths: &[&str]) -> Vec<Folder> {
        let f = |p: &&str| Folder {
            path: p.to_string(),
            delimiter: Some('/'),
            selectable: true,
            role: match *p {
                "INBOX" => FolderRole::Inbox,
                "Sent" => FolderRole::Sent,
                _ => FolderRole::Other,
            },
            ..Default::default()
        };
        paths.iter().map(f).collect()
    }

    fn shown(a: &AccountConfig, all: &[&str], subscribed: Option<&[&str]>) -> Vec<String> {
        let s: Option<HashSet<String>> = subscribed.map(|s| s.iter().map(|p| p.to_string()).collect());
        let list = a.shown_folders(folders(all), s.as_ref());
        list.into_iter().map(|f| if f.selectable { f.path } else { format!("({})", f.path) }).collect()
    }

    const ALL: &[&str] = &["INBOX", "Sent", "Clients", "Clients/Old", "Films"];

    #[test]
    fn only_what_was_unsubscribed_from_here_is_hidden_unless_asked() {
        let mut a = account();
        assert!(!a.hides_folders());
        assert_eq!(shown(&a, ALL, Some(&[])), ALL, "nothing is subscribed to on the server: all shown, as before");
        a.folders_subscribed(&[("Films".into(), false)]);
        assert!(a.hides_folders());
        assert_eq!(shown(&a, ALL, Some(&["INBOX"])), ["INBOX", "Sent", "Clients", "Clients/Old"]);
        assert_eq!(shown(&a, ALL, None), ["INBOX", "Sent", "Clients", "Clients/Old"], "the server doesn't say: still hidden");
        assert_eq!(shown(&a, ALL, Some(&["Films"])), ALL, "subscribed to again elsewhere: back");
        a.folders_subscribed(&[("Films".into(), true)]);
        assert!(!a.hides_folders());
        // The subscribed ones alone: Inbox and the folders with a role are always there.
        a.subscribed_only = true;
        assert_eq!(shown(&a, ALL, Some(&["Films"])), ["INBOX", "Sent", "Films"]);
        assert_eq!(shown(&a, ALL, None), ALL, "the server doesn't say: none is hidden");
        assert_eq!(shown(&a, ALL, Some(&[])), ALL, "none is subscribed to: many servers say so of every folder");
        assert_eq!(shown(&a, ALL, Some(&["Long gone"])), ALL, "only one that's no longer there");
    }

    #[test]
    fn a_hidden_folder_holding_shown_ones_is_only_their_place() {
        let mut a = account();
        a.folders_subscribed(&[("Clients".into(), false)]);
        assert_eq!(shown(&a, ALL, Some(&[])), ["INBOX", "Sent", "(Clients)", "Clients/Old", "Films"]);
        // Renamed, it stays hidden, and what's in it.
        a.folders_subscribed(&[("Clients/Old".into(), false), ("Clientsele".into(), false)]);
        assert!(a.hidden_folders_follow("Clients", "People", Some('/')));
        assert_eq!(a.hidden_folders, ["People", "People/Old", "Clientsele"]);
        assert!(!a.hidden_folders_follow("Clients", "People", Some('/')));
    }

    #[test]
    fn a_folder_hidden_here_and_gone_from_the_server_is_found() {
        let mut a = account();
        a.folders_subscribed(&[("Films".into(), false), ("Deleted since".into(), false)]);
        assert_eq!(a.hidden_gone(&folders(ALL)), ["Deleted since"]);
        assert!(a.hidden_gone(&[]).is_empty(), "nothing listed says nothing");
    }

    #[test]
    fn inbox_is_the_same_whatever_its_case() {
        let s: HashSet<String> = ["inbox".to_string(), "films".to_string()].into();
        assert!(is_subscribed(&s, "INBOX") && !is_subscribed(&s, "Films"));
    }
}
