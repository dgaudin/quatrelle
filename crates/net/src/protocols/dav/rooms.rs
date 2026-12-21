// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Meeting rooms and equipment a CalDAV server lists: its principals whose calendar user type is
//! `ROOM` or `RESOURCE` (RFC 6638 §2.4.2), searched for with a `principal-property-search`
//! (RFC 3744 §9.4), as Stalwart answers one; where the search finds none, the principal
//! collections other than the people's, listed whole, as Nextcloud keeps the rooms of its
//! Calendar Resource Management in collections of their own and doesn't search by that type.
//! And a booking turned down as the meeting is stored (SOGo's `409` with its reason), said in the
//! server's words.
//!
//! What a server answers is hostile: the collections are few and on the principal's own server,
//! the rooms capped and each kept only with an address that is one
//! ([`quatrelle_model::scheduling::rooms_kept`]).

use quatrelle_model::scheduling::{MAX_ROOMS, REFUSAL_MAX, Room, room_kept, rooms_kept, short_line};

use super::*;

/// The most principal collections looked at.
const COLLECTIONS_MAX: usize = 8;

/// The search: the principals whose calendar user type is a room's or equipment's, in every
/// principal collection, with their names and addresses.
const SEARCH: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<d:principal-property-search xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" test=\"anyof\">\
<d:property-search><d:prop><c:calendar-user-type/></d:prop><d:match>ROOM</d:match></d:property-search>\
<d:property-search><d:prop><c:calendar-user-type/></d:prop><d:match>RESOURCE</d:match></d:property-search>\
<d:prop><d:displayname/><c:calendar-user-type/><c:calendar-user-address-set/></d:prop>\
<d:apply-to-principal-collection-set/></d:principal-property-search>";

/// What's asked of each principal listed.
const PROPS: &str = "<d:displayname/><c:calendar-user-type/><c:calendar-user-address-set/>";

impl Dav {
    /// The rooms and equipment the server lists, from where the user's calendars are (`home`):
    /// none when it lists none, or names no principal for the user.
    pub fn rooms(&self, home: &str) -> Result<Vec<Room>> {
        let (items, at) = self.propfind(home, "0", "<d:current-user-principal/>")?;
        let Some(principal) = items.iter().find_map(|i| i.hrefs.get("current-user-principal").and_then(|h| h.first())).cloned() else {
            return Ok(Vec::new());
        };
        let principal = self.absolute(&at, &principal)?;
        let (items, at) = self.propfind(&principal, "0", "<d:principal-collection-set/>")?;
        let origin = Url::parse(&at)?.origin();
        // On the principal's own server alone (a server naming another has nothing sent there),
        // each once.
        let mut collections: Vec<String> = Vec::new();
        for h in items.iter().flat_map(|i| i.hrefs.get("principal-collection-set").into_iter().flatten()) {
            if let Ok(c) = self.absolute(&at, h)
                && Url::parse(&c).is_ok_and(|u| u.origin() == origin)
                && !collections.contains(&c)
            {
                collections.push(c);
            }
            if collections.len() >= COLLECTIONS_MAX {
                break;
            }
        }
        let Some(first) = collections.first() else { return Ok(Vec::new()) };
        // A server that can't search, or not by this, answers with an error or finds none.
        let found = match self.request("REPORT", first, Some("0"), SEARCH, &[]) {
            Ok((resp, _)) if resp.status == 207 => rooms_in(&multistatus(&String::from_utf8_lossy(&resp.body))),
            Ok((resp, _)) => {
                log::info!("rooms: the principal search answered HTTP {}", resp.status);
                Vec::new()
            }
            Err(e) => {
                log::info!("rooms: the principal search: {e}");
                Vec::new()
            }
        };
        if !found.is_empty() {
            return Ok(rooms_kept(found));
        }
        // The user's own collection is the people's: never listed (an organisation's people,
        // where the server lets them be).
        let mut found = Vec::new();
        for c in collections.iter().filter(|c| !principal.starts_with(c.as_str())) {
            match self.propfind(c, "1", PROPS) {
                Ok((items, _)) => found.extend(rooms_in(&items)),
                Err(e) => log::info!("rooms: {c}: {e}"),
            }
            if found.len() >= MAX_ROOMS {
                break;
            }
        }
        Ok(rooms_kept(found))
    }
}

