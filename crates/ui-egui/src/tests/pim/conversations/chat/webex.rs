// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Webex's module: the rail's button (only once its messaging is on), what it opens, its list
//! and its open space. The tests set the settings its switch would.

use quatrelle_engine::model::pim::teams::{ChatMessage, ChatText, Member, Sender};
use quatrelle_engine::model::pim::webex::{self, MayWrite, WebexMe, app_link};

use super::super::super::super::pictures::raster::Screen;
use super::super::writing::SIZE;
use super::super::*;
use super::talk::texts;
use super::{para, said, words};
use crate::Action;

mod chat;
pub(super) mod list;
mod new;
mod options;
mod pictures;
mod unsent;
mod writing;

/// Who is signed in.
pub(super) fn me() -> WebexMe {
    WebexMe { id: "UEVPUExFL2FuYQ".into(), name: "Ana Exemple".into(), address: "ana@studio.example".into(), org: "T1JHL3N0dWRpbw".into() }
}

/// The app in Webex, its messaging on and allowed, its jobs kept.
pub(super) fn webex_app(name: &str) -> (MailApp, std::path::PathBuf, Shared<Job>) {
    let (mut a, dir) = app(name);
    let (jobs, events) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(Vec::new())));
    a.backend = Box::new(Teams { jobs: jobs.clone(), events });
    a.session.prefs.webex_client_id = "C1".into();
    a.session.prefs.webex_chat.on = true;
    a.session.apply(MailEvent::WebexSignedIn { user: Some(me().address), me: Some(me()), error: None });
    a.session.webex_chats.status = Status::UpToDate;
    a.session.module = quatrelle_engine::Module::Webex;
    (a, dir, jobs)
}

/// A group's row.
pub(super) fn space(id: &str, name: &str, unread: u32) -> ChatRow {
    ChatRow { name: name.into(), members: 0, ..row(id, unread) }
}

/// A message of the open space from someone, by their id.
pub(super) fn from(id: &str, who: &str, name: &str, secs: i64, text: &str) -> ChatMessage {
    let sender = Sender::User { id: who.into(), name: name.into(), identity_type: None, tenant_id: None };
    ChatMessage { chat: "Uk9PTTE".into(), ..said(id, sender, NOW - 3000 + secs, para(vec![words(text)])) }
}

/// The space open in most of these tests, and those in it besides the user: one of their organisation, one
/// of another.
pub(super) const ROOF: &str = "Uk9PTTE";
pub(super) const BRUNO: &str = "UEVPUExFL2JydW5v";
pub(super) const KARIM: &str = "UEVPUExFL2thcmlt";

pub(super) fn member(id: &str, name: &str, org: Option<&str>) -> Member {
    let of = if org == Some(me().org.as_str()) { "studio.example" } else { "fabrikam.example" };
    let address = format!("{}@{of}", name.split(' ').next().unwrap_or_default().to_lowercase());
    Member { user_id: id.into(), name: name.into(), address, tenant_id: org.map(str::to_string), ..Default::default() }
}

/// A message of the open space, of these words.
pub(super) fn of(id: &str, who: &str, name: &str, secs: i64, body: ChatText) -> ChatMessage {
    ChatMessage { body, ..from(id, who, name, secs, "") }
}

/// The group "Roof" open, its three members known, with `messages`; its fonts from frames of it whole.
pub(super) fn roof(name: &str, messages: Vec<ChatMessage>) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir, _) = webex_app(name);
    let w = &mut a.session.webex_chats;
    let at = |ago: i64| Some((NOW - ago) * 1000);
    w.rows = vec![
        ChatRow { members: 3, external: true, at: at(600), ..space(ROOF, "Roof", 0) },
        ChatRow { at: at(90_000), ..space("Uk9PTTI", "Garden", 0) },
    ];
    w.open = Some(ROOF.into());
    w.members = [
        member(&me().id, "Ana Exemple", Some(&me().org)),
        member(BRUNO, "Bruno Lemaire", Some(&me().org)),
        member(KARIM, "Karim Exemple", Some("T1JHL2ZhYnJpa2Ft")),
    ]
    .into_iter()
    .collect();
    w.window = messages.into();
    let ctx = egui::Context::default();
    texts(&ctx, &mut a);
    (a, dir, ctx)
}

