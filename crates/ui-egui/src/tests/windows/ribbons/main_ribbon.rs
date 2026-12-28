// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the main window's ribbon, module by module: each module's tabs drawn, each with its
//! own buttons; Mail's Home (Ignore, Clean up, Rules, Policy, Search people, the address book),
//! Folder tab acting on the folder open as its right-click menu does, and View (the arrangements'
//! gallery, the headings collapsed, the columns, the preview line); View's Close all items
//! closing what's open apart, a message being written asked about, never lost.

use quatrelle_engine::Module;

use super::*;
use crate::RibbonTab;

pub(in crate::tests) fn size() -> egui::Vec2 {
    egui::vec2(1600.0, 900.0)
}

/// What the window draws once settled: every text.
pub(in crate::tests) fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], size());
    }
    frame_shapes(ctx, a, vec![], size())
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// A click on the ribbon's button named `label`.
pub(in crate::tests) fn click(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, size()).unwrap_or_else(|| panic!("{label} is drawn"));
    click_at(ctx, a, at, 1, size());
}

/// The module searched: the mail by a search, the others by words in their own box.
fn search(a: &mut MailApp, module: Module, on: bool) {
    match module {
        Module::Mail if on => a.run("search.run", json!({"query": "storyboard"})),
        Module::Mail => a.run("search.clear", json!({})),
        Module::Calendar => a.ui.cal_search.query = if on { "review".into() } else { String::new() },
        Module::People => a.ui.people_query = if on { "zoe".into() } else { String::new() },
        Module::Tasks => a.ui.tasks.query = if on { "plan".into() } else { String::new() },
        Module::Notes | Module::Conversations | Module::Talk | Module::Webex => {}
    }
}

/// Every module's ribbon tabs, for the tour (Search aside: the tour searches on its own), then
/// Mail's Home.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let module = a.session.module;
    for m in [Module::Mail, Module::Calendar, Module::People, Module::Tasks, Module::Notes] {
        a.session.module = m;
        for (tab, _) in crate::app::tabs_of(m).iter().filter(|(t, _)| *t != RibbonTab::Search) {
            a.ui.tab = *tab;
            frame(ctx, a, vec![]);
        }
    }
    a.session.module = module;
    a.ui.tab = RibbonTab::Home;
    super::people_ribbon::tour(a, ctx);
    super::tasks_ribbon::tour(a, ctx);
    super::sharing_ribbon::tour(a, ctx);
    super::sharing_by_person::tour(a, ctx);
    super::views_ribbon::tour(a, ctx);
}

