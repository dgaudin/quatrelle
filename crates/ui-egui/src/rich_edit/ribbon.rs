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

mod options;
mod text;
pub(crate) use options::scheme_name;
use options::{format_choice, options};
use text::{font, paragraph};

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
    // Too narrow for every group's large buttons (the reading pane, a small window): they're drawn
    // compact, then folded, as the other ribbons', the text's own after the others (worked out from
    // this frame for the next, one fit per message and tab).
    let fit_id = fit_id(c.id, ed.tab);
    let fit = ui.ctx().data(|d| d.get_temp::<widgets::Looks>(fit_id)).unwrap_or_default();
    let gid = widgets::group_fit_id();
    let room_right = ui.max_rect().right();
    ui.ctx().data_mut(|d| d.insert_temp(gid, widgets::GroupFit::as_looks(&fit)));
    let last = match ed.tab {
        ComposeTab::Message | ComposeTab::FormatText => 1,
        _ => 0,
    };
    crate::widgets::floating_scroll_bars(ui);
    egui::ScrollArea::horizontal().id_salt(("compose-ribbon", c.id)).show(ui, |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let _tips = key_tips::row(ui, tips_id(c), key_tips::Level::Buttons);
            tab_groups(ui, &t, ed, c, &sel, input, &mut ops, acts);
        });
    });
    let gfit = ui.ctx().data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<widgets::GroupFit>(gid)));
    let next = gfit.looks(room_right, last);
    if next.groups != fit.groups {
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|d| d.insert_temp(fit_id, next));
    link_dialog(ui, &t, ed, c);
    let changed = !ops.is_empty();
    for op in ops {
        apply(ed, c, op);
    }
    if changed {
        ed.refocus = Some(ed.sel.clone());
    }
}

/// Where the fit of a message's ribbon is kept from one frame to the next, a tab at a time.
pub(crate) fn fit_id(message: u64, tab: ComposeTab) -> egui::Id {
    egui::Id::unique(("compose-ribbon-fit", message, format!("{tab:?}")))
}

/// The chosen tab's groups, each large, compact or folded as it fits.
#[allow(clippy::too_many_arguments)]
fn tab_groups(
    ui: &mut Ui,
    t: &Tokens,
    ed: &mut Editor,
    c: &mut Compose,
    sel: &Range<usize>,
    input: &RibbonInput<'_>,
    ops: &mut Vec<Op>,
    acts: &mut Vec<Action>,
) {
    let tk = *t;
    let mut groups = Groups::new(ui);
    match ed.tab {
        ComposeTab::Message => {
            groups.fold_shaped(ui, t, "Clipboard", Icon::Paste, None, |ui, narrow| clipboard(ui, tk, ed, c, sel, narrow));
            groups.end(ui, t, "Clipboard");
            groups.fold_shaped(ui, t, "Basic Text", Icon::FontGrow, Some(text::ON_THREE_ROWS), |ui, narrow| {
                font(ui, tk, ed, c, sel, ops, true, narrow)
            });
            groups.end(ui, t, "Basic Text");
            groups.fold(ui, t, "Names", Icon::AddressBook, |ui| names(ui, tk, c, acts));
            groups.end(ui, t, "Names");
            groups.fold(ui, t, "Include", Icon::Attach, |ui| include(ui, tk, ed, c, sel, input, acts));
            groups.end(ui, t, "Include");
            groups.fold(ui, t, "Tags", Icon::Flag, |ui| tags(ui, tk, c, input, acts));
            // In a window, Rewrite on the tab it opens on (in the reading pane it's on
            // the bar above, beside Discard).
            if input.assistant && input.in_window {
                groups.end(ui, t, "Tags");
                rewrite_button(ui, t, ed, c, input, acts);
                groups.last(ui, t, "Assistant");
            } else {
                groups.last(ui, t, "Tags");
            }
        }
        ComposeTab::Insert => {
            groups.fold(ui, t, "Include", Icon::Attach, |ui| include(ui, tk, ed, c, sel, input, acts));
            groups.end(ui, t, "Include");
            groups.fold(ui, t, "Text", Icon::Rule, |ui| {
                if widgets::big_button(ui, Icon::Rule, "Horizontal line", t, !c.sending && !c.plain).clicked() {
                    ops.push(Op::Rule);
                }
                // Today's date or the time at the cursor, in one of a few ways (Outlook's
                // Date & Time).
                let r = widgets::big_button(ui, Icon::Calendar, "Date & time", t, !c.sending);
                egui::Popup::menu(&r).show(|ui| {
                    for text in date_choices(input.clock) {
                        if ui.button(text.as_str()).clicked() {
                            ops.push(Op::Insert(text));
                            ui.close();
                        }
                    }
                });
            });
            groups.last(ui, t, "Text");
        }
        ComposeTab::Options => options(ui, tk, c, input, &mut groups, acts),
        ComposeTab::FormatText => {
            groups.fold_shaped(ui, t, "Clipboard", Icon::Paste, None, |ui, narrow| clipboard(ui, tk, ed, c, sel, narrow));
            groups.end(ui, t, "Clipboard");
            groups.fold_shaped(ui, t, "Font", Icon::FontGrow, None, |ui, _| font(ui, tk, ed, c, sel, ops, false, false));
            groups.end(ui, t, "Font");
            groups.fold_shaped(ui, t, "Paragraph", Icon::AlignLeft, None, |ui, _| {
                ui.add_enabled_ui(!c.plain && !c.sending, |ui| {
                    ui.allocate_ui_with_layout(vec2(0.0, widgets::RIBBON_BUTTON_H), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.add_space(20.0);
                        ui.horizontal(|ui| paragraph(ui, tk, c, sel, ops, FMT_H));
                    });
                });
            });
            groups.end(ui, t, "Paragraph");
            groups.fold_shaped(ui, t, "Format", Icon::File, None, |ui, _| format_choice(ui, c));
            groups.end(ui, t, "Format");
            groups.fold_shaped(ui, t, "Editing", Icon::Search, None, |ui, _| editing(ui, tk, c));
            groups.last(ui, t, "Editing");
        }
        ComposeTab::Review => review(ui, t, ed, c, sel, input, &mut groups, acts),
    }
}

