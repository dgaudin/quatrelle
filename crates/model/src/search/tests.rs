// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The search model's tests: queries, the index, and what's kept of it.

use super::*;
mod date_terms;
mod in_files;
mod or_terms;

use std::collections::BTreeSet;

use proptest::strategy::Strategy as _;

use crate::{EmailAddress, Flags, MessageKey};

fn sample() -> Summary {
    Summary {
        subject: "Project kickoff: storyboards".into(),
        from: EmailAddress::new("Zoe Park", "zoe@studio.example"),
        to: vec![EmailAddress::new("Ann", "ann@studio.example")],
        preview: "Bring the sketches for the opening scene".into(),
        has_attachments: true,
        flags: Flags { seen: false, flagged: true, ..Default::default() },
        ..Default::default()
    }
}

fn q(s: &str, m: &Summary) -> bool {
    Query::parse(s).matches(&Doc { summary: m, body: None, names: None, files: None, indexed: false, awaiting: false })
}

/// Whitespace between `field:` and its value is tolerated.
#[test]
fn whitespace_between_field_and_value() {
    let m = sample();
    assert_eq!(Query::parse("from: zoe").clauses, Query::parse("from:zoe").clauses);
    assert_eq!(Query::parse("FROM:   \"zoe park\"  -is:  read").clauses, Query::parse("from:\"zoe park\" -is:read").clauses);
    assert!(q("from: zoe", &m) && !q("from: ann", &m) && q("to: ann", &m) && q("-is: read", &m));
    // Unknown prefixes stay plain words, and so does a trailing `from:`.
    assert_eq!(Query::parse("note: zoe").clauses.len(), 2);
    assert_eq!(Query::parse("zoe from:").clauses.len(), 2);
    assert!(Query::parse("from:\t\n").clauses.len() == 1);
}

/// Sizes, and lists matching any of their names.
#[test]
fn sizes_and_lists() {
    let mut m = sample();
    m.size = 300 * 1024;
    assert!(q("larger:100KB", &m) && q("larger:100kb", &m) && !q("larger:1MB", &m) && q("smaller:0.5mb", &m) && !q("smaller:300K", &m));
    assert!(q("-larger:1MB", &m) && q("larger:307199", &m) && !q("larger:307200", &m));
    // Not sizes: plain words, never a crash.
    for junk in ["larger:", "larger:big", "larger:-5", "larger:1e999MB", "larger:NaN", "smaller:12XB", "larger:99999999999999999999GB"] {
        let _ = q(junk, &m);
    }
    assert_eq!(Query::parse("larger:99999999999999999999GB").clauses[0].term, Term::Size(true, 1024u64.pow(4)));
    // A space before the unit, quoted or not, is still one size (it was 2 bytes and "mb").
    for spaced in ["larger:2 MB", "larger:\"2 MB\"", "larger:2 mb budget"] {
        let parsed = Query::parse(spaced);
        assert_eq!(parsed.clauses[0].term, Term::Size(true, 2 << 20), "{spaced}");
        assert_eq!(parsed.clauses.len(), 1 + usize::from(spaced.ends_with("budget")), "{spaced}");
    }
    assert_eq!(Query::parse("larger:2 m&m").clauses.len(), 2, "a word that only starts like a unit stays a word");
    assert!(q("from:ana,zoe", &m) && q("from:\"zoe park\",ann", &m) && !q("from:ana,jun", &m) && q("to:x,ann", &m));
    assert!(!q("-from:ana,zoe", &m) && q("from:zoe,", &m) && q("from:,zoe", &m));
    assert_eq!(Query::parse("from:,,").clauses.len(), 1, "commas alone: a phrase to look for");
    assert!(matches!(&Query::parse("from:a,b,c").clauses[0].term, Term::AnyOf(v) if v.len() == 3));
}

#[test]
fn parsing() {
    let p = Query::parse("from:zoe \"opening scene\" -is:read has:attachment");
    assert_eq!(p.clauses.len(), 4);
    assert_eq!(p.clauses[0].term, Term::Words(Field::From, vec!["zoe".into()]));
    assert_eq!(p.clauses[1].term, Term::Phrase(Field::Any, "opening scene".into()));
    assert!(p.clauses[2].negated);
    assert!(Query::parse("   ").is_empty());
    assert_eq!(Query::parse("subject:\"a b\"").clauses[0].term, Term::Phrase(Field::Subject, "a b".into()));
}

