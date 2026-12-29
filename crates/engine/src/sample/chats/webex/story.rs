// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the studio says to each other in the sample's Webex: the old bakery it moves into, whose plans
//! are drawn, whose back room is made quiet by someone from outside, and whose boxes are packed. Every word
//! written here, in the HTML Webex gives, and read as a real space's is.

use quatrelle_mime::rich::webex::{WebexBody, webex_text};
use quatrelle_model::pim::teams::{LocalChat, NotifyLevel};
use quatrelle_model::pim::webex::NewText;

use super::super::cast::{ANA, JUN, OPS, RILEY, SAM, Who, ZOE};
use super::{Space, shared};

/// The space to open first, the one with someone from outside, and the one with messages unread.
pub(in crate::sample) const BAKERY: &str = "sample-bakery";
pub(in crate::sample) const BOOTH: &str = "sample-booth";
pub(in crate::sample) const MOVING: &str = "sample-moving";
const DELIVERIES: &str = "sample-deliveries";

/// The file shared in the bakery's space, and what is in it.
pub(super) const ROOMS_FILE: &str = "sample-room-schedule";
pub(super) const ROOMS_NAME: &str = "room-schedule.csv";
/// The picture the bakery's space shares.
pub(super) const ROOF_FILE: &str = "sample-roof-at-dusk";
pub(super) const ROOF_NAME: &str = "from-the-roof-at-dusk.png";
pub(in crate::sample) const ROOMS: &str = "Room,Floor,Area (m2),Height (m),Light,For\r\n\
North room,1,42,3.4,Skylight,Drawing\r\n\
Edit room,1,14,3.4,None (glass wall),Editing\r\n\
Back room,0,11,2.7,One small window,Sound\r\n\
Oven room,0,23,2.7,Two windows,Archive\r\n\
Shop,0,36,3.1,Street windows,Screenings\r\n\
Corridor,1,8,2.5,Lamps,Everything else\r\n";

/// `who`, mentioned in a message.
fn name(who: &Who) -> String {
    format!("<spark-mention data-object-type=\"person\" data-object-id=\"{}\">{}</spark-mention>", who.webex, who.name)
}

/// Everyone, mentioned in a message.
const ALL: &str = "<spark-mention data-object-type=\"groupMention\" data-group-type=\"all\">@all</spark-mention>";

/// The messages of a space, as they are written one after the other.
struct Story {
    space: Space,
    /// Seconds since 1970.
    now: i64,
}

impl Story {
    /// When it was `ago` minutes ago, in milliseconds since 1970.
    fn when(&self, ago: i64) -> i64 {
        (self.now - ago * 60) * 1000
    }

    /// `who` says `html`, `ago` minutes ago.
    fn say(&mut self, who: &Who, ago: i64, html: &str) {
        self.put(who, ago, html, None);
    }

    /// The same, as an answer to the last message of `to`.
    fn answer(&mut self, to: &Who, who: &Who, ago: i64, html: &str) {
        let parent = self.space.messages.iter().rfind(|m| self.space.writer(m).is_some_and(|w| w.id == to.id)).map(|m| m.id.clone());
        self.put(who, ago, html, parent.as_deref());
    }

    fn put(&mut self, who: &Who, ago: i64, html: &str, parent: Option<&str>) {
        // Each a moment after the one before, so that no two have the same id.
        let created = self.when(ago) + i64::try_from(self.space.messages.len()).unwrap_or(0);
        let people: Vec<String> = self.space.people.iter().map(|w| w.webex.into()).collect();
        let read = webex_text(&WebexBody { html: Some(html), people: &people, everyone: html.contains(ALL), ..WebexBody::default() });
        self.space.say(who, created, NewText { body: read.body, mentions: read.mentions }, parent);
    }

    /// Everything in it is read, but for its last `unread` messages.
    fn read_but(mut self, unread: usize) -> Space {
        let read = self.space.messages.len().saturating_sub(unread);
        self.space.read_to = self.space.messages.get(read.saturating_sub(1)).map_or(0, |m| m.created);
        self.space
    }
}

