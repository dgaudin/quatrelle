// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What goes with a message: files attached with the paperclip (the system's file dialog, which
//! the window asks for: `app/actions/teams.rs`) and pictures pasted, as chips above the box
//! ([`chips`]: an icon, the name, the size, and a cross that takes it away). They go with the
//! text, by their paths (`teams.send`'s `files` and `pictures`, each in the order added:
//! [`paths`]; Talk's `talk.sendFiles` takes them all in that order). A file is taken when it's a
//! regular file of 1 byte to [`FILE_MAX`], not there
//! already, while the message has fewer than [`PARTS_MAX`] parts ([`add_files`]), once it was looked at
//! away from the window's thread (`looking.rs`); a picture
//! pasted is written to a new file of the user's own folder (`scratch_dir("teams")`, readable by
//! the user only), and goes inside the message when it's at most [`PICTURE_INLINE_MAX`], else as
//! a file (decision 4: [`add_picture`]). What isn't taken is said under the box until the text or
//! the parts change. An edit takes no file: nothing is added while one is under way. A send
//! refused comes back with its parts, looked at again ([`put_back`]). A pasted picture's file goes
//! when the box lets the picture go ([`let_go`]: its cross, pushed past the cap, its draft let go);
//! one sent stays for the worker, which reads it when the message's turn comes (a picture inside
//! the message once it takes it, a big one as a file when it goes up, perhaps after a restart),
//! and Quatrelle starting lets go of those a week old (`apps/quatrelle/src/main.rs`).
//!
//! In a conversation of Teams' with people outside the organisation, whom the files go to is said under the
//! chips, before Enter ([`goes_outside`]); when the user keeps files inside (File › Options › Teams), there
//! is no paperclip and none is taken, which is said ([`kept_inside`]); a picture still goes inside its
//! message.
//!
//! What is hostile here: the paths are the user's (the dialog's, or a refused command's params),
//! each looked at when added; the worker looks again when the message's turn comes (a file
//! changed since isn't sent). A path the engine wouldn't take (not absolute, past [`PATH_MAX`], a
//! control character, not UTF-8, no file name) isn't taken. Names are drawn on one line, without
//! bidi characters. A screenshot pasted is the picture egui hands over, encoded as a PNG here
//! (`png_of`, at most 12,000 pixels a side); the clipboard isn't read again. A file is removed
//! only when it is in the folder of pictures pasted, which only the box writes. What it costs is
//! bounded: [`PARTS_MAX`] parts, [`SAID_MAX`] sentences, [`PASTED_MAX`] names tried for a
//! picture's file.

use std::path::{Path, PathBuf};

use egui::{Rect, Sense, pos2, vec2};
use quatrelle_engine::mime::mime_from_name;
use quatrelle_engine::model::pim::teams::{FILE_MAX, Member, PARTS_MAX, PATH_MAX, PICTURE_INLINE_MAX, Person, is_bidi, one_line};
use quatrelle_engine::{CmdError, TalkParcelLeft};

use super::super::threads::title;
use super::*;
use crate::icons;
use crate::panes::talk::{file_why_text, poll};

/// The most sentences said of what wasn't taken.
const SAID_MAX: usize = 3;
/// The most names tried for a pasted picture's file (`pasted-1.png`, `pasted-2.png`…).
#[cfg(not(target_arch = "wasm32"))]
const PASTED_MAX: u32 = 10_000;
/// The most characters of a name in a sentence.
const NAME_SAID: usize = 60;
/// The most people named in a sentence: the others are counted.
const PEOPLE_SAID: usize = 3;
/// A chip's height, its narrowest and its widest (as the mail's attachments').
const CHIP_H: f32 = 28.0;
const CHIP_MIN: f32 = 220.0;
const CHIP_MAX: f32 = 320.0;

/// A file or a picture going with the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoxPart {
    pub(crate) path: PathBuf,
    /// Its file's name, on one line.
    pub(crate) name: String,
    pub(crate) size: u64,
    /// A picture pasted, going inside the message (else a file, shared from OneDrive).
    pub(crate) picture: bool,
    /// It was given back without anyone knowing whether it went (its account stopped): sent again, one
    /// that is in the conversation isn't shared twice. Taken away and added anew, it is another.
    pub(crate) again: bool,
}