#[test]
fn matching() {
    let m = sample();
    assert!(q("proj", &m));
    assert!(q("from:zoe", &m));
    assert!(!q("from:ann", &m));
    assert!(q("to:ann", &m));
    assert!(q("subject:kickoff is:unread is:flagged", &m));
    assert!(q("hasattachments:yes", &m));
    assert!(!q("is:read", &m));
    assert!(q("\"opening scene\"", &m));
    assert!(!q("\"scene opening\"", &m));
    assert!(q("-from:ann", &m));
    assert!(q("zoe@studio.example", &m));
    assert!(q("body:sketches", &m));
    assert!(!q("is:important", &m) && !q("is:categorized", &m));
    let mut m2 = m.clone();
    m2.importance = 1;
    m2.flags.keywords = vec!["$Pinned".into(), "work".into()];
    assert!(q("is:important is:categorized", &m2));
    assert!(!q("is:complete", &m2));
    m2.flags.keywords.push(crate::FOLLOW_UP_COMPLETE.into());
    m2.flags.flagged = false;
    assert!(q("is:complete", &m2) && q("is:completed", &m2) && q("IS:Complete", &m2) && !q("-is:complete", &m2));
    // Flagged again elsewhere, the keyword left behind: flagged, as the list shows it.
    m2.flags.flagged = true;
    assert!(!q("is:complete", &m2) && q("-is:complete", &m2) && q("is:flagged", &m2));
    m2.flags.keywords.retain(|k| k != crate::FOLLOW_UP_COMPLETE);
    let label = Query { clauses: vec![Clause { term: Term::Categorized(vec!["$label1".into()]), negated: false }], problems: Vec::new() };
    assert!(!label.matches(&Doc { summary: &m2, body: None, names: None, files: None, indexed: false, awaiting: false }));
    assert!(Query::parse("").matches(&Doc { summary: &m, body: None, names: None, files: None, indexed: false, awaiting: false }));
}

#[test]
fn index_narrows_without_missing() {
    let a = sample();
    let mut b = sample();
    b.subject = "Invoice October".into();
    b.preview = "Payment due".into();
    let mut ix = Index::new();
    ix.add(0, &summary_text(&a));
    ix.add(1, &summary_text(&b));
    assert_eq!(ix.candidates(&Query::parse("invo")), BTreeSet::from([1]));
    assert_eq!(ix.candidates(&Query::parse("zoe proj")), BTreeSet::from([0]));
    assert_eq!(ix.candidates(&Query::parse("is:unread")).len(), 2);
    assert!(ix.candidates(&Query::parse("nothing-here")).is_empty());
    ix.add(1, "late body text");
    assert_eq!(ix.candidates(&Query::parse("late")), BTreeSet::from([1]));
}

/// A search carried on while the index grows asks only about the documents added since: the
/// same answer, from a number on.
#[test]
fn candidates_from_a_number_on() {
    let mut ix = Index::new();
    for d in 0..10u32 {
        ix.add(d, if d % 3 == 0 { "storyboard review" } else { "budget story" });
    }
    let q = Query::parse("story");
    assert_eq!(ix.candidates_from(&q, 0), ix.candidates(&q));
    assert_eq!(ix.candidates_from(&q, 7).into_iter().collect::<Vec<_>>(), [7, 8, 9]);
    let q = Query::parse("storyboard review");
    assert_eq!(ix.candidates_from(&q, 4).into_iter().collect::<Vec<_>>(), [6, 9]);
    assert!(ix.candidates_from(&q, 10).is_empty());
    assert_eq!(ix.candidates_from(&Query::parse("is:unread"), 8).into_iter().collect::<Vec<_>>(), [8, 9]);
    assert!(ix.candidates_from(&Query::parse("budget"), u32::MAX).is_empty());
}

/// A search looks again at a folder's messages only: the candidates numbered within a range,
/// and nothing (never a panic) for an empty or reversed one.
#[test]
fn candidates_in_a_range() {
    let mut ix = Index::new();
    for d in 0..10u32 {
        ix.add(d, if d % 3 == 0 { "storyboard review" } else { "budget story" });
    }
    let q = Query::parse("story");
    assert_eq!(ix.candidates_in(&q, .., &|_, _, _| {}), ix.candidates(&q));
    assert_eq!(ix.candidates_in(&q, 2..5, &|_, _, _| {}).into_iter().collect::<Vec<_>>(), [2, 3, 4]);
    assert_eq!(ix.candidates_in(&Query::parse("review"), 1..=6, &|_, _, _| {}).into_iter().collect::<Vec<_>>(), [3, 6]);
    assert_eq!(ix.candidates_in(&Query::parse("is:unread"), 8..20, &|_, _, _| {}).into_iter().collect::<Vec<_>>(), [8, 9]);
    #[allow(clippy::reversed_empty_ranges)]
    let reversed = 7..3;
    assert!(ix.candidates_in(&q, reversed.clone(), &|_, _, _| {}).is_empty());
    assert!(ix.candidates_in(&Query::parse("is:unread"), reversed, &|_, _, _| {}).is_empty());
    assert!(ix.candidates_in(&q, 4..4, &|_, _, _| {}).is_empty());
    assert_eq!(ix.candidates_in(&Query::parse("is:unread"), u32::MAX.., &|_, _, _| {}).len(), 0);
}