/// Every module draws each of its tabs, each with buttons of its own: Home, Send / Receive,
/// Folder (not in Notes or Conversations), View, and Search while searching, which goes with the
/// search.
#[test]
fn every_module_draws_each_of_its_tabs() {
    let (mut a, dir) = app("ribbon-tabs");
    let ctx = egui::Context::default();
    use RibbonTab as T;
    let modules: [(Module, &[(RibbonTab, &str)]); 6] = [
        (
            Module::Mail,
            &[
                (T::Home, "New mail"),
                (T::SendReceive, "Send all"),
                (T::Folder, "Mark all as read"),
                // Its first group: those on the right fold at 1600 points in English.
                (T::View, "Change view"),
                (T::Search, "Has Attachments"),
            ],
        ),
        (
            Module::Calendar,
            &[
                (T::Home, "Today"),
                (T::SendReceive, "Send all"),
                (T::Folder, "New calendar"),
                (T::View, "Reminders window"),
                (T::Search, "Close Search"),
            ],
        ),
        (
            Module::People,
            &[
                (T::Home, "New contact"),
                (T::SendReceive, "Send all"),
                (T::Folder, "Address book"),
                (T::View, "Folder pane"),
                (T::Search, "Close Search"),
            ],
        ),
        (
            Module::Tasks,
            &[
                (T::Home, "New task"),
                (T::SendReceive, "Send all"),
                (T::Folder, "Task list"),
                (T::View, "Close all items"),
                (T::Search, "Close Search"),
            ],
        ),
        (Module::Notes, &[(T::Home, "New note"), (T::SendReceive, "Send all"), (T::View, "Reminders window")]),
        (Module::Conversations, &[(T::Home, ""), (T::SendReceive, "Send all"), (T::View, "Folder pane")]),
    ];
    for (module, marks) in modules {
        a.session.module = module;
        let tabs: Vec<RibbonTab> = crate::app::tabs_of(module).iter().map(|(t, _)| *t).collect();
        assert_eq!(tabs, marks.iter().map(|(t, _)| *t).collect::<Vec<_>>(), "{module:?}'s tabs");
        for &(tab, mark) in marks {
            search(&mut a, module, tab == T::Search);
            a.ui.tab = tab;
            let drawn = texts(&ctx, &mut a);
            assert_eq!(a.ui.tab, tab, "{module:?}: {tab:?} stays chosen");
            assert!(crate::RibbonGroups::of(&a.ui, module, tab).is_some(), "{module:?}: {tab:?} is drawn");
            assert!(mark.is_empty() || drawn.iter().any(|t| t == mark), "{module:?}: {tab:?} shows {mark}: {drawn:?}");
            let has_folder = drawn.iter().any(|t| t == "Folder");
            assert_eq!(has_folder, tabs.contains(&T::Folder), "{module:?}: the Folder tab, where it has one");
        }
        // The search gone, its tab goes too.
        if tabs.contains(&T::Search) {
            search(&mut a, module, false);
            texts(&ctx, &mut a);
            assert_eq!(a.ui.tab, T::Home, "{module:?}: back to Home once the search is gone");
        }
    }
    // A tab the module hasn't (Folder, in Notes): Home instead.
    a.session.module = Module::Notes;
    a.ui.tab = T::Folder;
    let drawn = texts(&ctx, &mut a);
    assert_eq!(a.ui.tab, T::Home);
    assert!(drawn.iter().any(|t| t == "New note"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The Calendar's View tab is its own (Arrangement, Color, Layout, Window), no longer Home's
/// buttons drawn again.
#[test]
fn the_calendars_view_tab_no_longer_shows_home() {
    let (mut a, dir) = app("ribbon-main-calendar-view");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.tab = RibbonTab::Home;
    let home = texts(&ctx, &mut a);
    assert!(home.iter().any(|t| t == "New event") && home.iter().any(|t| t == "Work week"), "{home:?}");
    a.ui.tab = RibbonTab::View;
    let view = texts(&ctx, &mut a);
    for gone in ["New event", "Go to", "Next 7 days", "Email calendar"] {
        assert!(!view.iter().any(|t| t == gone), "{gone} isn't on View: {view:?}");
    }
    for shown in ["Arrangement", "Work week", "Time scale", "Layout", "Window", "Folder pane", "Reminders window", "Close all items"] {
        assert!(view.iter().any(|t| t == shown), "{shown} is on View: {view:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Mail's Folder tab acts on the folder open with its right-click menu's commands and dialogs:
/// a folder of the user's own renamed, moved, deleted, put in Favorites, its properties; the
/// Inbox all marked read, deleted all (asked first), its rules run; New folder in the folder
/// open; and the Inbox is never renamed.
#[test]
fn mail_folder_tab_buttons_run_their_commands() {
    let (mut a, dir) = app("ribbon-folder-tab");
    let ctx = egui::Context::default();
    a.run("folder.open", json!({"account": "sample", "folder": "Projects"}));
    a.ui.tab = RibbonTab::Folder;
    let dialog = |a: &mut MailApp| a.ui.dialog.take();
    click(&ctx, &mut a, "Rename folder");
    assert!(matches!(dialog(&mut a), Some(Dialog::FolderName { rename: Some(p), .. }) if p == "Projects"));
    click(&ctx, &mut a, "Move folder");
    assert!(matches!(dialog(&mut a), Some(Dialog::MoveFolder { folder, .. }) if folder == "Projects"));
    click(&ctx, &mut a, "Delete folder");
    assert!(matches!(dialog(&mut a), Some(Dialog::DeleteFolder { folder, .. }) if folder == "Projects"));
    click(&ctx, &mut a, "New folder");
    assert!(matches!(dialog(&mut a), Some(Dialog::FolderName { parent: Some(p), rename: None, .. }) if p == "Projects"), "inside the folder open");
    click(&ctx, &mut a, "New Search Folder");
    assert!(matches!(dialog(&mut a), Some(Dialog::SearchFolder(_))));
    click(&ctx, &mut a, "Folder properties");
    assert!(matches!(dialog(&mut a), Some(Dialog::FolderProperties { .. })));
    let favorite = |a: &MailApp| a.session.favorites().iter().any(|r| r.folder == "Projects");
    assert!(!favorite(&a));
    click(&ctx, &mut a, "Show in Favorites");
    assert!(favorite(&a), "in Favorites");
    click(&ctx, &mut a, "Remove from Favorites");
    assert!(!favorite(&a), "out again");
    // The Inbox: fixed, so not renamed; its mail marked read, deleted all once asked.
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    click(&ctx, &mut a, "Rename folder");
    assert!(a.ui.dialog.is_none(), "the Inbox isn't renamed");
    assert!(a.session.list.iter().any(|m| !m.flags.seen), "the sample's Inbox has unread mail");
    click(&ctx, &mut a, "Mark all as read");
    assert!(a.session.list.iter().all(|m| m.flags.seen), "all read");
    click(&ctx, &mut a, "Delete all");
    assert!(matches!(dialog(&mut a), Some(Dialog::ConfirmEmpty { folder, for_good: false, .. }) if folder == "INBOX"), "asked first");
    assert!(!a.session.list.is_empty(), "nothing deleted yet");
    // Run rules: greyed with none on; then from its menu, over the Inbox's mail.
    click(&ctx, &mut a, "Run rules");
    assert!(settled_text_at(&ctx, &mut a, "Run all", size()).is_none(), "no rule on, no menu");
    let rule = json!({"name": "Flag the studio", "conditions": [{"if": "from", "value": "studio.example"}], "actions": [{"do": "flag"}]});
    a.run("rules.add", json!({"rule": rule}));
    click(&ctx, &mut a, "Run rules");
    click(&ctx, &mut a, "Run all");
    assert!(a.session.notices.iter().any(|n| n.text.starts_with("Rules ran on the mail there now")), "ran on the Inbox's mail");
    let errors = a.session.notices.iter().filter(|n| n.error).count();
    click(&ctx, &mut a, "Clean up folder");
    assert_eq!(a.session.notices.iter().filter(|n| n.error).count(), errors, "cleaned up without an error");
    let _ = std::fs::remove_dir_all(dir);
}

/// Close all items closes every message's window and every source's window, from the View tab.
#[test]
fn close_all_items_closes_the_windows_of_messages_and_sources() {
    let (mut a, dir) = app("ribbon-close-all");
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], size());
    let k = a.session.list[0].key.clone();
    a.run("message.popOut", json!({"key": k.to_id()}));
    a.act(crate::Action::Run("message.source", json!({"key": k.to_id()})));
    assert_eq!((a.session.windows.len(), a.session.sources.len()), (1, 1));
    let closing = crate::app::close_all_items(&a.session, true);
    assert_eq!(closing.len(), 2, "a window and a source");
    for act in closing {
        a.act(act);
    }
    assert!(a.session.windows.is_empty() && a.session.sources.is_empty(), "both closed");
    // From the ribbon: greyed with nothing open, then it closes what's open.
    a.ui.tab = RibbonTab::View;
    a.run("message.popOut", json!({"key": k.to_id()}));
    // In a window wide enough for all of Mail's View (at 1600 points its Window group folds).
    let wide = egui::vec2(2200.0, 900.0);
    let at = settled_text_at(&ctx, &mut a, "Close all items", wide).expect("Close all items is drawn");
    click_at(&ctx, &mut a, at, 1, wide);
    assert!(a.session.windows.is_empty(), "closed from the ribbon");
    let _ = std::fs::remove_dir_all(dir);
}

/// With messages written in windows of their own and another in the reading pane, Close all
/// items closes the blank one, asks about the written one in its window only (once, not in the
/// main window too, where an answer was done to the message in the reading pane), and leaves the
/// reading pane's message as it was: nothing written is dropped without a word.
#[test]
fn close_all_items_asks_about_a_message_written_and_drops_nothing() {
    let (mut a, dir) = app("ribbon-close-all-drafts");
    a.session.prefs.new_mail_window = true;
    a.session.prefs.reply_window = false;
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    frame_sized(&ctx, &mut a, vec![], size());
    // One written in its window, then one left blank in another (a blank one goes when another
    // starts, so the written one is gone back to first, as a click in its window does).
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"subject": "Keep me", "body": "Written in its window."}));
    frame_sized(&ctx, &mut a, vec![], size());
    let written = a.session.compose.as_ref().map(|c| c.id).expect("a new message");
    a.run("mail.new", json!({}));
    frame_sized(&ctx, &mut a, vec![], size());
    let blank = a.session.compose.as_ref().map(|c| c.id).expect("another");
    assert!(a.use_compose(written));
    let k = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": k.to_id()}));
    a.run("mail.reply", json!({}));
    a.run("compose.update", json!({"body": "Written in the reading pane."}));
    frame_sized(&ctx, &mut a, vec![], size());
    let inline = a.session.compose.as_ref().filter(|c| !c.window).map(|c| c.id).expect("a reply in the reading pane");
    assert!(a.session.all_composes().filter(|c| c.window).count() == 2, "two in windows of their own");
    for act in crate::app::close_all_items(&a.session, false) {
        a.act(act);
    }
    let open: Vec<u64> = a.session.all_composes().map(|c| c.id).collect();
    assert!(!open.contains(&blank), "the blank one closed");
    assert!(open.contains(&written) && open.contains(&inline), "the written ones kept: {open:?}");
    assert!(matches!(a.ui.dialog, Some(Dialog::SaveChanges)) && a.ui.dialog_for == Some(written), "asked about the written one");
    let asked = |shapes: &[egui::Shape]| {
        shapes.iter().filter(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "Want to save your changes?")).count()
    };
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], size());
    }
    assert_eq!(asked(&frame_shapes(&ctx, &mut a, vec![], size())), 1, "asked once, in its own window");
    // No: that one closes unsaved, as its window's No does; the reply is untouched.
    let no = settled_text_at(&ctx, &mut a, "No", size()).expect("the question's No");
    click_at(&ctx, &mut a, no, 1, size());
    let open: Vec<u64> = a.session.all_composes().map(|c| c.id).collect();
    assert_eq!(open, vec![inline], "only the reply is left");
    assert_eq!(a.session.all_composes().next().map(|c| c.body.contains("Written in the reading pane.")), Some(true), "with its text");
    // A question asked from the main window afterwards is the reply's there, whatever came before.
    a.ui.dialog_for = Some(written);
    a.act(crate::Action::Dialog(Dialog::EmptySubject));
    assert_eq!(a.ui.dialog_for, Some(inline));
    let _ = std::fs::remove_dir_all(dir);
}

