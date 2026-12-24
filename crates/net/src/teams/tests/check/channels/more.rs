// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the channel check learns besides each channel's first page: the listing's order against
//! each thread's newest message, the end a cut expansion keeps, a second page, the permissions a
//! renewal says again, the user among the members, and a channel's folder. Each with both of
//! Graph's answers, and what a refusal of it leaves of the rest.

use super::*;

/// The check on `two_teams`, with these rules.
fn with(rules: ChannelRules) -> Vec<String> {
    check_of(FakeTeams { channel_rules: rules, ..two_teams() })
}

/// The check on these teams.
fn check_of(teams: FakeTeams) -> Vec<String> {
    let (r, lines) = channel_check(&serve_teams(teams), &opts());
    r.unwrap();
    lines
}

/// A line of the check whose refusal must leave the others: every line is there, the last ones too.
fn all_there(lines: &[String]) {
    assert_eq!(lines.len(), STARTS.len(), "{lines:#?}");
    for (l, s) in lines.iter().zip(STARTS) {
        assert!(l.starts_with(s), "{s:?} expected, {l:?} said: {lines:#?}");
    }
}

/// A channel of `n` threads of `replies` replies each, an hour apart, the user its only member.
fn long_channel(id: &str, n: i64, replies: i64) -> FakeChannel {
    let mut c = FakeChannel::new(id, "Long", vec![FakeMember::new(me())]);
    let thread =
        |i: i64| FakeThread::new(post(i * 60, Some(ME), "<p>x</p>"), (1..=replies).map(|r| post(i * 60 + r, Some(ME), "<p>y</p>")).collect());
    c.threads = (0..n).map(thread).collect();
    c
}

fn one_team(channels: Vec<FakeChannel>) -> FakeTeams {
    FakeTeams { teams: vec![FakeTeam::new("t-1", "T", channels)], ..two_teams() }
}

const FOLLOWS: &str = "the listing follows the threads' newest message:";

#[test]
fn the_listing_is_compared_with_each_threads_newest_message() {
    let lines = with(ChannelRules::default());
    let said = "yes (out of order 0 of 2), their newest change: yes (out of order 0 of 2); threads left out 0";
    assert_eq!(line(&lines, FOLLOWS), format!("{FOLLOWS} {said}"));
    // Listed by the roots alone: the first thread, whose reply is newer than the second's, stays last.
    let lines = with(ChannelRules { by_activity: false, ..ChannelRules::default() });
    let said = "no (out of order 1 of 2), their newest change: no (out of order 1 of 2); threads left out 0";
    assert_eq!(line(&lines, FOLLOWS), format!("{FOLLOWS} {said}"));
    // An old message edited brings its thread up: in the order of the changes, not of the messages.
    let mut t = two_teams();
    t.teams[0].channels[0].threads[1].root.modified = at(18);
    let said = "no (out of order 1 of 2), their newest change: yes (out of order 0 of 2); threads left out 0";
    assert_eq!(line(&check_of(t), FOLLOWS), format!("{FOLLOWS} {said}"));
    // Whose replies are cut has perhaps a newer one: not compared.
    let lines = with(ChannelRules { expand_cap: 1, by_activity: false, ..ChannelRules::default() });
    let said = "yes (out of order 0 of 1), their newest change: yes (out of order 0 of 1); threads left out 2";
    assert_eq!(line(&lines, FOLLOWS), format!("{FOLLOWS} {said}"));
    // No two threads in a channel: nothing is claimed.
    let lines = check_of(one_team(vec![long_channel(CH1, 1, 2)]));
    assert_eq!(line(&lines, FOLLOWS), format!("{FOLLOWS} not known (no channel with two threads to compare); threads left out 0"));
}

#[test]
fn a_cut_expansion_says_which_end_it_keeps() {
    assert_eq!(line(&with(ChannelRules::default()), "cut replies:"), "cut replies: not tried (no thread whose replies were cut)");
    // Whatever order the replies route lists them in.
    for replies_oldest_first in [false, true] {
        let rules = |expand_newest| ChannelRules { expand_cap: 1, expand_newest, replies_oldest_first, ..ChannelRules::default() };
        let said = "cut replies: the newest kept 2, the oldest kept 0, neither 0 (threads read 2, refused 0)";
        assert_eq!(line(&with(rules(true)), "cut replies:"), said);
        let said = "cut replies: the newest kept 0, the oldest kept 2, neither 0 (threads read 2, refused 0)";
        assert_eq!(line(&with(rules(false)), "cut replies:"), said);
    }
    // A refusal is said, and the next thread is read all the same.
    let mut t = FakeTeams { channel_rules: ChannelRules { expand_cap: 1, ..ChannelRules::default() }, ..two_teams() };
    t.fail_next.insert("channelReplies".into(), 1);
    let lines = check_of(t);
    let said = "cut replies: the newest kept 1, the oldest kept 0, neither 0 (threads read 1, refused 1; why: 500 InternalServerError 1)";
    assert_eq!(line(&lines, "cut replies:"), said);
    all_there(&lines);
}

