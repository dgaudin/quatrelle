// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Delegates as a server answers them, hostile or not, and as they're written.

use super::*;
use crate::ews::parse;

fn answer(messages: &str, after: &str) -> El {
    parse(&format!(
        "<s:Envelope><s:Body><m:GetDelegateResponse ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode>\
         <m:ResponseMessages>{messages}</m:ResponseMessages>{after}</m:GetDelegateResponse></s:Body></s:Envelope>"
    ))
}

fn user(inner: &str) -> String {
    format!(
        "<m:DelegateUserResponseMessageType ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode><m:DelegateUser>{inner}</m:DelegateUser>\
         </m:DelegateUserResponseMessageType>"
    )
}

fn refused(code: &str) -> String {
    format!("<m:DelegateUserResponseMessageType ResponseClass=\"Error\"><m:ResponseCode>{code}</m:ResponseCode></m:DelegateUserResponseMessageType>")
}

/// As Microsoft's page of `GetDelegate` shows it: two levels only are given, the others are none.
#[test]
fn a_mailboxs_delegates_read_as_exchange_gives_them() {
    let one = user(
        "<t:UserId><t:SID>S-1-5-21-1333220396-2200287332-232816053-1116</t:SID><t:PrimarySmtpAddress>User1@contoso.example</t:PrimarySmtpAddress>\
         <t:DisplayName>User1</t:DisplayName></t:UserId><t:DelegatePermissions><t:CalendarFolderPermissionLevel>Author</t:CalendarFolderPermissionLevel>\
         <t:ContactsFolderPermissionLevel>Reviewer</t:ContactsFolderPermissionLevel></t:DelegatePermissions>\
         <t:ReceiveCopiesOfMeetingMessages>false</t:ReceiveCopiesOfMeetingMessages><t:ViewPrivateItems>true</t:ViewPrivateItems>",
    );
    let read = delegates_of(&answer(&one, "<m:DeliverMeetingRequests>DelegatesAndMe</m:DeliverMeetingRequests>")).unwrap();
    let [d] = read.people.as_slice() else { panic!("{read:?}") };
    assert_eq!((d.address.as_str(), d.name.as_str()), ("User1@contoso.example", "User1"), "the address as the server wrote it");
    assert!(d.sid.ends_with("-1116") && d.private && !d.copies);
    assert_eq!(d.levels, DelegateLevels { calendar: DelegateLevel::Author, contacts: DelegateLevel::Reviewer, ..Default::default() });
    assert_eq!(read.delivery, Some(MeetingDelivery::DelegatesAndMe));
    assert_eq!((read.unread, read.cut, read.unset), (0, false, false));
}

#[test]
fn a_mailbox_without_delegates_has_none_and_a_refusal_is_one() {
    let none = parse(
        "<s:Envelope><s:Body><m:GetDelegateResponse ResponseClass=\"Success\"><m:ResponseCode>NoError</m:ResponseCode></m:GetDelegateResponse></s:Body></s:Envelope>",
    );
    assert_eq!(delegates_of(&none).unwrap(), Delegates::default());
    // Microsoft's word for a mailbox that never had any: none, and said so.
    let unset = delegates_of(&answer(&refused("ErrorDelegateMissingConfiguration"), "")).unwrap();
    assert!(unset.unset && unset.people.is_empty() && unset.unread == 0);
    let whole = parse(
        "<s:Envelope><s:Body><m:GetDelegateResponse ResponseClass=\"Error\"><m:ResponseCode>ErrorDelegateMissingConfiguration</m:ResponseCode></m:GetDelegateResponse></s:Body></s:Envelope>",
    );
    assert!(delegates_of(&whole).unwrap().unset, "said of the whole answer");
    assert!(delegates_of(&answer(&refused("ErrorAccessDenied"), "")).is_err());
    let whole = parse(
        "<s:Envelope><s:Body><m:GetDelegateResponse ResponseClass=\"Error\"><m:ResponseCode>ErrorAccessDenied</m:ResponseCode></m:GetDelegateResponse></s:Body></s:Envelope>",
    );
    assert!(delegates_of(&whole).is_err());
    assert!(delegates_of(&parse("<s:Envelope><s:Body/></s:Envelope>")).is_err(), "an empty answer is no list");
    // One the server can't tell about beside one it can: counted.
    let some =
        delegates_of(&answer(&format!("{}{}", refused("ErrorDelegateNoUser"), user("<t:UserId><t:SID>S-1-5-7</t:SID></t:UserId>")), "")).unwrap();
    assert_eq!((some.people.len(), some.unread), (1, 1));
}