/// Mail's Home: Ignore and Clean up, small beside Delete, run their commands; Rules makes a rule
/// from the sender or opens them all; Policy isn't there without Exchange; the address book opens
/// on its own.
#[test]
fn mail_home_tab_buttons_run_their_commands() {
    let (mut a, dir) = app("ribbon-home-tab");
    let ctx = egui::Context::default();
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    let k = a.session.list[0].key.clone();
    a.run("list.open", json!({"key": k.to_id()}));
    a.ui.tab = RibbonTab::Home;
    let drawn = texts(&ctx, &mut a);
    for shown in ["Ignore", "Clean up", "Rules", "Address book", "Filter", "Search people"] {
        assert!(drawn.iter().any(|t| t == shown), "{shown} is on Home: {drawn:?}");
    }
    assert!(!drawn.iter().any(|t| t == "Policy"), "no Exchange in the sample, no policy to set");
    click(&ctx, &mut a, "Rules");
    click(&ctx, &mut a, "Create rule…");
    assert!(matches!(a.ui.dialog.take(), Some(Dialog::EditRule(_))), "a rule from the sender");
    click(&ctx, &mut a, "Rules");
    click(&ctx, &mut a, "Manage rules");
    assert!(matches!(a.ui.dialog.take(), Some(Dialog::Rules)));
    click(&ctx, &mut a, "Address book");
    assert!(matches!(a.ui.dialog.take(), Some(Dialog::AddressBook(_))));
    // Clean up: its menu, the conversation's done without an error.
    click(&ctx, &mut a, "Clean up");
    let errors = a.session.notices.iter().filter(|n| n.error).count();
    click(&ctx, &mut a, "Clean up conversation");
    assert_eq!(a.session.notices.iter().filter(|n| n.error).count(), errors);
    // Ignore: the conversation is ignored (its mail goes to Deleted Items).
    let m = a.session.summary(&k).cloned().expect("still in the Inbox");
    assert!(!a.session.is_ignored(&m));
    click(&ctx, &mut a, "Ignore");
    assert!(a.session.is_ignored(&m), "ignored from the small button");
    let _ = std::fs::remove_dir_all(dir);
}

