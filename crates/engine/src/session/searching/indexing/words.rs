// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A downloaded message's words as search keeps them: its text, then its files' names a line
//! each, read as one text by the words looked for anywhere, and the names apart (`attachment:`).

use std::ops::Deref;

use super::*;

#[derive(Clone, Debug)]
pub(crate) struct BodyWords {
    joined: Arc<str>,
    /// Where the names begin in it (its length when there are none).
    names_at: usize,
}

impl BodyWords {
    pub fn of(raw: &[u8]) -> BodyWords {
        let doc = mime::index_doc(raw);
        let names_at = doc.text.len();
        BodyWords { joined: Arc::from(doc.joined()), names_at }
    }

    /// The files' names, a line each.
    pub fn names(&self) -> &str {
        self.joined.get(self.names_at..).unwrap_or_default().trim_start_matches('\n')
    }
}

impl Deref for BodyWords {
    type Target = str;

    fn deref(&self) -> &str {
        &self.joined
    }
}
