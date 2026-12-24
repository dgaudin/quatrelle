// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An HTML body (or Windows' clipboard HTML): converted to text (a MailTip's short piece too), to formatted lines and to
//! columns, and searched for its pictures and links; quoted under a reply as it came (its columns
//! as blocks of text, cleaned and its pictures renamed, its layout written out again), or made the
//! start of a new message (nothing it hides left in it); read for a mention of the reader, and its
//! text written out with its mentions as they go; plus the plain-text markup Quatrelle writes
//! itself.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::{self as mime, markup, rich};

fuzz_target!(|input: &[u8]| {
    let page = String::from_utf8_lossy(input);
    // The ways Quatrelle reads a received HTML body.
    let formatted = mime::html_to_rich(&page);
    let _ = mime::remote_images(&formatted);
    let _ = mime::html_to_text(&page);
    // A short piece shown as it is: a MailTip's automatic reply.
    let _ = mime::html_to_plain(&page);
    let _ = mime::html_links(&page);
    let _ = mime::html_link_pairs(&page);
    for link in std::iter::once(page.as_ref()).chain(mime::html_links(&page).iter().map(String::as_str)) {
        let _ = mime::clean_link(link);
        let _ = mime::link_destination(link);
        let _ = mime::tracks_click(link);
    }
    let _ = mime::html_images(&page);
    let _ = mime::trackers(&page);
    let _ = mime::layout::inline_css(&page);
    let layout = mime::layout::html_layout(&page);
    // Quoted under a reply: its columns made blocks of text to edit, its HTML as it goes out
    // (pictures given `cid:`s by their addresses, the input's own words standing in for them),
    // and its layout written out again around its blocks of text.
    let _ = mime::layout::flatten(&layout);
    let words: Vec<String> = page.split_whitespace().take(8).map(str::to_string).collect();
    let given: Vec<(String, String)> = words.iter().map(|w| (w.clone(), format!("{w}@x"))).collect();
    let _ = mime::layout::quote_html(&page, &given, &words);
    // Taken up as the start of a new message: nothing it hides is left, nor by taking it out made.
    let seen = mime::without_hidden(&page);
    assert_eq!(mime::hidden_text(&seen), None);
    assert_eq!(mime::without_hidden(&seen), seen);
    // Copied on Windows: its clipboard's header read for what was copied.
    let _ = mime::windows_clipboard_html(input);
    // Pasted into a message being written (Excel, a web page): a table of Quatrelle's writing.
    let _ = mime::pasted_tables(&page);
    let blocks = mime::layout::text_blocks(&layout);
    let _ = mime::layout::to_html(&layout, &mut |n| {
        blocks.get(n).map(|(lines, align)| mime::layout::cell_text(lines, *align)).map(|(t, s)| rich::to_html(&t, &s)).unwrap_or_default()
    });
    let _ = mime::split_marked(&page, mime::QUOTE_CLASS);
    // Pasting it into a draft, and the round trip back out.
    let (text, styles) = mime::pasted_html(&page);
    let _ = rich::to_text(&text, &styles);
    let _ = rich::to_html(&text, &styles);
    // Read for a mention of the reader (outside what it quotes), and written out with its
    // mentions as Outlook writes them.
    let own = ["riley@studio.example".to_string(), words.first().cloned().unwrap_or_default()];
    let _ = rich::mention::mentions_own(&page, &own);
    let _ = rich::to_html_mentioning(&text, &styles, None, &mut rich::mention::MentionIds::new([1, 2]));
    // The same input taken as Quatrelle's own plain-text markup.
    let _ = rich::from_markup(&page);
    let _ = markup::to_text(&page);
    let _ = markup::to_html(&page);
});
