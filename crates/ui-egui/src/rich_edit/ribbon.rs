// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The message window's ribbon, as Outlook's: the tabs Message, Insert, Options, Format Text
//! and Review, each a row of named groups of big buttons (the main window's widgets), with
//! Save small at the right of the tabs (and in a window Pop in and Discard).

use quatrelle_engine::Scheme;
use serde_json::json;

use super::*;
use crate::key_tips;
use crate::widgets::{self, Groups};

/// The ribbon's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ComposeTab {
    #[default]
    Message,
    Insert,
    Options,
    FormatText,
    Review,
}

impl ComposeTab {
    const ALL: [(ComposeTab, &'static str); 5] = [
        (ComposeTab::Message, "Message"),
        (ComposeTab::Insert, "Insert"),
        (ComposeTab::Options, "Options"),
        (ComposeTab::FormatText, "Format Text"),
        (ComposeTab::Review, "Review"),
    ];
}

/// What the ribbon needs to know of the message's account and window.
pub(crate) struct RibbonInput<'a> {
    /// The named signatures; the words over an original quoted, which the message's own signature
    /// stands above.
    pub signatures: &'a [quatrelle_engine::NamedSignature],
    pub quote_words: &'a quatrelle_engine::mime::QuoteWords,
    pub clock: &'a Clock,
    /// Delay Delivery (a server account), Voting Buttons (Exchange).
    pub can_delay: bool,
    pub can_vote: bool,
    /// The sending account has an S/MIME certificate, an OpenPGP key: Encrypt and Sign are
    /// offered (with both, the choice between them).
    pub has_cert: bool,
    pub has_pgp: bool,
    /// What the message would be signed and encrypted with now ([`Scheme::Smime`] or
    /// [`Scheme::Pgp`]).
    pub scheme_now: Option<Scheme>,
    /// Written in a window of its own; and windows can open at all (not the browser).
    pub in_window: bool,
    pub can_pop: bool,
    /// A language model is set in Options: Rewrite is offered.
    pub assistant: bool,
    /// Something is typed above the signature and the message quoted: Rewrite has it to work on.
    pub written: bool,
    /// The emoji put in last, newest first (Insert › Emoji's Recent row).
    pub recent_emoji: &'a [String],
    /// The person's templates (My templates, upstream issue #327).
    pub templates: &'a [quatrelle_engine::Template],
    /// An account is signed in to its Nextcloud: Attach File offers its files too.
    pub cloud: bool,
}

/// Typefaces offered (Outlook's usual ones); the first is the message's own.
pub(crate) const FONTS: [&str; 10] =
    ["Aptos", "Calibri", "Arial", "Segoe UI", "Tahoma", "Verdana", "Georgia", "Times New Roman", "Cambria", "Courier New"];