/// The index keeps each word's documents sorted and once, whatever order they come in; plain
/// words found through it need no body, while phrases, missing words and addresses do.
#[test]
fn the_index_settles_plain_words() {
    let mut ix = Index::new();
    ix.add(5, "storyboard review");
    ix.add(2, "storyboard storyboard");
    ix.add(9, "budget");
    ix.add(5, "storyboard again");
    assert_eq!(ix.prefix("story").into_iter().collect::<Vec<_>>(), [2, 5]);
    let q = Query::parse("storyboard review");
    assert_eq!(ix.candidates(&q).into_iter().collect::<Vec<_>>(), [5]);
    assert!(!q.needs_body());
    let m = Summary { subject: "Weekly".into(), ..Default::default() };
    assert!(q.matches(&Doc { summary: &m, body: None, names: None, files: None, indexed: true, awaiting: false }), "the index found both words");
    assert!(
        !q.matches(&Doc { summary: &m, body: None, names: None, files: None, indexed: false, awaiting: false }),
        "without it, the words aren't in the summary"
    );
    for needs in ["\"storyboard review\"", "-budget storyboard", "body:storyboard", "zoe@studio.example"] {
        assert!(Query::parse(needs).needs_body(), "{needs}");
    }
    for not in ["from:zoe storyboard", "is:unread budget", "subject:weekly"] {
        assert!(!Query::parse(not).needs_body(), "{not}");
    }
}

/// An index kept between runs comes back with the same words for the same documents, and a
/// folder's index with the same messages.
#[test]
fn an_index_is_kept_and_read_back() {
    let mut a = Index::new();
    a.add(0, &summary_text(&sample()));
    a.add(1, "invoice payment due");
    a.add(2, "invoice again, storyboard review");
    a.add(7, ""); // a document with no word at all still exists
    let bytes = a.to_bytes();
    let b = Index::from_bytes(&bytes).expect("it reads back");
    assert_eq!(b.len(), 4);
    for q in ["invo", "storyboard review", "opening scene", "nothing-here"] {
        assert_eq!(a.candidates(&Query::parse(q)), b.candidates(&Query::parse(q)), "{q}");
    }
    // Nothing left over, and no word kept twice.
    assert_eq!(b.to_bytes(), bytes);
}

#[test]
fn merging_indexes_numbers_them_apart() {
    let mut folder = Index::new();
    folder.add(0, "storyboard");
    folder.add(1, "budget");
    let mut whole = Index::new();
    whole.add(0, "storyboard review");
    whole.absorb(folder, 1);
    assert_eq!(whole.len(), 3);
    assert_eq!(whole.candidates(&Query::parse("storyboard")).into_iter().collect::<Vec<_>>(), [0, 1]);
    assert_eq!(whole.candidates(&Query::parse("budget")).into_iter().collect::<Vec<_>>(), [2]);
    // The joined index is itself kept and read back.
    let back = Index::from_bytes(&whole.to_bytes()).expect("it reads back");
    assert_eq!(back.candidates(&Query::parse("storyboard")).into_iter().collect::<Vec<_>>(), [0, 1]);
}

/// Bytes that aren't an index — cut short, from another format, with a lying count or a
/// posting out of order — are refused rather than trusted.
#[test]
fn damaged_index_bytes_are_refused() {
    let mut ix = Index::new();
    ix.add(0, "storyboard review");
    ix.add(3, "budget");
    let good = ix.to_bytes();
    assert!(Index::from_bytes(&good).is_some());
    for cut in 0..good.len() {
        assert!(Index::from_bytes(&good[..cut]).is_none(), "cut at {cut}");
    }
    let mut trailing = good.clone();
    trailing.push(0);
    assert!(Index::from_bytes(&trailing).is_none());
    let mut magic = good.clone();
    magic[0] = b'X';
    assert!(Index::from_bytes(&magic).is_none());
    // A word count of four billion in four bytes.
    let mut lying = good[..6].to_vec();
    lying.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0x0f]);
    assert!(Index::from_bytes(&lying).is_none());
    // A posting list with the same document twice (its gaps must grow).
    let mut twice = Vec::new();
    twice.extend_from_slice(INDEX_MAGIC);
    twice.push(INDEX_VERSION);
    put_varint(&mut twice, 2);
    put_varint(&mut twice, 5);
    put_varint(&mut twice, 1);
    put_varint(&mut twice, 1);
    twice.push(1);
    twice.push(b'w');
    put_varint(&mut twice, 2);
    put_varint(&mut twice, 5);
    put_varint(&mut twice, 0);
    assert!(Index::from_bytes(&twice).is_none());
}

