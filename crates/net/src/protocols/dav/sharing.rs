// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A calendar, task list or address book of the account's own shared with people of its CalDAV or
//! CardDAV server: whom it's shared with (the `invite` property), and the `POST` of a `share`
//! giving and taking off, in one of two dialects — Nextcloud's (`http://owncloud.org/ns`, whose
//! people and groups are principals, looked for on the server) and CalendarServer's
//! (`caldav-sharing.txt`, calendarserver.org: people by their address, who then accept). What's
//! sent is what changes alone: someone not named in it keeps what they have.
//!
//! What the server answers is hostile: a listing cut midway is an error, never a shorter list;
//! people past [`MAX_PERMISSIONS`] mark the set cut; a name is one line without bidi marks; a
//! way of naming someone that's too long, or holds a control or bidi character, isn't kept as
//! one (the person is listed as one the server can't name, and left as they are).

use quatrelle_model::job::{
    Level, MAX_PERMISSIONS, MAX_SHAREES, MAX_UNKNOWN_ENTRIES, PERMISSION_ADDRESS_BYTES, PERMISSION_EXTERNAL_BYTES, PERMISSION_NAME_CHARS, Permission,
    PermissionSet, Rights, Role, SHAREE_TEXT_CHARS, ShareReply, Sharees, Terms, Who,
};
use quatrelle_model::mailto::percent_decode_bytes;
use quatrelle_model::pim::plain_name;

use super::answers::whole;
use super::*;
use crate::ews::El;

/// The `share` and `invite` elements of Nextcloud and ownCloud, and of CalendarServer.
const OC: &str = "http://owncloud.org/ns";
const CS: &str = "http://calendarserver.org/ns/";

/// Said of a server without either dialect, of a collection it won't share, and of one that's
/// someone else's.
pub const NO_SHARING: &str = "this server doesn't offer sharing in a way Quatrelle knows";
pub const NOT_SHAREABLE: &str = "the server doesn't let this one be shared";
pub const NOT_THE_OWNER: &str = "this one belongs to someone else: only they can share it";

/// The most principal collections named by a search's answer that are looked at.
const COLLECTIONS_MAX: usize = 8;

/// How the server shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Nextcloud,
    CalendarServer,
}

impl Dialect {
    fn ns(self) -> &'static str {
        match self {
            Dialect::Nextcloud => OC,
            Dialect::CalendarServer => CS,
        }
    }
}

/// A collection's sharing as the server says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sharing {
    pub dialect: Dialect,
    /// The collection's name (`displayname`), told to those it's shared with.
    pub name: String,
    pub set: PermissionSet,
}

/// The properties a multistatus gives of its first resource (those with a 2xx status).
fn found(doc: &El) -> Vec<&El> {
    let ok = |p: &&El| p.text_of("status").is_none_or(|s| s.split_whitespace().nth(1).is_none_or(|c| c.starts_with('2')));
    let first = doc.child("multistatus").and_then(|m| m.child("response"));
    first.into_iter().flat_map(|r| r.children("propstat").filter(ok)).filter_map(|p| p.child("prop")).flat_map(|p| p.kids.iter()).collect()
}

/// A property's address: its `href`, or the text itself.
fn href_of(e: &El) -> &str {
    let inner = e.text_of("href").map(str::trim).filter(|h| !h.is_empty());
    inner.unwrap_or_else(|| e.text.trim())
}

/// A principal's place without what may be written otherwise: percent signs, slashes at its ends,
/// the server before its path.
fn place(href: &str) -> String {
    let path = Url::parse(href).map(|u| u.path).unwrap_or_else(|_| href.to_string());
    String::from_utf8_lossy(&percent_decode_bytes(&path)).trim_matches('/').to_string()
}

/// Whether two ways of naming a principal are one: the same place, or one the end of the other
/// (Nextcloud names an owner `principals/users/ana`, and the same one `/remote.php/dav/principals/users/ana/`).
fn same_principal(a: &str, b: &str) -> bool {
    let (a, b) = (place(a), place(b));
    let ends = |long: &str, short: &str| long.strip_suffix(short).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'));
    !a.is_empty() && !b.is_empty() && (ends(&a, &b) || ends(&b, &a))
}

