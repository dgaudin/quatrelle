// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message editor, as in Outlook's message window: the text shows as it will be sent (bold,
//! italic, underline, sizes, colours, highlights, lists, indents, rules, pictures) with no marks,
//! formatted from the Message ribbon or with Outlook's shortcuts.
//!
//! The text is an ordinary text box over the message's plain text; its look comes from the
//! message's [`Styles`], which follow the text after each change, and a layouter that draws them.
//! Undo and redo keep the formatting with the text.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{Color32, FontId, Galley, Key, Modifiers, Rect, RichText, Sense, Stroke, Ui, Vec2, vec2};
use quatrelle_engine::mime::rich::{self, Align, List, PICTURE, Style, Styles};
use quatrelle_engine::model::dates::Clock;
use quatrelle_engine::{Compose, SignatureState};

use crate::icons::{self, Icon};
use crate::spellcheck::Check;
use crate::theme::{self, Tokens};
use crate::{Action, Dialog};

mod emoji;
mod layout;
mod links;
mod mentions;
mod menu;
pub(crate) use menu::menu_item;
mod paste;
mod pictures;
mod ribbon;
mod signature;
mod spelling;
mod templates;
mod toolbar;
pub(crate) use emoji::{Picker, picker};
use layout::*;
pub(crate) use links::link_dialog;
use links::*;
pub(crate) use mentions::Mentions;
use menu::*;
#[cfg(test)]
pub(crate) use paste::or_as_pasted;
use paste::*;
pub(crate) use paste::{clipboard_html_once, forget_clipboard_html};
#[cfg(test)]
pub(crate) use pictures::FIT_WIDTH;
pub(crate) use pictures::{own_size, own_size_of, placement};
#[cfg(test)]
pub(crate) use ribbon::fit_id;
#[cfg(test)]
pub(crate) use ribbon::rewrite_selection;
use ribbon::*;
pub(crate) use ribbon::{ComposeTab, FONTS, RibbonInput, compose_ribbon, rewrite_choices, rewrite_on, scheme_name};
pub(crate) use signature::draw as draw_signature;
use spelling::*;
pub(crate) use spelling::{check_for, misspelt_in};
pub use toolbar::Counts;
use toolbar::*;
pub(crate) use toolbar::{FMT_H, color_button};
#[cfg(test)]
pub(crate) use toolbar::{count_words, date_choices};

/// Pixels per point.
const PX: f32 = 4.0 / 3.0;
/// One indent step (and the room for a bullet or number).
const INDENT: f32 = 28.0;
/// The height a picture whose size isn't known yet shows at in the text.
const PICTURE_PX: f32 = 72.0;
/// The largest side a picture in the text is decoded at (it shows at its own size, up to the
/// text's width).
const PICTURE_DECODED: u32 = 2048;
/// Most undo steps kept, and of those the ones that changed the message's signature.
const UNDO_MAX: usize = 200;
const SIGNED_MAX: usize = 20;

/// Outlook's standard colours, and its highlighter's.
pub(crate) const COLORS: [[u8; 3]; 12] = [
    [0xC0, 0x00, 0x00],
    [0xFF, 0x00, 0x00],
    [0xFF, 0xC0, 0x00],
    [0xFF, 0xFF, 0x00],
    [0x92, 0xD0, 0x50],
    [0x00, 0xB0, 0x50],
    [0x00, 0xB0, 0xF0],
    [0x00, 0x70, 0xC0],
    [0x00, 0x20, 0x60],
    [0x70, 0x30, 0xA0],
    [0x00, 0x00, 0x00],
    [0x7F, 0x7F, 0x7F],
];
pub(crate) const HIGHLIGHTS: [[u8; 3]; 8] = [
    [0xFF, 0xFF, 0x00],
    [0x00, 0xFF, 0x00],
    [0x00, 0xFF, 0xFF],
    [0xFF, 0x00, 0xFF],
    [0x00, 0x00, 0xFF],
    [0xFF, 0x00, 0x00],
    [0xC0, 0xC0, 0xC0],
    [0x80, 0x80, 0x80],
];

/// What the editor remembers between frames, for one message.
pub(crate) struct Editor {
    pub id: u64,
    /// The look the next typed text takes, set from the ribbon with nothing selected.
    typing: Option<Style>,
    /// The selection (characters) at the end of the last frame.
    pub sel: Range<usize>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    last_change: f64,
    /// The Insert link dialog, while open.
    link: Option<LinkForm>,
    /// Paste once the text has the keyboard back (asked from the right-click menu).
    paste: bool,
    /// The right-click menu was open last frame (closing it gives the text the keyboard back).
    menu_open: bool,
    pictures: HashMap<String, Option<egui::TextureHandle>>,
    /// Each picture's own size in points (read from its header once), for its room in the text.
    picture_sizes: HashMap<String, Vec2>,
    /// Where each picture was drawn this frame (its character, its place, its `cid:`), and the
    /// one whose corner handle is being dragged.
    placed: Vec<(usize, Rect, String)>,
    resizing: Option<usize>,
    /// A signature written in HTML: its size as drawn, and where it goes.
    signature: signature::Placed,
    /// Tables pasted into the message (issue #268), drawn where their text stands: which table
    /// each is, its characters, and its size as last drawn (by its code's stamp, in
    /// [`Editor::table_sizes`]). Only in a message's own text: not the signature editor's nor a
    /// block of a reply's original, which paste their text.
    pub(crate) tables: Vec<TableCard>,
    /// Each table card's size as last drawn, by its code's stamp.
    table_sizes: HashMap<u64, Vec2>,
    /// Where each table card's room was in the text this frame (its index, its rect).
    pub(crate) table_rects: Vec<(usize, Rect)>,

