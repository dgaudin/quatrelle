// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the threads as the conversations' screen draws them, for Talk's conversations and for
//! Teams' to come alike, on a [`ChatView`] made here: the first message of one, the band, the list, one
//! open, and the title of one being begun (`threads/title.rs`). What Talk makes of them is in
//! `talk/rooms/threads.rs`. With `QUATRELLE_FRAME_PNG` set to a folder, they are painted there.

use std::collections::VecDeque;

use quatrelle_engine::ChatMembers;
use quatrelle_engine::model::NextcloudCaps;
use quatrelle_engine::model::pim::talk::row_id;
use quatrelle_engine::model::pim::teams::{Fresh, ThreadMark, ThreadSummary};

use super::talk::{open, room, rooms, talk_app};
use super::*;
use crate::conversations::{ChatDraft, ConversationsUi, draft, refused};
use crate::i18n::{Lang, set_current};
use crate::panes::conversations::{
    ChatView, Reader, Service, ThreadView, begin_thread, show_chat, takes_escape, thread_list, thread_pane, thread_widths,
};

const HEAD: &str = "Where is the March delivery?";
const TITLES: [&str; 3] = ["Thread title", "A thread title is at most 200 characters", "Give the thread a title"];

/// A thread of root `root`, last answered `ago` seconds ago.
fn thread(root: &str, title: Option<&str>, replies: u32, ago: i64) -> ThreadSummary {
    ThreadSummary {
        root: root.into(),
        title: title.map(Into::into),
        replies,
        last_at: (NOW - ago) * 1000,
        last_from: user("u-lea", "Léa Modèle"),
        last_line: "It left yesterday".into(),
        ..ThreadSummary::default()
    }
}

fn delivery() -> ThreadSummary {
    ThreadSummary { fresh: Fresh::Some, followed: true, ..thread("5", Some("Delivery"), 4, 60) }
}

fn message(id: i64, text: &str) -> ChatMessage {
    said(&id.to_string(), user("u-ana", "Ana Exemple"), NOW - 9000 + id, para(vec![words(text)]))
}

/// What is drawn of a service's conversation, alone in the window.
struct Screen {
    a: MailApp,
    dir: std::path::PathBuf,
    ctx: egui::Context,
    service: Service,
    /// Whether threads are apart from the conversation.
    apart: bool,
    threads: Vec<ThreadSummary>,
    window: VecDeque<ChatMessage>,
    size: egui::Vec2,
}

struct Drawn {
    texts: Vec<(String, egui::Rect)>,
    /// What a screen reader is told of the controls and the texts.
    said: Vec<(String, egui::Rect)>,
    /// What has the keyboard, by the name a screen reader says.
    focused: Option<String>,
    acts: Vec<Action>,
}

impl Drawn {
    fn text(&self, text: &str) -> Vec<egui::Rect> {
        self.texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect()
    }

    fn named(&self, name: &str) -> egui::Rect {
        self.said.iter().find(|(l, _)| l == name).map(|(_, r)| *r).unwrap_or_else(|| panic!("{name:?} isn't in {:?}", self.said))
    }
}

/// What was asked: each command and its params.
fn asked(acts: &[Action]) -> Vec<(&'static str, serde_json::Value)> {
    acts.iter().filter_map(|a| if let Action::Run(id, p) = a { Some((*id, p.clone())) } else { None }).collect()
}

impl Screen {
    /// Message 5 begins "Delivery", between two others.
    fn new(name: &str, service: Service) -> Screen {
        let mut s = Screen::unseen(name, service);
        // The fonts come with a frame of the whole window.
        frame_shapes(&s.ctx, &mut s.a, vec![], egui::vec2(900.0, 700.0));
        s
    }