/// A way of naming someone, kept as it is or not at all.
fn exact(text: &str, max: usize) -> Option<String> {
    let t = text.trim();
    let clean = !t.is_empty() && t.len() <= max && !t.chars().any(|c| c.is_control() || quatrelle_model::pim::teams::is_invisible(c));
    clean.then(|| t.to_string())
}

fn shown_name(text: &str) -> String {
    plain_name(text).chars().take(PERMISSION_NAME_CHARS).collect()
}

fn mailto(href: &str) -> Option<&str> {
    let h = href.trim();
    h.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).and_then(|_| h.get(7..))
}

/// Whom an `href` of the server's names, called `name`.
fn who_of(href: &str, name: &str) -> Option<Who> {
    let name = shown_name(name);
    if let Some(address) = mailto(href) {
        return Some(Who::User { address: exact(address, PERMISSION_ADDRESS_BYTES)?, name, sid: String::new() });
    }
    let href = exact(href, PERMISSION_EXTERNAL_BYTES)?;
    let group = href.contains("principals/groups/") || href.contains("principals/circles/");
    Some(Who::Principal { href, name, address: String::new(), group })
}

/// Whom the `invite` property lists, but for the owner themselves.
fn invited(invite: &El, me: &[&str]) -> (PermissionSet, Terms) {
    let mut set = PermissionSet::default();
    let mut terms = Terms { levels: vec![Level::Editor, Level::Reviewer], ..Default::default() };
    for u in invite.children("user") {
        // Taken off since: listed still by some, with nothing.
        if u.child("invite-deleted").is_some() {
            continue;
        }
        let href = u.text_of("href").unwrap_or("").trim();
        if me.iter().any(|m| same_principal(m, href.strip_prefix("principal:").unwrap_or(href))) {
            continue;
        }
        if set.entries.len() >= MAX_PERMISSIONS {
            set.cut = true;
            break;
        }
        let name = u.text_of("common-name").unwrap_or("");
        let Some(who) = who_of(href, name) else {
            if set.unknown.len() < MAX_UNKNOWN_ENTRIES {
                let said = shown_name(name);
                set.unknown.push(if said.is_empty() { "?".into() } else { said });
            }
            continue;
        };
        let has = |what: &str| u.child("access").is_some_and(|a| a.child(what).is_some());
        let (rights, unreadable) = match (has("read-write"), has("read")) {
            (true, _) => (Level::Editor.rights().unwrap_or_default(), false),
            (false, true) => (Level::Reviewer.rights().unwrap_or_default(), false),
            _ => (Rights { role: Role::Unknown, ..Rights::default() }, true),
        };
        let reply = if u.child("invite-declined").is_some() {
            Some(ShareReply::Declined)
        } else if u.child("invite-invalid").is_some() {
            Some(ShareReply::Invalid)
        } else {
            u.child("invite-noresponse").map(|_| ShareReply::Waiting)
        };
        if let Some(reply) = reply {
            terms.replies.insert(who.key(), reply);
        }
        set.entries.push(Permission { who, rights, said: None, unreadable });
    }
    (set, terms)
}

/// What a `PROPFIND` of one collection says of its sharing, as `dialect` writes it: `None` when
/// the server doesn't know that dialect (its next is asked for), an error for one that isn't the
/// account's own or can't be shared.
pub fn sharing_in(xml: &str, dialect: Dialect, calendar: bool) -> Result<Option<Sharing>> {
    if !whole(xml) {
        return Err(NetError::Protocol("the server's answer was cut midway".into()));
    }
    let doc = crate::ews::parse(xml);
    let props = found(&doc);
    let prop = |name: &str| props.iter().find(|p| p.name == name).copied();
    let me: Vec<&str> = prop("current-user-principal").map(href_of).filter(|h| !h.is_empty()).into_iter().collect();
    let owner = prop("owner").or_else(|| prop("owner-principal")).map(href_of).filter(|h| !h.is_empty());
    let shared_here = prop("resourcetype").is_some_and(|r| r.child("shared").is_some());
    let not_mine = owner.is_some_and(|o| me.first().is_some_and(|m| !same_principal(o, m)));
    if shared_here || not_mine {
        return Err(NetError::No(NOT_THE_OWNER.into()));
    }
    let modes = prop("allowed-sharing-modes");
    let invite = prop("invite");
    if modes.is_some_and(|m| m.child("can-be-shared").is_none()) {
        return Err(NetError::No(NOT_SHAREABLE.into()));
    }
    let empty = El::default();
    let invite = match (invite, dialect) {
        (Some(i), _) => i,
        // Not shared yet, and it says it can be.
        (None, Dialect::CalendarServer) if modes.is_some() => &empty,
        _ => return Ok(None),
    };
    let (mut set, mut terms) = invited(invite, &me);
    terms.find = dialect == Dialect::Nextcloud;
    terms.public = prop("publish-url").is_some_and(|p| !href_of(p).is_empty());
    set.calendar = calendar;
    set.terms = Some(terms);
    Ok(Some(Sharing { dialect, name: prop("displayname").map(|n| shown_name(&n.text)).unwrap_or_default(), set }))
}

