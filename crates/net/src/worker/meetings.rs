// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: the threads of the online meetings' services, one module for each.

mod nextcloud;
mod webex;

pub(super) use nextcloud::{NextcloudJobs, OrgTokens};
