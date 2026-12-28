// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: joining an online meeting (a Teams one in a browser's app window), and the Teams
//! pages opened in that window (`teams.rs`).

use super::*;

use std::cell::RefCell;
use std::rc::Rc;

use crate::BrowserProfile;
use quatrelle_engine::MEETINGS_PROFILE;

/// Answering an invitation: with a message, at once, or without telling its organizer.
mod answering;
/// A meeting its organizer called off: said so in the calendar, removed from it.
mod cancelled;
/// A request received for someone else, whose delegate the user is, on its card.
pub(in crate::tests) mod for_someone;
/// Forwarding a meeting from its card and from its menu.
mod forwarding;
/// Proposing a new time and forwarding from an invitation's own window.
mod from_window;
/// A guest's answer to the user's meeting, on its card.
mod invites;
/// Proposing a new time, and taking a guest's, on the card.
mod proposing;
/// The sign-in and "Open in Teams" in the meetings browser's window.
mod teams;

const TEAMS: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d";

/// Services that offer `browsers` for meetings, each with `profiles`, and remember what was
/// opened: `url <link>` for the default browser, `app <program> <link>` for an app window (which
/// fails when `fails`), with `--profile-directory=<folder>` before the link when one is given.
pub(super) struct Launching {
    browsers: Vec<(String, String)>,
    profiles: Vec<BrowserProfile>,
    fails: bool,
    opened: Rc<RefCell<Vec<String>>>,
}

impl crate::Services for Launching {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("refused".into())
    }
    fn open_url(&mut self, url: &str) -> Result<(), String> {
        self.opened.borrow_mut().push(format!("url {url}"));
        Ok(())
    }
    fn browsers(&mut self) -> Vec<(String, String)> {
        self.browsers.clone()
    }
    fn browser_profiles(&mut self, program: &str) -> Vec<BrowserProfile> {
        if self.browsers.iter().any(|(_, p)| p == program) { self.profiles.clone() } else { Vec::new() }
    }
    fn open_app_window(&mut self, program: &str, profile: Option<&str>, url: &str) -> Result<(), String> {
        let flag = profile.map(|p| format!("--profile-directory={p} ")).unwrap_or_default();
        self.opened.borrow_mut().push(format!("app {program} {flag}{url}"));
        if self.fails { Err("boom".into()) } else { Ok(()) }
    }
}

/// The app over the sample mailbox with `browsers` installed, and what it opens.
fn launching(name: &str, browsers: &[(&str, &str)], fails: bool) -> (MailApp, std::path::PathBuf, Rc<RefCell<Vec<String>>>) {
    launching_with(name, browsers, &[], fails)
}

/// A profile as a browser lists it: (folder, name, Google account).
fn profile(dir: &str, name: &str, account: &str) -> BrowserProfile {
    BrowserProfile { dir: dir.into(), name: name.into(), account: account.into() }
}

/// [`launching`], each browser having `profiles`.
pub(super) fn launching_with(
    name: &str,
    browsers: &[(&str, &str)],
    profiles: &[BrowserProfile],
    fails: bool,
) -> (MailApp, std::path::PathBuf, Rc<RefCell<Vec<String>>>) {
    let dir = std::env::temp_dir().join(format!("quatrelle-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    sample::seed_if_empty(&store, NOW).unwrap();
    let s = Session::open(Some(store), Clock::new(NOW, 0));
    let opened = Rc::new(RefCell::new(Vec::new()));
    let browsers = browsers.iter().map(|(n, p)| (n.to_string(), p.to_string())).collect();
    let services = Launching { browsers, profiles: profiles.to_vec(), fails, opened: opened.clone() };
    (MailApp::new(s, Box::new(NullBackend), Box::new(services)), dir, opened)
}

pub(super) fn opened(o: &Rc<RefCell<Vec<String>>>) -> Vec<String> {
    o.borrow().clone()
}

#[test]
fn a_teams_meeting_joins_in_the_app_window() {
    let (mut a, dir, o) = launching("meet-app", &[("Google Chrome", "/opt/chrome")], false);
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("app /opt/chrome {TEAMS}")]);
    // The one chosen, when it's there.
    let (mut a2, dir2, o2) = launching("meet-app-chosen", &[("Google Chrome", "/opt/chrome"), ("Chromium", "/usr/bin/chromium")], false);
    a2.session.prefs.meeting_browser = Some("/usr/bin/chromium".into());
    a2.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o2), [format!("app /usr/bin/chromium {TEAMS}")]);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

