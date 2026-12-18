// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Modal dialogs: add an account, sign in again, move to a folder, confirmations, settings.

use egui::{Margin, Rect, RichText, Sense, Ui, vec2};
use quatrelle_engine::Compose;
use quatrelle_engine::Session;
use quatrelle_engine::mime::OpenRisk;
use quatrelle_engine::model::organize::{Condition, Rule, RuleAction};
use quatrelle_engine::model::{AccountConfig, Folder, FolderRole, Security};
use serde_json::json;

use crate::theme::{self, Tokens};
use crate::{Action, Icon, widgets};

mod accounts;
mod calendars;
mod closing;
mod folder_sizes;
mod folders;
mod keys;
pub(crate) use keys::{enter, lines};
mod mailbox;
mod moving;
mod names;
mod organize;
mod other;
pub(crate) mod people_field;
mod pgp;
mod recovering;
pub use recovering::RecoverForm;
pub(crate) use recovering::{link as recover_link, open as open_recovery, recover_blocked};
pub(crate) mod pim_dialogs;
mod writing;

pub use accounts::*;
pub(crate) use calendars::CalendarGroupForm;
#[cfg(test)]
pub(crate) use calendars::{CalendarAsk, GroupAsk};
pub use calendars::{CalendarForm, CalendarsForm, CopyCalendarForm, OpenWhat, SendCalendarForm};
pub use folder_sizes::SizeSort;
pub(crate) use folders::open_permissions;
pub use mailbox::*;
pub use moving::MoveForm;
pub use names::{AddressSearch, NamesForm};
pub use organize::*;
pub use other::{FileHolds, PrintForm};
pub use writing::*;