/// The same, a conversation of two with Karim.
pub(super) fn with_karim(name: &str, messages: Vec<ChatMessage>) -> (MailApp, std::path::PathBuf, egui::Context) {
    let link = app_link(webex::AppLink::Im, "karim@fabrikam.example");
    let (mut a, dir, ctx) = roof(name, messages);
    let w = &mut a.session.webex_chats;
    let at = Some((NOW - 600) * 1000);
    w.rows[0] = ChatRow { kind: ChatKind::OneOnOne, person: Some(KARIM.into()), external: true, at, link, ..space(ROOF, "Karim Exemple", 0) };
    (a, dir, ctx)
}

fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
    match s {
        egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
        s => out.push(s),
    }
}

pub(super) fn size() -> egui::Vec2 {
    egui::vec2(SIZE.0 as f32, SIZE.1 as f32)
}

/// The module's right pane alone, given `events`: what it asked for, what it drew, and the names of its
/// controls with where they are.
pub(super) struct Drawn {
    pub(super) acts: Vec<Action>,
    pub(super) texts: Vec<(String, egui::Rect)>,
    pub(super) named: Vec<(String, egui::Rect)>,
}

impl Drawn {
    pub(super) fn text(&self, text: &str) -> egui::Rect {
        rect_of(&self.texts, |t| t == text).unwrap_or_else(|| panic!("{text:?} isn't in {:?}", self.texts))
    }

    pub(super) fn has(&self, text: &str) -> bool {
        shown(&self.texts, text)
    }

    pub(super) fn control(&self, name: &str) -> Option<egui::Rect> {
        rect_of(&self.named, |t| t == name)
    }
}

pub(super) fn pane(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Drawn {
    pane_with(ctx, a, events, crate::panes::webex::chat)
}

pub(super) fn pane_with(
    ctx: &egui::Context,
    a: &mut MailApp,
    events: Vec<Event>,
    draw: impl Fn(&quatrelle_engine::Session, &mut crate::UiState, &mut egui::Ui, &mut Vec<Action>),
) -> Drawn {
    ctx.enable_accesskit();
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size())), events, ..Default::default() };
    let mut acts = Vec::new();
    let mut out = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default().show(ui, |ui| draw(&a.session, &mut a.ui, ui, &mut acts));
    });
    out.textures_delta.clear();
    let mut shapes = Vec::new();
    out.shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
    let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
    let place = |n: &egui::accesskit::Node| {
        let b = n.bounds()?;
        Some(egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)))
    };
    let named = nodes.iter().filter_map(|(_, n)| Some((n.label()?.to_string(), place(n)?))).collect();
    Drawn { acts, texts: texts_of(&shapes), named }
}

/// `events` given to the pane a frame each, then one more: what it asked for.
pub(super) fn typed(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<Action> {
    events.into_iter().map(|e| vec![e]).chain([vec![]]).flat_map(|e| pane(ctx, a, e).acts).collect()
}

/// A click at `at` in the pane: what it asked for.
pub(super) fn click(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) -> Vec<Action> {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    typed(ctx, a, vec![Event::PointerMoved(at), press(true), press(false)])
}

/// The box of the open space given the keyboard: a click on its hint.
pub(super) fn focus(ctx: &egui::Context, a: &mut MailApp) {
    let at = pane(ctx, a, vec![]).text("Write a message").center();
    click(ctx, a, at);
}

pub(super) fn text(s: &str) -> Event {
    Event::Text(s.into())
}

pub(super) fn enter() -> Event {
    key(Key::Enter, Modifiers::NONE)
}

/// The params of the commands `id` asked for.
pub(super) fn asked(acts: &[Action], id: &str) -> Vec<serde_json::Value> {
    acts.iter().filter_map(|x| if let Action::Run(i, p) = x { (*i == id).then(|| p.clone()) } else { None }).collect()
}

/// The window painted, for the pictures: `QUATRELLE_FRAME_PNG` set to a folder, each frame asked for is
/// kept there; in Arabic with the font `QUATRELLE_FRAME_RTL_FONT` names, if any.
pub(super) struct Looks {
    screen: Screen,
    /// How many times it was looked at: each has its fonts, so that a frame drawn elsewhere meanwhile
    /// keeps none of their letters from it.
    times: usize,
}

impl Default for Looks {
    fn default() -> Looks {
        Looks { screen: Screen::new(size(), 1.5), times: 0 }
    }
}

impl Looks {
    fn fonts(&mut self, ctx: &egui::Context) {
        self.times += 1;
        let mut defs = egui::FontDefinitions::default();
        if let Some(font) = defs.font_data.values().next().cloned() {
            defs.font_data.insert(format!("look-{}", self.times), font);
        }
        if let Some(font) = std::env::var_os("QUATRELLE_FRAME_RTL_FONT").and_then(|p| std::fs::read(p).ok()) {
            defs.font_data.insert("rtl".into(), std::sync::Arc::new(egui::FontData::from_owned(font)));
            defs.families.values_mut().for_each(|f| f.push("rtl".into()));
        }
        let bold = defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        defs.families.insert(egui::FontFamily::Name("bold".into()), bold);
        ctx.set_fonts(defs);
    }

    /// The window once settled, kept as `webex-{name}.png`: its texts.
    pub(super) fn paint(&mut self, ctx: &egui::Context, a: &mut MailApp, name: &str) -> Vec<(String, egui::Rect)> {
        self.fonts(ctx);
        for _ in 0..8 {
            self.screen.frame(ctx, |ui| a.ui(ui));
        }
        let out = self.screen.frame(ctx, |ui| a.ui(ui));
        let mut shapes = Vec::new();
        out.shapes.iter().for_each(|s| flat(s.shape.clone(), &mut shapes));
        if let Some(d) = std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from) {
            let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, size());
            self.screen.pixels(ctx, out, whole).save(d.join(format!("webex-{name}.png"))).unwrap();
        }
        texts_of(&shapes)
    }

    /// `name` in light, in dark, what is on screen checked by its texts; then in Arabic and in French.
    pub(super) fn all(&mut self, ctx: &egui::Context, a: &mut MailApp, name: &str, check: impl Fn(&[(String, egui::Rect)])) {
        for (dark, theme) in [(false, "light"), (true, "dark")] {
            a.ui.dark = Some(dark);
            check(&self.paint(ctx, a, &format!("{name}-{theme}")));
        }
        a.ui.dark = Some(false);
        for (code, language) in [("ar", "arabic"), ("fr", "french")] {
            a.ui.language = code.into();
            self.paint(ctx, a, &format!("{name}-{language}"));
        }
        a.ui.language = "en".into();
        texts(ctx, a);
        crate::i18n::set_current(crate::i18n::Lang::EN);
    }
}