    /// The same, before its first frame.
    fn unseen(name: &str, service: Service) -> Screen {
        let name = format!("threads-{name}-{service:?}").to_lowercase();
        let (mut a, dir) = match service {
            Service::Teams => {
                let (a, dir, _) = chat_app(&name, group_row(), TEAMS_LINK, vec![]);
                (a, dir)
            }
            Service::Talk => {
                let (mut a, dir, _) = talk_app(&name);
                let caps = NextcloudCaps { talk: true, chat: true, threads: true, silent: true, ..Default::default() };
                a.session.apply(MailEvent::NextcloudChecked { account: "sample".into(), caps: Some(caps), error: None, token_user: None });
                rooms(&mut a, "sample", vec![room("r1", "Budget 2027", 300)], vec![]);
                open(&mut a, "r1");
                (a, dir)
            }
            Service::Webex => panic!("it has no thread apart"),
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        a.ui.dark = Some(false);
        let window = [message(4, "Good morning"), message(5, HEAD), message(8, "See you on Monday")].into();
        Screen { a, dir, ctx, service, apart: true, threads: vec![delivery()], window, size: egui::vec2(700.0, 600.0) }
    }

    fn chat(&self) -> String {
        if self.service == Service::Talk { row_id("sample", "r1") } else { CHAT.into() }
    }

    fn frame(&mut self, events: Vec<Event>) -> Drawn {
        self.draw(events, |s, st, ui, view, row, reader, acts| show_chat(s, st, ui, view, row, reader, |_, _, _| {}, acts))
    }

    /// A frame of `drawn`, on this conversation as its service's screen would have it.
    #[allow(clippy::type_complexity)]
    fn draw(
        &mut self,
        events: Vec<Event>,
        mut drawn: impl FnMut(&quatrelle_engine::Session, &mut crate::UiState, &mut egui::Ui, ChatView, &ChatRow, &Reader, &mut Vec<Action>),
    ) -> Drawn {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)), events, ..Default::default() };
        let (mut acts, chat) = (Vec::new(), self.chat());
        let (service, apart, threads, window) = (self.service, self.apart, &self.threads, &self.window);
        let (s, st) = (&self.a.session, &mut self.a.ui);
        let mut out = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                let members = ChatMembers::default();
                let (view, row) = match service {
                    Service::Teams => (ChatView::of_teams(s), s.teams.row(&chat)),
                    Service::Talk => (ChatView::of_talk(s), s.talk_chats.row(&chat)),
                    Service::Webex => (ChatView::of_webex(s), s.webex_chats.row(&chat)),
                };
                let mut view = ChatView { window, threads: if apart { threads } else { &[] }, ..view };
                view.can.threads = apart;
                let reader = Reader { me: "u-me", tenant: TENANT_ID, members: &members, teams_link: None };
                drawn(s, st, ui, view, row.expect("listed"), &reader, &mut acts);
            });
        });
        out.textures_delta.clear();
        let (nodes, focus) = out.platform_output.accesskit_update.map(|u| (u.nodes, Some(u.focus))).unwrap_or_default();
        let focused = nodes.iter().find(|(id, _)| Some(*id) == focus).and_then(|(_, n)| n.label().map(str::to_string));
        let at = |b: egui::accesskit::Rect| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
        let said = nodes.iter().filter_map(|(_, n)| Some((n.label().or(n.value())?.to_string(), n.bounds().map(at)?))).collect();
        let mut shapes = Vec::new();
        out.shapes.into_iter().for_each(|s| flat(s.shape, &mut shapes));
        Drawn { texts: texts_of(&shapes), said, focused, acts }
    }

    fn settled(&mut self) -> Drawn {
        (0..5).for_each(|_| drop(self.frame(vec![])));
        self.frame(vec![])
    }

    /// `events`, each in a frame of its own, and what was asked meanwhile.
    fn after(&mut self, events: Vec<Vec<Event>>) -> Vec<Action> {
        let mut acts = Vec::new();
        for e in events.into_iter().chain([vec![], vec![]]) {
            acts.extend(self.frame(e).acts);
        }
        acts
    }

    fn click(&mut self, at: egui::Pos2) -> Vec<Action> {
        self.after(click(at))
    }

    fn draft(&mut self) -> &mut ChatDraft {
        let chat = self.chat();
        draft(&mut self.a.ui.conversations, &chat)
    }

    /// The title over the box, its words, and how many files it has.
    fn holds(&mut self) -> (Option<String>, String, usize) {
        let d = self.draft();
        (d.title.clone(), d.text.clone(), d.parts.len())
    }

    /// The thread of the box begun, `title` typed and Enter, then `text` and Enter: what was asked.
    fn begun(&mut self, title: &str, text: &str) -> Vec<Action> {
        let chat = self.chat();
        begin_thread(&mut self.a.ui.conversations, &chat);
        self.settled();
        let enter = || vec![key(Key::Enter, Modifiers::NONE)];
        let typed = |t: &str| if t.is_empty() { vec![] } else { vec![Event::Text(t.into())] };
        self.after(vec![typed(title), enter(), vec![], typed(text), enter()])
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        set_current(Lang::EN);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn flat(s: egui::Shape, out: &mut Vec<egui::Shape>) {
    match s {
        egui::Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
        s => out.push(s),
    }
}

fn click(at: egui::Pos2) -> Vec<Vec<Event>> {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]]
}