#[derive(Clone, Debug)]
pub enum Dialog {
    AddAccount(Box<AccountForm>),
    /// Outlook's Select Names: the address book, to add people to To, Cc and Bcc.
    SelectNames(Box<NamesForm>),
    /// The address book on its own (Home › Address book): someone found, written to, or their
    /// contact shown.
    AddressBook(Box<AddressSearch>),
    /// Outlook's Attach Item: a message, a contact or an appointment, to go along as a file.
    AttachItem(Box<ItemForm>),
    /// Closing a message window with something written in it.
    SaveChanges,
    Password {
        account: String,
        email: String,
        password: quatrelle_engine::model::Secret,
    },
    /// Nextcloud's other way of signing in: a user name and a password, never kept once sent.
    NextcloudPassword(Box<NextcloudSignIn>),
    /// A server proposed another domain (Autodiscover, a calendar's discovery, JMAP's session):
    /// the account's password or sign-in goes there only if the user allows it.
    TrustDomain {
        account: String,
        site: String,
    },
    /// The data file of an import has changed since it began: bring in what is new?
    ImportChanged {
        account: String,
    },
    ConfirmDelete {
        count: usize,
        /// All of them on Exchange (EWS or Microsoft 365), whose server keeps them a while among
        /// its recoverable items: the question says so, not "this can't be undone".
        exchange: bool,
        /// These messages (their keys), not the selection: those another mailbox's server
        /// wouldn't put in that mailbox's Deleted Items, asked about once they were back
        /// ([`Session::take_refused_delete`], `mail.deleteRefused`); the question says why.
        keys: Vec<String>,
    },
    /// Closing Quatrelle with messages being written (how many): save them as drafts?
    SaveOnClose(usize),
    /// Closing would lose what online-only accounts hold in memory only (issue #4), or messages
    /// still on their way to the server (`sending`).
    LostOnClose {
        unsent: usize,
        changes: usize,
        sending: usize,
    },
    /// Closing with an update about to be installed, or still downloading: what becomes of it.
    UpdateOnClose(crate::UpdateState),
    /// Delete pressed on an appointment of a series (its uid, the occurrence's start, its
    /// subject): this occurrence, or the series?
    DeleteOccurrence {
        uid: String,
        occurrence: i64,
        name: String,
    },
    /// Confirmation before `contact.delete`, which can't be undone.
    ConfirmDeleteContact {
        uid: String,
        name: String,
    },
    /// Confirmation before `rules.server.delete`, which can't be undone: the rule named. `back`:
    /// asked from the Rules dialog, which comes back after. `replace_copy`: Outlook keeps its own
    /// copy of the account's rules, replaced first, which is said too (one question, issue #214).
    ConfirmDeleteServerRule {
        account: String,
        id: String,
        name: String,
        back: bool,
        replace_copy: bool,
    },
    /// Confirmation before `task.delete` (Tasks › Delete, Remove from List on a task).
    ConfirmDeleteTask {
        uid: String,
        subject: String,
    },
    /// A link to a network share on a server not trusted yet: opened once the user says so
    /// (`link`: `file://server/share/…`; `path`: as Windows writes it), and from then on
    /// without asking when `always` is ticked.
    OpenShare {
        link: String,
        server: String,
        path: String,
        always: bool,
    },
    /// Opening an attachment that a browser would run scripts from, or a document whose macros
    /// would run: asked first, then opened (`Action::OpenAttachmentNow`).
    RiskyAttachment {
        /// The message it belongs to (the one its window shows, when it was asked from there).
        key: quatrelle_engine::model::MessageKey,
        index: usize,
        name: String,
        risk: OpenRisk,
    },
    /// The same for a file of the message being written (`compose`: its number; a forward's
    /// files come from their sender), then opened (`Action::OpenComposeAttachmentNow`).
    RiskyComposeAttachment {
        compose: u64,
        index: usize,
        name: String,
        risk: OpenRisk,
    },
    /// The same for one of an appointment's or a contact's files (an invitation's, say), then
    /// opened (`Action::OpenItemFileNow`).
    RiskyItemFile {
        item: crate::pim_dialogs::ItemFile,
        risk: OpenRisk,
    },
    /// A calendar or contacts file opened with Quatrelle: what it holds and where it would go,
    /// added once the user says so.
    AddFromFile(Box<FileHolds>),
    MoveTo {
        filter: String,
        /// The folder picked (its account and path), which Move moves the mail to.
        chosen: Option<(String, String)>,
    },
    EmptySubject,
    /// Talk: a conversation made for a customer, its link then written in a new mail.
    TalkNew {
        name: String,
        error: Option<String>,
    },
    /// Talk: a status message set, its time to clear and the ready-made ones to pick from.
    TalkStatus(crate::panes::talk::status::StatusBox),
    /// Ctrl+Enter pressed in a message: send it? `remember`: "Don't ask again".
    CtrlEnter {
        remember: bool,
    },
    /// What `compose.send` held the message for (a lookalike recipient, many people seeing each
    /// other's addresses).
    SendCheck(Vec<quatrelle_engine::SendCheck>),
    /// The message says something is attached, and nothing is: its own question (Attach a file,
    /// Send, Cancel), not the security check's, so that "Send anyway" isn't clicked for nothing
    /// at every message.
    NoAttachment,
    RemoveAccount {
        account: String,
        email: String,
    },
    /// Microsoft signed the account in but won't open its mailbox over IMAP, or won't take its
    /// mail to send over SMTP: why, and the way out.
    MailboxClosed {
        account: String,
        email: String,
        error: String,
        /// It's sending that's closed: the organisation turned off sending over SMTP (issue
        /// #403), not IMAP.
        sending: bool,
    },
    Signature(Box<SignatureForm>),
    /// An account's name, user name and servers.
    EditAccount(Box<EditForm>),
    /// An account's automatic replies.
    Vacation(Box<VacationForm>),
    /// Empty Deleted Items or Junk for good (`for_good`), or Delete All in another folder:
    /// everything to Deleted Items.
    ConfirmEmpty {
        account: String,
        folder: String,
        name: String,
        for_good: bool,
        /// The account is Exchange (EWS or Microsoft 365), whose server keeps what is emptied
        /// a while among its recoverable items: the question says so, not "this can't be undone".
        exchange: bool,
    },
    /// Open another mailbox in an Exchange account: a shared one, or someone's who made this
    /// account a delegate (Outlook's Open Other Mailbox).
    OpenSharedMailbox {
        account: String,
        email: String,
        calendar: bool,
        error: Option<String>,
    },
    /// Open other people's calendars, from the address book or typed (Outlook's Open Calendar);
    /// or their contacts or tasks (Open Shared Contacts, Open Shared Tasks).
    OpenSharedCalendar(Box<CalendarsForm>),
    /// A folder's permissions on its Exchange server (Folder › Permissions).
    Permissions(Box<folders::PermissionsForm>),
    /// A calendar or contacts shared with someone (Home › Share).
    Share(Box<folders::ShareForm>),
    /// A calendar made, renamed or deleted, from its menu in the side pane.
    CalendarChange(Box<CalendarForm>),
    /// A calendar group made, renamed, deleted or made of the calendars shown.
    CalendarGroupChange(Box<CalendarGroupForm>),
    /// Home › Email calendar: a calendar's days in a file on a new message.
    SendCalendar(Box<SendCalendarForm>),
    /// Folder › Copy calendar: a calendar's appointments into another of the user's own.
    CopyCalendar(Box<CopyCalendarForm>),
    /// Folder › Calendar properties: what Quatrelle knows of a calendar.
    CalendarProperties {
        account: String,
        calendar: String,
    },
    /// People › Folder: an address book made, renamed or deleted.
    BookChange(Box<pim_dialogs::BookForm>),
    /// People › Folder › Address book properties.
    BookProperties {
        account: String,
        book: String,
    },
    /// Tasks › Folder: a task list made, renamed or deleted.
    TaskListChange(Box<pim_dialogs::TaskListForm>),
    /// Subscribe to a calendar by its link (Outlook's Add Calendar › From Internet, issue #7).
    SubscribeCalendar {
        url: String,
        name: String,
        /// A Gmail account whose calendar is shown by its secret address (upstream #420).
        google: Option<String>,
        error: Option<String>,
    },
    /// The calendar of an Outlook.com or Microsoft 365 account connected over IMAP, shown
    /// through Microsoft Graph (upstream #420).
    GraphCalendar {
        account: String,
        email: String,
    },
    /// The password of a certificate file being imported (S/MIME): from `path`, or `data` as the
    /// browser's picker gives it; neither, the one the browser keeps, unlocked.
    Certificate {
        account: String,
        path: String,
        data: Option<Vec<u8>>,
        password: quatrelle_engine::model::Secret,
    },
    /// OpenPGP: the passphrase of a secret key file being imported, from `path`.
    PgpKey {
        account: String,
        path: String,
        passphrase: quatrelle_engine::model::Secret,
    },
    /// OpenPGP: the passphrase (typed twice) a backup of key `fingerprint` is saved behind, at
    /// `path`.
    PgpBackup {
        account: String,
        fingerprint: String,
        path: String,
        passphrase: quatrelle_engine::model::Secret,
        again: quatrelle_engine::model::Secret,
    },
    /// OpenPGP: before forgetting one of the account's keys (`who` it's for; whether a backup
    /// of it was saved).
    PgpForget {
        account: String,
        fingerprint: String,
        who: String,
        backed_up: bool,
    },
    /// A certificate on a smart card (its PKCS #11 module and PIN), or in the system's keychain.
    SmartCard {
        account: String,
        module: String,
        pin: quatrelle_engine::model::Secret,
    },
    /// Word count of the message being written (or its selection: the `bool`).
    WordCount(crate::rich_edit::Counts, bool),
    /// A folder's Properties: where it is, how many messages, how much is on this computer;
    /// `id`: its account's, for Folder Size.
    FolderProperties {
        name: String,
        id: String,
        account: String,
        location: String,
        total: usize,
        unread: usize,
        size: u64,
    },
    /// Outlook's Folder Size: each of an account's folders' sizes on this computer, or on its
    /// server (`server`), as the session has them; `kept`: what the account takes here in all.
    FolderSize {
        account: String,
        server: bool,
        sort: SizeSort,
        kept: u64,
    },
    /// Recover deleted items: what the server keeps of an account's deletions.
    Recover(Box<RecoverForm>),
    Event(Box<crate::pim_dialogs::EventForm>),
    Contact(Box<crate::pim_dialogs::ContactForm>),
    /// An appointment dragged to another time: Outlook's questions before it moves.
    MoveEvent(Box<MoveForm>),
    /// New folder (in `parent`), or rename `rename`.
    FolderName {
        account: String,
        parent: Option<String>,
        rename: Option<String>,
        name: String,
        error: Option<String>,
    },
    /// Move a folder, or copy it (`copy`: with every folder in it, on its server), into another
    /// of the same account.
    MoveFolder {
        account: String,
        folder: String,
        filter: String,
        error: Option<String>,
        copy: bool,
    },
    DeleteFolder {
        account: String,
        folder: String,
        name: String,
        permanent: bool,
        error: Option<String>,
    },
    NewCategory {
        name: String,
        color: u8,
        error: Option<String>,
    },
    Rules,
    /// Before Outlook's copy of an Exchange account's rules is replaced: what's lost. `then`: the
    /// change of a rule that waits for it (issue #214), made once the copy is replaced; `back`:
    /// asked from the Rules dialog, which comes back after.
    ReplaceOutlookRules {
        account: String,
        email: String,
        then: Option<RuleChange>,
        back: bool,
    },
    EditRule(Box<RuleForm>),
    /// A Search Folder made or changed (Outlook's New Search Folder).
    SearchFolder(Box<SearchFolderForm>),
    /// A Quick Step made or changed.
    QuickStep(Box<QuickStepForm>),
    /// A picture attachment, larger.
    PicturePreview {
        key: quatrelle_engine::model::MessageKey,
        index: usize,
        name: String,
    },
    /// An attachment shown as text (a file, or an attached email's header and text).
    Preview {
        title: String,
        header: Vec<(String, String)>,
        text: String,
        /// An email whose sender doesn't add up.
        warning: Option<quatrelle_engine::model::lookalike::SenderWarning>,
    },
    /// Outlook's Spelling: the words the dictionaries don't know, one at a time.
    Spelling(Box<SpellForm>),
    /// Follow Up › Custom… and Add Reminder…: a flag's start and due days and its reminder.
    FollowUp(Box<FollowUpForm>),
    /// Snooze › Choose a date… (issue #274).
    Snooze(Box<crate::pim_dialogs::SnoozeForm>),
    /// Delete a meeting the user organizes (issue #235): the guests told, with a message, or not.
    CancelMeeting(Box<crate::pim_dialogs::CancelForm>),
    /// File › Print in Calendar, People and Tasks: what to print (`other.rs`).
    Print(Box<PrintForm>),
    /// View › Current view: the view as it is now saved under a name, the views managed, and
    /// what the view shown sets (`organize/views.rs`).
    SaveView(Box<SaveViewForm>),
    ManageViews(Box<ManageViewsForm>),
    ViewSettings(Box<ViewSettingsForm>),
    /// My templates (upstream issue #327), opened from a message being written. Last, as a new
    /// kind goes: a dialog's window is known by its kind's place in this list.
    Templates(Box<TemplatesForm>),
    /// Attach File › Browse Nextcloud: the user's own Nextcloud's files, then how to attach them
    /// (`writing/cloud.rs`).
    CloudFiles(Box<CloudForm>),
    /// A link's rights and password, from its piece in the message.
    LinkRights(Box<RightsForm>),
    /// A file of this computer too big for the message, offered as a link to Nextcloud.
    BigFile(BigFileForm),
}

