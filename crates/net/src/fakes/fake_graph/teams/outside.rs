// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Graph server's people of other organisations ([`FakeOutside`]), and what is allowed with
//! them:
//!
//! * a conversation begun with one ([`FakeTeams::outsider_named`], for `POST /chats`): named by `tenantId`,
//!   an address with its domain or an object id with its organisation's GUID; the bound name
//!   percent-decoded, then its doubled apostrophes undone;
//! * a chat read by `GET /chats/{id}` with its members on `$expand`, and the members another
//!   organisation keeps to itself;
//! * a file shared with an address the directory doesn't know (who becomes a guest), `createLink` for
//!   people, the user's own file by its name, a shared file's description and its content;
//! * their presence.
//!
//! Every other request goes on to the fake's other routes. What Microsoft doesn't say is a switch, false
//! being the kinder answer: [`FakeOutside::least_kind`] turns on what people say of the real one, and a
//! test of code that goes by `assumed` (in the model) turns the one it goes by both ways.

use super::*;
use crate::fakes::TeamsSample;

/// Someone of another organisation: `user.mail` is their address, `user.upn` the one they sign in with.
#[derive(Clone, Debug, Default)]
pub(crate) struct FakeOutsider {
    pub(crate) user: FakeUser,
    /// Their organisation: its GUID, and its domain.
    pub(crate) tenant: String,
    pub(crate) domain: String,
    /// Their organisation and the user's don't let each other's people talk.
    pub(crate) closed: bool,
    /// A personal account: read without an address nor an organisation, and never one a conversation is
    /// begun with.
    pub(crate) personal: bool,
}

/// The people of other organisations, and what is allowed with them.
#[derive(Clone, Debug, Default)]
pub(crate) struct FakeOutside {
    pub(crate) people: Vec<FakeOutsider>,
    /// A conversation with any of them is refused with 403.
    pub(crate) blocked: bool,
    /// An address bound with its `@` percent-encoded is refused with 400.
    pub(crate) plain_at_only: bool,
    /// An address goes with its organisation's GUID only: with its domain, 400.
    pub(crate) by_id_only: bool,
    /// A group can't be begun with one of them: 400.
    pub(crate) no_groups: bool,
    /// Sharing with an address the directory doesn't know is refused: 400, `sharingFailed` inside, for
    /// everyone the request names. [`FakeTeams::invite_elsewhere`] makes them known.
    pub(crate) no_new_guest: bool,
    /// `createLink` is refused with 403.
    pub(crate) no_links: bool,
    /// The files that aren't on the user's own drive: their descriptions and contents are refused with 403.
    pub(crate) no_shares: bool,
    /// The members of a chat another organisation made aren't given at `/members`: 403.
    pub(crate) no_members: bool,
    /// `/members` says this many only of the members of a chat another organisation made, and nothing of the
    /// others.
    pub(crate) members_most: Option<usize>,
    /// A member without a user id has no membership id either.
    pub(crate) bare_members: bool,
    /// Nor with the chat itself (`$expand=members`): 403. Nor those of a chat in `forbid_members`.
    pub(crate) no_expand: bool,
    /// The chat itself says this many of them only, and where the rest is.
    pub(crate) expand_most: Option<usize>,
    /// Asking for the presence of one of them fails the whole request: 400.
    pub(crate) no_presence: bool,
    /// A meeting whose lobby or presenters are chosen is refused with 403; its title and times aren't.
    pub(crate) no_access: bool,
    /// Who comes in directly and who presents in a meeting that doesn't say: the organisation's policy,
    /// in Graph's words (`organization` and `everyone` when `None`).
    pub(crate) lobby: Option<String>,
    pub(crate) presenters: Option<String>,
    /// The error code of the refusals above, in place of Graph's.
    pub(crate) code: Option<String>,
    /// The meeting of a chat (`onlineMeetingInfo.joinWebUrl`), by the chat's id.
    pub(crate) meetings: HashMap<String, String>,
    /// The names bound with an organisation in the conversations asked for, as they came.
    pub(crate) bound: Vec<String>,
    /// The `createLink` bodies received.
    pub(crate) links: Vec<Value>,
    /// The link each search of a meeting by its link asked for, decoded.
    pub(crate) looked_for: Vec<String>,
}