#[test]
fn a_folder_index_is_kept_and_read_back() {
    let mut fi = FolderIndex::new(42);
    for uid in 1..=3u32 {
        fi.push(MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 7, uid }, if uid == 2 { 2 } else { 0 });
    }
    fi.index.add(0, "storyboard");
    fi.index.add(1, "body words, budget");
    fi.index.add(2, "storyboard");
    let bytes = fi.to_bytes();
    let back = FolderIndex::from_bytes("a1", "INBOX", &bytes).expect("it reads back");
    assert_eq!(back.stamp, 42);
    assert_eq!(back.keys, fi.keys);
    assert_eq!((back.has_body.clone(), back.read_by.clone()), (vec![false, true, false], vec![0, 2, 0]));
    assert_eq!(back.index.candidates(&Query::parse("storyboard")).into_iter().collect::<Vec<_>>(), [0, 2]);
    // The folder isn't kept in the file: it's the one it's read for.
    let other = FolderIndex::from_bytes("a1", "Sent", &bytes).expect("it reads back");
    assert_eq!(other.keys[0].folder, "Sent");
    for cut in [0, 3, 6, 12, bytes.len() - 1] {
        assert!(FolderIndex::from_bytes("a1", "INBOX", &bytes[..cut]).is_none(), "cut at {cut}");
    }
    let mut version = bytes.clone();
    version[4] = FOLDER_VERSION + 1;
    assert!(FolderIndex::from_bytes("a1", "INBOX", &version).is_none());
}

#[test]
fn a_people_search_gives_its_people_back() {
    assert_eq!(
        from_people("from:zoe@studio.example,\"Ana Exemple\",x"),
        Some(vec!["zoe@studio.example".to_string(), "Ana Exemple".into(), "x".into()])
    );
    assert_eq!(from_people("FROM:ana"), Some(vec!["ana".to_string()]));
    assert_eq!(from_people("from:ana subject:invoice"), None);
    assert_eq!(from_people("is:unread"), None);
    assert_eq!(from_people("from:"), None);
}

/// Cases met in real use (04/11): accents are read away both ways round, in a field, in the body,
/// in a phrase and in the index, so `equipe` finds "Équipe" and `resume` "Résumé".
#[test]
fn accents_are_read_away_both_ways() {
    let mut m = sample();
    m.subject = "Réunion Équipe".into();
    m.preview = "Le Résumé de la semaine".into();
    let body = |q: &str, text: &str| {
        Query::parse(q).matches(&Doc { summary: &m, body: Some(text), names: None, files: None, indexed: false, awaiting: false })
    };
    assert!(q("equipe", &m), "equipe finds Équipe");
    assert!(q("subject:reunion", &m) && q("EQUI", &m));
    assert!(q("resume", &m), "resume finds Résumé");
    assert!(q("\"le resume\"", &m), "a phrase too");
    assert!(!q("-resume", &m), "a word left out, read the same way");
    assert!(body("body:resume", "Le R\u{e9}sum\u{e9}") && body("body:resume", "Le Re\u{301}sume\u{301}"), "accents written apart (NFD)");
    let mut plain = sample();
    plain.subject = "Notes equipe".into();
    assert!(q("équipe", &plain) && q("ÉQUIPE", &plain), "an accent typed finds the word written without");
    let mut ix = Index::new();
    ix.add(0, &summary_text(&m));
    ix.add(1, &summary_text(&plain));
    ix.add(2, "Straße");
    assert_eq!(ix.candidates(&Query::parse("resume")), BTreeSet::from([0]));
    assert_eq!(ix.candidates(&Query::parse("reunion")), BTreeSet::from([0]));
    assert_eq!(ix.candidates(&Query::parse("strasse")), BTreeSet::from([2]));
    assert_eq!(ix.candidates(&Query::parse("\"résumé de\"")), BTreeSet::from([0]));
}

