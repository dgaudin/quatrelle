// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a signature stands in a message being written, to put another in its place: as it was
//! put in wherever that is now, or, changed by hand, the lines it became. What's written around
//! it is never taken for it: a signature of one name isn't the sentence that has this name in it,
//! nor the one that begins with it.
//!
//! What's only like it is found for the person who looks at the message and can undo
//! ([`place`]). Anything else asks for its own words in their own place ([`placed`]).
//!
//! The text is the person's own (the original under a reply is left out by the caller), read
//! again only when a signature is chosen; the lines compared are capped all the same.

use std::ops::Range;

/// The most lines of a signature compared, and of the text (its last ones), and the most
/// characters of each line.
const SIGNATURE_LINES: usize = 40;
const TEXT_LINES: usize = 120;
const LINE_CHARS: usize = 200;
/// How alike two lines are (thousandths) to be the same one, changed; and when the line is all
/// there is to tell it by.
const ALIKE: usize = 600;
const ALIKE_ALONE: usize = 750;

/// A line that isn't blank: its characters without the spaces around them, and where it is in
/// the text (characters).
struct Line {
    chars: Vec<char>,
    at: Range<usize>,
}

/// Where `signature` (as it was put in) stands in the first `end` characters of `text`: a range
/// of characters, none when it's gone or changed past knowing.
pub fn place(text: &str, signature: &str, end: usize) -> Option<Range<usize>> {
    let own = own(text, end);
    whole(own, signature).or_else(|| within(own, signature)).or_else(|| changed(own, signature))
}

/// Where `signature` stands in the first `end` characters of `text` as it was put in, word for word
/// and in its place: a paragraph of its own, the last thing written; or, of several lines, wherever
/// they stand once (put in at the cursor, it may have no empty line over it). For what changes a message without the person looking at it (a command, another
/// account given to one behind).
pub fn placed(text: &str, signature: &str, end: usize) -> Option<Range<usize>> {
    let own = own(text, end);
    let signature = signature.trim_end();
    let (b, last) = alone(own, signature).next()?;
    let once = signature.contains('\n') && alone(own, signature).nth(1).is_none();
    (once || (last && paragraph(own, b))).then(|| range(own, b, signature))
}

/// Where `signature` stands as it is, on lines of its own, in the first `end` characters of
/// `text`: the last time it does. Nothing less is taken for it, so a text that was never known
/// to have one (a draft opened again) can be asked.
pub fn stands(text: &str, signature: &str, end: usize) -> Option<Range<usize>> {
    whole(own(text, end), signature)
}

fn own(text: &str, end: usize) -> &str {
    text.char_indices().nth(end).and_then(|(b, _)| text.get(..b)).unwrap_or(text)
}

/// The characters `signature` takes from byte `b` of `own`.
fn range(own: &str, b: usize, signature: &str) -> Range<usize> {
    let start = own.get(..b).unwrap_or_default().chars().count();
    start..start.saturating_add(signature.chars().count())
}

/// Where `signature` stands on lines of its own in `own`, from its end: the byte it starts at, and
/// whether nothing is written after it.
fn alone<'a>(own: &'a str, signature: &'a str) -> impl Iterator<Item = (usize, bool)> + 'a {
    own.rmatch_indices(signature).filter(|_| !signature.trim().is_empty()).filter_map(move |(b, _)| {
        let before = own.get(..b).unwrap_or_default();
        let after = own.get(b.saturating_add(signature.len())..).unwrap_or_default();
        let alone = (before.is_empty() || before.ends_with('\n')) && after.split('\n').next().is_none_or(|l| l.trim().is_empty());
        alone.then(|| (b, after.trim().is_empty()))
    })
}

/// Whether what stands at byte `b` of `own` has an empty line over it, or nothing.
fn paragraph(own: &str, b: usize) -> bool {
    let before = own.get(..b).unwrap_or_default();
    before.trim().is_empty() || before.strip_suffix('\n').is_some_and(|l| l.rsplit('\n').next().is_some_and(|l| l.trim().is_empty()))
}

/// As it is, on lines of its own: the last time; of one line (a name, that a list can hold too), the
/// last time it's a paragraph.
fn whole(own: &str, signature: &str) -> Option<Range<usize>> {
    let signature = signature.trim_end();
    let mut all = alone(own, signature).map(|(b, _)| b);
    let last = all.next()?;
    let b = if signature.contains('\n') || paragraph(own, last) { last } else { all.find(|b| paragraph(own, *b)).unwrap_or(last) };
    Some(range(own, b, signature))
}

/// It stands as it was put in, with words written against it: the last time, of several lines
/// (one line of words found within a line may be a chance).
fn within(own: &str, signature: &str) -> Option<Range<usize>> {
    let signature = signature.trim_end();
    signature.contains('\n').then(|| own.rfind(signature)).flatten().map(|b| range(own, b, signature))
}