impl FakeOutside {
    /// Graph as people say it answers, each point unconfirmed: nobody new can be given a file, no file of
    /// another organisation's is had, the members of its chats aren't at `/members`, and one of its people
    /// fails everyone's presence.
    pub(crate) fn least_kind(self) -> FakeOutside {
        FakeOutside { no_new_guest: true, no_shares: true, no_members: true, no_presence: true, ..self }
    }

    pub(super) fn tenant_of(&self, id: &str) -> Option<&str> {
        self.of(id).map(|p| p.tenant.as_str())
    }

    /// Someone, by their object id.
    pub(super) fn of(&self, id: &str) -> Option<&FakeOutsider> {
        self.people.iter().find(|p| p.user.id == id)
    }

    pub(super) fn refused(&self, status: u16, code: &str) -> Reply {
        Reply::error(status, self.code.as_deref().unwrap_or(code), "Refused for vera@fabrikam.example, as the test asked.")
    }
}

impl FakeTeams {
    /// The routes of this module: `None` for the others, and for a share or a presence that has nothing to
    /// do with another organisation.
    pub(super) fn outside_route(&mut self, name: &str, p: &[&str], q: &HashMap<String, String>, input: &Value) -> Option<Reply> {
        let not_found = || Reply::error(404, "itemNotFound", "Not found.");
        let email = || input.pointer("/recipients/0/email").and_then(Value::as_str).unwrap_or_default().to_string();
        let chat = || self.chats.iter().find(|c| Some(&c.id.as_str()) == p.get(1));
        Some(match name {
            "chat" => {
                let Some(c) = chat() else { return Some(not_found()) };
                let expand = q.get("$expand").is_some_and(|e| e == "members");
                if expand && self.outside.no_expand && (self.made_elsewhere(c) || self.forbid_members.contains(&c.id)) {
                    return Some(self.outside.refused(403, "Forbidden"));
                }
                let mut v = self.chat_json(c, false);
                if expand {
                    let mut members = self.members_json(c);
                    if let Some(most) = self.outside.expand_most.filter(|most| *most < members.len()) {
                        members.truncate(most);
                        v["members@odata.nextLink"] = json!(format!("https://graph.example/chats/{}/members?$skiptoken=x", c.id));
                    }
                    v["members"] = Value::Array(members);
                }
                Reply::json(200, &v)
            }
            "members" if self.outside.no_members && chat().is_some_and(|c| self.made_elsewhere(c)) => self.outside.refused(403, "Forbidden"),
            "members" if self.outside.members_most.is_some() && chat().is_some_and(|c| self.made_elsewhere(c)) => {
                let members = chat().map(|c| self.members_json(c)).unwrap_or_default();
                let some: Vec<Value> = members.into_iter().take(self.outside.members_most.unwrap_or_default()).collect();
                Reply::json(200, &json!({ "value": some }))
            }
            "presence" if self.outside.no_presence => {
                let ids = input.get("ids").and_then(Value::as_array).into_iter().flatten();
                ids.filter_map(Value::as_str).find(|id| self.outside.of(id).is_some())?;
                self.outside.refused(400, "BadRequest")
            }
            "invite" => return self.outside_invite(input),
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
            "sharedItem" | "shares" | "thumbnail" if self.outside.no_shares && !p.get(1).is_some_and(|id| self.on_own_drive(id)) => {
                self.outside.refused(403, "accessDenied")
            }
            "sharedItem" => match p.get(1).and_then(|id| self.shared_bytes(id)) {
                Some(b) => Reply::json(200, &json!({"id": "01THEIRS", "size": b.len(), "file": {"mimeType": "text/plain"}})),
                None => not_found(),
            },
            _ => return None,
        })
    }

    /// Whether another organisation made the chat.
    fn made_elsewhere(&self, c: &FakeChat) -> bool {
        c.tenant.as_deref().is_some_and(|t| t != self.tenant)
    }

