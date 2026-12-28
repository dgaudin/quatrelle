// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's files found across all the folders: `SEARCH /remote.php/dav/` (the names
//! that are `like` every pattern given, or all the files, the newest first, up to `nresults`) and
//! `REPORT` with `oc:filter-files` (the ones with a star), as the server's manual describes both.
//! A query is read as XML: one that isn't well formed is a 400, as is one that isn't about the
//! signed-in user's files. In a pattern `%` is any run of characters, `_` any one, and `\` takes
//! the next as it is ([`Files::no_escape`]: a server that doesn't know it); the case doesn't count,
//! the accents do.

use quick_xml::Reader;
use quick_xml::events::Event as X;

use super::*;
use crate::http::pct;

/// Where a search is sent.
const DAV: &str = "/remote.php/dav/";

/// What a query says, read from its XML.
#[derive(Default)]
struct Query {
    scope: String,
    likes: Vec<String>,
    files_only: bool,
    most: Option<usize>,
    favorites: bool,
}

/// The query of `body`: `None` when it isn't well-formed XML.
fn read(body: &[u8]) -> Option<Query> {
    let text = std::str::from_utf8(body).ok()?;
    let mut reader = Reader::from_str(text);
    let (mut path, mut said, mut q): (Vec<String>, String, Query) = (Vec::new(), String::new(), Query::default());
    let local = |name: &str| name.rsplit(':').next().unwrap_or_default().to_string();
    loop {
        match reader.read_event().ok()? {
            X::Start(e) => {
                path.push(local(e.name().as_ref()));
                said.clear();
            }
            X::Empty(e) => {
                let name = local(e.name().as_ref());
                if name == "is-collection" && path.last().is_some_and(|p| p == "not") {
                    q.files_only = true;
                }
            }
            X::Text(t) => said.push_str(&t),
            X::GeneralRef(g) => said.push(match &*g.to_string() {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => return None,
            }),
            X::End(_) => {
                let name = path.pop()?;
                match name.as_str() {
                    "href" => q.scope = said.trim().to_string(),
                    "literal" if path.last().is_some_and(|p| p == "like") => q.likes.push(said.clone()),
                    "nresults" => q.most = Some(said.trim().parse().ok()?),
                    "favorite" if path.last().is_some_and(|p| p == "filter-rules") => q.favorites = said.trim() == "1",
                    _ => {}
                }
                said.clear();
            }
            X::Eof => return path.is_empty().then_some(q),
            _ => {}
        }
    }
}

/// Whether `name` is like `pattern` (both in small letters).
fn like(name: &[char], pattern: &[char], escape: bool) -> bool {
    match pattern {
        [] => name.is_empty(),
        ['%', rest @ ..] => (0..=name.len()).any(|at| like(&name[at..], rest, escape)),
        ['_', rest @ ..] => !name.is_empty() && like(&name[1..], rest, escape),
        ['\\', c, rest @ ..] if escape => name.first() == Some(c) && like(&name[1..], rest, escape),
        [c, rest @ ..] => name.first() == Some(c) && like(&name[1..], rest, escape),
    }
}

impl Data {
    /// A query across the user's files; `None`: another call.
    pub(in super::super) fn query_call(&mut self, method: &str, path: &str, body: &[u8]) -> Option<(u16, Value)> {
        let user = self.user_id.as_deref().unwrap_or(LOGIN).to_string();
        let own = format!("{FILES}{}", pct(&user));
        let search = method == "SEARCH" && path == DAV;
        if !search && !(method == "REPORT" && path == own) {
            return None;
        }
        self.dav.queries.push(String::from_utf8_lossy(body).into_owned());
        if let Some(status) = self.dav.refuse_queries {
            return Some((status, Value::Null));
        }
        if let Some(hold) = self.dav.hold_queries.clone() {
            hold.wait();
        }
        let Some(q) = read(body) else { return Some((400, Value::Null)) };
        if search && unpct(&q.scope) != format!("/files/{user}") || !search && !q.favorites {
            return Some((400, Value::Null));
        }
        let chars = |s: &str| s.to_lowercase().chars().collect::<Vec<char>>();
        let wanted = |place: &str| {
            let name = chars(place.rsplit('/').next().unwrap_or_default());
            if search { q.likes.iter().all(|p| like(&name, &chars(p), !self.dav.no_escape)) } else { self.dav.starred.contains(place) }
        };
        let folders = self.dav.folders.iter().filter(|_| !q.files_only).map(|p| (p, None));
        let mut found: Vec<(&String, Option<&String>)> =
            folders.chain(self.dav.files.iter().map(|(p, c)| (p, Some(c)))).filter(|(p, _)| wanted(p)).collect();
        found.sort_by_key(|(p, _)| std::cmp::Reverse(self.dav.changed.get(*p).copied().unwrap_or_default()));
        found.truncate(q.most.unwrap_or(usize::MAX));
        let root = format!("{}{own}", self.under);
        let mut xml = String::from(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">"#,
        );
        for (n, (place, content)) in found.into_iter().enumerate() {
            xml.push_str(&self.entry(&root, place, content.map(String::as_str), n));
        }
        xml.push_str("</d:multistatus>");
        Some((207, Value::String(xml)))
    }
}
