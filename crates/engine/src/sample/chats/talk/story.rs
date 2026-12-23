// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the studio says to each other in the sample's Talk: the same week as its mail (the
//! storyboard review of Thursday, the sound mix, the festival's poster), every word written here.

use quatrelle_model::pim::talk::{Place, RichObject, TalkLater, TalkMember, TalkPoll, TalkRole, TalkRoom, TalkSource};
use quatrelle_model::pim::teams::{Attachment, ChatKind, ChatMessage, Fresh, Sender};

use super::super::art;
use super::super::cast::{ANA, JUN, RILEY, SAM, Who, ZOE};
use super::{Room, poll_object, status_of};

/// The files shared, by their path on the made-up server.
pub(super) const ROOFTOP_PATH: &str = "Talk/rooftop-at-dusk.png";
pub(super) const TUNE_PATH: &str = "Talk/the-ending-hummed.wav";
pub(super) const SHOTS_PATH: &str = "Talk/shot-list-v3.csv";
pub(super) const PROOF_PATH: &str = "Talk/festival-poster-proof.pdf";
/// The number of the rooftop's file, which its preview is asked by.
pub(super) const ROOFTOP_FILE: &str = "4101";

/// The number of the film's poll.
const POLL: i64 = 71;

/// The conversation of the whole film, the one to open first.
pub(in crate::sample) const FILM: &str = "shortfilm";

/// The rooms as they are written, message after message.
struct Story {
    rooms: Vec<Room>,
    /// The number of the last message.
    last: i64,
    /// Seconds since 1970.
    now: i64,
}

fn guest(name: &str) -> Sender {
    Sender::Guest { id: "guest-printshop".into(), name: name.into() }
}

fn file(id: &str, name: &str, path: &str, mime: &str, size: usize) -> RichObject {
    RichObject {
        key: "file".into(),
        kind: "file".into(),
        id: id.into(),
        name: name.into(),
        // The browser has no folder to put it in: without a path, its card doesn't offer to open it.
        path: (!cfg!(target_arch = "wasm32")).then(|| path.into()),
        mime: Some(mime.into()),
        size: u64::try_from(size).ok(),
        ..RichObject::default()
    }
}

impl Story {
    /// A new room; what is said next is said in it.
    fn room(&mut self, token: &str, name: &str, kind: ChatKind, people: &[(&Who, TalkRole)]) {
        let mut room = Room::default();
        let mine = people.iter().find(|(w, _)| w.id == RILEY.id).map(|(_, r)| *r);
        let peer = people.iter().map(|(w, _)| *w).find(|w| w.id != RILEY.id).filter(|_| kind == ChatKind::OneOnOne);
        room.info = TalkRoom {
            token: token.into(),
            name: name.into(),
            participant_type: match mine {
                Some(TalkRole::Owner) => 1,
                Some(TalkRole::Moderator) => 2,
                _ => 3,
            },
            can_leave: kind != ChatKind::NoteToSelf,
            can_delete: matches!(mine, Some(TalkRole::Owner)) && kind == ChatKind::Group,
            notify_calls: true,
            others_counted: Some(kind != ChatKind::NoteToSelf),
            peer: peer.map(|w| w.id.into()),
            status: peer.and_then(|w| status_of(w.id)),
            kind,
            ..TalkRoom::default()
        };
        room.add_people(people);
        self.rooms.push(room);
    }

    /// Said `ago` minutes before now, in the room begun last; its number.
    fn put(&mut self, who: Sender, ago: i64, text: &str, objects: Vec<RichObject>, place: &Place) -> i64 {
        self.last += 1;
        let created = (self.now - ago * 60) * 1000;
        if let Some(room) = self.rooms.last_mut() {
            room.say(self.last, who, created, text, objects, place);
        }
        self.last
    }

    fn say(&mut self, who: &Who, ago: i64, text: &str) -> i64 {
        self.put(who.in_talk(), ago, text, Vec::new(), &Place::default())
    }

    fn answer(&mut self, to: i64, who: &Who, ago: i64, text: &str) -> i64 {
        self.put(who.in_talk(), ago, text, Vec::new(), &Place::answering(Some(to)))
    }

    fn react(&mut self, message: i64, emoji: &str, people: &[&Who]) {
        let id = message.to_string();
        if let Some(room) = self.rooms.last_mut() {
            room.reacted.extend(people.iter().map(|w| (id.clone(), emoji.to_string(), w.in_talk())));
            room.count_reactions(&id);
        }
    }

    /// The user has read up to `mine`, and the others up to `theirs`.
    fn read(&mut self, mine: i64, theirs: i64) {
        if let Some(room) = self.rooms.last_mut() {
            let i = &mut room.info;
            (i.last_read, i.last_common_read, i.read_by_others) = (mine, theirs, theirs);
        }
    }

    fn last_room(&mut self, change: impl FnOnce(&mut Room)) {
        if let Some(room) = self.rooms.last_mut() {
            change(room);
        }
    }
}

