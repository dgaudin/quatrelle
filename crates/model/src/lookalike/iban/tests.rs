// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin

use super::*;

/// A real, check-valid IBAN (mod 97 = 1).
const FR_IBAN: &str = "FR7630006000011234567890189";
const FR_IBAN_2: &str = "FR1420041010050500013M02606";
const DE_IBAN: &str = "DE89370400440532013000";

#[test]
fn a_valid_iban_passes_and_a_tampered_one_fails() {
    assert!(valid(FR_IBAN));
    assert!(valid(DE_IBAN));
    assert!(mod97(FR_IBAN));
    // One digit changed: the check digits no longer add up.
    assert!(!valid("FR7630006000011234567890188"));
    // Wrong length for France (27): refused even with a passing mod 97.
    assert!(!valid("FR76300060000112345678901"));
    // Too short, or not starting with two letters and two digits.
    assert!(!valid("FR76"));
    assert!(!valid("1R7630006000011234567890189"));
    assert!(!valid("FRXX30006000011234567890189"));
}

#[test]
fn extraction_reads_ibans_with_spaces_and_a_label_and_caps_them() {
    let text = format!("Bonjour,\nveuillez virer sur le IBAN: {} 3000 6000 0112 3456 7890 189 merci.\nAutre: {}.", &FR_IBAN[..4], FR_IBAN_2);
    let found = extract(&text);
    assert!(found.contains(&FR_IBAN.to_string()), "spaced IBAN found: {found:?}");
    assert!(found.contains(&FR_IBAN_2.to_string()), "labelled IBAN found: {found:?}");
    // Written as an IBAN is: a country's capitals then digits. Lower-case isn't read.
    assert!(extract(&format!("iban {} ", DE_IBAN.to_lowercase())).is_empty());
    // A long run of letters and spaces is cut, not read as one huge candidate.
    let noise = "a b c d e f g h i j k l m n o p q r s t u v w x y z aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp qq rr ss tt uu vv ww xx yy zz 11 22 33 44";
    assert!(extract(noise).is_empty());
    // Capped.
    let many = (0..40).map(|i| format!("FR76 3000 6000 0112 3456 789{:03}", i)).collect::<Vec<_>>().join(" ");
    assert!(extract(&many).len() <= MAX_IBANS_PER_MESSAGE);
}

#[test]
fn ordinary_words_are_no_iban() {
    // « at 12 in room 15 to go over » compacts to a string of Austria's length that passes the
    // check digits; « we 12 », « on 12 » start no country at all.
    assert!(extract("Hello Sam we can meet on 1 March at 12 in room 15 to go over the open orders and the budget for next year").is_empty());
    assert!(extract("Hello Sam we can meet on 2 March at 15 in room 11 to go over the open orders and the budget for next year").is_empty());
    // Capitals as written, but a two-letter word: no IBAN starts like that either.
    assert!(extract("MEET AT 12 IN ROOM 15 TO GO OVER THE ORDERS").is_empty());
    // Two letters that aren't a listed country: none, whatever the check digits say.
    assert!(!valid("ON10BYWE194ORDERSTHE"));
}

#[test]
fn change_phrases_are_recognized_in_french_and_english_accents_included() {
    assert!(asks_change("Merci de prendre en compte notre NOUVEAU RIB."));
    assert!(asks_change("Suite à un changement de coordonnées bancaires, voici le nouvel IBAN."));
    assert!(asks_change("Please use these new bank details for the payment."));
    assert!(asks_change("Our bank account has changed, wire to the new account."));
    assert!(!asks_change("Voici le relevé du mois, merci."));
    assert!(!asks_change("The meeting is moved to Tuesday."));
}

