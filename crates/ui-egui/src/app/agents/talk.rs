// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Talk, Webex or Teams command an agent asks for, in words: what the engine says it would do
//! ([`Session::agent_talk`]), each thing on a line in the interface's language, and the text that
//! goes, whole, in a place of its own. Someone is always said with their id, a stranger's name
//! being whatever they chose; and what can't be named is said, which leaves nothing to allow.
//!
//! [`Session::agent_talk`]: quatrelle_engine::Session::agent_talk

use quatrelle_engine::agents::NotHeld;
use quatrelle_engine::model::pim::talk::{ClearAfter, LATER_FAILED, MentionAll, OpenTo, TalkSource};
use quatrelle_engine::model::pim::teams::{Lobby, NotifyLevel, Presenters};
use quatrelle_engine::{AgentTalk, AgentTalkDoes as Does, AgentTalkField as Field, AgentTalkSaid as Said};

use super::voice::Held;
use super::*;
use crate::pim_dialogs::teams_meeting::choices::{lobbies, presenters};

/// `what: value`.
fn labelled(what: &str, value: &str) -> String {
    tf!("{what}: {value}", what = what, value = value)
}

/// A name and what tells it from another that is written, or reads, the same.
fn named(name: &str, id: &str) -> String {
    match (name.is_empty(), id.is_empty()) {
        (true, _) => id.to_string(),
        (false, true) => name.to_string(),
        (false, false) => tf!("“{name}” ({id})", name = name, id = id),
    }
}

/// What someone is.
fn kind(source: TalkSource) -> &'static str {
    match source {
        TalkSource::User => tl!("Person"),
        TalkSource::Group => tl!("Group"),
        TalkSource::Team => tl!("Team"),
        TalkSource::Email => tl!("E-mail"),
        TalkSource::Federated => tl!("Other server"),
        TalkSource::Guest => tl!("Guest"),
        TalkSource::Other => tl!("Unknown kind"),
    }
}

/// A text that goes, as it reads: its lines kept, what would turn it around taken out.
fn text_shown(text: &str) -> String {
    text.chars().filter(|c| !turns(*c) && (!c.is_control() || matches!(c, '\n' | '\t'))).collect()
}

fn field(f: Field, value: &str) -> String {
    let what = match f {
        Field::Name => tl!("Name"),
        Field::GroupName => tl!("Group name"),
        Field::Question => tl!("Question"),
        Field::Answer(n) => return labelled(&tf!("Answer {n}", n = n), value),
        Field::Vote => tl!("Your vote"),
        Field::File => tl!("File"),
        Field::SaveTo => return tf!("Save to {path}", path = value),
        Field::StatusMessage => tl!("Status message"),
        Field::Reaction => tl!("React"),
        Field::ReactionBack => return tf!("Take back the reaction {emoji}", emoji = value),
        Field::Link => tl!("Address"),
        Field::ThreadTitle => tl!("New title of the thread"),
        Field::ClientId => return tf!("App (client) ID: {id}", id = value),
        Field::Tenant => return tf!("Tenant: {tenant}", tenant = value),
    };
    labelled(what, value)
}

