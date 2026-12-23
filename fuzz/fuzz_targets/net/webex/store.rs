// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The local copy of the Webex spaces (`webex-<..>.quatrelle`) read back as the hostile file it may be:
//! opened as one's own only when it says so, someone else's never read, each record within its cap. The
//! input is keys and their bytes, as `quatrelle_net::webex::fuzz_webex_copy` reads them.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Err(broken) = quatrelle_net::webex::fuzz_webex_copy(data) {
        panic!("{broken}");
    }
});