/// The rooms and equipment among principals read: each one's `mailto:` address, name and kind;
/// a person, a group or one without an address that is one left out, [`MAX_ROOMS`] at most.
pub fn rooms_in(items: &[Item]) -> Vec<Room> {
    items
        .iter()
        .filter_map(|i| {
            let kind = quatrelle_model::ical::cutype_kept(i.props.get("calendar-user-type").map_or("", String::as_str));
            if !quatrelle_model::ical::is_resource_type(&kind) {
                return None;
            }
            let name = i.props.get("displayname").map_or("", String::as_str);
            i.hrefs.get("calendar-user-address-set")?.iter().find_map(|h| {
                let h = h.trim();
                let email = h.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).and_then(|_| h.get(7..))?;
                room_kept(email, name, "", kind == "RESOURCE")
            })
        })
        .take(MAX_ROOMS)
        .collect()
}

/// A refusal in the server's own words: SOGo's `409` for a meeting with a room booked at its
/// time, `<D:error>{"reject":"Maximum number of simultaneous bookings (1) reached…"}</D:error>`.
/// Its words on one line, [`REFUSAL_MAX`] characters at most; `None` for any other answer.
pub fn refusal_in(status: u16, body: &[u8]) -> Option<String> {
    if status != 409 {
        return None;
    }
    let doc = crate::ews::parse(&String::from_utf8_lossy(body));
    let said: serde_json::Value = serde_json::from_str(doc.find("error")?.text.trim()).ok()?;
    let why = short_line(said.get("reject")?.as_str()?, REFUSAL_MAX);
    (!why.is_empty()).then_some(why)
}

/// The most characters of a condition's name kept.
const CONDITION_MAX: usize = 64;

