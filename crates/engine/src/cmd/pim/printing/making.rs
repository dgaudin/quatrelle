// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! PDFs made away from the session: the print page makes one again at each change of its setup, on
//! a thread of its own (a font and a long list packed take a while), and the window goes on.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;

/// A font's bytes, shared with the window's.
pub type FontBytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// A typeface messages are written in, as the window has it ([`Session::print_typefaces`]).
#[derive(Clone)]
pub struct PrintTypeface {
    /// As a message names it (`Arial`); [`print::MONOSPACE`] for code's.
    pub name: String,
    pub regular: FontBytes,
    pub bold: Option<FontBytes>,
}

/// Reads a picture's bytes, hostile as any a sender made: its dots, so many a side at most, and
/// its own size in pixels.
pub type PrintPicture = fn(&[u8], u32) -> Option<(print::Image, (f32, f32))>;

/// What a PDF is made with: the window's fonts, shared.
#[derive(Clone, Default)]
pub struct PdfMaker {
    typefaces: Vec<PrintTypeface>,
    fonts: Option<(Arc<Vec<u8>>, Option<Arc<Vec<u8>>>)>,
    fallbacks: Vec<FontBytes>,
}

impl PdfMaker {
    /// The PDF of a whole document.
    pub fn pdf(&self, doc: &print::Doc) -> Result<Vec<u8>, String> {
        self.pages(doc, &print::Picked::default()).map(|m| m.pdf)
    }

    /// The PDF of the pages of `doc` picked, and how many it has in all.
    pub fn pages(&self, doc: &print::Doc, picked: &print::Picked) -> Result<print::Made, String> {
        self.pages_unless(doc, picked, None)
    }

    /// [`PdfMaker::pages`], given up once `stop` is set.
    pub fn pages_unless(&self, doc: &print::Doc, picked: &print::Picked, stop: Option<Arc<AtomicBool>>) -> Result<print::Made, String> {
        let typefaces: Vec<print::Typeface<'_>> = self
            .typefaces
            .iter()
            .map(|t| print::Typeface { name: &t.name, regular: (*t.regular).as_ref(), bold: t.bold.as_ref().map(|b| (**b).as_ref()) })
            .collect();
        let fallbacks: Vec<&[u8]> = self.fallbacks.iter().map(|f| (**f).as_ref()).collect();
        let fonts = self.fonts.as_ref().map(|(r, b)| print::Fonts {
            regular: r,
            bold: b.as_ref().map(|b| b.as_slice()),
            fallbacks: &fallbacks,
            typefaces: &typefaces,
        });
        print::pdf_unless(doc, fonts, picked, stop)
    }
}

impl Session {
    /// What makes PDFs in the window's fonts, to be taken to another thread.
    pub fn pdf_maker(&self) -> PdfMaker {
        PdfMaker { fonts: self.print_fonts.clone(), fallbacks: self.print_fallbacks.clone(), typefaces: self.print_typefaces.clone() }
    }
}