    /// Give the keyboard back to the text (after a ribbon button took the click), with this
    /// selection.
    pub(crate) refocus: Option<Range<usize>>,
    /// The misspelt word the right-click menu was opened on, and what could take its place:
    /// worked out as the menu opens, not on every frame it's shown.
    menu_word: Option<(Range<usize>, String)>,
    suggestions: Vec<String>,
    /// The ribbon's tab shown.
    pub(crate) tab: ComposeTab,
    /// The next paste goes in as text alone (Paste › Keep text only).
    paste_plain: bool,
    /// Insert › Emoji's search and tab.
    emoji: emoji::Picker,
    /// A block of text of the original under a reply, changed where it stands: as tall as its
    /// text, without a hint, its spelling not checked.
    pub(crate) in_quote: bool,
    /// Its text as last drawn: a selection that goes on into other blocks is worked out and lit
    /// from it (`reading/compose/across.rs`).
    pub(crate) drawn: Option<Drawn>,
    /// What it keeps of pastes ([`paste::Pastes`]).
    pub(crate) pastes: Pastes,
    /// The mention (`@…`) list in the text, while open.
    pub(crate) mentions: Mentions,
}

/// A text box's text as drawn: laid out, where, and the box's own place.
#[derive(Clone)]
pub(crate) struct Drawn {
    pub galley: Arc<Galley>,
    pub pos: egui::Pos2,
    pub rect: Rect,
}

#[derive(Clone)]
struct Snap {
    text: String,
    styles: Styles,
    cursor: usize,
    /// The signature the message had, for a step that changed it.
    signed: Option<Box<SignatureState>>,
}

impl Editor {
    pub fn new(id: u64) -> Editor {
        Editor {
            id,
            typing: None,
            sel: 0..0,
            undo: Vec::new(),
            redo: Vec::new(),
            last_change: 0.0,
            link: None,
            paste: false,
            paste_plain: false,
            menu_open: false,
            pictures: HashMap::new(),
            picture_sizes: HashMap::new(),
            placed: Vec::new(),
            resizing: None,
            signature: signature::Placed::default(),
            tables: Vec::new(),
            table_sizes: HashMap::new(),
            table_rects: Vec::new(),
            refocus: None,
            menu_word: None,
            suggestions: Vec::new(),
            tab: ComposeTab::Message,
            emoji: emoji::Picker::default(),
            in_quote: false,
            drawn: None,
            pastes: Pastes::default(),
            mentions: Mentions::default(),
        }
    }

    /// The cursor was put at `at` by a change made around the editor (a selection across blocks
    /// taken out): what's typed next is a step of its own to undo.
    pub(crate) fn settle(&mut self, at: usize) {
        self.sel = at..at;
        self.typing = None;
        self.last_change = 0.0;
    }

    /// Paste (the right-click menu's, the ribbon's): at `sel`, once the text has the keyboard
    /// back, the system is asked for the clipboard; what it sends is pasted as Ctrl+V's is.
    pub(crate) fn paste_here(&mut self, sel: Range<usize>) {
        self.paste = true;
        self.refocus = Some(sel);
    }

    /// The table cards' sizes as last drawn, by their code's stamp (for drawing them).
    pub(crate) fn table_sizes_mut(&mut self) -> &mut HashMap<u64, Vec2> {
        &mut self.table_sizes
    }

    /// Paste › Keep text only: the next paste, at `sel`, goes in as text alone.
    pub(crate) fn paste_text_only(&mut self, sel: Range<usize>) {
        self.paste_here(sel);
        self.paste_plain = true;
    }

