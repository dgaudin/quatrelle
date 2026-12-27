// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin

use std::io::Write as _;
use std::time::{Duration, Instant};

use hayro_syntax::reader::{Reader, ReaderContext, ReaderExt};
use proptest::prelude::*;

use super::*;
use crate::attachments::inside::samples::{deflated, page_with, pdf, pdf_of, stream};

/// Deflated: nothing at all said eight thousand times (40 KB), then `megabytes` of spaces.
fn late(megabytes: usize) -> Vec<u8> {
    let mut piece = flate2::Compress::new(flate2::Compression::best(), false);
    let mut one = Vec::with_capacity(1 << 20);
    piece.compress_vec(&vec![b' '; 1 << 20], &mut one, flate2::FlushCompress::Full).unwrap();
    let mut out = vec![0x78, 0x9c];
    out.extend([0, 0, 0, 0xff, 0xff].repeat(8000));
    out.extend(one.repeat(megabytes));
    out.extend([1, 0, 0, 0xff, 0xff]);
    out
}

/// Packed hard: bytes that repeat, as a bomb's do.
fn small(data: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}

/// LZW's codes, for one letter as long as its table goes, then again from the start.
fn lzw(times: usize) -> Vec<u8> {
    let mut bits = String::new();
    let mut width = 9;
    let mut put = |code: usize, width: usize| bits.push_str(&format!("{code:0width$b}"));
    for _ in 0..times {
        put(256, width);
        width = 9;
        put(32, width);
        for code in 258..4094 {
            put(code, width);
            width = match code {
                2046.. => 12,
                1022.. => 11,
                510.. => 10,
                _ => 9,
            };
        }
    }
    put(257, width);
    while !bits.len().is_multiple_of(8) {
        bits.push('0');
    }
    bits.as_bytes().chunks(8).map(|b| b.iter().fold(0, |n, d| n << 1 | (d - b'0'))).collect()
}

