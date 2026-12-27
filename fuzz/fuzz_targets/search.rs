// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the user types in the search box (and saved searches read back): the query language,
//! the query checked against a message and its text, folding, the index, the Advanced search form, the server-side forms of a search, and IMAP's modified UTF-7. The
//! same text taken as a sender's name and address, checked for passing as someone else (a
//! look-alike domain, a known person's name on another address) and for coming from outside.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_model::dates::Clock;
use quatrelle_model::search::{Advanced, Doc, FileText, FolderIndex, Index, Query, fold_word, index_tokens, parts, tokens};
use quatrelle_model::{lookalike, utf7};

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let mut q = Query::parse(&text);
    // A clock read from the input too, so dates are placed at the ends of time.
    let now = data.get(..8).and_then(|b| b.try_into().ok()).map_or(0, i64::from_le_bytes);
    q.resolve(&Clock::new(now, 3600));
    let _ = q.index_words();
    let _ = q.needs_body();
    // The query checked against a message whose fields, body and files' names are the same text, its dates
    // from the input too (sent at `now`, received at the next eight bytes), then the text folded
    // and indexed.
    let received = data.get(8..16).and_then(|b| b.try_into().ok()).map_or(0, i64::from_le_bytes);
    let m = quatrelle_model::Summary { subject: text.to_string(), preview: text.to_string(), date: now, received, ..Default::default() };
    let _ = q.dates_hold(&m);
    let files = [FileText { name: text.to_string(), text: text.to_string() }];
    let awaiting = data.len() % 2 == 0;
    let _ = q.matches(&Doc { summary: &m, body: Some(&text), names: Some(&text), files: Some(&files), indexed: false, awaiting });
    let _ = q.matches(&Doc { summary: &m, body: None, names: None, files: None, indexed: true, awaiting: false });
    let _ = tokens(&fold_word(&text)).count();
    let _ = index_tokens(&text).map(|w| parts(&w).count()).sum::<usize>();
    let mut ix = Index::new();
    ix.add(0, &text);
    let _ = ix.candidates(&q);
    // With the words of its files beside it, numbers aside.
    let mut beside = Index::new();
    beside.add_within(0, &text, 1000, 1000);
    let _ = ix.candidates_in(&q, .., &|w, docs, out| out.extend(beside.prefix(w).into_iter().filter(|d| docs.contains(&u64::from(*d)))));
    // The same bytes as a folder's kept index (`search.idx`, a cache file: hostile), and what a
    // later run does with one: messages taken out, the rest numbered again, written back.
    let _ = Index::from_bytes(data);
    if let Some(mut fi) = FolderIndex::from_bytes("a1", "INBOX", data) {
        let keep: Vec<bool> = (0..fi.keys.len()).map(|i| data.get(i).is_some_and(|b| b % 2 == 0)).collect();
        fi.retain(&keep);
        let _ = fi.index.candidates(&q);
        let _ = FolderIndex::from_bytes("a1", "INBOX", &fi.to_bytes());
    }
    let a = Advanced::from_query(&text);
    let _ = Advanced::from_query(&a.to_query());
    let _ = quatrelle_jmap::search_filter(&text);
    let _ = utf7::encode(&utf7::decode(&text));
    let (name, email) = text.split_once('\n').unwrap_or((&text, &text));
    let known = ["paypal.com".to_string(), "studio.example".to_string(), lookalike::domain_of(email)].into();
    let _ = lookalike::check_sender(&quatrelle_model::EmailAddress::new(name, email), &known);
    let _ = lookalike::skeleton(email);
    let mut people = lookalike::KnownPeople::new();
    people.add(&quatrelle_model::EmailAddress::new("Jane Director", "jane@studio.example"));
    people.add(&quatrelle_model::EmailAddress::new(email, name));
    let check = lookalike::SenderCheck::new(known, people, [name.to_string()]);
    let from = quatrelle_model::EmailAddress::new(name, email);
    let _ = check.check(&from);
    let _ = lookalike::name_key(name);
    let _ = lookalike::is_free_mail(email);
    let org = lookalike::clean_domain(name).into_iter().collect();
    let _ = lookalike::is_external(email, &org);
});
