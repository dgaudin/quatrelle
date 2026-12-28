// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting request received for someone else, on a server that answers as Microsoft's pages show
//! and on one that answers as gromox does: whom the server says it's for, how the meeting is in
//! their calendar, and the answer given there in their name, once, or not at all.

use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::job::{AnswerFor, AnsweredFor, Principal, ReceivedFor, TheirMeeting, Whose};

use super::*;
use crate::ews::Client;

const ME: &str = "riley@contoso.example";
const CLAIRE: &str = "claire@contoso.example";
const TOM: &str = "tom@film.example";
const GOID: &str = "BAAAAIIA4AB0xbcQGoLgCAAAAAA=";

fn appointment(subject: &str, organizer: &str, start: &str, end: &str) -> El {
    parse(&format!(
        "<t:CalendarItem><t:Subject>{subject}</t:Subject><t:Start>{start}</t:Start><t:End>{end}</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>\
         <t:Organizer><t:Mailbox><t:Name>Tom</t:Name><t:EmailAddress>{organizer}</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType></t:Mailbox></t:Organizer>\
         <t:UID>grade-1</t:UID><t:CalendarItemType>Single</t:CalendarItemType><t:MyResponseType>NoResponseReceived</t:MyResponseType>\
         <t:ConflictingMeetingCount>1</t:ConflictingMeetingCount></t:CalendarItem>"
    ))
    .kids
    .remove(0)
}

/// The meeting as the message shows it.
fn shown() -> CalEvent {
    CalEvent {
        uid: "grade-1".into(),
        summary: "Grade review".into(),
        start: 1_791_291_600,
        end: 1_791_295_200,
        organizer: Some(Attendee { email: TOM.into(), name: "Tom".into(), ..Default::default() }),
        ..Default::default()
    }
}

fn smtp(name: &str, address: &str) -> (String, String, String) {
    (name.into(), address.into(), "SMTP".into())
}

struct Served {
    server: Server,
    c: Client,
    /// The copy of the request in the account's Inbox.
    copy: String,
    account: String,
}

impl Served {
    fn whose(&self) -> Whose {
        self.c.received_for(&self.copy, None, None).unwrap().whose
    }

    fn look(&self) -> ReceivedFor {
        self.c.received_for(&self.copy, None, Some(&shown())).unwrap()
    }

    fn answer(&self, with: &AnswerFor) -> (AnsweredFor, Option<ReceivedFor>) {
        self.c.answer_for(&self.copy, None, with)
    }

    fn taken(&self) -> Vec<Taken> {
        self.server.data.lock().unwrap().answering.taken.clone()
    }

    /// Appointments in the account's own calendar.
    fn own_appointments(&self) -> usize {
        let d = self.server.data.lock().unwrap();
        let own = d.by_name("Calendar").map(|f| f.id.clone()).unwrap_or_default();
        d.pim.iter().filter(|(_, f, _)| *f == own).count()
    }
}

/// Riley's mailbox, Claire's delegate: Tom's request to Claire handed to Riley, and the meeting in
/// Claire's calendar as the server put it there. `gromox`: the server answers as gromox does.
fn served(gromox: bool, change: impl FnOnce(&mut Data, &str)) -> Served {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Sent Items", None, Some("sentitems"), "IPF.Note");
    d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.grommunio.delegates = gromox;
    d.editors = vec![CLAIRE.into()];
    let copy = d.deliver(&inbox, &mail("Grade review", "grade"), false, "2026-10-05T08:00:00Z");
    d.items.last_mut().unwrap().class = "IPM.Schedule.Meeting.Request".into();
    d.pim.push(("C1".into(), format!("mailbox:{CLAIRE}"), appointment("Grade review", TOM, "2026-10-06T13:00:00Z", "2026-10-06T14:00:00Z")));
    // Another of hers, which nobody asks about.
    d.pim.push(("C2".into(), format!("mailbox:{CLAIRE}"), appointment("Lunch", TOM, "2026-10-06T10:00:00Z", "2026-10-06T11:00:00Z")));
    d.answering.goids = vec![("C1".into(), GOID.into())];
    d.answering.received = vec![Received {
        item: copy.clone(),
        by: smtp("Riley Park", ME),
        representing: smtp("Claire Roy", CLAIRE),
        delegated: Some(true),
        goid: GOID.into(),
    }];
    change(&mut d, &copy);
    let server = serve(d);
    let c = Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, ME).unwrap();
    Served { server, c, copy, account: ME.into() }
}