impl Dialog {
    /// Dialogs that belong to the message being written (shown in its window when it has one).
    /// A question that must be answered before going on, or a warning: read as an alert.
    pub fn is_alert(&self) -> bool {
        self.about_closing()
            || matches!(self, Dialog::CalendarChange(f) if f.deleting())
            || matches!(self, Dialog::CalendarGroupChange(f) if f.deleting())
            || matches!(self, Dialog::BookChange(f) if f.deleting())
            || matches!(self, Dialog::TaskListChange(f) if f.deleting())
            || matches!(
                self,
                Dialog::ConfirmDelete { .. }
                    | Dialog::ConfirmDeleteContact { .. }
                    | Dialog::ConfirmDeleteServerRule { .. }
                    | Dialog::ConfirmDeleteTask { .. }
                    | Dialog::DeleteOccurrence { .. }
                    | Dialog::ConfirmEmpty { .. }
                    | Dialog::DeleteFolder { .. }
                    | Dialog::RemoveAccount { .. }
                    | Dialog::PgpForget { .. }
                    | Dialog::MailboxClosed { .. }
                    | Dialog::GraphCalendar { .. }
                    | Dialog::TrustDomain { .. }
                    | Dialog::ImportChanged { .. }
                    | Dialog::EmptySubject
                    | Dialog::CtrlEnter { .. }
                    | Dialog::SaveChanges
                    | Dialog::SendCheck(_)
                    | Dialog::RiskyAttachment { .. }
                    | Dialog::RiskyComposeAttachment { .. }
                    | Dialog::RiskyItemFile { .. }
            )
    }

