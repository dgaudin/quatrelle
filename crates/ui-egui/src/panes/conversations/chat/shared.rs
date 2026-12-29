// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A file shared in a conversation of Talk's or of Webex's, as a card: the icon by type, the name, the
//! size when known, and what can be done with it: "Open" and "Save as…" (the engine fetches it from the
//! user's own Nextcloud, or from Webex, `talk.download` and `webex.download`; the window opens or says
//! what was saved, `panes/talk.rs`) and, in Talk, "Open in browser".
//!
//! In Webex the name comes after the message ("File" until then); why a file couldn't be fetched is said
//! on its card; and one that the organisation's antivirus couldn't check asks first: only the click made
//! under that question fetches it all the same.
//!
//! What is hostile here: the name, the size and the link are the sender's. The name is said on one
//! line without bidi or control characters, cut. A file without a path on the user's server (a
//! conversation of another server, a file not shared with the user) offers its link alone, opened
//! only on a click and only if a browser may be handed it (`parts::openable`); nothing is
//! downloaded without a click, but the image of a message on screen (`previews.rs`). A file that could run a program says so on its card: it is shown in
//! its folder, not opened; one whose kind Quatrelle doesn't know says that instead. A share that asks
//! that its file not be saved has no "Save as…". A link of a file of Webex's is never offered: Webex gives
//! it to its own application, with the user's sign-in.

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::mime::{self, AttachmentKind};
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, ChatText, FileWhy, SharedPreview, is_bidi, one_line};
use quatrelle_engine::model::pim::webex::shows_picture;
use quatrelle_engine::{TeamsFileState, TeamsOpen, teams_open};
use serde_json::{Value, json};

use super::parts::{openable, shown};
use super::{ConversationsUi, Pane, Service, audio, files, previews, text};
use crate::conversations::TeamsAct;
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// The most files of a message drawn.
const MOST: usize = 20;

/// A file's name as it is drawn: on one line, without bidi characters.
pub(crate) fn plain_name(name: &str) -> String {
    one_line(name).chars().filter(|&c| !is_bidi(c)).collect()
}

/// What Open does with a file of that name when it isn't handed to another app; nothing when it is.
pub(crate) fn opening_note(ui: &mut Ui, t: &Tokens, name: &str) {
    let note = match teams_open(name) {
        TeamsOpen::CouldRun => tl!("This file could run a program: it is shown in its folder, not opened."),
        TeamsOpen::Unknown => tl!("Quatrelle doesn't know this kind of file: it is shown in its folder, not opened."),
        TeamsOpen::Opened => return,
    };
    ui.label(RichText::new(note).size(11.5).color(t.dim));
}

/// "Save as…" on file `id`, named `name`, of message `m`: what it asks of the window.
pub(super) fn save_as(p: &Pane, m: &ChatMessage, id: &str, name: &str, unscanned: bool) -> Action {
    let service = p.view.service.chat_service();
    Action::Teams(TeamsAct::SaveShared { service, message: m.id.clone(), attachment: id.to_string(), name: name.to_string(), unscanned })
}

/// Where a shared file stands: whether it can be fetched and is being, and why it wasn't (Webex).
struct Stands {
    there: bool,
    busy: bool,
    failed: Option<(FileWhy, Option<String>)>,
}

fn stands(p: &Pane, m: &ChatMessage, id: &str, path: Option<&str>) -> Stands {
    match p.view.service {
        Service::Teams | Service::Talk => Stands { there: path.is_some_and(|p| !p.is_empty()), busy: p.s.talk_downloading(&m.id, id), failed: None },
        Service::Webex => {
            let state = p.s.webex_file_state(&m.id, id);
            let busy = matches!(state, Some(TeamsFileState::Asked));
            let failed = if let Some(TeamsFileState::Failed { why, code }) = state { Some((why, code)) } else { None };
            // The browser has no folder to put it in (the sample's Webex is the only one there).
            Stands { there: !id.is_empty() && !cfg!(target_arch = "wasm32"), busy, failed }
        }
    }
}

