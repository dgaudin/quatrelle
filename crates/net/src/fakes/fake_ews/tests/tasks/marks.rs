// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A task Outlook marked done by its flag as well (PidTagFlagStatus complete and its time,
//! [MS-OXOFLAG] 2.2.1.1 and 2.2.1.3, which a task oughtn't have): put back to do here, it lost
//! its status and Outlook's "complete" alone, and stayed struck through in Outlook's To-Do List.
//! The flag's marks go with them; a server that won't have them taken off still takes the rest
//! (adapted from upstream 965cc01f).

use quatrelle_model::pim::{Pim, StoredTask};

use super::*;

const OUTLOOK: &str = "<t:Task><t:ItemClass>IPM.Task</t:ItemClass><t:Subject>Send the grading notes</t:Subject>\
    <t:PercentComplete>0</t:PercentComplete><t:Status>NotStarted</t:Status>\
    <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/><t:Value>1</t:Value></t:ExtendedProperty>\
    <t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x1091\" PropertyType=\"SystemTime\"/>\
    <t:Value>2026-11-19T00:00:00Z</t:Value></t:ExtendedProperty></t:Task>";

/// The MAPI properties the server keeps on task `id`, by their tags.
fn marks(server: &Server, id: &str) -> Vec<String> {
    let data = server.data.lock().unwrap();
    let Some((_, _, el)) = data.pim.iter().find(|(i, _, _)| i == id) else { return Vec::new() };
    el.children("ExtendedProperty").filter_map(|p| p.find("ExtendedFieldURI")?.attr("PropertyTag")).map(str::to_string).collect()
}

#[test]
fn a_task_put_back_to_do_loses_outlooks_marks_of_a_done_one() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let tasks = d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    d.pim.push(("T1".into(), tasks, parse(OUTLOOK).kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let day = quatrelle_model::dates::days_from_civil(2026, 11, 19);
    let read = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let mut task: StoredTask = read.tasks.unwrap().into_iter().find(|s| s.href == "task:T1").expect("read");
    for done in [true, false] {
        task.task.set_complete(done, day);
        task.dirty = true;
        let sync = crate::ews_pim::sync(&c, &Pim { tasks: vec![task.clone()], ..Default::default() }, 1_792_000_100).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        assert_eq!(marks(&server, "T1").is_empty(), !done, "done: {done}: {:?}", marks(&server, "T1"));
    }
    // Marked so again in Outlook, on a server that won't have the time taken off: the change
    // goes without the marks.
    {
        let mut data = server.data.lock().unwrap();
        let again: Vec<El> = parse(OUTLOOK).kids[0].children("ExtendedProperty").cloned().collect();
        if let Some((_, _, el)) = data.pim.iter_mut().find(|(i, _, _)| i == "T1") {
            el.kids.extend(again);
        }
        data.unsettable.push("0x1091".into());
    }
    task.task.subject = "Send the last notes".into();
    let sync = crate::ews_pim::sync(&c, &Pim { tasks: vec![task], ..Default::default() }, 1_792_000_200).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert!(sync.tasks.unwrap().iter().any(|s| s.href == "task:T1" && s.task.subject == "Send the last notes"), "the rest taken");
}

/// The made-up server keeps a property set by its tag in place of the one before, as Exchange.
#[test]
fn a_property_set_by_its_tag_takes_the_place_of_the_one_before() {
    let mark = |v: u8| {
        format!(
            "<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/><t:Value>{v}</t:Value></t:ExtendedProperty>"
        )
    };
    let mut task = parse(&format!("<t:Task><t:Subject>T</t:Subject>{}</t:Task>", mark(1))).kids[0].clone();
    let set = parse(&format!(
        "<t:SetItemField><t:ExtendedFieldURI PropertyTag=\"0x1090\" PropertyType=\"Integer\"/><t:Task>{}</t:Task></t:SetItemField>",
        mark(2)
    ))
    .kids[0]
        .clone();
    super::super::super::tasks::after_update(&mut task, &set);
    let values: Vec<String> = task.children("ExtendedProperty").filter_map(|p| p.find("Value")).map(|v| v.text.trim().to_string()).collect();
    assert_eq!(values, ["2"]);
}