    /// A question asked as Quatrelle closes.
    pub fn about_closing(&self) -> bool {
        matches!(self, Dialog::SaveOnClose(_) | Dialog::LostOnClose { .. } | Dialog::UpdateOnClose(_))
    }

    /// One only to look at, put away by a click beside it as well; any other keeps what's in it
    /// until Escape or one of its buttons.
    pub fn closes_on_a_click_beside(&self) -> bool {
        matches!(self, Dialog::Preview { .. } | Dialog::PicturePreview { .. })
    }

    /// A dialog that acts on the message it was opened for: from a message's own window, it shows
    /// there and acts on that window's message (the main window's selection left as it is).
    pub fn for_message_window(&self) -> bool {
        matches!(
            self,
            Dialog::MoveTo { .. }
                | Dialog::ConfirmDelete { .. }
                | Dialog::NewCategory { .. }
                | Dialog::QuickStep(_)
                | Dialog::Preview { .. }
                | Dialog::RiskyAttachment { .. }
        )
    }

    pub fn for_compose(&self) -> bool {
        matches!(
            self,
            Dialog::SelectNames(_)
                | Dialog::AttachItem(_)
                | Dialog::SaveChanges
                | Dialog::EmptySubject
                | Dialog::CtrlEnter { .. }
                | Dialog::SendCheck(_)
                | Dialog::NoAttachment
                | Dialog::Spelling(_)
                | Dialog::WordCount(..)
                | Dialog::Templates(_)
                | Dialog::CloudFiles(_)
                | Dialog::LinkRights(_)
                | Dialog::BigFile(_)
                | Dialog::RiskyComposeAttachment { .. }
        ) || matches!(self, Dialog::Signature(f) if f.insert)
            || matches!(self, Dialog::FollowUp(f) if f.compose)
    }