/// Whether file `a` is shown as an image, as far as its message says.
pub(super) fn is_picture(a: &Attachment) -> bool {
    matches!(a, Attachment::Shared { preview: Some(_), .. }) || shows_picture(a)
}

/// The message's shared files, each a card, or a player for a sound that can be listened to here
/// (`audio.rs`).
pub(crate) fn cards(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, width: f32, acts: &mut Vec<Action>) {
    for a in m.attachments.iter().filter(|a| matches!(a, Attachment::Shared { .. })).take(MOST) {
        let Attachment::Shared { id, path, .. } = a else { continue };
        if !audio::player(p, c, ui, m, a, width, acts) {
            card(p, c, ui, m, a, stands(p, m, id, path.as_deref()), width, acts);
        }
    }
}

/// The card of file `a` of message `m`, which `stands` so.
#[allow(clippy::too_many_arguments)]
fn card(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, a: &Attachment, stands: Stands, width: f32, acts: &mut Vec<Action>) {
    let Attachment::Shared { id, name, link, size, preview, no_save, .. } = a else { return };
    let t = &p.t;
    let webex = p.view.service == Service::Webex;
    let line = plain_name(name);
    let named = !webex || !line.is_empty();
    let line = if named { line } else { tl!("File").to_string() };
    let Stands { there: on_server, busy, failed } = stands;
    // Said by the card, which then asks: what is clicked under it is the answer.
    let unscanned = matches!(failed, Some((FileWhy::Unscanned, _)));
    let mut wanted = json!({"message": m.id, "attachment": id});
    if unscanned && let Some(o) = wanted.as_object_mut() {
        o.insert("unscanned".into(), Value::Bool(true));
    }
    // An image of the user's own server, or of Webex's (which says nothing of its shape): its preview in
    // the card's place, and a click on it is "Open".
    let shape = if webex { shows_picture(a).then(SharedPreview::default) } else { *preview };
    let browser = link.as_deref().filter(|l| !webex && openable(l, false));
    let browser_label = if on_server { tl!("Open in browser") } else { tl!("Open the link in the browser") };
    if let Some(shape) = shape {
        // The image says all that its card would, unless something went wrong, or it wouldn't open as one.
        let plain = failed.is_none() && matches!(teams_open(name), TeamsOpen::Opened);
        let open = |acts: &mut Vec<Action>| {
            if on_server && !busy {
                acts.extend(p.view.service.act("download", wanted.clone()));
            }
        };
        if plain {
            let said = size.map_or_else(|| line.clone(), |size| format!("{line}\n{}", widgets::size_text(size)));
            let over =
                previews::Over { said: &said, save: on_server && !busy && !no_save, browser: browser.map(|l| (browser_label, shown(l))), busy };
            if let Some(did) = previews::alone(p, c, ui, id, shape, &over, acts) {
                match did {
                    Some(previews::Did::Open) => open(acts),
                    Some(previews::Did::Save) => acts.push(save_as(p, m, id, name, unscanned)),
                    Some(previews::Did::Browser) => acts.extend(browser.map(|l| Action::OpenUrl(l.to_string()))),
                    None => {}
                }
                return;
            }
        } else if previews::above(p, c, ui, id, shape, acts) {
            open(acts);
        }
    }
    ui.add_space(4.0);
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(8).show(ui, |ui| {
        ui.set_max_width(width.min(340.0));
        ui.horizontal_top(|ui| {
            let icon = match mime::kind_of("", name) {
                AttachmentKind::Image => Icon::Image,
                AttachmentKind::Video => Icon::Video,
                _ => Icon::File,
            };
            let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            icons::paint(ui.painter(), r, icon, t.accent);
            ui.vertical(|ui| {
                let g = widgets::one_line(ui, &line, theme::bold(13.0), t.text, ui.available_width());
                ui.label(g);
                if let Some(size) = size {
                    ui.label(RichText::new(widgets::size_text(*size)).size(11.5).color(t.dim));
                }
                if named {
                    opening_note(ui, t, name);
                }
                if let Some((why, code)) = failed.filter(|_| !busy) {
                    if !unscanned {
                        ui.label(RichText::new(tl!("This file couldn't be downloaded")).size(11.5).color(t.danger));
                    }
                    let said = files::why_said(p.view.service, why, code.as_deref());
                    ui.label(RichText::new(said).size(11.5).color(if unscanned { t.warn } else { t.dim }));
                }
                if busy {
                    ui.label(RichText::new(tl!("Downloading…")).size(11.5).color(t.dim));
                }
                ui.horizontal_wrapped(|ui| {
                    if on_server && !busy {
                        if ui.button(tl!("Open")).clicked() {
                            acts.extend(p.view.service.act("download", wanted.clone()));
                        }
                        if !no_save && ui.button(tl!("Save as…")).clicked() {
                            acts.push(save_as(p, m, id, if named { name } else { &line }, unscanned));
                        }
                    }
                    if let Some(link) = browser
                        && ui.button(browser_label).on_hover_text(shown(link)).clicked()
                    {
                        acts.push(Action::OpenUrl(link.to_string()));
                    }
                });
            });
        });
    });
}