/// Folding: accents go both ways, letters are spelled out, other scripts stay as they are
/// (upstream's test, 41464ec1, on this fork's two-valued matching).
#[test]
fn folding_reads_accents_and_letters() {
    let f = |w: &str| fold_word(w).into_owned();
    assert_eq!((f("é"), f("É"), f("e")), ("e".into(), "e".into(), "e".into()));
    assert_eq!((f("Straße"), f("STRASSE")), ("strasse".into(), "strasse".into()));
    assert_eq!((f("Æsir"), f("Øresund"), f("łódź"), f("Œuvre")), ("aesir".into(), "oresund".into(), "lodz".into(), "oeuvre".into()));
    assert_eq!((f("ıstanbul"), f("İstanbul"), f("ISTANBUL")), ("istanbul".into(), "istanbul".into(), "istanbul".into()));
    assert_eq!((f("Άθήνα"), f("ΑΘΗΝΑ"), f("λόγος"), f("ΛΟΓΟΣ")), ("αθηνα".into(), "αθηνα".into(), "λογοσ".into(), "λογοσ".into()));
    assert_eq!((f("ёлка"), f("йод")), ("елка".into(), "йод".into()), "ё folds, й stays");
    assert_eq!(f("Ｒｅｐｏｒｔ２０２４"), "report2024", "fullwidth letters and digits");
    assert_eq!(f("Re\u{301}sume\u{301}"), "resume", "accents written apart (NFD)");
    // Bengali and CJK pass through unchanged.
    assert_eq!((f("বাংলা"), f("東京")), ("বাংলা".into(), "東京".into()));
    assert!(matches!(fold_word("plain"), std::borrow::Cow::Borrowed(_)), "lower-case ASCII isn't copied");
    // Through the query: both ways round.
    let mut m = sample();
    m.subject = "Résumé für Zoë".into();
    assert!(q("resume", &m) && q("RÉSUMÉ", &m) && q("fur zoe", &m) && q("subject:\"resume fur\"", &m));
    m.subject = "resume".into();
    assert!(q("résumé", &m), "an accent typed finds the word written without");
    assert_eq!(tokens("a\u{301}bc ").collect::<Vec<_>>(), ["abc"]);
    assert_eq!(tokens("Grüße, Ana! 東京").collect::<Vec<_>>(), ["grusse", "ana", "東", "京"]);
    assert_eq!(tokens(&"x".repeat(41)).count(), 0, "base64 debris isn't a word");
}

/// The fold with its map back to the text: the same fold as `fold_word`, each of its bytes
/// pointing at the start of the letter it came from, so what is found in it can be shown where
/// it is written (R20, find in the message).
#[test]
fn a_fold_maps_back_to_the_text_as_written() {
    let text = "L\u{2019}\u{c9}quipe, Stra\u{df}e et Re\u{301}sume\u{301}";
    let (folded, from) = fold_mapped(text);
    assert_eq!(folded, fold_word(text));
    assert_eq!(from.len(), folded.len());
    let at = folded.find("equipe").unwrap();
    assert_eq!(&text[from[at] as usize..], "\u{c9}quipe, Stra\u{df}e et Re\u{301}sume\u{301}", "back to the É");
    // "ss" from ß: both bytes point at it.
    let ss = folded.find("strasse").unwrap() + 4;
    assert_eq!((from[ss], from[ss + 1]), (from[ss], from[ss]));
    assert!(text[from[ss] as usize..].starts_with('\u{df}'));
    // An accent written apart folds to nothing: the letters around it keep their places.
    let r = folded.find("resume").unwrap();
    assert!(text[from[r + 1] as usize..].starts_with("e\u{301}s"));
    assert_eq!(fold_mapped(""), (String::new(), Vec::new()));
}

/// A word that folds to nothing (a mark alone) is no word: it neither narrows the index to
/// nothing nor crashes.
#[test]
fn a_word_folding_to_nothing_is_no_word() {
    let mut ix = Index::new();
    ix.add(0, "Beta notes");
    assert!(Query::parse("\u{301}").index_words().iter().all(|w| !w.is_empty()));
    assert_eq!(ix.candidates(&Query::parse("beta \u{301}")), BTreeSet::from([0]));
}

/// Cases met in real use (04/11): words joined by an apostrophe, straight or typographic, a dot, a
/// colon or an underscore are found by their parts too; "10,000" isn't cut; what's typed with
/// one apostrophe finds the text written with the other.
#[test]
fn joined_words_are_found_by_their_parts() {
    let at = |text: &str, query: &str| {
        let mut m = sample();
        m.subject = text.into();
        m.preview = String::new();
        let mut ix = Index::new();
        ix.add(0, &summary_text(&m));
        (!ix.candidates(&Query::parse(query)).is_empty(), q(query, &m))
    };
    for (text, query) in [
        ("Réunion de l'équipe", "equipe"),
        ("Réunion de l\u{2019}équipe", "equipe"),
        ("Réunion de l\u{2019}équipe", "l'equipe"),
        ("Réunion de l'équipe", "l\u{2019}équipe"),
        ("Rendez-vous aujourd'hui", "hui"),
        ("Rendez-vous aujourd\u{2019}hui", "aujourd"),
        ("See site.word", "word"),
        ("ratio:word", "word"),
        ("shot_list_v2.pdf", "list"),
    ] {
        assert_eq!(at(text, query), (true, true), "{query} in {text}");
    }
    assert!(!at("Réunion de l'équipe", "-equipe").1, "left out by its part too");
    assert_eq!(at("We raised 10,000 today", "000"), (false, false), "a number isn't cut");
    assert_eq!(at("Don't", "t"), (false, false), "one letter isn't a part");
}