/// Review: the spelling and its language, how much is written, and the assistant's Rewrite.
#[allow(clippy::too_many_arguments)]
fn review(
    ui: &mut Ui,
    t: &Tokens,
    ed: &mut Editor,
    c: &mut Compose,
    sel: &Range<usize>,
    input: &RibbonInput<'_>,
    groups: &mut Groups,
    acts: &mut Vec<Action>,
) {
    // The browser has no dictionaries: nothing to check with.
    if !cfg!(target_arch = "wasm32") {
        if widgets::big_button(ui, Icon::SpellCheck, "Spelling", t, !c.sending).on_hover_text(tl!("Check the spelling of the message (F7)")).clicked()
        {
            acts.push(Action::Dialog(Dialog::spelling()));
        }
        // The language the spelling is checked in (Outlook's Review › Language).
        let r = widgets::big_button(ui, Icon::Language, "Language", t, !c.sending).on_hover_text(tl!("The language the spelling is checked in"));
        egui::Popup::menu(&r).show(|ui| language_menu(ui, c, acts));
    }
    // How much is written: the selection's count, or the whole message's.
    if widgets::big_button(ui, Icon::WordCount, "Word count", t, true).clicked() {
        let range = if sel.is_empty() { 0..c.body.chars().count() } else { sel.clone() };
        let text: String = c.body.chars().skip(range.start).take(range.end - range.start).filter(|ch| *ch != rich::PICTURE).collect();
        acts.push(Action::Dialog(Dialog::WordCount(count_words(&text), !sel.is_empty())));
    }
    if input.assistant {
        groups.end(ui, t, "Proofing");
        rewrite_button(ui, t, ed, c, input, acts);
        groups.last(ui, t, "Assistant");
    } else {
        groups.last(ui, t, "Proofing");
    }
}

/// The ribbon's name to its letters (`keys/key_tips.rs`).
fn tips_id(c: &Compose) -> egui::Id {
    egui::Id::unique(("compose-ribbon", c.id))
}

/// The tab strip: the tabs at the left; Save at the right, and in a window Pop in and Discard.
/// Closer together when there isn't room for them as they are, and past that scrolled: the
/// message is never made wider than its pane by them.
fn tabs(ui: &mut Ui, t: Tokens, ed: &mut Editor, c: &Compose, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let at_right = if input.in_window { 84.0 } else { 28.0 };
        let room = (ui.available_width() - at_right).max(60.0);
        let words = |size: f32| -> f32 {
            let width = |on: bool, label: &str| ui.painter().layout_no_wrap(tl!(label).to_string(), tab_font(on, size), t.text).size().x;
            ComposeTab::ALL.iter().map(|(tab, label)| width(ed.tab == *tab, label)).sum()
        };
        let n = ComposeTab::ALL.len() as f32;
        let (pad, gap) = (ui.spacing().button_padding.x, ui.spacing().item_spacing.x);
        // As they are, then closer together, then in smaller letters.
        let closer = |size: f32| (room - words(size)) / n / 2.0 - 0.5;
        let (size, pad, gap) = match () {
            _ if words(13.5) + n * (2.0 * pad + gap) <= room => (13.5, pad, gap),
            _ if closer(13.5) >= 3.0 => (13.5, closer(13.5).min(pad), 0.0),
            _ => (12.0, closer(12.0).min(pad).max(3.0), 0.0),
        };
        let strip = egui::ScrollArea::horizontal().id_salt(("compose-tabs", c.id)).max_width(room);
        strip.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.spacing_mut().button_padding.x = pad;
            ui.spacing_mut().item_spacing.x = gap;
            ui.horizontal(|ui| tab_names(ui, t, ed, c, size));
        });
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