/// A page whose content is packed as object 9 says, which is in a packed stream of objects.
fn by_reference(filters: &str, content: &[u8]) -> Vec<u8> {
    let mut out = b"%PDF-1.5\n".to_vec();
    let mut table = vec![0u8; 7];
    let inner = format!("9 0 {filters}");
    let put = |out: &mut Vec<u8>, n: usize, o: Vec<u8>, table: &mut Vec<u8>| {
        table.push(1);
        table.extend(u32::try_from(out.len()).unwrap().to_be_bytes());
        table.extend([0, 0]);
        out.extend(format!("{n} 0 obj\n").as_bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    };
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R >>".to_vec(),
        stream("/Filter 9 0 R", content),
        b"null".to_vec(),
        b"null".to_vec(),
        stream("/Type /ObjStm /N 1 /First 4 /Filter /FlateDecode", &deflated(inner.as_bytes())),
    ];
    for (i, o) in objects.into_iter().enumerate() {
        put(&mut out, i + 1, o, &mut table);
    }
    let at = out.len();
    table.push(1);
    table.extend(u32::try_from(at).unwrap().to_be_bytes());
    table.extend([0, 0]);
    table.extend([2, 0, 0, 0, 7, 0, 0]);
    out.extend(b"8 0 obj\n");
    out.extend(stream("/Type /XRef /Size 10 /Root 1 0 R /W [1 4 2] /Filter /FlateDecode", &deflated(&table)));
    out.extend(format!("\nendobj\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}

/// PDFs of a few kilobytes whose page unpacks to `megabytes`, each hidden from whoever looks at
/// the beginning of what unpacks, or at the names in the file.
pub(crate) fn bombs(megabytes: usize) -> [(&'static str, Vec<u8>); 3] {
    let late = late(megabytes);
    let hex: String = late.iter().map(|b| format!("{b:02x}")).collect();
    [
        ("twice", page_with("/Filter [/FlateDecode /FlateDecode]", &small(&late), &[])),
        ("by_reference", by_reference("[/FlateDecode /LZWDecode]", &small(&lzw(megabytes / 7 + 1)))),
        ("in_letters", page_with("/Filter [/FlateDecode /ASCIIHexDecode /FlateDecode]", &small(hex.as_bytes()), &[])),
    ]
}

/// The fuzzer's seeds: `cargo test -p quatrelle-mime write_the_bombs -- --ignored`.
#[test]
#[ignore = "writes files"]
fn write_the_bombs() {
    for (name, data) in bombs(2048) {
        assert!(data.len() < 40_000, "{name}: {}", data.len());
        std::fs::write(format!("../../fuzz/seeds/files_text/bomb_{name}.pdf"), data).unwrap();
    }
}

fn opens(data: &[u8], to: PdfUse) -> bool {
    open_pdf(&Arc::new(data.to_vec()), to, &mut || true).is_some_and(|p| p.page(0).is_some())
}

#[test]
fn a_bomb_isnt_opened() {
    let began = Instant::now();
    for (what, data) in bombs(600) {
        for to in [PdfUse::Text, PdfUse::Drawing] {
            assert!(!opens(&data, to), "{what}, {to:?}");
        }
    }
    assert!(began.elapsed() < Duration::from_secs(60), "{:?}", began.elapsed());
    assert!(opens(&pdf(&["words"]), PdfUse::Text) && opens(&pdf(&["words"]), PdfUse::Drawing));
}

/// Cut in the middle of what one byte takes, letters that say bytes give another last one than here:
/// hayro has fewer of them. After two packings that's megabytes at most; more aren't opened.
#[test]
fn many_packings_after_letters_arent_opened() {
    let packed = |after: usize| {
        let mut content = b"q Q".to_vec();
        (0..after).for_each(|_| content = deflated(&content));
        let content: String = content.iter().map(|b| format!("{b:02x}")).collect();
        page_with(&format!("/Filter [/ASCIIHexDecode {}]", "/FlateDecode ".repeat(after)), content.as_bytes(), &[])
    };
    assert!(opens(&packed(1), PdfUse::Drawing) && opens(&packed(2), PdfUse::Drawing));
    assert!(!opens(&packed(3), PdfUse::Drawing) && !opens(&packed(3), PdfUse::Text));
}

/// How the seeds that are protected are, by their names' ends.
const LOCKED: [&str; 4] = ["rc4_40", "rc4_128", "aes128", "aes256"];

fn seed(name: &str) -> Vec<u8> {
    std::fs::read(format!("../../fuzz/seeds/files_text/{name}.pdf")).unwrap()
}

/// Protected with no password asked for, a PDF is read in clear to be drawn, its colours too (a
/// string of them); it isn't read for search, and one that asks for a password isn't opened.
#[test]
fn a_protected_pdf_is_opened_in_clear_to_be_drawn() {
    let said = |data: &[u8]| {
        let pdf = open_pdf(&Arc::new(data.to_vec()), PdfUse::Drawing, &mut || true).unwrap();
        let (page, xref) = pdf.page(0).unwrap();
        let content = page.page_stream().unwrap().to_vec();
        let colours = xref.get::<Array<'_>>(hayro_syntax::object::ObjectIdentifier::new(7, 0)).unwrap();
        let mut colours = colours.flex_iter();
        colours.next::<hayro_syntax::object::Name<'_>>().unwrap();
        colours.next::<hayro_syntax::object::Name<'_>>().unwrap();
        colours.next::<u32>().unwrap();
        (content, colours.next::<hayro_syntax::object::String<'_>>().unwrap().to_vec())
    };
    let open = said(&seed("open_all"));
    assert!(open.0.windows(14).any(|w| w == b"Tenant deposit") && open.1.len() == 768);
    for how in LOCKED {
        let data = seed(&format!("locked_{how}"));
        assert_eq!(said(&data), open, "{how}");
        assert!(!opens(&data, PdfUse::Text), "{how}");
        // The same without its table: hayro finds the objects itself.
        let at = memchr::memmem::rfind(&data, b"startxref").unwrap();
        assert_eq!(said(&data[..at]).0, open.0, "{how}, no table");
    }
    assert!(!opens(&seed("locked_password"), PdfUse::Drawing));
}

/// A bomb behind the protection is counted as any other.
#[test]
fn a_protected_bomb_isnt_opened() {
    for how in LOCKED {
        let data = seed(&format!("locked_bomb_{how}"));
        assert!(!opens(&data, PdfUse::Drawing), "{how}");
        let count = |data: &[u8]| {
            let clear = clear::clear(data, &mut || true).unwrap().unwrap();
            streams::sizes(&clear, PdfUse::Drawing, &mut || true).is_ok()
        };
        assert!(!count(&data) && count(&seed(&format!("locked_{how}"))), "{how}: in clear, and too big");
    }
}

/// A protected PDF cut anywhere, or with a byte changed, isn't a trouble.
#[test]
fn a_damaged_protected_pdf_isnt_a_trouble() {
    for how in LOCKED {
        let data = seed(&format!("locked_{how}"));
        for at in (0..data.len()).step_by(7) {
            let mut other = data.clone();
            other[at] ^= 0x15;
            for damaged in [data[..at].to_vec(), other] {
                let _ = opens(&damaged, PdfUse::Drawing);
            }
        }
    }
}

/// A PDF opened again for its next page isn't counted again; other bytes at the same place in
/// memory are.
#[test]
fn a_pdf_is_counted_once() {
    let looks = |data: &Arc<Vec<u8>>| {
        let mut n = 0;
        let open = open_pdf(data, PdfUse::Drawing, &mut || {
            n += 1;
            true
        });
        (open.is_some(), n)
    };
    let one = Arc::new(pdf(&["words"]));
    assert!(looks(&one).1 > 0);
    assert_eq!(looks(&one), (true, 0));
    let bomb = Arc::new(bombs(600)[0].1.clone());
    assert!(!looks(&bomb).0 && !looks(&bomb).0, "nor is one refused let through the second time");
    assert!(looks(&Arc::new(one.to_vec())).1 > 0);
}

/// A page that names the same content a thousand times, a form as big as a page's content may be
/// (hayro holds fifty, one in the other), an object table that says millions of objects.
#[test]
fn what_is_kept_many_times_is_counted_so() {
    let content = deflated(&vec![b' '; 1 << 20]);
    let several = |n: usize| {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents [{}] >>", "4 0 R ".repeat(n)).into_bytes(),
        ];
        objects.push(stream("/Filter /FlateDecode", &content));
        pdf_of(&objects)
    };
    assert!(opens(&several(3), PdfUse::Text));
    assert!(!opens(&several(1000), PdfUse::Text), "a content said a thousand times");
    let form = |megabytes: usize| {
        let form = stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9] /Filter /FlateDecode", &deflated(&vec![b' '; megabytes << 20]));
        page_with("", b"/X Do", &[form])
    };
    assert!(opens(&form(1), PdfUse::Text));
    assert!(!opens(&form(20), PdfUse::Text), "a form");
    let table = stream("/Type /XRef /W [1 0 0] /Size 20000000 /Filter /FlateDecode", &deflated(&vec![1; 20 << 20]));
    assert!(!opens(&page_with("", b"", &[table]), PdfUse::Text), "an object table");
}

/// Pictures that say they're gigantic, in a few bytes, whichever way they say it.
#[test]
fn a_gigantic_picture_isnt_drawn() {
    let picture = |entries: &str, data: &[u8]| page_with("", b"/X Do", &[stream(&format!("/Type /XObject /Subtype /Image {entries}"), data)]);
    let gray = "/ColorSpace /DeviceGray /BitsPerComponent 1";
    assert!(opens(&picture(&format!("/Width 5000 /Height 7000 {gray}"), b"x"), PdfUse::Drawing));
    let mut wave = b"\xff\x4f\xff\x51\0\x2f\0\0".to_vec();
    for n in [40_000u32, 40_000, 0, 0, 40_000, 40_000, 0, 0] {
        wave.extend(n.to_be_bytes());
    }
    wave.extend([0, 3, 7, 1, 1, 7, 1, 1, 7, 1, 1]);
    // A page's segment (its number, its kind, nothing referred to, its page, its length).
    let mut dots = b"\0\0\0\0\x30\0\x01\0\0\0\x13".to_vec();
    dots.extend([60_000u32, 60_000, 0, 0].iter().flat_map(|n| n.to_be_bytes()));
    dots.extend([0, 0, 0]);
    let sizes = "/Width 10 /Height 10 /ColorSpace /DeviceGray /BitsPerComponent 8";
    for (what, entries, data) in [
        ("its own size", format!("/Width 60000 /Height 60000 {gray}"), &b"x"[..]),
        ("a fax's columns", format!("/Width 10 /Height 60000 {gray} /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 60000 >>"), b"x"),
        ("a JPEG 2000 picture's own", format!("{sizes} /Filter /JPXDecode"), &wave),
        ("a JBIG2 picture's own", format!("{sizes} /Filter /JBIG2Decode"), &dots),
        (
            "of many colours",
            format!("/Width 10000 /Height 10000 /BitsPerComponent 1 /ColorSpace [/DeviceN [{}] /DeviceRGB 5 0 R]", "/A ".repeat(30)),
            b"x",
        ),
    ] {
        assert!(!opens(&picture(&entries, data), PdfUse::Drawing), "{what}");
        assert!(opens(&picture(&entries, data), PdfUse::Text), "{what}: no picture is drawn for the text");
    }
    let by_reference = page_with("", b"/X Do", &[stream("/Subtype /Image /Width 7 0 R /Height 7 0 R", b"x"), b"60000".to_vec()]);
    assert!(!opens(&by_reference, PdfUse::Drawing), "its size, an object of its own");
}

/// A picture in the middle of a page's content is packed as it says there.
#[test]
fn a_bomb_in_the_middle_of_a_content_is_found() {
    let inside = |dict: &str, data: &[u8]| {
        let mut content = format!("q BI {dict} ID ").into_bytes();
        content.extend(data);
        content.extend(b"\nEI Q");
        page_with("", &content, &[])
    };
    let bomb = small(&late(600));
    let small_one = deflated(b"abc");
    assert!(opens(&inside("/W 1 /H 1 /BPC 8 /CS /RGB /F /Fl", &small_one), PdfUse::Drawing));
    for (what, dict, data) in [
        ("packed", "/W 1 /H 1 /F [/Fl /Fl]", &bomb),
        ("its end in a name", "/W 1 /X /ID/H 1 /F [/Fl /Fl]", &bomb),
        ("gigantic", "/W 60000 /H 60000 /BPC 1 /CS /G", &small_one),
    ] {
        assert!(!opens(&inside(dict, data), PdfUse::Drawing), "{what}");
    }
    let cut = |first: &[u8], data: &[u8]| {
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents [4 0 R 5 0 R] >>".to_vec(),
            stream("", first),
            stream("", &[b"/W 1 /H 1 /F [/Fl /Fl] ID ", data, b"\nEI Q"].concat()),
        ];
        pdf_of(&objects)
    };
    for first in [&b"q Q"[..], b"q BI", b"q BI /X 1", b"q BI /F /Fl ID "] {
        assert!(opens(&cut(first, b"x"), PdfUse::Drawing), "cut between two streams: {}", String::from_utf8_lossy(first));
    }
    for first in [&b"q BI"[..], b"q BI /X 1"] {
        assert!(!opens(&cut(first, &bomb), PdfUse::Drawing), "a bomb cut between two streams: {}", String::from_utf8_lossy(first));
    }
}

/// `BI/` in what no page has as its content (a photo's bytes, a font's), or in its words, is no picture.
#[test]
fn what_only_looks_like_a_picture_in_a_content_is_drawn() {
    let photo = b"\xff\xd8\xffBI/\x9c\x01IDBI /\xd9 ID";
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 9 9]";
    let bomb = [b"q BI /W 1 /H 1 /F [/Fl /Fl] ID ".to_vec(), small(&late(600)), b"\nEI Q".to_vec()].concat();
    for (what, content, other) in [
        ("a photo", &b"/X Do"[..], stream("/Subtype /Image /Width 9 /Height 9 /Filter /DCTDecode", photo)),
        ("its dots", b"/X Do", stream("/Subtype /Image /Width 9 /Height 9 /Filter /FlateDecode", &deflated(photo))),
        ("a font", b"/X Do", stream("/Length1 40", photo)),
        ("a page's words", b"BT (BI/DWH ID) Tj (BI / ETL) Tj ET", b"null".to_vec()),
        ("a form's words", b"/X Do", stream(form, b"BT (BI/DWH ID) Tj ET")),
    ] {
        assert!(opens(&page_with("", content, &[other]), PdfUse::Drawing), "{what}");
    }
    assert!(!opens(&page_with("", b"/X Do", &[stream(form, &bomb)]), PdfUse::Drawing), "a form's bomb");
    // An image's stream that a page has as its content after all.
    for dict in ["/Subtype /Image", "/Subtype /Image /Width 1 /Height 1"] {
        assert!(!opens(&page_with(dict, &bomb, &[]), PdfUse::Drawing), "{dict}");
    }
}

/// A letter that is a drawing is a content too, looked at in the same way.
#[test]
fn a_picture_in_a_letter_is_told_for_sure() {
    let font = |letter: &[u8]| {
        let font = b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 9 9] /CharProcs << /a 6 0 R /b 6 0 R >> >>".to_vec();
        page_with("", b"q Q", &[stream("", letter), font])
    };
    let bomb = [b"BI /W 1 /H 1 /F [/Fl /Fl] ID ".to_vec(), small(&late(600)), b"\nEI".to_vec()].concat();
    assert!(opens(&font(b"9 0 d0 (BI/DWH ID) Tj"), PdfUse::Drawing));
    assert!(!opens(&font(&bomb), PdfUse::Drawing));
}