fn both(name: &str) -> [Screen; 2] {
    [Screen::new(name, Service::Talk), Screen::new(name, Service::Teams)]
}

/// The first message of a thread: its title over its words, then one control that says it all, to the
/// eye and to a screen reader; a click, or Enter with the keyboard on it, asks for the thread.
#[test]
fn the_first_message_of_a_thread_leads_to_it() {
    const SAID: &str = "Thread: Delivery, 4 replies, New replies, You follow this thread";
    for mut s in both("head") {
        let seen = s.settled();
        let (title, words) = (seen.text("Delivery"), seen.text(HEAD)[0]);
        assert_eq!(title.len(), 2, "over its words, and in the band: {:?}", seen.texts);
        assert!(title.iter().any(|r| r.bottom() <= words.top() + 1.0 && (r.left() - words.left()).abs() < 30.0), "{title:?} over {words:?}");
        let line = seen.texts.iter().find(|(t, _)| t.starts_with("4 replies · last at ")).expect("how many, and when").1;
        assert!(line.top() >= words.bottom() && seen.text("New replies").iter().any(|r| r.left() > line.right() && r.top() < line.bottom()));
        assert!(seen.text("See you on Monday")[0].top() > line.bottom());
        let all: Vec<_> = seen.said.iter().filter(|(l, r)| l == SAID && r.top() > words.top()).map(|(_, r)| *r).collect();
        assert_eq!(all.len(), 1, "one control for the pointer, the keyboard and a reader: {:?}", seen.said);
        let ask = ("talk.openThread", json!({"chat": s.chat(), "thread": "5"}));
        let clicked = asked(&s.click(all[0].center()));
        // Teams has no such command yet: nothing is asked.
        assert_eq!(clicked, if s.service == Service::Talk { vec![ask.clone()] } else { vec![] });
        // From the band's, Tab comes to this one, and Enter does as a click.
        let mut met = 0;
        for _ in 0..40 {
            s.frame(vec![key(Key::Tab, Modifiers::NONE)]);
            met += usize::from(s.frame(vec![]).focused.as_deref() == Some(SAID));
            if met == 2 {
                break;
            }
        }
        assert_eq!(met, 2, "both are met");
        assert_eq!(asked(&s.after(vec![vec![key(Key::Enter, Modifiers::NONE)]])), clicked);
    }
}

/// When it was last answered is an hour today, a day before; and isn't said when only the message says
/// there is a thread, which doesn't tell.
#[test]
fn a_thread_says_when_it_was_last_answered() {
    let mut s = Screen::new("when", Service::Talk);
    let line =
        |s: &mut Screen| s.settled().texts.into_iter().map(|(t, _)| t).find(|t| t.contains("repl") && !t.starts_with("New")).unwrap_or_default();
    s.threads = vec![thread("5", Some("Delivery"), 1, 60)];
    assert!(line(&mut s).starts_with("1 reply · last at "), "{}", line(&mut s));
    s.threads = vec![thread("5", Some("Delivery"), 4, 3 * 86_400)];
    let past = line(&mut s);
    assert!(past.starts_with("4 replies · ") && !past.contains("last at"), "{past}");
    s.threads.clear();
    s.window[1].thread = Some(ThreadMark { root: "5".into(), title: Some("Delivery".into()), replies: Some(3) });
    assert_eq!(line(&mut s), "3 replies");
    s.window[1].thread = Some(ThreadMark { root: "5".into(), title: Some("Delivery".into()), replies: Some(0) });
    assert_eq!(s.settled().text("Reply in the thread").len(), 1);
    // Deleted, its title and the way in stay.
    s.window[1].deleted = Some(NOW * 1000);
    let gone = s.settled();
    assert_eq!((gone.text("Delivery").len(), gone.text("This message was deleted").len(), gone.text("Reply in the thread").len()), (1, 1, 1));
}