/// UAX #29 keeps "site.word" one word: its parts are indexed and found too (`word` and `site`),
/// in the index, in a body and in a summary, and the whole as typed still finds it; one letter
/// isn't a part (upstream's test, 282b08c6, on this fork's two-valued matching).
#[test]
fn the_parts_of_a_dotted_word_are_words() {
    let words: Vec<String> = index_tokens("See xx.word and l'avion, snake_case. Don't").map(std::borrow::Cow::into_owned).collect();
    for w in ["xx", "word", "xx.word", "avion", "l'avion", "snake", "case", "snake_case", "don't"] {
        assert!(words.iter().any(|x| x == w), "{w} in {words:?}");
    }
    assert!(!words.iter().any(|x| x == "l" || x == "t"), "{words:?}");
    assert_eq!(parts("plain").count(), 0);
    let mut ix = Index::new();
    ix.add(1, "the site.word kept");
    ix.add(2, "the site kept");
    assert_eq!(ix.prefix("word").into_iter().collect::<Vec<_>>(), [1]);
    assert_eq!(ix.prefix("site").into_iter().collect::<Vec<_>>(), [1, 2]);
    assert_eq!(ix.prefix("site.word").into_iter().collect::<Vec<_>>(), [1]);
    let m = sample();
    let t = |q: &str| {
        Query::parse(q).matches(&Doc {
            summary: &m,
            body: Some("Report at site.word today"),
            names: None,
            files: None,
            indexed: false,
            awaiting: false,
        })
    };
    assert_eq!((t("word"), t("site"), t("site.word"), t("-word")), (true, true, true, false));
    let mut subject = sample();
    subject.subject = "Notes on xx.word today".into();
    assert!(q("subject:word", &subject) && q("subject:xx.word", &subject) && q("\"xx.word today\"", &subject));
}

/// A phrase is found where the text breaks its line (HTML mail made text wraps its lines):
/// "thank you for the update" in a 50,000-message mailbox missed 24 messages so wrapped.
#[test]
fn a_phrase_is_found_across_a_line_break() {
    let m = sample();
    let body = |q: &str, text: &str| {
        Query::parse(q).matches(&Doc { summary: &m, body: Some(text), names: None, files: None, indexed: true, awaiting: false })
    };
    assert!(body("\"thank you for the update\"", "Thank you for the\nupdate."));
    assert!(body("\"thank you for the update\"", "Thank you  for\r\n\tthe update."));
    assert!(body("\"thank  you\"", "Thank you"), "spaces typed twice");
    assert!(!body("\"thank you for the update\"", "Thank you for theupdate."));
}

/// A folder index keeps each message's sum (format 4); one of the version before, without sums,
/// is read too, its sums left for the session to fill.
#[test]
fn a_folder_index_keeps_its_sums_and_reads_the_version_before() {
    let mut fi = FolderIndex::new(9);
    for uid in 1..=2u32 {
        let m = Summary {
            key: MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 7, uid },
            subject: format!("Report {uid}"),
            ..Default::default()
        };
        fi.index.add(uid - 1, &summary_text(&m));
        fi.sums.push(summary_sum(&m));
        fi.push(m.key, 0);
    }
    assert_ne!(fi.sums[0], fi.sums[1]);
    let bytes = fi.to_bytes();
    let back = FolderIndex::from_bytes("a1", "INBOX", &bytes).expect("it reads back");
    assert_eq!(back.sums, fi.sums);
    // The same written as version 3: the sums taken out, the version byte lowered.
    let mut old = bytes[..4].to_vec();
    old.push(3);
    old.extend_from_slice(&bytes[5..14]);
    let mut at = 14;
    for _ in 0..2 {
        old.extend_from_slice(&bytes[at..at + 9]);
        at += 17;
    }
    old.extend_from_slice(&bytes[at..]);
    let v3 = FolderIndex::from_bytes("a1", "INBOX", &old).expect("version 3 reads");
    assert!(v3.sums.is_empty() && v3.keys == fi.keys);
    assert_eq!(v3.index.candidates(&Query::parse("report")).len(), 2);
    for version in [2, 5] {
        old[4] = version;
        assert!(FolderIndex::from_bytes("a1", "INBOX", &old).is_none(), "version {version}");
    }
    // A sum changes with what the index takes of a summary, not with its flags.
    let mut m = Summary { subject: "a".into(), ..Default::default() };
    let sum = summary_sum(&m);
    m.flags.seen = true;
    assert_eq!(summary_sum(&m), sum);
    m.preview = "filled".into();
    assert_ne!(summary_sum(&m), sum);
}

