// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Gmail's labels (`X-GM-EXT-1`, `X-GM-LABELS`): a message's read, and labels added to one. A
//! label is a folder there; a message in several folders is one message under several labels.

use super::*;

/// The most labels read for one message: more aren't all read (the answer is the server's).
pub const LABELS_MAX: usize = 100;

/// Label `label` as a `STORE` sends it: a system one (`\Inbox`) bare, any other quoted; `None`
/// when it can't be sent as it was read (not plain printable text).
pub fn label_arg(label: &str) -> Option<String> {
    let system = label.strip_prefix('\\').is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()));
    if system { Some(label.to_string()) } else { quoted(label) }
}

impl<S: Read + Write> Client<S> {
    /// Message `uid`'s labels (`UID FETCH … X-GM-LABELS`), as the server names them, at most
    /// [`LABELS_MAX`] + 1 (so too many can be told): `None` when it didn't say them (none
    /// answered, or answered in a way not read).
    pub fn uid_labels(&mut self, uid: u32) -> Result<Option<Vec<String>>> {
        let rs = self.cmd(&[Part::Text(&format!("UID FETCH {uid} (UID X-GM-LABELS)"))])?;
        let mut out = None;
        for r in rs {
            let Response::Fetch(_, attrs) = r else { continue };
            let (mut this, mut labels) = (0, None);
            for a in attrs {
                match a {
                    AttributeValue::Uid(u) => this = u,
                    AttributeValue::GmailLabels(l) => labels = Some(l.iter().take(LABELS_MAX + 1).map(|l| l.to_string()).collect::<Vec<_>>()),
                    _ => {}
                }
            }
            if this == uid && labels.is_some() {
                out = labels;
            }
        }
        Ok(out)
    }

    /// Labels added to message `uid` (`UID STORE … +X-GM-LABELS`): each sent as [`label_arg`]
    /// writes it, those that can't be left out.
    pub fn uid_add_labels(&mut self, uid: u32, labels: &[String]) -> Result<()> {
        let args: Vec<String> = labels.iter().filter_map(|l| label_arg(l)).collect();
        if args.is_empty() {
            return Ok(());
        }
        self.cmd(&[Part::Text(&format!("UID STORE {uid} +X-GM-LABELS ({})", args.join(" ")))]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::label_arg;

    #[test]
    fn a_label_is_sent_bare_quoted_or_not_at_all() {
        assert_eq!(label_arg("\\Inbox").as_deref(), Some("\\Inbox"));
        assert_eq!(label_arg("Clients").as_deref(), Some("\"Clients\""));
        assert_eq!(label_arg("Work/\"Big\" \\ deal").as_deref(), Some("\"Work/\\\"Big\\\" \\\\ deal\""));
        assert_eq!(label_arg("\\Not a system one").as_deref(), Some("\"\\\\Not a system one\""));
        assert_eq!(label_arg("Caf\u{e9}"), None);
        assert_eq!(label_arg("a\r\nb"), None);
    }
}
