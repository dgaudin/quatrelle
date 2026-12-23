// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files of the fake's messages: what one is, its bytes, and a message posted with one.

use serde_json::{Value, json};

use super::super::Reply;
use super::{Ask, Chat};

/// What a `GET` of a file answers.
#[derive(Clone, Debug)]
pub struct Got {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub bytes: Vec<u8>,
    /// This many zeros after them, and no length said.
    pub zeros: Option<u64>,
}

impl Got {
    pub fn new(status: u16, headers: &[(&str, &str)], bytes: &[u8]) -> Got {
        let headers = headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Got { status, headers, bytes: bytes.to_vec(), zeros: None }
    }
}

/// A message posted with a file.
#[derive(Clone, Debug, Default)]
pub struct Form {
    /// The fields besides the file's, in order.
    pub fields: Vec<(String, String)>,
    /// The headers of the file's part, as they were written.
    pub head: String,
    pub bytes: Vec<u8>,
}

impl Form {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// A form whose file comes last; none when it isn't one, or doesn't end.
    fn of(body: &[u8]) -> Option<Form> {
        let find = |b: &[u8], what: &[u8]| b.windows(what.len()).position(|w| w == what);
        let mut out = Form::default();
        let end = find(body, b"\r\n")?;
        let boundary = body.get(..end).filter(|b| b.starts_with(b"--"))?.to_vec();
        let mut rest = body.get(end + 2..)?;
        loop {
            let split = find(rest, b"\r\n\r\n")?;
            let head = String::from_utf8(rest.get(..split)?.to_vec()).ok()?;
            rest = rest.get(split + 4..)?;
            if head.contains("filename=") {
                let foot = [b"\r\n", boundary.as_slice(), b"--\r\n"].concat();
                (out.head, out.bytes) = (head, rest.strip_suffix(foot.as_slice())?.to_vec());
                return Some(out);
            }
            let next = [b"\r\n", boundary.as_slice(), b"\r\n"].concat();
            let end = find(rest, &next)?;
            let name = head.split("name=\"").nth(1)?.split('"').next()?.to_string();
            out.fields.push((name, String::from_utf8(rest.get(..end)?.to_vec()).ok()?));
            rest = rest.get(end + next.len()..)?;
        }
    }
}

impl Chat {
    /// The answer to a request about a file; `None`: it's another one.
    pub(super) fn contents(&mut self, ask: &Ask) -> Option<Reply> {
        match (ask.method, ask.what, ask.one) {
            ("HEAD", "contents", Some(_)) => Some(Reply { headers: self.file.1.clone(), ..(self.file.0, Value::Null).into() }),
            ("GET", "contents", Some(_)) => {
                let got = if self.gets.len() > 1 { Some(self.gets.remove(0)) } else { self.gets.first().cloned() };
                let got = got.unwrap_or(Got::new(404, &[], b""));
                Some(Reply { headers: got.headers, bytes: Some(got.bytes), zeros: got.zeros, ..(got.status, Value::Null).into() })
            }
            ("POST", "messages", None) if ask.body.starts_with(b"--") => Some(self.posted_with_a_file(ask)),
            _ => None,
        }
    }

    /// A form: the message its fields make, as one posted without a file, with the file's address.
    fn posted_with_a_file(&mut self, ask: &Ask) -> Reply {
        let Some(form) = Form::of(ask.body) else { return (400, json!({"message": "Not a form."})).into() };
        let mut said = json!({});
        for (name, value) in &form.fields {
            said[name] = json!(value);
        }
        self.forms.push(form);
        let body = said.to_string().into_bytes();
        let Some(mut reply) = self.written(&Ask { body: &body, ..*ask }) else { return super::gone() };
        if reply.status == 200 {
            let files = json!([format!("{}/contents/{}", ask.base, super::id("CONTENT", &format!("posted-{}", self.forms.len())))]);
            reply.body["files"] = files.clone();
            for m in self.spaces.iter_mut().flat_map(|s| &mut s.messages).filter(|m| m["id"] == reply.body["id"]) {
                m["files"] = files.clone();
            }
        }
        reply
    }
}