fn claire() -> Principal {
    Principal { address: CLAIRE.into(), name: "Claire Roy".into() }
}

fn answer(stat: &str) -> AnswerFor {
    AnswerFor {
        address: CLAIRE.into(),
        answer: stat.into(),
        note: String::new(),
        quiet: false,
        seen: "NEEDS-ACTION".into(),
        event: Box::new(shown()),
    }
}

/// Whether an answer came of nothing: none taken by the server, for anyone.
fn nothing_went(s: &Served) {
    assert_eq!(s.taken(), [], "nothing may go");
    assert_eq!(s.own_appointments(), 0, "nothing in the account's own calendar");
}

#[test]
fn a_request_received_for_someone_else_is_answered_in_their_calendar_in_their_name() {
    for gromox in [false, true] {
        for (stat, kind, there) in [
            ("ACCEPTED", "AcceptItem", Some(TheirMeeting::There { answer: "ACCEPTED".into(), overlaps: Some(1) })),
            ("TENTATIVE", "TentativelyAcceptItem", Some(TheirMeeting::There { answer: "TENTATIVE".into(), overlaps: Some(1) })),
            // Declined, it leaves their calendar.
            ("DECLINED", "DeclineItem", Some(TheirMeeting::NotThere)),
        ] {
            let s = served(gromox, |_, _| {});
            assert_eq!(s.whose(), Whose::For(claire()), "{gromox}");
            let seen = s.look();
            assert_eq!(
                seen.meeting,
                Some(TheirMeeting::There { answer: "NEEDS-ACTION".into(), overlaps: Some(1) }),
                "{gromox}: hers, and her overlaps"
            );
            let (outcome, now) = s.answer(&AnswerFor { note: "She'll be there & on time.".into(), ..answer(stat) });
            assert_eq!(outcome, AnsweredFor::Given { kept: true }, "{gromox} {stat}");
            assert_eq!(now, Some(ReceivedFor { whose: Whose::For(claire()), meeting: there }), "{gromox} {stat}");
            // On the meeting in her calendar, never on the copy the account received.
            assert_eq!(s.taken(), [Taken { whose: CLAIRE.into(), kind: kind.into(), sent: true, item: "C1".into() }], "{gromox} {stat}");
            assert_eq!(s.own_appointments(), 0, "{gromox} {stat}: never in the delegate's own calendar");
            assert_eq!(s.server.data.lock().unwrap().answer_notes, [("She'll be there & on time.".to_string(), String::new())]);
        }
    }
}

/// The organizer kept in the dark: the server is asked to send nothing.
#[test]
fn an_answer_can_be_kept_from_the_organizer() {
    let s = served(false, |_, _| {});
    let (outcome, _) = s.answer(&AnswerFor { quiet: true, ..answer("TENTATIVE") });
    assert_eq!(outcome, AnsweredFor::Given { kept: true });
    assert_eq!(s.taken(), [Taken { whose: CLAIRE.into(), kind: "TentativelyAcceptItem".into(), sent: false, item: "C1".into() }]);
}

/// The account's own request, as each server says it; and what the message's own header fields
/// say, which nobody but its sender wrote, changes nothing.
#[test]
fn a_request_of_ones_own_is_ones_own_whatever_the_message_says() {
    for gromox in [false, true] {
        let forged = format!(
            "From: Tom <{TOM}>\r\nTo: {ME}\r\nSubject: Grade review\r\nMessage-ID: <forged@x>\r\nReceived-By: {ME}\r\nReceived-Representing: {CLAIRE}\r\n\
             X-MS-Exchange-Organization-Delegated: true\r\nX-MS-Exchange-MeetingForward-Message: Claire\r\nResent-From: {CLAIRE}\r\nSender: {CLAIRE}\r\n\r\nSee you.\r\n"
        );
        let s = served(gromox, |d, copy| {
            d.items.iter_mut().find(|i| i.id == copy).unwrap().raw = forged.into_bytes();
            let r = &mut d.answering.received[0];
            (r.representing, r.delegated) = (smtp("Riley Park", "Riley@Contoso.example"), Some(false));
        });
        assert_eq!(s.look(), ReceivedFor { whose: Whose::Own, meeting: None }, "{gromox}");
        // Nothing said at all is one's own too.
        s.server.data.lock().unwrap().answering.received.clear();
        assert_eq!(s.whose(), Whose::Own, "{gromox}");
        // And an answer in her name isn't given for it.
        assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Changed, "{gromox}");
        nothing_went(&s);
    }
}

