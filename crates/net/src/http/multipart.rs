// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A form with a file in it (`multipart/form-data`, RFC 7578): what goes before the file's bytes and
//! what goes after, so that they are sent as they are read ([`super::exchange_from`]), never held whole.
//!
//! The boundary is drawn at random for each form: nothing in a file, nor in what is typed, can hold it
//! and so end a part early. A name is written as browsers write it (its quotes and line ends encoded),
//! so that it is a value of its header and never a line of its own.

use super::*;

/// The field and the file's name, as a header's quoted value takes them.
fn quoted(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '"' => out.push_str("%22"),
            '\r' => out.push_str("%0D"),
            '\n' => out.push_str("%0A"),
            c if c.is_control() => out.push('_'),
            c => out.push(c),
        }
    }
    out
}

/// A media type fit for a header; any other is only bytes.
fn plain_type(mime: &str) -> &str {
    let ok = mime.len() < 128 && mime.matches('/').count() == 1 && mime.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b',' | b'"'));
    if ok { mime } else { "application/octet-stream" }
}

/// The form of `fields` and then, in the field `file.0`, a file named `file.1`, of the media type
/// `file.2` and `len` bytes long: its `Content-Type`, what goes before the file's bytes, what goes after,
/// and the length of the whole.
pub fn body(fields: &[(&str, &str)], file: (&str, &str, &str), len: u64) -> Result<(String, Vec<u8>, Vec<u8>, u64)> {
    let boundary = format!("quatrelle-{}", crate::oauth::secret_token()?);
    let mut head = String::new();
    for (name, value) in fields {
        head.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{value}\r\n", quoted(name)));
    }
    let (field, name, mime) = file;
    head.push_str(&format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
        quoted(field),
        quoted(name),
        plain_type(mime)
    ));
    let foot = format!("\r\n--{boundary}--\r\n");
    let around = u64::try_from(head.len().saturating_add(foot.len())).unwrap_or(u64::MAX);
    Ok((format!("multipart/form-data; boundary={boundary}"), head.into_bytes(), foot.into_bytes(), len.saturating_add(around)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(fields: &[(&str, &str)], name: &str, mime: &str) -> (String, String, String) {
        let (kind, head, foot, total) = body(fields, ("files", name, mime), 9).unwrap();
        assert_eq!(total, (head.len() + 9 + foot.len()) as u64);
        let boundary = kind.strip_prefix("multipart/form-data; boundary=").unwrap().to_string();
        assert!(boundary.len() <= 70 && boundary.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')), "{boundary}");
        (boundary, String::from_utf8(head).unwrap(), String::from_utf8(foot).unwrap())
    }

    #[test]
    fn a_form_is_its_fields_then_its_file() {
        let (b, head, foot) = written(&[("roomId", "R1"), ("text", "Voilà\nthe plan")], "plan.pdf", "application/pdf");
        assert_eq!(
            head,
            format!(
                "--{b}\r\nContent-Disposition: form-data; name=\"roomId\"\r\n\r\nR1\r\n\
                 --{b}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\nVoilà\nthe plan\r\n\
                 --{b}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"plan.pdf\"\r\nContent-Type: application/pdf\r\n\r\n"
            )
        );
        assert_eq!(foot, format!("\r\n--{b}--\r\n"));
        assert_ne!(written(&[], "a", "").0, b, "another form, another boundary");
    }

    /// Hostile, or just odd: a name with quotes and line ends stays one value of one header.
    #[test]
    fn a_name_never_makes_a_header() {
        for name in ["a\".txt", "a\"; name=\"roomId", "a\r\nX-Evil: 1\r\n\r\nbody", "a\n\nb", "a\u{0}\u{1b}b"] {
            let (_, head, _) = written(&[], name, "text/plain\r\nX-Evil: 1");
            let lines: Vec<&str> = head.split("\r\n").collect();
            assert_eq!(lines.len(), 5, "{name:?}: {head:?}");
            assert_eq!((lines[1].matches('"').count(), lines[2]), (4, "Content-Type: application/octet-stream"), "{head:?}");
            assert!(!head.replace("\r\n", "").chars().any(char::is_control), "{head:?}");
        }
        assert!(written(&[], "Été d'Ana.txt", "text/plain").1.contains("filename=\"Été d'Ana.txt\""));
    }
}