/// Two dictionaries before the same bytes: hayro may have the second, which says nothing is packed,
/// where the first says they are.
#[test]
fn bytes_two_dictionaries_begin_are_looked_at_for_both() {
    let two = |inside: &[u8]| {
        let mut one = b"<< /Filter /FlateDecode >> % 6 0 obj << >>\nstream\n\x03\0 ".to_vec();
        one.extend(inside);
        one.extend(b"\nendstream");
        let mut data = pdf_of(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 6 0 R >>".to_vec(),
            b"null".to_vec(),
            one,
            b"null".to_vec(),
        ]);
        // The table has object 6 where the comment says it.
        let at = |data: &[u8], what: &[u8]| memchr::memmem::find(data, what).unwrap();
        let (second, last) = (at(&data, b"6 0 obj << >>"), memchr::memmem::rfind(&data, b"6 0 obj").unwrap());
        let (said, there) = (format!("{last:010}"), format!("{second:010}"));
        let line = at(&data, said.as_bytes());
        data[line..line + 10].copy_from_slice(there.as_bytes());
        data
    };
    let bomb = [b"BI /W 1 /H 1 /F [/Fl /Fl] ID ".to_vec(), small(&late(600)), b"\nEI Q".to_vec()].concat();
    assert!(opens(&two(b"q Q"), PdfUse::Drawing));
    assert!(!opens(&two(&bomb), PdfUse::Drawing));
}

