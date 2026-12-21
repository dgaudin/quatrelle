// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How Quatrelle looks and moves: colours and type, icons drawn in code, widgets, motion, fonts,
//! thumbnails, and right-to-left text.

pub mod bidi;
pub mod craft_fonts;
pub(crate) mod emoji;
pub(crate) mod fields;
pub mod icons;
pub mod motion;
pub(crate) mod people_field;
pub(crate) mod portraits;
pub(crate) mod secret_box;
pub mod theme;
pub(crate) mod thumbs;
pub(crate) mod typefaces;
pub use typefaces::first_readable;
pub(crate) mod widgets;
