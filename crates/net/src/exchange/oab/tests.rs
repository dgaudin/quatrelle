// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The offline address book read: the specification's own example, compressed blocks, files that
//! lie about their sizes, and where it's asked for.

use quatrelle_model::AddresseeKind;
use quatrelle_model::addr::directory::Colleague;
use quatrelle_model::addr::directory::book::Book;

use super::blocks::Blocks;
use super::*;

/// The unpacked example of [MS-OXOAB] 3.3: "Flat OAB header version 32, serial 7FC0DAF7,
/// records 2".
fn example() -> Vec<u8> {
    let mut b = Vec::new();
    let long = |b: &mut Vec<u8>, n: u32| b.extend(n.to_le_bytes());
    for n in [0x20, 0x7FC0_DAF7, 2, 0x5C, 4, 0x6800_001F, 0, 0x6804_001E, 0, 0x6801_0003, 0, 0x6802_001E, 0] {
        long(&mut b, n);
    }
    for n in [6, 0x3003_001E, 2, 0x39FE_001F, 2, 0x3001_001F, 1, 0x0FFE_0003, 0, 0x3900_0003, 0, 0x6805_1003, 0] {
        long(&mut b, n);
    }
    long(&mut b, 0x42);
    b.push(0xF0);
    b.extend(b"\\Global Address List\0/\0\x06d4f244a8-a8ec-442a-87a3-5236f82cabdc\0");
    for (size, who, address, name) in
        [(0x80, "Lisa Miller", "LisaM@example.com", "Lisa Miller"), (0x8C, "Administrator", "Administrator@example.com", "Administrator")]
    {
        long(&mut b, size);
        b.push(0xF8);
        b.extend(format!("/o=example/ou=Exchange Administrative Group (FYDIBOHF23SPDLT)/cn=Recipients/cn={who}\0{address}\0{name}\0").bytes());
        b.extend([6, 0]);
    }
    b
}

/// An unpacked file of these people, with every column a line shows.
pub(crate) fn details(people: &[Colleague]) -> Vec<u8> {
    let tags = [0x3001_001Fu32, 0x39FE_001F, 0x3A17_001F, 0x3A18_001F, 0x3A19_001F, 0x3A08_001F, 0x0FFE_0003, 0x3905_0003, 0x8C9E_0102, 0x3A1B_101F];
    let mut b = Vec::new();
    for n in [0x20, 0, people.len() as u32, 12 + tags.len() as u32 * 8, 0, tags.len() as u32] {
        b.extend(n.to_le_bytes());
    }
    tags.iter().for_each(|t| b.extend([t.to_le_bytes(), [0; 4]].concat()));
    b.extend(4u32.to_le_bytes());
    for c in people {
        let mut r = vec![0u8, 0xC0];
        for (i, text) in [&c.name, &c.address, &c.title, &c.department, &c.office, &c.phone].into_iter().enumerate() {
            if !text.is_empty() {
                r[0] |= 0x80 >> i;
                r.extend(text.bytes().chain([0]));
            }
        }
        r[0] |= 0x03;
        let room = c.kind == AddresseeKind::Room;
        r.extend([6, 0x84, if room { 7 } else { 0 }, 0, 0, 0x40]);
        // A picture, and two other phone numbers.
        r.extend([0x81, 0x90].into_iter().chain([9; 0x90]).chain([2]).chain(*b"1\x002\x00"));
        b.extend((r.len() as u32 + 4).to_le_bytes());
        b.extend(r);
    }
    b
}

/// A chunk of an LZX stream left uncompressed inside ([MS-PATCH] 2.3.1.3, 3.1).
fn stored(first: bool, data: &[u8]) -> Vec<u8> {
    let n = data.len() as u32;
    // The first chunk's E8 bit, the kind (3) and the size, then zeros up to 32 bits.
    let bits = if first { (3 << 28) | (n << 4) } else { (3 << 29) | (n << 5) };
    let mut b = [((bits >> 16) as u16).to_le_bytes(), (bits as u16).to_le_bytes()].concat();
    (0..3).for_each(|_| b.extend(1u32.to_le_bytes()));
    b.extend(data);
    b.resize(b.len().next_multiple_of(2), 0);
    b
}

/// `file` in the compressed form, in blocks of `most`: LZX and raw ones in turn.
pub(crate) fn packed(file: &[u8], most: usize) -> Vec<u8> {
    let mut b = Vec::new();
    [3, 1, most as u32, file.len() as u32].iter().for_each(|n| b.extend(n.to_le_bytes()));
    for (i, block) in file.chunks(most).enumerate() {
        let mut data = Vec::new();
        if i.is_multiple_of(2) {
            for (k, chunk) in block.chunks(32 << 10).enumerate() {
                let chunk = stored(k == 0, chunk);
                data.extend((chunk.len() as u16).to_le_bytes());
                data.extend(chunk);
            }
        } else {
            data.extend(block);
        }
        let head = [u32::from(i.is_multiple_of(2)), data.len() as u32, block.len() as u32, crc32fast::hash(block)];
        head.iter().for_each(|n| b.extend(n.to_le_bytes()));
        b.extend(data);
    }
    b
}