/// hayro makes the table again when an entry of it is wrong: what only the new one has is looked at.
#[test]
fn what_a_table_made_again_has_is_looked_at() {
    // Object 6 said to be where the first one is; its number, or what it says, read by hayro when
    // anything will do and not when a dictionary is asked for. Nothing is said of the seventh.
    for how in ["elsewhere", "6.0 0 obj\n[]", "<< /A#zz >>"] {
        a_table_made_again(how);
    }
}

fn a_table_made_again(how: &str) {
    let wrong = |inside: &[u8]| {
        let form = stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", inside);
        let sixth = if how == "elsewhere" { "null" } else { how };
        let mut data = page_with("", b"/X Do", &[sixth.as_bytes().to_vec(), form]);
        let page = memchr::memmem::find(&data, b"/F1 5 0 R >> /XObject << /X 6 0 R").unwrap();
        data[page..page + 33].copy_from_slice(b"/F1 6 0 R >> /XObject << /X 7 0 R");
        let line = |n: usize| memchr::memmem::rfind(&data, b"xref\n0 8\n").unwrap() + 9 + 20 * n;
        let (first, sixth, seventh) = (line(1), line(6), line(7));
        if how == "elsewhere" {
            let one = data[first..first + 20].to_vec();
            data[sixth..sixth + 20].copy_from_slice(&one);
        } else if how.starts_with("6.0") {
            // (Past the number the object was given.)
            let at: usize = std::str::from_utf8(&data[sixth..sixth + 10]).unwrap().parse().unwrap();
            data[sixth..sixth + 10].copy_from_slice(format!("{:010}", at + 8).as_bytes());
        }
        data[seventh + 17] = b'f';
        data
    };
    let bomb = [b"q BI /W 1 /H 1 /F [/Fl /Fl] ID ".to_vec(), small(&late(600)), b"\nEI Q".to_vec()].concat();
    let fine = Arc::new(wrong(b"(BI/DWH ID) Tj"));
    for again in [false, true] {
        let pdf = open_pdf(&fine, PdfUse::Drawing, &mut || true).unwrap();
        let form = pdf.page(0).unwrap().1.get::<Stream<'_>>(hayro_syntax::object::ObjectIdentifier::new(7, 0));
        assert!(form.is_some(), "{how}: the table is made again before anything is drawn, opened again: {again}");
    }
    assert!(!opens(&wrong(&bomb), PdfUse::Drawing), "{how}");
    // Whatever the table says: what would be drawn of any stream is told from the file itself.
    let sizes = |data: &[u8]| streams::sizes(data, PdfUse::Drawing, &mut || true).is_ok();
    assert!(sizes(&fine) && !sizes(&wrong(&bomb)), "{how}");
}

