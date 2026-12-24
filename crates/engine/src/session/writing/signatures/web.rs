// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A signature written in HTML whose pictures are on the web (a company logo by its address):
//! fetched once and kept with the signature, as Outlook keeps a signature's pictures, so a message
//! shows them while it's written and carries them (whoever reads it isn't sent to the web for
//! them). A picture that couldn't be had is asked for again at the next start.

use super::*;

/// The most web pictures taken from one signature.
const MAX_PICTURES: usize = 4;

/// The largest web picture taken into a signature (it goes with every message).
const MAX_BYTES: usize = 512 * 1024;

/// The web pictures an HTML signature names: (the `src` as written, the address it stands for).
fn web_pictures(html: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower.get(from..).and_then(|s| s.find("<img")).map(|i| i + from) {
        let end = lower.get(at..).and_then(|s| s.find('>')).map_or(lower.len(), |i| i + at);
        from = end;
        let Some(tag) = html.get(at..end) else { break };
        let tag_lower = tag.to_ascii_lowercase();
        let Some(src) = tag_lower.find("src=").map(|i| i + 4) else { continue };
        let quote = tag.get(src..src + 1).unwrap_or("");
        if quote != "\"" && quote != "'" {
            continue;
        }
        let Some(written) = tag.get(src + 1..).and_then(|rest| rest.find(quote).and_then(|e| rest.get(..e))) else { continue };
        let url = written.replace("&amp;", "&");
        let web = url.starts_with("https://") || url.starts_with("http://");
        if web && !out.iter().any(|(w, _)| w == written) && out.len() < MAX_PICTURES {
            out.push((written.to_string(), url));
        }
    }
    out
}

/// `html` with each picture `src` written `written` now `with` (whatever case `src` is in; a
/// link to the same address is left as it is).
fn swap_src(html: &str, written: &str, with: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while let Some(at) = lower.get(i..).and_then(|s| s.find("src=")).map(|k| k + i) {
        let value = at + 4;
        let quote = html.get(value..value + 1).unwrap_or("");
        let matches = (quote == "\"" || quote == "'")
            && html.get(value + 1..).is_some_and(|r| r.starts_with(written) && r.get(written.len()..).is_some_and(|t| t.starts_with(quote)));
        if matches {
            out.push_str(html.get(i..value + 1).unwrap_or(""));
            out.push_str(with);
            i = value + 1 + written.len();
        } else {
            out.push_str(html.get(i..value).unwrap_or(""));
            i = value;
        }
    }
    out.push_str(html.get(i..).unwrap_or(""));
    out
}

/// A picture's type from its first bytes, when it's one a message can carry.
fn picture_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if data.starts_with(&[0xFF, 0xD8]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF8") {
        Some("image/gif")
    } else if data.len() > 12 && data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

impl Session {
    /// Ask for the web pictures of every signature written in HTML not fetched yet: one that
    /// couldn't be had (`Failed`) is asked for again, the others keep their place.
    pub(crate) fn fetch_signature_pictures(&mut self) {
        let urls = self.signature_web_pictures();
        self.pictures.retain(|url, p| !(urls.contains(url) && matches!(p, Picture::Failed(_))));
        self.request_urls(&urls);
        self.keep_signature_pictures();
    }

    /// The web pictures the HTML code of the named signatures shows: the ones on screen while a
    /// message is written, never let go to make room.
    pub(crate) fn signature_web_pictures(&self) -> Vec<String> {
        self.signatures.iter().flat_map(|s| web_pictures(&s.raw_html)).map(|(_, url)| url).collect()
    }

    /// The web pictures fetched go into their signature: each kept as one of its pictures, its
    /// address in the HTML written as that picture's `cid:`.
    pub(crate) fn keep_signature_pictures(&mut self) {
        let mut list = self.signatures.as_ref().clone();
        let mut changed = false;
        for sig in &mut list {
            for (written, url) in web_pictures(&sig.raw_html) {
                let Some(Picture::Ready(data)) = self.pictures.get(&url) else { continue };
                let Some(mime) = picture_type(data).filter(|_| data.len() <= MAX_BYTES) else {
                    log::info!("a signature's picture isn't one a message can carry, or is too large");
                    continue;
                };
                // The first id none of its pictures has (one may have gone).
                let free = |n: &usize| !sig.pictures.iter().any(|p| p.cid == picture_id(*n));
                let Some(cid) = (1..=sig.pictures.len().saturating_add(1)).find(free).map(picture_id) else { continue };
                let name = url.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("picture").chars().take(80).collect::<String>();
                sig.raw_html = swap_src(&sig.raw_html, &written, &format!("cid:{cid}"));
                sig.pictures.push(mime::InlinePicture { cid, name, mime: mime.to_string(), data: data.to_vec() });
                changed = true;
            }
        }
        // Its text and look are read again from its HTML, the pictures in them now.
        if changed {
            match self.keep_signatures(list, &[]) {
                Ok(()) => log::info!("the signatures' web pictures are kept with them"),
                Err(e) => log::warn!("the signatures' pictures couldn't be kept: {e}"),
            }
        }
    }
}

/// The id of a signature's `n`th picture from the web.
fn picture_id(n: usize) -> String {
    format!("signature-{n}@quatrelle")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signatures_web_pictures_are_found() {
        let html = r#"<p>Riley</p><IMG alt="logo" SRC="https://www.example.com/logo.gif?a=1&amp;b=2"><img src='http://x.example/p.png'><img src="cid:kept"><img src="https://www.example.com/logo.gif?a=1&amp;b=2">"#;
        assert_eq!(
            web_pictures(html),
            [
                ("https://www.example.com/logo.gif?a=1&amp;b=2".to_string(), "https://www.example.com/logo.gif?a=1&b=2".to_string()),
                ("http://x.example/p.png".to_string(), "http://x.example/p.png".to_string())
            ]
        );
        assert!(web_pictures("<img src=https://unquoted.example/x.png>").is_empty());
        let swapped = swap_src(r#"<a href="https://e.example/l.gif"><IMG SRC="https://e.example/l.gif"></a>"#, "https://e.example/l.gif", "cid:s1");
        assert_eq!(swapped, r#"<a href="https://e.example/l.gif"><IMG SRC="cid:s1"></a>"#, "the link stays");
        assert_eq!(picture_type(b"GIF89a..."), Some("image/gif"));
        assert_eq!(picture_type(b"<svg"), None);
    }
}