fn colleague(i: u32) -> Colleague {
    Colleague {
        name: format!("Person {i:05}"),
        address: format!("p{i}@contoso.example"),
        kind: if i % 100 == 7 { AddresseeKind::Room } else { AddresseeKind::Person },
        title: "Engineer".into(),
        office: if i.is_multiple_of(3) { "B12".into() } else { String::new() },
        ..Default::default()
    }
}

#[test]
fn the_specifications_example_is_read() {
    let file = example();
    // Its own checksum, of all that follows the header, as the specification computes it.
    assert_eq!(!crc32fast::hash(&file[12..]), 0x7FC0_DAF7);
    let book = Book::from(read(&packed(&file, 0x4_0000)).unwrap());
    let all: Vec<(String, String, AddresseeKind)> = (0..book.len()).filter_map(|i| book.get(i)).map(|c| (c.name, c.address, c.kind)).collect();
    let person = |name: &str, address: &str| (name.to_string(), address.to_string(), AddresseeKind::Person);
    assert_eq!(all, [person("Administrator", "Administrator@example.com"), person("Lisa Miller", "LisaM@example.com")]);
}

#[test]
fn a_big_address_book_is_read_block_by_block() {
    let people: Vec<Colleague> = (0..5_000).map(colleague).collect();
    let book = Book::from(read(&packed(&details(&people), 0x4_0000)).unwrap());
    assert_eq!(book.len(), 5_000);
    assert_eq!((book.get(4_999), book.get(107)), (Some(colleague(4_999)), Some(colleague(107))));
}

/// Cut anywhere, lengthened, or lying about any size, it's refused, or read within its bounds:
/// never a part taken for the whole.
#[test]
fn a_file_that_lies_is_refused() {
    let good = packed(&details(&(0..3).map(colleague).collect::<Vec<_>>()), 0x4_0000);
    for cut in 0..good.len() {
        assert!(read(&good[..cut]).is_err(), "cut at {cut}");
    }
    assert!(read(&[good.clone(), vec![0]].concat()).is_err(), "a byte too many");
    // The header: sizes no file has, unpacked or by block.
    for (at, what) in [(8, "the largest block"), (12, "the unpacked size")] {
        let mut bad = good.clone();
        bad[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&bad).is_err(), "{what}");
    }
    // A block that unpacks to nothing, for ever.
    let empty = [vec![3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 4, 0, 9, 0, 0, 0], [0; 16].repeat(1000)].concat();
    assert_eq!(read(&empty), Err("a block larger than the file says"));
    // The unpacked file's own sizes: people, columns, a record.
    let plain = details(&[colleague(1)]);
    for at in [8, 12, 16, 20] {
        let mut bad = plain.clone();
        bad[at..at + 4].copy_from_slice(&0x00FF_FFFFu32.to_le_bytes());
        assert!(read(&packed(&bad, 0x4_0000)).is_err(), "at {at}");
    }
    let mut damaged = good.clone();
    let last = damaged.len() - 30;
    damaged[last] ^= 1;
    assert_eq!(read(&damaged), Err("a damaged block"));
}

#[test]
fn a_block_that_makes_the_crate_panic_is_refused() {
    for seed in 0..2_000u32 {
        let mut n = seed;
        let mut data = vec![0u8; 64];
        data.iter_mut().for_each(|b| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            *b = (n >> 16) as u8;
        });
        let file = [vec![3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 4, 0, 0, 128, 0, 0, 1, 0, 0, 0, 66, 0, 0, 0, 0, 128, 0, 0, 0, 0, 0, 0, 64, 0], data].concat();
        assert!(Blocks::new(&file).unwrap().bytes(1).is_err());
    }
}