/// A stream as it is, its length said by an object only hayro finds: all it has is looked at, not
/// what comes before the first end in it.
#[test]
fn a_length_said_elsewhere_hides_nothing() {
    let long = |rest: &[u8]| {
        let content = [b"q Q\nendstream\n", rest].concat();
        let mut data = pdf_of(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R >>".to_vec(),
            [b"<< /Length 5 0 R >>\nstream\n", &content[..], b"\nendstream"].concat(),
            format!("   {}", content.len()).into_bytes(),
        ]);
        let at = memchr::memmem::rfind(&data, b"5 0 obj\n   ").unwrap();
        data[at..at + 11].copy_from_slice(b"5 0 %1\nobj\n");
        (Arc::new(data), content)
    };
    let bomb = [b"BI /W 1 /H 1 /F [/Fl /Fl] ID ".to_vec(), small(&late(600)), b"\nEI Q".to_vec()].concat();
    let (fine, content) = long(b"(BI/DWH ID) Tj");
    let pdf = open_pdf(&fine, PdfUse::Drawing, &mut || true).unwrap();
    assert_eq!(pdf.page(0).unwrap().0.page_stream(), Some(&content[..]), "hayro has all of it");
    assert!(!opens(&long(&bomb).0, PdfUse::Drawing));
}