    /// Show a refused submit's error on the dialog's own error line. False when it has none
    /// (Select Names, a question such as Ctrl+Enter's): the caller says it some other way.
    pub fn set_error(&mut self, e: String) -> bool {
        match self {
            // Refused before anything was checked: nothing is being checked.
            Dialog::AddAccount(f) => {
                f.error = Some(e);
                f.check.refused();
            }
            Dialog::FolderName { error, .. }
            | Dialog::MoveFolder { error, .. }
            | Dialog::DeleteFolder { error, .. }
            | Dialog::TalkNew { error, .. }
            | Dialog::NewCategory { error, .. } => *error = Some(e),
            Dialog::TalkStatus(b) => b.error = Some(e),
            Dialog::EditRule(f) => f.error = Some(e),
            Dialog::SearchFolder(f) => f.error = Some(e),
            Dialog::QuickStep(f) => f.error = Some(e),
            Dialog::EditAccount(f) => {
                f.error = Some(e);
                f.check.refused();
            }
            Dialog::Event(f) => f.error = Some(e),
            Dialog::Contact(f) => f.error = Some(e),
            Dialog::MoveEvent(f) => f.error = Some(e),
            Dialog::Vacation(f) => f.error = Some(e),
            Dialog::OpenSharedCalendar(f) => f.error = Some(e),
            Dialog::Permissions(f) => f.error = Some(e),
            Dialog::Share(f) => f.error = Some(e),
            Dialog::CalendarChange(f) => f.error = Some(e),
            Dialog::CalendarGroupChange(f) => f.error = Some(e),
            Dialog::BookChange(f) => f.error = Some(e),
            Dialog::TaskListChange(f) => f.error = Some(e),
            Dialog::SendCalendar(f) => f.error = Some(e),
            Dialog::CopyCalendar(f) => f.error = Some(e),
            Dialog::SaveView(f) => f.error = Some(e),
            Dialog::Templates(f) => f.error = Some(e),
            Dialog::CloudFiles(f) => f.error = Some(e),
            Dialog::LinkRights(f) => f.error = Some(e),
            Dialog::SubscribeCalendar { error, .. } | Dialog::OpenSharedMailbox { error, .. } => *error = Some(e),
            _ => return false,
        }
        true
    }
}

pub(crate) fn title(ui: &mut Ui, t: &Tokens, s: &str) {
    let r = ui.label(RichText::new(tl!(s)).font(theme::bold(18.0)).color(t.text));
    // What the dialog is called, to a screen reader ([`show`] names the dialog after it).
    ui.ctx().data_mut(|d| d.insert_temp(title_id(), Some(r.id)));
    ui.add_space(6.0);
}

fn title_id() -> egui::Id {
    egui::Id::unique("dialog-title")
}

/// A row of buttons' height.
const ROW_H: f32 = 30.0;
/// The space kept between the part of a dialog that scrolls and its buttons under it.
const FOOTER_GAP: f32 = 10.0;

/// Where a dialog's row of buttons goes, under the part of it that scrolls, so they're always in
/// sight: as [`show`] laid it out the frame before (`None` as it opens), and whether a row took
/// it this frame.
#[derive(Clone, Copy, Debug, Default)]
struct Footer {
    at: Option<Rect>,
    taken: bool,
}

fn footer_id() -> egui::Id {
    egui::Id::unique("dialog-footer")
}

