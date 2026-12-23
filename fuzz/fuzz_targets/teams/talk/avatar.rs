// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation's avatar as a Nextcloud server gives it, chosen by a stranger: never a panic. Of
//! a drawing (an SVG) only an emoji is ever taken, one alone, and none from one that is too long or
//! declares a document type; what is an image by its first bytes is never read as a drawing.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::pim::talk::{AVATAR_SVG, AvatarLook, emoji_alone};
use quatrelle_net::nextcloud::{avatar_emoji_of, preview_kind};

fuzz_target!(|data: &[u8]| {
    let Some(emoji) = avatar_emoji_of(data) else { return };
    assert!(data.len() <= AVATAR_SVG && preview_kind(data).is_none());
    assert!(!String::from_utf8_lossy(data).to_ascii_uppercase().contains("<!DOCTYPE"));
    assert_eq!(emoji_alone(&emoji), Some(emoji.as_str()));
    assert!(AvatarLook::Emoji { emoji }.sound());
});