/// The condition a server names in refusing a request (`<D:error><C:unique-scheduling-object-resource/></D:error>`,
/// RFC 4918 §16): the first element's name in its `error`, its letters, digits and dashes only,
/// [`CONDITION_MAX`] at most; `None` for any other answer.
pub fn precondition_in(body: &[u8]) -> Option<String> {
    let doc = crate::ews::parse(&String::from_utf8_lossy(body));
    let name: String = doc.find("error")?.kids.first()?.name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(CONDITION_MAX).collect();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::fake_dav::{self, PASSWORD, USER};

    fn session(s: &fake_dav::Server) -> Dav {
        let acc = AccountConfig { email: USER.into(), ..Default::default() };
        Dav::new(USER, PASSWORD, Trust::of(&acc, &[&s.base]))
    }

    fn listed(rooms: &[Room]) -> Vec<(&str, &str, bool)> {
        rooms.iter().map(|r| (r.email.as_str(), r.name.as_str(), r.equipment)).collect()
    }

    /// Nextcloud 31's rooms collection, as it lists it (Calendar Resource Management 0.12): the
    /// collection itself, two rooms, their addresses among other hrefs; a person is left out.
    #[test]
    fn nextclouds_rooms_are_read() {
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:cal="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/remote.php/dav/principals/calendar-rooms/</d:href><d:propstat><d:prop><d:displayname/><cal:calendar-user-type/><cal:calendar-user-address-set/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response><d:response><d:href>/remote.php/dav/principals/calendar-rooms/crm-room-harbour/</d:href><d:propstat><d:prop><d:displayname>Harbour room</d:displayname><cal:calendar-user-type>ROOM</cal:calendar-user-type><cal:calendar-user-address-set><d:href>mailto:harbour@example.com</d:href><d:href>/remote.php/dav/principals/calendar-rooms/crm-room-harbour/</d:href></cal:calendar-user-address-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>/remote.php/dav/principals/calendar-rooms/crm-room-loft/</d:href><d:propstat><d:prop><d:displayname>Loft</d:displayname><cal:calendar-user-type>ROOM</cal:calendar-user-type><cal:calendar-user-address-set><d:href>/remote.php/dav/principals/calendar-rooms/crm-room-loft/</d:href><d:href>MAILTO:Loft@Example.com</d:href></cal:calendar-user-address-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response><d:response><d:href>/remote.php/dav/principals/users/ann/</d:href><d:propstat><d:prop><d:displayname>Ann</d:displayname><cal:calendar-user-type>INDIVIDUAL</cal:calendar-user-type><cal:calendar-user-address-set><d:href>mailto:ann@example.com</d:href></cal:calendar-user-address-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let rooms = rooms_in(&multistatus(xml));
        assert_eq!(listed(&rooms), [("harbour@example.com", "Harbour room", false), ("loft@example.com", "Loft", false)]);
    }

    /// Stalwart's answer to the search: a room and equipment, one with no address that is one.
    #[test]
    fn stalwarts_search_is_read() {
        let xml = r#"<D:multistatus xmlns:D="DAV:" xmlns:A="urn:ietf:params:xml:ns:caldav"><D:response><D:href>/dav/pal/boardroom/</D:href><D:propstat><D:prop><D:displayname>Boardroom</D:displayname><A:calendar-user-type>room</A:calendar-user-type><A:calendar-user-address-set><D:href>mailto:boardroom@example.org</D:href></A:calendar-user-address-set></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response><D:response><D:href>/dav/pal/beamer/</D:href><D:propstat><D:prop><D:displayname>Beamer</D:displayname><A:calendar-user-type>RESOURCE</A:calendar-user-type><A:calendar-user-address-set><D:href>mailto:beamer@example.org</D:href></A:calendar-user-address-set></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response><D:response><D:href>/dav/pal/odd/</D:href><D:propstat><D:prop><D:displayname>Odd</D:displayname><A:calendar-user-type>ROOM</A:calendar-user-type><A:calendar-user-address-set><D:href>mailto:not an address</D:href></A:calendar-user-address-set></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(listed(&rooms_in(&multistatus(xml))), [("boardroom@example.org", "Boardroom", false), ("beamer@example.org", "Beamer", true)]);
    }

    /// A hostile listing: rooms by the ten thousand with names of 100 000 characters on several
    /// lines: capped, each name short and on one line.
    #[test]
    fn a_hostile_listing_is_kept_small() {
        let name = "Room\nA ".repeat(20_000);
        let one = |n: usize| {
            format!(
                "<d:response><d:href>/p/r{n}/</d:href><d:propstat><d:prop><d:displayname>{name}</d:displayname><c:calendar-user-type>ROOM</c:calendar-user-type><c:calendar-user-address-set><d:href>mailto:r{n}@example.org</d:href></c:calendar-user-address-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
            )
        };
        let xml = format!(
            "<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">{}</d:multistatus>",
            (0..3000).map(one).collect::<String>()
        );
        let rooms = rooms_kept(rooms_in(&multistatus(&xml)));
        assert_eq!(rooms.len(), MAX_ROOMS);
        assert!(rooms.iter().all(|r| r.name.chars().count() <= quatrelle_model::scheduling::ROOM_NAME_MAX && !r.name.contains('\n')));
    }

    /// The search, where the server answers one (Stalwart); where it doesn't (Nextcloud), the
    /// collections other than the people's, listed: the same rooms either way, the people never
    /// listed.
    #[test]
    fn rooms_are_found_by_search_or_by_their_collection() {
        for searchable in [true, false] {
            let s = fake_dav::serve();
            s.data.lock().unwrap().rooms_searchable = searchable;
            let rooms = session(&s).rooms(&format!("{}/dav/cal/", s.base)).unwrap();
            assert_eq!(
                listed(&rooms),
                [("harbour@example.com", "Harbour room", false), ("beamer@example.com", "Beamer", true)],
                "search: {searchable}"
            );
            let log = s.data.lock().unwrap().log.clone();
            assert!(!log.iter().any(|l| l == "PROPFIND /dav/principals/"), "the people's collection isn't listed: {log:?}");
            assert_eq!(log.iter().any(|l| l == "PROPFIND /dav/principals/rooms/"), !searchable, "{log:?}");
        }
    }

    /// SOGo 5.12's refusal of a meeting with a room booked at its time: its words; any other
    /// answer, none.
    #[test]
    fn sogos_refusal_is_said_in_its_words() {
        let body = br#"<?xml version="1.0" encoding="utf-8"?>
<D:error xmlns:D="DAV:">{&quot;reject&quot;:&quot;Maximum number of simultaneous bookings (1) reached for resource \&quot;Harbour room harbour@example.com\&quot;.\nThe conflicting event is \&quot;Planning\&quot;.&quot;}</D:error>"#;
        assert_eq!(
            refusal_in(409, body).as_deref(),
            Some(
                "Maximum number of simultaneous bookings (1) reached for resource \"Harbour room harbour@example.com\". The conflicting event is \"Planning\"."
            )
        );
        assert_eq!(refusal_in(412, body), None);
        let long = format!("<error>{{\"reject\":\"{}\"}}</error>", "x".repeat(10_000));
        assert!(refusal_in(409, long.as_bytes()).is_some_and(|w| w.chars().count() == REFUSAL_MAX));
        for junk in [&b""[..], b"<error>not json</error>", b"<error>{\"reject\":\"  \"}</error>", b"<error>{\"reject\":5}</error>", b"\xff\xfe<"] {
            assert_eq!(refusal_in(409, junk), None);
        }
    }
}