/// Take the dialog's place for its buttons, if there is one and no row has it yet this frame:
/// `Some(None)` as the dialog opens, its place not known yet.
fn take_footer(ui: &Ui) -> Option<Option<Rect>> {
    let f = ui.data(|d| d.get_temp::<Footer>(footer_id())).filter(|f| !f.taken)?;
    ui.data_mut(|d| d.insert_temp(footer_id(), Footer { taken: true, ..f }));
    Some(f.at)
}

/// Whether a row of buttons drawn now goes under the part that scrolls (not after the rest).
fn in_footer(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp::<Footer>(footer_id())).is_some_and(|f| !f.taken && f.at.is_some())
}

/// A dialog's bottom row, right-aligned and one row tall: a layout given all the room left made
/// every dialog as tall as the last one shown, with its buttons floating halfway down. In a
/// dialog shown by [`show`], under the part that scrolls, where it stays in sight (the whole
/// dialog scrolled, and a tall one's buttons were out of sight below).
pub(crate) fn button_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    if let Some(Some(rect)) = take_footer(ui) {
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
        row.set_clip_rect(rect);
        return add(&mut row);
    }
    ui.allocate_ui_with_layout(vec2(ui.available_width(), ROW_H), layout, add).inner
}

/// A Close button on its own row, the default one (Enter closes too, [`enter`]); whether the
/// dialog stays open.
fn close_row(ui: &mut Ui) -> bool {
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked()) && !enter(ui)
}

/// A dialog's OK and Cancel (`ok` names OK, enabled with `ok_enabled`): whether each was pressed.
/// OK is the default button, pressed by Enter too ([`enter`]).
pub(crate) fn buttons(ui: &mut Ui, t: &Tokens, ok: &str, ok_enabled: bool) -> (bool, bool) {
    let mut res = (false, false);
    if !in_footer(ui) {
        ui.add_space(10.0);
    }
    button_row(ui, |ui| {
        if widgets::primary_button(ui, ok, t, ok_enabled).clicked() {
            res.0 = true;
        }
        if ui.button(tl!("Cancel")).clicked() {
            res.1 = true;
        }
    });
    res.0 |= ok_enabled && !res.1 && enter(ui);
    res
}

/// [`buttons`] for a question whose yes can't be taken back (delete for good, remove, empty,
/// open what may run): its safe answer, Cancel, is the default button, drawn as one and pressed by
/// Enter; the other is pressed only by a click (or Tab, then Enter).
pub(crate) fn danger_buttons(ui: &mut Ui, t: &Tokens, ok: &str, ok_enabled: bool) -> (bool, bool) {
    let mut res = (false, false);
    if !in_footer(ui) {
        ui.add_space(10.0);
    }
    button_row(ui, |ui| {
        if ui.add_enabled(ok_enabled, egui::Button::new(tl!(ok))).clicked() {
            res.0 = true;
        }
        if widgets::primary_button(ui, "Cancel", t, true).clicked() {
            res.1 = true;
        }
    });
    res.1 |= !res.0 && enter(ui);
    res
}

