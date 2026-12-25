// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The PDF file: the pages' drawing operators, the fonts' objects (each embedded font as a CID
//! font with identity encoding and a Unicode map, so the text can be searched and copied), the
//! cross-reference table.

use std::fmt::Write as _;

use std::sync::Arc;

use crate::Fonts;
use crate::face::{Face, Font};
use crate::layout::Op;
use crate::picture::Image;

pub(crate) fn compress(data: &[u8]) -> Vec<u8> {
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
pub(crate) fn faces(fonts: Option<Fonts<'_>>) -> (Vec<Face<'_>>, Vec<Face<'_>>) {
    match fonts.and_then(|f| Face::parse(f.regular).map(|r| (r, f))) {
        Some((regular, f)) => {
            // Measured with the fallbacks the writer has, in the same order.
            let usable: Vec<&[u8]> = f.fallbacks.iter().copied().filter(|d| Font::parse(d).is_some()).collect();
            let extra: Vec<Face<'_>> = usable.iter().filter_map(|d| Face::parse(d)).collect();
            // Without a bold font, the regular one drawn thicker: Helvetica hasn't its letters.
            let bold = f.bold.and_then(Face::parse).or_else(|| Face::parse(f.regular).map(Face::thicker));
            let bold = bold.map_or(Face::Helvetica { bold: true }, |b| b.with_fallbacks(&usable));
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

/// `r g b` of a colour, as the operators take it.
fn rgb(c: [u8; 3]) -> String {
    let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
    format!("{r:.3} {g:.3} {b:.3}")
}

/// The pictures the pages draw, each once: the number of a picture's object, and its name there
/// (`/Im1`).
struct Pictures(Vec<(Image, usize)>);

impl Pictures {
    /// Which it is (from 1), as the pages name it.
    fn name(&self, image: &Image) -> Option<usize> {
        self.0.iter().position(|(i, _)| Arc::ptr_eq(&i.packed, &image.packed)).map(|k| k + 1)
    }
}

/// A page's content stream: its operators in order.
fn content(page: &[Op], faces: &mut [Face<'_>], fallbacks: &mut [Face<'_>], pictures: &Pictures) -> String {
    let mut c = String::new();
    for op in page {
        match op {
            Op::Fill { x, y, w, h, color } => {
                let _ = writeln!(c, "{} rg {x:.2} {y:.2} {w:.2} {h:.2} re f", rgb(*color));
            }
            Op::Line { x1, y1, x2, y2, width, color } => {
                let _ = writeln!(c, "{} RG {width:.2} w {x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S", rgb(*color));
            }
            Op::Picture { image, x, y, w, h, turned } => {
                let Some(n) = pictures.name(image) else { continue };
                // The unit square made the rectangle; a quarter turned, its left side goes down.
                let _ = if *turned {
                    writeln!(c, "q 0 {h:.2} {:.2} 0 {:.2} {y:.2} cm /Im{n} Do Q", -w, x + w)
                } else {
                    writeln!(c, "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /Im{n} Do Q")
                };
            }
            Op::Text { font, size, x, y, text, color } => {
                let shown = show_text(faces, fallbacks, *font, *size, text);
                let ink = rgb(color.unwrap_or([0, 0, 0]));
                let _ = if faces.get(*font).is_some_and(Face::is_heavy) {
                    // Filled, and drawn round in the same colour.
                    writeln!(c, "q {ink} RG {:.2} w BT {ink} rg 2 Tr 1 0 0 1 {x:.2} {y:.2} Tm {shown} ET Q", size / 30.0)
                } else {
                    writeln!(c, "BT {ink} rg 1 0 0 1 {x:.2} {y:.2} Tm {shown} ET")
                };
            }
        }
    }
    c
}

/// The PDF of these pages of the document, `w` by `h` points, in the order of `list` (`None` a
/// blank one), titled `title` in its information.
pub(crate) fn write(
    title: &str,
    pages: &[Vec<Op>],
    list: &[Option<usize>],
    faces: &mut [Face<'_>],
    extra: &mut [Face<'_>],
    (w, h): (f32, f32),
) -> Vec<u8> {
    // Each page written once, however many copies have it.
    let mut wanted: Vec<usize> = list.iter().flatten().copied().collect();
    wanted.sort_unstable();
    wanted.dedup();
    let mut pictures = Pictures(Vec::new());
    for op in wanted.iter().filter_map(|n| pages.get(*n)).flatten() {
        if let Op::Picture { image, .. } = op
            && pictures.name(image).is_none()
        {
            pictures.0.push((image.clone(), 0));
        }
    }
    let contents: Vec<(usize, String)> = wanted.iter().filter_map(|n| pages.get(*n).map(|p| (*n, content(p, faces, extra, &pictures)))).collect();
    // Objects: 1 catalog, 2 pages, 3 info, then fonts, then page + content pairs.
    let mut objects: Vec<Vec<u8>> = Vec::new();
    add(&mut objects, Vec::new()); // catalog, filled in last
    add(&mut objects, Vec::new()); // pages, filled in last
    add(&mut objects, format!("<< /Producer (Quatrelle {}) /Title {} >>", env!("CARGO_PKG_VERSION"), info_string(title)).into_bytes());
    let mut files = Vec::new();
    let mut fonts_dict: String = faces
        .iter()
        .enumerate()
        .map(|(i, f)| format!("/F{} {} 0 R", i + 1, font_objects(f, i, &mut objects, &mut files)))
        .collect::<Vec<_>>()
        .join(" ");
    // A fallback only when the text drew a character with it (each is the whole font file).
    for (k, f) in extra.iter().enumerate().filter(|(_, f)| matches!(f, Face::Embedded { used, .. } if !used.is_empty())) {
        let _ = write!(fonts_dict, " /F{} {} 0 R", k + 3, font_objects(f, k + 2, &mut objects, &mut files));
    }
    for (image, at) in &mut pictures.0 {
        *at = picture_object(image, &mut objects);
    }
    let xobjects: String = pictures.0.iter().enumerate().map(|(k, (_, at))| format!("/Im{} {at} 0 R ", k + 1)).collect();
    let xobjects = if xobjects.is_empty() { String::new() } else { format!(" /XObject << {xobjects}>>") };
    let mut written: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for (n, c) in &contents {
        let packed = compress(c.as_bytes());
        let mut s = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", packed.len()).into_bytes();
        s.extend_from_slice(&packed);
        s.extend_from_slice(b"\nendstream");
        written.insert(*n, add(&mut objects, s));
    }
    let mut kids = Vec::new();
    for n in list {
        let drawn = n.and_then(|n| written.get(&n)).map(|at| format!(" /Contents {at} 0 R")).unwrap_or_default();
        let page =
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /Font << {fonts_dict} >>{xobjects} >>{drawn} >>");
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
    out
}

/// `body` as the next object; its number.
fn add(objects: &mut Vec<Vec<u8>>, body: Vec<u8>) -> usize {
    objects.push(body);
    objects.len()
}

/// A picture's object; its number.
fn picture_object(image: &Image, objects: &mut Vec<Vec<u8>>) -> usize {
    let space = if image.grey { "/DeviceGray" } else { "/DeviceRGB" };
    let mut s = format!(
        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {space} /BitsPerComponent 8 /Interpolate true /Length {} /Filter /FlateDecode >>\nstream\n",
        image.width,
        image.height,
        image.packed.len()
    )
    .into_bytes();
    s.extend_from_slice(&image.packed);
    s.extend_from_slice(b"\nendstream");
    add(objects, s)
}

/// The objects of font `i` (`QuatrelleFont{i}`): Helvetica's dictionary, or an embedded font's
/// file, descriptor, CID font, Unicode map and Type 0 font. The number of the one the pages name.
/// `files` has those written already (where they are in memory, and their object): one font
/// standing in for another is in the document once.
fn font_objects(f: &Face<'_>, i: usize, objects: &mut Vec<Vec<u8>>, files: &mut Vec<(*const u8, usize)>) -> usize {
    let (data, font, used) = match f {
        Face::Helvetica { bold } => {
            let name = if *bold { "Helvetica-Bold" } else { "Helvetica" };
            return add(objects, format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes());
        }
        Face::Embedded { data, font, used, .. } => (data, font, used),
    };
    let upem = font.units_per_em();
    let scale = |v: f32| (v * 1000.0 / upem).round() as i32;
    // TrueType outlines go as the whole file, PostScript ones as their table alone.
    let (outlines, kind) = font.postscript.map_or((*data, String::new()), |cff| (cff, " /Subtype /CIDFontType0C".to_string()));
    let file_ref = match files.iter().find(|(at, _)| *at == outlines.as_ptr()) {
        Some((_, written)) => *written,
        None => {
            let file = compress(outlines);
            let mut stream = format!("<< /Length {} /Length1 {}{kind} /Filter /FlateDecode >>\nstream\n", file.len(), outlines.len()).into_bytes();
            stream.extend_from_slice(&file);
            stream.extend_from_slice(b"\nendstream");
            let at = add(objects, stream);
            files.push((outlines.as_ptr(), at));
            at
        }
    };
    let postscript = font.postscript.is_some();
    let file_key = if postscript { "FontFile3" } else { "FontFile2" };
    let m = &font.metrics;
    let bbox = m.bounds.unwrap_or(skrifa::metrics::BoundingBox { x_min: 0.0, y_min: 0.0, x_max: 0.0, y_max: 0.0 });
    let descriptor = format!(
        "<< /Type /FontDescriptor /FontName /QuatrelleFont{i} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV {} /{file_key} {file_ref} 0 R >>",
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
    let (cid_kind, map) = if postscript { ("CIDFontType0", "") } else { ("CIDFontType2", " /CIDToGIDMap /Identity") };
    let cid = format!(
        "<< /Type /Font /Subtype /{cid_kind} /BaseFont /QuatrelleFont{i} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_ref} 0 R /DW 1000 /W {w}{map} >>"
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
