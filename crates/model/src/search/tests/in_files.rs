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

/// What a stranger wrote in a file fills no memory: no more than so many words of a message, none
/// new once there are so many in all, and no number. What the index has already is added all the
/// same: a full one still finds what comes next by the words everyone uses.
#[test]
fn a_file_of_words_found_nowhere_else_is_bounded() {
    let mut ix = Index::new();
    assert_eq!(ix.add_within(0, "one two one two", 3, 100), (1, true));
    assert_eq!(ix.add_within(0, "two three", 1, 100), (0, true), "all in");
    assert_eq!(ix.add_within(0, "one three two four", 0, 100), (0, false), "one is left out");
    assert_eq!((ix.words(), ix.prefix("four").len()), (3, 0));
    assert_eq!(ix.add_within(1, "five two one", 100, 3), (98, false), "full: those it has only");
    assert_eq!((ix.prefix("one"), ix.prefix("five").len()), ([0, 1].into(), 0));
    let mut ix = Index::new();
    assert!(ix.add_within(0, "Invoice 2026-118, 1240.50 EUR, 12345ab, A4 covid19", 100, 100).1);
    for (word, found) in [("invoice", 1), ("eur", 1), ("a4", 1), ("covid19", 1), ("2026", 0), ("118", 0), ("1240", 0), ("50", 0), ("12345ab", 0)] {
        assert_eq!(ix.prefix(word).len(), found, "{word}");
    }
}

/// A phrase with a number in it is found by its words: the file itself says the rest.
#[test]
fn a_number_in_a_phrase_doesnt_hide_it() {
    let mut ix = Index::new();
    ix.add(0, "a subject");
    let mut files = Index::new();
    files.add_within(0, "invoice 2026", 100, 100);
    let beside = |w: &str, docs: std::ops::Range<u64>, out: &mut BTreeSet<u32>| {
        out.extend(files.prefix(w).into_iter().filter(|d| docs.contains(&u64::from(*d))))
    };
    let of = |ix: &Index, q: &str| ix.candidates_in(&Query::parse(q), .., &|w, d, out| beside(w, d.clone(), out)).len();
    assert_eq!((of(&ix, "\"invoice 2026\""), of(&ix, "infile:\"invoice 2026\""), of(&ix, "infile:\"receipt 2026\"")), (1, 1, 0));
    assert_eq!((of(&ix, "infile:2026"), of(&ix, "infile:\"2026\"")), (0, 0), "alone, it isn't looked for");
    // In the messages themselves the number still tells one from another: thousands say "invoice".
    for d in 1..50 {
        ix.add(d, &format!("invoice {}", 4000 + d));
    }
    assert_eq!((of(&ix, "\"invoice 4021\""), of(&ix, "\"invoice 2026\"")), (2, 1), "it, and the one whose file may say it");
    assert_eq!(ix.candidates(&Query::parse("\"invoice 4021\"")).len(), 1, "no files known");
}

/// Two words asked of the files are found in two files of a message, by the index and by reading
/// them alike.
#[test]
fn words_may_be_in_two_files() {
    let files = [FileText { name: "a".into(), text: "the lease".into() }, FileText { name: "b".into(), text: "the rent".into() }];
    let m = Summary { subject: "Papers".into(), ..Default::default() };
    let holds = |field: Field, ws: &[&str]| {
        let term = Term::Words(field, ws.iter().map(|w| w.to_string()).collect());
        let q = Query { clauses: vec![Clause { term, negated: false }], ..Default::default() };
        q.matches(&Doc { summary: &m, body: Some("text"), names: None, files: Some(&files), indexed: false, awaiting: false })
    };
    assert!(holds(Field::Files, &["lease", "rent"]) && holds(Field::Any, &["papers", "rent"]));
    assert!(!holds(Field::Files, &["lease", "papers"]));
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
