// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's own meeting opened from a guest's calendar: a guest's copy of it, which changes or
//! goes alone, as Outlook acts on the item clicked. Its window says so, and offers the user's own
//! copy, where the meeting is changed and its guests told; so does its menu in the calendar.
//!
//! What's hostile here: nothing; the calendar's name is only shown, shortened.

use super::*;

/// The most characters of a calendar's name shown.
const NAME_MAX: usize = 60;

/// Whose copy a window shows, when it's a guest's of the user's own meeting; and the user's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnCopy {
    /// The guest's calendar's name.
    pub whose: String,
    /// Where the user's own copy is, its name there, and the occurrence shown, when they have it.
    pub own: Option<(EventCopy, String)>,
}

impl OwnCopy {
    /// Of the guest's copy `stored` in `account`.
    pub(super) fn of(s: &Session, account: &str, stored: &quatrelle_engine::model::pim::StoredEvent) -> OwnCopy {
        let name = s.pim.get(account).and_then(|p| p.calendars.iter().find(|c| c.id == stored.calendar)).map(|c| c.name.trim());
        OwnCopy {
            whose: crate::widgets::shorten(name.filter(|n| !n.is_empty()).unwrap_or(&stored.calendar), NAME_MAX),
            own: own(s, account, &stored.calendar, &stored.event.uid),
        }
    }
}

/// The user's own copy of the meeting `uid`, a guest's copy of which is in `calendar` of `account`.
fn own(s: &Session, account: &str, calendar: &str, uid: &str) -> Option<(EventCopy, String)> {
    s.ones_own_copy(account, calendar, uid).map(|(a, e)| (EventCopy::at(a, &e.calendar), e.event.uid.clone()))
}

/// The action that opens the user's own copy at `occurrence`, from a guest's copy in the calendar.
pub(crate) fn open_own(s: &Session, copy: &EventCopy, uid: &str, occurrence: i64) -> Option<Action> {
    let (mine, uid) = own(s, &copy.account, &copy.calendar, uid)?;
    Dialog::open_event_in(s, &mine, &uid, occurrence).map(Action::Dialog)
}

/// In the window of a guest's copy: whose it is, that no guest hears of a change made there, and
/// the user's own copy to open.
pub(in crate::dialogs::pim_dialogs) fn line(ui: &mut Ui, t: &Tokens, f: &EventForm, s: &Session, acts: &mut Vec<Action>) {
    let Some(theirs) = &f.guests_copy else { return };
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(tf!("This is {name}'s copy of your meeting: its guests aren't told of a change made here.", name = theirs.whose))
                .color(t.text),
        );
        if let Some((mine, uid)) = &theirs.own
            && ui.button(tl!("Open in my calendar")).clicked()
        {
            acts.extend(Dialog::open_event_in(s, mine, uid, f.occurrence.unwrap_or_default()).map(Action::Dialog));
        }
    });
    ui.add_space(4.0);
}