    /// Whether a shared file (its `u!` id) is on the user's own drive.
    fn on_own_drive(&self, id: &str) -> bool {
        let host = |u: &str| crate::http::Url::parse(u).ok().map(|u| u.host.to_ascii_lowercase());
        let own = self.drive.as_deref().and_then(host);
        own.is_some() && share_url(id).as_deref().and_then(host) == own
    }

    /// A share with people outside. Named by an object id, one isn't known here (400). By their address:
    /// refused with [`FakeOutside::no_new_guest`] when the directory hasn't got them, for everyone the
    /// request names; else they become a guest. The rest (`None`) is the drive's.
    fn outside_invite(&mut self, input: &Value) -> Option<Reply> {
        let named = |key: &str| -> Vec<String> {
            let all = input.get("recipients").and_then(Value::as_array).into_iter().flatten();
            all.filter_map(|r| r.get(key).and_then(Value::as_str)).map(str::to_string).collect()
        };
        if named("objectId").iter().any(|id| self.outside.of(id).is_some()) {
            return Some(self.outside.refused(400, "invalidRequest"));
        }
        let emails = named("email");
        let new: Vec<String> = emails.into_iter().filter(|a| self.outsider_at(a).is_some() && !self.directory.iter().any(|u| u.mail == *a)).collect();
        if let Some(who) = new.first().filter(|_| self.outside.no_new_guest) {
            let inner = json!({"code": self.outside.code.as_deref().unwrap_or("sharingFailed")});
            return Some(Reply::json(400, &json!({"error": {"code": "invalidRequest", "message": who, "innerError": inner}})));
        }
        if !self.drive_files.forbid_share {
            new.iter().for_each(|a| self.invite_elsewhere(a));
        }
        None
    }

    fn outsider_at(&self, address: &str) -> Option<&FakeOutsider> {
        self.outside.people.iter().find(|o| !o.personal && o.user.mail.eq_ignore_ascii_case(address))
    }

    /// Something shared with `address` on OneDrive's own page: they are a guest of the directory from then
    /// on, under an id of its own, and Graph shares with them.
    pub(crate) fn invite_elsewhere(&mut self, address: &str) {
        let Some(user) = self.outsider_at(address).map(|o| o.user.clone()) else { return };
        let guest = FakeUser { id: user.id.replacen("00000000", "0000000a", 1), ..user };
        if !self.guests.contains(&guest.id) {
            self.guests.push(guest.id.clone());
            self.directory.push(guest);
        }
    }

    /// `address` writes to the user: `html`, sent at `at`, in the one-to-one chat there is with them, or in
    /// one their organisation makes. The chat's id.
    pub(crate) fn writes_from_outside(&mut self, address: &str, html: &str, at: &str) -> String {
        let Some(o) = self.outsider_at(address).cloned() else { return String::new() };
        let there = self.chats.iter().position(|c| c.kind == "oneOnOne" && c.members.iter().any(|m| m.id == o.user.id));
        let i = there.unwrap_or_else(|| {
            let id = format!("19:{}_{}@unq.gbl.spaces", o.user.id, self.me.id);
            let chat = FakeChat::new(&id, "oneOnOne", None, vec![self.me.clone(), o.user.clone()]);
            self.chats.push(FakeChat { tenant: Some(o.tenant.clone()), updated: Some(at.to_string()), ..chat });
            self.chats.len() - 1
        });
        let Some(chat) = self.chats.get_mut(i) else { return String::new() };
        let id = ms_of(at).unwrap_or_default().to_string();
        chat.messages.push(FakeMessage::new(&id, Some(&o.user.id), at, html));
        chat.id.clone()
    }

