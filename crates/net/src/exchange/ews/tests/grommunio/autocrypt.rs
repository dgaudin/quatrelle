// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's `Autocrypt:` header, which a server may take off on the way to its recipients
//! (grommunio does, as any header field it doesn't know), beside the public key attached to it,
//! which reaches them whatever the server: why an Exchange account attaches its key as well.

use super::*;

const KEY: &str = "-----BEGIN PGP PUBLIC KEY BLOCK-----\r\n\r\nmDMEZ0000BYJKwYBBAHaRw8BAQdA\r\n-----END PGP PUBLIC KEY BLOCK-----\r\n";

fn message() -> String {
    format!(
        "Autocrypt: addr=riley@contoso.example; keydata=mDMEZ0000BYJKwYBBAHaRw8BAQdA\r\n AAAA\r\n\
         From: Riley <riley@contoso.example>\r\nTo: bo@fabrikam.example\r\nSubject: Hello\r\n\
         X-Mailer: Quatrelle\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHi.\r\n\
         --b\r\nContent-Type: application/pgp-keys; name=\"riley@contoso.example.asc\"\r\n\
         Content-Disposition: attachment; filename=\"riley@contoso.example.asc\"\r\n\r\n{KEY}\
         --b--\r\n"
    )
}

/// Sent the same way to both: Exchange delivers the header, grommunio takes it off (and the
/// `X-` field), its folded line too; the copy in Sent keeps it; the attached key reaches the
/// recipient from either.
#[test]
fn the_attached_key_arrives_where_the_autocrypt_header_is_taken_off() {
    for grommunio in [false, true] {
        let server = served(grommunio, |d| {
            d.folder("Inbox", None, Some("inbox"), "IPF.Note");
            d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
        });
        let c = signed_in(&server);
        crate::ews::send(&c, &Default::default(), message().as_bytes(), &["bo@fabrikam.example".to_string()], &Default::default()).unwrap();
        let d = server.data.lock().unwrap();
        let sent = String::from_utf8_lossy(d.sent.last().unwrap()).to_string();
        let got = String::from_utf8_lossy(d.delivered.last().unwrap()).to_string();
        assert!(sent.contains("Autocrypt: addr=riley@contoso.example"), "kept in Sent: {sent}");
        assert_eq!(got.contains("Autocrypt:"), !grommunio, "grommunio {grommunio}: {got}");
        assert_eq!(got.contains("X-Mailer") || got.contains(" AAAA\r\n"), !grommunio, "grommunio {grommunio}: {got}");
        assert!(got.starts_with(if grommunio { "From: Riley" } else { "Autocrypt:" }), "{got}");
        let parsed = quatrelle_mime::parse(got.as_bytes()).unwrap();
        assert_eq!(parsed.subject, "Hello");
        assert_eq!(quatrelle_mime::pgp::key_parts(got.as_bytes()).len(), 1, "grommunio {grommunio}: the key arrives");
    }
}