/// Fonts written one in the other, deeper than anyone goes: not opened, their letters unseen.
#[test]
fn fonts_too_deep_to_be_looked_at_arent_opened() {
    let nested = |deep: usize| {
        let font = |inside: &str| format!("<< /Type /Font /Subtype /Type3 /CharProcs << /a 6 0 R >> /Resources << /Font << /G {inside} >> >> >>");
        let fonts = (1..deep).fold(font("null"), |inside, _| font(&inside));
        page_with("", b"q Q", &[stream("", b"9 0 d0"), fonts.into_bytes()])
    };
    assert!(opens(&nested(5), PdfUse::Drawing));
    assert!(!opens(&nested(20), PdfUse::Drawing));
}

/// A picture named as a letter isn't unpacked to be looked at: hayro doesn't draw it as one.
#[test]
fn a_picture_named_as_a_letter_isnt_unpacked() {
    let font = |side: u32| {
        let fax = stream(&format!("/Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns {side} /Rows {side} >>"), b"BI/ x");
        let font = b"<< /Type /Font /Subtype /Type3 /CharProcs << /a 6 0 R >> >>".to_vec();
        page_with("", b"q Q", &[fax, font])
    };
    assert!(opens(&font(900), PdfUse::Drawing));
    assert!(!opens(&font(200_000), PdfUse::Drawing));
}

/// What Quatrelle made itself is shown however much of it there is.
#[test]
fn a_pdf_made_here_isnt_counted() {
    let sheet = stream("/Subtype /Image /Width 9 /Height 9 /Filter /FlateDecode", &late(200));
    let data = Arc::new(page_with("", b"q Q", &[sheet.clone(), sheet.clone(), sheet]));
    assert!(open_pdf(&data, PdfUse::Drawing, &mut || true).is_none());
    let own = open_own_pdf(&data).unwrap();
    assert!(own.page_count() == 1 && own.page(0).is_some() && own.page(1).is_none());
}

/// Beginnings of pictures one in the other are gone through a few times, not each to the end.
#[test]
fn many_beginnings_of_pictures_take_no_time() {
    let n = 1 << 20;
    let read = [b"BI /A%".repeat(n), b"\n1 ID x EI ".to_vec()].concat();
    let skipped = [b"BI%".repeat(n), b"\nq Q".to_vec()].concat();
    for content in [read, skipped] {
        let began = Instant::now();
        opens(&page_with("/Filter /FlateDecode", &deflated(&content), &[]), PdfUse::Drawing);
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    }
}