/// The next Thursday at 9 in the morning, local time, for `offset` seconds east of UTC.
fn thursday_morning(now: i64, offset: i64) -> i64 {
    let today = (now + offset).div_euclid(86_400);
    // 1970-01-01 was a Thursday.
    let morning = |day: i64| day * 86_400 + 9 * 3_600 - offset;
    let thursday = today + (-today).rem_euclid(7);
    if morning(thursday) > now { morning(thursday) } else { morning(thursday + 7) }
}

/// The rooms of the studio, and the number of their last message.
pub(super) fn rooms(now: i64, offset: i64) -> (Vec<Room>, i64) {
    let mut s = Story { rooms: Vec::new(), last: 20_100, now };
    film(&mut s, offset);
    s.room("zoepark", ZOE.name, ChatKind::OneOnOne, &[(&RILEY, TalkRole::Owner), (&ZOE, TalkRole::Owner)]);
    s.say(&ZOE, 60 * 5, "Hi! Has the print shop sent the proof yet?");
    let proof = s.say(&RILEY, 60 * 4 + 40, "Yes, it just came. The blacks look rich; I'll read it again before I approve it.");
    s.react(proof, "👍", &[&ZOE]);
    s.say(&ZOE, 26, "The animatic is in good shape 🎬 I've just written to you about Thursday.");
    s.read(proof, proof);

    s.room(
        "soundmix",
        "Sound mix",
        ChatKind::Group,
        &[(&ANA, TalkRole::Owner), (&RILEY, TalkRole::User), (&ZOE, TalkRole::User), (&SAM, TalkRole::User)],
    );
    let mix = s.say(&ANA, 60 * 26, "Version 3 is on the shared drive: the music sits lower under the dialogue, and the rain is in.");
    s.last_room(|r| r.pinned = vec![mix.to_string()]);
    let title = Place { title: Some("Café scene: when the rain starts".into()), ..Place::default() };
    let rain = s.put(ZOE.in_talk(), 60 * 25 + 50, "Could the rain start a second before the door opens?", Vec::new(), &title);
    let inside = Place { thread: Some(rain), ..Place::default() };
    s.put(ANA.in_talk(), 60 * 25 + 45, "Yes. I'd bring it in under the last line, very low, and open it up with the door.", Vec::new(), &inside);
    s.put(SAM.in_talk(), 60 * 25 + 40, "I can give you twelve more frames on the door, if that helps.", Vec::new(), &inside);
    s.last_room(|r| r.threads.iter_mut().for_each(|t| t.fresh = Fresh::Some));
    let listen = s.say(&RILEY, 60 * 25 + 30, "Listening to it tonight. Is tomorrow at 11 in the lab still good for you?");
    let lab = s.answer(listen, &ANA, 60 * 25, "Yes! The invitation is in your mailbox.");
    s.react(lab, "🎧", &[&RILEY, &ZOE]);
    s.read(lab, lab);

    s.room("festposter", "Festival poster", ChatKind::Public, &[(&RILEY, TalkRole::Owner), (&JUN, TalkRole::User), (&SAM, TalkRole::User)]);
    s.last_room(|r| {
        r.people.push(TalkMember {
            attendee: 90,
            source: TalkSource::Guest,
            id: "guest-printshop".into(),
            name: "Print Shop".into(),
            role: Some(TalkRole::Guest),
            me: false,
        });
        r.info.description = "Order 4471: 40 copies in A2, matte.".into();
    });
    let size = crate::sample::sample_pdf().len();
    let shared = file("4104", "festival-poster-proof.pdf", PROOF_PATH, "application/pdf", size);
    s.put(guest("Print Shop"), 60 * 5 + 2, "Hello! Here is the proof for order 4471, on 170 gsm matte.", vec![shared], &Place::default());
    let square = s.say(&JUN, 60 * 4, "The square version for the festival's page is coming from me, by tonight.");
    s.react(square, "🙌", &[&RILEY]);
    s.put(guest("Print Shop"), 33, "@\"riley\", if it is approved by 5 pm the posters leave here on Friday.", Vec::new(), &Place::default());
    s.read(square, square);

    s.room("junwatanabe", JUN.name, ChatKind::OneOnOne, &[(&RILEY, TalkRole::Owner), (&JUN, TalkRole::Owner)]);
    s.say(&JUN, 60 * 27, "The fox's three-quarter view still fights me. Can I borrow you for ten minutes?");
    let tea = s.say(&RILEY, 60 * 27 - 6, "Come over, I have tea.");
    let thanks = s.say(&JUN, 60 * 26, "That did it: the ears were too far apart. Thank you!");
    s.react(tea, "🍵", &[&JUN]);
    s.react(thanks, "🦊", &[&RILEY]);
    s.read(thanks, thanks);

    s.room("mynotes", "My notes", ChatKind::NoteToSelf, &[(&RILEY, TalkRole::Owner)]);
    s.say(&RILEY, 60 * 50, "Fox turnarounds: a longer tail in the side view.");
    let note = s.say(&RILEY, 60 * 30, "For Thursday:\n- frames 4 to 7, printed\n- the colour key\n- **both** endings");
    s.read(note, 0);

    s.rooms.iter_mut().for_each(Room::sum_up);
    (s.rooms, s.last)
}