/// The tabs, then the chosen tab's groups.
pub(crate) fn compose_ribbon(ui: &mut Ui, tokens: &Tokens, ed: &mut Editor, c: &mut Compose, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    let t = *tokens;
    tabs(ui, t, ed, c, input, acts);
    ui.add_space(2.0);
    c.styles.fit(&c.body);
    let n = c.body.chars().count();
    let sel = ed.sel.start.min(n)..ed.sel.end.min(n);
    let mut ops: Vec<Op> = Vec::new();
    crate::widgets::floating_scroll_bars(ui);
    egui::ScrollArea::horizontal().id_salt(("compose-ribbon", c.id)).show(ui, |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let _tips = key_tips::row(ui, tips_id(c), key_tips::Level::Buttons);
            let mut groups = Groups::new(ui);
            match ed.tab {
                ComposeTab::Message => {
                    clipboard(ui, t, ed, c, &sel);
                    groups.end(ui, &t, "Clipboard");
                    font(ui, t, ed, c, &sel, &mut ops, true);
                    groups.end(ui, &t, "Basic Text");
                    names(ui, t, c, acts);
                    groups.end(ui, &t, "Names");
                    include(ui, t, ed, c, &sel, input, acts);
                    groups.end(ui, &t, "Include");
                    tags(ui, t, c, input, acts);
                    // In a window, Rewrite on the tab it opens on (in the reading pane it's on
                    // the bar above, beside Discard).
                    if input.assistant && input.in_window {
                        groups.end(ui, &t, "Tags");
                        rewrite_button(ui, &t, ed, c, input, acts);
                        groups.last(ui, &t, "Assistant");
                    } else {
                        groups.last(ui, &t, "Tags");
                    }
                }
                ComposeTab::Insert => {
                    include(ui, t, ed, c, &sel, input, acts);
                    groups.end(ui, &t, "Include");
                    if widgets::big_button(ui, Icon::Rule, "Horizontal line", &t, !c.sending && !c.plain).clicked() {
                        ops.push(Op::Rule);
                    }
                    // Today's date or the time at the cursor, in one of a few ways (Outlook's
                    // Date & Time).
                    let r = widgets::big_button(ui, Icon::Calendar, "Date & time", &t, !c.sending);
                    egui::Popup::menu(&r).show(|ui| {
                        for text in date_choices(input.clock) {
                            if ui.button(text.as_str()).clicked() {
                                ops.push(Op::Insert(text));
                                ui.close();
                            }
                        }
                    });
                    groups.last(ui, &t, "Text");
                }
                ComposeTab::Options => options(ui, t, c, input, &mut groups, acts),
                ComposeTab::FormatText => {
                    clipboard(ui, t, ed, c, &sel);
                    groups.end(ui, &t, "Clipboard");
                    font(ui, t, ed, c, &sel, &mut ops, false);
                    groups.end(ui, &t, "Font");
                    ui.add_enabled_ui(!c.plain && !c.sending, |ui| {
                        ui.allocate_ui_with_layout(vec2(0.0, widgets::RIBBON_BUTTON_H), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.add_space(20.0);
                            ui.horizontal(|ui| paragraph(ui, t, c, &sel, &mut ops));
                        });
                    });
                    groups.end(ui, &t, "Paragraph");
                    format_choice(ui, c);
                    groups.end(ui, &t, "Format");
                    editing(ui, t, c);
                    groups.last(ui, &t, "Editing");
                }
                ComposeTab::Review => {
                    // The browser has no dictionaries: nothing to check with.
                    if !cfg!(target_arch = "wasm32") {
                        if widgets::big_button(ui, Icon::SpellCheck, "Spelling", &t, !c.sending)
                            .on_hover_text(tl!("Check the spelling of the message (F7)"))
                            .clicked()
                        {
                            acts.push(Action::Dialog(Dialog::spelling()));
                        }
                        // The language the spelling is checked in (Outlook's Review › Language).
                        let r = widgets::big_button(ui, Icon::Language, "Language", &t, !c.sending)
                            .on_hover_text(tl!("The language the spelling is checked in"));
                        egui::Popup::menu(&r).show(|ui| language_menu(ui, c, acts));
                    }
                    // How much is written: the selection's count, or the whole message's.
                    if widgets::big_button(ui, Icon::WordCount, "Word count", &t, true).clicked() {
                        let range = if sel.is_empty() { 0..n } else { sel.clone() };
                        let text: String = c.body.chars().skip(range.start).take(range.end - range.start).filter(|ch| *ch != rich::PICTURE).collect();
                        acts.push(Action::Dialog(Dialog::WordCount(count_words(&text), !sel.is_empty())));
                    }
                    if input.assistant {
                        groups.end(ui, &t, "Proofing");
                        rewrite_button(ui, &t, ed, c, input, acts);
                        groups.last(ui, &t, "Assistant");
                    } else {
                        groups.last(ui, &t, "Proofing");
                    }
                }
            }
        });
    });
    link_dialog(ui, &t, ed, c);
    let changed = !ops.is_empty();
    for op in ops {
        apply(ed, c, op);
    }
    if changed {
        ed.refocus = Some(ed.sel.clone());
    }
}

/// The ribbon's name to its letters (`keys/key_tips.rs`).
fn tips_id(c: &Compose) -> egui::Id {
    egui::Id::unique(("compose-ribbon", c.id))
}

