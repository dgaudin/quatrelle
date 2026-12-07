// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A refusal in the server's words, shown without the error number a server may put before them
//! (grommunio: `E-3499: `), beside Exchange's words, shown as they are.

use super::*;

/// Someone whose free/busy the server won't give: said in the server's words, without a number.
#[test]
fn a_refusal_is_shown_without_the_servers_error_number() {
    for grommunio in [false, true] {
        let server = served(grommunio, |d| {
            d.folder("Inbox", None, Some("inbox"), "IPF.Note");
            d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
            d.no_freebusy.push("nobody@contoso.example".into());
        });
        let c = signed_in(&server);
        let asked = ["nobody@contoso.example".to_string()];
        let got = crate::ews_pim::scheduling::availability(&c, &asked, 1_792_000_000, 1_792_086_400).unwrap();
        let said = got.first().and_then(|a| a.error.clone()).unwrap_or_default();
        assert!(said.contains("No free/busy access"), "grommunio {grommunio}: {said}");
        assert!(!said.contains("E-3"), "grommunio {grommunio}: {said}");
    }
}

/// The words as grommunio gives them, and words that only look numbered, through the reading
/// of every refusal.
#[test]
fn only_a_number_of_four_digits_and_a_colon_is_taken_off() {
    let said = |text: &str| {
        let doc = crate::ews::parse(&format!(
            "<m:R ResponseClass=\"Error\"><m:MessageText>{text}</m:MessageText><m:ResponseCode>ErrorInvalidOperation</m:ResponseCode></m:R>"
        ));
        crate::ews::check_message(&doc.kids[0]).err().map(|e| e.to_string()).unwrap_or_default()
    };
    let shown = said("E-3499: no availability data for this email address");
    assert!(shown.ends_with("no availability data for this email address"), "{shown}");
    assert!(!shown.contains("E-3499"), "{shown}");
    for kept in ["E-349: short", "E-34990: long", "E-3499 no colon", "Error E-3499: inside", "E-3499:"] {
        assert!(said(kept).contains(kept.trim()), "{kept}: {}", said(kept));
    }
}