/// A file on its way to a message, not looked at yet.
#[derive(Clone, Debug)]
pub(super) struct Given {
    pub(super) path: PathBuf,
    /// As [`BoxPart::picture`] and [`BoxPart::again`].
    pub(super) picture: bool,
    pub(super) again: bool,
}

/// Whether the paperclip is in the box: it takes files, or a poll or a thread can be begun there.
pub(super) fn has_clip(foot: &Foot, d: &ChatDraft) -> bool {
    foot.takes_files(d) || ((polls(foot) || begins(foot)) && d.editing.is_none())
}

fn polls(foot: &Foot) -> bool {
    foot.rooms && foot.private.is_none() && foot.s.talk_can_poll(foot.chat)
}

/// Whether what is written in the box can begin a thread: in a Talk conversation that has some, not
/// in one of them.
fn begins(foot: &Foot) -> bool {
    foot.rooms && foot.private.is_none() && foot.view.can.threads && foot.thread().is_none()
}

/// The paperclip beside the emoji button of the box: a click asks the window for files. In a Talk
/// conversation that can have polls or threads it opens a short menu instead, the files first. With a
/// time chosen, no file is asked for: why is said under the box. Where what is sent notifies no one, the
/// menu says that a poll does.
pub(super) fn clip(foot: &Foot, ui: &mut Ui, d: &mut ChatDraft, acts: &mut Vec<Action>) {
    let (t, chat) = (foot.t, foot.chat);
    let r = widgets::bar_icon_button(ui, Icon::Attach, "Attach a file", t);
    let takes = foot.takes_files(d);
    // While a thread is begun, what can't begin it isn't there.
    let (menu, untitled) = (polls(foot) || begins(foot), d.title.is_none());
    let (polled, thread) = (polls(foot) && untitled, begins(foot) && untitled);
    let mut asked = !menu && r.clicked();
    let menu = menu.then(|| egui::Popup::menu(&r));
    let mut begun = false;
    let items = |ui: &mut Ui| {
        if takes && ui.button((widgets::menu_icon(Some(Icon::Attach)), tl!("Attach files"))).clicked() {
            asked = true;
            ui.close();
        }
        if polled && ui.button((widgets::menu_icon(Some(Icon::Poll)), tl!("Create a poll…"))).clicked() {
            acts.push(poll::open(chat, foot.thread(), foot.quiet));
            ui.close();
        }
        if polled && foot.quiet {
            ui.label(RichText::new(poll::notifies()).size(12.5).color(t.dim));
        }
        if thread && ui.button((widgets::menu_icon(Some(Icon::Threads)), tl!("Start a thread…"))).clicked() {
            begun = true;
            ui.close();
        }
    };
    if let Some(menu) = menu {
        menu.show(items);
    }
    if begun {
        title::ask(d);
    }
    if asked && d.go.is_some() {
        say_not_later(d);
    } else if asked {
        acts.push(Action::Teams(TeamsAct::Attach { chat: foot.key.to_string() }));
    }
}

/// An address as a sentence says it: as [`said_name`], but cut in its middle, for what tells whose it is, the
/// end of its domain, never to be left out.
fn said_address(address: &str) -> String {
    // [`one_line`] would cut its end.
    let line: String = address.chars().filter(|&c| !(is_bidi(c) || c.is_control() || c.is_whitespace())).collect();
    let n = line.chars().count();
    if n <= NAME_SAID || !line.contains('@') {
        return said_name(address);
    }
    let end = NAME_SAID * 2 / 3;
    let (first, last) = (line.chars().take(NAME_SAID - end - 1), line.chars().skip(n - end));
    first.chain(['…']).chain(last).collect()
}

/// People as a sentence names them, each on one line without bidi characters, cut short: the first
/// [`PEOPLE_SAID`], then how many more.
pub(crate) fn people_said(people: &[String]) -> String {
    let mut said = people.iter().take(PEOPLE_SAID).map(|p| said_address(p)).collect::<Vec<_>>().join(", ");
    if let Some(more) = people.len().checked_sub(PEOPLE_SAID).filter(|n| *n > 0) {
        said.push_str(&format!(" +{more}"));
    }
    said
}