/// Messages taken out of a folder index: the others numbered again from zero in their order,
/// their words with them; a map that says nothing of a document drops it.
#[test]
fn a_folder_index_lets_messages_go() {
    let mut fi = FolderIndex::new(1);
    for (i, text) in ["alpha one", "bravo two", "alpha three", "bravo four"].iter().enumerate() {
        let i = u32::try_from(i).unwrap();
        fi.push(MessageKey { uid: i + 1, ..Default::default() }, u8::from(i % 2 == 0));
        fi.sums.push(u64::from(i));
        fi.index.add(i, text);
    }
    assert_eq!(fi.retain(&[true, false, true]), 2, "the last not said: dropped too");
    assert_eq!(fi.keys.iter().map(|k| k.uid).collect::<Vec<_>>(), [1, 3]);
    assert_eq!((fi.has_body.clone(), fi.sums.clone()), (vec![true, true], vec![0, 2]));
    assert_eq!(fi.index.candidates(&Query::parse("alpha")).into_iter().collect::<Vec<_>>(), [0, 1]);
    assert!(fi.index.candidates(&Query::parse("bravo")).is_empty() && fi.index.len() == 2);
    assert_eq!(fi.retain(&[true, true]), 0);
    let mut ix = Index::new();
    ix.add(5, "x");
    ix.renumber(&[]);
    assert!(ix.is_empty() && ix.candidates(&Query::parse("x")).is_empty());
}

proptest::proptest! {
    /// Documents taken out of an index leave what an index of the others alone holds.
    #[test]
    fn an_index_less_some_documents_is_the_index_of_the_others(
        docs in proptest::collection::vec(("[a-d]{1,3}( [a-d]{1,3}){0,3}", proptest::bool::ANY), 0..30),
    ) {
        let mut all = Index::new();
        let mut map = Vec::new();
        let mut rest = Index::new();
        let mut next = 0u32;
        for (d, (text, keep)) in docs.iter().enumerate() {
            all.add(u32::try_from(d).unwrap(), text);
            if *keep {
                rest.add(next, text);
                map.push(Some(next));
                next += 1;
            } else {
                map.push(None);
            }
        }
        all.renumber(&map);
        proptest::prop_assert_eq!(all.to_bytes(), rest.to_bytes());
    }

    /// Any text: the mapped fold is `fold_word`'s, and each byte points at a letter's start, in
    /// order.
    #[test]
    fn a_mapped_fold_is_the_fold(text in "\\PC{0,40}") {
        let (folded, from) = fold_mapped(&text);
        proptest::prop_assert_eq!(&folded, &fold_word(&text).into_owned());
        proptest::prop_assert_eq!(from.len(), folded.len());
        proptest::prop_assert!(from.windows(2).all(|w| w[0] <= w[1]));
        proptest::prop_assert!(from.iter().all(|f| text.is_char_boundary(*f as usize) && (*f as usize) < text.len()));
    }
}

proptest::proptest! {
    /// Any text typed in the search box: the parser reads all of it without a panic, the terms
    /// stay at most `MAX_LEVELS` deep, and the tokens joined back with spaces give the same query,
    /// so the same answers on the same messages.
    #[test]
    fn a_query_parses_whole_and_round_trips_through_its_tokens(
        text in proptest::collection::vec(
            proptest::sample::select(vec![
                "OR", "(", ")", "-(", "-", "from:ana", "to:ana,jun", "subject:plan", "body:x",
                "\"q3 plan\"", "\"unclosed", "is:unread", "is:flagged", "has:attachment", "larger:1MB",
                "received:2024-03-15", "after:last week", "category:Work", "plan", "zoe", "x))", "(from:ana",
            ]),
            0..40,
        ).prop_map(|toks| toks.join(" ")),
    ) {
        fn depth(t: &Term) -> usize {
            match t {
                Term::All(cs) => 1 + cs.iter().map(|c| depth(&c.term)).max().unwrap_or(0),
                Term::AnyOf(ts) => 1 + ts.iter().map(depth).max().unwrap_or(0),
                _ => 0,
            }
        }
        let q = Query::parse(&text);
        for c in &q.clauses {
            proptest::prop_assert!(depth(&c.term) <= grouping::MAX_LEVELS, "too deep: {:?}", text);
        }
        let again = Query::parse(&parse::split_tokens(&text).join(" "));
        proptest::prop_assert_eq!(&q, &again, "tokens joined back: {:?}", text);
        let m = sample();
        for body in [None, Some("the q3 plan with zoe at studio")] {
            let d = Doc { summary: &m, body, names: None, files: None, indexed: false, awaiting: false };
            proptest::prop_assert_eq!(q.matches(&d), again.matches(&d));
        }
    }
}

