// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's listing of a folder (`PROPFIND` with `Depth: 1`): a `207 Multi-Status`
//! with the folder itself, then each folder and file in it, their addresses encoded and under the
//! path the server is installed under, with the properties a client asks for.

use super::*;
use crate::http::pct;

/// When every entry was last changed, as WebDAV writes it.
const MODIFIED: &str = "Fri, 11 Dec 2026 09:30:00 GMT";

impl Data {
    /// The folder at `place` (the root when empty) and what it holds; 404 when it isn't a folder.
    pub(super) fn entries(&self, place: &str) -> (u16, Value) {
        if !place.is_empty() && !self.dav.folders.contains(place) {
            return (404, Value::Null);
        }
        let user = self.user_id.as_deref().unwrap_or(LOGIN);
        let root = format!("{}/remote.php/dav/files/{}", self.under, pct(user));
        let within = |path: &str| path.rsplit_once('/').is_some_and(|(parent, _)| parent == place);
        let mut xml = String::from(
            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">"#,
        );
        xml.push_str(&self.entry(&root, place, None, 0));
        let folders = self.dav.folders.iter().filter(|p| within(p)).map(|p| (p, None));
        let files = self.dav.files.iter().filter(|(p, _)| within(p)).map(|(p, content)| (p, Some(content)));
        for (n, (path, content)) in folders.chain(files).enumerate() {
            xml.push_str(&self.entry(&root, path, content.map(String::as_str), n + 1));
        }
        xml.push_str("</d:multistatus>");
        (207, Value::String(xml))
    }

    /// One `<d:response>`: a folder when `content` is `None`.
    fn entry(&self, root: &str, path: &str, content: Option<&str>, id: usize) -> String {
        let mut href = root.to_string();
        for segment in path.split('/').filter(|s| !s.is_empty()) {
            href.push('/');
            href.push_str(&pct(segment));
        }
        let perms = self.dav.perms.get(path).map_or("RGDNVW", String::as_str);
        let kind = match content {
            None => {
                href.push('/');
                "<d:resourcetype><d:collection/></d:resourcetype><oc:size>0</oc:size>".to_string()
            }
            Some(content) => {
                let name = path.rsplit('/').next().unwrap_or_default();
                format!(
                    "<d:resourcetype/><d:getcontentlength>{}</d:getcontentlength><d:getcontenttype>{}</d:getcontenttype>",
                    content.len(),
                    quatrelle_mime::mime_from_name(name)
                )
            }
        };
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>{kind}<d:getlastmodified>{MODIFIED}</d:getlastmodified>\
             <oc:fileid>{}</oc:fileid><oc:permissions>{perms}</oc:permissions></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
            100 + id
        )
    }
}
