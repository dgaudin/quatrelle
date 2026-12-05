// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message on paper: laid out on A4 pages and written as a PDF (ISO 32000).
//!
//! The installed system font is embedded when the app has one (a TrueType font, as a CID font
//! with identity encoding and a Unicode map, so the text can be searched and copied); without
//! one the standard Helvetica is used and characters outside Windows-1252 print as `?`. Pages
//! carry the subject, the header, the text and page numbers. Pure Rust, no I/O: the caller
//! writes the bytes.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// What goes on the pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doc {
    /// Printed large at the top (the subject).
    pub title: String,
    /// `From`, `To`, `Date`… lines under it.
    pub header: Vec<(String, String)>,
    /// The text.
    pub body: String,
    /// Said at the end of a text too long for the pages, in the window's language (English when
    /// empty).
    pub cut: String,
}

/// Font files to embed (TrueType or OpenType with TrueType outlines).
#[derive(Clone, Copy, Debug, Default)]
pub struct Fonts<'a> {
    pub regular: &'a [u8],
    pub bold: Option<&'a [u8]>,
    /// Fonts for what the regular and bold ones don't have (symbols, emoji, other scripts), the
    /// first that has a character drawing it, as on screen (upstream issue #291: they printed as
    /// empty boxes). Each is embedded only when a character of the document needs it.
    pub fallbacks: &'a [&'a [u8]],
}

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN: f32 = 56.0;
/// Most pages written (a very long message is cut, with a note).
const MAX_PAGES: usize = 500;

/// A font as the layout and the writer see it. An embedded one measures what it doesn't have
/// with its `fallbacks`' metrics (the writer's own faces for them draw it).
enum Face<'a> {
    Embedded { data: &'a [u8], font: Box<Font<'a>>, used: BTreeMap<u16, char>, fallbacks: Vec<Font<'a>> },
    Helvetica { bold: bool },
}

/// What the layout and the writer read from a font file to embed (skrifa, in font units).
struct Font<'a> {
    charmap: skrifa::charmap::Charmap<'a>,
    advances: skrifa::metrics::GlyphMetrics<'a>,
    metrics: skrifa::metrics::Metrics,
}

impl<'a> Font<'a> {
    /// The glyph drawing `c` (0, the missing glyph, when the font has none: TrueType ids fit 16 bits).
    fn glyph(&self, c: char) -> u16 {
        self.charmap.map(c).and_then(|g| u16::try_from(g.to_u32()).ok()).unwrap_or(0)
    }

    /// How far a glyph moves the pen, in font units.
    fn advance(&self, gid: u16) -> f32 {
        self.advances.advance_width(skrifa::GlyphId::new(u32::from(gid))).unwrap_or(0.0)
    }

    fn units_per_em(&self) -> f32 {
        f32::from(self.metrics.units_per_em.max(1))
    }