/// Show the dialog; returns whether it stays open. `people` draws the contacts fields a dialog
/// has (Select Names' rows, Add calendar's and Open another mailbox's).
pub(crate) fn show(
    ctx: &egui::Context,
    d: &mut Dialog,
    s: &Session,
    people: &mut people_field::PeopleFields,
    pics: &mut crate::reading::Pictures,
    t: &Tokens,
    acts: &mut Vec<Action>,
) -> bool {
    let frame = dialog_frame(t);
    // Each kind of dialog keeps its own size: one id for all let a small one open at the size
    // of the last big one.
    // Never taller than the window (issue #1: an invitation's notes put the dialog's title and
    // buttons off a 2160-pixel screen): what doesn't fit scrolls.
    let max = (ctx.content_rect().height() - 48.0).max(200.0);
    // A screen reader hears the dialog's title as it opens; a question that must be answered
    // (delete for good? save before closing?) is an alert, as wordcraft's save prompt is.
    let id = egui::Id::unique(("dialog", std::mem::discriminant(d)));
    let role = if d.is_alert() { egui::accesskit::Role::AlertDialog } else { egui::accesskit::Role::Dialog };
    // Its buttons' place, as laid out the frame before, for its row of buttons to take.
    let foot_id = id.with("footer");
    let foot_was: Option<Rect> = ctx.data(|data| data.get_temp(foot_id));
    ctx.data_mut(|data| data.insert_temp(footer_id(), Footer { at: foot_was, taken: false }));
    let modal = egui::Modal::new(id).frame(frame).show(ctx, |ui| {
        ui.scope_builder(egui::UiBuilder::new().accessibility_role(role), |ui| {
            // As tall as it needs, up to the window (its buttons under it): only then does it
            // scroll. (egui puts its space between two things there before the gap is added.)
            let between = ui.spacing().item_spacing.y;
            let room = (max - foot_was.map_or(0.0, |_| ROW_H + FOOTER_GAP)).max(100.0);
            let scrolled = egui::ScrollArea::vertical()
                .id_salt("dialog-body")
                .max_height(room)
                .min_scrolled_height(room)
                .show(ui, |ui| body(ui, d, s, people, pics, t, acts));
            // Its buttons' place, taken by its row: laid out again when it moves (as it opens, or
            // grows), so they're never drawn a frame out of place.
            let taken = ui.data(|data| data.get_temp::<Footer>(footer_id())).is_some_and(|f| f.taken);
            let foot = taken.then(|| {
                ui.add_space((FOOTER_GAP - between).max(0.0));
                ui.allocate_exact_size(vec2(scrolled.inner_rect.width(), ROW_H), Sense::hover()).0
            });
            if foot != foot_was {
                ui.data_mut(|data| {
                    if let Some(r) = foot {
                        data.insert_temp(foot_id, r);
                    } else {
                        data.remove::<Rect>(foot_id);
                    }
                });
                ui.ctx().request_discard("a dialog's buttons moved");
            }
            (scrolled.inner, ui.unique_id())
        })
        .inner
    });
    ctx.data_mut(|data| data.remove::<Footer>(footer_id()));
    // Named by its title.
    let (keep, node_id) = modal.inner;
    let named = ctx.data_mut(|data| data.remove_temp::<Option<egui::Id>>(title_id()).flatten());
    ctx.accesskit_node_builder(node_id, |node| {
        node.set_modal();
        if let Some(title) = named {
            node.push_labelled_by(title.accesskit_id());
        }
    });
    // Escape (when nothing in it, a list it opened, has it first) and its own buttons close a
    // dialog; a click beside it closes only one to look at (a click there put away a rule or an
    // automatic reply half written, as Windows' dialogs never do).
    let escape = modal.is_top_modal && !modal.any_popup_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let beside = modal.backdrop_response.clicked() && d.closes_on_a_click_beside();
    let closing = escape || beside || modal.response.should_close();
    // Escape, or a click outside, is a no: the safe answer to a question about a password.
    if closing && let Dialog::TrustDomain { account, site } = d {
        acts.push(Action::Run("account.refuseDomain", json!({"account": account, "domain": site})));
    }
    // My templates: Escape is its Cancel, what it changed put back (not again after Cancel). In
    // the main window Escape is taken before (`app/keys.rs`, which does the same); here, over a
    // message's own window.
    if closing
        && keep
        && let Dialog::Templates(f) = d
    {
        f.put_back(s, acts);
    }
    // The question about purging: Escape or a click outside is a no, back to the list.
    if closing && let Dialog::Recover(f) = d {
        if f.confirming.take().is_some() {
            return keep;
        }
        acts.push(Action::Run("folder.recoverClose", json!({})));
    }
    keep && !closing
}