/// The words `body` of message `m` alone, `width` wide, their links opened on a click as in its bubble.
pub(crate) fn words(p: &Pane, ui: &mut Ui, m: &ChatMessage, body: &ChatText, width: f32, acts: &mut Vec<Action>) {
    text::body(ui, &p.t, body, &m.mentions, &p.words_of(), width, acts);
}

#[cfg(test)]
mod tests {
    use quatrelle_engine::model::dates::Clock;
    use quatrelle_engine::{ChatMembers, ChatService, Session};

    use super::super::{Reader, TeamsPictures};
    use super::*;
    use crate::conversations::ChatView;

    /// The card of a file of Webex's that stands so, `clicked` on a button of it (none: only looked at):
    /// what it says, and what it asks for.
    fn drawn(busy: bool, failed: Option<(FileWhy, Option<String>)>, clicked: Option<&str>) -> (Vec<String>, Vec<Action>) {
        let s = Session::open(None, Clock::new(1_791_979_200, 0));
        let (t, pics, members, c) = (Tokens::light(), TeamsPictures::default(), ChatMembers::default(), ConversationsUi::default());
        let reader = Reader { me: "me", tenant: "org", members: &members, teams_link: None };
        let p = Pane::of(&s, ChatView::of_webex(&s), t, &pics, &reader, true);
        let file = Attachment::Shared {
            id: "F1".into(),
            name: "plan.pdf".into(),
            path: None,
            link: Some("https://api.studio.example/v1/contents/F1".into()),
            size: Some(2_000),
            mime: None,
            preview: None,
            audio: false,
            voice: false,
            no_save: false,
        };
        let m = ChatMessage { id: "M1".into(), ..Default::default() };
        let ctx = egui::Context::default();
        let frame = |events: Vec<egui::Event>| {
            let (mut acts, mut texts) = (Vec::new(), Vec::new());
            let input = egui::RawInput { events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let stands = Stands { there: true, busy, failed: failed.clone() };
                card(&p, &c, ui, &m, &file, stands, 400.0, &mut acts);
            });
            out.textures_delta.clear();
            fn flat(s: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
                match s {
                    egui::Shape::Vec(v) => v.iter().for_each(|s| flat(s, out)),
                    egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().center())),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|s| flat(&s.shape, &mut texts));
            (texts, acts)
        };
        frame(vec![]);
        let (texts, _) = frame(vec![]);
        let mut acts = Vec::new();
        if let Some(button) = clicked {
            let at = texts.iter().find(|(t, _)| t == button).unwrap_or_else(|| panic!("no {button}: {texts:?}")).1;
            let press =
                |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            for e in [egui::Event::PointerMoved(at), press(true), press(false)] {
                acts.extend(frame(vec![e]).1);
            }
        }
        (texts.into_iter().map(|(t, _)| t).collect(), acts)
    }

    /// What was asked of the engine, and of the window: the params, and whether it is to be saved though
    /// it couldn't be checked.
    fn asked(acts: Vec<Action>) -> Vec<Value> {
        let of = |a| match a {
            Action::Run("webex.download", p) => Some(p),
            Action::Teams(TeamsAct::SaveShared { service: ChatService::Webex, unscanned, .. }) => Some(json!({"saved": unscanned})),
            _ => None,
        };
        acts.into_iter().filter_map(of).collect()
    }

    /// A file that couldn't be checked is fetched only by a click under the question that says so; any
    /// other way it is asked for as it is.
    #[test]
    fn only_a_yes_fetches_a_file_that_couldnt_be_checked() {
        let plain = json!({"message": "M1", "attachment": "F1"});
        let question = "Webex couldn't check this file. Open it anyway?";
        for failed in [None, Some((FileWhy::Scanning, None)), Some((FileWhy::Infected, None)), Some((FileWhy::Offline, None))] {
            let (texts, acts) = drawn(false, failed.clone(), Some("Open"));
            assert_eq!(asked(acts), std::slice::from_ref(&plain), "{failed:?}");
            assert!(!texts.iter().any(|t| t == question), "{failed:?}: {texts:?}");
            assert_eq!(texts.iter().any(|t| t == "This file couldn't be downloaded"), failed.is_some());
            assert_eq!(asked(drawn(false, failed, Some("Save as…")).1), [json!({"saved": false})]);
        }
        let unscanned = || Some((FileWhy::Unscanned, None));
        let (texts, acts) = drawn(false, unscanned(), Some("Open"));
        assert!(texts.iter().any(|t| t == question), "{texts:?}");
        assert_eq!(asked(acts), [json!({"message": "M1", "attachment": "F1", "unscanned": true})]);
        assert_eq!(asked(drawn(false, unscanned(), Some("Save as…")).1), [json!({"saved": true})]);
    }

    /// While it comes there is nothing to click, nor anything left of why it hadn't; its address is never
    /// offered.
    #[test]
    fn a_file_on_its_way_offers_nothing() {
        let (texts, _) = drawn(true, Some((FileWhy::Unscanned, None)), None);
        assert!(texts.iter().any(|t| t == "Downloading…"), "{texts:?}");
        assert!(!texts.iter().any(|t| ["Open", "Save as…", "Open in browser", "Open the link in the browser"].contains(&t.as_str())), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("antivirus") || t.contains("anyway")), "{texts:?}");
        assert!(!drawn(false, None, None).0.iter().any(|t| t.contains("browser")));
    }

    /// Why a file of Webex's didn't come never speaks of Teams, nor sends to a browser what has no page.
    #[test]
    fn a_failure_is_said_of_webex() {
        let whys = [FileWhy::TooBig, FileWhy::NoRoom, FileWhy::Refused, FileWhy::Offline, FileWhy::Stalled, FileWhy::Busy, FileWhy::Gone];
        for why in whys.into_iter().chain([FileWhy::Scanning, FileWhy::Infected, FileWhy::Unscanned]) {
            let said = files::why_said(Service::Webex, why, None);
            assert!(!said.is_empty() && !["Teams", "OneDrive", "browser"].iter().any(|w| said.contains(w)), "{why:?}: {said}");
        }
        assert_eq!(files::why_said(Service::Webex, FileWhy::Refused, Some("HTTP 403\n")), "Webex refused it (HTTP 403)");
        assert_eq!(files::why_said(Service::Teams, FileWhy::Refused, Some("HTTP 403")), "Teams refused it (HTTP 403)");
    }
}