    fn parse(data: &'a [u8]) -> Option<Font<'a>> {
        use skrifa::MetadataProvider as _;
        use skrifa::raw::TableProvider as _;
        let face = skrifa::FontRef::from_index(data, 0).ok()?;
        // CFF outlines can't go in a FontFile2 stream.
        if face.glyf().is_err() {
            return None;
        }
        let (size, at) = (skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
        Some(Font { charmap: face.charmap(), advances: face.glyph_metrics(size, at), metrics: face.metrics(size, at) })
    }

    /// Width of `c` in thousandths of the font size.
    fn width(&self, c: char) -> f32 {
        self.advance(self.glyph(c)) * 1000.0 / self.units_per_em()
    }
}

impl<'a> Face<'a> {
    fn parse(data: &'a [u8]) -> Option<Face<'a>> {
        Some(Face::Embedded { data, font: Box::new(Font::parse(data)?), used: BTreeMap::new(), fallbacks: Vec::new() })
    }

    /// Measuring what it lacks with these fonts' metrics (ones that can't be embedded left out).
    fn with_fallbacks(mut self, list: &[&'a [u8]]) -> Face<'a> {
        if let Face::Embedded { fallbacks, .. } = &mut self {
            *fallbacks = list.iter().filter_map(|d| Font::parse(d)).collect();
        }
        self
    }

    /// Which font draws `c`: 0 this one, `k` its `k`th fallback (one it hasn't and none has: this
    /// one, its missing glyph).
    fn drawn_by(&self, c: char) -> usize {
        match self {
            Face::Embedded { font, fallbacks, .. } if font.glyph(c) == 0 => fallbacks.iter().position(|f| f.glyph(c) != 0).map_or(0, |k| k + 1),
            _ => 0,
        }
    }

    /// Width of a character in thousandths of the font size (nothing for one drawn as nothing).
    fn width(&self, c: char) -> f32 {
        if ignorable(c) {
            return 0.0;
        }
        match self {
            Face::Embedded { font, fallbacks, .. } => match self.drawn_by(c) {
                0 => font.width(c),
                k => fallbacks.get(k - 1).map_or(0.0, |f| f.width(c)),
            },
            Face::Helvetica { bold } => helvetica_width(c, *bold),
        }
    }

    /// `s` in pieces by the font that draws them ([`Face::drawn_by`]), in order, what's drawn as
    /// nothing left out.
    fn pieces(&self, s: &str) -> Vec<(usize, String)> {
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

    fn text_width(&self, s: &str, size: f32) -> f32 {
        s.chars().map(|c| self.width(c)).sum::<f32>() * size / 1000.0
    }

    /// The bytes of a PDF string drawing `s` with this font.
    fn encode(&mut self, s: &str) -> String {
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
            Face::Helvetica { .. } => {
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
fn ignorable(c: char) -> bool {
    matches!(
        u32::from(c),
        0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F
            | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFF8 | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF
    )
}

/// Windows-1252 code of a character (`?` when it has none).
fn win_ansi(c: char) -> u8 {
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
fn helvetica_width(c: char, bold: bool) -> f32 {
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

/// A line of text to place: font (0 regular, 1 bold), size, position.
struct Placed {
    font: usize,
    size: f32,
    x: f32,
    y: f32,
    text: String,
}

/// Split `text` into lines no wider than `width` (words, then characters for long words).
fn wrap(face: &Face<'_>, text: &str, size: f32, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.replace("\r\n", "\n").split('\n') {
        let para = para.replace('\t', "    ");
        let mut line = String::new();
        // Keep leading spaces (quoting, indentation).
        let lead: String = para.chars().take_while(|c| *c == ' ').collect();
        let words: Vec<&str> = para.split(' ').filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            out.push(String::new());
            continue;
        }
        line.push_str(&lead);
        for w in words {
            let candidate = if line.trim().is_empty() { format!("{line}{w}") } else { format!("{line} {w}") };
            if face.text_width(&candidate, size) <= width {
                line = candidate;
                continue;
            }
            if !line.trim().is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // A word wider than the line is cut by characters.
            let mut piece = String::new();
            for c in w.chars() {
                piece.push(c);
                if face.text_width(&piece, size) > width && piece.chars().count() > 1 {
                    let last = piece.pop().unwrap_or(' ');
                    out.push(std::mem::take(&mut piece));
                    piece.push(last);
                }
            }
            line = piece;
        }
        out.push(line);
    }
    out
}

fn compress(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

/// PDF text-string literal of `s` (for the document info), escaped; non-ASCII as `?`.
fn info_string(s: &str) -> String {
    let mut out = String::from("(");
    for c in s.chars().take(200) {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

/// The regular and bold fonts: the ones given when they can be embedded, else Helvetica; and
/// the fallbacks the writer draws with (`/F3` on), with an embedded regular font only.
fn faces(fonts: Option<Fonts<'_>>) -> (Vec<Face<'_>>, Vec<Face<'_>>) {
    match fonts.and_then(|f| Face::parse(f.regular).map(|r| (r, f))) {
        Some((regular, f)) => {
            // Measured with the fallbacks the writer has, in the same order.
            let usable: Vec<&[u8]> = f.fallbacks.iter().copied().filter(|d| Font::parse(d).is_some()).collect();
            let extra: Vec<Face<'_>> = usable.iter().filter_map(|d| Face::parse(d)).collect();
            let bold = f.bold.and_then(Face::parse).map_or(Face::Helvetica { bold: true }, |b| b.with_fallbacks(&usable));
            (vec![regular.with_fallbacks(&usable), bold], extra)
        }
        None => (vec![Face::Helvetica { bold: false }, Face::Helvetica { bold: true }], Vec::new()),
    }
}

/// The operators drawing `text` in `faces[font]` at `size`, from where the text matrix is: each
/// piece another font draws ([`Face::pieces`]) goes on from where the one before ended, in that
/// font (`/F1` regular, `/F2` bold, `/F3` on the fallbacks).
fn show_text(faces: &mut [Face<'_>], fallbacks: &mut [Face<'_>], font: usize, size: f32, text: &str) -> String {
    let mut c = String::new();
    let pieces = faces.get(font).map(|f| f.pieces(text)).unwrap_or_default();
    let mut current = font + 1;
    let _ = write!(c, "/F{current} {size:.1} Tf");
    for (k, piece) in pieces {
        let (f, enc) = match k {
            0 => (font + 1, faces.get_mut(font).map(|f| f.encode(&piece)).unwrap_or_default()),
            k => (k + 2, fallbacks.get_mut(k - 1).map(|f| f.encode(&piece)).unwrap_or_default()),
        };
        if f != current {
            let _ = write!(c, " /F{f} {size:.1} Tf");
            current = f;
        }
        let _ = write!(c, " {enc} Tj");
    }
    c
}

/// The document as PDF bytes.
pub fn pdf(doc: &Doc, fonts: Option<Fonts<'_>>) -> Result<Vec<u8>, String> {
    let (mut faces, mut extra) = faces(fonts);
    let width = PAGE_W - 2.0 * MARGIN;

    // Lay out.
    let mut pages: Vec<Vec<Placed>> = vec![Vec::new()];
    let mut y = PAGE_H - MARGIN;
    let mut truncated = false;
    let place = |pages: &mut Vec<Vec<Placed>>, y: &mut f32, font: usize, size: f32, lead: f32, x: f32, text: String| -> bool {
        if *y - lead < MARGIN + 20.0 {
            if pages.len() >= MAX_PAGES {
                return false;
            }
            pages.push(Vec::new());
            *y = PAGE_H - MARGIN;
        }
        *y -= lead;
        if let Some(p) = pages.last_mut() {
            p.push(Placed { font, size, x, y: *y, text });
        }
        true
    };
    let title = if doc.title.trim().is_empty() { "(no subject)".to_string() } else { doc.title.clone() };
    for line in wrap(&faces[1], &title, 16.0, width) {
        place(&mut pages, &mut y, 1, 16.0, 21.0, MARGIN, line);
    }
    y -= 6.0;
    let label_w = doc.header.iter().map(|(k, _)| faces[1].text_width(&format!("{k}:"), 9.5)).fold(0.0f32, f32::max) + 6.0;
    for (k, v) in &doc.header {
        let lines = wrap(&faces[0], v, 9.5, width - label_w);
        for (i, line) in lines.into_iter().enumerate() {
            if i == 0 {
                let ok = place(&mut pages, &mut y, 1, 9.5, 13.0, MARGIN, format!("{k}:"));
                if ok && let Some(p) = pages.last_mut() {
                    p.push(Placed { font: 0, size: 9.5, x: MARGIN + label_w, y, text: line });
                }
            } else {
                place(&mut pages, &mut y, 0, 9.5, 13.0, MARGIN + label_w, line);
            }
        }
    }
    y -= 8.0;
    let rule_page = pages.len() - 1;
    let rule_y = y;
    y -= 6.0;
    for line in wrap(&faces[0], &doc.body, 11.0, width) {
        // On the last page there can be, room is kept for the words saying the rest was left out.
        let last_room = pages.len() >= MAX_PAGES && y - 14.5 - 18.0 < MARGIN + 20.0;
        if last_room || !place(&mut pages, &mut y, 0, 11.0, 14.5, MARGIN, line) {
            truncated = true;
            break;
        }
    }
    if truncated {
        let cut = if doc.cut.trim().is_empty() { "(The rest of the message didn't fit in this document.)" } else { doc.cut.as_str() };
        place(&mut pages, &mut y, 1, 11.0, 18.0, MARGIN, cut.to_string());
    }

    // Content streams.
    let n = pages.len();
    let mut contents: Vec<String> = Vec::with_capacity(n);
    for (i, page) in pages.iter().enumerate() {
        let mut c = String::new();
        if i == rule_page {
            let _ = writeln!(c, "0.75 G 0.6 w {MARGIN:.2} {rule_y:.2} m {:.2} {rule_y:.2} l S 0 G", PAGE_W - MARGIN);
        }
        c.push_str("BT\n");
        for p in page {
            let shown = show_text(&mut faces, &mut extra, p.font, p.size, &p.text);
            let _ = writeln!(c, "1 0 0 1 {:.2} {:.2} Tm {shown}", p.x, p.y);
        }
        let footer = format!("{} / {n}", i + 1);
        let fw = faces[0].text_width(&footer, 8.0);
        let shown = show_text(&mut faces, &mut extra, 0, 8.0, &footer);
        let _ = writeln!(c, "0.45 g 1 0 0 1 {:.2} {:.2} Tm {shown} 0 g", (PAGE_W - fw) / 2.0, MARGIN / 2.0);
        c.push_str("ET\n");
        contents.push(c);
    }

    // Objects: 1 catalog, 2 pages, 3 info, then fonts, then page + content pairs.
    let mut objects: Vec<Vec<u8>> = Vec::new();
    add(&mut objects, Vec::new()); // catalog, filled in last
    add(&mut objects, Vec::new()); // pages, filled in last
    add(&mut objects, format!("<< /Producer (Quatrelle {}) /Title {} >>", env!("CARGO_PKG_VERSION"), info_string(&title)).into_bytes());
    let mut fonts_dict: String =
        faces.iter().enumerate().map(|(i, f)| format!("/F{} {} 0 R", i + 1, font_objects(f, i, &mut objects))).collect::<Vec<_>>().join(" ");
    // A fallback only when the text drew a character with it (each is the whole font file).
    for (k, f) in extra.iter().enumerate().filter(|(_, f)| matches!(f, Face::Embedded { used, .. } if !used.is_empty())) {
        let _ = write!(fonts_dict, " /F{} {} 0 R", k + 3, font_objects(f, k + 2, &mut objects));
    }
    let mut kids = Vec::new();
    for c in &contents {
        let packed = compress(c.as_bytes());
        let mut s = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", packed.len()).into_bytes();
        s.extend_from_slice(&packed);
        s.extend_from_slice(b"\nendstream");
        let content_ref = add(&mut objects, s);
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W:.2} {PAGE_H:.2}] /Resources << /Font << {fonts_dict} >> >> /Contents {content_ref} 0 R >>"
        );
        kids.push(add(&mut objects, page.into_bytes()));
    }
    if let Some(o) = objects.get_mut(0) {
        *o = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    }
    if let Some(o) = objects.get_mut(1) {
        let k: String = kids.iter().map(|r| format!("{r} 0 R")).collect::<Vec<_>>().join(" ");
        *o = format!("<< /Type /Pages /Kids [{k}] /Count {} >>", kids.len()).into_bytes();
    }

    // The file: header, objects, cross-reference table, trailer.
    let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    Ok(out)
}

/// What a PDF's pages draw, as written: each compressed stream inflated (one too large left
/// out), one after the other. For tests, which print without fonts so the text reads as it is
/// (Helvetica's `(From:) Tj`).
pub fn text_of(pdf: &[u8]) -> String {
    let mut out = String::new();
    let mut rest = pdf;
    // A stream begins after its dictionary (`>>`, then a line end); `endstream` isn't one.
    while let Some(found) = rest.windows(10).position(|w| w == b">>\nstream\n") {
        let at = found + 3;
        let head = String::from_utf8_lossy(rest.get(at.saturating_sub(80)..at).unwrap_or_default()).into_owned();
        let len: usize = head.rsplit("/Length ").next().and_then(|l| l.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).unwrap_or(0);
        let body = rest.get(at + 7..at.saturating_add(7).saturating_add(len)).unwrap_or_default();
        if let Ok(text) = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(body, 16 << 20) {
            out.push_str(&String::from_utf8_lossy(&text));
            out.push('\n');
        }
        rest = rest.get(at.saturating_add(7).saturating_add(len)..).unwrap_or_default();
    }
    out
}

/// `body` as the next object; its number.
fn add(objects: &mut Vec<Vec<u8>>, body: Vec<u8>) -> usize {
    objects.push(body);
    objects.len()
}

/// The objects of font `i` (`QuatrelleFont{i}`): Helvetica's dictionary, or an embedded font's
/// file, descriptor, CID font, Unicode map and Type 0 font. The number of the one the pages name.
fn font_objects(f: &Face<'_>, i: usize, objects: &mut Vec<Vec<u8>>) -> usize {
    let (data, font, used) = match f {
        Face::Helvetica { bold } => {
            let name = if *bold { "Helvetica-Bold" } else { "Helvetica" };
            return add(objects, format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes());
        }
        Face::Embedded { data, font, used, .. } => (data, font, used),
    };
    let upem = font.units_per_em();
    let scale = |v: f32| (v * 1000.0 / upem).round() as i32;
    let file = compress(data);
    let mut stream = format!("<< /Length {} /Length1 {} /Filter /FlateDecode >>\nstream\n", file.len(), data.len()).into_bytes();
    stream.extend_from_slice(&file);
    stream.extend_from_slice(b"\nendstream");
    let file_ref = add(objects, stream);
    let m = &font.metrics;
    let bbox = m.bounds.unwrap_or(skrifa::metrics::BoundingBox { x_min: 0.0, y_min: 0.0, x_max: 0.0, y_max: 0.0 });
    let descriptor = format!(
        "<< /Type /FontDescriptor /FontName /QuatrelleFont{i} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {file_ref} 0 R >>",
        scale(bbox.x_min),
        scale(bbox.y_min),
        scale(bbox.x_max),
        scale(bbox.y_max),
        scale(m.ascent),
        scale(m.descent),
        scale(m.cap_height.unwrap_or(m.ascent)),
        if i == 1 { 140 } else { 80 }
    );
    let desc_ref = add(objects, descriptor.into_bytes());
    let mut w = String::from("[");
    for gid in used.keys() {
        let _ = write!(w, " {gid} [{}]", scale(font.advance(*gid)));
    }
    w.push_str(" ]");
    let cid = format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /QuatrelleFont{i} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_ref} 0 R /DW 1000 /W {w} /CIDToGIDMap /Identity >>"
    );
    let cid_ref = add(objects, cid.into_bytes());
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /Adobe-Identity-UCS def /CMapType 2 def 1 begincodespacerange <0000> <FFFF> endcodespacerange\n",
    );
    let pairs: Vec<(&u16, &char)> = used.iter().collect();
    for chunk in pairs.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for (gid, c) in chunk {
            let mut units = [0u16; 2];
            let hex: String = c.encode_utf16(&mut units).iter().map(|u| format!("{u:04X}")).collect();
            let _ = writeln!(cmap, "<{gid:04X}> <{hex}>");
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap CMapName currentdict /CMap defineresource pop end end");
    let packed = compress(cmap.as_bytes());
    let mut s = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", packed.len()).into_bytes();
    s.extend_from_slice(&packed);
    s.extend_from_slice(b"\nendstream");
    let tu_ref = add(objects, s);
    add(
        objects,
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /QuatrelleFont{i} /Encoding /Identity-H /DescendantFonts [{cid_ref} 0 R] /ToUnicode {tu_ref} 0 R >>")
            .into_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(body: &str) -> Doc {
        Doc {
            title: "Storyboard (v2) review".into(),
            header: vec![("From".into(), "Zoe Park <zoe@studio.example>".into()), ("Date".into(), "Wed 14 Oct 2026 09:30".into())],
            body: body.into(),
            ..Default::default()
        }
    }

    fn system_font() -> Option<Vec<u8>> {
        [
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ]
        .iter()
        .find_map(|p| std::fs::read(p).ok())
    }

    /// Upstream issue #291: what's drawn as nothing (a newsletter's padding of joiners and
    /// marks) prints as nothing, taking no room, in Helvetica and in an embedded font: each was
    /// a box or a `?`.
    #[test]
    fn what_shows_as_nothing_prints_as_nothing() {
        let padded = "A\u{34F}\u{200C}\u{A0}\u{200B}\u{FEFF}B\u{FE0F}";
        let mut helvetica = Face::Helvetica { bold: false };
        assert_eq!(helvetica.encode(padded), "(A\\240B)");
        assert_eq!(helvetica.text_width(padded, 10.0), helvetica.text_width("A\u{A0}B", 10.0));
        let Some(data) = system_font() else { return };
        let face = Face::parse(&data).unwrap();
        assert_eq!(face.pieces(padded), [(0, "A\u{A0}B".to_string())]);
        assert_eq!(face.text_width(padded, 10.0), face.text_width("A\u{A0}B", 10.0));
    }

    /// The words a text too long for the pages ends with are the document's (the window's
    /// language), English when it gives none.
    #[test]
    fn a_text_too_long_ends_with_the_documents_words() {
        let huge = "y\n".repeat(30_000);
        let english = text_of(&pdf(&doc(&huge), None).unwrap());
        assert!(english.contains("(\\(The rest of the message didn't fit in this document.\\)) Tj"), "{}", english.len());
        let own = Doc { cut: "(La suite n'a pas tenu.)".into(), ..doc(&huge) };
        let said = text_of(&pdf(&own, None).unwrap());
        assert!(said.contains("(\\(La suite n'a pas tenu.\\)) Tj") && !said.contains("didn't fit"));
    }

    /// A fallback font is embedded and named on the pages only when a character needs it; one
    /// that isn't a usable font is left out.
    #[test]
    fn a_fallback_is_embedded_only_for_what_needs_it() {
        let Some(data) = system_font() else { return };
        let fallbacks: [&[u8]; 2] = [b"not a font", &data];
        // The regular font can't be embedded (not a font): Helvetica, no fallback.
        let p = pdf(&doc("x"), Some(Fonts { regular: b"junk", fallbacks: &fallbacks, ..Default::default() })).unwrap();
        assert!(!text_of(&p).contains("/F3 "));
        // A regular font, and the same as its fallback: it has every character, none is used.
        let p = pdf(&doc("plain"), Some(Fonts { regular: &data, fallbacks: &fallbacks, ..Default::default() })).unwrap();
        assert!(!text_of(&p).contains("/F3 ") && !String::from_utf8_lossy(&p).contains("/F3 "));
        objects_are_where_the_xref_says(&p);
    }

    /// Every object starts exactly where the cross-reference table says (on the bytes: the
    /// streams are binary).
    fn objects_are_where_the_xref_says(pdf: &[u8]) {
        let find_last = |needle: &[u8]| pdf.windows(needle.len()).rposition(|w| w == needle);
        let sx = find_last(b"startxref\n").unwrap() + 10;
        let tail = String::from_utf8_lossy(&pdf[sx..]);
        let start: usize = tail.lines().next().unwrap().trim().parse().unwrap();
        assert!(pdf[start..].starts_with(b"xref"));
        let table = String::from_utf8_lossy(&pdf[start..sx]).to_string();
        let mut n = 0;
        for (i, line) in table.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", i + 1).as_bytes()), "object {} at {off}", i + 1);
            n += 1;
        }
        assert!(n >= 4);
    }

    #[test]
    fn helvetica_pages() {
        let long = (0..400).map(|i| format!("Line {i}: the quick brown fox jumps over the lazy dog (café, “quotes”)")).collect::<Vec<_>>().join("\n");
        let p = pdf(&doc(&long), None).unwrap();
        assert!(p.starts_with(b"%PDF-1.7"));
        assert!(p.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&p);
        assert!(text.contains("/BaseFont /Helvetica"));
        let count: usize = text.split("/Count ").nth(1).and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse().ok()).unwrap();
        assert!(count >= 8, "{count} pages");
        assert!(text.contains("/Title (Storyboard \\(v2\\) review)"));
        objects_are_where_the_xref_says(&p);
    }

    #[test]
    fn wrapping() {
        let f = Face::Helvetica { bold: false };
        let lines = wrap(&f, "a b c", 11.0, 1000.0);
        assert_eq!(lines, vec!["a b c".to_string()]);
        let lines = wrap(&f, &"word ".repeat(100), 11.0, 200.0);
        assert!(lines.len() > 5 && lines.iter().all(|l| f.text_width(l, 11.0) <= 200.0));
        let lines = wrap(&f, &"x".repeat(500), 11.0, 100.0);
        assert!(lines.len() > 5 && lines.iter().all(|l| f.text_width(l, 11.0) <= 100.0), "long words are cut");
        assert_eq!(wrap(&f, "> quoted\n\n  indented", 11.0, 400.0), vec!["> quoted".to_string(), String::new(), "  indented".to_string()]);
        assert_eq!(win_ansi('é'), 0xE9);
        assert_eq!(win_ansi('€'), 0x80);
        assert_eq!(win_ansi('漢'), b'?');
    }

    #[test]
    fn empty_and_hostile_input() {
        let p = pdf(&Doc::default(), None).unwrap();
        objects_are_where_the_xref_says(&p);
        // Not a font: falls back to Helvetica rather than failing.
        let p = pdf(&doc("x"), Some(Fonts { regular: b"not a font", ..Default::default() })).unwrap();
        assert!(String::from_utf8_lossy(&p).contains("/Helvetica"));
        let huge = "y\n".repeat(200_000);
        let p = pdf(&doc(&huge), None).unwrap();
        assert!(String::from_utf8_lossy(&p).contains(&format!("/Count {MAX_PAGES}")));
    }

    #[test]
    fn embeds_a_system_font_when_there_is_one() {
        let Some(data) = system_font() else { return };
        let p = pdf(&doc("Hello café — ünïcödé"), Some(Fonts { regular: &data, ..Default::default() })).unwrap();
        let text = String::from_utf8_lossy(&p);
        assert!(text.contains("/Subtype /CIDFontType2") && text.contains("/FontFile2") && text.contains("/ToUnicode"));
        assert!(p.len() < data.len(), "the font file is compressed");
        objects_are_where_the_xref_says(&p);
    }
}