/// The sign-in goes to the server the account is on, whatever address the answer names; a file is
/// a name in that folder.
#[test]
fn it_is_asked_for_only_where_the_account_is() {
    let ews = "https://mail.example.com/EWS/Exchange.asmx";
    let said = |url: &str| {
        address(
            ews,
            &format!(
                "<Autodiscover><Response><Account><Protocol><Type>EXCH</Type><OABUrl>{url}</OABUrl></Protocol></Account></Response></Autodiscover>"
            ),
        )
    };
    let id = "d4f244a8-a8ec-442a-87a3-5236f82cabdc";
    let here = Some(format!("https://mail.example.com/OAB/{id}/"));
    assert_eq!(said(&format!("https://mail.example.com/OAB/{id}/")), here);
    assert_eq!(said(&format!("https://evil.example.org/oab/{id}")), here);
    for bad in [
        "Public Folder",
        "",
        "https://mail.example.com/OAB/../EWS/",
        "https://mail.example.com/x/OAB/a/",
        "https://mail.example.com/OAB/a?b/",
        "file:///OAB/a/",
    ] {
        assert_eq!(said(bad), None, "{bad}");
    }
    let list = |dn: &str, attrs: &str, file: &str| {
        manifest(&format!(
            "<OAB><OAL id=\"1\" dn=\"/other\" name=\"x\"/><OAL id=\"2\" dn=\"{dn}\" name=\"\\Global Address List\"><Full {attrs}>{file}</Full></OAL></OAB>"
        ))
    };
    let whole = "seq=\"6\" ver=\"32\" size=\"900\" uncompressedsize=\"2000\" SHA=\"00\"";
    assert_eq!(list("/", whole, " a-data-6.lzx "), Some(Full { file: "a-data-6.lzx".into(), seq: 6, size: 900 }));
    assert_eq!(list("/more", whole, "a.lzx"), None);
    for file in ["../a.lzx", "a/b.lzx", "https://evil.example.org/a.lzx", "a.lzx?x", "", "a.exe"] {
        assert_eq!(list("/", whole, file), None, "{file}");
    }
    for attrs in [
        "seq=\"6\" ver=\"32\" size=\"99999999999\"",
        "seq=\"6\" ver=\"32\" size=\"9\" uncompressedsize=\"99999999999\"",
        "seq=\"6\" ver=\"30\" size=\"9\"",
        "ver=\"32\" size=\"9\"",
        "seq=\"6\" ver=\"32\" size=\"0\"",
    ] {
        assert_eq!(list("/", attrs, "a.lzx"), None, "{attrs}");
    }
}

/// The fuzz target's seeds (`fuzz/seeds/address_book`), each after the byte that says what it's
/// read as. Written again: `cargo test -p quatrelle-net write_address_book_fuzz_seeds -- --ignored`.
#[test]
#[ignore = "writes the fuzz target's seeds"]
fn write_address_book_fuzz_seeds() {
    use crate::fakes::fake_ews::mapi::nspi;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/address_book");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, kind: u8, body: &[u8]| std::fs::write(dir.join(name), [&[kind], body].concat()).unwrap();
    let people: Vec<Colleague> = (0..3).map(colleague).collect();
    let tags = [0x3001_001F, 0x39FE_001F, 0x3A17_001F, 0x3A18_001F, 0x3A19_001F, 0x3A08_001F, 0x3905_0003];
    write("bind", 0, &[0; 28]);
    write("rows", 1, &nspi::rows(0, 3, &tags, &people.iter().map(Some).collect::<Vec<_>>()));
    write("seek", 2, &nspi::rows(1, 3, &tags, &[]));
    write("oab_example", 5, &packed(&example(), 0x4_0000));
    write("oab_people", 6, &details(&people));
    write("copy", 7, b"per\nPerson 00001\tp1@contoso.example\tperson\tEngineer\nZoe Park\tzoe@contoso.example\n");
    let list =
        r#"<OAB><OAL dn="/" name="\Global Address List"><Full seq="4" ver="32" size="900" uncompressedsize="2000">a1-data-4.lzx</Full></OAL></OAB>"#;
    write("manifest", 4, list.as_bytes());
    let xml = "<Autodiscover><Response><Account><Protocol><Type>EXPR</Type><OABUrl>https://mail.example.com/OAB/a1/</OABUrl></Protocol>\
               <Protocol Type=\"mapiHttp\" Version=\"1\"><AddressBook><ExternalUrl>https://mail.example.com/mapi/nspi/?MailboxId=a1@example.com</ExternalUrl></AddressBook></Protocol></Account></Response></Autodiscover>";
    write("autodiscover", 3, xml.as_bytes());
    let card = "<ResolutionSet IncludesLastItemInRange=\"true\"><Resolution><Mailbox><Name>Ana</Name><EmailAddress>ana@example.com</EmailAddress></Mailbox><Contact><DisplayName>Ana</DisplayName>\
                <JobTitle>Engineer</JobTitle><Department>Research</Department><PhoneNumbers><Entry Key=\"BusinessPhone\">1</Entry></PhoneNumbers>\
                <ManagerMailbox><Mailbox><Name>Zoe</Name><EmailAddress>zoe@example.com</EmailAddress></Mailbox></ManagerMailbox>\
                <DirectReports><Mailbox><Name>Bo</Name><EmailAddress>bo@example.com</EmailAddress></Mailbox></DirectReports></Contact></Resolution></ResolutionSet>";
    write("people", 8, card.as_bytes());
    write("card", 9, card.as_bytes());
}