/// What a conversation or a thread tells the user of; `default`: as something else says.
fn told(level: NotifyLevel, default: &'static str) -> &'static str {
    match level {
        NotifyLevel::Default => default,
        NotifyLevel::All => tl!("All messages"),
        NotifyLevel::Mentions => tl!("Mentions only"),
        NotifyLevel::Never => tl!("Nothing"),
    }
}

/// Who comes in to a meeting without waiting, and who presents, as the calendar says it.
fn comes_in(lobby: Option<Lobby>) -> String {
    let words = lobbies().into_iter().find(|(l, _)| *l == lobby).map(|(_, w)| w);
    labelled(tl!("People outside"), words.unwrap_or_default())
}

fn presents(who: Option<Presenters>) -> String {
    let words = presenters().into_iter().find(|(p, _)| *p == who).map(|(_, w)| w);
    labelled(tl!("Who can present"), words.unwrap_or_default())
}

/// The people of the organisation, on a line, and how many more there are.
fn inside(people: &[(String, String)], more: usize) -> String {
    let who = people.iter().map(|(name, id)| named(name, id)).collect::<Vec<_>>().join(", ");
    let who = if more == 0 { who } else { format!("{who}, {}", tf!("and {n} more", n = more)) };
    tf!("Of your organization: {who}", who = who)
}

fn does(what: Does) -> String {
    let either = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
    let said = match what {
        Does::GroupJoins => tl!("Everyone in the group or team joins; people added to it later may join too"),
        Does::GuestsMayJoin => tl!("The server sends them an invitation; guests may then join with the link"),
        Does::GroupLeaves => tl!("The people who are here only through this group leave with it."),
        Does::PersonLeaves => tl!("They will no longer see its messages."),
        Does::Moderator(on) => either(on, tl!("Make a moderator"), tl!("Take back moderator rights")),
        Does::OpenByLink => tl!("Anyone with the link can join, with no account"),
        Does::Elsewhere => tl!("This conversation is on another Nextcloud server"),
        Does::Read(on) => either(on, tl!("Mark as read"), tl!("Mark as unread")),
        Does::Favorite(on) => either(on, tl!("Add to Favorites"), tl!("Remove from Favorites")),
        Does::Notify(level) => return labelled(tl!("Notifications"), told(level, tl!("Default"))),
        Does::NotifyThread(level) => return labelled(tl!("Thread notifications"), told(level, tl!("Same as the conversation"))),
        Does::Calls(on) => return labelled(tl!("Notifications of calls"), either(on, tl!("On"), tl!("Off"))),
        Does::Archived(on) => either(on, tl!("Archive"), tl!("Unarchive")),
        Does::Pin(on) => either(on, tl!("Pin"), tl!("Unpin")),
        Does::Unremind => tl!("Remove the reminder"),
        Does::Anonymous => tl!("Anonymous poll"),
        Does::Multiple => tl!("Several answers allowed"),
        Does::VoteBack => tl!("Take my vote back"),
        Does::PollEnds => tl!("End this poll? Nobody will be able to vote any more."),
        Does::PollEnded => tl!("This poll has ended"),
        Does::Clears => tl!("Its messages will be deleted for all its participants."),
        Does::Leaves => tl!("You will no longer receive its messages. To come back, you will have to be invited again."),
        Does::Deletes => tl!("It will be deleted for all its participants: its messages will be lost for everyone."),
        Does::DeletesMessage => tl!("It will be deleted for everyone in this conversation."),
        Does::NoDescription => tl!("The description is taken off"),
        Does::Status(kind) => return labelled(tl!("Status"), crate::panes::talk::status::own_word(kind)),
        Does::ClearAfter(after) => {
            let after = match after {
                ClearAfter::Never => return tl!("Don't clear").to_string(),
                ClearAfter::Today => tl!("Today").to_string(),
                ClearAfter::Week => tl!("This week").to_string(),
                ClearAfter::Minutes(1) => tl!("1 minute").to_string(),
                ClearAfter::Minutes(60) => tl!("1 hour").to_string(),
                ClearAfter::Minutes(n) if n % 60 == 0 => tf!("{n} hours", n = n / 60),
                ClearAfter::Minutes(n) => tf!("{n} minutes", n = n),
            };
            return labelled(tl!("Clear after"), &after);
        }
        Does::OpensBrowser => tl!("Open in browser"),
        Does::OpensFile => tl!("Open with the system's app"),
        Does::Silent => tl!("No one is notified"),
        Does::NotifiesAgain => tl!("People are notified of it again"),
        Does::MayHaveGone => tl!(LATER_FAILED),
        Does::Guests(on) => either(on, tl!("Guests can join with the link"), tl!("Guests will no longer be able to join.")),
        Does::PasswordSet(on) => either(on, tl!("A password is set (not shown here)"), tl!("The password is taken off")),
        Does::ReadOnly(on) => either(on, tl!("No one can write or call"), tl!("Everyone can write and call again")),
        Does::Lobby(on) => either(on, tl!("Only moderators come in"), tl!("Everyone can come in")),
        Does::Expire(0) => tl!("Messages no longer disappear"),
        Does::Expire(secs) => return tf!("Messages disappear after {time}", time = crate::panes::talk::rules::lasting(secs)),
        Does::MentionAll(MentionAll::Moderators) => tl!("Only moderators write @all"),
        Does::MentionAll(MentionAll::Everyone) => tl!("Everyone can write @all"),
        Does::OpenTo(OpenTo::Participants) => tl!("Only its participants can find it"),
        Does::OpenTo(OpenTo::Users) => tl!("Any user of this server can find and join it"),
        Does::OpenTo(OpenTo::Everyone) => tl!("Any user of this server can find and join it, guest accounts too"),
        Does::Joins => tl!("You become a participant, and the others see it"),
        Does::WithPassword => tl!("With a password (not shown here)"),
        Does::OpensNote => tl!("A conversation with yourself is opened, or made"),
        Does::RenamesThread => tl!("The thread is renamed for everyone in this conversation"),
        Does::TellsEveryone => tl!("Everyone in this space is notified"),
        Does::Outsider => tl!("This person is outside your organization"),
        Does::OutsidersHere => tl!("Someone in this conversation is outside your organisation"),
        Does::MoreMembers(n) => return tf!("Only {n} members are known: others may be outside your organisation", n = n),
        Does::MayBeInWebex => tl!("Not confirmed: it may be in Webex"),
        Does::Unchecked => tl!("Your organization's antivirus couldn't check this file"),
        Does::OpensInWebex => tl!("Open in Webex"),
        Does::CallsInWebex => tl!("Call in Webex"),
        Does::UseWebex(on) => either(on, tl!("Use Webex messaging"), tl!("Stop using Webex messaging")),
        Does::SignsOut => tl!("Sign out of Webex"),
        Does::SignsOutOfTeams => tl!("Sign out of Teams"),
        Does::CopyDeleted => tl!("The copy of your messages kept on this computer is deleted too, with your favorites and what you have read."),
        Does::Loses(1) => tl!("1 message not sent yet will be lost"),
        Does::Loses(n) => return tf!("{n} messages not sent yet will be lost", n = n),
        Does::LosesNotKept(n) => return crate::panes::webex::lost_anyway(n),
        Does::Unmutes => tl!("Unmute"),
        Does::Restores => tl!("Restore"),
        Does::UnreadFrom => tl!("Mark unread from here"),
        Does::Hides(on) => either(on, tl!("Hide"), tl!("Show again")),
        Does::OpensInTeams => tl!("Open in Teams"),
        Does::CallsInTeams(video) => return labelled(tl!("Open in Teams"), either(video, tl!("Video call"), tl!("Audio call"))),
        Does::Accepts => tl!("Their links and files come on, and they can be answered"),
        Does::SharesOutside => {
            tl!("The files are shared from your OneDrive with people outside your organization, whom OneDrive may add to it as guests")
        }
        Does::MayBeInTeams => tl!("This message may already be in Teams"),
        Does::SendsRequest => tl!("They may have to accept in Teams before they can answer"),
        Does::GuestMustSwitch => tl!("They must switch to your organization in Teams to see this conversation"),
        Does::NoDomain => tl!("Their organization has no domain of its own"),
        Does::ColleaguesName => tl!("They have the name of someone you know, at another address"),
        Does::OwnDomain => tl!("Their address is at your organization's domain, but they aren't in your organization"),
        Does::OpensMail => tl!("An e-mail opens for you to look over: nothing is sent"),
        Does::UseTeams(on) => return labelled(tl!("Use Teams in Quatrelle"), either(on, tl!("On"), tl!("Off"))),
        Does::FilesOutside(on) => return labelled(tl!("Send files to people outside my organization"), either(on, tl!("On"), tl!("Off"))),
        Does::DeletesMeeting => tl!("The Teams meeting is deleted"),
        Does::OnlyReads => tl!("This only reads who comes in: nothing changes"),
        Does::MeetingsToCome => tl!("For every Teams meeting made from now on"),
    };
    said.to_string()
}

/// What `asked` would do, in words, its times said by `when`; `held`, the sound it would send.
pub(super) fn in_words(asked: &AgentTalk, held: Option<&Held>, when: impl Fn(i64) -> String) -> About {
    let mut about = About { params: asked.params.clone(), unnamed: !asked.named(), ..About::default() };
    for said in &asked.said {
        let line = match said {
            Said::Account(email) => tf!("Account: {email}", email = email),
            Said::Room { name, id, people } => {
                let line = labelled(tl!("Conversation"), &named(name, id));
                match people {
                    Some(n) => format!("{line} · {}", tf!("Participants: {n}", n = n)),
                    None => line,
                }
            }
            Said::Who { source, name, id } => labelled(kind(*source), &named(name, id)),
            Said::Message { line, source, name, id, answered } => {
                let from = match source {
                    TalkSource::Guest => tf!("{name} (guest)", name = named(name, id)),
                    _ => named(name, id),
                };
                if *answered {
                    tf!("In answer to {from}: “{text}”", from = from, text = line)
                } else {
                    tf!("Message from {from}: “{text}”", from = from, text = line)
                }
            }
            Said::Thread { title, id } => tf!("In the thread “{title}” (no. {number})", title = title, number = id),
            Said::NewThread(title) => tf!("Starts a thread called “{title}”", title = title),
            Said::Meeting { name, start } => tf!("Event: “{name}”, {when}", name = name, when = when(*start)),
            Said::Invitation { inviter, room, server } => {
                tf!("{inviter} invites you to {room} ({server})", inviter = inviter, room = room, server = server)
            }
            Said::Caller { name, guest: false } => tf!("{name} is calling you", name = name),
            Said::Caller { name, guest: true } => tf!("{name} (guest) is calling you", name = name),
            Said::Field(f, value) => field(*f, value),
            Said::Remind(at) => labelled(tl!("Reminder"), &when(*at)),
            Said::SentAt(at) => tf!("Will be sent {when}", when = when(*at)),
            Said::MutedUntil(at) => labelled(tl!("Mute"), &tf!("until {when}", when = when(*at))),
            Said::LobbyUntil(at) => tf!("Only moderators come in, until {when}", when = when(*at)),
            Said::InAnswer(text) => tf!("In answer to “{text}”", text = text),
            Said::Was(text) => tf!("In place of: “{text}”", text = text),
            Said::NotSent(text) => tf!("This message will not be sent: “{text}”", text = text),
            Said::Text(text) => {
                about.texts.push(text_shown(text));
                continue;
            }
            Said::Does(what) => does(*what),
            Said::MembersUnread { allowed: false } => tl!(
                "The members of this conversation aren't known yet, so this can't be allowed: open it once in Quatrelle, then let the agent ask again"
            )
            .to_string(),
            Said::MembersUnread { allowed: true } => {
                tl!("The members of this conversation aren't known yet: some may be outside your organisation").to_string()
            }
            Said::Outside { name, id } => tf!("Outside your organization: {who}", who = named(name, id)),
            Said::Inside { people, more } => inside(people, *more),
            Said::PeopleUnsaid { allowed: false } => tl!("Teams doesn't say who is in this conversation, so this can't be allowed").to_string(),
            Said::PeopleUnsaid { allowed: true } => tl!("Teams doesn't say who else is here").to_string(),
            Said::NoAddress { name, allowed: false } => tf!("Teams gives no address for {name}, so this can't be allowed", name = name),
            Said::NoAddress { name, allowed: true } => tf!("Teams gives no address for {name}", name = name),
            Said::Stranger { allowed: false } => tl!("You haven't accepted this person yet: until you do, this can't be allowed").to_string(),
            Said::Stranger { allowed: true } => tl!("You haven't accepted this person yet").to_string(),
            Said::FilesStay => crate::conversations::files_stay().to_string(),
            // What only a mail has (its signature, its server's word) is said of no one.
            Said::Careful(w) => match crate::conversations::careful(w) {
                Some(said) => said,
                None => continue,
            },
            Said::Lobby(lobby) => comes_in(*lobby),
            Said::Presenters(who) => presents(*who),
            Said::Calendar { name, account } => labelled(tl!("Calendar"), &named(name, account)),
            Said::PictureFrom(url) => tf!("Load a picture from {address}", address = url),
            Said::Unknown(what) => tf!("Not found: {name}", name = what),
        };
        if said.refuses() && about.why.is_none() {
            about.why = Some(super::described::one_line(&line));
        }
        about.lines.push(line);
    }
    // The sound: what it weighs, once it is here to be sent.
    if let Some(held) = held {
        let (line, ready) = match held.made() {
            None => (tl!("Loading…").to_string(), false),
            Some(Ok(h)) => (labelled(tl!("Size"), &crate::widgets::human_size(usize::try_from(h.size()).unwrap_or(usize::MAX))), true),
            Some(Err(NotHeld::Unreadable)) => (tl!("The file couldn't be read").to_string(), false),
            Some(Err(NotHeld::NotAVoice)) => (tl!("This isn't a WAV file of at most 25 MB").to_string(), false),
        };
        about.lines.push(line);
        about.waits = !ready;
    }
    about
}