fn tab_font(on: bool, size: f32) -> egui::FontId {
    if on { theme::bold(size) } else { theme::regular(size) }
}

/// The tabs, the one shown underlined.
fn tab_names(ui: &mut Ui, t: Tokens, ed: &mut Editor, c: &Compose, size: f32) {
    let _tips = key_tips::row(ui, tips_id(c), key_tips::Level::Tabs);
    for (tab, label) in ComposeTab::ALL {
        let on = ed.tab == tab;
        let r = ui.add(
            egui::Button::new(RichText::new(tl!(label)).color(if on { t.accent } else { t.dim }).font(tab_font(on, size))).frame_when_inactive(false),
        );
        key_tips::tab(ui, &r, tl!(label));
        if on {
            // The underline glides from the tab left to the one chosen.
            let rect = r.rect;
            let ctx = ui.ctx().clone();
            let left = crate::motion::glide(&ctx, egui::Id::unique(("compose-tab-left", c.id)), rect.left() + 6.0, crate::motion::NORMAL);
            let right = crate::motion::glide(&ctx, egui::Id::unique(("compose-tab-right", c.id)), rect.right() - 6.0, crate::motion::NORMAL);
            ui.painter().line_segment([egui::pos2(left, rect.bottom() + 1.0), egui::pos2(right, rect.bottom() + 1.0)], Stroke::new(2.0, t.accent));
        }
        if r.clicked() {
            ed.tab = tab;
        }
    }
}

/// Clipboard: Paste (and its menu), with Cut and Copy stacked beside it; the three small, one over
/// the other, when the ribbon is `narrow`.
fn clipboard(ui: &mut Ui, t: Tokens, ed: &mut Editor, c: &mut Compose, sel: &Range<usize>, narrow: bool) {
    let some = !sel.is_empty();
    let menu = |ui: &mut Ui, ed: &mut Editor| {
        if ui.button(tl!("Paste")).clicked() {
            ed.paste_here(sel.clone());
            ui.close();
        }
        if ui.button(tl!("Keep text only")).on_hover_text(tl!("Paste without the look it has where it was copied")).clicked() {
            ed.paste_text_only(sel.clone());
            ui.close();
        }
    };
    let (mut cut_now, mut copy_now) = (false, false);
    if narrow {
        widgets::stack(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if widgets::small_button(ui, Icon::Paste, "Paste", &t, !c.sending).on_hover_text("Ctrl+V").clicked() {
                    ed.paste_here(sel.clone());
                }
                egui::Popup::menu(&widgets::small_more(ui, "Paste options", &t)).show(|ui| menu(ui, ed));
            });
            cut_now = widgets::small_button(ui, Icon::Cut, "Cut", &t, some && !c.sending).on_hover_text("Ctrl+X").clicked();
            copy_now = widgets::small_button(ui, Icon::Copy, "Copy", &t, some).on_hover_text("Ctrl+C").clicked();
        });
    } else {
        if widgets::big_button(ui, Icon::Paste, "Paste", &t, !c.sending).on_hover_text("Ctrl+V").clicked() {
            ed.paste_here(sel.clone());
        }
        egui::Popup::menu(&widgets::big_more(ui, "Paste options", &t)).show(|ui| menu(ui, ed));
        widgets::stack(ui, |ui| {
            let r = ui.add_enabled(some && !c.sending, egui::Button::new(tl!("Cut"))).on_hover_text("Ctrl+X");
            key_tips::name(ui, &r, tl!("Cut"));
            cut_now = r.clicked();
            let r = ui.add_enabled(some, egui::Button::new(tl!("Copy"))).on_hover_text("Ctrl+C");
            key_tips::name(ui, &r, tl!("Copy"));
            copy_now = r.clicked();
        });
    }
    if cut_now {
        cut(ui, ed, c, sel);
    }
    if copy_now {
        copy_selection(ui, c, sel);
        ed.refocus = Some(sel.clone());
    }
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
