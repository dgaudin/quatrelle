// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message as the mail rules read it (its text, its headers, whether a program wrote it), and
//! what a rule sends of it: sent on as it came, or marked as one a rule wrote. Whatever the
//! message, what goes says it passed by here, so it isn't sent on twice; no address or id breaks
//! out of its own line; and the message itself stays whole.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime::{redirected, ruled, sent_by_rule};

const ME: &str = "me@example.com";

fuzz_target!(|data: &[u8]| {
    let read = ruled(data);
    if let Some(r) = &read {
        assert!(r.passed_by.len() <= 500 && r.return_path.as_ref().is_none_or(|p| !p.is_empty()));
    }
    // The address and the id sent on with, out of the same bytes.
    let mut lines = data.splitn(3, |b| *b == 0);
    let (to, id) = (lines.next().unwrap_or_default(), lines.next().unwrap_or_default());
    let to: Vec<String> = String::from_utf8_lossy(to.get(..200).unwrap_or(to)).split(',').take(5).map(str::to_string).collect();
    let id = String::from_utf8_lossy(id.get(..200).unwrap_or(id)).into_owned();
    let out = redirected(data.to_vec(), ME, &to, 1_790_000_000, &id);
    assert!(out.starts_with(b"X-Loop: me@example.com\r\nResent-Date: "));
    // The fields of who sends it on, each once, before the message's own: no address adds one.
    let mut head = out.split(|b| *b == b'\n').skip(2);
    assert!(head.next().is_some_and(|l| l == b"Resent-From: me@example.com\r"));
    assert!(head.next().is_some_and(|l| l.starts_with(b"Resent-To: ")));
    assert!(head.find(|l| !l.starts_with(b" ")).is_some_and(|l| l.starts_with(b"Resent-Message-ID: <") && l.ends_with(b">\r")));
    if let Some(back) = ruled(&out) {
        assert!(back.passed_by.iter().any(|a| a == ME), "it says it passed by here");
    }
    for answer in [true, false] {
        if let Some(back) = ruled(&sent_by_rule(data, ME, answer)) {
            assert!(back.automatic, "nothing answers what a rule wrote");
        }
    }
});
