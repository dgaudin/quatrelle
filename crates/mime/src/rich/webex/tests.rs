// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a Webex message's text.

use super::*;

fn plain(text: &str) -> WebexText {
    webex_text(&WebexBody { text: Some(text), ..WebexBody::default() })
}

#[test]
fn a_plain_message_goes_and_comes_back_with_its_words() {
    let read = plain("On garde la salle du bas ?\nOui, <@all> & **x**");
    assert_eq!(read.body.plain(), "On garde la salle du bas ?\nOui, <@all> & **x**");
    let out = webex_write(&read.body, &read.mentions).unwrap();
    assert_eq!((out.markdown, out.words.as_str()), (false, "On garde la salle du bas ?\nOui, <@all> & **x**"));
}

/// The bytes are counted, not the characters.
#[test]
fn a_message_is_as_long_as_webex_takes_and_no_longer() {
    let of = |text: &str| webex_write(&plain(text).body, &[]).map(|out| out.words.len());
    assert_eq!(of(&"a".repeat(LONGEST)), Ok(LONGEST));
    assert_eq!(of(&"a".repeat(LONGEST + 1)), Err(TooLong));
    assert_eq!(of(&"é".repeat(LONGEST / 2 + 1)), Err(TooLong));
}

#[test]
fn a_page_without_end_is_cut() {
    assert!(plain(&"é".repeat(5 << 20)).body.plain().len() <= MAX_WRITTEN);
    assert_eq!(webex_text(&WebexBody::default()), WebexText::default());
}