/// Search people: the contacts matching what's typed are listed under the box, and one clicked
/// opens their card in People.
#[test]
fn search_people_opens_the_contacts_card() {
    let (mut a, dir) = app("ribbon-search-people");
    let ctx = egui::Context::default();
    a.ui.tab = RibbonTab::Home;
    let uid = a.session.people("zoe").first().map(|p| p.card.uid.clone()).expect("the sample's Zoe");
    a.ui.contact_search = "zoe".into();
    click(&ctx, &mut a, "zoe");
    click(&ctx, &mut a, "Zoe Park <zoe@studio.example>");
    assert_eq!(a.session.module, Module::People);
    assert!(a.ui.person.is_some() && a.ui.person == a.session.contact_ref(&uid), "their card");
    assert!(a.ui.contact_search.is_empty(), "the box emptied");
    let _ = std::fs::remove_dir_all(dir);
}

/// The address book on its own: the person picked written to, or their contact opened in People.
#[test]
fn the_address_book_writes_to_or_opens_the_one_picked() {
    let (mut a, dir) = app("ribbon-address-book");
    let ctx = egui::Context::default();
    let open = |a: &mut MailApp| {
        let mut f = crate::dialogs::AddressSearch::new();
        f.query = "zoe".into();
        a.ui.dialog = Some(Dialog::AddressBook(Box::new(f)));
    };
    open(&mut a);
    texts(&ctx, &mut a);
    let Some(Dialog::AddressBook(f)) = a.ui.dialog.as_mut() else { panic!("the address book") };
    let at = f.list.iter().position(|p| p.email == "zoe@studio.example").expect("Zoe found");
    f.selected = Some(at);
    click(&ctx, &mut a, "Open contact");
    assert!(a.ui.dialog.is_none(), "closed");
    assert_eq!(a.session.module, Module::People);
    assert!(a.ui.person.is_some(), "her card");
    a.session.module = Module::Mail;
    open(&mut a);
    texts(&ctx, &mut a);
    if let Some(Dialog::AddressBook(f)) = a.ui.dialog.as_mut() {
        f.selected = f.list.iter().position(|p| p.email == "zoe@studio.example");
    }
    click(&ctx, &mut a, "New message");
    assert!(a.session.all_composes().any(|c| c.to.contains("zoe@studio.example")), "a message to her");
    let _ = std::fs::remove_dir_all(dir);
}