/// A stranger's message can fill what the server says of it on some servers (a `winmail.dat`
/// naming whom it was received for, read in gromox's code): the meeting it shows isn't in the
/// calendar of the person it names, and nothing is answered nor written there.
#[test]
fn a_forged_request_for_someone_else_is_answered_nowhere() {
    for gromox in [false, true] {
        // A meeting she was never invited to.
        let s = served(gromox, |d, _| d.answering.received[0].goid = "Zm9yZ2Vk".into());
        assert_eq!(s.look().meeting, Some(TheirMeeting::NotThere), "{gromox}");
        assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Refused(_)), "{gromox}");
        nothing_went(&s);
        // The name of a meeting she has, shown as another: at another time, or from someone else.
        for (organizer, start) in [(TOM, "2026-10-06T15:00:00Z"), ("eve@elsewhere.example", "2026-10-06T13:00:00Z")] {
            let s = served(gromox, |d, _| {
                d.pim.retain(|(id, _, _)| id != "C1");
                d.pim.push(("C1".into(), format!("mailbox:{CLAIRE}"), appointment("Board", organizer, start, "2026-10-06T16:00:00Z")));
            });
            assert_eq!(s.look().meeting, Some(TheirMeeting::Another), "{gromox} {organizer}");
            assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Refused(_)), "{gromox} {organizer}");
            nothing_went(&s);
        }
        // No identifier at all.
        let s = served(gromox, |d, _| d.answering.received[0].goid = String::new());
        assert_eq!(s.look().meeting, Some(TheirMeeting::NotThere), "{gromox}");
        // Someone the account has no right to: their calendar doesn't open.
        let s = served(gromox, |d, _| d.answering.received[0].representing = smtp("The Chair", "chair@contoso.example"));
        assert_eq!(s.look().meeting, Some(TheirMeeting::NoAccess), "{gromox}");
        assert!(
            matches!(s.answer(&AnswerFor { address: "chair@contoso.example".into(), ..answer("ACCEPTED") }).0, AnsweredFor::Refused(_)),
            "{gromox}"
        );
        nothing_went(&s);
    }
}

/// Whom the server names, read as hostile: on one line, never without an address.
#[test]
fn a_hostile_name_stays_on_one_line_with_its_address() {
    let s = served(false, |d, _| {
        d.answering.received[0].representing = smtp("Claire\r\nRoy\u{202e} <riley@contoso.example>", CLAIRE);
    });
    let Whose::For(p) = s.whose() else { panic!("hers") };
    assert_eq!(p.address, CLAIRE);
    assert!(!p.said().contains(['\r', '\n', '\u{202e}']), "{:?}", p.said());
    // No address that is one: someone else's, whom nobody can name.
    for bad in ["claire", "claire@contoso.example, eve@elsewhere.example", "/o=Contoso/cn=Recipients/cn=nobody"] {
        let s = served(false, |d, _| {
            let kind = if bad.starts_with('/') { "EX" } else { "SMTP" };
            d.answering.received[0].representing = ("Claire".into(), bad.into(), kind.into());
        });
        assert_eq!(s.whose(), Whose::Unnamed, "{bad}");
        assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Changed, "{bad}");
        nothing_went(&s);
    }
}

/// An older server gives people by their Exchange address: asked of the directory.
#[test]
fn someone_given_by_an_exchange_address_is_found_in_the_directory() {
    let dn = |who: &str| format!("/o=Contoso/ou=Exchange Administrative Group/cn=Recipients/cn={who}");
    let s = served(false, |d, _| {
        d.directory = vec![(dn("claire"), CLAIRE.into()), (dn("riley"), ME.into())];
        let r = &mut d.answering.received[0];
        (r.by, r.representing) = (("Riley".into(), dn("riley"), "EX".into()), ("Claire Roy".into(), dn("claire"), "EX".into()));
    });
    assert_eq!(s.whose(), Whose::For(claire()));
    // One's own, given twice so.
    let s = served(false, |d, _| {
        let r = &mut d.answering.received[0];
        (r.by, r.representing) = (("Riley".into(), dn("riley"), "EX".into()), ("Riley".into(), dn("RILEY"), "EX".into()));
    });
    assert_eq!(s.whose(), Whose::Own);
}

