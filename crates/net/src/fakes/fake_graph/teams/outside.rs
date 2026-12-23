// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's people of other organisations: `POST /chats` with a member given by
//! `tenantId` (an address with its domain, or an object id with its organisation's GUID; the bound
//! name percent-decoded, then its doubled apostrophes undone), a chat read by `GET /chats/{id}`
//! with its members on `$expand`, a file shared with an address the directory doesn't know (who
//! becomes a guest), `createLink` for people, the user's own file by its name, and a shared file's
//! description. Every other request goes on to the fake's other routes.

use super::*;
use crate::fakes::TeamsSample;

/// Someone of another organisation: `user.mail` is their address.
#[derive(Clone, Debug, Default)]
pub(crate) struct FakeOutsider {
    pub(crate) user: FakeUser,
    /// Their organisation: its GUID, and its domain.
    pub(crate) tenant: String,
    pub(crate) domain: String,
}

/// The people of other organisations, and what is allowed with them.
#[derive(Clone, Debug, Default)]
pub(crate) struct FakeOutside {
    pub(crate) people: Vec<FakeOutsider>,
    /// A conversation with them is refused with 403.
    pub(crate) blocked: bool,
    /// An address bound with its `@` percent-encoded is refused with 400.
    pub(crate) plain_at_only: bool,
    /// Sharing with an address the directory doesn't know is refused: 400, `sharingFailed` inside.
    pub(crate) no_new_guest: bool,
    /// `createLink` is refused with 403.
    pub(crate) no_links: bool,
    /// Shared files' descriptions are refused with 403.
    pub(crate) no_shares: bool,
    /// The error code of the refusals above, in place of Graph's.
    pub(crate) code: Option<String>,
    /// The meeting of a chat (`onlineMeetingInfo.joinWebUrl`), by the chat's id.
    pub(crate) meetings: HashMap<String, String>,
    /// The names bound in the conversations asked for, as they came.
    pub(crate) bound: Vec<String>,
    /// The `createLink` bodies received.
    pub(crate) links: Vec<Value>,
}

impl FakeOutside {
    pub(super) fn tenant_of(&self, id: &str) -> Option<&str> {
        self.people.iter().find(|p| p.user.id == id).map(|p| p.tenant.as_str())
    }

    fn refused(&self, status: u16, code: &str) -> Reply {
        Reply::error(status, self.code.as_deref().unwrap_or(code), "Refused for vera@fabrikam.example, as the test asked.")
    }
}

impl FakeTeams {
    /// The routes of this module: `None` for the others, and for a conversation or a share that
    /// has nothing to do with another organisation.
    pub(super) fn outside_route(&mut self, name: &str, p: &[&str], q: &HashMap<String, String>, input: &Value, base: &str) -> Option<Reply> {
        let not_found = || Reply::error(404, "itemNotFound", "Not found.");
        let email = || input.pointer("/recipients/0/email").and_then(Value::as_str).unwrap_or_default().to_string();
        Some(match name {
            "createChat" => {
                let members = input.get("members")?.as_array()?;
                let other = members.iter().find(|m| m.get("tenantId").is_some())?.clone();
                self.outside_chat(&other, base)
            }
            "chat" => {
                let Some(c) = self.chats.iter().find(|c| Some(&c.id.as_str()) == p.get(1)) else { return Some(not_found()) };
                let mut v = self.chat_json(c, false);
                if let Some(join) = self.outside.meetings.get(&c.id) {
                    v["onlineMeetingInfo"] = json!({"calendarEventId": null, "joinWebUrl": join, "organizer": null});
                }
                if q.get("$expand").is_some_and(|e| e == "members") {
                    v["members"] = Value::Array(self.members_json(c));
                }
                Reply::json(200, &v)
            }
            "invite" => {
                let user = self.outside.people.iter().find(|o| o.user.mail == email())?.user.clone();
                let known = self.directory.iter().any(|u| u.mail == user.mail);
                if self.outside.no_new_guest && !known {
                    let inner = json!({"code": self.outside.code.as_deref().unwrap_or("sharingFailed")});
                    return Some(Reply::json(400, &json!({"error": {"code": "invalidRequest", "message": user.mail, "innerError": inner}})));
                }
                if !known && !self.drive_files.forbid_share {
                    let guest = FakeUser { id: user.id.replacen("00000000", "0000000a", 1), ..user };
                    self.guests.push(guest.id.clone());
                    self.directory.push(guest);
                }
                return None;
            }
            "createLink" => {
                self.outside.links.push(input.clone());
                let there = self.drive_files.files.iter().any(|f| Some(&f.id.as_str()) == p.get(3));
                if self.outside.no_links {
                    self.outside.refused(403, "accessDenied")
                } else if !there {
                    not_found()
                } else if input["scope"] != "users" || input["type"] != "view" || !email().contains('@') {
                    Reply::error(400, "invalidRequest", "Not a link for people.")
                } else {
                    Reply::json(
                        201,
                        &json!({"id": "perm-link", "link": {"scope": "users", "type": "view", "webUrl": "https://contoso-my.sharepoint.com/:t:/g/SECRETLINK"}}),
                    )
                }
            }
            "itemByName" => match self.drive_files.files.iter().find(|f| p.get(4) == Some(&f.name.as_str())) {
                Some(f) => Reply::json(200, &json!({"id": f.id})),
                None => not_found(),
            },
            "sharedItem" if self.outside.no_shares => self.outside.refused(403, "accessDenied"),
            "sharedItem" => match p.get(1).and_then(|id| self.shared_bytes(id)) {
                Some(b) => Reply::json(200, &json!({"id": "01THEIRS", "size": b.len(), "file": {"mimeType": "text/plain"}})),
                None => not_found(),
            },
            _ => return None,
        })
    }

