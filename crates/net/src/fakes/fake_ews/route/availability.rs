// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's free/busy (`GetUserAvailability`), and its rooms (`GetRoomLists`,
//! `GetRooms`).

use super::*;

impl Data {
    /// The room lists and the rooms of one (`GetRoomLists`, `GetRooms`); `None` for any other
    /// operation.
    pub(super) fn rooms_route(&self, op: &El) -> Option<(String, Vec<String>)> {
        if self.grommunio.rooms_by_domain && !self.rooms_refused {
            return self.rooms_by_domain(op);
        }
        match op.name.as_str() {
            "GetRoomLists" => {
                if self.rooms_refused {
                    let refused = "<m:ResponseCode>ErrorInvalidOperation</m:ResponseCode><m:MessageText>not on this server</m:MessageText>";
                    return Some(("GetRoomListsResponse".into(), vec![refused.into()]));
                }
                let list: String = self
                    .room_lists
                    .iter()
                    .map(|(name, email)| {
                        format!(
                            "<t:Address><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType>\
                         <t:MailboxType>PublicDL</t:MailboxType></t:Address>",
                            esc(name),
                            esc(email)
                        )
                    })
                    .collect();
                Some(("GetRoomListsResponse".into(), vec![format!("<m:ResponseCode>NoError</m:ResponseCode><m:RoomLists>{list}</m:RoomLists>")]))
            }
            "GetRooms" => {
                let wanted = op.find("EmailAddress").map(|e| e.text.trim().to_ascii_lowercase()).unwrap_or_default();
                if !self.room_lists.iter().any(|(_, e)| e.eq_ignore_ascii_case(&wanted)) {
                    let refused = "<m:ResponseCode>ErrorNameResolutionNoMailbox</m:ResponseCode><m:MessageText>no such room list</m:MessageText>";
                    return Some(("GetRoomsResponse".into(), vec![refused.into()]));
                }
                let rooms: String = self
                    .rooms
                    .iter()
                    .filter(|(_, _, list)| list.eq_ignore_ascii_case(&wanted))
                    .map(|(name, email, _)| {
                        format!(
                            "<t:Room><t:Id><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType>\
                         <t:MailboxType>Mailbox</t:MailboxType></t:Id></t:Room>",
                            esc(name),
                            esc(email)
                        )
                    })
                    .collect();
                Some(("GetRoomsResponse".into(), vec![format!("<m:ResponseCode>NoError</m:ResponseCode><m:Rooms>{rooms}</m:Rooms>")]))
            }
            _ => None,
        }
    }

    /// The room lists and rooms as grommunio makes them up: a list per domain with rooms,
    /// `rooms@<domain>` named after the domain, no `RoomLists` at all where there are none; the
    /// rooms of the domain of the list asked about, their addresses as written.
    fn rooms_by_domain(&self, op: &El) -> Option<(String, Vec<String>)> {
        let domain = |email: &str| email.rsplit_once('@').map(|(_, d)| d.to_ascii_lowercase()).unwrap_or_default();
        let mut domains: Vec<String> = Vec::new();
        for (_, email, _) in &self.rooms {
            let d = domain(email);
            if !d.is_empty() && !domains.contains(&d) {
                domains.push(d);
            }
        }
        let ok = "<m:ResponseCode>NoError</m:ResponseCode>";
        match op.name.as_str() {
            "GetRoomLists" => {
                let list: String = domains
                    .iter()
                    .map(|d| {
                        format!(
                            "<t:Address><t:Name>{}</t:Name><t:EmailAddress>rooms@{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType>\
                             <t:MailboxType>PublicDL</t:MailboxType></t:Address>",
                            esc(d),
                            esc(d)
                        )
                    })
                    .collect();
                let body = if list.is_empty() { ok.to_string() } else { format!("{ok}<m:RoomLists>{list}</m:RoomLists>") };
                Some(("GetRoomListsResponse".into(), vec![body]))
            }
            "GetRooms" => {
                let wanted = op.find("EmailAddress").map(|e| domain(e.text.trim())).unwrap_or_default();
                let rooms: String = self
                    .rooms
                    .iter()
                    .filter(|(_, email, _)| domain(email) == wanted)
                    .map(|(name, email, _)| {
                        format!(
                            "<t:Room><t:Id><t:Name>{}</t:Name><t:EmailAddress>{}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType>\
                             <t:MailboxType>Mailbox</t:MailboxType></t:Id></t:Room>",
                            esc(name),
                            esc(email)
                        )
                    })
                    .collect();
                let body = if rooms.is_empty() { ok.to_string() } else { format!("{ok}<m:Rooms>{rooms}</m:Rooms>") };
                Some(("GetRoomsResponse".into(), vec![body]))
            }
            _ => None,
        }
    }