#[test]
fn other_meetings_open_as_before() {
    let (mut a, dir, o) = launching("meet-zoom", &[("Google Chrome", "/opt/chrome")], false);
    a.act(crate::Action::OpenMeeting("https://zoom.us/j/123456".into()));
    assert_eq!(opened(&o), ["url https://zoom.us/j/123456"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_default_browser_when_chosen_or_none_found() {
    let (mut a, dir, o) = launching("meet-default", &[("Google Chrome", "/opt/chrome")], false);
    a.session.prefs.meeting_browser = Some(String::new());
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("url {TEAMS}")]);
    let (mut a2, dir2, o2) = launching("meet-none", &[], false);
    a2.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o2), [format!("url {TEAMS}")]);
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

/// Security review 1.5 (content n° 3): a link out of its wrapper (links cleaned) is handed to the
/// browser only if it's one a browser may be: one carrying user information
/// (`banque.example@piege.example`) is refused and said so, as any link from a message.
#[test]
fn a_cleaned_link_opens_only_if_a_browser_may_be_handed_it() {
    let (mut a, dir, o) = launching("link-cleaned", &[], false);
    a.session.prefs.clean_links = true;
    a.act(crate::Action::OpenUrl("https://www.google.com/url?q=https%3A%2F%2Fbanque.example%40piege.example%2F".into()));
    assert!(opened(&o).is_empty(), "{:?}", opened(&o));
    let said = a.session.notices.last().map(|n| (n.text.clone(), n.error));
    assert!(said.as_ref().is_some_and(|(text, error)| *error && text.starts_with("Links like")), "{said:?}");
    a.act(crate::Action::OpenUrl("https://www.google.com/url?q=https%3A%2F%2Fdocs.example%2Fplan".into()));
    assert_eq!(opened(&o), ["url https://docs.example/plan"]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Re-review, rounds 1 and 2, n° 1: a wrapper written with a `\`, and carrying one, has no host
/// that can be read on either side; that isn't the same host: what it carries is checked, and
/// `banque.example@piege.example` isn't handed to the browser.
#[test]
fn a_wrapper_whose_hosts_cant_be_read_is_checked() {
    let (mut a, dir, o) = launching("link-unreadable-hosts", &[], false);
    a.session.prefs.clean_links = true;
    a.act(crate::Action::OpenUrl("https://www.google.com/url?q=https%3A%2F%2Fbanque.example%40piege.example%2F%5C&z=\\".into()));
    assert!(opened(&o).is_empty(), "{:?}", opened(&o));
    let _ = std::fs::remove_dir_all(dir);
}

/// The mail opens the links it opened before: only one its wrapper hid (links cleaned: another
/// host than written) is held to what a browser may be handed. A host with `_` (an intranet's) and
/// an IPv6 address open, links cleaned or not, and one whose tracking only was left out opens
/// without it; written as it is, an address opens as it did, user information and all.
#[test]
fn a_mail_link_not_cleaned_away_opens_as_before() {
    let (mut a, dir, o) = launching("link-as-before", &[], false);
    a.session.prefs.clean_links = true;
    for url in ["https://intranet_host.example/page", "https://[2001:db8::1]/page", "https://intranet_host.example/?utm_source=x"] {
        a.act(crate::Action::OpenUrl(url.into()));
    }
    assert_eq!(opened(&o), ["url https://intranet_host.example/page", "url https://[2001:db8::1]/page", "url https://intranet_host.example/"]);
    a.session.prefs.clean_links = false;
    o.borrow_mut().clear();
    a.act(crate::Action::OpenUrl("https://banque.example@piege.example/".into()));
    assert_eq!(opened(&o), ["url https://banque.example@piege.example/"], "not cleaned: as written, as before");
    let _ = std::fs::remove_dir_all(dir);
}

/// The browser chosen in Options was uninstalled since: the first one found. Only a program the
/// system offers is ever launched, whatever the setting says.
#[test]
fn a_browser_gone_gives_way_to_the_first_found() {
    let (mut a, dir, o) = launching("meet-gone", &[("Chromium", "/usr/bin/chromium")], false);
    a.session.prefs.meeting_browser = Some("/gone".into());
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("app /usr/bin/chromium {TEAMS}")]);
    let _ = std::fs::remove_dir_all(dir);
}

/// An organisation's invitations carry their links wrapped by Safe Links: unwrapped, it's Teams.
#[test]
fn a_safe_links_wrapped_teams_link_still_joins() {
    let (mut a, dir, o) = launching("meet-safelinks", &[("Google Chrome", "/opt/chrome")], false);
    a.session.prefs.clean_links = true;
    let wrapped = "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fteams.microsoft.com%2Fl%2Fmeetup-join%2F19%253ameeting_x%2540thread.v2%2F0%3Fcontext%3D%257b%257d&data=05%7C01&reserved=0";
    a.act(crate::Action::OpenMeeting(wrapped.into()));
    assert_eq!(opened(&o), [format!("app /opt/chrome {TEAMS}")]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_browser_that_fails_still_opens_the_meeting() {
    let (mut a, dir, o) = launching("meet-fails", &[("Google Chrome", "/opt/chrome")], true);
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("app /opt/chrome {TEAMS}"), format!("url {TEAMS}")]);
    let last = a.session.notices.last();
    assert!(last.is_some_and(|n| n.error && n.text == "Google Chrome couldn't open the meeting: boom"), "{last:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_doubtful_teams_link_is_not_opened() {
    let (mut a, dir, o) = launching("meet-doubtful", &[("Google Chrome", "/opt/chrome")], false);
    a.act(crate::Action::OpenMeeting("https://teams.microsoft.com/meet/1 x".into()));
    assert!(opened(&o).is_empty(), "{:?}", opened(&o));
    let last = a.session.notices.last();
    assert!(last.is_some_and(|n| n.error && n.text == "This meeting link can't be opened"), "{last:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The event's "Join meeting" button, and a Teams link in its notes, both join in the app window.
#[test]
fn join_meeting_asks_for_the_meeting() {
    let (mut a, dir, o) = launching("meet-join", &[("Google Chrome", "/opt/chrome")], false);
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    let day = quatrelle_engine::model::dates::day_string(NOW.div_euclid(86_400) + 1);
    let notes = "Or join here: https://teams.microsoft.com/meet/42";
    a.run(
        "event.create",
        json!({"summary": "Weekly sync", "start": format!("{day}T10:00"), "end": format!("{day}T10:30"), "location": TEAMS, "description": notes}),
    );
    let it = a.session.agenda(NOW, NOW + 3 * 86_400).into_iter().find(|i| i.summary == "Weekly sync").unwrap();
    a.ui.dialog = Dialog::open_event(&a.session, &it.uid, it.occurrence);
    let join = settled_text_at(&ctx, &mut a, "Join meeting", size).unwrap();
    click_at(&ctx, &mut a, join, 1, size);
    assert_eq!(opened(&o), [format!("app /opt/chrome {TEAMS}")]);
    let link = settled_text_at(&ctx, &mut a, "teams.microsoft.com/meet/42", size).unwrap();
    click_at(&ctx, &mut a, link, 1, size);
    assert_eq!(opened(&o).last().map(String::as_str), Some("app /opt/chrome https://teams.microsoft.com/meet/42"));
    // The notes being edited: the same link, under them in the "Links:" row.
    let edit = settled_text_at(&ctx, &mut a, "Edit notes", size).unwrap();
    click_at(&ctx, &mut a, edit, 1, size);
    // It follows the first link on the row, and its galley starts where the row does: its end.
    let link = (0..40)
        .filter_map(|_| {
            frame_shapes(&ctx, &mut a, vec![], size).iter().rev().find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == "teams.microsoft.com/meet/42" => {
                    Some(t.pos + t.galley.rect.right_center().to_vec2() - egui::vec2(8.0, 0.0))
                }
                _ => None,
            })
        })
        .last()
        .unwrap();
    click_at(&ctx, &mut a, link, 1, size);
    assert_eq!(opened(&o).len(), 3, "{:?}", opened(&o));
    assert_eq!(opened(&o).last().map(String::as_str), Some("app /opt/chrome https://teams.microsoft.com/meet/42"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The appointment's form drawn on its own (the app shows it in a window of its own, as above):
/// its "Join meeting" button and its notes' links ask for the meeting too.
#[test]
fn the_appointment_form_joins_too() {
    let (mut a, dir, _) = launching("meet-form", &[], false);
    let day = quatrelle_engine::model::dates::day_string(NOW.div_euclid(86_400) + 1);
    let notes = "Or join here: https://teams.microsoft.com/meet/42";
    a.run(
        "event.create",
        json!({"summary": "Weekly sync", "start": format!("{day}T10:00"), "end": format!("{day}T10:30"), "location": TEAMS, "description": notes}),
    );
    let it = a.session.agenda(NOW, NOW + 3 * 86_400).into_iter().find(|i| i.summary == "Weekly sync").unwrap();
    let Some(Dialog::Event(mut f)) = Dialog::open_event(&a.session, &it.uid, it.occurrence) else { panic!("no form") };
    let ctx = egui::Context::default();
    let tokens = a.ui.tokens;
    let mut asked = Vec::new();
    // Frames of the form alone; what it asks for, and where `text` ends (a link on a row with
    // others starts where the row does).
    let mut draw = |events: Vec<Event>, text: &str, asked: &mut Vec<String>| {
        let input =
            RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 800.0))), events, ..Default::default() };
        let mut acts = Vec::new();
        let mut out = ctx.run_ui(input, |ui| {
            crate::pim_dialogs::event(ui, &mut f, &a.session, &tokens, &mut acts);
        });
        out.textures_delta.clear();
        asked.extend(acts.into_iter().filter_map(|act| match act {
            crate::Action::OpenMeeting(u) => Some(format!("meeting {u}")),
            crate::Action::OpenUrl(u) => Some(format!("url {u}")),
            _ => None,
        }));
        out.shapes.iter().rev().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.rect.right_center().to_vec2() - egui::vec2(8.0, 0.0)),
            _ => None,
        })
    };
    let mut click = |text: &str, asked: &mut Vec<String>| {
        let at = (0..10).filter_map(|_| draw(vec![], text, asked)).last().unwrap();
        let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
            draw(events, text, asked);
        }
    };
    click("Join meeting", &mut asked);
    click("teams.microsoft.com/meet/42", &mut asked);
    // The notes being edited: the "Links:" row under them.
    click("Edit notes", &mut asked);
    click("teams.microsoft.com/meet/42", &mut asked);
    let meet = "meeting https://teams.microsoft.com/meet/42".to_string();
    assert_eq!(asked, [format!("meeting {TEAMS}"), meet.clone(), meet]);
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Applications: the browser Teams meetings open in, the one "Join meeting" uses
/// (the first found until one is chosen), or the default browser. The list is asked for as the
/// File page opens, here by its rail's "Options".
#[test]
fn the_options_choose_the_meeting_browser() {
    let (mut a, dir, _) = launching("meet-options", &[("Google Chrome", "/opt/chrome"), ("Chromium", "/usr/bin/chromium")], false);
    let ctx = egui::Context::default();
    let tall = egui::vec2(1280.0, 5000.0);
    a.act(crate::Action::Backstage(crate::backstage::Page::Info));
    let options = settled_text_at(&ctx, &mut a, "Options", tall).unwrap();
    click_at(&ctx, &mut a, options, 1, tall);
    let combo = settled_text_at(&ctx, &mut a, "Google Chrome", tall).unwrap();
    click_at(&ctx, &mut a, combo, 1, tall);
    let chromium = settled_text_at(&ctx, &mut a, "Chromium", tall).unwrap();
    click_at(&ctx, &mut a, chromium, 1, tall);
    assert_eq!(a.session.prefs.meeting_browser.as_deref(), Some("/usr/bin/chromium"));
    let combo = settled_text_at(&ctx, &mut a, "Chromium", tall).unwrap();
    click_at(&ctx, &mut a, combo, 1, tall);
    let default = settled_text_at(&ctx, &mut a, "The default browser", tall).unwrap();
    click_at(&ctx, &mut a, default, 1, tall);
    assert_eq!(a.session.prefs.meeting_browser.as_deref(), Some(""));
    let _ = std::fs::remove_dir_all(dir);
}

/// A setting that points at a browser since uninstalled shows the first one found; choosing that
/// very entry still writes it, so the dead path is gone and a reinstall of the old browser doesn't
/// take the meetings back unasked.
#[test]
fn choosing_the_entry_already_shown_overwrites_a_stale_path() {
    let (mut a, dir, _) = launching("meet-stale", &[("Google Chrome", "/opt/chrome")], false);
    a.session.prefs.meeting_browser = Some("/gone".into());
    let ctx = egui::Context::default();
    let tall = egui::vec2(1280.0, 5000.0);
    a.act(crate::Action::Backstage(crate::backstage::Page::Info));
    let options = settled_text_at(&ctx, &mut a, "Options", tall).unwrap();
    click_at(&ctx, &mut a, options, 1, tall);
    // The combo shows Chrome, though the setting still says "/gone".
    let combo = settled_text_at(&ctx, &mut a, "Google Chrome", tall).unwrap();
    click_at(&ctx, &mut a, combo, 1, tall);
    // The list is open: the same entry again.
    let entry = settled_text_at(&ctx, &mut a, "Google Chrome", tall).unwrap();
    click_at(&ctx, &mut a, entry, 1, tall);
    assert_eq!(a.session.prefs.meeting_browser.as_deref(), Some("/opt/chrome"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The profile chosen in Options is the one the meeting opens in; none chosen, the browser's
/// last used (no profile named).
#[test]
fn a_meeting_joins_in_the_profile_chosen() {
    let profiles = [profile("Default", "Personne 1", ""), profile("Profile 2", "Work", "me@studio.example")];
    let (mut a, dir, o) = launching_with("meet-profile", &[("Google Chrome", "/opt/chrome")], &profiles, false);
    a.session.prefs.meeting_profile = Some("Profile 2".into());
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    a.session.prefs.meeting_profile = None;
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("app /opt/chrome --profile-directory=Profile 2 {TEAMS}"), format!("app /opt/chrome {TEAMS}")]);
    assert!(a.session.notices.is_empty(), "{:?}", a.session.notices);
    // The default browser has no profiles to choose from.
    a.session.prefs.meeting_profile = Some("Profile 2".into());
    a.session.prefs.meeting_browser = Some(String::new());
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o).last(), Some(&format!("url {TEAMS}")));
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile since deleted in the browser isn't named (the browser would make an empty one in
/// its place): the meeting opens in the last profile used, and the user is told.
#[test]
fn a_profile_gone_gives_way_to_the_last_used() {
    let (mut a, dir, o) = launching_with("meet-profile-gone", &[("Google Chrome", "/opt/chrome")], &[profile("Default", "Me", "")], false);
    a.session.prefs.meeting_profile = Some("Profile 9".into());
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("app /opt/chrome {TEAMS}")]);
    let last = a.session.notices.last();
    let said = "The profile “Profile 9” is no longer in Google Chrome; the meeting opens in the last profile used";
    assert!(last.is_some_and(|n| n.text == said), "{last:?}");
    // A settings file damaged or edited by hand: the name is said cut short, without its control
    // characters.
    let long = format!("Wo\nrk{}", "é".repeat(300));
    a.session.prefs.meeting_profile = Some(long);
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o).last(), Some(&format!("app /opt/chrome {TEAMS}")));
    let short = format!("Work{}…", "é".repeat(35));
    let said = format!("The profile “{short}” is no longer in Google Chrome; the meeting opens in the last profile used");
    let last = a.session.notices.last();
    assert!(last.is_some_and(|n| n.text == said), "{last:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile folder that isn't one name (a path out of the browser's folder) is never named,
/// though the services list it and the setting says it: the UI checks too, not only the parser
/// and the launcher.
#[test]
fn a_doubtful_profile_is_never_named_or_offered() {
    let profiles = [profile("Default", "Me", ""), profile("../x", "Evil", "")];
    let (mut a, dir, o) = launching_with("meet-profile-doubtful", &[("Google Chrome", "/opt/chrome")], &profiles, false);
    a.session.prefs.meeting_profile = Some("../x".into());
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("app /opt/chrome {TEAMS}")]);
    let said = "The profile “../x” is no longer in Google Chrome; the meeting opens in the last profile used";
    let last = a.session.notices.last();
    assert!(last.is_some_and(|n| n.text == said), "{last:?}");
    // Options: shown as the last profile used, and not offered.
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    let combo = settled_text_at(&ctx, &mut a, "The last profile used", tall).unwrap();
    click_at(&ctx, &mut a, combo, 1, tall);
    assert!(settled_text_at(&ctx, &mut a, "Me", tall).is_some(), "the list is open");
    assert!(settled_text_at(&ctx, &mut a, "Evil", tall).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Quatrelle's own meetings profile is named even before the browser lists it: the browser makes
/// it when asked for it.
#[test]
fn the_meetings_profile_is_always_named() {
    let (mut a, dir, o) = launching_with("meet-profile-own", &[("Chromium", "/usr/bin/chromium")], &[profile("Default", "Me", "")], false);
    a.session.prefs.meeting_profile = Some(MEETINGS_PROFILE.into());
    a.act(crate::Action::OpenMeeting(TEAMS.into()));
    assert_eq!(opened(&o), [format!("app /usr/bin/chromium --profile-directory=Quatrelle {TEAMS}")]);
    assert!(a.session.notices.is_empty(), "{:?}", a.session.notices);
    let _ = std::fs::remove_dir_all(dir);
}

/// The File page opened on Options, drawn tall enough for every card.
fn open_options(ctx: &egui::Context, a: &mut MailApp) -> egui::Vec2 {
    let tall = egui::vec2(1280.0, 5000.0);
    a.act(crate::Action::Backstage(crate::backstage::Page::Info));
    let options = settled_text_at(ctx, a, "Options", tall).unwrap();
    click_at(ctx, a, options, 1, tall);
    tall
}

/// Clicks the combo showing `shown`, then its entry `entry`.
fn choose(ctx: &egui::Context, a: &mut MailApp, shown: &str, entry: &str, size: egui::Vec2) {
    let combo = settled_text_at(ctx, a, shown, size).unwrap_or_else(|| panic!("no “{shown}”"));
    click_at(ctx, a, combo, 1, size);
    let at = settled_text_at(ctx, a, entry, size).unwrap_or_else(|| panic!("no “{entry}”"));
    click_at(ctx, a, at, 1, size);
}

/// File › Options › Applications: the profile Teams meetings open in, from those of the browser
/// chosen, each with its Google account; the last one used until one is chosen.
#[test]
fn the_options_choose_the_meeting_profile() {
    let profiles = [profile("Default", "Personne 1", ""), profile("Profile 2", "Work", "me@studio.example")];
    let (mut a, dir, o) = launching_with("meet-options-profile", &[("Google Chrome", "/opt/chrome")], &profiles, false);
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    assert!(settled_text_at(&ctx, &mut a, "Profile", tall).is_some());
    choose(&ctx, &mut a, "The last profile used", "Work (me@studio.example)", tall);
    assert_eq!(a.session.prefs.meeting_profile.as_deref(), Some("Profile 2"));
    choose(&ctx, &mut a, "Work (me@studio.example)", "Personne 1", tall);
    assert_eq!(a.session.prefs.meeting_profile.as_deref(), Some("Default"));
    choose(&ctx, &mut a, "Personne 1", "The last profile used", tall);
    assert_eq!(a.session.prefs.meeting_profile, None);
    assert!(opened(&o).is_empty(), "{:?}", opened(&o));
    let _ = std::fs::remove_dir_all(dir);
}

/// A profile deleted in the browser since it was chosen: the Options show what Join will do, the
/// last profile used, and choosing that entry writes it.
#[test]
fn a_profile_gone_shows_as_the_last_used() {
    let (mut a, dir, _) = launching_with("meet-options-gone", &[("Google Chrome", "/opt/chrome")], &[profile("Default", "Me", "")], false);
    a.session.prefs.meeting_profile = Some("Profile 9".into());
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    choose(&ctx, &mut a, "The last profile used", "The last profile used", tall);
    assert_eq!(a.session.prefs.meeting_profile, None);
    let _ = std::fs::remove_dir_all(dir);
}

/// The default browser has no profiles Quatrelle can name: neither the choice nor the button.
#[test]
fn the_default_browser_has_no_profile_choice() {
    let (mut a, dir, _) = launching_with("meet-options-default", &[("Google Chrome", "/opt/chrome")], &[profile("Default", "Me", "")], false);
    a.session.prefs.meeting_browser = Some(String::new());
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    assert!(settled_text_at(&ctx, &mut a, "The default browser", tall).is_some());
    for gone in ["Profile", "The last profile used", "Create a profile for meetings"] {
        assert!(settled_text_at(&ctx, &mut a, gone, tall).is_none(), "{gone}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// "Create a profile for meetings" chooses Quatrelle's own profile and opens Teams in it, where
/// the user signs in once (the browser makes the profile as it opens); then the button is gone.
#[test]
fn a_profile_for_meetings_is_made_from_the_options() {
    let (mut a, dir, o) = launching_with("meet-options-make", &[("Chromium", "/usr/bin/chromium")], &[profile("Default", "Me", "")], false);
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    let make = settled_text_at(&ctx, &mut a, "Create a profile for meetings", tall).unwrap();
    click_at(&ctx, &mut a, make, 1, tall);
    assert_eq!(a.session.prefs.meeting_profile.as_deref(), Some(MEETINGS_PROFILE));
    assert_eq!(opened(&o), ["app /usr/bin/chromium --profile-directory=Quatrelle https://teams.microsoft.com/"]);
    assert!(settled_text_at(&ctx, &mut a, "Create a profile for meetings", tall).is_none());
    assert!(settled_text_at(&ctx, &mut a, "Meetings profile (made by Quatrelle)", tall).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// The browser has Quatrelle's profile already (made before, whatever it named it): no button,
/// and the profile is offered under Quatrelle's name for it.
#[test]
fn a_meetings_profile_there_is_offered() {
    let profiles = [profile("Default", "Me", ""), profile(MEETINGS_PROFILE, "Personne 2", "")];
    let (mut a, dir, _) = launching_with("meet-options-there", &[("Google Chrome", "/opt/chrome")], &profiles, false);
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    assert!(settled_text_at(&ctx, &mut a, "Create a profile for meetings", tall).is_none());
    choose(&ctx, &mut a, "The last profile used", "Meetings profile (made by Quatrelle)", tall);
    assert_eq!(a.session.prefs.meeting_profile.as_deref(), Some(MEETINGS_PROFILE));
    assert!(settled_text_at(&ctx, &mut a, "Personne 2", tall).is_none(), "the browser's name for it");
    let _ = std::fs::remove_dir_all(dir);
}

/// Another browser chosen: its own profiles are read and offered.
#[test]
fn the_profiles_follow_the_browser_chosen() {
    let (mut a, dir, _) = launching_with(
        "meet-options-switch",
        &[("Google Chrome", "/opt/chrome"), ("Chromium", "/usr/bin/chromium")],
        &[profile("Default", "Me", "")],
        false,
    );
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    choose(&ctx, &mut a, "Google Chrome", "Chromium", tall);
    assert_eq!(a.ui.meeting_profiles.as_ref().map(|(program, _)| program.as_str()), Some("/usr/bin/chromium"));
    // Closed, the File page forgets them.
    a.ui.backstage = None;
    frame_shapes(&ctx, &mut a, vec![], tall);
    assert!(a.ui.meeting_profiles.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// The browser fails to open for the new profile: nothing is chosen (the next meeting would
/// otherwise open in a profile made empty, signed in to nothing), the user is told, and the button
/// stays for another try.
#[test]
fn a_profile_for_meetings_not_opened_is_not_chosen() {
    let (mut a, dir, o) = launching_with("meet-options-make-fails", &[("Chromium", "/usr/bin/chromium")], &[profile("Default", "Me", "")], true);
    let ctx = egui::Context::default();
    let tall = open_options(&ctx, &mut a);
    let make = settled_text_at(&ctx, &mut a, "Create a profile for meetings", tall).unwrap();
    click_at(&ctx, &mut a, make, 1, tall);
    assert_eq!(opened(&o), ["app /usr/bin/chromium --profile-directory=Quatrelle https://teams.microsoft.com/"]);
    assert_eq!(a.session.prefs.meeting_profile, None);
    let last = a.session.notices.last();
    assert!(last.is_some_and(|n| n.error && n.text == "Chromium couldn't be opened: boom"), "{last:?}");
    assert!(settled_text_at(&ctx, &mut a, "Create a profile for meetings", tall).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Every AccessKit node drawn: its label and where.
fn mail_test_nodes(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Pos2)> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out.platform_output
        .accesskit_update
        .map(|u| u.nodes)
        .unwrap_or_default()
        .iter()
        .filter_map(|(_, n)| {
            Some((n.label()?.to_string(), n.bounds().map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))?))
        })
        .collect()
}

/// Click what a screen reader names `label`: among those, the lowest one (the event window's
/// own button, not the ribbon's above it).
pub(super) fn click_named(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let all = mail_test_nodes(ctx, a);
    let at = all.iter().filter(|(n, _)| n == label).map(|(_, at)| *at).max_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let at = at.unwrap_or_else(|| panic!("no {label} to click: {:?}", all.iter().map(|(n, _)| n).collect::<Vec<_>>()));
    click_at(ctx, a, at, 1, egui::vec2(1280.0, 800.0));
}

/// The uid of the (non-recurring) event of that summary.
fn uid_of(a: &MailApp, summary: &str) -> String {
    a.session
        .pim
        .values()
        .flat_map(|p| p.events.iter())
        .find(|e| e.event.summary == summary && e.event.recurrence_id.is_none())
        .unwrap_or_else(|| panic!("no event {summary}"))
        .event
        .uid
        .clone()
}

/// Issue #235: deleting the user's own meeting with guests asks first, as Outlook: the
/// cancellation goes with the user's words; asked not to, none goes. In German the mail is in
/// German, and the default categories, untouched, take German names.
#[test]
fn deleting_a_meeting_asks_how_its_guests_are_told() {
    let (mut a, dir) = app("cancel-meeting");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let made = |a: &mut MailApp, summary: &str| {
        a.run("event.create", json!({"summary": summary, "start": "2026-10-21T15:00", "attendees": "Zoe Park <zoe@studio.example>"}));
        uid_of(a, summary)
    };
    let delete = |a: &mut MailApp, uid: &str, button: &str| {
        let start = a.session.find_event(uid).unwrap().1.event.start;
        a.ui.dialog = crate::Dialog::open_event(&a.session, uid, start);
        frame(&ctx, a, vec![]);
        // Only this meeting's window stays: its Delete is the one to click.
        a.ui.event_windows.retain(|(_, f)| f.uid.as_deref() == Some(uid));
        for _ in 0..2 {
            frame(&ctx, a, vec![]);
        }
        click_named(&ctx, a, "Delete");
        let Some(Dialog::CancelMeeting(f)) = a.ui.dialog.as_mut() else { panic!("asked first: {:?}", a.ui.dialog) };
        f.message = "The room is gone; next week instead.".into();
        for _ in 0..2 {
            frame(&ctx, a, vec![]);
        }
        click_named(&ctx, a, button);
        frame(&ctx, a, vec![]);
        assert!(a.ui.dialog.is_none(), "done: {:?}", a.ui.dialog);
        assert!(a.session.find_event(uid).is_none(), "deleted");
        // Its window closes, as its own Delete closes it: it doesn't stay to say the meeting
        // was deleted since it opened.
        assert!(a.ui.event_windows.iter().all(|(_, f)| f.uid.as_deref() != Some(uid)), "its window closed");
    };
    let sent = |a: &MailApp, subject: &str| {
        let st = a.session.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
        st.messages.iter().find(|m| m.subject == subject).map(|m| {
            let raw = a.session.store.as_ref().unwrap().read_body(&m.key).unwrap();
            quatrelle_engine::mime::parse(&raw).unwrap().text
        })
    };
    let uid = made(&mut a, "Grading");
    delete(&mut a, &uid, "Send cancellation");
    let text = sent(&a, "Cancelled: Grading").expect("the guests told");
    assert!(text.contains("Grading has been cancelled.") && text.contains("The room is gone; next week instead."), "{text}");
    let uid = made(&mut a, "Pitch");
    delete(&mut a, &uid, "Delete without sending");
    assert!(sent(&a, "Cancelled: Pitch").is_none(), "nobody told");

    // In German: the mail, and the categories as they came.
    a.session.prefs.categories = quatrelle_engine::model::organize::default_categories();
    a.ui.language = "de".into();
    frame(&ctx, &mut a, vec![]);
    let uid = made(&mut a, "Schnitt");
    assert!(sent(&a, "Einladung: Schnitt").is_some(), "the invitation in German");
    a.run("event.delete", json!({"uid": uid}));
    assert_eq!(sent(&a, "Abgesagt: Schnitt").as_deref().map(str::trim), Some("Schnitt wurde abgesagt."));
    assert_eq!(a.session.prefs.categories[0].name, "Wichtig");
    crate::i18n::set_current(crate::i18n::Lang::EN);
    let _ = std::fs::remove_dir_all(dir);
}