/// The looks of it in the whole window, painted when pictures are asked for: a conversation with the
/// first message of a thread, the band and a title being typed, the thread open or the list beside it,
/// light and dark, wide and narrow, from left to right and from right to left.
#[test]
fn the_looks_of_a_conversation_and_its_threads() {
    use quatrelle_engine::OpenThread;
    use quatrelle_engine::model::pim::talk::{self, ThreadPage};
    let mut s = Screen::unseen("looks", Service::Talk);
    let (chat, dir) = (s.chat(), std::env::var_os("QUATRELLE_FRAME_PNG").map(std::path::PathBuf::from));
    let event = |event| MailEvent::Talk { event };
    let from = |id: i64, who: &str, name: &str, text: &str| ChatMessage { chat: "r1".into(), sender: user(who, name), ..message(id, text) };
    let mine = |id, text: &str| ChatMessage { chat: "r1".into(), sender: user("ana", "Ana"), ..message(id, text) };
    let threads = vec![delivery(), ThreadSummary { fresh: Fresh::Some, ..thread("2", Some("Purchases"), 1, 3 * 86_400) }];
    s.a.session.talk_chats.threads.apart = true;
    let told = talk::Event::Threads {
        account: "sample".into(),
        room: "r1".into(),
        threads: [threads, vec![thread("3", Some("Offices"), 12, 9 * 86_400)]].concat(),
        up_to: 9,
    };
    s.a.session.apply(event(told));
    let all = vec![
        from(1, "bruno", "Bruno Modèle", "Good morning. The figures of February are in the shared folder."),
        from(5, "lea", "Léa Modèle", HEAD),
        mine(8, "The meeting is on Monday at ten, in the small room: bring the figures."),
        from(9, "bruno", "Bruno Modèle", "Noted."),
    ];
    let messages = |messages| talk::Event::Messages { account: "sample".into(), room: "r1".into(), messages, older: false, more_before: false };
    s.a.session.apply(event(messages(all)));
    let mut open = OpenThread::default();
    open.root = 5;
    let page = ThreadPage {
        summary: delivery(),
        head: Some(ChatMessage { created: (NOW - 86_400) * 1000, ..from(5, "lea", "Léa Modèle", HEAD) }),
        messages: vec![
            from(6, "bruno", "Bruno Modèle", "It left yesterday."),
            mine(7, "Then it is here on Thursday."),
            from(10, "lea", "Léa Modèle", "Noted, thank you."),
        ],
        ..ThreadPage::default()
    };
    let mut tex = Textures::default();
    let ctx = s.ctx.clone();
    begin_thread(&mut s.a.ui.conversations, &chat);
    s.draft().title = Some("Delivery of April".into());
    for (name, dark, wide, lang, beside) in [
        ("title-light", false, 1100, "en", 0),
        ("list-dark", true, 1400, "fr", 1),
        ("list-arabic", false, 1400, "ar", 1),
        ("open-light", false, 1500, "fr", 2),
        ("open-dark", true, 1500, "fr", 2),
        ("open-arabic", false, 1500, "ar", 2),
        ("open-tight", false, 1130, "fr", 2),
        ("open-narrow", true, 800, "fr", 2),
    ] {
        s.a.ui.language = lang.into();
        s.a.ui.dark = Some(dark);
        if beside > 0 {
            s.draft().title = None;
        }
        s.a.ui.conversations.threads.listed = (beside == 1).then(|| chat.clone());
        if beside == 2 && s.a.session.talk_chats.thread.is_none() {
            s.a.session.talk_chats.thread = Some(std::mem::take(&mut open));
            s.a.session.apply(event(talk::Event::Thread {
                account: "sample".into(),
                room: "r1".into(),
                thread: 5,
                page: Ok(Box::new(page.clone())),
            }));
        }
        for _ in 0..8 {
            frame_with_size(&ctx, &mut s.a, &mut tex, vec![], None, (wide, 760));
        }
        let png = dir.as_ref().map(|d| d.join(format!("threads-{name}.png")));
        let (_, shapes) = frame_with_size(&ctx, &mut s.a, &mut tex, vec![], png, (wide, 760));
        let texts = texts_of(&shapes);
        let there = |t: &str| texts.iter().filter(|(x, _)| x == t).count();
        assert_eq!(there(HEAD), if beside == 2 && wide > 1000 { 2 } else { 1 }, "{name}: {texts:?}");
        assert_eq!(there("Delivery of April"), usize::from(beside == 0), "{name}");
    }
}