/// The most characters of the name of someone whose address isn't known: what is said of it is never cut.
const NAME_ALONE: usize = 30;

/// Someone by their address, else by their name, said to be one: a name can read like an address.
fn called(address: &str, name: &str) -> String {
    if !address.trim().is_empty() {
        return address.to_string();
    }
    tf!("{name} (address not known)", name = widgets::shorten(&one_line(name), NAME_ALONE))
}

/// Whom outside the organisation a file sent from the box of a Teams conversation goes to: the people picked
/// for a new one (`who`), else those of the open one `chat`, a guest of the organisation among them; `None`:
/// nobody, as in a conversation of another service's. Someone is there whom nothing names yet (its members
/// aren't here, or not all): an empty list.
pub(super) fn outsiders(s: &Session, view: &ChatView, chat: &str, who: Option<&Who>) -> Option<Vec<String>> {
    let outside = |p: &&Person| p.guest || p.outside();
    let (me, tenant) = (&s.prefs.teams.object_id, &s.prefs.teams.tenant_id);
    let others = |m: &&Member| !m.user_id.eq_ignore_ascii_case(me) && !is_internal(m, tenant);
    let (people, someone): (Vec<String>, bool) = match (view.service, who) {
        (Service::Talk | Service::Webex, _) => return None,
        (Service::Teams, Some(Who::Teams(n))) => (n.picked.iter().filter(outside).map(|p| called(&p.address, &p.name)).collect(), false),
        (Service::Teams, _) => {
            let external = view.row_of(s, chat).is_some_and(|r| r.external);
            (s.teams.members().iter().filter(others).map(|m| called(&m.address, &m.name)).collect(), external)
        }
    };
    (someone || !people.is_empty()).then_some(people)
}

/// Whether no file goes from the box of `chat`: a Teams conversation with someone outside the organisation (or
/// whose people aren't known), while the user keeps files inside.
pub(super) fn kept_inside(s: &Session, view: &ChatView, chat: &str, who: Option<&Who>) -> bool {
    let outside = || match who {
        Some(_) => outsiders(s, view, chat, who).is_some(),
        None => view.row_of(s, chat).is_some_and(|r| r.external),
    };
    view.service == Service::Teams && !s.prefs.teams.files_outside && outside()
}

/// Whether files are shared with what `d` holds: a picture goes inside its message.
pub(super) fn has_files(d: &ChatDraft) -> bool {
    d.parts.iter().any(|p| !p.picture)
}

/// Whether the box takes no file from now on (`inside`): those it has, or that come to it whatever the way,
/// are let go, and why is said. Before each time it is drawn, so before any Enter.
pub(super) fn keep_inside(d: &mut ChatDraft, inside: bool) {
    d.inside = inside;
    if !inside || !has_files(d) {
        return;
    }
    changing(d);
    d.parts.iter().filter(|p| !p.picture).for_each(|p| let_go(&p.path));
    d.parts.retain(|p| p.picture);
    say(d, files_stay().to_string());
}

/// Why a file doesn't go to someone outside while the user keeps files inside, the same wherever it is said.
pub(crate) fn files_stay() -> &'static str {
    tl!("Files aren't sent to people outside your organization (File › Options › Teams)")
}

/// Under the chips, whom outside the organisation the files among them go to ([`outsiders`]); none without
/// a file.
pub(super) fn goes_outside(ui: &mut Ui, t: &Tokens, outsiders: Option<&[String]>) {
    let said = match outsiders {
        None => return,
        Some([]) => tl!("Shared with people outside your organization").to_string(),
        Some(people) => tf!("Shared with {people}, outside your organization", people = people_said(people)),
    };
    ui.add(egui::Label::new(RichText::new(said).size(12.0).color(t.dim)).wrap());
    ui.add_space(4.0);
}

/// Why a file wasn't taken.
enum NotTaken {
    /// The message has [`PARTS_MAX`] parts already.
    Full,
    TooBig,
    Empty,
    /// Not there, not a regular file, or a path the engine wouldn't take.
    Unreadable,
}