/// One of a file's packings written as its bytes are.
fn packed(data: &[u8], how: chain::Packing) -> Vec<u8> {
    use chain::Packing::*;
    match how {
        Flate => deflated(data),
        Hex => data.iter().map(|b| format!("{b:02x} ")).collect::<String>().into_bytes(),
        Runs => data.chunks(100).flat_map(|c| [vec![u8::try_from(c.len() - 1).unwrap()], c.to_vec()].concat()).chain([0xfe, b'r', 128]).collect(),
        Base85 => {
            let mut out = Vec::new();
            for c in data.as_chunks::<4>().0 {
                let mut n = u32::from_be_bytes(*c);
                let mut five = [0; 5];
                five.iter_mut().rev().for_each(|d| {
                    *d = b'!' + u8::try_from(n % 85).unwrap();
                    n /= 85;
                });
                out.extend(five);
            }
            out.extend(b"zz5sd~>");
            out
        }
        // (Nine bits a letter, the table started again before they grow.)
        Lzw(_) => {
            let mut bits = String::new();
            for c in data.chunks(200) {
                bits.push_str("100000000");
                c.iter().for_each(|b| bits.push_str(&format!("{b:09b}")));
            }
            bits.push_str("100000001");
            bits.as_bytes().chunks(8).map(|b| b.iter().fold(0, |n, d| n << 1 | (d - b'0')) << (8 - b.len())).collect()
        }
    }
}

proptest! {
    /// What comes out here is what hayro has, whatever the packings, damaged or not: never less.
    #[test]
    fn it_counts_what_hayro_unpacks(
        data in prop_oneof![prop::collection::vec(any::<u8>(), 0..2000), prop::collection::vec(0u8..3, 0..3000)],
        hows in prop::collection::vec(0usize..6, 1..4),
        hurt in prop::option::of((any::<prop::sample::Index>(), any::<u8>())),
        raw in any::<bool>(),
    ) {
        use chain::Packing::*;
        let hows: Vec<chain::Packing> = hows.iter().map(|n| [Flate, Lzw(true), Runs, Hex, Base85, Flate][*n]).collect();
        let mut bytes = data;
        if !raw {
            hows.iter().rev().for_each(|how| bytes = packed(&bytes, *how));
        }
        if let Some((at, b)) = hurt && !bytes.is_empty() {
            let at = at.index(bytes.len());
            bytes[at] = b;
        }
        let names: String = hows
            .iter()
            .map(|h| match h { Flate => "/FlateDecode ", Lzw(_) => "/LZWDecode ", Runs => "/RunLengthDecode ", Hex => "/ASCIIHexDecode ", Base85 => "/ASCII85Decode " })
            .collect();
        let object = stream(&format!("/Filter [{names}]"), &bytes);
        let one = Reader::new(&object).read_indirect::<Stream<'_>>(&ReaderContext::dummy()).unwrap();
        let mut ours = Vec::new();
        let mut on = || true;
        let mut m = chain::Meter::new(usize::MAX, &mut on);
        chain::unpack(&bytes, &hows, usize::MAX, &mut m, &mut |b| ours.extend_from_slice(b)).unwrap();
        if let Ok(theirs) = one.decoded() {
            // (The last byte of letters cut short is another one, and what it says when unpacked.)
            let letters = hows.iter().rposition(|h| matches!(h, Hex | Base85));
            let less = letters.map_or(0, |at| if at + 1 == hows.len() { 4 } else { 4 << 20 });
            prop_assert!(ours.len() + less >= theirs.len(), "{} here, {} there", ours.len(), theirs.len());
            let sure = theirs.len().saturating_sub(less);
            prop_assert!(ours[..sure] == theirs[..sure]);
        }
    }

    #[test]
    fn junk_isnt_a_trouble(data in prop::collection::vec(any::<u8>(), 0..400), at in any::<prop::sample::Index>()) {
        let mut one = pdf(&["words"]);
        let at = at.index(one.len());
        one.splice(at..at, data);
        opens(&one, PdfUse::Text);
        opens(&one, PdfUse::Drawing);
    }
}