#[test]
fn a_second_page_is_asked_of_one_channel() {
    let second = "a second page of messages:";
    assert_eq!(line(&with(ChannelRules::default()), second), format!("{second} not tried (no channel with more than a page)"));
    let long = || one_team(vec![long_channel(CH1, 53, 1), long_channel(CH2, 60, 0)]);
    let server = serve_teams(long());
    let (_, lines) = channel_check(&server, &opts());
    assert_eq!(line(&lines, second), format!("{second} yes (threads 3, on the first page too 0, replies expanded 3)"));
    // The two channels' pages, the second of the first, and the largest again without its replies.
    assert_eq!(hits(&server, "channelMessages"), 4);
    // The link is refused.
    let lines = check_of(FakeTeams { channel_rules: ChannelRules { refuse_next: true, ..ChannelRules::default() }, ..long() });
    assert_eq!(line(&lines, second), format!("{second} no (400 BadRequest)"));
    all_there(&lines);
    // It brings the first page again.
    let lines = check_of(FakeTeams { repeat_page: Some("channelMessages"), ..long() });
    assert_eq!(line(&lines, second), format!("{second} yes (threads 50, on the first page too 50, replies expanded 50)"));
}

#[test]
fn a_renewal_says_its_permissions_again_or_not() {
    let server = serve_teams(two_teams());
    let renewal = |renew: Option<Box<dyn Fn() -> crate::Result<String>>>| {
        let (r, lines) = channel_check(&server, &ChannelCheck { renew, ..opts() });
        r.unwrap();
        all_there(&lines);
        line(&lines, "after a renewal, permissions granted:").strip_prefix("after a renewal, permissions granted: ").unwrap().to_string()
    };
    let all = "Team.ReadBasic.All yes, Channel.ReadBasic.All yes, ChannelMessage.Read.All yes, ChannelMember.Read.All yes, ChannelMessage.Send yes, ChannelMessage.ReadWrite yes";
    assert_eq!(renewal(Some(Box::new(|| Ok(granted_all())))), all);
    // Some are no longer said, or none is.
    let lost = "Team.ReadBasic.All yes, Channel.ReadBasic.All no, ChannelMessage.Read.All no, ChannelMember.Read.All no, ChannelMessage.Send no, ChannelMessage.ReadWrite no";
    assert_eq!(renewal(Some(Box::new(|| Ok("User.Read Team.ReadBasic.All".into())))), lost);
    assert_eq!(renewal(Some(Box::new(|| Ok(String::new())))), "not said by the sign-in");
    // Refused, or not answered: by its code, never Microsoft's words, and the check goes on.
    let refused = |text: &'static str| renewal(Some(Box::new(move || Err(NetError::Auth(text.into())))));
    assert_eq!(refused("Microsoft Teams: AADSTS65001: ana@contoso.example has not consented to 'Quatrelle'."), "no renewal (AADSTS65001)");
    assert_eq!(refused("Microsoft Teams: ana@contoso.example is refused"), "no renewal (sign-in)");
    assert_eq!(renewal(Some(Box::new(|| Err(NetError::Closed("HTTP 503".into()))))), "no renewal (503)");
    assert_eq!(renewal(None), "not tried (the sign-in gave nothing to renew it with)");
}

#[test]
fn the_user_is_looked_for_among_the_members() {
    let among = |lines: &[String]| line(lines, "channel members:").rsplit_once("; you among them: ").unwrap().1.to_string();
    assert_eq!(among(&with(ChannelRules::default())), "standard 1 of 1, others 2 of 2");
    assert_eq!(among(&with(ChannelRules { members_without_me: true, ..ChannelRules::default() })), "standard 0 of 1, others 0 of 2");
    // A shared channel can leave out who comes to it by their team: said apart.
    let mut t = two_teams();
    t.teams[1].channels[0].members.remove(0);
    assert_eq!(among(&check_of(t)), "standard 1 of 1, others 1 of 2");
    // A list refused, or not read to its end, doesn't say who isn't in it.
    let mut t = two_teams();
    t.teams[0].channels[0].members = (0..40).map(|i| FakeMember::new(FakeUser::new(&format!("u-{i}"), "P"))).collect();
    t.teams[0].channels[1].forbid_members = true;
    t.channel_rules.members_page = 1;
    assert_eq!(among(&check_of(t)), "standard 0 of 0, others 1 of 1");
}

