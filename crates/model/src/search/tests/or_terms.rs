// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `OR`, lists and groups through the index: it narrows by either side, never by every word of
//! every side at once, and a side it can't vouch for is read in the text.

use super::*;

fn index() -> Index {
    let mut ix = Index::new();
    ix.add(0, "the plan for spring");
    ix.add(1, "the budget is short");
    ix.add(2, "nothing about either");
    ix.add(3, "plan and budget");
    ix.add(4, "ana sends the budget");
    ix.add(5, "jun says hello");
    ix
}

/// `plan OR budget` is a candidate with either word, `from:ana,jun budget` one from either with
/// the word; a side without words (a flag, a word that must be missing) doesn't narrow.
#[test]
fn the_index_narrows_an_or_by_either_side() {
    let ix = index();
    let c = |q: &str| ix.candidates(&Query::parse(q)).into_iter().collect::<Vec<_>>();
    assert_eq!(c("plan OR budget"), [0, 1, 3, 4]);
    assert_eq!(c("plan budget"), [3]);
    assert_eq!(c("spring (plan OR budget)"), [0]);
    assert_eq!(c("(the plan) OR jun"), [0, 5]);
    assert_eq!(c("from:ana,jun budget"), [4]);
    assert_eq!(c("from:ana,jun"), [4, 5]);
    for no_narrowing in ["budget OR is:flagged", "plan OR -budget", "-(plan budget)"] {
        assert_eq!(c(no_narrowing), [0, 1, 2, 3, 4, 5], "{no_narrowing}");
    }
}

/// The index says a candidate has one side of an `OR`, not which: each side is read in the text
/// (its body is needed for it), while a word every candidate has is still settled by the index.
#[test]
fn which_side_of_an_or_is_there_is_read_in_the_text() {
    let m = Summary { subject: "Weekly".into(), from: EmailAddress::new("Zoe Park", "zoe@studio.example"), ..Default::default() };
    let doc = |body| Doc { summary: &m, body, names: None, files: None, indexed: true, awaiting: false };
    for q in ["plan OR budget", "plan OR from:ana", "weekly (plan OR budget)", "(plan budget) OR from:ana"] {
        let q = Query::parse(q);
        assert!(q.needs_body(), "{q:?}");
        assert!(!q.matches(&doc(None)), "neither side is in it: {q:?}");
    }
    assert!(Query::parse("plan OR budget").matches(&doc(Some("the budget"))));
    assert!(Query::parse("plan OR from:zoe").matches(&doc(None)), "the side that's there");
    assert!(Query::parse("weekly (plan OR from:zoe)").matches(&doc(None)));
    let plain = Query::parse("plan from:zoe");
    assert!(!plain.needs_body() && plain.matches(&doc(None)), "a word every candidate has is the index's to settle");
}
