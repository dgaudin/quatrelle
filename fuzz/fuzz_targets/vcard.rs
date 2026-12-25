// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A contact card (an attachment, a CardDAV contact) read, written back and read again, as it is
//! and changed.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::vcard;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    // The picture a card left out, found to go back with it.
    let _ = vcard::photo_line(&text);
    // The same cards one at a time, as a file's are.
    let cards = vcard::parse(&text);
    let mut each = Vec::new();
    let mut file: &[u8] = data;
    vcard::read_each(&mut file, |card| {
        each.extend(card);
        each.len() < 16
    })
    .expect("bytes in memory are read");
    assert!(each.iter().eq(cards.iter().take(each.len())), "read one at a time: {each:?}, whole: {cards:?}");
    assert_eq!(each.len(), cards.len().min(16));
    for c in cards.iter().take(16) {
        let _ = c.display();
        let _ = c.matches("a");
        // Their files (R23), as the contact's page lists and opens them.
        for i in 0..quatrelle_model::pim::files::card_files(c).len().min(4) {
            let _ = quatrelle_model::pim::files::card_file_data(c, i);
        }
        let _ = vcard::parse(&vcard::write(c));
        // Changed as the contact form changes one (#324): a name's parts set, a web page and an
        // IM address added, the first page taken off, its line forgotten.
        let piece: String = text.chars().take(64).collect();
        let mut e = c.clone();
        e.set_name_extras(&piece, "Dr.", &piece);
        e.web_pages.push(vcard::Typed { value: piece.clone(), kind: "work".into() });
        e.ims.insert(0, vcard::Typed { value: piece, kind: String::new() });
        if !e.web_pages.is_empty() {
            e.web_pages.remove(0);
        }
        e.drop_unused_lines();
        let _ = vcard::parse(&vcard::write(&e));
        // As a contact group: its members read, one added and it read back, the others out.
        let mut g = c.clone();
        g.mark_group();
        let had = g.group_members();
        let new = quatrelle_model::EmailAddress::new("Ana", "ana@studio.example");
        g.add_member(&new);
        let _ = vcard::parse(&vcard::write(&g)).first().map(vcard::Card::group_members);
        g.remove_members(|m| had.contains(m));
        let _ = vcard::parse(&vcard::write(&g.as_older_group(|u| Some(u.to_string()))));
    }
    let _ = vcard::birthday_of(&text);
    let _ = vcard::birthday_for_exchange(&text);
});