/// The tab strip: the tabs at the left; Save at the right, and in a window Pop in and Discard.
fn tabs(ui: &mut Ui, t: Tokens, ed: &mut Editor, c: &Compose, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let _tips = key_tips::row(ui, tips_id(c), key_tips::Level::Tabs);
        for (tab, label) in ComposeTab::ALL {
            let on = ed.tab == tab;
            let r = ui.add(
                egui::Button::new(RichText::new(tl!(label)).color(if on { t.accent } else { t.dim }).font(if on {
                    theme::bold(13.5)
                } else {
                    theme::regular(13.5)
                }))
                .frame_when_inactive(false),
            );
            key_tips::tab(ui, &r, tl!(label));
            if on {
                // The underline glides from the tab left to the one chosen.
                let rect = r.rect;
                let ctx = ui.ctx().clone();
                let left = crate::motion::glide(&ctx, egui::Id::unique(("compose-tab-left", c.id)), rect.left() + 6.0, crate::motion::NORMAL);
                let right = crate::motion::glide(&ctx, egui::Id::unique(("compose-tab-right", c.id)), rect.right() - 6.0, crate::motion::NORMAL);
                ui.painter()
                    .line_segment([egui::pos2(left, rect.bottom() + 1.0), egui::pos2(right, rect.bottom() + 1.0)], Stroke::new(2.0, t.accent));
            }
            if r.clicked() {
                ed.tab = tab;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // In the reading pane, Pop out and Discard have buttons of their own above.
            if input.in_window {
                if widgets::tiny_icon_button(ui, Icon::Delete, "Discard", &t).clicked() {
                    acts.push(Action::Run("compose.discard", json!({})));
                }
                if input.can_pop && widgets::tiny_icon_button(ui, Icon::PopIn, "Back to the reading pane", &t).clicked() {
                    acts.push(Action::Run("compose.popIn", json!({})));
                }
            }
            if !c.sending && widgets::tiny_icon_button(ui, Icon::Drafts, "Save draft (Ctrl+S)", &t).clicked() {
                acts.push(Action::Run("compose.saveDraft", json!({})));
            }
            // When it was last saved, on its own every few minutes or with Save draft (#327):
            // quietly, beside the button, as the list writes a time.
            if let Some(at) = c.saved_at {
                let when = crate::i18n::date(&quatrelle_engine::model::dates::list_time(at, input.clock));
                ui.add(egui::Label::new(RichText::new(tf!("Saved {time}", time = when)).color(t.dim).small()).truncate());
            }
        });
    });
}

/// Clipboard: Paste (and its menu), with Cut and Copy stacked beside it.
fn clipboard(ui: &mut Ui, t: Tokens, ed: &mut Editor, c: &mut Compose, sel: &Range<usize>) {
    let some = !sel.is_empty();
    if widgets::big_button(ui, Icon::Paste, "Paste", &t, !c.sending).on_hover_text("Ctrl+V").clicked() {
        ed.paste_here(sel.clone());
    }
    let r = widgets::big_more(ui, "Paste options", &t);
    egui::Popup::menu(&r).show(|ui| {
        if ui.button(tl!("Paste")).clicked() {
            ed.paste_here(sel.clone());
            ui.close();
        }
        if ui.button(tl!("Keep text only")).on_hover_text(tl!("Paste without the look it has where it was copied")).clicked() {
            ed.paste_text_only(sel.clone());
            ui.close();
        }
    });
    widgets::stack(ui, |ui| {
        let r = ui.add_enabled(some && !c.sending, egui::Button::new(tl!("Cut"))).on_hover_text("Ctrl+X");
        key_tips::name(ui, &r, tl!("Cut"));
        if r.clicked() {
            cut(ui, ed, c, sel);
        }
        let r = ui.add_enabled(some, egui::Button::new(tl!("Copy"))).on_hover_text("Ctrl+C");
        key_tips::name(ui, &r, tl!("Copy"));
        if r.clicked() {
            copy_selection(ui, c, sel);
            ed.refocus = Some(sel.clone());
        }
    });
}

/// Editing, as Outlook's message window has it: Find, Replace and Select. The box is the form's
/// (`reading/compose/find.rs`): asked for here.
fn editing(ui: &mut Ui, t: Tokens, c: &Compose) {
    use crate::reading::{FindAsk, ask_find};
    widgets::small_stack(ui, |ui| {
        if widgets::small_button(ui, Icon::Search, "Find", &t, true).on_hover_text(tl!("Find text in the message (F4, Ctrl+F)")).clicked() {
            ask_find(ui.ctx(), FindAsk::Find);
        }
        if widgets::small_button(ui, Icon::Replace, "Replace", &t, !c.sending).on_hover_text(tl!("Replace text in the message (Ctrl+H)")).clicked() {
            ask_find(ui.ctx(), FindAsk::Replace);
        }
        let r = widgets::small_button(ui, Icon::SelectAll, "Select", &t, true);
        egui::Popup::menu(&r).show(|ui| {
            if ui.button(tl!("Select all")).clicked() {
                ask_find(ui.ctx(), FindAsk::SelectAll);
                ui.close();
            }
        });
    });
}