#[test]
fn a_channels_folder_is_on_the_organisations_sharepoint_or_not() {
    let folder = |lines: &[String]| line(lines, "a channel's folder:").strip_prefix("a channel's folder: ").unwrap().to_string();
    let own = "yes (host: this organisation's SharePoint yes; its files listed: yes)";
    let server = serve_teams(two_teams());
    let (_, lines) = channel_check(&server, &opts());
    assert_eq!(folder(&lines), own);
    // The standard channel's, whichever comes first; one file of it asked for.
    let asks = teams_of(&server).channel_asks;
    assert_eq!(asks.iter().filter(|(r, _)| r == "channelFolder").collect::<Vec<_>>(), [&("channelFolder".to_string(), CH1.to_string())]);
    assert_eq!((hits(&server, "folderItems"), hits(&server, "drive")), (1, 1));
    let mut t = two_teams();
    t.teams.reverse();
    let server = serve_teams(t);
    let (_, lines) = channel_check(&server, &opts());
    assert_eq!(folder(&lines), own);
    assert!(teams_of(&server).channel_asks.contains(&("channelFolder".into(), CH1.into())));

    // Another organisation's, or an address that isn't one, or could be read as two.
    let at = |host: &'static str| folder(&with(ChannelRules { folder_host: host, ..ChannelRules::default() }));
    assert_eq!(at("contoso-my.sharepoint.com"), own);
    for not in [
        "fabrikam.sharepoint.com",
        "contoso.sharepoint.com.evil.example",
        "contoso.sharepoint.com@evil.example",
        "evil.example/contoso.sharepoint.com",
    ] {
        assert_eq!(at(not), "yes (host: this organisation's SharePoint no; its files listed: yes)", "{not}");
    }
    assert_eq!(at("contoso.sharepoint.com\\@evil.example"), "yes (host: this organisation's SharePoint not known; its files listed: yes)");
    // Without a OneDrive of the user's, their organisation's name isn't known.
    let lines = check_of(FakeTeams { drive: None, ..two_teams() });
    assert_eq!(folder(&lines), "yes (host: this organisation's SharePoint not known; its files listed: yes)");

    // The folder is there, what it holds is refused.
    let lines = with(ChannelRules { forbid_folder_items: true, ..ChannelRules::default() });
    assert_eq!(folder(&lines), "yes (host: this organisation's SharePoint yes; its files listed: no (403 accessDenied))");
    all_there(&lines);
    // One channel has none yet: the next one's. None has: said, and the check goes on.
    let mut t = two_teams();
    t.teams[0].channels[0].no_folder = true;
    let first = "; channels refused before it 1, why: 404 NotFound 1)";
    assert_eq!(folder(&check_of(t.clone())), own.replace(')', first));
    t.teams[0].channels[1].no_folder = true;
    t.teams[1].channels[0].no_folder = true;
    let lines = check_of(t);
    assert_eq!(folder(&lines), "no (channels asked 3; why: 404 NotFound 3)");
    all_there(&lines);
    assert_eq!(folder(&check_of(teams_with(Vec::new()))), "not tried (no channel)");
}

/// However many channels, threads cut and folders missing, the check asks for no more than three
/// threads' other replies, one second page and three folders (then one file of the folder given and
/// the user's OneDrive's name); a second apart within a channel, and nothing once Graph has asked to
/// wait too long.
#[test]
fn what_is_asked_besides_is_bounded() {
    let channels = || (0..30).map(|i| FakeChannel { no_folder: true, ..long_channel(&format!("19:c{i}@thread.tacv2"), 51, 2) }).collect();
    let rules = ChannelRules { expand_cap: 1, ..ChannelRules::default() };
    let server = serve_teams(FakeTeams { channel_rules: rules, ..one_team(channels()) });
    let (r, lines) = channel_check(&server, &opts());
    r.unwrap();
    all_there(&lines);
    assert_eq!(line(&lines, "cut replies:"), "cut replies: the newest kept 3, the oldest kept 0, neither 0 (threads read 3, refused 0)");
    let t = teams_of(&server);
    let asked = |route: &str| t.channel_asks.iter().filter(|(r, _)| r == route).count();
    // Three threads' other replies, then three threads by the replies route.
    assert_eq!((asked("channelReplies"), asked("channelMessages"), asked("channelFolder")), (6, 22, 3));
    assert_eq!((t.hits.get("folderItems"), t.hits.get("drive")), (None, None));
    let distinct: HashSet<&String> = t.channel_asks.iter().map(|(_, c)| c).collect();
    assert_eq!(slept(), vec![Duration::from_secs(1); t.channel_asks.len() - distinct.len()]);

    // Graph asks to wait too long from the first thread's other replies on: nothing more is asked.
    let mut t = FakeTeams { channel_rules: ChannelRules { expand_cap: 1, ..ChannelRules::default() }, ..one_team(channels()) };
    (t.throttle_once, t.throttle_retry_after) = (Some("channelReplies"), Some(3600));
    let server = serve_teams(t);
    let (_, lines) = channel_check(&server, &opts());
    let said = "cut replies: the newest kept 0, the oldest kept 0, neither 0 (threads read 0, refused 1; why: 429 TooManyRequests 1)";
    assert_eq!(line(&lines, "cut replies:"), said);
    assert_eq!(line(&lines, "a second page of messages:"), "a second page of messages: not asked");
    assert_eq!(line(&lines, "a channel's folder:"), "a channel's folder: not asked");
    assert!(lines.iter().any(|l| l.starts_with("stopped early:")), "{lines:#?}");
    assert_eq!((hits(&server, "channelReplies"), hits(&server, "channelFolder")), (1, 0));
}
