// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests of a folder's sync itself: listed whole, or by what changed (delta queries).

mod connections;
mod delta;
mod listing;
mod sorting;
mod todo;
mod watching;
mod whole;

use super::*;