/// Font, on two rows: typeface, size, bigger, smaller, clear; bold, italic, underline,
/// strikethrough, highlight, colour, and (`with_paragraph`, the Message tab) lists, indents
/// and alignment after them.
fn font(ui: &mut Ui, t: Tokens, ed: &Editor, c: &Compose, sel: &Range<usize>, ops: &mut Vec<Op>, with_paragraph: bool) {
    let cur =
        ed.typing.clone().unwrap_or_else(|| if sel.is_empty() { typing_style(&c.body, &c.styles, sel.start) } else { c.styles.style(sel.start) });
    let letter = |bold: bool, italic: bool, under: bool, strike: bool| {
        let line = Stroke::new(1.2, t.text);
        TextFormat {
            font_id: if bold { theme::bold(15.0) } else { theme::regular(15.0) },
            color: t.text,
            italics: italic,
            underline: if under { line } else { Stroke::NONE },
            strikethrough: if strike { line } else { Stroke::NONE },
            ..Default::default()
        }
    };
    ui.add_enabled_ui(!c.plain && !c.sending, |ui| {
        ui.allocate_ui_with_layout(vec2(0.0, widgets::RIBBON_BUTTON_H), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 4.0);
            ui.horizontal(|ui| {
                let shown = cur.font.clone().unwrap_or_else(|| FONTS[0].to_string());
                let r = egui::ComboBox::from_id_salt(("font-name", c.id)).width(118.0).selected_text(shown.as_str()).show_ui(ui, |ui| {
                    for (i, f) in FONTS.iter().enumerate() {
                        if ui.selectable_label(shown == *f, *f).clicked() {
                            ops.push(Op::Font((i > 0).then(|| f.to_string())));
                        }
                    }
                });
                key_tips::name(ui, &r.response, tl!("Font"));
                // Text with no size of its own is in the message's (issue #267).
                let shown = cur.size.unwrap_or(c.base_size());
                let r = egui::ComboBox::from_id_salt(("font-size", c.id)).width(48.0).selected_text(shown.to_string()).show_ui(ui, |ui| {
                    for z in rich::SIZES {
                        if ui.selectable_label(shown == z, z.to_string()).clicked() {
                            ops.push(Op::Size(z));
                        }
                    }
                });
                key_tips::name(ui, &r.response, tl!("Size"));
                for (ic, tip, op) in [
                    (Icon::FontGrow, "Increase font size (Ctrl+])", Op::Grow),
                    (Icon::FontShrink, "Decrease font size (Ctrl+[)", Op::Shrink),
                    (Icon::ClearFormat, "Clear all formatting (Ctrl+Space)", Op::Clear),
                ] {
                    if fmt_button(ui, &t, Face::Icon(ic), false, tip).clicked() {
                        ops.push(op);
                    }
                }
            });
            ui.horizontal(|ui| {
                for (s, face, on, tip, op) in [
                    ("B", letter(true, false, false, false), cur.bold, "Bold (Ctrl+B)", Op::Bold),
                    ("I", letter(false, true, false, false), cur.italic, "Italic (Ctrl+I)", Op::Italic),
                    ("U", letter(false, false, true, false), cur.underline, "Underline (Ctrl+U)", Op::Underline),
                    ("ab", letter(false, false, false, true), cur.strike, "Strikethrough", Op::Strike),
                ] {
                    if fmt_button(ui, &t, Face::Letter(s, face), on, tip).clicked() {
                        ops.push(op);
                    }
                }
                if let Some(h) = color_button(ui, &t, "ab", cur.highlight, &HIGHLIGHTS, "No color", "Text highlight color") {
                    ops.push(Op::Highlight(h));
                }
                if let Some(col) = color_button(ui, &t, "A", cur.color, &COLORS, "Automatic", "Font color") {
                    ops.push(Op::Color(col));
                }
                if with_paragraph {
                    ui.add_space(4.0);
                    paragraph(ui, t, c, sel, ops);
                }
            });
        });
    });
}

