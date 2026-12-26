// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Files made for the tests: small PDFs, zips and the messages that carry them.

use std::fmt::Write as _;

/// A PDF of these objects (numbered from 1, the first its catalog), each its bytes between `obj`
/// and `endobj`.
pub(crate) fn pdf_of(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for off in offsets {
        let _ = writeln!(tail, "{off:010} 00000 n ");
    }
    let _ = write!(tail, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.extend(tail.as_bytes());
    out
}

/// A stream object, its dictionary's other entries given.
pub(crate) fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut o = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    o.extend(data);
    o.extend(b"\nendstream");
    o
}

/// A one-page PDF whose page draws `content` (given with its stream's own entries), Helvetica as
/// `/F1`, with more objects after its own (from 6).
pub(crate) fn page_with(filter: &str, content: &[u8], more: &[Vec<u8>]) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> /XObject << /X 6 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream(filter, content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    objects.extend_from_slice(more);
    pdf_of(&objects)
}

/// A one-page PDF saying these lines.
pub(crate) fn pdf(lines: &[&str]) -> Vec<u8> {
    let mut content = String::from("BT /F1 12 Tf 72 770 Td 14 TL ");
    for l in lines {
        let _ = write!(content, "({l}) Tj T* ");
    }
    content.push_str("ET");
    page_with("/Filter /FlateDecode", &deflated(content.as_bytes()), &[])
}

/// With the two bytes a PDF's packing starts with.
pub(crate) fn deflated(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

/// A zip of these parts, each packed.
pub(crate) fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, text) in parts {
        let packed = miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 6);
        let at = u32::try_from(out.len()).unwrap();
        let sizes = [0, u32::try_from(packed.len()).unwrap(), u32::try_from(text.len()).unwrap()];
        let head = |b: &mut Vec<u8>| {
            b.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
            sizes.iter().for_each(|s| b.extend(s.to_le_bytes()));
            b.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
            b.extend([0, 0]);
        };
        out.extend(b"PK\x03\x04");
        head(&mut out);
        out.extend(name.as_bytes());
        out.extend(&packed);
        directory.extend(b"PK\x01\x02\x14\x00");
        head(&mut directory);
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let (at, size) = (u32::try_from(out.len()).unwrap(), u32::try_from(directory.len()).unwrap());
    let n = u16::try_from(parts.len()).unwrap().to_le_bytes();
    out.extend(directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n);
    out.extend(n);
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

/// A message with these files (name, type, bytes).
pub(crate) fn message(files: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let mut b =
        mail_builder::MessageBuilder::new().from(("Ana", "ana@studio.example")).to("me@studio.example").subject("Files").text_body("See attached.");
    for (name, mime, data) in files {
        b = b.attachment((*mime).to_string(), (*name).to_string(), data.to_vec());
    }
    b.write_to_vec().unwrap()
}
