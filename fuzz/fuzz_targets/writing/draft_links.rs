// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Nextcloud links a draft's copy keeps (`X-Quatrelle-Nextcloud-Link`), read as the hostile
//! header they are (a draft comes from the mail server): at most 20 kept, each one's fields within
//! their rules, the others counted; what is kept written into a draft again reads back the same,
//! and its block of links, in text and HTML, links nothing but a web address and shows no
//! picture. The input is a message's bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::{BlockLink, LinkWords, MAX_LINK_HEADERS, insert_links, link_headers, links_block, with_link_headers};

const DRAFT: &[u8] = b"From: Me <me@x.example>\r\nSubject: Plans\r\n\r\nHi\r\n";

fuzz_target!(|data: &[u8]| {
    let (kept, _refused) = link_headers(data);
    assert!(kept.len() <= MAX_LINK_HEADERS);
    for l in &kept {
        assert!(l.origin.starts_with("https://") && !l.token.is_empty() && l.path.starts_with('/'), "{l:?}");
        assert!(!l.name.is_empty() && l.name.len() <= 255 && !l.name.chars().any(char::is_control), "{l:?}");
        assert!(!l.path.split('/').skip(1).any(|s| s.is_empty() || s == "." || s == ".."), "{l:?}");
    }
    assert_eq!(link_headers(&with_link_headers(DRAFT.to_vec(), &kept)), (kept.clone(), 0));
    let block: Vec<BlockLink> = kept
        .iter()
        .map(|l| BlockLink { name: l.name.clone(), size: l.size, url: format!("{}/s/{}", l.origin, l.token), ..Default::default() })
        .collect();
    let block = links_block(&block, &LinkWords::default());
    assert!(!block.1.contains("<img") && !block.1.contains("<script"), "{}", block.1);
    assert_eq!(block.1.matches("<a ").count(), kept.len());
    let (text, html) = insert_links("Hi\n\n-- \nMe", Some("<div>Hi</div>"), &block);
    assert!(text.ends_with("-- \nMe") && html.is_some_and(|h| h.starts_with("<div>Hi</div>")));
});
