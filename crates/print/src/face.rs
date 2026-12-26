// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fonts the pages are written in: an embedded TrueType or OpenType font (with its fallbacks)
//! or the standard Helvetica, and what they measure.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// A font as the layout and the writer see it. An embedded one measures what it doesn't have
/// with its `fallbacks`' metrics (the writer's own faces for them draw it).
pub(crate) enum Face<'a> {
    /// `heavy`: a regular font standing in for the bold one there isn't (many desktops' fonts have
    /// every weight in one file): its letters are drawn thicker.
    Embedded {
        data: &'a [u8],
        font: Box<Font<'a>>,
        used: BTreeMap<u16, char>,
        fallbacks: Vec<Font<'a>>,
        heavy: bool,
    },
    Helvetica {
        bold: bool,
    },
    /// The standard font of code: every letter as wide.
    Courier {
        bold: bool,
    },
}

/// What the layout and the writer read from a font file to embed (skrifa, in font units).
pub(crate) struct Font<'a> {
    pub(crate) charmap: skrifa::charmap::Charmap<'a>,
    pub(crate) advances: skrifa::metrics::GlyphMetrics<'a>,
    pub(crate) metrics: skrifa::metrics::Metrics,
    /// Its PostScript outlines (its `CFF ` table), for a font that has those: they're what's
    /// embedded, rather than the file.
    pub(crate) postscript: Option<&'a [u8]>,
}

impl<'a> Font<'a> {
    /// The glyph drawing `c` (0, the missing glyph, when the font has none: TrueType ids fit 16 bits).
    pub(crate) fn glyph(&self, c: char) -> u16 {
        self.charmap.map(c).and_then(|g| u16::try_from(g.to_u32()).ok()).unwrap_or(0)
    }

    /// How far a glyph moves the pen, in font units.
    pub(crate) fn advance(&self, gid: u16) -> f32 {
        self.advances.advance_width(skrifa::GlyphId::new(u32::from(gid))).unwrap_or(0.0)
    }

    pub(crate) fn units_per_em(&self) -> f32 {
        f32::from(self.metrics.units_per_em.max(1))
    }

