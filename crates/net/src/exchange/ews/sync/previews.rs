// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: the first lines of the messages listed (`item:Preview`), asked with their details of a
//! server that has them: Exchange 2013 and later ([`ItemSchema.Preview`]: "applicable for clients
//! that target Exchange Online and versions of Exchange starting with Exchange Server 2013"),
//! under that version. One whose answers say it's older is never asked, and one that refuses is
//! asked once, then listed as before for the session.
//!
//! [`ItemSchema.Preview`]: https://learn.microsoft.com/en-us/dotnet/api/microsoft.exchange.webservices.data.itemschema.preview

use super::*;

/// The major version from which Exchange has the field (Exchange 2013).
const FIRST_WITH: u32 = 15;
const PREVIEW_FIELD: &str = "<t:FieldURI FieldURI=\"item:Preview\"/>";

/// The version a request goes under: what an item's preview needs when it names it (text in a
/// request has its quotes escaped: only a field's own element reads so), else what the rest asks for.
pub(in crate::exchange::ews) fn version_for(body: &str) -> &'static str {
    if body.contains(PREVIEW_FIELD) { "Exchange2013" } else { "Exchange2010_SP2" }
}

/// Whether an answer refuses the field for a message: each message of a `GetItem` has its own.
fn refused(doc: &El) -> bool {
    messages(doc).iter().any(|m| {
        m.attr("ResponseClass") == Some("Error")
            && m.text_of("ResponseCode")
                .map(str::trim)
                .is_some_and(|c| c == "ErrorInvalidServerVersion" || crate::ews_pim::FIELD_REFUSED.contains(&c))
    })
}

impl Client {
    /// What `ask` answers, given the field that asks for the messages' first lines, or nothing
    /// when the server doesn't have it. A server that won't answer with it is asked again without:
    /// answering then, it isn't asked for them again this session.
    pub(in crate::exchange::ews) fn with_previews(&self, ask: impl Fn(&str) -> Result<El>) -> Result<El> {
        if self.learnt.no_previews() || self.server_major().is_none_or(|v| v < FIRST_WITH) {
            return ask("");
        }
        let why = match ask(PREVIEW_FIELD) {
            Ok(doc) if !refused(&doc) => return Ok(doc),
            Ok(_) => String::from("refused for each message"),
            Err(NetError::No(e) | NetError::Protocol(e)) => e,
            Err(e) => return Err(e),
        };
        let doc = ask("")?;
        log::info!("ews: the server doesn't give the messages' first lines ({why}): not asked again this session");
        self.learnt.note_no_previews();
        Ok(doc)
    }
}

/// A message's first lines as the list shows them, from its details.
pub(super) fn preview_of(it: &El) -> String {
    it.text_of("Preview").map(mime::preview).unwrap_or_default()
}