/// The film's own conversation, the fullest.
fn film(s: &mut Story, offset: i64) {
    let people = [(&ZOE, TalkRole::Owner), (&RILEY, TalkRole::Moderator), (&ANA, TalkRole::User), (&JUN, TalkRole::User), (&SAM, TalkRole::User)];
    s.room(FILM, "Short film", ChatKind::Group, &people);
    s.last_room(|r| {
        r.info.favorite = true;
        r.info.description = "Eight minutes, a fox and a lantern. Festival deadline in March.".into();
    });
    let locked = s.say(&ZOE, 60 * 28, "Act two is locked! From here on we only polish. Thank you, all of you: it **breathes** now.");
    s.react(locked, "🎉", &[&SAM, &JUN, &RILEY, &ANA]);
    s.react(locked, "❤️", &[&JUN, &ANA]);

    // A thread, apart from the rest, with its poll: everyone but the user has voted at first.
    let title = Place { title: Some("The ending, for Thursday".into()), ..Place::default() };
    let ending = s.put(ZOE.in_talk(), 60 * 27, "Two endings, one fox. What do we show at the review?", Vec::new(), &title);
    let inside = Place { thread: Some(ending), ..Place::default() };
    s.put(JUN.in_talk(), 60 * 26 + 40, "If she looks back, I need two more days on the eyes. I'd love to.", Vec::new(), &inside);
    s.put(ANA.in_talk(), 60 * 26 + 10, "And I have a tune for it already. I'll hum it to you.", Vec::new(), &inside);
    let question = "Which ending do we show on Thursday?";
    s.last_room(|r| {
        r.polls.push(TalkPoll {
            id: POLL,
            question: question.into(),
            options: vec!["The fox looks back".into(), "The lantern goes out".into(), "Both of them".into()],
            votes: Some(vec![1, 0, 4]),
            voters: Some(5),
            author: ZOE.in_talk(),
            max_votes: 1,
            mine: vec![2],
            details: vec![(0, JUN.in_talk()), (2, ZOE.in_talk()), (2, SAM.in_talk()), (2, ANA.in_talk()), (2, RILEY.in_talk())],
            ..TalkPoll::default()
        });
    });
    s.put(ZOE.in_talk(), 60 * 2 + 10, "{object}", vec![poll_object(POLL, question)], &inside);
    let tune = file("4103", "the-ending-hummed.wav", TUNE_PATH, "audio/wav", art::tune_wav().len());
    let hummed = s.put(ANA.in_talk(), 47, "", vec![tune], &inside);
    s.last_room(|r| r.messages.iter_mut().filter(|m| m.id == hummed.to_string()).for_each(as_voice));

    let shots = file("4102", "shot-list-v3.csv", SHOTS_PATH, "text/csv", art::SHOTS.len());
    s.put(SAM.in_talk(), 60 * 3 + 5, "The shot list, with scenes 4 to 7 numbered again.", vec![shots], &Place::default());

    let ask = s.say(&ZOE, 96, "@\"riley\" could you bring the new frames for scenes 4 to 7 on Thursday? Sam has the small screening room from 2 pm.");
    s.react(ask, "🎬", &[&SAM]);
    let bring = s.say(&RILEY, 90, "Of course: printed, with the colour key beside them.");
    s.react(bring, "👍", &[&ZOE]);

    let (width, height) = art::ROOFTOP;
    let rooftop = RichObject {
        preview: true,
        width: Some(width),
        height: Some(height),
        ..file(ROOFTOP_FILE, "rooftop-at-dusk.png", ROOFTOP_PATH, "image/png", 1_080_598)
    };
    let dusk = s.put(JUN.in_talk(), 14, "The rooftop at dusk, final colours!", vec![rooftop], &Place::default());
    s.react(dusk, "😍", &[&ZOE, &SAM, &RILEY, &ANA]);
    s.react(dusk, "👏", &[&ZOE, &SAM]);
    let page = s.answer(dusk, &RILEY, 6, "That's the one, @\"jun\"! Full size for the festival?");
    s.read(page, page);

    let later = TalkLater {
        id: "20099".into(),
        text: "Good morning! Storyboard review at 2 pm, small screening room. Bring your notes 🎬".into(),
        at: thursday_morning(s.now, offset),
        ..TalkLater::default()
    };
    s.last_room(|r| r.laters.push(later));
}

/// The sound `m` shares is a voice message.
fn as_voice(m: &mut ChatMessage) {
    for a in &mut m.attachments {
        if let Attachment::Shared { voice, audio, .. } = a {
            (*voice, *audio) = (true, true);
        }
    }
}