fn body(
    ui: &mut Ui,
    d: &mut Dialog,
    s: &Session,
    people: &mut people_field::PeopleFields,
    pics: &mut crate::reading::Pictures,
    t: &Tokens,
    acts: &mut Vec<Action>,
) -> bool {
    // Each kind is drawn by its group; listing them all here keeps the match exhaustive.
    match d {
        Dialog::LostOnClose { .. } | Dialog::SaveOnClose(..) | Dialog::UpdateOnClose(..) => closing::draw(ui, d, s, t, acts),
        Dialog::AddAccount(..)
        | Dialog::Password { .. }
        | Dialog::NextcloudPassword(..)
        | Dialog::TrustDomain { .. }
        | Dialog::ImportChanged { .. }
        | Dialog::RemoveAccount { .. }
        | Dialog::MailboxClosed { .. }
        | Dialog::GraphCalendar { .. }
        | Dialog::EditAccount(..)
        | Dialog::OpenSharedMailbox { .. } => accounts::draw(ui, d, s, people, t, acts),
        Dialog::TalkNew { name, error } => crate::panes::talk::new::draw(ui, name, error, t, acts),
        Dialog::TalkStatus(b) => crate::panes::talk::status::draw_box(ui, b, s, t, acts),
        Dialog::Signature(..) | Dialog::Vacation(..) => mailbox::draw(ui, d, s, t, acts),
        Dialog::FolderSize { .. } => folder_sizes::draw(ui, d, s, t, acts),
        Dialog::Recover(..) => recovering::draw(ui, d, s, t, acts),
        Dialog::ConfirmDelete { .. }
        | Dialog::MoveTo { .. }
        | Dialog::FolderName { .. }
        | Dialog::MoveFolder { .. }
        | Dialog::DeleteFolder { .. }
        | Dialog::FolderProperties { .. }
        | Dialog::ConfirmEmpty { .. } => folders::draw(ui, d, s, t, acts),
        Dialog::NewCategory { .. }
        | Dialog::Rules
        | Dialog::ReplaceOutlookRules { .. }
        | Dialog::EditRule(..)
        | Dialog::SearchFolder(..)
        | Dialog::QuickStep(..)
        | Dialog::FollowUp(..)
        | Dialog::SaveView(..)
        | Dialog::ManageViews(..)
        | Dialog::ViewSettings(..) => organize::draw(ui, d, s, people, t, acts),
        Dialog::AddressBook(f) => names::address_book(ui, f, s, t, acts),
        Dialog::SelectNames(..)
        | Dialog::AttachItem(..)
        | Dialog::SaveChanges
        | Dialog::EmptySubject
        | Dialog::CtrlEnter { .. }
        | Dialog::SendCheck(_)
        | Dialog::NoAttachment
        | Dialog::WordCount(..)
        | Dialog::Spelling(..)
        | Dialog::Templates(..)
        | Dialog::CloudFiles(..)
        | Dialog::LinkRights(..)
        | Dialog::BigFile(..) => writing::draw(ui, d, s, people, t, acts),
        Dialog::ConfirmDeleteContact { .. }
        | Dialog::ConfirmDeleteServerRule { .. }
        | Dialog::DeleteOccurrence { .. }
        | Dialog::OpenShare { .. }
        | Dialog::RiskyAttachment { .. }
        | Dialog::RiskyComposeAttachment { .. }
        | Dialog::RiskyItemFile { .. }
        | Dialog::AddFromFile(_)
        | Dialog::PicturePreview { .. }
        | Dialog::Preview { .. }
        | Dialog::SubscribeCalendar { .. }
        | Dialog::Certificate { .. }
        | Dialog::SmartCard { .. }
        | Dialog::Event(..)
        | Dialog::Contact(..)
        | Dialog::Snooze(..)
        | Dialog::CancelMeeting(..)
        | Dialog::Print(..) => other::draw(ui, d, s, pics, t, acts),
        Dialog::PgpKey { .. } | Dialog::PgpBackup { .. } | Dialog::PgpForget { .. } => pgp::draw(ui, d, t, acts),
        Dialog::OpenSharedCalendar(f) => calendars::draw(ui, f, s, people, t, acts),
        Dialog::Permissions(f) => folders::draw_permissions(ui, f, s, t, acts),
        Dialog::Share(f) => folders::draw_share(ui, f, s, t, acts),
        Dialog::CalendarChange(f) => calendars::draw_change(ui, f, s, t, acts),
        Dialog::CalendarGroupChange(f) => calendars::draw_group_change(ui, f, s, t, acts),
        Dialog::SendCalendar(f) => calendars::draw_send(ui, f, s, t, acts),
        Dialog::CopyCalendar(f) => calendars::draw_copy(ui, f, s, t, acts),
        Dialog::CalendarProperties { account, calendar } => calendars::draw_properties(ui, account, calendar, s, t),
        Dialog::BookChange(f) => pim_dialogs::draw_book_change(ui, f, s, t, acts),
        Dialog::BookProperties { account, book } => pim_dialogs::draw_book_properties(ui, account, book, s, t),
        Dialog::TaskListChange(f) => pim_dialogs::draw_task_list_change(ui, f, s, t, acts),
        Dialog::ConfirmDeleteTask { uid, subject } => pim_dialogs::draw_delete_task(ui, uid, subject, s, t, acts),
        Dialog::MoveEvent(f) => moving::draw(ui, f, t, acts),
    }
}

/// How every dialog looks (the main window's, and those over a message's own window).
pub(crate) fn dialog_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::new().fill(t.surface).corner_radius(12).inner_margin(Margin::same(22)).stroke(egui::Stroke::new(1.0, t.border))
}

/// Whether the account is Exchange (EWS or Microsoft 365): its server keeps mail deleted for good
/// a while among the recoverable items.
pub(crate) fn is_exchange(s: &Session, account: &str) -> bool {
    s.account(account).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some())
}