#[test]
fn a_new_iban_for_a_known_correspondent_is_a_finding_the_first_one_is_not() {
    let mut doc = FraudDoc::new(42);
    // First message from the supplier: its IBAN becomes the baseline, no finding.
    let (f, recorded) = audit_incoming(&mut doc, 1000, "billing@supplier.example", &format!("Payez sur {}", FR_IBAN));
    assert!(f.is_empty());
    assert!(recorded, "the baseline is recorded, to be kept");
    assert_eq!(doc.correspondents["billing@supplier.example"].last4, "0189");
    // Same IBAN again: nothing.
    let (f, recorded) = audit_incoming(&mut doc, 2000, "billing@supplier.example", &format!("Rappel: {}", FR_IBAN));
    assert!(f.is_empty() && !recorded);
    // A different IBAN from the same address: a warning; with the change phrase, critical.
    let (f, _) = audit_incoming(&mut doc, 3000, "billing@supplier.example", &format!("Nouveau RIB: {}", FR_IBAN_2));
    assert_eq!(f.len(), 1);
    assert!(matches!(&f[0], FraudFinding::NewBankDetails { asked: true, last4, .. } if last4 == "2606"));
    assert_eq!(f[0].severity(), Severity::Critical);
    // And it's kept as the new one: repeating it says nothing more.
    let (f, _) = audit_incoming(&mut doc, 4000, "billing@supplier.example", &format!("Nouveau RIB: {}", FR_IBAN_2));
    assert!(f.is_empty());
    // Another correspondent is independent.
    let (f, _) = audit_incoming(&mut doc, 5000, "other@supplier.example", FR_IBAN);
    assert!(f.is_empty(), "a new correspondent's first IBAN is its baseline");
    // A newcomer's first message with two numbers: both are the baseline.
    let (f, _) = audit_incoming(&mut doc, 6000, "two@banks.example", &format!("Banque A {FR_IBAN}, banque B {FR_IBAN_2}, nouveau RIB"));
    assert!(f.is_empty(), "{f:?}");
    assert_eq!(doc.correspondents["two@banks.example"].hashes.len(), 2);
    // A number the user sent, quoted back: none of the correspondent's.
    audit_outgoing(&mut doc, DE_IBAN);
    let (f, _) = audit_incoming(&mut doc, 7000, "billing@supplier.example", &format!("Re: nouveau RIB {DE_IBAN}"));
    assert!(f.is_empty(), "the user's own number quoted back: {f:?}");
    // The full IBAN is nowhere in the document.
    let json = serde_json::to_string(&doc).unwrap();
    assert!(!json.contains(FR_IBAN) && !json.contains(FR_IBAN_2));
}

#[test]
fn an_outgoing_iban_never_sent_is_a_warning_then_quiet() {
    let mut doc = FraudDoc::new(7);
    let f = audit_outgoing(&mut doc, &format!("Please pay on {}", DE_IBAN));
    assert_eq!(f.len(), 1);
    assert!(matches!(&f[0], FraudFinding::UnknownOutgoing { last4 } if last4 == "3000"));
    assert_eq!(f[0].severity(), Severity::Warning);
    let f = audit_outgoing(&mut doc, &format!("Again {}", DE_IBAN));
    assert!(f.is_empty());
}

#[test]
fn only_recent_mail_vanishing_from_sent_items_makes_a_burst_and_a_warning() {
    let mut doc = FraudDoc::new(1);
    // Vanished from the Inbox (deleted on the phone): recorded, no finding.
    assert!(audit_vanished(&mut doc, 1000, "INBOX", false, 2, 2).is_empty());
    assert_eq!(doc.vanished.len(), 2);
    // Old sent mail taken away (archiving, retention): recorded, no finding, however many.
    assert!(audit_vanished(&mut doc, 1000, "Sent Items", true, 40, 0).is_empty());
    // Recent sent mail vanishing one by one: the fifth in the hour is a warning, said once.
    let mut said = Vec::new();
    for i in 0..7i64 {
        said.extend(audit_vanished(&mut doc, 1000 + i, "Sent Items", true, 1, 1));
    }
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(matches!(&said[0], FraudFinding::VanishedBurst { count, .. } if *count == BURST_COUNT));
    assert_eq!(said[0].severity(), Severity::Warning);
    // An hour later, the window is empty again.
    assert!(audit_vanished(&mut doc, 1000 + BURST_WINDOW_SECS + 10, "Sent Items", true, 1, 1).is_empty());
}

#[test]
fn the_document_round_trips() {
    let mut doc = FraudDoc::new(99);
    audit_incoming(&mut doc, 1, "a@b.example", FR_IBAN);
    audit_outgoing(&mut doc, DE_IBAN);
    audit_vanished(&mut doc, 2, "INBOX", false, 1, 0);
    let json = serde_json::to_string(&doc).unwrap();
    assert_eq!(serde_json::from_str::<FraudDoc>(&json).unwrap(), doc);
}