    /// The conversation with someone of another organisation: the one there is, or a new one.
    fn outside_chat(&mut self, member: &Value, base: &str) -> Reply {
        let bad = |why: &str| Reply::error(400, "BadRequest", why);
        let bound =
            member["user@odata.bind"].as_str().and_then(|b| b.strip_prefix(&format!("{base}/users('"))?.strip_suffix("')")).unwrap_or_default();
        self.outside.bound.push(bound.to_string());
        if self.outside.plain_at_only && bound.contains("%40") {
            return bad("The user isn't one.");
        }
        if self.outside.blocked {
            return self.outside.refused(403, "Forbidden");
        }
        // A quote alone would end the name.
        let decoded = quatrelle_model::mailto::percent_decode(bound);
        if decoded.replace("''", "").contains('\'') || member["roles"] != json!(["owner"]) {
            return bad("The member isn't bound as Graph documents.");
        }
        let (who, tenant) = (decoded.replace("''", "'"), member["tenantId"].as_str().unwrap_or_default());
        let found = self.outside.people.iter().find(|o| (o.user.upn == who && o.domain == tenant) || (o.user.id == who && o.tenant == tenant));
        let Some(user) = found.map(|o| o.user.clone()) else { return Reply::error(403, "Forbidden", "No such person.") };
        let there = self.chats.iter().position(|c| c.kind == "oneOnOne" && c.members.iter().any(|m| m.id == user.id));
        let at = there.unwrap_or_else(|| {
            let id = format!("19:{}_{}@unq.gbl.spaces", self.me.id, user.id);
            let updated = Some(rfc3339(self.now()));
            self.chats.push(FakeChat { updated, ..FakeChat::new(&id, "oneOnOne", None, vec![self.me.clone(), user]) });
            self.chats.len() - 1
        });
        let Some(chat) = self.chats.get(at) else { return bad("No chat.") };
        let mut v = self.chat_json(chat, false);
        if let Some(made) = chat.updated.as_ref().filter(|_| chat.messages.is_empty()) {
            v["createdDateTime"] = json!(made);
        }
        Reply::json(201, &v)
    }
}

/// The ids, names and addresses of the sample.
pub(crate) const ME_ID: &str = "00000000-0000-4000-8000-0000000000e1";
pub(crate) const HOME: &str = "00000000-0000-4000-8000-00000000c0c0";
pub(crate) const VERA_ID: &str = "00000000-0000-4000-8000-0000000000f1";
pub(crate) const AWAY: &str = "00000000-0000-4000-8000-00000000fafa";
pub(crate) const VERA: &str = "vera.o'neil+work@fabrikam.example";
pub(crate) const THEIR_FILE: &str = "https://fabrikam-my.sharepoint.com/:w:/g/personal/vera_fabrikam_example/EMARZIPAN?e=pan";
pub(crate) const THEIR_GROUP: &str = "19:marzipan-group@thread.v2";

/// A user with a person of another organisation, a file they shared and a meeting they made.
pub(crate) fn with_outsiders() -> FakeTeams {
    let me = FakeUser::new(ME_ID, "Quixote Morgan");
    let vera = FakeUser { id: VERA_ID.into(), display_name: "Vera Marzipan".into(), mail: VERA.into(), upn: VERA.into() };
    let group =
        FakeChat { tenant: Some(AWAY.into()), ..FakeChat::new(THEIR_GROUP, "meeting", Some("Marzipan plan"), vec![me.clone(), vera.clone()]) };
    let mut t = FakeTeams { chats: vec![group], ..FakeTeams::new(me, HOME) };
    t.drive = Some("https://contoso-my.sharepoint.com/personal/quixote_contoso_example/Documents".into());
    t.shares.insert(THEIR_FILE.into(), b"marzipan".to_vec());
    t.outside.people = vec![FakeOutsider { user: vera, tenant: AWAY.into(), domain: "fabrikam.example".into() }];
    t.outside.meetings.insert(THEIR_GROUP.into(), "https://teams.microsoft.com/l/meetup-join/marzipan".into());
    t
}

/// What nothing said about [`with_outsiders`] may carry.
pub(crate) fn private() -> Vec<&'static str> {
    vec![
        "Quixote",
        "quixote",
        "contoso",
        "Vera",
        "vera",
        "neil",
        "fabrikam",
        "arzipan",
        "MARZIPAN",
        "00000000",
        "0000000a",
        "19:",
        "unq.gbl",
        "thread.v2",
        "@",
        "http:",
        "https:",
        "SECRET",
        "perm-",
        "01ITEM",
        "01THEIRS",
        "Refused for",
    ]
}

/// A fake Graph server with a person of another organisation, for other crates' tests.
#[cfg_attr(test, allow(dead_code))]
pub struct OutsideSample {
    pub sample: TeamsSample,
    /// The person's address, a link to a file they shared, and a chat of theirs is `sample.chat`.
    pub address: &'static str,
    pub file: &'static str,
    /// The signed-in user's organisation.
    pub tenant: &'static str,
}

#[cfg_attr(test, allow(dead_code))]
pub fn outside_sample() -> OutsideSample {
    OutsideSample { sample: TeamsSample::of(with_outsiders(), THEIR_GROUP, private()), address: VERA, file: THEIR_FILE, tenant: HOME }
}