/// Where threads aren't apart, Teams' chats and a server without them, what a message says of one
/// changes nothing of what is drawn.
#[test]
fn nothing_is_drawn_where_threads_are_not_apart() {
    for mut s in both("apart") {
        s.apart = false;
        let without = s.settled();
        let mark = ThreadMark { root: "5".into(), title: Some("Delivery".into()), replies: Some(3) };
        s.window[1].thread = Some(mark);
        let with = s.settled();
        assert_eq!((with.texts, with.said), (without.texts, without.said));
    }
}

/// On the user's own message and in a narrow pane, what is said of the thread stays in the pane, "New
/// replies" under the rest when there is no room beside; from right to left it is all the other way.
#[test]
fn the_line_of_a_thread_stays_in_the_pane() {
    for mut s in both("narrow") {
        for (wide, own, lang) in [(700.0, true, "en"), (320.0, false, "en"), (260.0, true, "de"), (320.0, false, "ar")] {
            set_current(Lang::from_code(lang).unwrap());
            s.size.x = wide;
            s.threads[0].title = Some("A title far too long to be read whole in a pane as narrow as this one is".into());
            s.window[1].sender = if own { user("u-me", "Me") } else { user("u-ana", "Ana Exemple") };
            let seen = s.settled();
            let new = crate::i18n::t("New replies");
            for (text, r) in seen.texts.iter().filter(|(t, _)| t == new || t.starts_with("A title far")) {
                assert!(r.left() >= 0.0 && r.right() <= wide, "{lang} {wide}: {text:?} at {r:?}");
            }
            assert_eq!(seen.text(new).len(), 1, "{lang} {wide}: {:?}", seen.texts);
        }
    }
}

/// Twenty threads with something new are named, two lines high at most: the messages keep the pane.
#[test]
fn the_band_leaves_the_messages_their_place() {
    for mut s in both("band") {
        s.size.x = 380.0;
        s.threads = vec![delivery()];
        let one = s.settled().text("Good morning")[0].top();
        s.threads.extend((100..160).map(|n| ThreadSummary { fresh: Fresh::Count(2), ..thread(&n.to_string(), Some(&"long ".repeat(30)), 1, n) }));
        let many = s.settled();
        assert!(many.text("Good morning")[0].top() - one <= 30.0, "{one} then {:?}", many.text("Good morning"));
        assert_eq!(many.said.iter().filter(|(l, _)| l.starts_with("Thread: long") && l.ends_with("New replies")).count(), 19, "twenty in all");
        // None new, no band.
        s.threads = vec![thread("5", Some("Delivery"), 4, 60)];
        assert!(s.settled().text("New replies:").is_empty());
    }
}

/// A click on a name of the band asks for that thread.
#[test]
fn a_thread_opens_from_the_band() {
    let mut s = Screen::new("band-click", Service::Talk);
    s.threads.push(ThreadSummary { fresh: Fresh::Some, ..thread("9", Some("Purchases"), 1, 90) });
    // A text in a row that wraps is as wide as the row: where the control is.
    let at = s.settled().named("Thread: Purchases, 1 reply, New replies").center();
    assert_eq!(asked(&s.click(at)), [("talk.openThread", json!({"chat": s.chat(), "thread": "9"}))]);
}

/// The list: each thread its title, who wrote last and what, how many answered; one without a title
/// (a service that needs none) is called by its last words. Without any, one can be begun where one can write.
#[test]
fn the_list_says_who_wrote_last() {
    for mut s in both("list") {
        s.size.x = 380.0;
        s.threads = vec![delivery(), thread("9", None, 1, 200)];
        let service = s.service;
        let list = |s: &mut Screen, events: Vec<Event>, write: bool| {
            let mut begun = false;
            let seen = s.draw(events, |s, st, ui, view, row, _, acts| {
                begun = thread_list(ui, &st.tokens, &s.clock, service, &row.id, view.threads, write, acts);
            });
            (seen, begun)
        };
        list(&mut s, vec![], true);
        let (seen, _) = list(&mut s, vec![], true);
        assert_eq!(seen.text("Léa Modèle: It left yesterday").len(), 2, "{:?}", seen.texts);
        assert!(seen.text("Delivery").len() == 1 && seen.text("It left yesterday").len() == 1 && seen.text("New replies").len() == 1);
        let row = seen.said.iter().find(|(l, _)| l.starts_with("Thread: Delivery, Léa Modèle: It left yesterday, ")).expect("said whole");
        assert!(row.0.ends_with("4 replies, New replies, You follow this thread"), "{}", row.0);
        let at = row.1.center();
        let acts: Vec<_> = click(at).into_iter().flat_map(|e| list(&mut s, e, true).0.acts).collect();
        assert_eq!(asked(&acts).len(), usize::from(service == Service::Talk));
        s.threads.clear();
        let (none, _) = list(&mut s, vec![], false);
        assert!(none.text("No thread in this conversation").len() == 1 && none.text("Start a thread…").is_empty());
        list(&mut s, vec![], true);
        let at = list(&mut s, vec![], true).0.text("Start a thread…")[0].center();
        assert!(click(at).into_iter().any(|e| list(&mut s, e, true).1), "asked for");
    }
}