    /// A `GetUserAvailability` answer: as Exchange checks the request (the schema's order, a
    /// time zone, a window of a day or more), then each mailbox's calendar between the dates —
    /// its own calendar items, another's folder here, and the busy stretches given — or its
    /// refusal.
    pub(super) fn availability(&mut self, op: &El) -> String {
        let names: Vec<&str> = op.kids.iter().map(|k| k.name.as_str()).collect();
        if names != ["TimeZone", "MailboxDataArray", "FreeBusyViewOptions"] {
            return "<m:ResponseCode>ErrorSchemaValidation</m:ResponseCode><m:MessageText>The request failed schema validation</m:MessageText>"
                .into();
        }
        let window = op.find("TimeWindow");
        let (start, end) = (
            window.and_then(|w| w.text_of("StartTime")).unwrap_or("").trim().to_string(),
            window.and_then(|w| w.text_of("EndTime")).unwrap_or("").trim().to_string(),
        );
        let (Some(from), Some(to)) = (quatrelle_jmap::utc_date(&start), quatrelle_jmap::utc_date(&end)) else {
            return "<m:ResponseCode>ErrorInvalidTimeInterval</m:ResponseCode><m:MessageText>The time window is invalid</m:MessageText>".into();
        };
        if to - from < 86_400 || to - from > 62 * 86_400 || start.ends_with('Z') {
            return "<m:ResponseCode>ErrorInvalidTimeInterval</m:ResponseCode><m:MessageText>The time window must be a day to two months</m:MessageText>".into();
        }
        let emails: Vec<String> = op
            .find("MailboxDataArray")
            .map(|a| a.children("MailboxData").filter_map(|m| m.find("Address").map(|x| x.text.trim().to_ascii_lowercase())).collect())
            .unwrap_or_default();
        self.availability_asked.push((emails.clone(), start, end));
        let own_calendar = self.folders.iter().find(|f| f.known.as_deref() == Some("calendar") && f.owner.is_empty()).map(|f| f.id.clone());
        let mut out = String::new();
        for email in &emails {
            if self.no_freebusy.iter().any(|e| e.eq_ignore_ascii_case(email)) {
                out.push_str(
                    "<m:FreeBusyResponse><m:ResponseMessage ResponseClass=\"Error\"><m:MessageText>No free/busy access</m:MessageText>\
                     <m:ResponseCode>ErrorNoFreeBusyAccess</m:ResponseCode></m:ResponseMessage></m:FreeBusyResponse>",
                );
                continue;
            }
            let folder = if email == "riley@contoso.example" { own_calendar.clone() } else { Some(format!("mailbox:{email}")) };
            let mut events: Vec<(String, String, String, String)> = self
                .pim
                .iter()
                .filter(|(_, f, el)| Some(f) == folder.as_ref() && el.name == "CalendarItem")
                .filter_map(|(_, _, el)| {
                    Some((
                        el.text_of("Start")?.trim().trim_end_matches('Z').to_string(),
                        el.text_of("End")?.trim().trim_end_matches('Z').to_string(),
                        el.text_of("LegacyFreeBusyStatus").unwrap_or("Busy").trim().to_string(),
                        el.text_of("Subject").unwrap_or("").to_string(),
                    ))
                })
                .collect();
            events.extend(
                self.taken.iter().filter(|(e, ..)| e.eq_ignore_ascii_case(email)).map(|(_, s, e, k, subject)| {
                    (s.trim_end_matches('Z').to_string(), e.trim_end_matches('Z').to_string(), k.clone(), subject.clone())
                }),
            );
            let items: String = events
                .iter()
                .filter(|(s, e, _, _)| quatrelle_jmap::utc_date(e).is_some_and(|e| e > from) && quatrelle_jmap::utc_date(s).is_some_and(|s| s < to))
                .map(|(s, e, kind, subject)| {
                    format!(
                        "<t:CalendarEvent><t:StartTime>{s}</t:StartTime><t:EndTime>{e}</t:EndTime><t:BusyType>{kind}</t:BusyType>\
                         <t:CalendarEventDetails><t:Subject>{}</t:Subject><t:IsMeeting>true</t:IsMeeting></t:CalendarEventDetails></t:CalendarEvent>",
                        esc(subject)
                    )
                })
                .collect();
            let hours = self.work_time.working_hours_of(email);
            out.push_str(&format!(
                "<m:FreeBusyResponse><m:ResponseMessage ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode></m:ResponseMessage>\
                 <m:FreeBusyView><t:FreeBusyViewType>Detailed</t:FreeBusyViewType><t:CalendarEventArray>{items}</t:CalendarEventArray>{hours}</m:FreeBusyView>\
                 </m:FreeBusyResponse>"
            ));
        }
        format!("<m:FreeBusyResponseArray>{out}</m:FreeBusyResponseArray>")
    }
}
