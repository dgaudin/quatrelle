// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The language model set in Options: an OpenAI-compatible `chat/completions` (a server on this
//! computer, the organisation's, or an online service), asked one question at a time. In the
//! clear (`http://`) it's reached on this computer or a private network only: the text of the
//! messages asked about and the key never cross the internet unencrypted
//! ([`http::send_private_in_clear`]).

use quatrelle_model::AccountConfig;
use quatrelle_shield::Zeroizing;

use crate::http::{self, Request};
use crate::{NetError, Result};

/// The longest answer read.
const MAX_ANSWER: usize = 2 << 20;

/// Where the keychain keeps the language model's key: an entry of its own, no account's.
pub fn keyring() -> AccountConfig {
    AccountConfig { id: "language-model".into(), email: "language-model".into(), ..Default::default() }
}

/// What the keychain entry is called.
pub const KEY: &str = "llm";

/// Ask `model` at `url` (the API's base, `…/v1`, or its `chat/completions` itself) these
/// messages, (role, text); the answer's text.
pub fn ask(url: &str, model: &str, key: Option<&str>, messages: &[(String, String)]) -> Result<String> {
    let base = url.trim().trim_end_matches('/');
    let endpoint = if base.ends_with("/chat/completions") { base.to_string() } else { format!("{base}/chat/completions") };
    let body = serde_json::json!({
        "model": model.trim(),
        "stream": false,
        "messages": messages.iter().map(|(role, content)| serde_json::json!({"role": role, "content": content})).collect::<Vec<_>>(),
    });
    let mut req = Request::post(&endpoint, "application/json", body.to_string().into_bytes(), MAX_ANSWER);
    if let Some(k) = key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.header("Authorization", &bearer(k));
    }
    let resp = http::send_private_in_clear(&req)?;
    answer(resp.status, &resp.body)
}

/// The `Authorization` header for the model's key: made in a buffer of its exact size and wiped
/// when dropped, so the key leaves no copy behind.
fn bearer(key: &str) -> Zeroizing<String> {
    let mut header = Zeroizing::new(String::with_capacity(7usize.saturating_add(key.len())));
    header.push_str("Bearer ");
    header.push_str(key);
    header
}

/// The most model names kept from a list.
const MAX_MODELS: usize = 1000;

/// The models the server at `url` (as for [`ask`]) offers: `GET …/models`, as OpenAI's API and
/// the servers copying it answer (Ollama's own list too); sorted, each once.
pub fn models(url: &str, key: Option<&str>) -> Result<Vec<String>> {
    let base = url.trim().trim_end_matches('/');
    let base = base.strip_suffix("/chat/completions").unwrap_or(base);
    let mut req = Request::get(&format!("{base}/models"), MAX_ANSWER);
    if let Some(k) = key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.header("Authorization", &bearer(k));
    }
    let resp = http::send_private_in_clear(&req)?;
    model_names(resp.status, &resp.body)
}

/// The names in a list of models, or why there's none.
fn model_names(status: u16, body: &[u8]) -> Result<Vec<String>> {
    let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(refusal(status, &v, body));
    }
    let listed = v.get("data").or_else(|| v.get("models")).and_then(|l| l.as_array());
    let Some(listed) = listed else {
        return Err(NetError::Protocol("the language model's server didn't list its models".into()));
    };
    let mut names: Vec<String> = listed
        .iter()
        .filter_map(|m| m.get("id").or_else(|| m.get("name")).and_then(|n| n.as_str()))
        .map(|n| n.trim().chars().take(200).collect::<String>())
        .filter(|n| !n.is_empty())
        .take(MAX_MODELS)
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    Ok(names)
}

/// Why the server said no: its own words when it gave some.
fn refusal(status: u16, v: &serde_json::Value, body: &[u8]) -> NetError {
    let said = v
        .pointer("/error/message")
        .and_then(|m| m.as_str())
        .map(|m| m.chars().take(300).collect::<String>())
        .unwrap_or_else(|| String::from_utf8_lossy(body).chars().take(200).collect());
    NetError::No(format!("the language model answered HTTP {status}: {}", said.trim()))
}