/// Lists, indents and alignment.
fn paragraph(ui: &mut Ui, t: Tokens, c: &Compose, sel: &Range<usize>, ops: &mut Vec<Op>) {
    let para = c.styles.para(rich::lines_of(&c.body, sel.start..sel.start).0);
    for (ic, on, tip, op) in [
        (Icon::ListBullet, para.list == List::Bullet, "Bullets (Ctrl+Shift+L)", Op::Bullets),
        (Icon::ListNumber, para.list == List::Number, "Numbering", Op::Numbers),
        (Icon::IndentLess, false, "Decrease indent (Ctrl+Shift+T)", Op::Outdent),
        (Icon::IndentMore, false, "Increase indent (Ctrl+T)", Op::Indent),
        (Icon::AlignLeft, para.align == Align::Left, "Align left (Ctrl+L)", Op::Align(Align::Left)),
        (Icon::AlignCenter, para.align == Align::Center, "Center (Ctrl+E)", Op::Align(Align::Center)),
        (Icon::AlignRight, para.align == Align::Right, "Align right (Ctrl+R)", Op::Align(Align::Right)),
    ] {
        if fmt_button(ui, &t, Face::Icon(ic), on, tip).clicked() {
            ops.push(op);
        }
    }
}

/// Names: the address book, and the names typed checked against it.
fn names(ui: &mut Ui, t: Tokens, c: &Compose, acts: &mut Vec<Action>) {
    if widgets::big_button(ui, Icon::AddressBook, "Address Book", &t, !c.sending).on_hover_text(tl!("Ctrl+Shift+B")).clicked() {
        acts.push(Action::Dialog(Dialog::select_names(c, "to")));
    }
    if widgets::big_button(ui, Icon::CheckNames, "Check Names", &t, !c.sending)
        .on_hover_text(format!("{} (Ctrl+K)", tl!("Fill in the addresses of the names typed, from your contacts and the people you've written to")))
        .clicked()
    {
        acts.push(Action::Run("compose.checkNames", json!({})));
    }
}

/// Include: a file, a picture, a link, the signature.
fn include(ui: &mut Ui, t: Tokens, ed: &mut Editor, c: &mut Compose, sel: &Range<usize>, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    // With a Nextcloud signed in, a menu: this computer's files or that server's.
    let r = widgets::big_button(ui, Icon::Attach, "Attach File", &t, !c.sending);
    if input.cloud {
        egui::Popup::menu(&r).show(|ui| {
            if ui.button(tl!("Browse This PC…")).clicked() {
                acts.push(Action::AttachFiles);
                ui.close();
            }
            if ui.button(tl!("Browse Nextcloud…")).clicked() {
                acts.push(Action::CloudBrowse);
                ui.close();
            }
        });
    } else if r.clicked() {
        acts.push(Action::AttachFiles);
    }
    // A message, a contact or an appointment, as a file (Outlook's Attach Item).
    let r = widgets::big_button(ui, Icon::NewMail, "Attach Item", &t, !c.sending);
    egui::Popup::menu(&r).show(|ui| {
        use quatrelle_engine::ItemKind;
        for (kind, label) in [(ItemKind::Message, tl!("Message…")), (ItemKind::Contact, tl!("Contact…")), (ItemKind::Event, tl!("Appointment…"))]
        {
            if ui.button(label).clicked() {
                acts.push(Action::AttachItem(kind));
                ui.close();
            }
        }
    });
    if widgets::big_button(ui, Icon::Image, "Pictures", &t, !c.sending && !c.plain).clicked() {
        acts.push(Action::InsertPicture);
    }
    if widgets::big_button(ui, Icon::Link, "Link", &t, !c.sending && !c.plain).on_hover_text(tl!("Ctrl+K")).clicked() {
        ed.link = Some(LinkForm::open(c, sel.clone()));
    }
    // Emoji at the cursor, in colour (Outlook's Insert › Emoji): the picker stays open for the
    // next one, and the text keeps where it was.
    let r = widgets::big_button(ui, Icon::Emoji, "Emoji", &t, !c.sending);
    let mut chosen = None;
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        chosen = emoji::picker(ui, &t, input.recent_emoji, &mut ed.emoji);
    });
    if let Some(e) = chosen {
        apply(ed, c, Op::Insert(e.clone()));
        acts.push(Action::Run("emoji.used", json!({ "emoji": e })));
    }
    // The named signatures: another in place of the message's, none, or the list to edit.
    let r = widgets::big_button(ui, Icon::Signature, "Signature", &t, !c.sending);
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| super::signature::menu(ui, c, input.signatures, input.quote_words, acts));
    // My templates (upstream issue #327): one put in at the cursor, a new one (from the
    // selection), the templates to edit; beside Signature, as the other pieces put in.
    let r = widgets::big_button(ui, Icon::Template, "My templates", &t, !c.sending);
    // Closed by a click outside it or a template chosen (each item closes it), not one on its
    // scroll bar or between its parts (upstream b7019596).
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| super::templates::menu(ui, ed, c, input.templates, sel, acts));
}

