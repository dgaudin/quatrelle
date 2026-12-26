// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the files attached say: found by a word looked for anywhere, and by `infile:` alone.

use super::*;

fn files() -> Vec<FileText> {
    vec![
        FileText { name: "Lease.pdf".into(), text: "The tenant pays\nthe deposit".into() },
        FileText { name: "Costs.xlsx".into(), text: "Travel 4815.16".into() },
    ]
}

/// Read in the files' texts, with nothing vouched for.
#[test]
fn words_are_found_in_the_files_and_infile_looks_nowhere_else() {
    let m = sample();
    let files = files();
    let is = |q: &str| {
        Query::parse(q).matches(&Doc { summary: &m, body: Some("See attached"), names: None, files: Some(&files), indexed: false, awaiting: false })
    };
    for q in [
        "deposit",
        "infile:deposit",
        "infiles:TENANT",
        "\"pays the deposit\"",
        "infile:\"pays the deposit\"",
        "infile:4815.16",
        "-infile:attached",
        "travel infile:deposit",
        "infile:absent OR infile:travel",
    ] {
        assert!(is(q), "{q}");
    }
    for q in [
        "infile:attached",
        "infile:lease",
        "body:deposit",
        "attachment:deposit",
        "-deposit",
        "-infile:deposit",
        "infile:\"deposit travel\"",
        "subject:deposit",
    ] {
        assert!(!is(q), "{q}");
    }
    let unknown = |q: &str| {
        Query::parse(q).matches(&Doc { summary: &m, body: Some("See attached"), names: None, files: None, indexed: false, awaiting: false })
    };
    assert!(!unknown("infile:deposit") && !unknown("deposit") && unknown("-infile:deposit"));
}

/// The words kept beside the index: for a word anywhere they count with the index's, for
/// `infile:` alone, for the other fields never.
#[test]
fn the_words_beside_the_index_narrow_too() {
    let mut ix = Index::new();
    for (d, text) in [(0, "budget from ana"), (1, "ana says hello"), (2, "budget jun")] {
        ix.add(d, text);
    }
    let mut inside = Index::new();
    inside.add(1, "the budget");
    let beside = |w: &str, r: std::ops::Range<u64>, out: &mut BTreeSet<u32>| {
        out.extend(inside.lists(w).flatten().copied().filter(|d| r.contains(&u64::from(*d))));
    };
    let found = |q: &str| ix.candidates_in(&Query::parse(q), .., &beside).into_iter().collect::<Vec<_>>();
    assert_eq!(found("budget"), [0, 1, 2]);
    assert_eq!(found("budget ana"), [0, 1], "a word in the message, the other in its file");
    assert_eq!(found("infile:budget"), [1]);
    assert_eq!(found("infile:budget jun"), [0u32; 0]);
    assert_eq!(found("subject:budget"), [0, 2]);
    assert_eq!(ix.candidates_in(&Query::parse("budget"), 2.., &beside).into_iter().collect::<Vec<_>>(), [2]);
    assert!(ix.candidates(&Query::parse("infile:budget")).is_empty(), "no files known");
}

/// A document is given so many new words and no more, those it has already aside.
#[test]
fn a_document_is_given_so_many_words() {
    let mut ix = Index::new();
    assert_eq!(ix.add_at_most(0, "one two one two", 3), 1);
    assert_eq!(ix.add_at_most(0, "two three four five", 1), 0);
    assert_eq!((ix.words(), ix.prefix("three").len(), ix.prefix("four").len()), (3, 1, 0));
    assert_eq!(ix.add_at_most(1, "anything", 0), 0);
    assert_eq!(ix.len(), 2, "it's a document all the same");
}

/// What the index settles isn't read again; a phrase, a word left out, a side of an `OR` are.
#[test]
fn when_the_files_texts_are_read() {
    for (q, needs) in [
        ("budget", false),
        ("infile:budget", false),
        ("subject:\"a b\"", false),
        ("infile:\"a b\"", true),
        ("-budget", true),
        ("a OR b", true),
        ("infile:a.b", true),
        ("body:x", false),
    ] {
        assert_eq!(Query::parse(q).needs_files(), needs, "{q}");
    }
    assert!(!Query::parse("infile:\"a b\"").needs_body(), "its own text isn't read for that");
    let m = sample();
    let vouched = |q: &str| Query::parse(q).matches(&Doc { summary: &m, body: None, names: None, files: None, indexed: true, awaiting: false });
    assert!(vouched("infile:deposit") && !vouched("infile:deposit OR infile:x") && !vouched("infile:\"a b\""));
}