/// An open thread: its day, its first message, how many answered, then the replies; the conversation is
/// left the room it is read in, however wide the column was drawn.
#[test]
fn an_open_thread_begins_with_its_first_message() {
    for mut s in both("open") {
        let head = ChatMessage { created: (NOW - 5 * 86_400) * 1000, ..message(5, HEAD) };
        s.window = [message(6, "It left yesterday"), message(7, "Thanks")].into();
        let summary = delivery();
        let open = |s: &mut Screen, alone: bool, replies: u32| {
            let summary = ThreadSummary { replies, ..summary.clone() };
            s.draw(vec![], |session, st, ui, view, row, reader, acts| {
                let of = ThreadView { root: "5".into(), summary: &summary, head: Some(&head), loading: false, focus: None, note: None };
                thread_pane(session, st, ui, ChatView { thread: Some(of), ..view }, row, reader, alone, acts);
            })
        };
        (0..5).for_each(|_| drop(open(&mut s, false, 4)));
        let seen = open(&mut s, false, 4);
        let top = |t: &str| seen.text(t).first().unwrap_or_else(|| panic!("{t}: {:?}", seen.texts)).top();
        assert!(
            top("Delivery") < top(HEAD) && top(HEAD) < top("4 replies") && top("4 replies") < top("Today") && top("Today") < top("It left yesterday")
        );
        assert!(seen.text("New replies:").is_empty() && seen.said.iter().any(|(l, _)| l == "Close the thread"));
        let none = open(&mut s, true, 0);
        assert!(!none.texts.iter().any(|(t, _)| t == "0 replies") && none.said.iter().any(|(l, _)| l == "Back"));
    }
    let most = |room: f32| *thread_widths(320.0..=640.0, room).end();
    assert_eq!((most(760.0), most(900.0), most(2000.0), most(0.0)), (380.0, 520.0, 640.0, 320.0));
}

/// The title has the keyboard first; Enter gives it to the box, whose Enter begins the thread.
#[test]
fn a_thread_is_begun_from_the_keyboard() {
    let mut s = Screen::new("begin", Service::Talk);
    let acts = s.begun("Delivery", "Where is it?");
    let [("talk.startThread", params)] = &asked(&acts)[..] else { panic!("{:?}", asked(&acts)) };
    assert_eq!((&params["title"], &params["text"], &params["chat"]), (&json!("Delivery"), &json!("Where is it?"), &json!(s.chat())));
    assert!(params.get("bold").is_none() && params.get("replyTo").is_none());
    assert_eq!(s.holds(), (None, String::new(), 0));
    assert!(s.settled().text(TITLES[0]).is_empty(), "the next message is as any other");
    // Refused, all of it comes back, and the keyboard is the box's.
    let (chat, params) = (s.chat(), params.clone());
    refused(&mut s.a.ui.conversations, Some(&chat), "talk.startThread", &params, &quatrelle_engine::CmdError::Disabled("no".into()));
    s.settled();
    assert_eq!(s.holds(), (Some("Delivery".into()), "Where is it?".into(), 0));
    assert_eq!(s.settled().text("This message couldn't be sent").len(), 1);
    s.after(vec![vec![Event::Text("!".into())]]);
    assert_eq!(s.draft().title.as_deref(), Some("Delivery"));
}

/// Without a usable title nothing goes and nothing is lost: it is said, and the keyboard is the title's.
#[test]
fn a_thread_without_a_title_does_not_go() {
    let mut s = Screen::new("untitled", Service::Talk);
    assert!(asked(&s.begun("  ", "Where is it?")).is_empty());
    assert_eq!(s.settled().text(TITLES[2]).len(), 1);
    assert_eq!(s.draft().text, "Where is it?");
    s.after(vec![vec![Event::Text("é".repeat(201))]]);
    assert_eq!(s.settled().text(TITLES[1]).len(), 1, "said as it is typed, never cut");
    assert_eq!(s.draft().title.as_deref().map(|t| t.trim().chars().count()), Some(201), "typed in the title, which has the keyboard");
    let enter = || vec![key(Key::Enter, Modifiers::NONE)];
    assert!(asked(&s.after(vec![enter(), vec![], enter()])).is_empty());
    assert_eq!(s.draft().text, "Where is it?");
}

