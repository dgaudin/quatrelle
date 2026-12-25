// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The order EWS's schema gives an appointment's, a task's and a contact's fields, which the fake
//! checks a new one against.

use super::*;

/// An appointment's fields as EWS's schema orders them (those Quatrelle writes): the item's
/// (`ItemType`), then the appointment's (`CalendarItemType`).
const CALENDAR_ITEM_ORDER: &[&str] = &[
    "ItemClass",
    "Subject",
    "Sensitivity",
    "Body",
    "Categories",
    "Importance",
    "ReminderIsSet",
    "ReminderMinutesBeforeStart",
    "ExtendedProperty",
    "UID",
    "Start",
    "End",
    "IsAllDayEvent",
    "LegacyFreeBusyStatus",
    "Location",
    "IsResponseRequested",
    "RequiredAttendees",
    "OptionalAttendees",
    "Resources",
    "Recurrence",
    "MeetingTimeZone",
    "StartTimeZone",
    "EndTimeZone",
    "AllowNewTimeProposal",
];

/// A task's fields as EWS's schema orders them (those Quatrelle writes): the item's, then the
/// task's (`TaskType`).
const TASK_ORDER: &[&str] = &[
    "ItemClass",
    "Subject",
    "Sensitivity",
    "Body",
    "Categories",
    "Importance",
    "ReminderDueBy",
    "ReminderIsSet",
    "CompleteDate",
    "DueDate",
    "PercentComplete",
    "Recurrence",
    "StartDate",
    "Status",
];

/// A contact's fields as EWS's schema orders them (`ContactItemType`, after the item's), as
/// Microsoft's reference for the `Contact` element lists them.
const CONTACT_ORDER: &[&str] = &[
    "ItemClass",
    "Subject",
    "Sensitivity",
    "Body",
    "Categories",
    "Importance",
    "ExtendedProperty",
    "FileAs",
    "FileAsMapping",
    "DisplayName",
    "GivenName",
    "Initials",
    "MiddleName",
    "Nickname",
    "CompleteName",
    "CompanyName",
    "EmailAddresses",
    "PhysicalAddresses",
    "PhoneNumbers",
    "AssistantName",
    "Birthday",
    "BusinessHomePage",
    "Children",
    "Companies",
    "ContactSource",
    "Department",
    "Generation",
    "ImAddresses",
    "JobTitle",
    "Manager",
    "Mileage",
    "OfficeLocation",
    "PostalAddressIndex",
    "Profession",
    "SpouseName",
    "Surname",
    "WeddingAnniversary",
];

/// A contact group's fields as EWS's schema orders them (`DistributionListType`, after the
/// item's).
const GROUP_ORDER: &[&str] = &[
    "ItemClass",
    "Subject",
    "Sensitivity",
    "Body",
    "Categories",
    "Importance",
    "ExtendedProperty",
    "DisplayName",
    "FileAs",
    "ContactSource",
    "Members",
];

/// The keys an IM address entry may have (`ImAddressDictionaryEntryType`).
const IM_KEYS: [&str; 3] = ["ImAddress1", "ImAddress2", "ImAddress3"];

/// Whether a new appointment's, task's or contact's fields come in the schema's order (one it
/// doesn't list is let be); a contact's IM addresses under the keys the schema has, each once.
pub(crate) fn in_schema_order(item: &El) -> bool {
    let order = match item.name.as_str() {
        "Task" => TASK_ORDER,
        "Contact" => CONTACT_ORDER,
        "DistributionList" => GROUP_ORDER,
        _ => CALENDAR_ITEM_ORDER,
    };
    let places: Vec<usize> = item.kids.iter().filter_map(|k| order.iter().position(|n| *n == k.name)).collect();
    let keys: Vec<&str> = item.child("ImAddresses").map(|l| l.kids.iter().map(|e| e.attr("Key").unwrap_or("")).collect()).unwrap_or_default();
    let ims_known = keys.iter().all(|k| IM_KEYS.contains(k)) && keys.iter().enumerate().all(|(i, k)| !keys.get(..i).unwrap_or_default().contains(k));
    places.windows(2).all(|w| w.first() <= w.get(1)) && ims_known
}
