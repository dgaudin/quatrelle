// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Another program's Sieve script (a webmail's filters, SOGo's for one), read for its automatic
//! reply and the scripts it includes (issue #243): any bytes, in one pass. The subject, the text
//! and the names kept stay within their caps, with no character that would spoof what's shown;
//! the reply read alone is the one read with the rest.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::sieve;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let theirs = sieve::read_theirs(&text);
    assert!(theirs.includes.len() <= 32, "{} scripts included", theirs.includes.len());
    let mut seen = std::collections::HashSet::new();
    for name in &theirs.includes {
        assert!(seen.insert(name), "{name:?} named twice");
        assert!(name.len() <= (64 << 10) + 4, "a name of {} bytes", name.len());
    }
    if let Some((subject, reply)) = &theirs.reply {
        assert!(subject.len() <= 204, "a subject of {} bytes", subject.len());
        assert!(reply.len() <= (64 << 10) + 4, "a reply of {} bytes", reply.len());
        let spoofs = |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
        assert!(!subject.chars().any(|c| c.is_control() || spoofs(c)), "{subject:?}");
        assert!(!reply.chars().any(|c| (c.is_control() && c != '\n' && c != '\t') || spoofs(c)), "{reply:?}");
    }
    assert_eq!(sieve::vacation_in(&text), theirs.reply);
});