    /// Keep the message as it is now as one undo step (the assistant's rewritten text is put in
    /// from outside the text box, where its own change detection can't see it).
    pub(crate) fn remember(&mut self, c: &Compose, cursor: usize) {
        self.undo.push(Snap { text: c.body.clone(), styles: c.styles.clone(), cursor, signed: None });
        if self.undo.len() > UNDO_MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// The message's signature was changed: the text as it was (`text`, `styles`, the cursor at
    /// `cursor`) and the signature it had are one step to undo. A few of these are kept, each
    /// having its pictures; the oldest goes, with the steps before it.
    pub(crate) fn remember_signature(&mut self, text: String, styles: Styles, cursor: usize, was: SignatureState) {
        self.undo.push(Snap { text, styles, cursor, signed: Some(Box::new(was)) });
        let signed: Vec<usize> = self.undo.iter().enumerate().filter(|(_, s)| s.signed.is_some()).map(|(i, _)| i).collect();
        if let Some(oldest) = signed.len().checked_sub(SIGNED_MAX).and_then(|over| over.checked_sub(1)).and_then(|i| signed.get(i)) {
            self.undo.drain(..=*oldest);
        }
        if self.undo.len() > UNDO_MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_change = 0.0;
    }
}

/// The message text box's id.
/// The id of the signature being edited (the signature editor is a message editor of its own).
pub(crate) const SIGNATURE_ID: u64 = u64::MAX;
/// The ids of the two automatic replies being edited (inside the organisation; outside it).
pub(crate) const VACATION_ID: u64 = u64::MAX - 1;
pub(crate) const VACATION_OUTSIDE_ID: u64 = u64::MAX - 2;
/// The id of the template being edited in My templates (upstream issue #327).
pub(crate) const TEMPLATE_ID: u64 = u64::MAX - 3;

/// An editor of a text that isn't a message (a signature, an automatic reply, a template): no
/// address book, tables or mentions.
pub(crate) fn is_standalone(id: u64) -> bool {
    id >= TEMPLATE_ID
}

pub(crate) fn body_id(c: &Compose) -> egui::Id {
    egui::Id::unique(("compose-body", c.id))
}

fn selection(ctx: &egui::Context, id: egui::Id, n: usize) -> Option<Range<usize>> {
    let state = egui::TextEdit::load_state(ctx, id)?;
    let r = state.cursor.char_range()?.as_sorted_char_range();
    Some(r.start.0.min(n)..r.end.0.min(n))
}

/// The ends of the selection in text box `id`: where it started, and where the cursor is.
pub(crate) fn caret(ctx: &egui::Context, id: egui::Id) -> Option<(usize, usize)> {
    let r = egui::TextEdit::load_state(ctx, id)?.cursor.char_range()?;
    Some((r.secondary.index.0, r.primary.index.0))
}

/// Select from `from` to the cursor at `to` in text box `id`.
pub(crate) fn set_caret(ctx: &egui::Context, id: egui::Id, from: usize, to: usize) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
    state.store(ctx, id);
}

fn set_selection(ctx: &egui::Context, id: egui::Id, r: Range<usize>) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(r.start), CCursor::new(r.end))));
    state.store(ctx, id);
}

/// The look typing at `at` takes: the character before (or after, at a paragraph's start),
/// without a link the text doesn't continue.
/// The styles of `text`, which the text box just made from `before` (a key, a paste, a
/// deletion) with `sel` selected. The text box lays the new text out at once, before [`body`]
/// makes the message's styles follow it: laid out with `before`'s, each run started a character
/// off and a picture was drawn a character early, for a frame at every key (the quoted message
/// under a reply flashed while typing, 2026-11-03).
pub(crate) fn following<'a>(before: &str, text: &str, styles: &'a Styles, typing: &Style, sel: &Range<usize>) -> std::borrow::Cow<'a, Styles> {
    if text == before {
        return std::borrow::Cow::Borrowed(styles);
    }
    // Where the cursor ends when what was typed replaced the selection (`edit_at` checks it,
    // and finds the change on its own when it's something else).
    let kept = before.chars().count().saturating_sub(sel.end.saturating_sub(sel.start));
    let cursor = text.chars().count().checked_sub(kept).map(|typed| sel.start.saturating_add(typed));
    let mut st = styles.clone();
    st.edit_at(before, text, typing, cursor);
    std::borrow::Cow::Owned(st)
}

/// The look of what's typed at `at`: the text's there, else none.
pub(crate) fn typing_style(text: &str, styles: &Styles, at: usize) -> Style {
    typing_style_or(text, styles, at, &Style::default())
}

/// The look of what's typed at `at` in the message `c`: the text's there, else the one the
/// message is written in ([`Compose::typed`]).
pub(crate) fn typed_at(c: &Compose, at: usize) -> Style {
    typing_style_or(&c.body, &c.styles, at, &c.typed)
}

fn typing_style_or(text: &str, styles: &Styles, at: usize, otherwise: &Style) -> Style {
    let chars: Vec<char> = text.chars().collect();
    let before = at.checked_sub(1).filter(|i| chars.get(*i).is_some_and(|c| *c != '\n'));
    let i = before.or_else(|| chars.get(at).filter(|c| **c != '\n').map(|_| at));
    let Some(i) = i else { return otherwise.clone() };
    let mut s = styles.style(i).for_typing();
    if s.link.is_some() && styles.style(at).link != s.link {
        s.link = None;
    }
    s
}

/// A change the ribbon or a shortcut asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Op {
    Bold,
    Italic,
    Underline,
    Strike,
    Size(u8),
    Grow,
    Shrink,
    Color(Option<[u8; 3]>),
    Highlight(Option<[u8; 3]>),
    Bullets,
    Numbers,
    Align(Align),
    Indent,
    Outdent,
    Clear,
    Link(String),
    Unlink,
    /// A typeface (`None`: the message's own).
    Font(Option<String>),
    /// A horizontal line on a paragraph of its own at the cursor.
    Rule,
    /// Text put in at the cursor (in place of the selection), as typing would.
    Insert(String),
}