/// Tags: high and low importance.
/// Rewrite and its ways: the text written, rewritten by the language model set in Options.
fn rewrite_button(ui: &mut Ui, t: &Tokens, ed: &mut Editor, c: &Compose, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    let r = widgets::big_button(ui, Icon::Drafts, "Rewrite", t, rewrite_on(c, input.written))
        .on_hover_text(tl!("Have the language model set in Options rewrite what you wrote"));
    let r = if input.written { r } else { r.on_disabled_hover_text(tl!("Type your text first")) };
    let selection = rewrite_selection(ed);
    let mut asked = false;
    egui::Popup::menu(&r).show(|ui| asked = rewrite_choices(ui, acts, selection.as_ref()));
    if asked {
        // The menu had the keyboard: the text gets it back, so Ctrl+Z, typing and the
        // right-click menu still work while the answer comes.
        ed.refocus = Some(ed.sel.clone());
    }
}

/// Whether Rewrite can be asked: something `written`, the message not being sent, and no rewrite
/// still out.
pub(crate) fn rewrite_on(c: &Compose, written: bool) -> bool {
    written && !c.sending && c.rewrite.as_ref().is_none_or(|r| r.answer.is_some())
}

/// The part a ribbon Rewrite works on: the editor's selection, unless its text is a block of the
/// original quoted, whose positions are not the written text's (then the whole written text).
pub(crate) fn rewrite_selection(ed: &Editor) -> Option<std::ops::Range<usize>> {
    if ed.in_quote { None } else { Some(ed.sel.clone()) }
}

/// Rewrite's ways, each asking the language model.
pub(crate) fn rewrite_choices(ui: &mut Ui, acts: &mut Vec<Action>, sel: Option<&std::ops::Range<usize>>) -> bool {
    let mut asked = false;
    for (how, label) in [
        ("fix", "Correct spelling and grammar"),
        ("shorter", "Shorter"),
        ("formal", "More formal"),
        ("friendly", "Friendlier"),
        ("english", "In English"),
    ] {
        if ui.button(tl!(label)).clicked() {
            let mut params = json!({ "how": how });
            if let Some(sel) = sel {
                params["from"] = json!(sel.start);
                params["to"] = json!(sel.end);
            }
            acts.push(Action::Run("assistant.rewrite", params));
            asked = true;
            ui.close();
        }
    }
    asked
}

/// Outlook's Tags: Follow Up (the copy in Sent flagged once it's sent), then the importance.
fn tags(ui: &mut Ui, t: Tokens, c: &mut Compose, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    let label = crate::reading::follow_up_label(c, input.clock);
    let r = widgets::big_toggle(ui, Icon::Flag, &label, &t, c.follow_up.is_some()).on_hover_text(crate::reading::follow_up_about());
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| crate::reading::follow_up_menu(ui, &t, c, input.clock, acts));
    if widgets::big_toggle(ui, Icon::Important, "High importance", &t, c.importance > 0).clicked() {
        c.importance = if c.importance > 0 { 0 } else { 1 };
    }
    if widgets::big_toggle(ui, Icon::LowImportance, "Low importance", &t, c.importance < 0).clicked() {
        c.importance = if c.importance < 0 { 0 } else { -1 };
    }
}