/// Rights that aren't there, or a server that won't: said, and nothing goes in the delegate's name.
#[test]
fn a_refusal_is_said_and_nothing_goes_in_the_delegates_name() {
    for gromox in [false, true] {
        // Her calendar read only.
        let s = served(gromox, |d, _| d.editors.clear());
        assert_eq!(s.look().meeting, Some(TheirMeeting::ReadOnly), "{gromox}");
        assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Refused(_)), "{gromox}");
        nothing_went(&s);
        // Her calendar no longer shared.
        let s = served(gromox, |d, _| d.withdrawn = vec![CLAIRE.into()]);
        assert_eq!(s.look().meeting, Some(TheirMeeting::NoAccess), "{gromox}");
        // An editor who may not write in her name.
        let s = served(gromox, |d, _| d.answering.no_leave = vec![CLAIRE.into()]);
        let (outcome, now) = s.answer(&answer("ACCEPTED"));
        assert!(matches!(&outcome, AnsweredFor::Refused(why) if why.contains("in their name")), "{gromox}: {outcome:?}");
        assert_eq!(now.and_then(|n| n.meeting), Some(TheirMeeting::There { answer: "NEEDS-ACTION".into(), overlaps: Some(1) }), "{gromox}");
        nothing_went(&s);
        // A server that takes no answer of a delegate at all, by Exchange's code for it.
        let s = served(gromox, |d, _| d.refuse_answers = Some(("ErrorCalendarIsDelegatedForAccept".into(), "delegated".into(), String::new())));
        let (outcome, _) = s.answer(&answer("ACCEPTED"));
        assert!(matches!(&outcome, AnsweredFor::Refused(why) if why.contains("delegate")), "{gromox}: {outcome:?}");
        nothing_went(&s);
        // Called off meanwhile.
        let s = served(gromox, |d, _| {
            let (_, _, el) = d.pim.iter_mut().find(|(id, _, _)| id == "C1").unwrap();
            el.kids.push(El { name: "IsCancelled".into(), text: "true".into(), ..Default::default() });
        });
        assert_eq!(s.look().meeting, Some(TheirMeeting::Cancelled), "{gromox}");
        assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Refused(_)), "{gromox}");
        nothing_went(&s);
    }
}

/// The same request at the person's own place, another delegate's, in a shared mailbox opened
/// beside, or answered twice: one answer goes, and one meeting there is.
#[test]
fn a_meeting_is_answered_once_however_many_have_its_request() {
    let s = served(false, |_, _| {});
    assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Given { kept: true });
    // Again from here, as it was seen before: what's there now isn't what was shown.
    assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Changed);
    // Again, seen as it is now: there already, nothing goes.
    let again = AnswerFor { seen: "ACCEPTED".into(), ..answer("ACCEPTED") };
    assert_eq!(s.answer(&again).0, AnsweredFor::Already);
    assert_eq!(s.taken().len(), 1);
    // Her mind changed: a new answer, on the same meeting.
    assert_eq!(s.answer(&AnswerFor { seen: "ACCEPTED".into(), ..answer("TENTATIVE") }).0, AnsweredFor::Given { kept: true });
    assert_eq!(s.taken().len(), 2);
    let d = s.server.data.lock().unwrap();
    assert_eq!(d.pim.iter().filter(|(_, f, _)| f.ends_with(CLAIRE)).count(), 2, "one meeting in her calendar, beside her lunch");
    drop(d);
    // Claire answers from her own computer between the look and the click.
    let s = served(false, |d, _| d.answering.elsewhere = Some(("C1".into(), "Decline", 1)));
    assert_eq!(s.look().meeting, Some(TheirMeeting::There { answer: "NEEDS-ACTION".into(), overlaps: Some(1) }));
    let (outcome, now) = s.answer(&answer("ACCEPTED"));
    assert_eq!(outcome, AnsweredFor::Changed);
    assert_eq!(now.and_then(|n| n.meeting), Some(TheirMeeting::There { answer: "DECLINED".into(), overlaps: Some(1) }));
    nothing_went(&s);
}

