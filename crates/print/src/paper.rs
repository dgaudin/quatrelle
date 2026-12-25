// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The paper a document is laid out on: A4, or Letter (or Legal) where that's what's in the
//! printer, as the system or the region says (upstream issue #329: always A4, so on Letter in
//! the US the printer scaled every page down).

/// A page's size, in points (72 to an inch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    pub width: f32,
    pub height: f32,
}

impl Default for Paper {
    fn default() -> Self {
        Paper::A4
    }
}

/// Where Letter is the paper (CLDR's `paperSize`: US-Letter); A4 everywhere else.
const LETTER_REGIONS: [&str; 14] = ["BZ", "CA", "CL", "CO", "CR", "GT", "MX", "NI", "PA", "PH", "PR", "SV", "US", "VE"];

impl Paper {
    /// ISO A4, 210 × 297 mm.
    pub const A4: Paper = Paper { width: 595.28, height: 841.89 };
    /// US Letter, 8.5 × 11 in.
    pub const LETTER: Paper = Paper { width: 612.0, height: 792.0 };
    /// US Legal, 8.5 × 14 in.
    pub const LEGAL: Paper = Paper { width: 612.0, height: 1008.0 };

    /// The papers there are to choose from: the name each is kept by, its size, and its name in
    /// the PWG's list, which printing systems know it by (CUPS' `media`).
    pub const SIZES: [(&'static str, Paper, &'static str); 8] = [
        ("a4", Paper::A4, "iso_a4_210x297mm"),
        ("letter", Paper::LETTER, "na_letter_8.5x11in"),
        ("legal", Paper::LEGAL, "na_legal_8.5x14in"),
        ("a3", Paper { width: 841.89, height: 1190.55 }, "iso_a3_297x420mm"),
        ("a5", Paper { width: 419.53, height: 595.28 }, "iso_a5_148x210mm"),
        ("b5", Paper { width: 515.91, height: 728.5 }, "jis_b5_182x257mm"),
        ("executive", Paper { width: 522.0, height: 756.0 }, "na_executive_7.25x10.5in"),
        ("tabloid", Paper { width: 792.0, height: 1224.0 }, "na_ledger_11x17in"),
    ];

    /// The paper a name says, as systems write it: `a4`, `letter`, `legal`… (`/etc/papersize`,
    /// `PAPERSIZE`, [`Paper::SIZES`]), a PWG name (`iso_a4_210x297mm`, `na_letter_8.5x11in`:
    /// CUPS' `media`), or macOS' (`iso-a4`, `na-letter`). `None` for any other.
    pub fn named(name: &str) -> Option<Paper> {
        let name = name.trim().to_ascii_lowercase();
        let parts: Vec<&str> = name.split(['_', '-']).take(4).collect();
        // A PWG or macOS name: its size's name is the second part (`na`/`iso` first).
        let key = match parts.as_slice() {
            ["na", "ledger", ..] => "tabloid",
            ["iso", "b5", ..] => return None,
            ["iso" | "na" | "jis", size, ..] => *size,
            [size] => *size,
            _ => return None,
        };
        Paper::SIZES.iter().find(|(code, ..)| *code == key).map(|(_, p, _)| *p)
    }

