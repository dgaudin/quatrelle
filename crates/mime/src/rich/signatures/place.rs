// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where a signature stands in a message being written, to put another in its place: as it was
//! put in wherever that is now, or, changed by hand, the lines it became. What's written around
//! it is never taken for it: a signature of one name isn't the sentence that has this name in it.
//!
//! The text is the person's own (the original under a reply is left out by the caller), read
//! again only when a signature is chosen; the lines compared are capped all the same.

use std::ops::Range;

/// The most lines of a signature compared, and of the text (its last ones), and the most
/// characters of each line.
const SIGNATURE_LINES: usize = 40;
const TEXT_LINES: usize = 120;
const LINE_CHARS: usize = 200;
/// How alike two lines are (thousandths) to be the same one, changed.
const ALIKE: usize = 600;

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

fn whole(own: &str, signature: &str) -> Option<Range<usize>> {
    let signature = signature.trim_end();
    if signature.trim().is_empty() {
        return None;
    }
    let alone = |b: &usize| {
        let before = own.get(..*b).unwrap_or_default();
        let after = own.get(b.saturating_add(signature.len())..).unwrap_or_default();
        (before.is_empty() || before.ends_with('\n')) && after.split('\n').next().is_none_or(|l| l.trim().is_empty())
    };
    own.rmatch_indices(signature).map(|(b, _)| b).find(alone).map(|b| range(own, b, signature))
}

/// It stands as it was put in, with words written against it: the last time, of several lines
/// (one line of words found within a line may be a chance).
fn within(own: &str, signature: &str) -> Option<Range<usize>> {
    let signature = signature.trim_end();
    signature.contains('\n').then(|| own.rfind(signature)).flatten().map(|b| range(own, b, signature))
}

/// It was changed by hand: the lines that are most like it, taken whole, when they're half of
/// it at least. Lines put in among its own are in it; ones above and below it aren't.
fn changed(own: &str, signature: &str) -> Option<Range<usize>> {
    let of: Vec<Line> = lines(signature).into_iter().take(SIGNATURE_LINES).collect();
    if of.is_empty() {
        return None;
    }
    let mut text = lines(own);
    text.drain(..text.len().saturating_sub(TEXT_LINES));
    if let [one] = of.as_slice() {
        // One line: it has to begin as the signature does, or "Dear Riley" would be "Riley".
        let begins = |l: &Line| 3 * l.chars.iter().zip(&one.chars).take_while(|(a, b)| a == b).count() >= one.chars.len();
        return text.iter().rev().find(|l| begins(l) && alike(&l.chars, &one.chars) >= ALIKE).map(|l| l.at.clone());
    }
    // Several: the run of the text's lines that has the most of the signature's, in order. Each
    // is worth its length (as much as it's alike); a line of the text passed over in between
    // costs a twelfth of the whole, so a line far above that happens to be alike isn't reached.
    let whole: usize = of.iter().map(|l| l.chars.len().saturating_mul(1000)).sum();
    let gap = whole / 12;
    // The best run ending with text line `i` as signature line `j`: its worth and where it starts.
    let mut runs: Vec<Vec<Option<(usize, usize)>>> = Vec::with_capacity(text.len());
    let mut best: Option<(usize, usize, usize)> = None;
    for (i, l) in text.iter().enumerate() {
        let mut row: Vec<Option<(usize, usize)>> = Vec::with_capacity(of.len());
        for (j, s) in of.iter().enumerate() {
            let like = alike(&l.chars, &s.chars);
            let run = (like >= ALIKE).then(|| {
                let worth = like.saturating_mul(s.chars.len());
                let before = runs
                    .iter()
                    .enumerate()
                    .filter_map(|(k, r)| {
                        let (w, from) = r.iter().take(j).flatten().max_by_key(|(w, _)| *w)?;
                        let passed = i.saturating_sub(k).saturating_sub(1);
                        w.checked_sub(gap.saturating_mul(passed)).map(|w| (w, *from))
                    })
                    .max_by_key(|(w, _)| *w);
                before.map_or((worth, i), |(w, from)| (w.saturating_add(worth), from))
            });
            if let Some((w, from)) = run
                && best.is_none_or(|(b, ..)| w >= b)
            {
                best = Some((w, from, i));
            }
            row.push(run);
        }
        runs.push(row);
    }
    let (worth, from, to) = best?;
    if worth.saturating_mul(2) < whole {
        return None;
    }
    Some(text.get(from)?.at.start..text.get(to)?.at.end)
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