/// The name of the file at `path`.
fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `name` as a sentence says it: on one line, without bidi characters, cut at [`NAME_SAID`].
fn said_name(name: &str) -> String {
    let line: String = one_line(name).chars().filter(|&c| !is_bidi(c)).collect();
    if line.chars().count() > NAME_SAID { format!("{}…", line.chars().take(NAME_SAID - 1).collect::<String>()) } else { line }
}

/// What the parts' change says from now on: what was said of the last ones, and of the message,
/// goes.
pub(super) fn changing(d: &mut ChatDraft) {
    d.entered = None;
    d.not_taken.clear();
    d.said = None;
}

/// `sentence` said under the box (once, at most [`SAID_MAX`]).
pub(super) fn say(d: &mut ChatDraft, sentence: String) {
    if d.not_taken.len() < SAID_MAX && !d.not_taken.contains(&sentence) {
        d.not_taken.push(sentence);
    }
}

/// Files and a time don't go together (the server sends no file later), said.
pub(super) fn say_not_later(d: &mut ChatDraft) {
    changing(d);
    say(d, tl!("Files can't be sent later").to_string());
}

/// Why `path` wasn't taken, said.
fn say_why(d: &mut ChatDraft, why: NotTaken, path: &Path) {
    let name = said_name(&file_name(path));
    let sentence = match why {
        NotTaken::Full => tl!("At most 10 files and pictures go with a message").to_string(),
        NotTaken::TooBig => match d.service {
            Some(Service::Talk | Service::Webex) => tf!("{name} is bigger than a conversation takes (100 MB)", name = name),
            None | Some(Service::Teams) => tf!("{name} is bigger than Teams takes here (100 MB)", name = name),
        },
        NotTaken::Empty => tf!("{name} is empty", name = name),
        NotTaken::Unreadable => tf!("{name} can't be read", name = name),
    };
    say(d, sentence);
}

/// Whether the engine takes `path` for a part: absolute, UTF-8, at most [`PATH_MAX`] bytes,
/// without a control character, ending in a file's name.
fn path_ok(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.len() <= PATH_MAX && !p.chars().any(char::is_control)) && path.is_absolute() && path.file_name().is_some()
}

/// The size of the regular file at `path` (a link followed, as the worker follows it); none for
/// anything else, and for a path the engine wouldn't take. It may be long to answer: never asked on
/// the window's thread.
pub(super) fn size_of(path: &Path) -> Option<u64> {
    #[cfg(test)]
    slow::wait(path);
    path_ok(path).then(|| std::fs::metadata(path).ok()).flatten().filter(std::fs::Metadata::is_file).map(|m| m.len())
}

/// What was given, of `size` bytes (none: it can't be read), taken as a part (a file, or a pasted `picture`)
/// when it can be one, after the others, or at `back` among them, before those added since, which
/// it may push past the cap. There already, it isn't taken twice (and nothing is said).
fn take(d: &mut ChatDraft, Given { path, picture, again }: Given, size: Option<u64>, back: Option<usize>) -> Result<(), NotTaken> {
    let there = d.parts.iter().position(|p| p.path == path);
    if there.is_some() && back.is_none() {
        return Ok(());
    }
    if back.unwrap_or(d.parts.len()) >= PARTS_MAX {
        return Err(NotTaken::Full);
    }
    let size = match size.ok_or(NotTaken::Unreadable)? {
        0 => return Err(NotTaken::Empty),
        n if n > FILE_MAX => return Err(NotTaken::TooBig),
        n => n,
    };
    let name = one_line(&file_name(&path));
    let part = BoxPart { path, name, size, picture: picture && size <= PICTURE_INLINE_MAX, again };
    if let Some(at) = there {
        d.parts.remove(at);
    }
    let end = d.parts.len();
    d.parts.insert(back.unwrap_or(end).min(end), part);
    while d.parts.len() > PARTS_MAX {
        let Some(last) = d.parts.pop() else { break };
        d.entered = None;
        say_why(d, NotTaken::Full, &last.path);
        let_go(&last.path);
    }
    Ok(())
}