/// The spaces of the studio, and what is kept of them on this computer.
pub(super) fn spaces(now: i64) -> (Vec<Space>, Vec<LocalChat>) {
    let story = |id: &str, title: Option<&str>, people: &[&'static Who]| Story { space: Space::new(id, title, people), now };

    let mut b = story(BAKERY, Some("Old bakery"), &[&RILEY, &ZOE, &SAM, &JUN]);
    b.say(&ZOE, 60 * 26, "<p>The keys are on my desk. The old bakery is ours from the first of the month, oven included.</p>");
    if let Some(m) = b.space.messages.last_mut() {
        m.attachments.push(shared(ROOF_FILE, ROOF_NAME, Some(1_080_598)));
    }
    b.say(
        &ZOE,
        200,
        "<p>Riley's second plan is up by the kettle. <strong>Three things</strong> to settle before the builders come:</p>\
         <ol><li>the wall of the edit room, in <em>glass or plaster</em></li><li>where the big table stands</li><li>what becomes of the oven</li></ol>",
    );
    b.answer(&ZOE, &SAM, 184, "<p>Glass! I'd like to know when it snows.</p>");
    b.say(&JUN, 171, "<p>The big table under the skylight, please. The light is flat there until eleven.</p>");
    b.say(&SAM, 140, "<p>I measured every room last night, heights too:</p>");
    if let Some(m) = b.space.messages.last_mut() {
        m.attachments.push(shared(ROOMS_FILE, ROOMS_NAME, u64::try_from(ROOMS.len()).ok()));
    }
    let asked =
        format!("<p>{}, does a trolley get through that glass wall? The door has to be <strong>90 cm</strong>, at the very least.</p>", name(&RILEY));
    b.say(&ZOE, 95, &asked);
    b.answer(&ZOE, &RILEY, 64, "<p>It slides, and it's a whole metre wide. The wall stops short of the beams, so the warm air goes round.</p>");
    let edited = b.when(61);
    if let Some(m) = b.space.messages.last_mut() {
        (m.edited, m.modified) = (Some(edited), edited);
    }
    b.say(&JUN, 33, "<p>And the oven?</p>");
    b.say(&ZOE, 12, "<p>The oven stays. It's cold, dry and fireproof: the archive goes in it.</p>");
    let bakery = b.read_but(0);

    let mut q = story(BOOTH, Some("Back room"), &[&RILEY, &SAM, &ANA]);
    q.say(&RILEY, 60 * 25, "<p>The back room has brick on three sides and the street behind the fourth. Can it be made quiet?</p>");
    q.say(
        &ANA,
        60 * 24,
        "<p>Quiet, yes. I clapped my hands in the middle of it: <strong>1.8 seconds</strong> before the room let go. It wants:</p>\
         <ul><li>wool behind the panels, 10 cm of it</li><li>a second window in front of the first</li><li>no two walls that face each other squarely</li></ul>",
    );
    q.say(&SAM, 60 * 23, "<p>My shelves have never faced anything squarely.</p>");
    q.answer(&ANA, &RILEY, 280, "<p>I've turned the back wall by six degrees. It takes a cupboard from the corridor, which nobody will miss.</p>");
    let books = format!("<p>Six is plenty. {}, bring the shelves in here: books are the best panels there are.</p>", name(&SAM));
    q.say(&ANA, 262, &books);
    let booth = q.read_but(0);

    let mut m = story(MOVING, Some("Moving day"), &[&RILEY, &ZOE, &SAM, &JUN, &OPS]);
    m.say(&OPS, 60 * 29, "<p>The lift takes 300 kg. The light table goes up in two pieces.</p>");
    m.say(&RILEY, 60 * 28, "<p>I'll take it apart the evening before, and number the screws.</p>");
    let van =
        format!("<p>{ALL}, the van is ours on <strong>Saturday from 8 to 12</strong>. One label on each box, with the name of its room, please.</p>");
    m.say(&ZOE, 41, &van);
    m.say(&JUN, 9, "<p>I have labels, two trolleys and a lemon cake.</p>");
    let moving = m.read_but(2);

    let mut s = story("sample-sam", None, &[&RILEY, &SAM]);
    s.say(&SAM, 60 * 5 + 10, "<p>Do you have the drawing of the stairs? The sofa has doubts about the landing.</p>");
    s.say(&RILEY, 60 * 5, "<p>It turns if you stand it on its end. I tried with a cardboard one.</p>");
    s.say(&SAM, 60 * 4 + 50, "<p>You built a cardboard sofa.</p>");
    s.say(&RILEY, 60 * 4 + 48, "<p>At one to ten. It's very comfortable for a pencil.</p>");
    let sam = s.read_but(0);

    let mut z = story("sample-zoe", None, &[&RILEY, &ZOE]);
    z.say(&ZOE, 60 * 7, "<p>Which white for the wall we project on? They all look the same to me, and I know they aren't.</p>");
    z.say(&RILEY, 60 * 6 + 40, "<p>The one with a drop of grey in it. Pure white makes every film look like breakfast.</p>");
    let zoe = z.read_but(0);

    let mut d = story(DELIVERIES, Some("Deliveries"), &[&RILEY, &SAM, &OPS]);
    d.say(
        &OPS,
        60 * 33,
        "<p>Expected at the bakery:</p><ul><li>Monday: the glass, four panels</li><li>Tuesday: cork for the floors</li><li>Friday: wool, and more wool</li></ul>",
    );
    d.say(&SAM, 60 * 31, "<p>I'm there on Tuesday from nine. The cork can sleep in the corridor.</p>");
    let deliveries = d.read_but(0);

    let kept = vec![
        LocalChat { chat: BAKERY.into(), favorite: true, ..LocalChat::default() },
        LocalChat { chat: DELIVERIES.into(), level: NotifyLevel::Never, ..LocalChat::default() },
    ];
    (vec![bakery, booth, moving, sam, zoe, deliveries], kept)
}