/// The text of a `chat/completions` answer, or why there's none.
fn answer(status: u16, body: &[u8]) -> Result<String> {
    let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(refusal(status, &v, body));
    }
    v.pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .ok_or_else(|| NetError::Protocol("the language model's answer has no text".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The header carrying the model's key is made in a buffer of its exact size (no copy is left
    /// behind by a growing string), and wiped when dropped.
    #[test]
    fn the_models_key_is_sent_in_a_wiped_buffer_of_its_size() {
        let header = bearer("sk-example");
        assert_eq!(header.as_str(), "Bearer sk-example");
        assert_eq!(header.capacity(), "Bearer sk-example".len());
    }

    #[test]
    fn an_answer_gives_its_text_or_why_not() {
        let ok = br#"{"choices":[{"index":0,"message":{"role":"assistant","content":"  - Le devis est accepte.\n"}}]}"#;
        assert_eq!(answer(200, ok).unwrap(), "- Le devis est accepte.");
        let refused = br#"{"error":{"message":"Incorrect API key provided","type":"invalid_request_error"}}"#;
        let e = answer(401, refused).unwrap_err().to_string();
        assert!(e.contains("401") && e.contains("Incorrect API key"), "{e}");
        assert!(answer(502, b"Bad Gateway").unwrap_err().to_string().contains("Bad Gateway"));
        assert!(answer(200, br#"{"choices":[]}"#).is_err());
        assert!(answer(200, b"not json").is_err());
    }

    #[test]
    fn a_list_of_models_gives_their_names() {
        let openai = br#"{"object":"list","data":[{"id":"mistral-small","object":"model"},{"id":"Llama3.1:8b"},{"id":"mistral-small"},{"id":" "}]}"#;
        assert_eq!(model_names(200, openai).unwrap(), ["Llama3.1:8b", "mistral-small"]);
        let ollama = br#"{"models":[{"name":"qwen2.5:7b","size":1},{"name":"gemma2"}]}"#;
        assert_eq!(model_names(200, ollama).unwrap(), ["gemma2", "qwen2.5:7b"]);
        let refused = br#"{"error":{"message":"Incorrect API key provided"}}"#;
        assert!(model_names(401, refused).unwrap_err().to_string().contains("Incorrect API key"));
        assert!(model_names(200, b"{}").is_err());
        assert!(model_names(200, b"not json").is_err());
    }

    /// A server on this computer, answering as Ollama or llama.cpp's do.
    #[test]
    fn a_local_server_is_asked() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/v1/", l.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while !String::from_utf8_lossy(&got).contains("\"stream\"") {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"Résumé"}}]}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                .unwrap();
            String::from_utf8_lossy(&got).to_string()
        });
        let text = ask(&url, "llama3", Some("k1"), &[("user".into(), "Bonjour".into())]).unwrap();
        assert_eq!(text, "Résumé");
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/chat/completions"), "{request}");
        assert!(request.contains("Bearer k1") && request.contains("\"model\":\"llama3\""), "{request}");
    }

    use quatrelle_model::addr::private_network::PUBLIC_IN_CLEAR;

    fn refused_in_the_clear(r: Result<impl std::fmt::Debug>) -> bool {
        matches!(&r, Err(NetError::Refused(m)) if m == PUBLIC_IN_CLEAR)
    }

    /// Owner's rule (1.12): the model's server in the clear (`http://`) at an address on the
    /// internet is refused before anything is sent, the messages' text and the key included. A
    /// documentation address stands for one; the error says why, in words the interface translates.
    #[test]
    fn a_public_address_in_the_clear_is_refused_before_anything_is_sent() {
        let asked = std::time::Instant::now();
        for url in ["http://203.0.113.5/v1", "http://[2001:db8::5]:8080/v1", "http://[::ffff:203.0.113.5]/v1"] {
            assert!(refused_in_the_clear(models(url, Some("sk-secret"))), "{url}");
            assert!(refused_in_the_clear(ask(url, "m", Some("sk-secret"), &[("user".into(), "the text".into())])), "{url}");
        }
        assert!(asked.elapsed() < std::time::Duration::from_secs(2), "no connection was tried: {:?}", asked.elapsed());
    }

    /// A name is judged on what it resolves to (here, without the DNS): one that resolves to the
    /// internet is refused in the clear.
    #[test]
    fn a_name_that_resolves_to_the_internet_is_refused_in_the_clear() {
        crate::stream::resolve_in_test("llm.example.com", &["203.0.113.5".parse().unwrap(), "2001:db8::5".parse().unwrap()]);
        assert!(refused_in_the_clear(models("http://llm.example.com:11434/v1", Some("sk-secret"))));
        assert!(refused_in_the_clear(ask("http://llm.example.com/v1", "m", None, &[("user".into(), "the text".into())])));
    }

    /// The owner's case: a model in the clear on this computer, or on the network under a name
    /// that resolves to it, still answers; a name with a public address besides is connected to
    /// at its private one only.
    #[test]
    fn a_server_on_this_computer_or_its_network_still_answers_in_the_clear() {
        let url = crate::fakes::fake_llm::serve_llm(vec![crate::fakes::fake_llm::FakeLlm::Answer("Résumé".into())]);
        assert_eq!(models(&url, None).unwrap(), ["fake"]);
        assert_eq!(ask(&url, "fake", Some("k1"), &[("user".into(), "Bonjour".into())]).unwrap(), "Résumé");
        let port = url.trim_end_matches("/v1").rsplit(':').next().unwrap().to_string();
        crate::stream::resolve_in_test("llm.studio.example", &["203.0.113.5".parse().unwrap(), "127.0.0.1".parse().unwrap()]);
        let asked = std::time::Instant::now();
        assert_eq!(models(&format!("http://llm.studio.example:{port}/v1"), None).unwrap(), ["fake"]);
        assert!(asked.elapsed() < std::time::Duration::from_secs(2), "the public address wasn't tried: {:?}", asked.elapsed());
    }

    /// A server on the network that sends the list of models elsewhere: a redirect in the clear
    /// to the internet is refused as the first address would be, the key never sent there.
    #[test]
    fn a_redirect_to_the_internet_in_the_clear_is_refused() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for (to, conn) in ["http://203.0.113.5/v1/models", "http://models.example.com/v1/models"].into_iter().zip(l.incoming()) {
                let mut s = conn.unwrap();
                let _ = s.read(&mut [0u8; 4096]);
                let _ = write!(s, "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        crate::stream::resolve_in_test("models.example.com", &["203.0.113.9".parse().unwrap()]);
        let url = format!("http://127.0.0.1:{port}/v1");
        assert!(refused_in_the_clear(models(&url, Some("sk-secret"))), "to an address on the internet");
        assert!(refused_in_the_clear(models(&url, Some("sk-secret"))), "to a name on the internet");
    }
}
