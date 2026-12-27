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
//! (packings named by reference) is refused: in doubt, the file isn't read. A file that is enciphered
//! and asks for no password is written again in clear to be drawn, and that copy goes through all of
//! this, hayro never having the other (`clear.rs`); it isn't read for search.
//!
//! A picture in the middle of a content is looked for in the bytes of all that may be one. What
//! looks like one there may be a photo's bytes or a page's words: in doubt, the content is read as
//! hayro reads it when it draws it, and refused for what is really in it.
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
mod clear;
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

/// What a stream unpacks to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Size {
    bytes: usize,
    /// Something in it looks like a picture in the middle of a content that is too big, or nobody
    /// looked: it's told for sure when it's drawn (`drawing::pictures_drawn`).
    doubt: bool,
}

/// What each stream unpacks to, by where its own bytes begin.
type Sizes = HashMap<usize, Size>;

/// A PDF found safe to draw.
struct Counted {
    given: Weak<Vec<u8>>,
    /// What hayro has of it: itself, or its copy in clear.
    clear: Option<Arc<Vec<u8>>>,
    sizes: Arc<Sizes>,
}

/// The last PDFs found safe to draw: one is opened again for each of its pages, and counting a big
/// one takes a second. By the very bytes in memory, which nobody changes while they're shared.
static COUNTED: Mutex<VecDeque<Counted>> = Mutex::new(VecDeque::new());
const COUNTED_KEPT: usize = 4;

/// What is known of a PDF: its copy in clear, if it needs one, and its sizes. Those nobody has any
/// more are let go of.
fn counted(data: &Arc<Vec<u8>>) -> Option<(Option<Arc<Vec<u8>>>, Arc<Sizes>)> {
    let mut known = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
    known.retain(|c| c.given.strong_count() > 0);
    known.iter().find(|c| std::ptr::eq(c.given.as_ptr(), Arc::as_ptr(data))).map(|c| (c.clear.clone(), Arc::clone(&c.sizes)))
}

/// A PDF hayro may have.
pub struct SafePdf {
    pdf: Pdf,
    /// Where the file's bytes are, and what each stream (by where its own begin) unpacks to.
    base: usize,
    sizes: Arc<Sizes>,
    /// Bytes of content of the pages given.
    content: Cell<usize>,
    /// Quatrelle made it: nothing is counted.
    own: bool,
}

/// Opens a PDF Quatrelle has just made, to show it before it's printed: it holds what the user
/// prints, however much of it there is. Never one that came from somewhere else.
pub fn open_own_pdf(data: &Arc<Vec<u8>>) -> Option<SafePdf> {
    let pdf = Pdf::new(Arc::clone(data)).ok()?;
    Some(SafePdf { pdf, base: data.as_ptr() as usize, sizes: Arc::default(), content: Cell::new(0), own: true })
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
    let (clear, sizes) = match known {
        Some(known) => known,
        None => {
            let clear = if to == PdfUse::Drawing { clear::clear(data, on).ok()?.map(Arc::new) } else { None };
            let sizes = streams::sizes(clear.as_ref().unwrap_or(data), to, on).ok()?;
            (clear, Arc::new(sizes))
        }
    };
    if to == PdfUse::Text && clear.is_some() {
        return None;
    }
    let read = clear.as_ref().unwrap_or(data);
    let pdf = Pdf::new(Arc::clone(read)).ok()?;
    if to == PdfUse::Drawing {
        // An entry of its table found wrong has hayro make the table again, once, from all the
        // file has. Each is read first, so what is looked at here is what is drawn.
        for _ in pdf.objects() {
            if !again && !on() {
                return None;
            }
        }
    }
    let safe = SafePdf { pdf, base: read.as_ptr() as usize, sizes, content: Cell::new(0), own: false };
    if to == PdfUse::Drawing && !again {
        if !drawing::fits(&safe, on) {
            return None;
        }
        let mut known = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
        known.truncate(COUNTED_KEPT - 1);
        known.push_front(Counted { given: Arc::downgrade(data), clear, sizes: Arc::clone(&safe.sizes) });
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
        let page = self.pdf.pages().get(n)?;
        if self.own {
            return Some((page, self.pdf.xref()));
        }
        let content = self.content_of(page)?;
        self.content.set(self.content.get().saturating_add(content.bytes));
        if self.content.get() > MAX_CONTENT {
            return None;
        }
        if content.doubt {
            let mut on = || true;
            drawing::pictures_drawn(page.page_stream().unwrap_or_default(), &mut chain::Meter::new(MAX_ALL, &mut on)).ok()?;
        }
        Some((page, self.pdf.xref()))
    }

    /// What a page's content unpacks to, as often as it names each of its streams.
    fn content_of(&self, page: &Page<'_>) -> Option<Size> {
        if let Some(one) = page.raw().get::<Stream<'_>>(CONTENTS) {
            return self.size_of(&one);
        }
        let Some(several) = page.raw().get::<Array<'_>>(CONTENTS) else { return Some(Size::default()) };
        let mut all = Size::default();
        for one in several.filter_iter::<Stream<'_>>() {
            let one = self.size_of(&one)?;
            all = Size { bytes: all.bytes.saturating_add(one.bytes).saturating_add(1), doubt: all.doubt || one.doubt };
            if all.bytes > MAX_CONTENT {
                return None;
            }
        }
        Some(all)
    }

    /// What a stream unpacks to, as it was counted; `None` for one that wasn't.
    fn size_of(&self, s: &Stream<'_>) -> Option<Size> {
        let known = self.sizes.get(&self.place_of(s)?).copied()?;
        Some(if s.filters().is_empty() { Size { bytes: s.raw_data().len(), ..known } } else { known })
    }

    /// Where a stream's own bytes begin.
    fn place_of(&self, s: &Stream<'_>) -> Option<usize> {
        let std::borrow::Cow::Borrowed(raw) = s.raw_data() else { return None };
        (raw.as_ptr() as usize).checked_sub(self.base)
    }
}