fn shown(all: &[(String, egui::Rect)], text: &str) -> bool {
    all.iter().any(|(t, _)| t == text)
}

/// The rail's button: only once the messaging is on; its unread messages over it; and, not allowed yet,
/// it leads to the Options rather than to an empty list.
#[test]
fn the_webex_button_shows_only_once_its_messaging_is_on() {
    let (mut a, dir) = app("webex-rail");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let in_rail = |a: &mut MailApp, label: &str| {
        for _ in 0..3 {
            frame(&ctx, a, vec![]);
        }
        labelled(&ctx, a).iter().any(|(l, x)| l == label && *x < 48.0)
    };
    // The meetings' sign-in alone changes nothing.
    a.session.apply(MailEvent::WebexSignedIn { user: Some(me().address), me: None, error: None });
    assert!(in_rail(&mut a, "Mail") && !in_rail(&mut a, "Webex"));
    a.session.prefs.webex_chat.on = true;
    assert!(in_rail(&mut a, "Webex"));
    // Not allowed: the module can't be shown, and a click on its button opens the Options.
    assert!(a.session.run("view.module", &json!({"name": "webex"})).is_err());
    let at = texts(&ctx, &mut a).into_iter().find(|(t, r)| t == "Webex" && r.left() < 48.0).expect("its name under its icon").1.center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, 800.0));
    assert!(a.ui.backstage.is_some() && a.session.module == quatrelle_engine::Module::Mail);
    a.ui.backstage = None;
    a.session.apply(MailEvent::WebexSignedIn { user: Some(me().address), me: Some(me()), error: None });
    a.session.webex_chats.rows = vec![space("Uk9PTTE", "Roof", 3)];
    assert!(in_rail(&mut a, "Webex, unread: 3"));
    a.act(Action::Run("view.module", json!({"name": "webex"})));
    assert_eq!(a.session.module, quatrelle_engine::Module::Webex);
    let _ = std::fs::remove_dir_all(dir);
}