    pub(crate) fn parse(data: &'a [u8]) -> Option<Font<'a>> {
        use skrifa::MetadataProvider as _;
        use skrifa::raw::TableProvider as _;
        // One font to a file: a PDF can't have a collection of them.
        let face = skrifa::FontRef::new(data).ok()?;
        let postscript = match face.glyf() {
            Ok(_) => None,
            // GNOME's and Red Hat's own fonts have PostScript outlines: refused, everything printed
            // in Helvetica, without the letters that lacks. One whose glyphs go by numbers of its
            // own (large Asian fonts) or that varies (`CFF2`) can't be written as these are.
            Err(_) => {
                let outlines = face.table_data(skrifa::raw::types::Tag::new(b"CFF "))?.as_bytes();
                if skrifa::raw::ps::cff::CffFontRef::new_cff(outlines, 0, None).ok()?.is_cid() {
                    return None;
                }
                Some(outlines)
            }
        };
        let (size, at) = (skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
        Some(Font { charmap: face.charmap(), advances: face.glyph_metrics(size, at), metrics: face.metrics(size, at), postscript })
    }

    /// Width of `c` in thousandths of the font size.
    pub(crate) fn width(&self, c: char) -> f32 {
        self.advance(self.glyph(c)) * 1000.0 / self.units_per_em()
    }
}

impl<'a> Face<'a> {
    pub(crate) fn parse(data: &'a [u8]) -> Option<Face<'a>> {
        Some(Face::Embedded { data, font: Box::new(Font::parse(data)?), used: BTreeMap::new(), fallbacks: Vec::new(), heavy: false })
    }

    /// Standing in for a bold font: its letters thicker.
    pub(crate) fn thicker(mut self) -> Face<'a> {
        if let Face::Embedded { heavy, .. } = &mut self {
            *heavy = true;
        }
        self
    }

    /// Whether the pages drew something with it (always, for a standard font: it takes nothing).
    pub(crate) fn is_used(&self) -> bool {
        !matches!(self, Face::Embedded { used, .. } if used.is_empty())
    }

    pub(crate) fn is_heavy(&self) -> bool {
        matches!(self, Face::Embedded { heavy: true, .. })
    }

    /// Measuring what it lacks with these fonts' metrics (ones that can't be embedded left out).
    pub(crate) fn with_fallbacks(mut self, list: &[&'a [u8]]) -> Face<'a> {
        if let Face::Embedded { fallbacks, .. } = &mut self {
            *fallbacks = list.iter().filter_map(|d| Font::parse(d)).collect();
        }
        self
    }

    /// Which font draws `c`: 0 this one, `k` its `k`th fallback (one it hasn't and none has: this
    /// one, its missing glyph).
    pub(crate) fn drawn_by(&self, c: char) -> usize {
        match self {
            Face::Embedded { font, fallbacks, .. } if font.glyph(c) == 0 => fallbacks.iter().position(|f| f.glyph(c) != 0).map_or(0, |k| k + 1),
            _ => 0,
        }
    }

    /// Whether it (or one of its fallbacks) draws `c`.
    pub(crate) fn has(&self, c: char) -> bool {
        match self {
            Face::Embedded { font, fallbacks, .. } => font.glyph(c) != 0 || fallbacks.iter().any(|f| f.glyph(c) != 0),
            Face::Helvetica { .. } | Face::Courier { .. } => c == '?' || win_ansi(c) != b'?',
        }
    }

    /// Width of a character in thousandths of the font size (nothing for one drawn as nothing).
    pub(crate) fn width(&self, c: char) -> f32 {
        if ignorable(c) {
            return 0.0;
        }
        match self {
            Face::Embedded { font, fallbacks, .. } => match self.drawn_by(c) {
                0 => font.width(c),
                k => fallbacks.get(k - 1).map_or(0.0, |f| f.width(c)),
            },
            Face::Helvetica { bold } => helvetica_width(c, *bold),
            Face::Courier { .. } => 600.0,
        }
    }

    /// `s` in pieces by the font that draws them ([`Face::drawn_by`]), in order, what's drawn as
    /// nothing left out.
    pub(crate) fn pieces(&self, s: &str) -> Vec<(usize, String)> {
        let mut out: Vec<(usize, String)> = Vec::new();
        for c in s.chars().filter(|c| !ignorable(*c)) {
            let k = self.drawn_by(c);
            match out.last_mut() {
                Some((last, piece)) if *last == k => piece.push(c),
                _ => out.push((k, c.to_string())),
            }
        }
        out
    }

    pub(crate) fn text_width(&self, s: &str, size: f32) -> f32 {
        s.chars().map(|c| self.width(c)).sum::<f32>() * size / 1000.0
    }

    /// The bytes of a PDF string drawing `s` with this font.
    pub(crate) fn encode(&mut self, s: &str) -> String {
        match self {
            Face::Embedded { font, used, .. } => {
                let mut hex = String::with_capacity(s.len() * 4 + 2);
                hex.push('<');
                for c in s.chars().filter(|c| !ignorable(*c)) {
                    let gid = font.glyph(c);
                    used.entry(gid).or_insert(c);
                    let _ = write!(hex, "{gid:04X}");
                }
                hex.push('>');
                hex
            }
            Face::Helvetica { .. } | Face::Courier { .. } => {
                let mut lit = String::from("(");
                for c in s.chars().filter(|c| !ignorable(*c)) {
                    match win_ansi(c) {
                        b'(' | b')' | b'\\' => {
                            lit.push('\\');
                            lit.push(char::from(win_ansi(c)));
                        }
                        b if b >= 0x80 => {
                            let _ = write!(lit, "\\{b:03o}");
                        }
                        b => lit.push(char::from(b)),
                    }
                }
                lit.push(')');
                lit
            }
        }
    }
}

/// A character that's drawn as nothing and takes no room (Unicode's default ignorables: joiners,
/// direction marks, variation selectors, the soft hyphen…). Newsletters pad the line their list
/// shows with them; a font without them drew each as an empty box (upstream issue #291).
pub(crate) fn ignorable(c: char) -> bool {
    matches!(
        u32::from(c),
        0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F
            | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFF8 | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF
    )
}

/// Windows-1252 code of a character (`?` when it has none).
pub(crate) fn win_ansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '\u{A0}'..='\u{FF}' => u8::try_from(u32::from(c)).unwrap_or(b'?'),
        '€' => 0x80,
        '‚' => 0x82,
        '„' => 0x84,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '™' => 0x99,
        _ => b'?',
    }
}

/// Helvetica's widths (the standard metrics of the PDF base fonts) for printable ASCII; other
/// characters get the width of `n`.
pub(crate) fn helvetica_width(c: char, bold: bool) -> f32 {
    const REGULAR: [u16; 95] = [
        278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278,
        584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944,
        667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
        278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
    ];
    const BOLD: [u16; 95] = [
        278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333,
        584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944,
        667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556,
        333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
    ];
    let table = if bold { &BOLD } else { &REGULAR };
    let i = (c as usize).wrapping_sub(32);
    f32::from(table.get(i).copied().unwrap_or(556))
}
