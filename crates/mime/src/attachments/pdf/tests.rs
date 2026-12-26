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
    let cut = |first: &[u8]| {
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents [4 0 R 5 0 R] >>".to_vec(),
            stream("", first),
            stream("", b"/W 1 /H 1 /F /Fl ID x\nEI Q"),
        ];
        pdf_of(&objects)
    };
    assert!(opens(&cut(b"q Q"), PdfUse::Drawing));
    for first in [&b"q BI"[..], b"q BI /X 1", b"q BI /F /Fl ID "] {
        assert!(!opens(&cut(first), PdfUse::Drawing), "cut between two streams: {}", String::from_utf8_lossy(first));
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
        let mut m = chain::Meter { left: usize::MAX, on: &mut on };
        chain::unpack(&bytes, &hows, usize::MAX, &mut m, &mut |b| ours.extend_from_slice(b)).unwrap();
        if let Ok(theirs) = one.decoded() {
            prop_assert!(ours.len() >= theirs.len(), "{} here, {} there", ours.len(), theirs.len());
            // (Damaged, a packing may be read here a letter further than there: the last byte there is then half of ours.)
            let same = theirs.len().saturating_sub(usize::from(hurt.is_some()));
            prop_assert_eq!(&ours[..same], &theirs[..same]);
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