/// Apply `op` to the selection (or to what's typed next, when nothing is selected).
pub(crate) fn apply(ed: &mut Editor, c: &mut Compose, op: Op) {
    let message_size = c.base_size();
    c.styles.fit(&c.body);
    let n = c.body.chars().count();
    let sel = ed.sel.start.min(n)..ed.sel.end.min(n);
    // Typed in, it takes the style typing would; a plain text message stays plain.
    if let Op::Insert(text) = &op {
        let style = ed.typing.clone().unwrap_or_else(|| typed_at(c, sel.start));
        replace(ed, c, sel, text, style);
        return;
    }
    if op == Op::Rule {
        // The line goes on a paragraph of its own: a break before it and one after, the
        // cursor on the paragraph after it.
        let style = typed_at(c, sel.start);
        let at = sel.start;
        replace(ed, c, sel, "\n\n", style);
        c.styles.relayout(&c.body, at + 1..at + 1, |p| *p = rich::Para { rule: true, ..Default::default() });
        c.plain = false;
        return;
    }
    ed.remember(c, sel.end);
    let collapsed = sel.is_empty();
    let base = ed.typing.clone().unwrap_or_else(|| typed_at(c, sel.start));
    let toggled = |get: fn(&Style) -> bool| -> bool { if collapsed { !get(&base) } else { !rich::all(&c.body, &c.styles, sel.clone(), get) } };
    type F = Box<dyn Fn(&Style) -> Style>;
    let char_op: Option<F> = match op.clone() {
        Op::Bold => {
            let on = toggled(|s| s.bold);
            Some(Box::new(move |s| Style { bold: on, ..s.clone() }))
        }
        Op::Italic => {
            let on = toggled(|s| s.italic);
            Some(Box::new(move |s| Style { italic: on, ..s.clone() }))
        }
        Op::Underline => {
            let on = toggled(|s| s.underline);
            Some(Box::new(move |s| Style { underline: on, ..s.clone() }))
        }
        Op::Strike => {
            let on = toggled(|s| s.strike);
            Some(Box::new(move |s| Style { strike: on, ..s.clone() }))
        }
        // The message's own size (issue #267) is no size of the text's own.
        Op::Size(z) => Some(Box::new(move |s| Style { size: (z != message_size).then_some(z), ..s.clone() })),
        Op::Grow | Op::Shrink => {
            let up = op == Op::Grow;
            Some(Box::new(move |s| {
                let z = rich::step_size(s.size.unwrap_or(message_size), up);
                Style { size: (z != message_size).then_some(z), ..s.clone() }
            }))
        }
        Op::Color(col) => Some(Box::new(move |s| Style { color: col, ..s.clone() })),
        Op::Highlight(col) => Some(Box::new(move |s| Style { highlight: col, ..s.clone() })),
        // Back to the look the message is written in, as Outlook's.
        Op::Clear => {
            let typed = c.typed.clone();
            Some(Box::new(move |s| Style { picture: s.picture.clone(), ..typed.clone() }))
        }
        Op::Link(url) => {
            let url = url.trim().to_string();
            Some(Box::new(move |s| Style { link: Some(url.clone()), ..s.clone() }))
        }
        Op::Unlink => Some(Box::new(|s| Style { link: None, ..s.clone() })),
        Op::Font(f) => Some(Box::new(move |s| Style { font: f.clone(), ..s.clone() })),
        _ => None,
    };
    if let Some(f) = char_op {
        if collapsed {
            ed.typing = Some(f(&base));
        } else {
            c.styles.restyle(&c.body, sel.clone(), f);
        }
    }
    let (first, last) = rich::lines_of(&c.body, sel.clone());
    let all_list = |kind: List| (first..=last).all(|l| c.styles.para(l).list == kind);
    match op {
        Op::Bullets | Op::Numbers => {
            let kind = if op == Op::Bullets { List::Bullet } else { List::Number };
            let to = if all_list(kind) { List::None } else { kind };
            c.styles.relayout(&c.body, sel, |p| p.list = to);
        }
        Op::Align(a) => c.styles.relayout(&c.body, sel, |p| p.align = a),
        Op::Indent => c.styles.relayout(&c.body, sel, |p| p.indent = p.indent.saturating_add(1)),
        Op::Outdent => c.styles.relayout(&c.body, sel, |p| p.indent = p.indent.saturating_sub(1)),
        Op::Clear => c.styles.relayout(&c.body, sel, |p| *p = rich::Para { rule: p.rule, ..Default::default() }),
        _ => {}
    }
    c.plain = false;
}

/// Put `text` in place of the characters in `range`, with style `style`.
fn replace(ed: &mut Editor, c: &mut Compose, range: Range<usize>, text: &str, style: Style) {
    ed.remember(c, range.end);
    let old = c.body.clone();
    let byte = |at: usize| old.char_indices().nth(at).map_or(old.len(), |(b, _)| b);
    let (a, b) = (byte(range.start), byte(range.end.max(range.start)));
    c.body.replace_range(a..b, text);
    let n = text.chars().count();
    c.styles.edit_at(&old, &c.body, &style, Some(range.start + n));
    ed.sel = range.start + n..range.start + n;
}

fn undo(ed: &mut Editor, c: &mut Compose, ctx: &egui::Context, redo: bool) {
    let (from, to) = if redo { (&mut ed.redo, &mut ed.undo) } else { (&mut ed.undo, &mut ed.redo) };
    let Some(s) = from.pop() else { return };
    let mut now = Snap { text: c.body.clone(), styles: c.styles.clone(), cursor: ed.sel.end, signed: None };
    match s.signed {
        Some(was) => now.signed = Some(Box::new(c.put_back(s.text, s.styles, *was))),
        None => (c.body, c.styles) = (s.text, s.styles),
    }
    to.push(now);
    let at = s.cursor.min(c.body.chars().count());
    ed.sel = at..at;
    ed.typing = None;
    set_selection(ctx, body_id(c), at..at);
}