/// Mail's View: the gallery arranges the list each way, the order reverses, a heading collapses
/// from the list or every one from Expand/Collapse, the preview line and the conversation's
/// setting switch, and the table's columns are left out from Add columns.
#[test]
fn mail_view_tab_arranges_collapses_and_switches() {
    let (mut a, dir) = app("ribbon-view-tab");
    let ctx = egui::Context::default();
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.ui.tab = RibbonTab::View;
    use quatrelle_engine::Arrange;
    for (label, arrange) in [("Importance", Arrange::Importance), ("Type", Arrange::Type), ("Account", Arrange::Account)] {
        click(&ctx, &mut a, label);
        assert_eq!(a.session.prefs.arrange, arrange, "{label}");
    }
    click(&ctx, &mut a, "Importance");
    // A heading of the list, clicked: its mail hidden; Expand/Collapse shows every one again.
    click(&ctx, &mut a, "Normal importance");
    assert!(a.session.heading_collapsed("Normal importance"), "collapsed from the list");
    click(&ctx, &mut a, "Expand/Collapse");
    click(&ctx, &mut a, "Expand every group");
    assert!(!a.session.any_heading_collapsed());
    click(&ctx, &mut a, "Expand/Collapse");
    click(&ctx, &mut a, "Collapse every group");
    assert!(a.session.heading_collapsed("Normal importance"));
    let reverse = a.session.prefs.reverse_sort;
    click(&ctx, &mut a, "Reverse sort");
    assert_eq!(a.session.prefs.reverse_sort, !reverse);
    let preview = a.session.prefs.show_preview;
    click(&ctx, &mut a, "Message preview");
    assert_eq!(a.session.prefs.show_preview, !preview);
    click(&ctx, &mut a, "Conversation settings");
    click(&ctx, &mut a, "Always list a conversation's messages");
    assert!(a.session.prefs.expand_conversation);
    // Add columns: for the list as a table.
    a.run("view.listLayout", json!({"value": "table"}));
    click(&ctx, &mut a, "Add columns");
    click(&ctx, &mut a, "Message icon");
    assert!(a.session.prefs.hidden_columns.contains("icon"), "the icon column left out");
    let _ = std::fs::remove_dir_all(dir);
}

