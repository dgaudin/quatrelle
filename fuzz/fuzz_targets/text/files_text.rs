// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files attached to a message read for search, with nobody having opened them: a whole
//! message, or by the first byte a PDF, the parts of an Office or OpenDocument file (one a line
//! that starts with `=`, its name on it), or a text file, HTML or RTF.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_mime as mime;

/// The bytes a zip of these parts has, none of them packed: what's in them is what is tried.
fn zip(parts: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, body) in parts {
        let at = out.len() as u32;
        let mut head = vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        head.extend((body.len() as u32).to_le_bytes());
        head.extend((body.len() as u32).to_le_bytes());
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        out.extend(b"PK\x03\x04\x14\0");
        out.extend(&head);
        out.extend(*name);
        out.extend(body);
        directory.extend(b"PK\x01\x02\x14\0\x14\0");
        directory.extend(&head);
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(*name);
    }
    let (at, n) = (out.len() as u32, (parts.len() as u16).to_le_bytes());
    let size = directory.len() as u32;
    out.extend(directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n);
    out.extend(n);
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn message(name: &str, mime: &str, file: &[u8]) -> Vec<u8> {
    let mut raw = format!(
        "From: ana@studio.example\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"zq8f\"\r\n\r\n--zq8f\r\nContent-Type: {mime}\r\n\
         Content-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: binary\r\n\r\n"
    )
    .into_bytes();
    raw.extend(file);
    raw.extend(b"\r\n--zq8f--\r\n");
    raw
}

fuzz_target!(|data: &[u8]| {
    let (first, rest) = data.split_first().map_or((0, data), |(f, r)| (*f, r));
    let raw = match first {
        b'%' => message("a.pdf", "application/pdf", data),
        b'=' => {
            let mut parts: Vec<(&[u8], Vec<u8>)> = Vec::new();
            for line in data.split(|b| *b == b'\n') {
                match (line.strip_prefix(b"="), parts.last_mut()) {
                    (Some(name), _) => parts.push((name.get(..name.len().min(200)).unwrap_or_default(), Vec::new())),
                    (None, Some((_, body))) => body.extend(line),
                    (None, None) => {}
                }
            }
            message("a.docx", "application/octet-stream", &zip(&parts))
        }
        b'T' => message("a.txt", "text/plain", rest),
        b'<' => message("a.html", "text/html", data),
        b'{' => message("a.rtf", "application/rtf", data),
        _ => data.to_vec(),
    };
    // Stopped after so many questions, as the clock stops it.
    let mut left = 200_000u32;
    let got = mime::files_text(&raw, &mut || {
        left = left.saturating_sub(1);
        left > 0
    });
    assert!(got.files.len() <= 60);
    assert!(got.files.iter().map(|f| f.text.chars().count()).sum::<usize>() <= 1_000_000);
    assert!(got.files.iter().all(|f| !f.text.trim().is_empty() && f.name.chars().count() <= 4 * 200 + 9));
});