/// The request moved or deleted elsewhere since it was shown: said, and nothing goes. Found again
/// where it is now, it's answered on the same meeting, and says what was answered meanwhile.
#[test]
fn a_request_moved_meanwhile_answers_nothing_twice() {
    let s = served(false, |_, _| {});
    // As Exchange moves an item: with another id.
    let moved = {
        let mut d = s.server.data.lock().unwrap();
        let mut it = d.items.pop().unwrap();
        it.id = "MOVED".into();
        let id = it.id.clone();
        d.items.push(it);
        d.answering.received[0].item = id.clone();
        id
    };
    let (outcome, now) = s.answer(&answer("ACCEPTED"));
    assert!(matches!(outcome, AnsweredFor::Refused(_)) && now.is_none(), "{outcome:?}");
    nothing_went(&s);
    assert_eq!(s.c.answer_for(&moved, None, &answer("ACCEPTED")).0, AnsweredFor::Given { kept: true });
    assert_eq!(s.c.answer_for(&moved, None, &AnswerFor { seen: "ACCEPTED".into(), ..answer("ACCEPTED") }).0, AnsweredFor::Already);
    assert_eq!(s.taken().len(), 1);
}

/// Kept in her calendar, then refused (the server won't send it in her name): never said to be
/// given. The refusal comes with its reason, and her calendar as it is now.
#[test]
fn an_answer_kept_then_refused_is_never_said_given() {
    for gromox in [false, true] {
        for (stat, there) in [
            ("ACCEPTED", TheirMeeting::There { answer: "ACCEPTED".into(), overlaps: Some(1) }),
            ("TENTATIVE", TheirMeeting::There { answer: "TENTATIVE".into(), overlaps: Some(1) }),
            ("DECLINED", TheirMeeting::NotThere),
        ] {
            for quiet in [false, true] {
                let s = served(gromox, |d, _| d.answering.fails_after = Some("ErrorSendAsDenied"));
                let (outcome, now) = s.answer(&AnswerFor { quiet, ..answer(stat) });
                assert!(matches!(&outcome, AnsweredFor::Untold(why) if why.contains("in their name")), "{gromox} {stat} {quiet}: {outcome:?}");
                assert!(outcome.failure().is_some_and(|why| why.contains("in their name") && why.contains("may not have been told")));
                assert_eq!(now.and_then(|n| n.meeting), Some(there.clone()), "{gromox} {stat} {quiet}");
                assert_eq!(s.taken().iter().filter(|t| t.sent).count(), 0, "the organizer wasn't told");
            }
        }
        // By a fault too.
        let s = served(gromox, |d, _| d.answering.faults = Some("ErrorSendAsDenied"));
        assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Untold(_)), "{gromox}");
    }
}

/// Messages that came in together are asked about in one request, each with its own word: one
/// that's gone, or received for the user themself, among them.
#[test]
fn messages_that_came_together_are_asked_about_in_one_request() {
    let s = served(false, |d, _| {
        let inbox = d.by_name("Inbox").map(|f| f.id.clone()).unwrap();
        for n in 0..3 {
            let id = d.deliver(&inbox, &mail(&format!("Rushes {n}"), &format!("rushes-{n}")), false, "2026-10-05T09:00:00Z");
            d.items.last_mut().unwrap().class = "IPM.Schedule.Meeting.Request".into();
            let representing = if n == 1 { smtp("Claire Roy", CLAIRE) } else { smtp("Riley Park", ME) };
            d.answering.received.push(Received { item: id, by: smtp("Riley Park", ME), representing, ..Default::default() });
        }
    });
    let ids: Vec<String> = s.server.data.lock().unwrap().answering.received.iter().map(|r| r.item.clone()).collect();
    let mut asked: Vec<&str> = ids.iter().map(String::as_str).collect();
    asked.insert(2, "GONE");
    let told = s.c.whose_each(&asked, None).unwrap();
    let said: Vec<Option<Whose>> = told.into_iter().map(|r| r.ok()).collect();
    assert_eq!(said, [Some(Whose::For(claire())), Some(Whose::Own), None, Some(Whose::For(claire())), Some(Whose::Own)]);
    assert_eq!(s.server.data.lock().unwrap().answering.asked, [5], "one request");
}

