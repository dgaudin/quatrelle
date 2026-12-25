// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which of a document's pages are written (`1-3, 5, 8-`), and how many times, where the printer
//! can't make copies itself.

/// Most copies written in a document, and most pages it then has.
pub const MAX_COPIES: u16 = 999;
const MAX_WRITTEN: usize = 5_000;
/// Most ranges read.
const MAX_RANGES: usize = 200;

/// The pages written: all of them unless ranges say which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    /// The pages, from 1, each range's last one too; none: all.
    pub ranges: Vec<(u32, u32)>,
    /// The whole written that many times, one after the other.
    pub copies: u16,
    /// Printed on both sides: each copy starts on a new sheet (a blank page is added after an odd
    /// number of them).
    pub two_sided: bool,
}

impl Default for Picked {
    fn default() -> Self {
        Picked { ranges: Vec::new(), copies: 1, two_sided: false }
    }
}

impl Picked {
    /// The pages written, in order, of a document of `total` (from 0); `None` is a blank one.
    pub(crate) fn list(&self, total: usize) -> Vec<Option<usize>> {
        let mut once: Vec<Option<usize>> = Vec::new();
        if self.ranges.is_empty() {
            once.extend((0..total).map(Some));
        } else {
            for (from, to) in self.ranges.iter().take(MAX_RANGES) {
                let (from, to) = ((*from).max(1) as usize, (*to as usize).min(total));
                once.extend((from..=to).map(|p| Some(p - 1)));
                if once.len() > MAX_WRITTEN {
                    break;
                }
            }
        }
        once.truncate(MAX_WRITTEN);
        let copies = usize::from(self.copies.clamp(1, MAX_COPIES));
        if copies > 1 && self.two_sided && once.len() % 2 == 1 {
            once.push(None);
        }
        let fit = if once.is_empty() { 1 } else { (MAX_WRITTEN / once.len()).max(1) };
        once.iter().copied().cycle().take(once.len() * copies.min(fit)).collect()
    }
}

/// The pages a text names, as print windows take them: `1-3, 5, 8-` (`-4` too, with commas or
/// semicolons between them), in the order given; empty for all of them. `None` when it isn't one.
pub fn page_ranges(text: &str) -> Option<Vec<(u32, u32)>> {
    let text = text.trim();
    if text.is_empty() {
        return Some(Vec::new());
    }
    let number = |s: &str| -> Option<u32> { s.trim().parse::<u32>().ok().filter(|n| *n >= 1) };
    let mut out = Vec::new();
    for part in text.split([',', ';']).map(str::trim) {
        if part.is_empty() {
            continue;
        }
        if out.len() >= MAX_RANGES {
            return None;
        }
        out.push(match part.split_once(['-', '–']) {
            None => number(part).map(|n| (n, n))?,
            Some((a, b)) if a.trim().is_empty() => (1, number(b)?),
            Some((a, b)) if b.trim().is_empty() => (number(a)?, u32::MAX),
            Some((a, b)) => {
                let (a, b) = (number(a)?, number(b)?);
                (a.min(b), a.max(b))
            }
        });
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(pages: &[usize]) -> Vec<Option<usize>> {
        pages.iter().map(|p| Some(*p)).collect()
    }

    #[test]
    fn ranges_read_as_print_windows_take_them() {
        assert_eq!(page_ranges(""), Some(vec![]));
        assert_eq!(page_ranges(" 1-3, 5 ,8- "), Some(vec![(1, 3), (5, 5), (8, u32::MAX)]));
        assert_eq!(page_ranges("-4; 6"), Some(vec![(1, 4), (6, 6)]));
        assert_eq!(page_ranges("3–1"), Some(vec![(1, 3)]), "a dash as phones type it, the wrong way round");
        for not in ["0", "a", "1-2-3", "1..3", ",", "-", "99999999999", "1 2"] {
            assert_eq!(page_ranges(not), None, "{not}");
        }
        assert_eq!(page_ranges(&"1,".repeat(100_000)), None);
    }

    #[test]
    fn pages_are_picked_and_copied() {
        let pick = |ranges: &[(u32, u32)], copies, two_sided| Picked { ranges: ranges.to_vec(), copies, two_sided };
        assert_eq!(Picked::default().list(3), some(&[0, 1, 2]));
        assert_eq!(pick(&[(2, 3), (1, 1)], 1, false).list(5), some(&[1, 2, 0]));
        assert_eq!(pick(&[(4, u32::MAX)], 1, false).list(5), some(&[3, 4]));
        assert_eq!(pick(&[(9, 12)], 1, false).list(5), some(&[]), "past the end");
        assert_eq!(pick(&[], 2, false).list(2), some(&[0, 1, 0, 1]));
        assert_eq!(pick(&[], 2, true).list(1), vec![Some(0), None, Some(0), None], "each copy on its own sheet");
        assert_eq!(pick(&[], 1, true).list(1), some(&[0]));
        // Never more than so many pages, whatever is asked.
        assert!(pick(&[(1, u32::MAX); 100], 1, false).list(500).len() <= MAX_WRITTEN);
        assert!(pick(&[], u16::MAX, true).list(499).len() <= MAX_WRITTEN);
        assert_eq!(pick(&[], u16::MAX, false).list(0), vec![]);
    }
}