/// It was changed by hand: the lines that are most like it, taken whole, when they're half of
/// it at least and the last thing written. Lines put in among its own are in it; ones above it, and
/// the paragraphs before its own, aren't.
fn changed(own: &str, signature: &str) -> Option<Range<usize>> {
    let of: Vec<Line> = lines(signature).into_iter().take(SIGNATURE_LINES).collect();
    let mut text = lines(own);
    // As many paragraphs, from the end, as it has.
    let gaps = |l: &[Line]| l.windows(2).filter(|w| apart(w)).count();
    let mut allowed = gaps(&of);
    let mut from = text.len().saturating_sub(1);
    while let Some(two) = from.checked_sub(1).and_then(|b| text.get(b..=from)) {
        if apart(two) {
            let Some(left) = allowed.checked_sub(1) else { break };
            allowed = left;
        }
        from -= 1;
    }
    text.drain(..from.max(text.len().saturating_sub(TEXT_LINES)));
    let last = text.last()?;
    if let [one] = of.as_slice() {
        return same_alone(last, one).then(|| last.at.clone());
    }
    // The run of the text's lines that has the most of the signature's, in order, and ends the
    // text. Each is worth its length (as much as it's alike); a line of the text passed over in
    // between costs a twelfth of the whole, so a line far above that happens to be alike isn't
    // reached.
    let whole: usize = of.iter().map(|l| l.chars.len().saturating_mul(1000)).sum();
    let gap = whole / 12;
    // The best run ending with text line `i` as signature line `j`: its worth, where it starts and
    // how many lines it has.
    type Run = (usize, usize, usize);
    let mut runs: Vec<Vec<Option<Run>>> = Vec::with_capacity(text.len());
    for (i, l) in text.iter().enumerate() {
        let mut row: Vec<Option<Run>> = Vec::with_capacity(of.len());
        for (j, s) in of.iter().enumerate() {
            let like = alike(&l.chars, &s.chars);
            row.push((like >= ALIKE).then(|| {
                let worth = like.saturating_mul(s.chars.len());
                let before = runs
                    .iter()
                    .enumerate()
                    .filter_map(|(k, r)| {
                        let (w, from, n) = r.iter().take(j).flatten().max_by_key(|(w, ..)| *w)?;
                        let passed = i.saturating_sub(k).saturating_sub(1);
                        w.checked_sub(gap.saturating_mul(passed)).map(|w| (w, *from, *n))
                    })
                    .max_by_key(|(w, ..)| *w);
                before.map_or((worth, i, 1), |(w, from, n)| (w.saturating_add(worth), from, n.saturating_add(1)))
            }));
        }
        runs.push(row);
    }
    let (of_line, (worth, from, n)) = runs.last()?.iter().zip(&of).filter_map(|(r, s)| r.map(|r| (s, r))).max_by_key(|(_, (w, ..))| *w)?;
    if worth.saturating_mul(2) < whole || (n == 1 && !same_alone(last, of_line)) {
        return None;
    }
    Some(text.get(from)?.at.start..last.at.end)
}

/// Whether there's a blank line between two lines.
fn apart(two: &[Line]) -> bool {
    matches!(two, [a, b] if b.at.start > a.at.end.saturating_add(1))
}

/// Whether `line` is `of` with a sentence after it: a word right after its last.
fn goes_on(line: &Line, of: &Line) -> bool {
    line.chars
        .strip_prefix(of.chars.as_slice())
        .is_some_and(|after| matches!(after, [space, word, ..] if space.is_whitespace() && word.is_alphanumeric()))
}

/// Whether `line`, with no other to tell by, is `of` changed: it begins as it does, isn't half as
/// long again, and is no sentence.
fn same_alone(line: &Line, of: &Line) -> bool {
    let begins = 3 * line.chars.iter().zip(&of.chars).take_while(|(a, b)| a == b).count() >= of.chars.len();
    let long = line.chars.len() > of.chars.len().saturating_add(of.chars.len() / 2);
    begins && !long && !goes_on(line, of) && alike(&line.chars, &of.chars) >= ALIKE_ALONE
}

/// The lines of `text` that aren't blank.
fn lines(text: &str) -> Vec<Line> {
    let mut at = 0usize;
    let mut out = Vec::new();
    for l in text.split('\n') {
        let n = l.chars().count();
        let trimmed = l.trim();
        if !trimmed.is_empty() {
            out.push(Line { chars: trimmed.chars().take(LINE_CHARS).collect(), at: at..at.saturating_add(n) });
        }
        at = at.saturating_add(n).saturating_add(1);
    }
    out
}

/// How alike two lines are, in thousandths: twice what they have in common, in order, over
/// their lengths.
fn alike(a: &[char], b: &[char]) -> usize {
    if a == b {
        return 1000;
    }
    let both = a.len().saturating_add(b.len());
    // What they could have in common at most, whatever the order: most pairs stop here.
    let mut left = b.to_vec();
    let most = a.iter().filter(|c| left.iter().position(|x| x == *c).map(|i| left.swap_remove(i)).is_some()).count();
    if both == 0 || most.saturating_mul(2000) / both < ALIKE {
        return 0;
    }
    // The longest text both have, letters left out here and there.
    let mut row = vec![0usize; b.len().saturating_add(1)];
    for x in a {
        let mut corner = 0usize;
        for (j, y) in b.iter().enumerate() {
            let above = row.get(j.saturating_add(1)).copied().unwrap_or(0);
            let beside = row.get(j).copied().unwrap_or(0);
            let next = if x == y { corner.saturating_add(1) } else { above.max(beside) };
            corner = above;
            if let Some(c) = row.get_mut(j.saturating_add(1)) {
                *c = next;
            }
        }
    }
    row.last().copied().unwrap_or(0).saturating_mul(2000) / both
}