/// `attachment:` reads each file's name on its own, and nothing else; without the names, it
/// doesn't hold, and left out, it lets the message through.
#[test]
fn a_files_name_is_looked_for_in_each_name() {
    let m = sample();
    let named = |q: &str, names: Option<&str>| {
        Query::parse(q).matches(&Doc { summary: &m, body: Some("budget in the text"), names, files: None, indexed: false, awaiting: false })
    };
    let files = Some("Résumé final.pdf\nplan-2026.xlsx");
    for q in ["attachment:resume", "attachments:fin", "attachment:\"final.pdf\"", "attachment:2026.xlsx", "attachment:x,plan", "-attachment:budget"] {
        assert!(named(q, files), "{q}");
    }
    for q in ["attachment:budget", "attachment:\"pdf plan\"", "attachment:\"resume plan\"", "-attachment:plan"] {
        assert!(!named(q, files), "{q}");
    }
    assert!(!named("attachment:plan", None) && named("-attachment:plan", None));
    assert!(Query::parse("attachment:plan").needs_body());
    // A list of files is narrowed by it too.
    let file = |q: &str| Query::parse(q).file_name_holds("plan-2026.xlsx");
    for q in
        ["attachment:plan", "attachment:x,plan ana", "ana", "-attachment:budget", "attachment:zz OR from:ana", "-(attachment:plan attachment:zz)"]
    {
        assert!(file(q), "{q}");
    }
    for q in ["attachment:budget ana", "-attachment:plan", "-attachment:zz,plan", "attachment:\"plan b\""] {
        assert!(!file(q), "{q}");
    }
}

/// The names of a message's files settle what the query says of files, the rest taken as holding:
/// what a server found is checked so before the rest is.
#[test]
fn a_messages_file_names_settle_what_the_query_says_of_files() {
    let names = "annex.pdf\nReport-2026.docx\nPhoto \u{e9}quipe.jpg";
    let may = |q: &str| Query::parse(q).names_may_hold(names);
    for q in [
        "attachment:report",
        "attachment:rep",
        "attachment:docx",
        "attachment:equipe",
        "attachment:\"report-2026\"",
        "attachment:nothing,annex",
        "attachment:report attachment:annex budget",
        "attachment:nothing OR from:ana",
        "budget (attachment:report OR attachment:plan)",
        "-attachment:plan",
        "-(attachment:report from:ana)",
        "budget is:unread",
        "",
    ] {
        assert!(may(q), "{q}");
    }
    for q in [
        "attachment:port",
        "attachment:\"pdf report\"",
        "attachment:plan budget",
        "attachment:report attachment:plan",
        "attachment:annex -attachment:report",
        "attachment:plan OR attachment:sheet",
        "-(attachment:report OR from:ana)",
        "-attachment:annex,plan",
    ] {
        assert!(!may(q), "{q}");
    }
    assert!(!Query::parse("attachment:a").names_may_hold("") && Query::parse("-attachment:a").names_may_hold(""));
    let asks = |q: &str| Query::parse(q).asks_names();
    assert_eq!((asks("budget"), asks("attachment:a"), asks("b -attachment:a")), ((false, false), (true, false), (true, true)));
    assert_eq!((asks("b (c OR attachment:a)"), asks("-(b attachment:a)")), ((true, false), (true, true)));
}

/// Each body's text says by which rule it was read, through the file and what's taken out; a file
/// from before says 1, and one from before reads any rule as a body in. A text read again tells
/// the words it brings, and those alone.
#[test]
fn a_text_read_by_an_earlier_rule_is_known_and_adds_its_words() {
    let mut fi = FolderIndex::new(3);
    for (i, by) in [1u8, 2, 0, 1].into_iter().enumerate() {
        fi.push(MessageKey { uid: i as u32 + 1, ..Default::default() }, by);
        fi.sums.push(i as u64 + 1);
        fi.index.add(i as u32, "Offer inter national");
    }
    let old = |f: &FolderIndex, rule| f.read_before(rule).collect::<Vec<_>>();
    let mut back = FolderIndex::from_bytes("", "", &fi.to_bytes()).expect("reads back");
    assert_eq!((old(&back, 2), old(&back, 1), old(&back, 3)), (vec![0, 3], vec![], vec![0, 1, 3]));
    assert_eq!(back.has_body, [true, true, false, true]);
    back.retain(&[false, true, true, true]);
    assert_eq!((old(&back, 2), back.has_body.clone()), (vec![2], vec![true, false, true]));
    assert_eq!(back.index.add_new(2, "The offer, international: offer.example"), "the international offer.example example");
    assert_eq!(back.index.add_new(2, "Offer, international"), "", "nothing new");
    back.has_text(2, 2);
    assert_eq!(old(&FolderIndex::from_bytes("", "", &back.to_bytes()).unwrap(), 2), [0usize; 0]);
    // Words put in the middle of a list, and at its end, are the same ones `add` puts.
    let (mut one, mut other) = (Index::new(), Index::new());
    for (doc, text) in [(4, "b c"), (1, "a b"), (2, "b"), (4, "a b")] {
        one.add(doc, text);
        other.add_new(doc, text);
    }
    assert_eq!(one.to_bytes(), other.to_bytes());
}