/// The connection gone once the answer went: her calendar says whether it was taken, and it's
/// never sent twice.
#[test]
fn an_answer_whose_reply_is_lost_is_looked_for_never_sent_again() {
    let s = served(false, |d, _| d.sends_cut = 1);
    assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Given { kept: true }, "her calendar has it");
    assert_eq!(s.taken().len(), 1);
    // Taken by the server, and not in her calendar: it isn't known.
    let s = served(false, |d, _| (d.sends_cut, d.answering.drops) = (1, true));
    assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Unsure(_)));
    assert_eq!(s.taken().len(), 1);
    // Taken, then said to be refused: her calendar has it, and it's given.
    let s = served(false, |d, _| d.answering.fails_after = Some("ErrorInternalServerError"));
    assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Given { kept: true });
    assert_eq!(s.taken().len(), 1);
    // The server's own trouble, and nothing in her calendar: it says nothing of the answer.
    let s = served(false, |d, _| (d.answering.fails_after, d.answering.drops) = (Some("ErrorInternalServerError"), true));
    assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Unsure(_)));
    // The same trouble as a SOAP fault, of the whole request.
    for code in ["ErrorInternalServerError", "ErrorInternalServerTransientError", "ErrorTimeoutExpired"] {
        let s = served(false, |d, _| (d.answering.faults, d.answering.drops) = (Some(code), true));
        let (outcome, _) = s.answer(&answer("ACCEPTED"));
        assert!(matches!(&outcome, AnsweredFor::Unsure(why) if why.contains(code)), "{code}: {outcome:?}");
        let s = served(false, |d, _| d.answering.faults = Some(code));
        assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Given { kept: true }, "{code}: her calendar has it");
    }
    // A fault that says the request itself won't do is a refusal: nothing was done.
    let s = served(false, |d, _| (d.answering.faults, d.answering.drops) = (Some("ErrorSchemaValidation"), true));
    assert!(matches!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Refused(_)));
    // Said to be taken, and not kept: said.
    let s = served(false, |d, _| d.answering.drops = true);
    assert_eq!(s.answer(&answer("ACCEPTED")).0, AnsweredFor::Given { kept: false });
}

/// The person's own request, seen in their mailbox opened beside: theirs, though the server says
/// it was received by and for the same person.
#[test]
fn a_request_in_a_shared_mailbox_is_its_owners() {
    for gromox in [false, true] {
        let s = served(gromox, |d, _| {
            let r = &mut d.answering.received[0];
            (r.by, r.representing, r.delegated) = (smtp("Claire Roy", CLAIRE), smtp("Claire Roy", CLAIRE), Some(false));
        });
        let read = s.c.received_for(&s.copy, Some(CLAIRE), Some(&shown())).unwrap();
        assert_eq!(
            read,
            ReceivedFor { whose: Whose::For(claire()), meeting: Some(TheirMeeting::There { answer: "NEEDS-ACTION".into(), overlaps: Some(1) }) }
        );
        let (outcome, _) = s.c.answer_for(&s.copy, Some(CLAIRE), &answer("ACCEPTED"));
        assert_eq!(outcome, AnsweredFor::Given { kept: true }, "{gromox}");
        assert_eq!(s.taken(), [Taken { whose: CLAIRE.into(), kind: "AcceptItem".into(), sent: true, item: "C1".into() }], "{gromox}");
    }
}

/// Another address of one's own: the calendar the server opens for it is the account's.
#[test]
fn an_address_of_ones_own_the_account_doesnt_know_is_ones_own() {
    let s = served(false, |d, _| {
        d.shared = vec![SharedBox { address: "r.park@contoso.example".into(), name: "Riley".into(), automap: false, legacy: false, granted: true }];
        let own = d.folders.iter().find(|f| f.known.as_deref() == Some("calendar")).cloned().unwrap();
        d.folders.push(Fo { owner: "r.park@contoso.example".into(), ..own });
        d.answering.received[0].representing = smtp("Riley Park", "r.park@contoso.example");
    });
    assert_eq!(s.look(), ReceivedFor { whose: Whose::Own, meeting: None });
    assert_eq!(s.account, ME);
}

