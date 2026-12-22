// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The source the fake Graph server keeps of a message made from its fields: what they say, and
//! nothing they don't (its thread, its other header lines), as Graph does.

use serde_json::Value;

/// The message's source; without its last file when `short` (a server that loses one).
pub(super) fn source_of(input: &Value, short: bool) -> String {
    let who = |a: &Value| a["emailAddress"]["address"].as_str().unwrap_or_default().to_string();
    let list = |of: &str| input[of].as_array().map(|a| a.iter().map(who).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let mut raw =
        format!("From: {}\r\nTo: {}\r\nSubject: {}\r\n", who(&input["from"]), list("toRecipients"), input["subject"].as_str().unwrap_or(""));
    for (field, of) in [("Cc", "ccRecipients"), ("Bcc", "bccRecipients"), ("Reply-To", "replyTo")] {
        let those = list(of);
        if !those.is_empty() {
            raw.push_str(&format!("{field}: {those}\r\n"));
        }
    }
    if let Some(m) = input["internetMessageId"].as_str() {
        raw.push_str(&format!("Message-ID: {m}\r\n"));
    }
    let content = input["body"]["content"].as_str().unwrap_or("");
    let mut files: Vec<&Value> = input["attachments"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    if short {
        files.pop();
    }
    if files.is_empty() {
        raw.push_str(&format!("\r\n{content}\r\n"));
        return raw;
    }
    let kind = if input["body"]["contentType"] == "html" { "html" } else { "plain" };
    raw.push_str("MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"made-again\"\r\n\r\n");
    raw.push_str(&format!("--made-again\r\nContent-Type: text/{kind}; charset=utf-8\r\n\r\n{content}\r\n"));
    for f in files {
        let said = |k: &str| f[k].as_str().unwrap_or_default();
        raw.push_str(&format!(
            "--made-again\r\nContent-Type: {}; name=\"{}\"\r\nContent-Disposition: attachment; filename=\"{}\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            said("contentType"),
            said("name"),
            said("name"),
            said("contentBytes")
        ));
    }
    raw.push_str("--made-again--\r\n");
    raw
}
