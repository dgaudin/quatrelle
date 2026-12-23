// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A system whose sessions' tickets Quatrelle doesn't use.

use zeroize::Zeroizing;

use super::{Refusal, Step};

/// Never made here.
pub(super) enum Context {}

pub(super) fn begin(_host: &str, _binding: Option<&[u8]>) -> Result<(Context, Zeroizing<Vec<u8>>), Refusal> {
    Err(Refusal::Unsupported)
}

impl Context {
    pub(super) fn step(&mut self, _token: &[u8]) -> Result<Step, Refusal> {
        match *self {}
    }
}
