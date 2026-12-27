// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Thumbnails for attachments that aren't pictures: the first page of a PDF (rendered here, in
//! pure Rust) and a frame of a video (from the platform, when it has a way: see
//! [`Services::video_frame`](crate::Services::video_frame)).
//!
//! Attachments are hostile input: a PDF is opened by [`open_pdf`] alone, which bounds what it
//! unpacks to, sizes are capped and the renderer runs behind a panic guard.

use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::font::{FontData, FontQuery, StandardFont};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use quatrelle_engine::mime::pdf::{PdfUse, SafePdf, open_own_pdf, open_pdf};

/// The interface's fonts (regular, bold), shared with the work that draws PDF pages rather than
/// copied for each page.
pub type Fonts = (Option<Arc<Vec<u8>>>, Option<Arc<Vec<u8>>>);

/// A video frame the platform is working on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoFrame {
    /// Still being made: ask again.
    Pending,
    /// An encoded picture (PNG, JPEG…).
    Ready(Vec<u8>),
    /// No frame (no decoder installed, or the file can't be read).
    Unavailable,
}

/// The first page of a PDF, at most `max` pixels on its longer side. Text in fonts the PDF
/// doesn't carry (its "standard" fonts) is drawn with `fonts` (regular, bold), the interface's
/// system fonts, when given.
#[cfg(test)]
pub fn pdf_first_page(data: &[u8], max: u32, fonts: Fonts) -> Option<egui::ColorImage> {
    pdf_page(&Arc::new(data.to_vec()), 0, Fit::Longer(max), u32::MAX, fonts).map(|(img, _)| img)
}

/// How big a page is drawn: its longer side at most this many pixels, or this wide, or this many
/// to an inch of paper.
#[derive(Clone, Copy, Debug)]
pub enum Fit {
    Longer(u32),
    Width(u32),
    Dots(u32),
}

/// Page `n` (from 0) of a PDF, and how many pages it has, for the reading pane's preview; never
/// more than `limit` pixels on a side (the graphics card's largest picture: a till receipt drawn
/// as wide as the pane was taller than that, and egui and the card refuse it).
/// The PDF's bytes are shared with the renderer, not copied for each page.
pub fn pdf_page(data: &Arc<Vec<u8>>, n: usize, fit: Fit, limit: u32, fonts: Fonts) -> Option<(egui::ColorImage, usize)> {
    pdf_page_on_paper(data, n, fit, limit, fonts).map(|(img, count, _)| (img, count))
}

/// A page drawn, how many the PDF has, and the page's width and height on paper, in points.
type OnPaper = (egui::ColorImage, usize, (f32, f32));

/// [`pdf_page`], and the page's size on paper.
pub fn pdf_page_on_paper(data: &Arc<Vec<u8>>, n: usize, fit: Fit, limit: u32, fonts: Fonts) -> Option<OnPaper> {
    // (What it unpacks to is counted first: past what memory holds, no guard helps.)
    page_drawn(|| open_pdf(data, PdfUse::Drawing, &mut || true), n, fit, limit, fonts)
}

/// [`pdf_page`], of a PDF Quatrelle has just made, to be seen before it's printed.
pub fn own_pdf_page(data: &Arc<Vec<u8>>, n: usize, fit: Fit, limit: u32, fonts: Fonts) -> Option<egui::ColorImage> {
    page_drawn(|| open_own_pdf(data), n, fit, limit, fonts).map(|(img, ..)| img)
}

fn page_drawn(open: impl FnOnce() -> Option<SafePdf>, n: usize, fit: Fit, limit: u32, fonts: Fonts) -> Option<OnPaper> {
    let regular: Option<FontData> = fonts.0.map(|f| f as FontData);
    let bold: Option<FontData> = fonts.1.map(|f| f as FontData).or_else(|| regular.clone());
    let interpreter = InterpreterSettings {
        font_resolver: Arc::new(move |q: &FontQuery| {
            let f = if is_bold(q) { bold.clone() } else { regular.clone() };
            f.map(|f| (f, 0))
        }),
        ..Default::default()
    };
    let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let pdf = open()?;
        let count = pdf.page_count();
        let (page, _) = pdf.page(n)?;
        let (w, h) = page.render_dimensions();
        if !(w.is_finite() && h.is_finite()) || w < 1.0 || h < 1.0 {
            return None;
        }
        let scale = match fit {
            Fit::Longer(max) => max as f32 / w.max(h),
            Fit::Width(px) => px as f32 / w,
            Fit::Dots(dots) => dots as f32 / 72.0,
        }
        // At most 4x, no page more than about 16 megapixels, and no side over the limit (a
        // pixel short of it, as rounding may add one).
        .min(4.0)
        .min((16_000_000.0 / (w * h)).sqrt())
        .min((limit.max(2) - 1) as f32 / w.max(h));
        let settings = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let pixmap = hayro::render(page, &RenderCache::new(), &interpreter, &RenderSettings::default(), &settings);
        let size = [usize::from(pixmap.width()), usize::from(pixmap.height())];
        if size[0] == 0 || size[1] == 0 {
            return None;
        }
        let bytes = pixmap.data_as_u8_slice();
        (bytes.len() == size[0] * size[1] * 4).then(|| (egui::ColorImage::from_rgba_premultiplied(size, bytes), count, (w, h)))
    }));
    rendered.ok().flatten()
}

