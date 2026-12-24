// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Mail and calendar protocols, each over a stream: IMAP, POP, SMTP, ManageSieve, JMAP,
//! CalDAV/CardDAV, and a calendar published at a link; Nextcloud's sign-in and Talk; and a
//! telephone's registration (SIP).

pub mod dav;
pub mod imap;
pub mod jmap;
pub mod nextcloud;
pub mod phone;
pub mod pop;
pub mod sieve;
pub mod smtp;
pub mod web_calendar;