/// One occurrence of a series: that one alone, on its own item.
#[test]
fn a_request_for_one_occurrence_answers_that_one() {
    let s = served(false, |d, _| {
        d.pim.retain(|(id, _, _)| id != "C1");
        let mut el = appointment("Grade review", TOM, "2026-10-05T13:00:00Z", "2026-10-05T14:00:00Z");
        el.kids.retain(|k| k.name != "CalendarItemType");
        el.kids.extend(
            parse(
                "<t:CalendarItemType>RecurringMaster</t:CalendarItemType><t:Recurrence><t:DailyRecurrence><t:Interval>1</t:Interval></t:DailyRecurrence>\
                 <t:NumberedRecurrence><t:StartDate>2026-10-05</t:StartDate><t:NumberOfOccurrences>5</t:NumberOfOccurrences></t:NumberedRecurrence></t:Recurrence>",
            )
            .kids,
        );
        d.pim.push(("C1".into(), format!("mailbox:{CLAIRE}"), el));
    });
    let one = CalEvent { recurrence_id: Some(1_791_291_600), ..shown() };
    let read = s.c.received_for(&s.copy, None, Some(&one)).unwrap();
    assert!(matches!(read.meeting, Some(TheirMeeting::There { .. })), "{read:?}");
    let (outcome, _) = s.answer(&AnswerFor { event: Box::new(one), ..answer("ACCEPTED") });
    assert!(matches!(outcome, AnsweredFor::Given { .. }), "{outcome:?}");
    let taken = s.taken();
    assert!(taken.len() == 1 && taken[0].item.starts_with("C1:occ"), "{taken:?}");
}

/// The account's worker finds the message on the server by its key, asks, and answers; an account
/// that isn't connected is answered too, with nothing sent.
#[test]
fn the_worker_asks_and_answers_with_the_number_asked() {
    let s = served(false, |_, _| {});
    let store = crate::fake::tests_store("ews-answering-for");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let nowhere = quatrelle_model::MessageKey { account: "a1".into(), folder: "INBOX".into(), validity: 1, uid: 77 };
    pool.submit(Job::AnswerFor { account: "a1".into(), ask: 1, key: nowhere.clone(), mailbox: None, answer: Box::new(answer("ACCEPTED")) });
    let seen = until(&pool, "an answer", |e| matches!(e, Event::AnsweredFor { ask: 1, .. }));
    assert!(matches!(seen.last(), Some(Event::AnsweredFor { outcome: AnsweredFor::Refused(_), .. })), "{seen:?}");
    let account = AccountConfig {
        id: "a1".into(),
        email: ME.into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(s.server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let key = store.load_folder("a1", "INBOX").unwrap().messages.iter().find(|m| m.subject == "Grade review").map(|m| m.key.clone()).expect("synced");
    pool.submit(Job::ReceivedFor {
        account: "a1".into(),
        ask: 2,
        messages: vec![(key.clone(), None), (nowhere, None)],
        look: Some(Box::new(shown())),
    });
    let seen = until(&pool, "whose they are", |e| matches!(e, Event::ReceivedFor { ask: 2, .. }));
    let Some(Event::ReceivedFor { told, .. }) = seen.last() else { panic!("{seen:?}") };
    let there = TheirMeeting::There { answer: "NEEDS-ACTION".into(), overlaps: Some(1) };
    assert_eq!(told.first(), Some(&(key.clone(), Ok(ReceivedFor { whose: Whose::For(claire()), meeting: Some(there) }))));
    assert!(matches!(told.get(1), Some((_, Err(_)))), "one that isn't there says so: {told:?}");
    // Several known to the server, and nothing to look at: one request for them all, in their order.
    s.server.data.lock().unwrap().answering.asked.clear();
    let twice = vec![(key.clone(), None), (key.clone(), None), (key.clone(), Some(CLAIRE.to_string()))];
    pool.submit(Job::ReceivedFor { account: "a1".into(), ask: 4, messages: twice, look: None });
    let seen = until(&pool, "whose they are", |e| matches!(e, Event::ReceivedFor { ask: 4, .. }));
    let Some(Event::ReceivedFor { told, .. }) = seen.last() else { panic!("{seen:?}") };
    assert!(told.len() == 3 && told.iter().all(|(_, r)| matches!(r, Ok(r) if r.whose == Whose::For(claire()) && r.meeting.is_none())), "{told:?}");
    assert_eq!(s.server.data.lock().unwrap().answering.asked, [2, 1], "one request for each mailbox");
    pool.submit(Job::AnswerFor { account: "a1".into(), ask: 3, key: key.clone(), mailbox: None, answer: Box::new(answer("ACCEPTED")) });
    let seen = until(&pool, "the answer", |e| matches!(e, Event::AnsweredFor { ask: 3, .. }));
    assert!(matches!(seen.last(), Some(Event::AnsweredFor { outcome: AnsweredFor::Given { kept: true }, .. })), "{seen:?}");
    assert_eq!(s.taken().len(), 1);
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}