/// Options: Bcc, encrypting and signing (S/MIME or OpenPGP), a read receipt, voting buttons,
/// delay delivery, where replies go, the format.
fn options(ui: &mut Ui, t: Tokens, c: &mut Compose, input: &RibbonInput<'_>, groups: &mut Groups, acts: &mut Vec<Action>) {
    if widgets::big_toggle(ui, Icon::Bcc, "Bcc", &t, c.show_cc).on_hover_text(tl!("Hidden from the other recipients")).clicked() {
        c.show_cc = !c.show_cc;
    }
    groups.end(ui, &t, "Show Fields");
    // Outlook's Encrypt group, for an account with a certificate or an OpenPGP key; with both,
    // which of the two.
    if input.has_cert || input.has_pgp {
        let (encrypt_about, sign_about) = match (input.has_cert, input.has_pgp) {
            (true, false) => (
                tl!("Only the recipients can read it: each needs to have sent you a signed message"),
                tl!("Signed with your certificate: the recipients can tell it's from you and unchanged"),
            ),
            (false, _) => (
                tl!("Only the recipients can read it: each needs an OpenPGP key Quatrelle has (it comes with their mail)"),
                tl!("Signed with your OpenPGP key: the recipients can tell it's from you and unchanged"),
            ),
            (true, true) => (
                tl!("Only the recipients can read it: each needs a certificate or an OpenPGP key Quatrelle has"),
                tl!("Signed with your certificate or your OpenPGP key: the recipients can tell it's from you and unchanged"),
            ),
        };
        if widgets::big_toggle(ui, Icon::Lock, "Encrypt", &t, c.encrypt).on_hover_text(encrypt_about).clicked() {
            c.encrypt = !c.encrypt;
            // Chosen: it no longer follows the recipients.
            c.encrypt_auto = false;
        }
        if widgets::big_toggle(ui, Icon::Seal, "Sign", &t, c.sign).on_hover_text(sign_about).clicked() {
            c.sign = !c.sign;
        }
        if input.has_cert && input.has_pgp {
            scheme_choice(ui, t, c, input.scheme_now);
        }
        if input.has_pgp
            && widgets::big_button(ui, Icon::Attach, "Attach my public key", &t, true)
                .on_hover_text(tl!("Your OpenPGP public key goes with the message as a file, for the recipients to import"))
                .clicked()
        {
            acts.push(Action::Run("compose.attachPublicKey", json!({})));
        }
        groups.end(ui, &t, "Encrypt");
    }
    if widgets::big_toggle(ui, Icon::Read, "Read receipt", &t, c.read_receipt)
        .on_hover_text(tl!("Ask the recipients to confirm they've read it (their mail app may not, or may ask them)"))
        .clicked()
    {
        c.read_receipt = !c.read_receipt;
    }
    if widgets::big_toggle(ui, Icon::Delivered, "Delivery receipt", &t, c.options.send.delivery_receipt)
        .on_hover_text(tl!("Ask the recipients' servers to confirm the message arrived"))
        .clicked()
    {
        c.options.send.delivery_receipt = !c.options.send.delivery_receipt;
    }
    // Outlook's Use Voting Buttons (Exchange carries them).
    if input.can_vote {
        let label = if c.voting.is_empty() { tl!("Voting buttons").to_string() } else { c.voting.replace(';', " · ") };
        let r = widgets::big_toggle(ui, Icon::Vote, &label, &t, !c.voting.is_empty()).on_hover_text(tl!("Let the recipients answer with a button"));
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| crate::reading::voting_menu(ui, &t, c));
    }
    groups.end(ui, &t, "Tracking");
    // Outlook's Delay Delivery and Direct Replies To.
    if input.can_delay {
        let label = match c.send_after {
            Some(at) => tf!("Sends {when}", when = crate::i18n::date(&quatrelle_engine::model::dates::full_time(at, input.clock))),
            None => tl!("Delay delivery").to_string(),
        };
        let r = widgets::big_toggle(ui, Icon::DelayDelivery, &label, &t, c.send_after.is_some()).on_hover_text(tl!(
            "Keep it in the Outbox and send it later. If the account's server doesn't keep it until then, Quatrelle has to be running at that time."
        ));
        egui::Popup::menu(&r)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| crate::reading::delay_menu(ui, &t, c, input.clock));
    }
    if widgets::big_toggle(ui, Icon::Reply, "Replies to", &t, c.show_reply_to || !c.reply_to.is_empty())
        .on_hover_text(tl!("Have replies sent to another address"))
        .clicked()
    {
        c.show_reply_to = !c.show_reply_to;
    }
    crate::dialogs::properties_button(ui, &t, c, input.clock, acts);
    groups.end(ui, &t, "More Options");
    format_choice(ui, c);
    groups.last(ui, &t, "Format");
}

/// HTML or plain text, as Outlook's Format group.
fn format_choice(ui: &mut Ui, c: &mut Compose) {
    widgets::stack(ui, |ui| {
        if widgets::ribbon_radio(ui, !c.plain, tl!("HTML")).clicked() {
            c.plain = false;
        }
        if widgets::ribbon_radio(ui, c.plain, tl!("Plain text")).on_hover_text(tl!("Send without formatting")).clicked() {
            c.plain = true;
        }
    });
}

