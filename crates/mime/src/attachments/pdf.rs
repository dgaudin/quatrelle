// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The one door a PDF someone sent goes through before hayro has it, to be read for search, drawn
//! for its preview or printed.
//!
//! hayro unpacks a stream whole, however big it comes out: a PDF of 5 KB can say 2 GB, and memory
//! that runs out ends the app, which no panic guard catches. So every stream is unpacked here
//! first, into nothing, and counted. What a stream is packed with is what hayro's own reader says
//! of its dictionary, not a guess from its bytes: wherever an object may begin, that reader is
//! asked. Every packing's whole output goes into the next one. What can't be known beforehand
//! (packings named by reference, an enciphered file) is refused: in doubt, the file isn't read.
//!
//! What hayro keeps or repeats is counted with it: the object table, a page's content named a
//! thousand times, forms one in the other, pictures that say they're gigantic.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::CONTENTS;
use hayro_syntax::object::{Array, Stream};
use hayro_syntax::page::Page;
use hayro_syntax::xref::XRef;

mod chain;
mod drawing;
mod streams;
#[cfg(test)]
pub(crate) mod tests;

/// The biggest PDF opened.
pub const MAX_PDF: usize = 40 << 20;
/// Most bytes one packing of a stream may give, and all of a file's together.
const MAX_STREAM: usize = 256 << 20;
const MAX_ALL: usize = 512 << 20;
/// Of a form or a pattern: hayro holds fifty of them, one in the other.
const MAX_FORM: usize = 16 << 20;
/// Of the object table, each entry of which (a byte or two) becomes thirty in memory.
const MAX_TABLE: usize = 8 << 20;
/// Of the content of the pages gone through: hayro keeps each one's.
const MAX_CONTENT: usize = 256 << 20;

/// What a PDF is opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfUse {
    /// Its text: no picture is unpacked.
    Text,
    /// Its pages drawn, pictures too.
    Drawing,
}

/// Bytes each stream unpacks to, by where its own begin.
type Sizes = HashMap<usize, usize>;

/// The last PDFs found safe to draw: one is opened again for each of its pages, and counting a big
/// one takes a second. By the very bytes in memory, which nobody changes while they're shared.
static COUNTED: Mutex<VecDeque<(Weak<Vec<u8>>, Arc<Sizes>)>> = Mutex::new(VecDeque::new());
const COUNTED_KEPT: usize = 4;

fn counted(data: &Arc<Vec<u8>>) -> Option<Arc<Sizes>> {
    let known = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
    known.iter().find(|(d, _)| d.upgrade().is_some_and(|d| Arc::ptr_eq(&d, data))).map(|(_, sizes)| Arc::clone(sizes))
}

/// A PDF hayro may have.
pub struct SafePdf {
    pdf: Pdf,
    /// Where the file's bytes are, and what each stream (by where its own begin) unpacks to.
    base: usize,
    sizes: Arc<Sizes>,
    /// Bytes of content of the pages given.
    content: Cell<usize>,
}

/// Opens a PDF when no more of it unpacks than the caps allow; `None` when it's damaged,
/// protected or not safe. `on` is asked now and then whether to go on. To be called, and what it
/// gives used, behind a panic guard: hayro reads a stranger's file.
pub fn open_pdf(data: &Arc<Vec<u8>>, to: PdfUse, on: &mut dyn FnMut() -> bool) -> Option<SafePdf> {
    if data.len() > MAX_PDF || !data.windows(5).take(1024).any(|w| w == b"%PDF-") {
        return None;
    }
    let known = counted(data);
    let again = known.is_some();
    let sizes = match known {
        Some(sizes) => sizes,
        None => Arc::new(streams::sizes(data, to, on).ok()?),
    };
    let base = data.as_ptr() as usize;
    let pdf = Pdf::new(Arc::clone(data)).ok()?;
    let safe = SafePdf { pdf, base, sizes, content: Cell::new(0) };
    if to == PdfUse::Drawing && !again {
        if !drawing::fits(&safe, on) {
            return None;
        }
        let mut known = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|(d, _)| d.strong_count() > 0);
        known.truncate(COUNTED_KEPT - 1);
        known.push_front((Arc::downgrade(data), Arc::clone(&safe.sizes)));
    }
    Some(safe)
}

impl SafePdf {
    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Page `n` (from 0); `None` when there's none, or when its content, with that of the pages
    /// given before, is more than hayro may keep.
    pub fn page(&self, n: usize) -> Option<(&Page<'_>, &XRef)> {
        let content = self.content_of(self.pdf.pages().get(n)?)?;
        self.content.set(self.content.get().saturating_add(content));
        if self.content.get() > MAX_CONTENT {
            return None;
        }
        self.pdf.pages().get(n).map(|p| (p, self.pdf.xref()))
    }

    /// Bytes a page's content unpacks to, as often as it names each of its streams.
    fn content_of(&self, page: &Page<'_>) -> Option<usize> {
        if let Some(one) = page.raw().get::<Stream<'_>>(CONTENTS) {
            return self.size_of(&one);
        }
        let Some(several) = page.raw().get::<Array<'_>>(CONTENTS) else { return Some(0) };
        let mut all = 0usize;
        for one in several.filter_iter::<Stream<'_>>() {
            all = all.saturating_add(self.size_of(&one)?).saturating_add(1);
            if all > MAX_CONTENT {
                return None;
            }
        }
        Some(all)
    }

    /// What a stream unpacks to, as it was counted; `None` for one that wasn't.
    fn size_of(&self, s: &Stream<'_>) -> Option<usize> {
        let raw = s.raw_data();
        let std::borrow::Cow::Borrowed(raw) = raw else { return None };
        let at = (raw.as_ptr() as usize).checked_sub(self.base)?;
        self.sizes.get(&at).copied().map(|n| if s.filters().is_empty() { raw.len() } else { n })
    }
}