    /// The person of another organisation a member of a conversation to begin names (`tenantId`, and the
    /// name bound); else why not. All that concerns the person is one 403, whatever it is: a stranger to
    /// Graph, one whose organisation is closed, one that has no Teams.
    pub(super) fn outsider_named(&mut self, member: &Value, group: bool, base: &str) -> Result<FakeUser, Reply> {
        let bad = |why: &str| Reply::error(400, "BadRequest", why);
        let bound =
            member["user@odata.bind"].as_str().and_then(|b| b.strip_prefix(&format!("{base}/users('"))?.strip_suffix("')")).unwrap_or_default();
        self.outside.bound.push(bound.to_string());
        if self.outside.plain_at_only && bound.contains("%40") {
            return Err(bad("The user isn't one."));
        }
        if group && self.outside.no_groups {
            return Err(bad("A group can't be begun with someone outside."));
        }
        // A quote alone would end the name.
        let decoded = quatrelle_model::mailto::percent_decode(bound);
        if decoded.replace("''", "").contains('\'') || member["roles"] != json!(["owner"]) {
            return Err(bad("The member isn't bound as Graph documents."));
        }
        let (who, tenant) = (decoded.replace("''", "'"), member["tenantId"].as_str().unwrap_or_default());
        if self.outside.by_id_only && !quatrelle_model::pim::teams::is_object_id(tenant) {
            return Err(bad("tenantId isn't an organisation's id."));
        }
        let of = |o: &&FakeOutsider| {
            (o.user.upn.eq_ignore_ascii_case(&who) && (o.domain == tenant || o.tenant == tenant)) || (o.user.id == who && o.tenant == tenant)
        };
        let found = self.outside.people.iter().filter(|o| !o.closed && !o.personal && !self.outside.blocked).find(of);
        found.map(|o| o.user.clone()).ok_or_else(|| self.outside.refused(403, "Forbidden"))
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
    t.outside.people = vec![FakeOutsider { user: vera, tenant: AWAY.into(), domain: "fabrikam.example".into(), ..FakeOutsider::default() }];
    t.outside.meetings.insert(THEIR_GROUP.into(), "https://teams.microsoft.com/l/meetup-join/marzipan".into());
    t
}

/// More people outside, for what is done with a client: someone never met who can be written to (his address
/// is all that is known of him), someone whose organisation is closed, a help desk nobody asked for (its
/// organisation has no domain of its own), and a colleague.
pub(crate) const OTTO_ID: &str = "00000000-0000-4000-8000-0000000000f2";
pub(crate) const OTTO: &str = "otto@quillworks.example";
pub(crate) const QUILL: &str = "00000000-0000-4000-8000-00000000fa02";
pub(crate) const NINA: &str = "nina@closed.example";
pub(crate) const DESK_ID: &str = "00000000-0000-4000-8000-0000000000f4";
pub(crate) const DESK: &str = "support@quillhelp.onmicrosoft.com";
pub(crate) const ZOE_ID: &str = "00000000-0000-4000-8000-0000000000e2";

/// [`with_outsiders`], and the people of the list above; [`ZOE_ID`] in the directory, with a chat of hers and
/// the user's. Everything is allowed but what [`NINA`]'s organisation closes: a test says what isn't.
pub(crate) fn with_clients() -> FakeTeams {
    let mut t = with_outsiders();
    let person = |id: &str, name: &str, address: &str, tenant: &str| FakeOutsider {
        user: FakeUser { id: id.into(), display_name: name.into(), mail: address.into(), upn: address.into() },
        tenant: tenant.into(),
        domain: address.split('@').nth(1).unwrap_or_default().into(),
        ..FakeOutsider::default()
    };
    let nina = person("00000000-0000-4000-8000-0000000000f3", "Nina Exemple", NINA, "00000000-0000-4000-8000-00000000fa03");
    t.outside.people.extend([
        person(OTTO_ID, "Otto Quill", OTTO, QUILL),
        FakeOutsider { closed: true, ..nina },
        person(DESK_ID, "Support informatique", DESK, "00000000-0000-4000-8000-00000000fa04"),
    ]);
    let zoe = FakeUser::new(ZOE_ID, "Zoe Exemple");
    t.directory.push(zoe.clone());
    t.chats.push(FakeChat::new("19:zoe-and-me@unq.gbl.spaces", "oneOnOne", None, vec![t.me.clone(), zoe]));
    t
}

/// A file of the user's OneDrive, `01OFFER`.
pub(crate) fn own_file(name: &str) -> drive::FakeItem {
    let etag = "\"{5B8C7D0E-00FF-4000-8000-0000000000FF},1\"";
    drive::FakeItem { id: "01OFFER".into(), name: name.into(), bytes: b"offer".to_vec(), etag: etag.into() }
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