/// Whether a font a PDF asks for is drawn with the bold font: one of the standard fonts' bold
/// faces.
fn is_bold(q: &FontQuery) -> bool {
    use StandardFont::*;
    matches!(q, FontQuery::Standard(HelveticaBold | HelveticaBoldOblique | CourierBold | CourierBoldOblique | TimesBold | TimesBoldItalic))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF (100 x 50 points) with a blue box in it.
    fn tiny_pdf() -> Vec<u8> {
        one_page("0 0 1 rg 10 10 40 30 re f", "<< >>")
    }

    /// A one-page PDF (100 x 50 points) drawn by `content`, with `resources`.
    fn one_page(content: &str, resources: &str) -> Vec<u8> {
        one_page_with(content, resources, &[])
    }

    /// [`one_page`], with the objects `more` after its own (numbered from 5).
    fn one_page_with(content: &str, resources: &str, more: &[String]) -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Resources {resources} /Contents 4 0 R >>"),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        objects.extend_from_slice(more);
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for off in offsets {
            out.extend(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    #[test]
    fn pdf_pages_render_and_junk_does_not() {
        let img = pdf_first_page(&tiny_pdf(), 200, (None, None)).expect("a page");
        assert_eq!(img.size, [200, 100], "the longer side is the asked size");
        assert!(img.pixels.iter().any(|p| p.b() > 200 && p.r() < 60), "the blue box is drawn");
        assert!(img.pixels.iter().any(|p| p.r() > 250 && p.g() > 250), "on a white page");
        for junk in [&b""[..], b"%PDF-1.7\n garbage", b"not a pdf at all", &[0xffu8; 4096]] {
            assert!(pdf_first_page(junk, 200, (None, None)).is_none());
        }
    }

    /// A till receipt (8 cm wide, five metres long) drawn as wide as the pane: no taller than
    /// the graphics card takes (egui's own check panicked on it, the card refused it).
    #[test]
    fn a_long_page_fits_the_card() {
        let receipt = String::from_utf8(tiny_pdf()).unwrap().replace("/MediaBox [0 0 100 50]", "/MediaBox [0 0 227 14173]");
        let (img, pages) = pdf_page(&Arc::new(receipt.into_bytes()), 0, Fit::Width(700), 2048, (None, None)).expect("a page");
        assert_eq!(pages, 1);
        assert!(img.size[0] <= 2048 && img.size[1] <= 2048, "{:?}", img.size);
        assert!(img.size[1] > 2000, "as big as it may be: {:?}", img.size);
    }

    /// PDFs of a few kilobytes whose page unpacks to two gigabytes: not drawn, small or big, nor
    /// printed (all three come here). hayro unpacked them whole; without the memory for it, the app
    /// closed as the message was looked at.
    #[test]
    fn a_pdf_that_unpacks_without_end_isnt_drawn() {
        let bombs: [(&str, &[u8]); 3] = [
            ("twice", include_bytes!("../../../../fuzz/seeds/files_text/bomb_twice.pdf")),
            ("by reference", include_bytes!("../../../../fuzz/seeds/files_text/bomb_by_reference.pdf")),
            ("in letters", include_bytes!("../../../../fuzz/seeds/files_text/bomb_in_letters.pdf")),
        ];
        for (what, pdf) in bombs {
            eprintln!("{what}");
            assert!(pdf_first_page(pdf, 200, (None, None)).is_none(), "{what}");
            assert!(pdf_page_on_paper(&Arc::new(pdf.to_vec()), 0, Fit::Dots(300), u32::MAX, (None, None)).is_none(), "{what}");
        }
    }

    /// Protected against copying or printing, but asking for no password: drawn as the same one that
    /// isn't, its words, its picture and its colours. One that asks for a password isn't, nor is a
    /// bomb behind the protection.
    #[test]
    fn a_pdf_protected_without_a_password_is_drawn() {
        macro_rules! seed {
            ($name:literal) => {
                include_bytes!(concat!("../../../../fuzz/seeds/files_text/", $name, ".pdf")).as_slice()
            };
        }
        let font = egui::FontDefinitions::default().font_data.get("Hack").map(|f| Arc::new((*f.font).as_ref().to_vec()));
        let draw = |pdf: &[u8]| pdf_first_page(pdf, 300, (font.clone(), font.clone()));
        let open = draw(seed!("open_all")).unwrap();
        let colours: std::collections::HashSet<_> = open.pixels.iter().collect();
        assert!(colours.len() > 8, "a picture, words and a bar: {}", colours.len());
        for (how, pdf, bomb) in [
            ("RC4, 40 bits", seed!("locked_rc4_40"), seed!("locked_bomb_rc4_40")),
            ("RC4, 128 bits", seed!("locked_rc4_128"), seed!("locked_bomb_rc4_128")),
            ("AES, 128 bits", seed!("locked_aes128"), seed!("locked_bomb_aes128")),
            ("AES, 256 bits", seed!("locked_aes256"), seed!("locked_bomb_aes256")),
        ] {
            assert_eq!(draw(pdf).as_ref(), Some(&open), "{how}");
            assert!(draw(bomb).is_none(), "{how}: a bomb");
        }
        assert!(draw(seed!("locked_password")).is_none());
    }

    /// Text in each standard font, drawn with two different fonts as the regular and bold ones:
    /// the bold faces (and only they) take the bold one.
    #[test]
    fn standard_bold_faces_take_the_bold_font() {
        let font = |name: &str| -> Option<Arc<Vec<u8>>> {
            egui::FontDefinitions::default().font_data.get(name).map(|f| Arc::new((*f.font).as_ref().to_vec()))
        };
        let (regular, other) = (font("Ubuntu-Light"), font("Hack"));
        assert!(regular.is_some() && other.is_some(), "egui's own fonts");
        let draw = |base: &str, bold: &Option<Arc<Vec<u8>>>| {
            let resources = format!("<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /{base} >> >> >>");
            let pdf = one_page("BT /F1 24 Tf 5 15 Td (Hamburg) Tj ET", &resources);
            pdf_first_page(&pdf, 200, (regular.clone(), bold.clone())).expect("a page").pixels
        };
        let bold_faces = ["Helvetica-Bold", "Helvetica-BoldOblique", "Courier-Bold", "Courier-BoldOblique", "Times-Bold", "Times-BoldItalic"];
        for base in ["Helvetica", "Helvetica-Oblique", "Courier", "Courier-Oblique", "Times-Roman", "Times-Italic"].into_iter().chain(bold_faces) {
            let (same, apart) = (draw(base, &regular), draw(base, &other));
            assert!(same.iter().any(|p| p.r() < 128), "{base}: the text is drawn");
            assert_eq!(same != apart, bold_faces.contains(&base), "{base}");
        }
    }

    /// A PDF whose parts are made of themselves (a pattern painted with itself, a letter drawn
    /// with its own font, a function or a colour space of itself) or nested by the thousand is
    /// drawn as far as it goes. hayro 0.8 followed some to the end of the stack, which no
    /// `catch_unwind` stops: the app closed as the message was read.
    #[test]
    fn a_pdf_made_of_itself_doesnt_overflow_the_stack() {
        let stream = |dict: &str, content: &str| format!("<< {dict} /Length {} >>\nstream\n{content}\nendstream", content.len());
        let tiling = "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 50 50] /XStep 50 /YStep 50";
        let paint = "/Pattern cs /P scn 0 0 100 50 re f";
        let shade = "/S sh";
        let shading =
            |function: &str| format!("<< /Shading << /S << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] /Function {function} >> >> >>");
        let stitch = |inner: &str| format!("<< /FunctionType 3 /Domain [0 1] /Bounds [] /Encode [0 1] /Functions [{inner}] >>");
        let type3 = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 97 /LastChar 97 \
                     /Widths [1000] /Encoding << /Type /Encoding /Differences [97 /a] >> /CharProcs << /a 6 0 R >> /Resources << /Font << /F 5 0 R >> >> >>";
        let deep: Vec<String> = (0..20_000).map(|i| stitch(&format!("{} 0 R", i + 6))).collect();
        let spaces: Vec<String> = (0..20_000).map(|i| format!("[/Indexed {} 0 R 0 <00>]", i + 6)).collect();
        let cases: [(&str, Vec<u8>); 7] = [
            (
                "a pattern in itself",
                one_page_with(
                    paint,
                    "<< /Pattern << /P 5 0 R >> >>",
                    &[stream(&format!("{tiling} /Resources << /Pattern << /P 5 0 R >> >>"), paint)],
                ),
            ),
            (
                "a letter in itself",
                one_page_with(
                    "BT /F 20 Tf 5 5 Td (a) Tj ET",
                    "<< /Font << /F 5 0 R >> >>",
                    &[type3.to_string(), stream("", "1000 0 d0 BT /F 900 Tf (a) Tj ET")],
                ),
            ),
            (
                "a form in itself",
                one_page_with(
                    "/X Do",
                    "<< /XObject << /X 5 0 R >> >>",
                    &[stream("/Type /XObject /Subtype /Form /BBox [0 0 100 50] /Resources << /XObject << /X 5 0 R >> >>", "/X Do")],
                ),
            ),
            ("a function of itself", one_page_with(shade, &shading("5 0 R"), &[stitch("5 0 R")])),
            ("functions nested", one_page_with(shade, &shading("5 0 R"), &deep)),
            (
                "a colour space of itself",
                one_page_with("/C cs 0 sc 0 0 100 50 re f", "<< /ColorSpace << /C 5 0 R >> >>", &["[/Indexed 5 0 R 0 <00>]".into()]),
            ),
            ("colour spaces nested", one_page_with("/C cs 0 sc 0 0 100 50 re f", "<< /ColorSpace << /C 5 0 R >> >>", &spaces)),
        ];
        for (what, pdf) in cases {
            eprintln!("{what}");
            let _ = pdf_first_page(&pdf, 200, (None, None));
        }
    }
}
