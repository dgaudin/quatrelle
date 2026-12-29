// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's files as cards: the icon by type, the name, the size, the host the link goes to,
//! and what can be done with it: "Open" (the engine downloads it, the window opens the saved
//! file: `app/actions/teams.rs`) and "Open in browser".
//!
//! What is hostile here: a file's link is the sender's. The host it goes to (out of its wrappers
//! when links are cleaned, as the mail shows it) is written on the card; "Link to another site"
//! (and no file-type icon) when what a click opens isn't the user's OneDrive nor their
//! organisation's SharePoint (a link check's wrapper stays: a sender can write one around any
//! address); "In another organization's OneDrive" when it is one, by its whole host: only the browser
//! opens such a file ([`assumed::FOREIGN_FILES`]), and it is offered alone. The link opens only on a
//! click, and only one a browser may be handed, as written
//! and as the window opens it (`parts::openable`); the pointer on "Open in browser" shows where.
//! Neither button is there for a stranger's file (`ChatRow::stranger`), until they are accepted.
//! "Open" asks the engine, which downloads by the file's id through the user's own sign-in, never
//! by the link. A file that could run a program says so on its card: it is shown in its folder,
//! not opened; one whose kind Quatrelle doesn't know says that instead.
//!
//! The image of a file on the organisation's own drives stands in its card's place (`files/image.rs`): a click
//! on it is "Open", and "Open in browser" is in its corner.

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::mime::{self, AttachmentKind};
use quatrelle_engine::model::addr::trust::url_host;
use quatrelle_engine::model::pim::teams::outside::assumed;
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, FileWhy, foreign_drive, one_line, own_drive};
use quatrelle_engine::{TeamsFileState, TeamsOpen, teams_open};
use serde_json::json;

use super::parts::{destination, openable, shown};
use super::previews::{Did, Over};
use super::{ConversationsUi, Pane, Service};
use crate::icons::{self, Icon};
use crate::theme;
use crate::{Action, widgets};

mod image;

/// Whose drive a file is on, by the host its link goes to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// The user's own OneDrive, or their organisation's SharePoint.
    Ours,
    /// Another organisation's.
    Foreign,
    /// Neither: any site, whatever its name looks like.
    Elsewhere,
}

fn whose(p: &Pane, url: &str) -> Whose {
    let drive = p.s.teams.drive_host.as_deref().or(p.s.prefs.teams.drive_host.as_deref());
    match url_host(url) {
        Some(host) if drive.is_some_and(|d| own_drive(&host, d)) => Whose::Ours,
        Some(host) if p.view.service == Service::Teams && foreign_drive(&host, drive) => Whose::Foreign,
        _ => Whose::Elsewhere,
    }
}

/// Why a file wasn't downloaded, in a sentence; its service's own code in brackets after "Teams refused
/// it" (the engine kept it only in the client's shape).
pub(super) fn why_said(service: Service, why: FileWhy, code: Option<&str>) -> String {
    let webex = match service {
        Service::Teams | Service::Talk => false,
        Service::Webex => true,
    };
    match why {
        // A browser isn't given a file of Webex's: it has no page of its own.
        FileWhy::TooBig if webex => tl!("This file is bigger than Quatrelle takes").to_string(),
        FileWhy::TooBig => tl!("It is bigger than Quatrelle downloads (100 MB): open it in the browser").to_string(),
        FileWhy::NoRoom => tl!("There isn't enough room on the disk").to_string(),
        FileWhy::Refused => {
            let refused = if webex { tl!("Webex refused it") } else { tl!("Teams refused it") };
            code.map_or_else(|| refused.to_string(), |code| format!("{refused} ({})", one_line(code)))
        }
        FileWhy::Offline if webex => tl!("Webex can't be reached").to_string(),
        FileWhy::Offline => tl!("Teams can't be reached").to_string(),
        FileWhy::Stalled => tl!("The download was too slow").to_string(),
        FileWhy::Busy if webex => tl!("Webex asks to wait: try again in a moment").to_string(),
        FileWhy::Busy => tl!("Too many files are being downloaded").to_string(),
        FileWhy::Gone => tl!("This file is no longer in the conversation").to_string(),
        FileWhy::Scanning => tl!("Your organization's antivirus is checking this file: try again in a moment").to_string(),
        FileWhy::Infected => tl!("Your organization's antivirus refused this file").to_string(),
        FileWhy::Unscanned => tl!("Webex couldn't check this file. Open it anyway?").to_string(),
    }
}

