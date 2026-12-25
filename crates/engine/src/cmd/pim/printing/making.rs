// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! PDFs made away from the session: the print page makes one again at each change of its setup, on
//! a thread of its own (a font and a long list packed take a while), and the window goes on.

use std::sync::Arc;

use super::*;

/// What a PDF is made with: the window's fonts, shared.
#[derive(Clone, Default)]
pub struct PdfMaker {
    fonts: Option<(Arc<Vec<u8>>, Option<Arc<Vec<u8>>>)>,
    fallbacks: Vec<Arc<dyn AsRef<[u8]> + Send + Sync>>,
}

impl PdfMaker {
    /// The PDF of a whole document.
    pub fn pdf(&self, doc: &print::Doc) -> Result<Vec<u8>, String> {
        self.pages(doc, &print::Picked::default()).map(|m| m.pdf)
    }

    /// The PDF of the pages of `doc` picked, and how many it has in all.
    pub fn pages(&self, doc: &print::Doc, picked: &print::Picked) -> Result<print::Made, String> {
        let fallbacks: Vec<&[u8]> = self.fallbacks.iter().map(|f| (**f).as_ref()).collect();
        let fonts = self.fonts.as_ref().map(|(r, b)| print::Fonts { regular: r, bold: b.as_ref().map(|b| b.as_slice()), fallbacks: &fallbacks });
        print::pdf_of(doc, fonts, picked)
    }
}

impl Session {
    /// What makes PDFs in the window's fonts, to be taken to another thread.
    pub fn pdf_maker(&self) -> PdfMaker {
        PdfMaker { fonts: self.print_fonts.clone(), fallbacks: self.print_fallbacks.clone() }
    }
}