/// The selection onto the clipboard: as text, and with its look as HTML where the app can put
/// both (Outlook and Word then paste it formatted).
pub(super) fn copy_selection(ui: &Ui, c: &Compose, sel: &Range<usize>) {
    let chosen: String = c.body.chars().skip(sel.start).take(sel.end.saturating_sub(sel.start)).collect();
    if !c.plain {
        let (part, styles) = rich::slice(&c.body, &c.styles, sel.clone());
        if crate::write_clipboard_html(&rich::to_html(&part, &styles), &chosen) {
            return;
        }
    }
    ui.ctx().copy_text(chosen);
}

/// The selection onto the clipboard, and out of the text.
pub(super) fn cut(ui: &Ui, ed: &mut Editor, c: &mut Compose, sel: &Range<usize>) {
    copy_selection(ui, c, sel);
    let style = typing_style(&c.body, &c.styles, sel.start);
    replace(ed, c, sel.clone(), "", style);
    ed.refocus = Some(ed.sel.clone());
}

/// The language the spelling is checked in: each dictionary's, or all of them.
pub(crate) fn language_menu(ui: &mut Ui, c: &Compose, acts: &mut Vec<Action>) {
    let current = effective_language(c);
    for code in crate::spellcheck::languages() {
        if ui.radio(current.as_deref() == Some(code.as_str()), language_name(&code)).clicked() {
            acts.push(Action::Run("compose.language", json!({"language": code})));
            ui.close();
        }
    }
    ui.separator();
    if ui.radio(current.is_none(), tl!("All languages")).clicked() {
        acts.push(Action::Run("compose.language", json!({"language": "all"})));
        ui.close();
    }
}

/// The dictionary a message's spelling is checked with: the one chosen for it, else the
/// interface's language when there's a dictionary for it; `None` for all of them.
pub(crate) fn effective_language(c: &Compose) -> Option<String> {
    match c.language.as_str() {
        "all" => None,
        "" => {
            let code = crate::i18n::current().code();
            let lang = code.split('-').next().unwrap_or(code);
            crate::spellcheck::has(lang).then(|| lang.to_string())
        }
        l => Some(l.to_string()),
    }
}

/// A language's name in that language (no translation needed), from its code.
pub(crate) fn language_name(code: &str) -> String {
    match code {
        "fr" => "Français",
        "en" => "English",
        "de" => "Deutsch",
        "es" => "Español",
        "it" => "Italiano",
        "pt" => "Português",
        "nl" => "Nederlands",
        "ru" => "Русский",
        "pl" => "Polski",
        "sv" => "Svenska",
        "da" => "Dansk",
        "nb" | "nn" | "no" => "Norsk",
        "fi" => "Suomi",
        "cs" => "Čeština",
        "sk" => "Slovenčina",
        "sl" => "Slovenščina",
        "hu" => "Magyar",
        "el" => "Ελληνικά",
        "tr" => "Türkçe",
        "uk" => "Українська",
        "bg" => "Български",
        "ro" => "Română",
        "hr" => "Hrvatski",
        "ca" => "Català",
        "gl" => "Galego",
        "eu" => "Euskara",
        "he" => "עברית",
        "ar" => "العربية",
        other => return other.to_uppercase(),
    }
    .to_string()
}

/// A protection's name, as the message window offers it.
pub(crate) fn scheme_name(s: Scheme) -> &'static str {
    match s {
        Scheme::Auto => tl!("Automatic"),
        Scheme::Smime => tl!("S/MIME"),
        Scheme::Pgp => tl!("OpenPGP"),
    }
}

/// With both a certificate and an OpenPGP key: which one signs and encrypts the message
/// (Automatic, as it starts: the one every recipient can receive, or a reply's), and, under
/// Automatic, the one it would take now.
fn scheme_choice(ui: &mut Ui, t: Tokens, c: &mut Compose, now: Option<Scheme>) {
    let r = widgets::big_toggle(ui, Icon::Gear, scheme_name(c.scheme), &t, !c.scheme.is_auto()).on_hover_text(tl!(
        "Sign and encrypt with S/MIME or OpenPGP: Automatic takes the one every recipient can receive, or the one of the message answered"
    ));
    egui::Popup::menu(&r).show(|ui| {
        ui.set_min_width(220.0);
        for s in [Scheme::Auto, Scheme::Smime, Scheme::Pgp] {
            if ui.radio(c.scheme == s, scheme_name(s)).clicked() {
                c.scheme = s;
                ui.close();
            }
        }
        if let Some(now) = now.filter(|_| c.scheme.is_auto()) {
            ui.separator();
            ui.label(RichText::new(tf!("Automatic takes {scheme} for this message", scheme = scheme_name(now))).color(t.dim).small());
        }
    });
}
