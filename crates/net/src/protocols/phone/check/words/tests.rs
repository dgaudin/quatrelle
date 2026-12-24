// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a server's words as they are said: that nothing of a name is left in them, whatever is
//! written around it, and that what explains a refusal is.

use proptest::prelude::*;

use super::*;

fn words(shown: bool) -> Words {
    let mut w = Words::new(shown);
    for (name, word) in [("cucm.example", "<server>"), ("cucm", "<server>"), ("2001", "<line>"), ("riley", "<user>"), ("02aabbccddee", "<device>")] {
        w.hide(name, word);
    }
    w
}

#[test]
fn what_a_server_says_names_nobody() {
    for (said, kept) in [
        ("Unable to find device/user in database", "Unable to find device/user in database"),
        ("Riley on CUCM.example:5061 line 2001.", "<user> on <server>:5061 line <line>."),
        ("device SEP02AABBCCDDEE at 192.0.2.4", "device <device> at <address>"),
        ("device SEP0011223344FF, 0011223344ff", "device <device>, <device>"),
        ("at 192.0.2.4:5060 and 2001:db8::1", "at <address> and <address>"),
        ("ask zoe@studio.example or pub.studio.example", "ask <name> or <name>"),
        ("call +33 123456789 or 5550", "call <number> or <number>"),
        ("nonce GBauADss2qoWr6k9y3hGGVDAqnLfoLk5", "nonce <...>"),
        ("cucm:5061, 192.0.2.1:5061, 2001", "<server>:5061, <address>, <line>"),
        ("a.bc 1.2 x v1.0", "<name> 1.2 x v1.0"),
        ("DB config error. Retry", "DB config error. Retry"),
    ] {
        assert_eq!(words(false).theirs(said), kept, "{said}");
    }
    assert_eq!(words(true).theirs("Riley at 192.0.2.4"), "Riley at 192.0.2.4");
    assert_eq!((words(false).name("2001", "<line>"), words(true).name("2001", "<line>")), ("<line>".into(), "2001".into()));
}

#[test]
fn a_word_that_holds_a_name_goes_whole() {
    let mut w = words(false);
    w.hide("dupont", "<user>");
    for (said, kept) in [
        ("call +33123452001", "call <line>"),
        ("jean.dupont@societe.example", "<user>"),
        ("SEP00AA20011234", "<line>"),
        ("x-DUPONT_7, dupont's (dupont)", "<user>, <user>'s (<user>)"),
        ("<sip:2001@pub>;tag=1", "<<line>>;tag=1"),
        // What is between its letters doesn't hide it.
        ("ext 20-01 or 2.0.0.1", "ext <line> or <address>"),
        ("20 01 rings", "<line> rings"),
        ("d.u.p.o.n.t is busy", "<user> is busy"),
        // A piece of a name says it nearly as well.
        ("no user dupon", "no user <...>"),
        ("cucm:2001 cucm:5550 cucm:5060", "<server> <server> <server>:5060"),
        // An address, not the line it begins as.
        ("2001:db8::1", "<address>"),
    ] {
        assert_eq!(w.theirs(said), kept, "{said}");
    }
    // One that isn't ASCII, spelled as it is typed, without its accents, or in bytes read twice.
    let mut w = Words::new(false);
    w.hide("jérôme", "<user>");
    for said in ["Jérôme", "JEROME", "jerome7", "j\u{fffd}r\u{fffd}me", "jÃ©rÃ´me", "j%C3%A9r%C3%B4me", "佐藤"] {
        assert!(["<user>", "<name>", "<...>"].contains(&w.theirs(said).as_str()), "{said}: {}", w.theirs(said));
    }
    // A port that is a line's number.
    let mut w = words(false);
    w.hide("5061", "<line>");
    assert_eq!(w.theirs("cucm:5061 cucm:5060"), "<server> <server>:5060");
    // Several words, and short ones.
    let mut w = Words::new(false);
    w.hide("Al O'Brien", "<user>");
    w.hide("42", "<line>");
    assert_eq!(w.theirs("al called o'brien from 5421, all right"), "<user> called o'<user> from <line>, all right");
}

#[test]
fn what_nobody_told_us_of_is_masked_by_its_look() {
    for (said, kept) in [
        // Six digits or more, however they are written.
        ("to 0123456789 now", "to <number> now"),
        ("to 01 23 45 67 89 now", "to <number> now"),
        ("to +44 (0)20 7946 now", "to <number> now"),
        ("id A12345678z", "id <number>"),
        ("tel:123456", "<number>"),
        // Addresses.
        ("at 10.1.2.3/24", "at <address>/24"),
        ("ip-10-1-2-3 left", "<address> left"),
        ("at [2001:db8::1]:x fe80::1%eth0 ::1", "at [<address>]:x <address> <address>"),
        ("at 2001:db8:1:", "at <address>:"),
        // Hardware.
        ("mac aa:bb:cc:dd:ee:ff aa-bb-cc-dd-ee-ff", "mac <device> <device>"),
        ("mac 0a0b.0c0d.0e0f", "mac <device>"),
        // Mail and hosts.
        ("zoe@studio, STUDIO\\zoe, z%EAne", "<name>, <name>, <...>"),
        ("from voip01, sub-7a, a.lan2:99", "from <name>, <name>, <name>"),
        // Days, hours, and the few codes a refusal has.
        ("on 2026-12-24 at 10:30:59", "on 2026-12-24 at 10:30:59"),
        ("on 2026-13-24 at 10:61:59", "on <number> at <address>"),
        ("TLSv1.2, SHA256, IPv6, X.509, H.323, 488", "TLSv1.2, SHA256, IPv6, X.509, H.323, 488"),
    ] {
        assert_eq!(words(false).theirs(said), kept, "{said}");
    }
}