/// Mail read newest first (a first sync, each message downloaded apart) finds what mail read in
/// order does: the newer number, asked for, once the older message is read; a message between
/// two read already is history; one newer than all read is compared as it comes.
#[test]
fn mail_read_newest_first_finds_what_reading_in_order_does() {
    let last4 = |iban: &str| iban[iban.len() - 4..].to_string();
    let mut doc = FraudDoc::new(7);
    let who = "billing@supplier.example";
    let (f, _) = audit_found(&mut doc, 100, 50, who, &[FR_IBAN_2.to_string()], true);
    assert!(f.is_empty(), "the first read is the baseline: {f:?}");
    let (f, recorded) = audit_found(&mut doc, 100, 10, who, &[FR_IBAN.to_string()], false);
    assert!(recorded);
    assert_eq!(f, [FraudFinding::NewBankDetails { who: who.into(), last4: last4(FR_IBAN_2), asked: true }], "the newer one changed it");
    let (f, _) = audit_found(&mut doc, 100, 30, who, &[DE_IBAN.to_string()], false);
    assert!(f.is_empty(), "a message between two read is history: {f:?}");
    let (f, _) = audit_found(&mut doc, 100, 60, who, &[DE_IBAN.to_string()], true);
    assert!(f.is_empty(), "known already: {f:?}");
    let (f, _) = audit_found(&mut doc, 100, 70, who, &["GB82WEST12345698765432".to_string()], true);
    assert!(matches!(f.as_slice(), [FraudFinding::NewBankDetails { asked: true, .. }]), "{f:?}");
}

/// Read newest first, a number kept from one message to the next is no change; the oldest
/// message, with another number, finds the change at the one after it, and only once.
#[test]
fn the_oldest_message_read_last_finds_the_change_once() {
    let last4 = |iban: &str| iban[iban.len() - 4..].to_string();
    let mut doc = FraudDoc::new(7);
    let who = "billing@supplier.example";
    assert!(audit_found(&mut doc, 100, 50, who, &[FR_IBAN_2.to_string()], false).0.is_empty());
    let (f, _) = audit_found(&mut doc, 100, 40, who, &[FR_IBAN_2.to_string()], true);
    assert!(f.is_empty(), "the same number: {f:?}");
    let (f, _) = audit_found(&mut doc, 100, 10, who, &[FR_IBAN.to_string()], false);
    assert_eq!(f, [FraudFinding::NewBankDetails { who: who.into(), last4: last4(FR_IBAN_2), asked: true }]);
    let (f, _) = audit_found(&mut doc, 100, 5, who, &[FR_IBAN.to_string()], false);
    assert!(f.is_empty(), "found once: {f:?}");
}

/// A correspondent kept before this was told apart (no unchecked message) reads older mail as
/// history, as it did.
#[test]
fn a_correspondent_kept_before_reads_older_mail_as_history() {
    let mut doc = FraudDoc::new(7);
    let who = "billing@supplier.example";
    audit_found(&mut doc, 100, 50, who, &[FR_IBAN_2.to_string()], true);
    if let Some(c) = doc.correspondents.get_mut(who) {
        c.unchecked = None;
    }
    let json = serde_json::to_string(&doc).unwrap();
    assert!(!json.contains("unchecked"), "{json}");
    let mut doc: FraudDoc = serde_json::from_str(&json).unwrap();
    let (f, recorded) = audit_found(&mut doc, 100, 10, who, &[FR_IBAN.to_string()], false);
    assert!(f.is_empty() && recorded, "{f:?}");
}

/// A message's print is read once: the same source again is known, past the cap the oldest go.
#[test]
fn a_message_is_read_once_by_its_print() {
    let mut doc = FraudDoc::new(7);
    assert!(!doc.read_before(print(b"one")));
    assert!(doc.read_before(print(b"one")));
    assert_ne!(print(b"one"), print(b"two"));
    for i in 0..MAX_READ as u64 {
        doc.read_before(i.wrapping_mul(0x9e37_79b9));
    }
    assert_eq!(doc.read.len(), MAX_READ);
    assert!(!doc.read_before(print(b"one")), "forgotten past the cap");
}