/// Its list and its open space are the ones the other conversations are drawn with: a row opens its
/// space, one's own message is on the right, and a space closed to writing has no box.
#[test]
fn its_spaces_are_drawn_as_conversations() {
    let (mut a, dir, jobs) = webex_app("webex-drawn");
    let ctx = egui::Context::default();
    let seen = texts(&ctx, &mut a);
    assert!(shown(&seen, "No conversations yet") && shown(&seen, "Choose a conversation"), "{seen:?}");
    a.session.webex_chats.rows = vec![space("Uk9PTTE", "Roof", 0), space("Uk9PTTI", "Garden", 2)];
    let seen = texts(&ctx, &mut a);
    let at = seen.iter().find(|(t, _)| t == "Roof").unwrap_or_else(|| panic!("{seen:?}")).1.center();
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, 800.0));
    assert_eq!(a.session.webex_chats.open.as_deref(), Some("Uk9PTTE"));
    let asked = webex::Job::Open { chat: Some("Uk9PTTE".into()), focused: true };
    assert!(jobs.borrow().iter().any(|j| *j == Job::WebexChat { job: asked.clone() }), "{:?}", jobs.borrow());
    a.session.webex_chats.window =
        [from("TTE", "UEVPUExFL2thcmlt", "Karim Exemple", 1, "Here is the plan"), from("TTI", &me().id, "Ana Exemple", 2, "Thirty-five percent")]
            .into();
    let seen = texts(&ctx, &mut a);
    let of = |text: &str| seen.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text}: {seen:?}")).1;
    assert!(of("Thirty-five percent").left() > of("Here is the plan").right(), "mine on the right");
    assert!(shown(&seen, "Karim Exemple") && shown(&seen, "Write a message"));
    a.session.webex_chats.may_write = MayWrite::Moderators;
    assert!(!shown(&texts(&ctx, &mut a), "Write a message"), "no box where only moderators write");
    let _ = std::fs::remove_dir_all(dir);
}

/// Its switch is in the Options as the command is taken: both or neither.
#[test]
fn the_options_offer_it_as_the_commands_do() {
    let (mut a, dir) = app("webex-offered");
    assert_eq!(a.session.run("webex.chat", &json!({"on": true})).is_ok(), webex::WRITTEN);
    a.session.prefs.webex_chat.on = false;
    a.act(Action::WebexOptions);
    let ctx = egui::Context::default();
    // Tall enough for the whole card.
    let size = egui::vec2(1280.0, 2400.0);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let seen = texts_of(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(shown(&seen, "Client secret"), "the Webex card is shown: {seen:?}");
    assert_eq!(shown(&seen, "Use Webex messaging"), webex::WRITTEN);
    let _ = std::fs::remove_dir_all(dir);
}

/// Quatrelle started again: the messaging goes on with the settings kept, which come once the session is
/// open; offline from the last time, it is told so first, and asks for nothing.
#[test]
fn it_goes_on_once_the_settings_are_read() {
    let (a, dir, _) = webex_app("webex-restart");
    let mut kept = a.saved_state();
    let _ = std::fs::remove_dir_all(dir);
    for offline in [false, true] {
        kept["prefs"]["workOffline"] = json!(offline);
        let (mut a, dir) = app("webex-restarted");
        let jobs = Rc::new(RefCell::new(Vec::new()));
        a.backend = Box::new(Teams { jobs: jobs.clone(), events: Rc::default() });
        a.restore_state(&kept);
        a.flush_jobs();
        assert_eq!(a.session.prefs.work_offline, offline);
        let of = |j: &Job| match j {
            Job::WorkOffline { on: true } => Some("offline"),
            Job::WebexChat { job: webex::Job::Start { me: who, .. } } if *who == me() => Some("start"),
            _ => None,
        };
        let told: Vec<&str> = jobs.borrow().iter().filter_map(of).collect();
        assert_eq!(told, if offline { vec!["offline", "start"] } else { vec!["start"] });
        assert!(a.session.webex_unavailable().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Keeps the addresses the window opens.
struct Opening(Rc<RefCell<Vec<String>>>);

impl crate::Services for Opening {
    fn clock(&self) -> (i64, i32) {
        (NOW, 0)
    }
    fn open_path(&mut self, _: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn open_url(&mut self, url: &str) -> Result<(), String> {
        self.0.borrow_mut().push(url.into());
        Ok(())
    }
}

/// Hostile: only a link made here from an address reaches the Webex application.
#[test]
fn only_its_own_links_open_the_webex_application() {
    let (mut a, dir) = app("webex-app-links");
    let opened = Rc::new(RefCell::new(Vec::new()));
    a.services = Box::new(Opening(opened.clone()));
    let links = [
        "webexteams://im?email=a@b&sip=c",
        "webexteams://im?space=Uk9PTQ",
        "https://studio.example",
        "file:///etc/passwd",
        "webexteams://im?email=ana@studio.example\n--x",
    ];
    for link in links {
        a.act(Action::OpenWebexApp(link.into()));
    }
    assert_eq!(*opened.borrow(), [""; 0]);
    let own = app_link(webex::AppLink::Call, "karim@fabrikam.example").unwrap();
    a.act(Action::OpenWebexApp(own.clone()));
    assert_eq!(*opened.borrow(), [own]);
    let _ = std::fs::remove_dir_all(dir);
}