#[test]
fn a_servers_words_stay_on_one_short_line() {
    for (shown, last) in [(false, "<name>"), (true, "?")] {
        let said = words(shown).theirs("a\r\nyes\u{1b}[2J\u{202E}x\u{2028}\u{200B}y \u{e9}\0");
        assert_eq!(said, format!("a yes [2Jx y {last}"));
        let long = words(shown).theirs(&"ab ".repeat(100_000));
        assert!(long.len() <= LONGEST + 3 && long.ends_with("..."));
    }
    // Cut nowhere that leaves the beginning of a name.
    for spaces in LONGEST - 8..LONGEST + 2 {
        let said = words(false).theirs(&format!("{}riley", "- ".repeat(spaces / 2)));
        assert!(!said.contains("ril"), "{said}");
    }
    let said = words(false).theirs(&format!("{}riley", " ".repeat(READ - 3)));
    assert_eq!(said, "");
}

/// What of `name` is found in `said`, in either's case: the whole of it, or four characters of it in
/// a row, within a word. What stands for a name isn't looked at.
fn left_of(name: &str, said: &str) -> Option<String> {
    let mut said = said.to_ascii_lowercase();
    for mask in ["server", "line", "user", "device", "certificate", "address", "name", "number", "..."] {
        said = said.replace(&format!("<{mask}>"), "\n");
    }
    let parts = |t: &str| t.split(|c: char| c.is_whitespace() || APART.contains(&c)).map(str::to_string).collect::<Vec<_>>();
    let (said, name) = (parts(&said), parts(&name.to_ascii_lowercase()));
    if let [name] = &name[..]
        && let Some(w) = said.iter().find(|w| w.contains(name.as_str()))
    {
        return Some(w.clone());
    }
    let pieces = name.iter().flat_map(|p| p.as_bytes().windows(4));
    pieces.map(|p| String::from_utf8_lossy(p).to_string()).find(|p| said.iter().any(|w| w.contains(p.as_str())))
}

/// A name written with something between its letters, in capitals or cut.
fn written(name: &str, how: u8, from: usize, len: usize) -> String {
    let cut = |t: &str| t.chars().skip(from % t.chars().count().max(1)).take(len.max(4)).collect::<String>();
    match how % 6 {
        0 => name.to_string(),
        1 => name.to_ascii_uppercase(),
        2 => cut(name),
        3 => name.chars().flat_map(|c| [c, '-']).collect(),
        4 => name.chars().flat_map(|c| [c, '\u{200B}']).collect(),
        _ => cut(&name.to_ascii_uppercase()),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Whatever the server writes around them, neither a name known nor four characters of one in a
    /// row are said, nor a number of six digits.
    #[test]
    fn nothing_of_a_name_is_left(
        line in "\\+?[0-9]{1,15}",
        user in "[a-zA-Z0-9][a-zA-Z0-9._@ '%-]{0,20}",
        accented in "[a-zéèôß]{1,3}[a-z]{0,8}",
        device in "[0-9A-F]{12}",
        host in "[a-z0-9][a-z0-9-]{0,11}(\\.[a-z0-9]{1,10}){0,3}",
        around in prop::collection::vec(("[ -~é]{0,12}", 0usize..8, any::<u8>(), any::<usize>(), 0usize..12, "[ -~]{0,8}"), 1..8),
    ) {
        let names = [&line, &user, &accented, &device, &host];
        let mut w = Words::new(false);
        for (name, word) in names.iter().zip(["<line>", "<user>", "<certificate>", "<device>", "<server>"]) {
            w.hide(name, word);
        }
        let text: String = around.iter().map(|(before, which, how, from, len, after)| {
            let name = names.get(*which).map(|n| written(n, *how, *from, *len)).unwrap_or_default();
            format!("{before}{name}{after}")
        }).collect();
        let said = w.theirs(&text);
        prop_assert!(said.is_ascii() && said.len() <= LONGEST + 3 && !said.bytes().any(|b| b.is_ascii_control()), "{said:?}");
        for name in names {
            prop_assert_eq!(left_of(name, &said), None, "{:?} is left of {:?}: {:?}", name, text, said);
        }
        prop_assert!(!said.as_bytes().windows(6).any(|w| w.iter().all(u8::is_ascii_digit)), "{said:?}");
        prop_assert!(!said.contains('@'), "{said:?}");
    }
}