    /// Its name in [`Paper::SIZES`], when it's one of them.
    pub fn code(self) -> Option<&'static str> {
        self.size_entry().map(|(code, ..)| *code)
    }

    /// Its PWG name, when it's one of [`Paper::SIZES`].
    pub fn pwg(self) -> Option<&'static str> {
        self.size_entry().map(|(.., pwg)| *pwg)
    }

    fn size_entry(self) -> Option<&'static (&'static str, Paper, &'static str)> {
        Paper::SIZES.iter().find(|(_, p, _)| p.is_as_big(self))
    }

    /// Whether it's the size of another, within a point (as printers round theirs).
    pub fn is_as_big(self, other: Paper) -> bool {
        (self.width - other.width).abs() <= 1.0 && (self.height - other.height).abs() <= 1.0
    }

    /// Its width and height in tenths of a millimetre.
    pub fn tenths_of_mm(self) -> (u32, u32) {
        let mm = |points: f32| if points.is_finite() { (points.clamp(0.0, 5000.0) * 254.0 / 72.0).round() as u32 } else { 0 };
        (mm(self.width), mm(self.height))
    }

    /// The paper of a region (an ISO 3166 country code, `US`): Letter where it's used, A4
    /// elsewhere.
    pub fn of_region(region: &str) -> Paper {
        let r = region.trim().to_ascii_uppercase();
        if LETTER_REGIONS.contains(&r.as_str()) { Paper::LETTER } else { Paper::A4 }
    }

    /// The region of a locale (`en_US.UTF-8`, `en-US`, `fr_CA`), when it names one (`es-419`,
    /// `C.UTF-8` don't).
    pub fn region_of_locale(locale: &str) -> Option<String> {
        let base = locale.split(['.', '@']).next().unwrap_or_default();
        base.split(['_', '-']).skip(1).take(4).find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic())).map(|p| p.to_ascii_uppercase())
    }

    /// Its size, kept to what a page can be (a hostile or broken one is A4).
    pub(crate) fn checked(self) -> Paper {
        let ok = |v: f32| v.is_finite() && (144.0..=5000.0).contains(&v);
        if ok(self.width) && ok(self.height) { self } else { Paper::A4 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papers_by_name_and_by_region() {
        for (name, paper) in [
            ("a4", Paper::A4),
            ("A4\n", Paper::A4),
            ("letter", Paper::LETTER),
            ("iso_a4_210x297mm", Paper::A4),
            ("na_letter_8.5x11in", Paper::LETTER),
            ("na-letter", Paper::LETTER),
            ("iso-a4", Paper::A4),
            ("na_legal_8.5x14in", Paper::LEGAL),
        ] {
            assert_eq!(Paper::named(name), Some(paper), "{name}");
        }
        assert_eq!(Paper::named("a2"), None);
        assert_eq!(Paper::named(""), None);
        assert_eq!(Paper::named("iso_b5_176x250mm"), None, "another B5");
        // Every paper to choose from is told by each of its names, and tells them.
        for (code, paper, pwg) in Paper::SIZES {
            assert_eq!(Paper::named(code), Some(paper));
            assert_eq!(Paper::named(pwg), Some(paper), "{pwg}");
            assert_eq!((paper.code(), paper.pwg()), (Some(code), Some(pwg)));
            assert_eq!(paper.checked(), paper);
        }
        assert_eq!(Paper::A4.tenths_of_mm(), (2100, 2970));
        assert_eq!(Paper::LETTER.tenths_of_mm(), (2159, 2794));
        assert_eq!((Paper { width: 595.0, height: 842.0 }.code(), Paper { width: 300.0, height: 300.0 }.code()), (Some("a4"), None));
        for (region, paper) in
            [("US", Paper::LETTER), ("ca", Paper::LETTER), ("MX", Paper::LETTER), ("DE", Paper::A4), ("GB", Paper::A4), ("", Paper::A4)]
        {
            assert_eq!(Paper::of_region(region), paper, "{region}");
        }
        assert_eq!(Paper::region_of_locale("en_US.UTF-8").as_deref(), Some("US"));
        assert_eq!(Paper::region_of_locale("fr-CA").as_deref(), Some("CA"));
        assert_eq!(Paper::region_of_locale("de_DE@euro").as_deref(), Some("DE"));
        assert_eq!(Paper::region_of_locale("es-419"), None);
        assert_eq!(Paper::region_of_locale("C.UTF-8"), None);
        assert_eq!(Paper { width: f32::NAN, height: 10.0 }.checked(), Paper::A4);
        assert_eq!(Paper { width: 612.0, height: 1e9 }.checked(), Paper::A4);
        assert_eq!(Paper::LETTER.checked(), Paper::LETTER);
    }
}