/// View › Conversation settings › Always list a conversation's messages: the list above a
/// message of a conversation starts unfolded, where it starts folded otherwise.
#[test]
fn a_conversations_list_starts_unfolded_when_set_to() {
    let (mut a, dir) = app("ribbon-conversation-list");
    let ctx = egui::Context::default();
    a.run("folder.open", json!({"account": "sample", "folder": "INBOX"}));
    a.run("view.conversations", json!({"on": true}));
    let k = a
        .session
        .threads
        .iter()
        .find(|t| t.messages.len() > 1)
        .and_then(|t| t.messages.first())
        .and_then(|&i| a.session.list.get(i))
        .map(|m| m.key.clone())
        .expect("a conversation in the sample");
    a.run("list.open", json!({"key": k.to_id()}));
    let heading = |drawn: &[String]| drawn.iter().any(|t| t.ends_with("in this conversation"));
    let folded = texts(&ctx, &mut a);
    assert!(heading(&folded), "{folded:?}");
    a.run("view.expandConversation", json!({"on": true}));
    let unfolded = texts(&ctx, &mut a);
    // A sender, a preview and a time for each message.
    assert!(heading(&unfolded) && unfolded.len() >= folded.len() + 6, "{folded:?} then {unfolded:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Mail's Home fits 1100 points (and 1320) in English and in French, nothing taken off it: its
/// last groups drawn compact, then, where that isn't enough (the French names are longer),
/// folded from the right into one button each; steady from one frame to the next.
#[test]
fn mail_home_fits_1100_points_in_english_and_in_french() {
    for lang in ["en", "fr"] {
        let (mut a, dir) = app(&format!("ribbon-fit-{lang}"));
        let ctx = egui::Context::default();
        a.ui.language = lang.into();
        a.ui.tab = RibbonTab::Home;
        for width in [1320.0, 1100.0] {
            for _ in 0..4 {
                frame_sized(&ctx, &mut a, vec![], egui::vec2(width, 800.0));
            }
            let f = crate::RibbonGroups::of(&a.ui, Module::Mail, RibbonTab::Home).cloned().unwrap_or_default();
            assert!(f.overflow <= 0.5, "{lang} at {width} px: {} px past the window ({f:?})", f.overflow);
            assert!(f.compact_from >= 1 && f.folded_from >= 1, "New mail stays as it is");
            frame_sized(&ctx, &mut a, vec![], egui::vec2(width, 800.0));
            assert!(
                crate::RibbonGroups::of(&a.ui, Module::Mail, RibbonTab::Home).is_some_and(|g| g.draws_as(&f, f.columns.len())),
                "{lang} at {width} px: steady"
            );
        }
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A group folded (a window too narrow even for its small buttons) is one button named as the
/// group; its menu holds the group's buttons, a menu of one of them opens over it (Filter's), and
/// what's picked there is done; room again, the group is back as it was.
#[test]
fn a_folded_group_holds_its_buttons_in_its_menu() {
    let (mut a, dir) = app("ribbon-folded");
    let ctx = egui::Context::default();
    a.ui.tab = RibbonTab::Home;
    let narrow = egui::vec2(1000.0, 800.0);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], narrow);
    }
    let f = crate::RibbonGroups::of(&a.ui, Module::Mail, RibbonTab::Home).cloned().unwrap_or_default();
    assert!(f.folded_from < f.columns.len() && f.overflow <= 0.5, "Find folded: {f:?}");
    assert!(settled_text_at(&ctx, &mut a, "Translate", narrow).is_none(), "in the folded group's menu, not on the ribbon");
    let find = settled_text_at(&ctx, &mut a, "Find", narrow).expect("Find's button");
    click_at(&ctx, &mut a, find, 1, narrow);
    assert!(settled_text_at(&ctx, &mut a, "Translate", narrow).is_some(), "the group's buttons in its menu");
    let filter = settled_text_at(&ctx, &mut a, "Filter", narrow).expect("Filter in it");
    click_at(&ctx, &mut a, filter, 1, narrow);
    let unread = settled_text_at(&ctx, &mut a, "Unread", narrow).expect("Filter's own menu");
    click_at(&ctx, &mut a, unread, 1, narrow);
    assert_eq!(a.session.filter, quatrelle_engine::ListFilter::Unread);
    assert!(settled_text_at(&ctx, &mut a, "Translate", narrow).is_none(), "closed once done");
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], size());
    }
    assert!(settled_text_at(&ctx, &mut a, "Translate", size()).is_some(), "room again: Find as it was");
    let _ = std::fs::remove_dir_all(dir);
}