/// The people and groups among the principals a search found, but for `me`: each named as
/// `oc:share` takes them, [`MAX_SHAREES`] at most.
pub fn sharees_in(items: &[Item], me: &str) -> Sharees {
    let mut out = Sharees::default();
    let mut seen = std::collections::HashSet::new();
    for i in items {
        let kind = i.props.get("calendar-user-type").map(|k| k.trim().to_ascii_uppercase()).unwrap_or_default();
        if kind == "ROOM" || kind == "RESOURCE" || same_principal(&i.href, me) {
            continue;
        }
        // `/remote.php/dav/principals/users/ana/` is `principal:principals/users/ana`.
        let path = place(&i.href);
        let Some(at) = path.find("principals/") else { continue };
        let Some(id) = path.get(at..).filter(|p| p.split('/').filter(|s| !s.is_empty()).count() >= 3) else { continue };
        let name = i.props.get("displayname").map_or("", String::as_str);
        let Some(Who::Principal { href, name, group, .. }) = who_of(&format!("principal:{id}"), name) else { continue };
        let address = i
            .hrefs
            .get("calendar-user-address-set")
            .and_then(|h| h.iter().find_map(|h| mailto(h)))
            .or_else(|| i.props.get("email-address").map(String::as_str))
            .and_then(|a| exact(a, PERMISSION_ADDRESS_BYTES))
            .unwrap_or_default();
        let who = Who::Principal { href, name, address, group: group || kind == "GROUP" };
        if !seen.insert(who.key()) {
            continue;
        }
        if out.people.len() >= MAX_SHAREES {
            out.more = true;
            break;
        }
        out.people.push(who);
    }
    out
}

/// The body of a `share`: those given a level, and those taken off.
pub fn share_xml(dialect: Dialect, name: &str, given: &[Permission], off: &[Who]) -> Result<String> {
    let href = |who: &Who| match who {
        Who::Principal { href, .. } if !href.is_empty() => Ok(xml_escape(href)),
        Who::User { address, .. } if !address.is_empty() => Ok(xml_escape(&format!("mailto:{address}"))),
        _ => Err(NetError::No("someone in this share can't be named to the server".into())),
    };
    let mut steps = String::new();
    for p in given {
        let access = match p.level(true) {
            Level::Editor => "<s:read-write/>",
            Level::Reviewer if dialect == Dialect::CalendarServer => "<s:read/>",
            // Nextcloud's: reading is what isn't `read-write`.
            Level::Reviewer => "",
            _ => return Err(NetError::No("this server gives reading or editing, nothing else".into())),
        };
        let told = if dialect == Dialect::CalendarServer && !name.is_empty() {
            format!("<s:summary>{}</s:summary>", xml_escape(name))
        } else {
            String::new()
        };
        steps.push_str(&format!("<s:set><d:href>{}</d:href>{told}{access}</s:set>", href(&p.who)?));
    }
    for who in off {
        steps.push_str(&format!("<s:remove><d:href>{}</d:href></s:remove>", href(who)?));
    }
    Ok(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><s:share xmlns:d=\"{DAV}\" xmlns:s=\"{}\">{steps}</s:share>", dialect.ns()))
}