/// `given` was looked at, `size` its answer: taken, or why not said, and an Enter that waited for it is
/// let go. `back`: where it goes back to, the next after it. Whether those behind it are worth waiting
/// for: not once the message is full.
pub(super) fn looked_at(d: &mut ChatDraft, given: Given, size: Option<u64>, back: &mut Option<usize>) -> bool {
    let path = given.path.clone();
    let Err(why) = take(d, given, size, *back) else {
        *back = back.map(|n| n.saturating_add(1));
        return true;
    };
    d.entered = None;
    let full = matches!(why, NotTaken::Full);
    say_why(d, why, &path);
    if back.is_some() {
        let_go(&path);
    }
    !full || back.is_some()
}

/// Whether the message takes a file or a picture more: not while one is edited, nor, which is said,
/// once a time is chosen for it.
fn open_to_files(d: &mut ChatDraft) -> bool {
    if d.editing.is_none() && d.go.is_some() {
        say_not_later(d);
    }
    d.editing.is_none() && d.go.is_none()
}

/// Where files are messages of their own (Talk, Webex), the keyboard goes back to the box, where it was,
/// once something was done around it: the words that go with them are written there, and Enter sends them.
pub(super) fn back_to_the_box(d: &mut ChatDraft) {
    if d.files_apart() && d.caret_to.is_none() {
        d.caret_to = Some(d.sel.clone());
    }
}

/// Files picked in the dialog, dropped or pasted, added to the message in their order: each a regular
/// file of 1 byte to [`FILE_MAX`], not there already, while there are fewer than [`PARTS_MAX`]; why
/// one isn't taken is said. They come once they were looked at (`looking.rs`). Nothing while a message is edited, or once a time is chosen for it.
pub(crate) fn add_files(d: &mut ChatDraft, paths: Vec<PathBuf>) {
    if !open_to_files(d) {
        return;
    }
    changing(d);
    back_to_the_box(d);
    looking::look(d, paths.into_iter().map(|path| Given { path, picture: false, again: false }).collect(), false);
}

/// A screenshot pasted (`png`, encoded), added to the message: written to a new file of the
/// user's own folder, a picture inside the message when it's at most [`PICTURE_INLINE_MAX`] bytes,
/// else a file (Talk's are all files). Nothing while a message is edited, or once a time is chosen
/// for it.
pub(crate) fn add_picture(d: &mut ChatDraft, png: &[u8]) {
    if png.is_empty() || !open_to_files(d) {
        return;
    }
    changing(d);
    let size = u64::try_from(png.len()).unwrap_or(u64::MAX);
    let pasted = Path::new("pasted.png");
    if d.parts.len() >= PARTS_MAX {
        say_why(d, NotTaken::Full, pasted);
    } else if size > FILE_MAX {
        say_why(d, NotTaken::TooBig, pasted);
    } else if let Some(path) = pasted_file(png) {
        if let Err(why) = take(d, Given { path: path.clone(), picture: true, again: false }, Some(size), None) {
            say_why(d, why, &path);
            let _ = std::fs::remove_file(&path);
        }
    } else {
        say(d, tl!("There's no folder to put the picture in").to_string());
    }
}

