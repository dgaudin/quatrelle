// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files found across all the user's folders: by their name and the last changed (WebDAV `SEARCH`,
//! RFC 5323, as Nextcloud's manual describes it: scope `/files/<user>`, depth `infinity`), and
//! the ones marked with a star (`REPORT` with `oc:filter-files`).
//!
//! * What was typed is checked first ([`search_term`]) and goes in the query's text only: escaped
//!   for XML, and for `like`, where `%` and `_` stand for other characters. A server that doesn't
//!   know the escape finds nothing with it: it is asked once more with `_` in the sign's place, and
//!   what it answers is kept only when it holds what was typed. The log never says it.
//! * The answer is as hostile as a folder's: read within the same bounds, each address brought
//!   back under the user's files and checked, else left out; at most [`FOUND_MAX`] found by their
//!   name (asked for with one more, to know that there are), [`RECENT_MAX`] recent files.
//! * A server without the method answers 405 or 501: that is [`NO_SEARCH`] or [`NO_FAVORITES`], not
//!   a failure to try again.

use std::collections::BTreeSet;

use quatrelle_model::job::cloud::{FOUND_MAX, NO_FAVORITES, NO_SEARCH, Place, RECENT_MAX, name_marks, name_words, search_term};

use super::listing::{MAX_LISTING, PROPERTIES, entry, path_of};
use super::*;
use crate::dav::{multistatus, xml_escape};

/// How long a search may take: a server looks through every file of the user's.
const FIND_WITHIN: Duration = Duration::from_secs(60);

/// The files that aren't folders.
const FILES_ONLY: &str = "<d:not><d:is-collection/></d:not>";

/// How a sign that means something to `like` is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Signs {
    /// After a `\`, as RFC 5323 has it.
    Escaped,
    /// As any one character.
    AnyOne,
}

/// Whether `c` means something to `like`.
fn is_sign(c: char) -> bool {
    matches!(c, '%' | '_' | '\\')
}

/// The condition that a name holds each of `words`.
fn holds(words: &[&str], signs: Signs) -> String {
    let like = |word: &&str| {
        let mut pattern = String::with_capacity(word.len());
        for c in word.chars() {
            match (is_sign(c), signs) {
                (true, Signs::Escaped) => pattern.extend(['\\', c]),
                (true, Signs::AnyOne) => pattern.push('_'),
                (false, _) => pattern.push(c),
            }
        }
        format!("<d:like><d:prop><d:displayname/></d:prop><d:literal>%{}%</d:literal></d:like>", xml_escape(&pattern))
    };
    let all: String = words.iter().map(like).collect();
    if words.len() > 1 { format!("<d:and>{all}</d:and>") } else { all }
}

/// The user's files as a query names them: `/files/<user>`, the characters a path takes as they
/// are (an `@` in an id is common) and the others encoded.
fn scope(user: &str) -> String {
    let mut out = String::from("/files/");
    for b in user.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~@:!$&'()*+,;=".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    xml_escape(&out)
}

impl Nextcloud {
    /// What `of` holds, across all the user's folders (a folder: as [`Nextcloud::dav_list`]).
    pub fn dav_find(&self, of: &Place) -> Result<Listing, NextcloudError> {
        match of {
            Place::Folder(path) => self.dav_list(path),
            Place::Recent => {
                let mut found = self.dav_search(FILES_ONLY, RECENT_MAX)?;
                found.entries.retain(|e| !e.folder);
                found.entries.sort_by_key(|e| std::cmp::Reverse(e.modified));
                // The last ones are all that is asked for.
                found.more = false;
                Ok(found)
            }
            Place::Favorites => self.dav_favorites(),
            Place::Named(typed) => {
                let term = search_term(typed).ok_or_else(|| NextcloudError::Failed("Nothing to look for was given".into()))?;
                let words = name_words(&term);
                let signs = term.contains(is_sign);
                let mut found = self.dav_search(&holds(&words, Signs::Escaped), FOUND_MAX)?;
                if signs {
                    if found.entries.is_empty() {
                        found = self.dav_search(&holds(&words, Signs::AnyOne), FOUND_MAX)?;
                    }
                    found.entries.retain(|e| name_marks(&e.name, &term).is_some());
                }
                Ok(found)
            }
        }
    }

    /// The files and folders for which `condition` holds, the last changed first: `most` of them.
    fn dav_search(&self, condition: &str, most: usize) -> Result<Listing, NextcloudError> {
        let user = self.dav_user()?;
        let query = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<d:searchrequest xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:basicsearch>
    <d:select>{PROPERTIES}</d:select>
    <d:from><d:scope><d:href>{scope}</d:href><d:depth>infinity</d:depth></d:scope></d:from>
    <d:where>{condition}</d:where>
    <d:orderby><d:order><d:prop><d:getlastmodified/></d:prop><d:descending/></d:order></d:orderby>
    <d:limit><d:nresults>{asked}</d:nresults></d:limit>
  </d:basicsearch>
</d:searchrequest>"#,
            scope = scope(user),
            asked = most.saturating_add(1),
        );
        let url = format!("{}/remote.php/dav/", self.base);
        let mut req = self.dav_request("SEARCH", &url, MAX_LISTING)?.header("Content-Type", "text/xml; charset=utf-8");
        req.body = query.into_bytes().into();
        let r = self.send_in(&req, "webdav search", FIND_WITHIN)?;
        match r.status {
            200 | 207 => Ok(files_found_of(&String::from_utf8_lossy(&r.body), &self.dav_root_path()?, most)),
            405 | 501 => Err(NextcloudError::Failed(NO_SEARCH.into())),
            _ => Err(webdav::dav_error(&r)),
        }
    }

    /// The files and folders with a star, folders first, each by name.
    fn dav_favorites(&self) -> Result<Listing, NextcloudError> {
        let query = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<oc:filter-files xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  {PROPERTIES}
  <oc:filter-rules><oc:favorite>1</oc:favorite></oc:filter-rules>
</oc:filter-files>"#
        );
        let mut req = self.dav_request("REPORT", &self.dav_root()?, MAX_LISTING)?.header("Content-Type", "text/xml; charset=utf-8");
        req.body = query.into_bytes().into();
        let r = self.send_in(&req, "webdav favorites", FIND_WITHIN)?;
        match r.status {
            200 | 207 => {
                let mut found = files_found_of(&String::from_utf8_lossy(&r.body), &self.dav_root_path()?, MAX_ENTRIES);
                found.entries.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase(), e.path.clone()));
                Ok(found)
            }
            405 | 501 => Err(NextcloudError::Failed(NO_FAVORITES.into())),
            _ => Err(webdav::dav_error(&r)),
        }
    }
}

/// What a query across the folders found, in the order the server gave: `most` of them, and
/// whether there were more. `root` is the path of the user's files on the server, as for
/// [`listing_of`].
///
/// The answer is hostile: an entry whose address isn't under `root` or isn't a plain path
/// ([`webdav::dav_segments`]) is left out, as are the root itself and an entry seen already. A
/// fuzz target.
pub fn files_found_of(xml: &str, root: &str, most: usize) -> Listing {
    let mut seen = BTreeSet::new();
    let mut entries: Vec<CloudEntry> = multistatus(xml)
        .into_iter()
        .filter_map(|item| {
            let path = path_of(&item.href, root)?;
            seen.insert(path.clone()).then(|| entry(path, &item))
        })
        .filter(|e| !e.name.is_empty())
        .take(most.saturating_add(1))
        .collect();
    let more = entries.len() > most;
    entries.truncate(most);
    Listing { path: "/".into(), entries, more }
}