/// The message's files, each a card: its icon by type, its name, its size when known and the host
/// its link goes to; whose it is when that isn't the user's own; "Open" (not while it
/// downloads: "Downloading…"; a failure says why, and "Open" tries again; not for one of another
/// organisation's OneDrive) and "Open in browser"; or, for one that has it, its image alone.
pub(super) fn files(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, width: f32, acts: &mut Vec<Action>) {
    let t = &p.t;
    let stranger = p.view.service == Service::Teams && p.s.teams.row(&m.chat).is_some_and(|r| r.stranger);
    for a in &m.attachments {
        let Attachment::File { id, name, url, size } = a else { continue };
        // The user's own by what a click opens, as it is; written where it goes, without what
        // could turn it around.
        let clean = p.s.prefs.clean_links;
        let goes = destination(url, clean);
        let opens = if clean { mime::clean_link(url) } else { url.clone() };
        let whose_it_is = whose(p, &opens);
        // By the link as it came, which the engine goes by.
        let here = assumed::FOREIGN_FILES || whose(p, url) != Whose::Foreign;
        let host = url_host(&goes).map(|h| shown(&h.to_ascii_lowercase()));
        let state = p.s.teams.file_state(&m.id, id);
        // Not while it downloads (it would be asked twice); nothing to ask for without an address to a
        // file. (Nor in the browser, which has no folder to put it in: the sample's there.)
        let asks = here && !stranger && !url.is_empty() && !matches!(state, Some(TeamsFileState::Asked)) && !cfg!(target_arch = "wasm32");
        let open = || p.view.service.act("openFile", json!({"chat": m.chat, "message": m.id, "attachment": id}));
        // The sample's files are on no server.
        let browser = !stranger && openable(url, clean) && !p.s.sample_teams();
        if !stranger {
            // The image says all that its card would, unless something went wrong.
            if matches!(state, Some(TeamsFileState::Failed { .. })) {
                if image::above(p, c, ui, m, a, acts) && asks {
                    acts.extend(open());
                }
            } else {
                let line = shown(&one_line(name));
                let said = size.map_or_else(|| line.clone(), |size| format!("{line}\n{}", widgets::size_text(size)));
                let busy = matches!(state, Some(TeamsFileState::Asked));
                let over = Over { said: &said, save: false, browser: browser.then(|| (tl!("Open in browser"), shown(&goes))), busy };
                if let Some(did) = image::alone(p, c, ui, m, a, &over, acts) {
                    match did {
                        Some(Did::Open) if asks => acts.extend(open()),
                        Some(Did::Browser) => acts.push(Action::OpenUrl(url.clone())),
                        _ => {}
                    }
                    continue;
                }
            }
        }
        ui.add_space(4.0);
        egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(8).show(ui, |ui| {
            ui.set_max_width(width.min(340.0));
            ui.horizontal_top(|ui| {
                if whose_it_is != Whose::Elsewhere {
                    let icon = match mime::kind_of("", name) {
                        AttachmentKind::Image => Icon::Image,
                        AttachmentKind::Video => Icon::Video,
                        _ => Icon::File,
                    };
                    let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                    icons::paint(ui.painter(), r, icon, t.accent);
                }
                ui.vertical(|ui| {
                    let line = one_line(name);
                    let g = widgets::one_line(ui, &line, theme::bold(13.0), t.text, ui.available_width());
                    ui.label(g);
                    let said: Vec<String> = size.map(widgets::size_text).into_iter().chain(host.clone()).collect();
                    if !said.is_empty() {
                        ui.label(RichText::new(said.join(" · ")).size(11.5).color(t.dim));
                    }
                    match whose_it_is {
                        Whose::Ours => {}
                        Whose::Foreign => {
                            ui.add(egui::Label::new(RichText::new(tl!("In another organization's OneDrive")).size(11.5).color(t.dim)).wrap());
                        }
                        Whose::Elsewhere => {
                            ui.label(RichText::new(tl!("Link to another site")).size(11.5).color(t.warn));
                        }
                    }
                    match teams_open(name) {
                        // Not opened from here: the browser's.
                        _ if !here => {}
                        TeamsOpen::CouldRun => {
                            ui.label(
                                RichText::new(tl!("This file could run a program: it is shown in its folder, not opened.")).size(11.5).color(t.dim),
                            );
                        }
                        TeamsOpen::Unknown => {
                            ui.label(
                                RichText::new(tl!("Quatrelle doesn't know this kind of file: it is shown in its folder, not opened."))
                                    .size(11.5)
                                    .color(t.dim),
                            );
                        }
                        TeamsOpen::Opened => {}
                    }
                    match state {
                        Some(TeamsFileState::Asked) => {
                            ui.label(RichText::new(tl!("Downloading…")).size(11.5).color(t.dim));
                        }
                        Some(TeamsFileState::Failed { why, code }) => {
                            ui.label(RichText::new(tl!("This file couldn't be downloaded")).size(11.5).color(t.danger));
                            ui.label(RichText::new(why_said(p.view.service, *why, code.as_deref())).size(11.5).color(t.dim));
                        }
                        _ => {}
                    }
                    ui.horizontal_wrapped(|ui| {
                        if asks && ui.button(tl!("Open")).clicked() {
                            acts.extend(open());
                        }
                        if browser && ui.button(tl!("Open in browser")).on_hover_text(shown(&goes)).clicked() {
                            acts.push(Action::OpenUrl(url.clone()));
                        }
                    });
                });
            });
        });
    }
}