/// `png` written to a new file of the user's own folder for pictures pasted (`pasted-1.png`, the
/// first name free), readable by the user only; none when there's no folder or it can't be
/// written. The browser has none.
#[cfg(not(target_arch = "wasm32"))]
fn pasted_file(png: &[u8]) -> Option<PathBuf> {
    use std::io::Write;
    let dir = pasted_dir()?;
    for n in 1..=PASTED_MAX {
        let path = dir.join(format!("pasted-{n}.png"));
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        match open.open(&path) {
            Ok(mut f) => {
                if f.write_all(png).is_ok() {
                    return Some(path);
                }
                drop(f);
                let _ = std::fs::remove_file(&path);
                return None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

#[cfg(test)]
thread_local! {
    /// The tests' own folder for pictures pasted, each test's (its thread's): the user's is one
    /// for the whole run, where a test's `pasted-1.png` let go could be another's made a moment
    /// after, under the same name.
    static PASTED_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Pictures pasted in the tests running on this thread go in `dir` ([`PASTED_DIR`]).
#[cfg(test)]
pub(crate) fn paste_into(dir: PathBuf) {
    PASTED_DIR.with(|d| *d.borrow_mut() = Some(dir));
}

/// The user's own folder for pictures pasted (the test's in the tests), made when missing; none
/// in the browser.
pub(crate) fn pasted_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = PASTED_DIR.with(|d| d.borrow().clone()) {
        std::fs::create_dir_all(&dir).ok()?;
        return Some(dir);
    }
    quatrelle_engine::store::scratch_dir("teams")
}

#[cfg(target_arch = "wasm32")]
fn pasted_file(_: &[u8]) -> Option<PathBuf> {
    None
}

/// The files and pictures of a `teams.send` refused (`params`), or the files (`paths`) of a
/// `talk.sendFiles`, back in the box before those added
/// since: each looked at again, as those added are (one no longer there, or past its cap, left out and said), at most
/// [`PARTS_MAX`] in all.
pub(super) fn put_back(d: &mut ChatDraft, params: &Value) {
    changing(d);
    let list = |k: &str| params.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let files = list("files").iter().chain(list("paths")).map(|p| (p, false));
    let pictures = list("pictures").iter().map(|p| (p, true));
    // One past the cap is enough to say so.
    let path = |p: &Value| p.as_str().filter(|p| !p.is_empty() && p.len() <= PATH_MAX).map(PathBuf::from);
    let again: Vec<PathBuf> = list("again").iter().filter_map(path).collect();
    let given = |(p, picture): (&Value, bool)| {
        let path = path(p)?;
        Some(Given { again: again.contains(&path), path, picture })
    };
    looking::look(d, files.chain(pictures).take(PARTS_MAX.saturating_add(1)).filter_map(given).collect(), true);
}

/// What wasn't shared of the files sent together (`left`), back in the box of its conversation with
/// the words when they didn't go either (as a command refused: [`refused`]), and why, said: for each
/// file by its name, or once when it is the same for several. `open`: the conversation on screen.
pub(crate) fn give_back(c: &mut ConversationsUi, open: Option<&str>, left: &TalkParcelLeft) {
    let files = left.params.get("paths").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    // Its words alone: a message that wasn't sent.
    let verb = if files.is_empty() { "talk.send" } else { "talk.sendFiles" };
    refused(c, open, verb, &left.params, &CmdError::Failed(String::new()));
    let d = draft(c, &params::key_of(&left.chat, &left.params));
    let same = left.why.windows(2).all(|w| matches!(w, [a, b] if a.why == b.why));
    if let (true, Some(first)) = (same && files.len() > 1, left.why.first()) {
        say(d, file_why_text(&first.why));
        return;
    }
    for l in &left.why {
        let Some(path) = usize::try_from(l.file).ok().and_then(|i| files.get(i)).and_then(Value::as_str) else { continue };
        let name = said_name(&file_name(Path::new(path)));
        say(d, format!("{}. {}", tf!("Not shared: {name}", name = name), file_why_text(&l.why)));
    }
    // Said of the one file by its name.
    if files.len() == 1 && !d.not_taken.is_empty() {
        d.said = None;
    }
}

/// What wasn't shared of the files an agent sent together (`left`), as a notice says it: their names,
/// and why when it is the same for all; its words alone, a message that wasn't sent.
pub(crate) fn unshared(left: &TalkParcelLeft) -> String {
    let files = left.params.get("paths").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let names: Vec<String> = files.iter().filter_map(Value::as_str).map(|p| said_name(&file_name(Path::new(p)))).collect();
    if names.is_empty() {
        return Refusal::NotSent.sentence().to_string();
    }
    let said = tf!("Not shared: {name}", name = names.join(", "));
    match left.why.split_first() {
        Some((first, others)) if others.iter().all(|w| w.why == first.why) => format!("{said}. {}", file_why_text(&first.why)),
        _ => said,
    }
}

/// The parts' paths as `teams.send` takes them: the files', then the pictures', each in the order
/// added.
pub(super) fn paths(parts: &[BoxPart]) -> (Vec<String>, Vec<String>) {
    let of = |picture: bool| parts.iter().filter(|p| p.picture == picture).map(|p| p.path.to_string_lossy().into_owned()).collect();
    (of(false), of(true))
}

/// The screenshots pasted in the frame's events, as PNGs (at most [`PARTS_MAX`]): egui reads a
/// picture off the clipboard when it holds no text and hands its pixels over (`PasteImage`, a
/// frame later under Wayland); Ctrl+V itself never reaches the box.
pub(super) fn pasted(events: &[egui::Event]) -> Vec<Vec<u8>> {
    let pictures = events.iter().filter_map(|e| match e {
        egui::Event::PasteImage(img) => crate::reading::png_of(img),
        _ => None,
    });
    pictures.take(PARTS_MAX).collect()
}

/// A part the box lets go, by its path (its cross, pushed past the cap, its draft let go): the
/// file of a picture pasted is removed with it. Nothing else refers to that file: each paste
/// writes a new one, and the parts of a message sent aren't let go (the worker reads them).
pub(super) fn let_go(path: &Path) {
    if pasted_dir().is_some_and(|dir| path.parent() == Some(dir.as_path())) {
        let _ = std::fs::remove_file(path);
    }
}

/// All that went with `d`, which is let go: its parts, and what was still being looked at.
pub(super) fn all_let_go(d: &ChatDraft) {
    d.parts.iter().map(|p| &p.path).chain(d.looked.iter().flat_map(looking::Lot::left)).for_each(|p| let_go(p));
}

/// The parts as chips over the box, wrapped into rows (scrolling past two): each its icon (a
/// picture's, or a file's), its name on one line, its size, and a cross that takes it away.
pub(super) fn chips(ui: &mut Ui, t: &Tokens, d: &mut ChatDraft) {
    if d.parts.is_empty() {
        return;
    }
    let mut remove = None;
    let id = ui.make_persistent_id("teams-box-parts");
    widgets::chip_grid(ui, id, d.parts.len(), CHIP_MIN, CHIP_MAX, CHIP_H, 2, |ui, i, w| {
        let Some(p) = d.parts.get(i) else { return };
        let name: String = p.name.chars().filter(|&c| !is_bidi(c)).collect();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, CHIP_H), Sense::hover());
        let x_rect = Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(22.0, 22.0));
        let x = ui.interact(x_rect, resp.id.with("remove"), Sense::click()).on_hover_text(tl!("Remove"));
        widgets::named(ui, &x, &format!("{}: {name}", tl!("Remove")), true, None);
        let painter = ui.painter();
        let fill = if resp.hovered() { t.hover_row } else { t.surface };
        painter.rect(rect, 4.0, fill, egui::Stroke::new(1.0, t.faint.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        if x.hovered() {
            painter.rect_filled(x_rect, 3.0, t.hover);
        }
        icons::paint(painter, icons::centered(x_rect, 11.0), Icon::Close, if x.hovered() { t.text } else { t.dim });
        let icon = Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), vec2(14.0, 14.0));
        let image = p.picture || (d.files_apart() && mime_from_name(&p.name).starts_with("image/"));
        icons::paint(painter, icon, if image { Icon::Image } else { Icon::File }, t.dim);
        let size = painter.layout_no_wrap(widgets::size_text(p.size), theme::regular(11.5), t.dim);
        let size_at = x_rect.left() - 4.0 - size.size().x;
        let g = widgets::one_line(ui, &name, theme::regular(12.0), t.text, size_at - 8.0 - (icon.right() + 6.0));
        painter.galley(pos2(icon.right() + 6.0, rect.center().y - g.size().y / 2.0), g, t.text);
        painter.galley(pos2(size_at, rect.center().y - size.size().y / 2.0), size, t.dim);
        resp.on_hover_text(name);
        if x.clicked() {
            remove = Some(i);
        }
    });
    if let Some(i) = remove.filter(|&i| i < d.parts.len()) {
        let_go(&d.parts.remove(i).path);
        changing(d);
        back_to_the_box(d);
    }
    ui.add_space(4.0);
}