/// Two hundred delegates, a name on several lines that turns its reading round, an address that
/// isn't one, a level and a destination nobody knows, a SID that's a page.
#[test]
fn a_hostile_answer_stays_within_bounds_and_says_no_less_than_it_is() {
    let many: String = (0..200).map(|i| user(&format!("<t:UserId><t:PrimarySmtpAddress>d{i}@x.example</t:PrimarySmtpAddress></t:UserId>"))).collect();
    let read = delegates_of(&answer(&many, "")).unwrap();
    assert!(read.cut && read.people.len() == MAX_DELEGATES && read.unwritable().is_some());
    let odd = user(&format!(
        "<t:UserId><t:SID>S-1-5-21\"/&gt;{}</t:SID><t:PrimarySmtpAddress>ev\u{202E}il@x.example</t:PrimarySmtpAddress>\
         <t:DisplayName>The\nboss\u{202E}&lt;boss@contoso.example&gt; {}</t:DisplayName></t:UserId>\
         <t:DelegatePermissions><t:InboxFolderPermissionLevel>Owner</t:InboxFolderPermissionLevel></t:DelegatePermissions>",
        "1".repeat(4000),
        "x".repeat(4000)
    ));
    let read = delegates_of(&answer(&odd, "<m:DeliverMeetingRequests>Everyone</m:DeliverMeetingRequests>")).unwrap();
    let [d] = read.people.as_slice() else { panic!("{read:?}") };
    assert!(d.address.is_empty() && d.sid.is_empty() && !d.nameable(), "{d:?}");
    assert!(
        d.name.chars().count() <= PERMISSION_NAME_CHARS && !d.name.contains(['\n', '\u{202E}']) && d.name.starts_with("The boss"),
        "{:?}",
        d.name
    );
    assert_eq!(d.levels.inbox, DelegateLevel::Custom, "more than Quatrelle names isn't read as nothing");
    assert_eq!(read.delivery, None);
    // An address left empty, and a SID of words (the fuzz target's).
    let empty =
        delegates_of(&answer(&user("<t:UserId><t:SID>S-1-5-21-Custom1116</t:SID><t:PrimarySmtpAddress></t:PrimarySmtpAddress></t:UserId>"), ""))
            .unwrap();
    assert!(!empty.people[0].nameable(), "{empty:?}");
}

#[test]
fn an_update_carries_what_changed_alone_in_the_schemas_order() {
    let was = Delegate { sid: "S-1-5-7".into(), copies: true, ..Delegate::new("Anne@contoso.example") };
    assert_eq!(
        delegate_xml(&was, None).unwrap(),
        "<t:DelegateUser><t:UserId><t:PrimarySmtpAddress>Anne@contoso.example</t:PrimarySmtpAddress></t:UserId><t:DelegatePermissions>\
         <t:CalendarFolderPermissionLevel>Editor</t:CalendarFolderPermissionLevel><t:TasksFolderPermissionLevel>Editor</t:TasksFolderPermissionLevel>\
         <t:InboxFolderPermissionLevel>None</t:InboxFolderPermissionLevel><t:ContactsFolderPermissionLevel>None</t:ContactsFolderPermissionLevel>\
         <t:NotesFolderPermissionLevel>None</t:NotesFolderPermissionLevel><t:JournalFolderPermissionLevel>None</t:JournalFolderPermissionLevel>\
         </t:DelegatePermissions><t:ReceiveCopiesOfMeetingMessages>true</t:ReceiveCopiesOfMeetingMessages><t:ViewPrivateItems>false</t:ViewPrivateItems>\
         </t:DelegateUser>"
    );
    let private = Delegate { private: true, ..was.clone() };
    assert_eq!(
        delegate_xml(&private, Some(&was)).unwrap(),
        "<t:DelegateUser><t:UserId><t:PrimarySmtpAddress>Anne@contoso.example</t:PrimarySmtpAddress></t:UserId><t:ViewPrivateItems>true</t:ViewPrivateItems></t:DelegateUser>"
    );
    // A level of their own on the Inbox, left as it is: not sent. Given anew: never.
    let mut custom = was.clone();
    custom.levels.inbox = DelegateLevel::Custom;
    let mut less = custom.clone();
    less.levels.tasks = DelegateLevel::Reviewer;
    let xml = delegate_xml(&less, Some(&custom)).unwrap();
    assert!(!xml.contains("Inbox") && !xml.contains("Custom") && xml.contains("<t:TasksFolderPermissionLevel>Reviewer<"), "{xml}");
    assert!(delegate_xml(&custom, Some(&was)).is_err() && delegate_xml(&custom, None).is_err());
    // By their SID when the server gives no address; not at all with neither.
    let by_sid = Delegate { address: String::new(), ..was.clone() };
    assert!(
        delegate_xml(&Delegate { private: true, ..by_sid.clone() }, Some(&by_sid)).unwrap().contains("<t:UserId><t:SID>S-1-5-7</t:SID></t:UserId>")
    );
    assert!(delegate_xml(&Delegate { name: "Anne".into(), ..Default::default() }, None).is_err());
}
