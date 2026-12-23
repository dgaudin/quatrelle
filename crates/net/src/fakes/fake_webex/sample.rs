// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Webex account with spaces, for the tests of what checks it: names, addresses, titles and
//! texts nothing said about it may carry.

use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

use super::chat::{Chat, PHOTOS, Space, T0, id};
use super::{Data, TOKEN, serve};
use crate::fakes::Stop;
use crate::fakes::fake_graph::rfc3339;

/// The space with the most in it, as the link Webex copies has it.
pub const GUILD: &str = "3f0e8f10-93a1-11f0-a6d5-0123456789ab";
/// A quiet space, to write in.
pub const TRIAL: &str = "5a6b7c80-93a1-11f0-a6d5-ba9876543210";

/// A fake Webex account, for other crates' tests.
#[cfg_attr(test, allow(dead_code))]
pub struct WebexSample {
    /// The API address (`…/v1`).
    pub base: String,
    /// The one bearer token it takes.
    pub token: &'static str,
    /// The quiet space to write in, by the link Webex copies.
    pub space: String,
    /// Its names, addresses, titles, texts and ids: what nothing said about it may carry.
    pub private: Vec<&'static str>,
    data: Arc<Mutex<Data>>,
    _stop: Stop,
}

#[cfg_attr(test, allow(dead_code))]
impl WebexSample {
    /// The messages posted, changed and deleted: how many of each, whatever the space.
    pub fn done(&self) -> Vec<&'static str> {
        let data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        data.chat.iter().flat_map(|c| c.done.iter().map(|(gesture, _)| *gesture)).collect()
    }

    /// Every request, as `METHOD path?query`.
    pub fn calls(&self) -> Vec<String> {
        self.data.lock().unwrap_or_else(PoisonError::into_inner).calls.clone()
    }
}

/// What nothing said about the sample may carry.
pub fn private() -> Vec<&'static str> {
    vec!["uixote", "arshmallow", "anana", "udding", "armalade", "contoso", "fabrikam", "Y2lzY29z", "ciscospark", "3f0e8f10", "5a6b7c80", "@", "//"]
}

fn person(name: &str, org: &str, photo: bool) -> Value {
    let first = name.split(' ').next().unwrap_or_default().to_lowercase();
    let mut p = json!({
        "id": id("PEOPLE", &first), "displayName": name, "orgId": id("ORGANIZATION", org), "emails": [format!("{first}@{org}.example")]
    });
    if photo {
        p["avatar"] = json!(format!("https://{PHOTOS}/{first}~80"));
    }
    p
}

fn member(p: &Value) -> Value {
    json!({
        "id": id("MEMBERSHIP", p["id"].as_str().unwrap_or_default()), "personId": p["id"], "personDisplayName": p["displayName"],
        "personEmail": p["emails"][0], "personOrgId": p["orgId"], "isModerator": false
    })
}

/// The account: Quixote Morgan; a team's space of 130 messages, of every sort, with someone of
/// another organisation; a one-to-one; a quiet space; and one whose title stayed encrypted.
pub fn account(base_of_files: &str) -> Chat {
    let me = person("Quixote Morgan", "contoso", true);
    let people = [me.clone(), person("Banana Lima", "contoso", true), person("Pudding Rossi", "fabrikam", false)];
    let who = |n: usize| people.get(n % people.len()).cloned().unwrap_or_default();
    let mut chat = Chat::new(me);
    let message = |n: usize| id("MESSAGE", &format!("marmalade-{n}"));
    let mut guild = Space::new(GUILD, "group", "Secret marmalade plan", T0 + 130 * 60_000);
    guild.team = true;
    guild.members = people.iter().map(member).collect();
    guild.messages = (0..130_usize)
        .map(|n| {
            let from = who(n);
            let at = T0 + i64::try_from(n).unwrap_or(0) * 60_000;
            let mut m = json!({
                "id": message(n), "roomId": guild.id, "roomType": "group", "text": format!("Marmalade secret {n}"),
                "personId": from["id"], "personEmail": from["emails"][0], "created": rfc3339(at)
            });
            if n % 2 == 0 {
                m["html"] = json!(format!("<p>Marmalade secret {n}</p>"));
            }
            if n % 10 == 4 {
                m["mentionedPeople"] = json!([people[1]["id"]]);
                m["html"] = json!(format!(
                    "<p><spark-mention data-object-type=\"person\" data-object-id=\"{}\">Banana</spark-mention> marmalade</p>",
                    people[1]["id"].as_str().unwrap_or_default()
                ));
                m["markdown"] = json!("**marmalade**");
            }
            if n % 20 == 5 {
                m["parentId"] = json!(message(n - 1));
            }
            if n % 40 == 7 {
                m["files"] = json!([format!("{base_of_files}/contents/{}", id("CONTENT", &format!("marmalade-{n}/0")))]);
            }
            if n == 60 {
                m["updated"] = json!(rfc3339(at + 1000));
            }
            m
        })
        .rev()
        .collect();
    let mut one = Space::new("quixote-one", "direct", "Banana Lima", T0 + 140 * 60_000);
    one.members = people.iter().take(2).map(member).collect();
    one.messages =
        vec![json!({"id": message(900), "roomId": one.id, "text": "Marmalade aside", "personId": people[1]["id"], "created": rfc3339(T0)})];
    let mut trial = Space::new(TRIAL, "group", "Quixote tries", T0);
    trial.members = people.iter().take(1).map(member).collect();
    let mut sealed = Space::new("quixote-sealed", "group", "eyJhbGciOiJkaXIiLCJ-marmalade", T0 + 60_000);
    sealed.odd = json!({"errors": {"title": {"code": "kms_failure", "reason": "Key management server failed to respond appropriately."}}});
    chat.spaces = vec![trial, sealed, guild, one];
    chat.people = people.to_vec();
    chat
}

/// Start a fake Webex with [`account`]. It runs until the test process ends.
#[cfg_attr(test, allow(dead_code))]
pub fn webex_sample() -> WebexSample {
    let server = serve(Data::default());
    let chat = account(&server.base);
    server.data.lock().unwrap_or_else(PoisonError::into_inner).chat = Some(chat);
    WebexSample {
        base: server.base,
        token: TOKEN,
        space: format!("webexteams://im?space={TRIAL}"),
        private: private(),
        data: server.data,
        _stop: server._stop,
    }
}
