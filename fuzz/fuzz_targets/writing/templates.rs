// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! My templates' file (`templates.json`) read as the hostile file it may be: the list kept within
//! its caps (each title once, on one line, each text and HTML to its length), each template's
//! text and look as they go into a message (nothing from the web, no picture), and a template
//! made again from them, under the same title. The input is the file's bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::rich::PICTURE;
use quatrelle_mime::rich::template::{self as tpl, ReadTemplates, Template};

fuzz_target!(|data: &[u8]| {
    let _ = tpl::template_title(&String::from_utf8_lossy(data));
    let Ok(ReadTemplates(list)) = serde_json::from_slice::<ReadTemplates>(data) else { return };
    assert!(list.len() <= tpl::TEMPLATES_MAX);
    for (i, t) in list.iter().enumerate() {
        assert!(!t.title.is_empty() && t.title.chars().count() <= tpl::TEMPLATE_TITLE_MAX);
        assert!(!t.title.chars().any(char::is_control), "{:?}", t.title);
        assert!(t.text.chars().count() <= tpl::TEMPLATE_TEXT_MAX && t.html.len() <= tpl::TEMPLATE_HTML_MAX);
        assert!(!list.iter().take(i).any(|o| tpl::same_title(&o.title, &t.title)), "each title once");
        let (text, styles) = t.parts();
        assert!(text.chars().count() <= tpl::TEMPLATE_TEXT_MAX && !text.contains(PICTURE));
        assert!(styles.palette.iter().all(|s| s.picture.is_none()));
        if let Some(again) = Template::new(&t.title, &text, &styles) {
            assert_eq!(again.title, t.title);
            assert!(!again.html.contains("<img"), "{}", again.html);
        }
    }
});