/// Undo, as Ctrl+Z does.
#[cfg(test)]
pub(crate) fn undo_for_test(ed: &mut Editor, c: &mut Compose, ctx: &egui::Context) {
    undo(ed, c, ctx, false);
}

/// Outlook's shortcuts in the text, taken before the text box sees them.
fn keys(ui: &mut Ui, ed: &mut Editor, c: &mut Compose, acts: &mut Vec<Action>) {
    let ctx = ui.ctx().clone();
    let id = body_id(c);
    let n = c.body.chars().count();
    if let Some(sel) = selection(&ctx, id, n) {
        ed.sel = sel;
    }
    let cmd = Modifiers::COMMAND;
    let cs = Modifiers::COMMAND | Modifiers::SHIFT;
    let mut ops = Vec::new();
    let (mut undo_k, mut redo_k, mut link_k, mut book_k) = (false, false, false, false);
    // Copy and Cut are the editor's own: the clipboard gets the look as HTML, not the text alone.
    let (mut copy_k, mut cut_k, mut paste_k) = (false, false, false);
    // Lists: Enter on an empty item ends the list, Backspace at an item's start takes its bullet
    // away, Tab and Shift+Tab move it in and out.
    let line = rich::lines_of(&c.body, ed.sel.start..ed.sel.start).0;
    let para = c.styles.para(line);
    let line_start = c.body.split('\n').take(line).map(|l| l.chars().count() + 1).sum::<usize>();
    let line_empty = c.body.split('\n').nth(line).is_some_and(str::is_empty);
    let at_start = ed.sel.is_empty() && ed.sel.start == line_start;
    let listed = para.list != List::None;
    ui.input_mut(|i| {
        if !c.sending {
            i.events.retain(|e| match e {
                egui::Event::Copy => {
                    copy_k = true;
                    false
                }
                egui::Event::Cut => {
                    cut_k = true;
                    false
                }
                _ => true,
            });
        }
        // With Shift first, so Ctrl+Shift+Z isn't taken as Ctrl+Z. On a Mac ⌘⇧Z is Redo (as
        // everywhere on it), so clearing the formatting there is Ctrl+Space alone.
        if cfg!(target_os = "macos") {
            redo_k = i.consume_key(cs, Key::Z);
        } else if i.consume_key(cs, Key::Z) {
            ops.push(Op::Clear);
        }
        for (m, k, op) in [
            (cs, Key::L, Op::Bullets),
            (cs, Key::Period, Op::Grow),
            (cs, Key::Comma, Op::Shrink),
            (cs, Key::T, Op::Outdent),
            (cmd, Key::B, Op::Bold),
            (cmd, Key::I, Op::Italic),
            (cmd, Key::U, Op::Underline),
            (cmd, Key::CloseBracket, Op::Grow),
            (cmd, Key::OpenBracket, Op::Shrink),
            (cmd, Key::L, Op::Align(Align::Left)),
            (cmd, Key::E, Op::Align(Align::Center)),
            (cmd, Key::R, Op::Align(Align::Right)),
            (cmd, Key::T, Op::Indent),
            (cmd, Key::Space, Op::Clear),
        ] {
            if i.consume_key(m, k) {
                ops.push(op);
            }
        }
        book_k = i.consume_key(cs, Key::B);
        undo_k = i.consume_key(cmd, Key::Z);
        redo_k |= i.consume_key(cmd, Key::Y);
        link_k = i.consume_key(cmd, Key::K);
        // Ctrl+Insert copies and Shift+Insert pastes, as egui has them on Windows alone (there
        // they come as Ctrl+C and Ctrl+V do); the browser has them itself.
        if !cfg!(target_arch = "wasm32") {
            copy_k |= !c.sending && i.consume_key(Modifiers::CTRL, Key::Insert);
            paste_k = !c.sending && i.consume_key(Modifiers::SHIFT, Key::Insert);
        }
        if listed && line_empty && ed.sel.is_empty() && i.consume_key(Modifiers::NONE, Key::Enter) {
            ops.push(if para.list == List::Bullet { Op::Bullets } else { Op::Numbers });
        }
        if at_start && (listed || para.indent > 0) && i.consume_key(Modifiers::NONE, Key::Backspace) {
            ops.push(if listed { if para.list == List::Bullet { Op::Bullets } else { Op::Numbers } } else { Op::Outdent });
        }
        // A table pasted in is one thing: Backspace after it, or Delete before it, takes all of
        // it (its unseen letters one at a time would leave the rest of them as text).
        if !c.sending && ed.sel.is_empty() {
            for card in ed.tables.clone() {
                let key = if ed.sel.start == card.range.end {
                    Some(Key::Backspace)
                } else if ed.sel.start == card.range.start {
                    Some(Key::Delete)
                } else {
                    None
                };
                if let Some(key) = key
                    && i.consume_key(Modifiers::NONE, key)
                {
                    let style = typed_at(c, card.range.start);
                    replace(ed, c, card.range.clone(), "", style);
                    set_selection(&ctx, id, card.range.start..card.range.start);
                    ed.sel = card.range.start..card.range.start;
                    return;
                }
            }
        }
        if listed && i.consume_key(Modifiers::SHIFT, Key::Tab) {
            ops.push(Op::Outdent);
        }
        if listed && i.consume_key(Modifiers::NONE, Key::Tab) {
            ops.push(Op::Indent);
        }
    });
    for op in ops {
        apply(ed, c, op);
    }
    if undo_k || redo_k {
        undo(ed, c, &ctx, redo_k);
    }
    let sel = ed.sel.start.min(n)..ed.sel.end.min(n);
    if cut_k && !sel.is_empty() {
        cut(ui, ed, c, &sel);
        set_selection(&ctx, id, ed.sel.clone());
    } else if copy_k && !sel.is_empty() {
        copy_selection(ui, c, &sel);
    }
    // The system is asked for the clipboard, which comes as Ctrl+V's paste does.
    if paste_k {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        ed.pastes.ask(&ctx, "Shift+Insert");
    }
    if link_k {
        ed.link = Some(LinkForm::open(c, ed.sel.clone()));
    }
    if book_k && !is_standalone(c.id) {
        acts.push(Action::Dialog(Dialog::select_names(c, "to")));
    }
}

