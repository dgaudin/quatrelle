// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The day each language starts its calendar's weeks on, as Outlook takes it from the region.

use super::*;

impl Lang {
    /// The weekday the language's calendar weeks start on (0 Monday … 6 Sunday): Sunday for English,
    /// Japanese, Korean, traditional Chinese (Taiwan's), Hebrew and Brazilian Portuguese, Saturday
    /// for Arabic, Monday for the others, simplified Chinese (mainland China's) among them.
    pub fn first_day(self) -> u8 {
        match self.0.code {
            "en" | "ja" | "ko" | "zh-hant" | "he" | "pt-br" => 6,
            "ar" => 5,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_the_first_day_outlook_takes() {
        assert_eq!(LANGUAGES.len(), 14);
        for info in &LANGUAGES {
            let expected = match info.code {
                "en" | "ja" | "ko" | "zh-hant" | "he" | "pt-br" => 6,
                "ar" => 5,
                // Mainland China's weeks start on Monday (Taiwan's on Sunday).
                "de" | "es" | "fr" | "it" | "nl" | "ru" | "zh-hans" => 0,
                other => panic!("a language without a first day: {other}"),
            };
            assert_eq!(Lang(info).first_day(), expected, "{}", info.code);
        }
    }
}