/// Esc lets the thread go and keeps the message, before anything else of the window; so does the cross.
#[test]
fn escape_in_the_title_lets_the_thread_go() {
    let mut s = Screen::new("escape", Service::Talk);
    let chat = s.chat();
    s.draft().text = "Where is it?".into();
    for esc in [true, false] {
        begin_thread(&mut s.a.ui.conversations, &chat);
        let seen = s.settled();
        assert!(takes_escape(&s.ctx, &s.a.ui.conversations, Some(&chat)), "the column beside isn't closed for it");
        let at = seen.named("Cancel").center();
        s.after(if esc { vec![vec![key(Key::Escape, Modifiers::NONE)]] } else { click(at) });
        assert_eq!(s.holds(), (None, "Where is it?".into(), 0));
        assert!(!takes_escape(&s.ctx, &s.a.ui.conversations, Some(&chat)));
    }
}

/// One file alone begins a thread; with words, with another, at a time or silently, what can't go so
/// says why and stays in the box.
#[test]
fn what_cannot_begin_a_thread_stays_in_the_box() {
    let mut s = Screen::new("ways", Service::Talk);
    let (chat, dir) = (s.chat(), s.dir.clone());
    let file = |name: &str| {
        let path = dir.join(name);
        std::fs::write(&path, b"plan").unwrap();
        path
    };
    let (plan, notes) = (file("plan.pdf"), file("notes.txt"));
    let add =
        |s: &mut Screen, files: &[&std::path::PathBuf]| crate::conversations::add_files(s.draft(), files.iter().map(|p| (*p).clone()).collect());
    let empty = |s: &mut Screen| *s.draft() = ChatDraft::default();
    // One alone goes, its path and the title; refused, it is a chip again.
    add(&mut s, &[&plan]);
    let acts = s.begun("Plans", "");
    let path = plan.to_string_lossy().into_owned();
    let params = json!({"chat": chat, "path": path, "title": "Plans"});
    assert_eq!(asked(&acts), [("talk.attach", params.clone())]);
    assert!(s.draft().parts.is_empty());
    refused(&mut s.a.ui.conversations, Some(&chat), "talk.attach", &params, &quatrelle_engine::CmdError::Disabled("no".into()));
    s.settled();
    assert_eq!(s.holds(), (Some("Plans".into()), String::new(), 1));
    for (files, text, later, quiet, why) in [
        (vec![&plan], "Look", false, false, "A thread starts with a message, or with one file alone"),
        (vec![&plan, &notes], "", false, false, "A thread starts with a message, or with one file alone"),
        (vec![], "Look", true, false, "A thread can't be started later"),
        (vec![], "Look", false, true, "A thread can't be started without notifying anyone"),
    ] {
        empty(&mut s);
        add(&mut s, &files);
        s.draft().go = later.then_some(NOW + 9000);
        let silent = &mut s.a.ui.conversations.sendings.silent;
        if quiet {
            silent.insert(chat.clone())
        } else {
            silent.remove(&chat)
        };
        assert!(asked(&s.begun("Plans", text)).is_empty(), "{why}");
        assert_eq!(s.settled().text(why).len(), 1, "{why}");
        assert_eq!(s.holds(), (Some("Plans".into()), text.into(), files.len()));
    }
}

/// A thread isn't begun in an answer: of the title and the quote, the one asked for last stays.
#[test]
fn a_title_and_a_quote_are_never_both_there() {
    let mut s = Screen::new("quote", Service::Talk);
    let chat = s.chat();
    let answer = |c: &mut ConversationsUi| c.reading.replying = Some((chat.clone(), "4".into()));
    answer(&mut s.a.ui.conversations);
    s.settled();
    begin_thread(&mut s.a.ui.conversations, &chat);
    s.settled();
    assert!(s.a.ui.conversations.reading.replying.is_none() && s.draft().title.is_some());
    answer(&mut s.a.ui.conversations);
    s.settled();
    assert!(s.a.ui.conversations.reading.replying.is_some() && s.draft().title.is_none());
}