/// The message text: the text box, then bullets and numbers, rules and pictures drawn over it.
/// `suggest_mentions` (the message's own body alone) asks for the people the `@…` typed fits,
/// as the To field does; `None` where no list is offered (a block of the original under a reply).
pub(crate) fn body(
    ui: &mut Ui,
    t: &Tokens,
    ed: &mut Editor,
    c: &mut Compose,
    start_at: Option<usize>,
    acts: &mut Vec<Action>,
    suggest_mentions: Option<&mut dyn FnMut(&str) -> Vec<quatrelle_engine::Suggestion>>,
) {
    let id = body_id(c);
    c.styles.fit(&c.body);
    // Back from the ribbon: the cursor (or selection) where it was, typing in the text again.
    // Not on the frame of the click itself, when the text box gives the keyboard up because
    // it was clicked elsewhere.
    if ed.refocus.is_some() {
        if ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
            ui.ctx().request_repaint();
        } else if let Some(sel) = ed.refocus.take() {
            ui.memory_mut(|m| m.request_focus(id));
            set_selection(ui.ctx(), id, sel.clone());
            ed.sel = sel;
            // Paste from the right-click menu: the system sends the text to the text box now
            // that it has the keyboard.
            if std::mem::take(&mut ed.paste) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ed.pastes.ask(ui.ctx(), "the menu's Paste");
            }
        }
    }
    if ui.memory(|m| m.has_focus(id)) {
        keys(ui, ed, c, acts);
        // Ctrl+Shift+V in the text (issue #464): the paste it asked for goes in as text alone, as
        // Paste › Keep text only; the key itself was taken out of the window's input.
        if crate::app::take_plain_pasted(ui.ctx()) {
            ed.paste_plain = true;
            ed.pastes.ask(ui.ctx(), "Ctrl+Shift+V");
        }
        pasted(ui, ed, c, id);
    }
    // The mention (`@…`) list open takes the arrows, Enter and Escape before the text box sees
    // them — also on the frame Escape lands, when egui has already let the focus go.
    mentions::keys(ui, ed, c);
    // A middle click on the text pastes the X11/Wayland selection there, keyboard or not.
    if !c.plain {
        middle_click_markdown(ui, ed, c, id);
    }
    let before = c.body.clone();
    let styles = c.styles.clone();
    // The look of what's typed now: the ribbon's choice, else the text's at the cursor.
    let typing = ed.typing.clone().unwrap_or_else(|| typing_style_or(&before, &styles, ed.sel.start, &c.typed));
    let sel = ed.sel.clone();
    let plain = c.plain;
    let tokens = *t;
    // The original under a reply isn't checked, as Outlook leaves it.
    let check = if ed.in_quote {
        let whole = 0..c.body.len();
        crate::spellcheck::Check { skip: std::iter::once(whole).collect(), ..check_for(c) }
    } else {
        check_for(c)
    };
    let sizes = signature::with_room(pictures::sizes_as_set(picture_sizes(ed, c), c), &ed.signature);
    let base = c.base_size();
    // Tables pasted in (issue #268), drawn where their text stands; only in a message's own text.
    ed.tables = if plain || is_standalone(c.id) || ed.in_quote {
        Vec::new()
    } else {
        c.table_places()
            .into_iter()
            .filter_map(|(i, range)| {
                let t = c.tables.get(i)?;
                let stamp = TableCard::stamp(&t.code);
                Some(TableCard { index: i, stamp, size: ed.table_sizes.get(&stamp).copied(), range })
            })
            .collect()
    };
    let table_cards = ed.tables.clone();
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let text = buf.as_str();
        layout(ui, text, &following(&before, text, &styles, &typing, &sel), plain, &tokens, wrap, &check, &sizes, base, &table_cards)
    };
    // As tall as the pane; above the original of a reply shown as it came, as its text (a few
    // lines at least), but where it's the message itself, not one answered: as its own text; a
    // block of that original, as its own.
    let itself = c.quote.is_some() && c.mode.is_none();
    let height = match (ed.in_quote, c.quote.is_some()) {
        (true, _) => 0.0,
        (false, true) if itself => 0.0,
        (false, true) => 96.0,
        (false, false) => ui.available_height().max(220.0),
    };
    // A right-click inside the selection keeps it (egui's text box moves the cursor on any
    // press); one outside it moves the cursor there, as Outlook does.
    let kept = ed.sel.clone();
    let right_press = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary));
    // The selection is drawn behind the text while the text box doesn't have the keyboard
    // (a menu, a dialog or the ribbon has it), so what's selected stays plain to see.
    let behind = ui.painter().add(egui::Shape::Noop);
    // No hint over a first line that's a list item or indented (its bullet is drawn there), nor
    // over a message that's there already.
    let p0 = c.styles.para(0);
    let hint = match (p0.list == List::None && p0.indent == 0 && !ed.in_quote && !itself, c.id) {
        (false, _) => "",
        (true, SIGNATURE_ID) => tl!("Write your signature, or paste it…"),
        (true, VACATION_ID | VACATION_OUTSIDE_ID) => tl!("I'm away until…"),
        (true, TEMPLATE_ID) => tl!("Write the text to reuse, or paste it…"),
        (true, _) => tl!("Write your message…"),
    };
    let edit = egui::TextEdit::multiline(&mut c.body)
        .id(id)
        .frame(egui::Frame::NONE)
        .hint_text(hint)
        .lock_focus(true)
        // Come to with Tab, its cursor at the text's start, as the window opening in it puts it:
        // egui's put it at the end, under the signature or the quote (#436).
        .cursor_at_end(false)
        .desired_width(f32::INFINITY)
        .min_size(vec2(ui.available_width(), height))
        .desired_rows(if ed.in_quote || itself { 1 } else { 4 });
    // While an `@…` is at the cursor, its list may be open: Escape then acts on the list (it
    // closes it), not on egui's focus, as a completion list does.
    let popup = ed.mentions.open.as_ref().is_some_and(|o| !o.dismissed) || rich::mention::at_token(&before, ed.sel.end).is_some();
    let mut filter = edit.get_event_filter();
    filter.escape = popup;
    let out = edit.event_filter(filter).layouter(&mut layouter).show(ui);
    ed.drawn = Some(Drawn { galley: out.galley.clone(), pos: out.galley_pos, rect: out.response.rect });
    let mut cursor = out.cursor_range.map(|r| {
        let r = r.as_sorted_char_range();
        r.start.0..r.end.0
    });
    if right_press && let Some(p) = out.response.interact_pointer_pos().or_else(|| out.response.hover_pos()) {
        let at = out.galley.cursor_from_pos(p - out.galley_pos).index.0.min(c.body.chars().count());
        if !kept.is_empty() && (kept.start..=kept.end).contains(&at) {
            set_selection(ui.ctx(), id, kept.clone());
            cursor = Some(kept.clone());
        } else {
            // A right-click puts the caret where it landed, as Outlook's does: the menu then
            // knows which word it was opened on (without it the caret stayed where it was, and
            // a misspelt word got no suggestions at all).
            set_selection(ui.ctx(), id, at..at);
            cursor = Some(at..at);
        }
    }
    if c.body != before {
        ed.typing = None;
        let now = ui.input(|i| i.time);
        let breaks = c.body.matches('\n').count() != before.matches('\n').count();
        if now - ed.last_change > 1.0 || breaks || ed.undo.is_empty() {
            ed.undo.push(Snap { text: before.clone(), styles: styles.clone(), cursor: ed.sel.start, signed: None });
            if ed.undo.len() > UNDO_MAX {
                ed.undo.remove(0);
            }
            ed.redo.clear();
        }
        ed.last_change = now;
        c.styles.edit_at(&before, &c.body, &typing, cursor.as_ref().map(|r| r.end));
        ui.ctx().request_repaint();
    } else if cursor.as_ref().is_some_and(|r| *r != ed.sel) {
        // The cursor moved: what the ribbon set for typing no longer applies.
        ed.typing = None;
    }
    if let Some(r) = cursor {
        ed.sel = r;
    }
    if let Some(at) = start_at {
        out.response.request_focus();
        set_selection(ui.ctx(), id, at..at);
        ed.sel = at..at;
    }
    // The `@…` ending at the cursor opens the mention list (the To field's people), unless the
    // text box lost the keyboard.
    let focused = ui.memory(|m| m.has_focus(id));
    mentions::update(ed, c, focused, suggest_mentions);
    if !c.plain {
        decorate(ui, t, ed, c, &out.galley, out.galley_pos);
        pictures::interact(ui, t, ed, c, out.galley.job.wrap.max_width);
    }
    signature::place(ui, ed, c, &out.galley, out.galley_pos);
    // Where each table card's room landed this frame, for [`crate::reading::compose::tables::draw`].
    ed.table_rects = ed
        .tables
        .iter()
        .map(|card| {
            let row = out.galley.pos_from_cursor(CCursor::new(card.last_line(&c.body)));
            let size = card.size.unwrap_or(vec2(480.0, 120.0));
            (card.index, Rect::from_min_size(egui::pos2(out.galley_pos.x, out.galley_pos.y + row.min.y), vec2(out.response.rect.width(), size.y)))
        })
        .collect();
    if !out.response.has_focus() && !ed.sel.is_empty() {
        let color = ui.visuals().selection.bg_fill.gamma_multiply(0.45);
        let shapes: Vec<egui::Shape> = selection_rects(&out.galley, ed.sel.clone())
            .into_iter()
            .map(|r| egui::Shape::rect_filled(r.translate(out.galley_pos.to_vec2()), 0.0, color))
            .collect();
        ui.painter().set(behind, egui::Shape::Vec(shapes));
    }
    // Where the right-click landed in the text (none when the menu is opened another way).
    let at_pointer =
        out.response.interact_pointer_pos().or_else(|| out.response.hover_pos()).map(|p| out.galley.cursor_from_pos(p - out.galley_pos).index.0);
    // Its menu is its own, with more in it than any text box's.
    crate::app::own_menu(&out.response.ctx, out.response.id);
    // Named for a screen reader, which read it as "edit", nothing more.
    out.response.ctx.accesskit_node_builder(out.response.id, |n| n.set_label(tl!("Message")));
    text_menu(&out.response, ed, c, acts, at_pointer);
    // The mention list under the cursor, over everything.
    let drawn = ed.drawn.as_ref().map(|d| (d.galley.clone(), d.pos));
    if let Some((galley, pos)) = drawn {
        mentions::show(ui, t, ed, c, &galley, pos);
    }
}

