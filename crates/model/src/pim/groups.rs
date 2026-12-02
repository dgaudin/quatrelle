// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A distribution group found where someone's calendar was opened (issue #320).

use serde::{Deserialize, Serialize};

/// An address opened as someone's calendar that's a group's, with everyone in it (the groups
/// inside it counted in), to open their calendars instead.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundGroup {
    pub address: String,
    /// Its name, as the directory gives it (empty when it gives none).
    pub name: String,
    /// The addresses of the people in it who have a mailbox on the server.
    pub people: Vec<String>,
}
