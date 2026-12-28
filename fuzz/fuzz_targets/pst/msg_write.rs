// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Any message source written as an Outlook message file (`.msg`): it is refused, or the file is
//! one the reader takes.
#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;
use quatrelle_model::{FolderRole, Summary, organize::ExportMarks};
use quatrelle_net::{msg, pst_export};
use quatrelle_store::Store;

static STORE: LazyLock<Store> = LazyLock::new(Store::memory);

fuzz_target!(|raw: &[u8]| {
    if let Ok(file) = pst_export::message_file(&STORE, &Summary::default(), FolderRole::Inbox, &ExportMarks::default(), raw) {
        let back = msg::to_mime(&file);
        assert!(back.is_ok(), "written, not read: {back:?}");
    }
});