/// The rectangles a selection covers, one per row (galley coordinates).
pub(crate) fn selection_rects(g: &Galley, sel: Range<usize>) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    // Long selections are drawn in full; past this many characters only their start is.
    for i in sel.start..sel.end.min(sel.start + 20_000) {
        let a = g.pos_from_cursor(CCursor::new(i));
        let b = g.pos_from_cursor(CCursor::new(i + 1));
        // A line's end: the selection runs a little past the text, as text boxes show it.
        let right = if (b.min.y - a.min.y).abs() < 0.5 { b.min.x } else { a.min.x + 5.0 };
        let r = Rect::from_min_max(egui::pos2(a.min.x, a.min.y), egui::pos2(right.max(a.min.x), a.max.y));
        match out.last_mut() {
            Some(last) if (last.min.y - r.min.y).abs() < 0.5 => *last = last.union(r),
            _ => out.push(r),
        }
    }
    out
}

/// Each picture's own size in points (one pixel a point, as Outlook shows a picture), read from
/// its header the first time; one that can't be read gets none (a placeholder's room).
fn picture_sizes(ed: &mut Editor, c: &Compose) -> HashMap<String, Vec2> {
    for p in &c.inline {
        if ed.picture_sizes.contains_key(&p.cid) {
            continue;
        }
        let read = image::ImageReader::new(std::io::Cursor::new(&p.data)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
        if let Some((w, h)) = read.filter(|(w, h)| *w > 0 && *h > 0) {
            ed.picture_sizes.insert(p.cid.clone(), vec2(w as f32, h as f32));
        }
    }
    ed.picture_sizes.clone()
}

/// Bullets and numbers, rules and pictures.
fn decorate(ui: &mut Ui, t: &Tokens, ed: &mut Editor, c: &Compose, g: &Galley, origin: egui::Pos2) {
    let painter = ui.painter().clone();
    let at = |i: usize| -> Rect { g.pos_from_cursor(CCursor::new(i)).translate(origin.to_vec2()) };
    let mut i = 0usize;
    let mut numbers: Vec<u32> = vec![0; 16];
    let right = ui.min_rect().right().max(origin.x + g.size().x);
    for (n, line) in c.body.split('\n').enumerate() {
        let p = c.styles.para(n);
        let r = at(i);
        if p.rule {
            let y = r.center().y;
            painter.line_segment([egui::pos2(origin.x, y), egui::pos2(right, y)], Stroke::new(1.0, t.border));
        }
        let depth = usize::from(p.indent).min(15);
        match p.list {
            List::None => numbers.iter_mut().for_each(|x| *x = 0),
            List::Bullet | List::Number => {
                for x in numbers.iter_mut().skip(depth + 1) {
                    *x = 0;
                }
                let style = c.styles.style(i);
                let px = f32::from(style.size()) * PX;
                let mark = if p.list == List::Bullet {
                    if depth % 2 == 0 { "•".to_string() } else { "◦".to_string() }
                } else {
                    let k = numbers.get_mut(depth).map(|x| {
                        *x += 1;
                        *x
                    });
                    format!("{}.", k.unwrap_or(1))
                };
                let x = origin.x + f32::from(p.indent) * INDENT + INDENT - 8.0;
                painter.text(egui::pos2(x, r.center().y), egui::Align2::RIGHT_CENTER, mark, theme::regular(px), t.text);
            }
        }
        if p.list != List::Number
            && let Some(x) = numbers.get_mut(depth)
        {
            *x = 0;
        }
        for (k, ch) in line.chars().enumerate() {
            if ch != PICTURE {
                continue;
            }
            let Some(cid) = c.styles.style(i + k).picture else { continue };
            // At its size up to the text's width, from where its character is.
            pictures::draw(ui, t, ed, c, i + k, &cid, at(i + k), g.job.wrap.max_width);
        }
        i += line.chars().count() + 1;
    }
}

#[cfg(test)]
mod tests;