/// The search for `text` among the names and addresses of every principal collection
/// (RFC 3744 §9.4).
fn search_xml(text: &str) -> String {
    let t = xml_escape(text);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:principal-property-search xmlns:d=\"{DAV}\" xmlns:c=\"{CALDAV}\" test=\"anyof\">\
         <d:property-search><d:prop><d:displayname/></d:prop><d:match>{t}</d:match></d:property-search>\
         <d:property-search><d:prop><c:calendar-user-address-set/></d:prop><d:match>{t}</d:match></d:property-search>\
         <d:prop><d:displayname/><c:calendar-user-type/><c:calendar-user-address-set/></d:prop>\
         <d:apply-to-principal-collection-set/></d:principal-property-search>"
    )
}

impl Dav {
    /// Whom the account's own collection at `url` is shared with, as its server lists them now.
    pub fn sharing(&self, url: &str, calendar: bool) -> Result<Sharing> {
        for dialect in [Dialect::Nextcloud, Dialect::CalendarServer] {
            let own = match dialect {
                Dialect::Nextcloud => "<s:invite/><s:owner-principal/>",
                Dialect::CalendarServer => "<s:invite/><p:allowed-sharing-modes/>",
            };
            let body = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"{DAV}\" xmlns:s=\"{}\" xmlns:p=\"{CS}\"><d:prop>\
                 <d:resourcetype/><d:displayname/><d:owner/><d:current-user-principal/>{own}<p:publish-url/></d:prop></d:propfind>",
                dialect.ns()
            );
            let (resp, _) = self.answered("PROPFIND", url, Some("0"), &body, &[])?;
            match resp.status {
                207 => {}
                404 | 410 => return Err(NetError::No("the server doesn't have this one any more".into())),
                403 => return Err(NetError::No(format!("the server refused ({})", forbidden(&resp.body)))),
                s => return Err(NetError::No(format!("the server answered HTTP {s}"))),
            }
            if let Some(said) = sharing_in(&String::from_utf8_lossy(&resp.body), dialect, calendar)? {
                return Ok(said);
            }
        }
        Err(NetError::No(NO_SHARING.into()))
    }

    /// Give `given` their levels and take `off` off, in one request sent once. Whether it did is
    /// for a read again to say: a server leaves out someone it doesn't know without a word.
    pub fn share(&self, url: &str, how: &Sharing, given: &[Permission], off: &[Who]) -> Result<()> {
        if given.is_empty() && off.is_empty() {
            return Ok(());
        }
        let body = share_xml(how.dialect, &how.name, given, off)?;
        let (resp, _) = self.answered("POST", url, None, &body, &[])?;
        match resp.status {
            200..=299 => Ok(()),
            403 => Err(NetError::No(format!("the server refused ({})", forbidden(&resp.body)))),
            s => Err(NetError::No(format!("the server didn't share it (HTTP {s})"))),
        }
    }

    /// The people and groups `text` finds on the server, asked from the collection at `url`.
    pub fn sharees(&self, url: &str, text: &str) -> Result<Sharees> {
        let text: String = plain_name(text).chars().take(SHAREE_TEXT_CHARS).collect();
        if text.is_empty() {
            return Ok(Sharees::default());
        }
        let (items, at) = self.propfind(url, "0", "<d:current-user-principal/>")?;
        let me = items.iter().find_map(|i| i.hrefs.get("current-user-principal").and_then(|h| h.first())).cloned();
        let me = self.absolute(&at, &me.ok_or_else(|| NetError::No("the server doesn't say who its people are".into()))?)?;
        let (items, at) = self.propfind(&me, "0", "<d:principal-collection-set/>")?;
        let origin = Url::parse(&at)?.origin();
        // On the principal's own server alone.
        let first = items
            .iter()
            .flat_map(|i| i.hrefs.get("principal-collection-set").into_iter().flatten())
            .take(COLLECTIONS_MAX)
            .filter_map(|h| self.absolute(&at, h).ok())
            .find(|c| Url::parse(c).is_ok_and(|u| u.origin() == origin));
        let Some(first) = first else { return Err(NetError::No("the server doesn't say who its people are".into())) };
        let (resp, _) = self.answered("REPORT", &first, Some("0"), &search_xml(&text), &[])?;
        if resp.status != 207 {
            return Err(NetError::No(format!("the server can't be searched for people (HTTP {})", resp.status)));
        }
        Ok(sharees_in(&multistatus(&String::from_utf8_lossy(&resp.body)), &me))
    }
}

mod invitations;
pub use invitations::{InvitationState, Invitations, invitation_in, notifications_in, reply_xml};

#[cfg(test)]
mod tests;
