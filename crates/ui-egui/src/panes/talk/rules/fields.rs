// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The lines of the window of a conversation's settings: what each is, and what changes it.

/// How long messages last, in words: the choices the window offers have their own, any other the
/// server says is told in the largest unit that says it whole.
pub(crate) fn lasting(secs: u32) -> String {
    match secs {
        0 => tl!("Never").to_string(),
        3_600 => tl!("1 hour").to_string(),
        28_800 => tl!("8 hours").to_string(),
        86_400 => tl!("1 day").to_string(),
        604_800 => tl!("1 week").to_string(),
        2_419_200 => tl!("4 weeks").to_string(),
        n if n % 86_400 == 0 => tf!("{n} days", n = n / 86_400),
        n if n % 3_600 == 0 => tf!("{n} hours", n = n / 3_600),
        n => tf!("{n} minutes", n = n.div_ceil(60)),
    }
}
