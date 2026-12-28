// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What a pane, a dialog or a window asks the app to do (`Action`): drawn first, done after
//! (`app/actions.rs`), so that drawing only borrows what it reads.

use crate::*;

/// Whose contacts an export has, as when it was asked: everyone, or those a search finds and those
/// of one address book, by its account and its id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContactsScope {
    pub query: String,
    pub book: Option<(String, String)>,
}

/// Something a pane asks for; run after drawing so panes only borrow what they read.
pub enum Action {
    Run(&'static str, Value),
    /// Close Quatrelle (File › Exit), asking first as any close does.
    Quit,
    /// An entry of a conversation's menu, picked (Talk or Teams): it runs its command, or asks
    /// first (`panes/conversations/menus.rs`).
    ChatPick(crate::panes::conversations::Pick),
    /// What a conversation asks of the computer's sound (`app/actions/sound.rs`): the microphone, a
    /// sound played. No command does it: only the user's click.
    Sound(crate::panes::conversations::SoundAct),
    /// Close Quatrelle though online-only accounts hold unsent mail or changes (issue #4).
    CloseAnyway,
    /// Close, install the downloaded version, and open it.
    RestartToUpdate,
    /// File › About's Download: the newer version downloaded in place, as an automatic update is,
    /// where this copy updates itself; else this page (its file or its release page) opens.
    UpdateNow(String),
    /// Closing, with the update asked about: installed as Quatrelle closes (true), or kept for
    /// later (false).
    UpdateOnClose(bool),
    /// What to delete for good of what Deleted Items holds before closing (none: nothing).
    DeletedOnClose(Vec<quatrelle_engine::DeletedItems>),
    Open(MessageKey),
    /// Open a message chosen by itself, not by its row: what's done next is done to it alone,
    /// even the newest of a folded conversation ([`Session::open_alone`]).
    OpenAlone(MessageKey),
    /// Delete the mail selected (Delete; Shift+Delete, `for_good`), asked first where that's
    /// for good and the option says so: one answer for the keys, the ribbon, a row's button and
    /// menu, and the reading pane's buttons, taken once what's asked before it (a row selected)
    /// is done.
    DeleteMail {
        for_good: bool,
    },
    /// Yes to the question [`Action::DeleteMail`] asked about these messages.
    DeleteAsked(Vec<MessageKey>),
    /// The Delete button of a row not selected: its message alone, asked first as Delete is; what's
    /// selected and read stays.
    DeleteRow(MessageKey),
    Dialog(Dialog),
    /// An action from one message's window: done to that message (several can be written at
    /// once, each in a window of its own).
    ForCompose(u64, Box<Action>),
    /// The message being written is to be sent: the question Ctrl+Enter asked was answered Send.
    SendConfirmed,
    /// A command from an appointment's window (its number): the window closes once it's done,
    /// or says why it couldn't be.
    ForEvent(u64, &'static str, Value),
    /// An action from the window of its own of a contact, a task or someone's card (its number):
    /// Save is done there (the window closes, or says why it couldn't), and a dialog it asks for
    /// is shown in the main window once the one open there is closed.
    ForItem(u64, Box<Action>),
    /// A Webex meeting asked for from an appointment's window (its number), with
    /// `webex.createMeeting`'s params: the window waits for the answer, or says why not.
    ForWebex(u64, Value),
    /// A Teams meeting asked for from an appointment's window (its number), with
    /// `event.teamsMeeting`'s params (`{"add": …}`): the window waits for the answer, or says why
    /// not. A window waiting for one already asks nothing (T5).
    ForTeamsMeeting(u64, Value),
    /// A Talk meeting asked for from an appointment's window (its number), with
    /// `talk.createMeeting`'s params: the window waits for the answer, or says why not.
    ForTalk(u64, Value),
    OpenAttachment(usize),
    /// Open an attachment whose page or macros `Action::OpenAttachment` asked about first.
    OpenAttachmentNow(usize),
    /// A file of the message being written, opened in another app as an attachment read is
    /// (asked first when it's a page, a document with macros or a file whose name says nothing).
    OpenComposeAttachment(usize),
    /// Open a file of the message being written that `Action::OpenComposeAttachment` asked about.
    OpenComposeAttachmentNow(usize),
    /// Open the email attached to the message read as its file `index` in a window of its own,
    /// as Outlook opens one.
    OpenAttachedMessage(usize),
    /// Open file `index` of the message read apart under `key`: an email in a window of its own,
    /// any other file in its program.
    OpenLooseAttachment {
        key: MessageKey,
        index: usize,
    },
    /// Save file `index` of the message read apart under `key` (where the user says).
    SaveLooseAttachment {
        key: MessageKey,
        index: usize,
    },
    /// Save the message read apart under `key` as an `.eml` (where the user says).
    SaveLoose(MessageKey),
    /// Load the pictures on the web of an email attached, shown under `key` (Show pictures).
    ShowAttachedPictures {
        key: MessageKey,
        parsed: std::sync::Arc<quatrelle_engine::mime::Parsed>,
        encrypted: bool,
    },
    SaveAttachment(usize),
    /// Open or save one of an appointment's or a contact's files.
    OpenItemFile(pim_dialogs::ItemFile),
    /// Open the file `Action::OpenItemFile` asked about first (a page, a document with macros).
    OpenItemFileNow(pim_dialogs::ItemFile),
    SaveItemFile(pim_dialogs::ItemFile),
    AttachFiles,
    /// The file a mail merge's list is from, asked for.
    PickMergeFile,
    /// Attach Item, open on a kind of item.
    AttachItem(quatrelle_engine::ItemKind),
    /// Attach File › Browse Nextcloud: the window over the user's own Nextcloud.
    CloudBrowse,
    /// Files of this computer for the message being written (dropped, or picked by Attach
    /// File): attached, or one too big offered as a link to Nextcloud.
    AttachPaths(Vec<std::path::PathBuf>),
    /// The rights of the message's link (its number), in their window.
    LinkRights(u64),
    FocusSearch,
    /// Open the reading pane's find bar (More actions › Find in message).
    FindInMessage,
    /// Make a note and write on it.
    NewNote,
    /// Show a task (from its reminder, the To-Do bar): in a window of its own, or in Tasks where
    /// windows aren't drawn apart.
    OpenTask(String),
    /// A task in a window of its own (a double click in Tasks); where windows aren't drawn apart,
    /// nothing more (it's picked, its form beside the list).
    TaskWindow(String),
    /// Someone in a window of their own: their contact's form, or the card of one only read (an
    /// organisation's address book). Where windows aren't drawn apart, shown in People when
    /// `people`, otherwise nothing more.
    PersonWindow {
        uid: String,
        people: bool,
    },
    /// A task made from a message (⋯ › Create task, `task.create`'s parameters), then shown in
    /// Tasks. (A task typed in the To-Do bar is `task.create` alone: the view stays where it is.)
    TaskFromMessage(Value),
    /// Make the task New Task's form was typed into (its subject, in `list`, or the default
    /// one), then show its full form.
    NewTask {
        subject: String,
        list: Option<String>,
    },
    /// Show someone in People: their full card (`cards`: false) or their business card (`true`),
    /// from the reading pane's contact card or the To-Do bar's People part.
    OpenPerson {
        uid: String,
        cards: bool,
    },
    /// Search every folder for this (shown in the box, with the Search tab).
    Search(String),
    SetDark(Option<bool>),
    /// Show one message formatted (`true`) or as plain text, whatever the setting for all mail
    /// says (that stays as it is).
    ShowFormatted(MessageKey, bool),
    /// Show one message's formatting as Markdown text (`true`), or as before.
    ShowMarkdown(MessageKey, bool),
    SetSystemAccent(bool),
    SetHighContrast(bool),
    /// File › Print (Ctrl+P): the print page, on the message read (in its own window, there), or on
    /// what the module shows.
    Print,
    /// Print the open message at once on the default printer (Quick print), where the system
    /// can; else as [`Action::Print`].
    QuickPrint,
    /// Print what an open form holds, saved or not (upstream issue #329).
    PrintForm(crate::PrintForm),
    /// The pages made on the print page, as a PDF saved where asked.
    SavePrinted,
    /// The open message as a PDF, saved where asked.
    ExportPdf,
    /// The open message as an email (`.eml`), or as an Outlook message file (`.msg`).
    SaveMessage,
    SaveMessageAsMsg,
    /// Open an attachment in a Craft app (its command name).
    OpenInCraft(usize, &'static str),
    /// Save every attachment of the open message into a folder.
    SaveAll,
    /// Save some attachments of the open message (by index) into a folder.
    SaveAttachments(Vec<usize>),
    /// The messages selected in the list, as `.eml` files (one where asked; several in a folder),
    /// or as Outlook message files (`.msg`).
    SaveSelected,
    SaveSelectedAsMsg,
    /// These messages as files (Save As on those selected, once the place is said): `.msg` files
    /// when true.
    SaveMessages(Vec<MessageKey>, bool),
    /// A yes to what a rules command asked first (whom mail would leave to).
    AgreeRules(Box<crate::dialogs::RuleAsk>),
    /// The rules to a file, or rules from one (Outlook's Export and Import Rules).
    ExportRules,
    ImportRules,
    /// Pick a `.p12` / `.pfx` file for an account's certificate, then ask its password.
    ImportCertificate(String),
    /// The browser: open the account's certificate it keeps, with its password, for this page.
    UnlockCertificate(String),
    /// Choose a certificate on a smart card (or in the system's keychain) for an account.
    UseSmartCard(String),
    /// The OpenPGP card's: a key file to pick or a place to save one, then its dialog or command.
    Pgp(backstage::PgpAsk),
    /// Sign an account in again: the browser for OAuth accounts, else the password dialog.
    SignInAgain(String),
    /// Insert a picture at the cursor of the message being written (from a file).
    InsertPicture,
    /// Choose a picture for the contact being edited (upstream issue #307), from a file.
    ContactPicture,
    /// A picture into the signature being made (a logo), from a file.
    SignaturePicture,
    /// The named signature in the message being written (`None`: none), in place of its own or
    /// at the cursor.
    ChooseSignature(Option<String>),
    /// Keep what the signatures' dialog holds; then (`insert`) the one it shows goes into the
    /// message. Refused, the dialog stays on what was written, saying why.
    SaveSignatures {
        insert: bool,
    },
    /// My templates to edit (upstream issue #327): a new one (`new`), starting with what was
    /// selected in the message (`text`) when given; else the first.
    Templates {
        new: bool,
        text: Option<Box<(String, quatrelle_engine::mime::rich::Styles)>>,
    },
    /// My templates' one being edited, kept (`templates.save`'s params); then the dialog closes
    /// (`then` `None`: Save) or edits another (`Some`: the one picked, `None` in it for a new one).
    /// Refused, the dialog stays on what was written, saying why.
    SaveTemplate {
        params: Value,
        then: Option<Option<String>>,
    },
    /// Paste a picture from the clipboard, if there is one.
    PastePicture,
    /// Put a picture pasted (a screenshot: its PNG) in the message being written.
    PasteImage(Vec<u8>),
    /// Choose the interface language (`auto` or a code).
    SetLanguage(String),
    /// Open the signatures on an account's (`insert`: from a message, to put one in).
    EditSignature {
        account: String,
        insert: bool,
    },
    /// A link in a message was clicked (web pages open in the browser; `mailto:` starts a message;
    /// a network share asks first, unless its server is trusted).
    OpenUrl(String),
    /// Hand the Webex application one of the links made for it (a conversation with someone, a call to
    /// them): any other isn't opened.
    OpenWebexApp(String),
    /// A meeting's link was clicked in an event or meeting (its Join button, its notes): a Teams
    /// meeting joins in a browser's app window, as File › Options › Applications says; any other
    /// link opens as [`Action::OpenUrl`] does.
    OpenMeeting(String),
    /// File › Options › Applications' "Create a profile for meetings": the meeting browser opens
    /// Teams in Quatrelle's own profile, which it makes, for the user to sign in to once; once it
    /// has opened, that profile is the one meetings open in.
    MakeMeetingProfile,
    /// A network share's link the user said to open ([`Dialog::OpenShare`]).
    OpenShare(String),
    /// A calendar or contacts file the user said to add ([`Dialog::AddFromFile`]): its path.
    /// Where it goes: its calendar or address book.
    AddFile(String, crate::dialogs::FilePlace),
    /// The file asked about goes there instead: read again for what is there already.
    FileInto(crate::dialogs::FilePlace),
    /// Choose a contacts file (CSV, or cards) to preview and add.
    ImportContacts,
    /// Export the people in this captured view as CSV, natively or as a browser download.
    ExportContactsCsv(ContactsScope),
    /// The same as one file of contact cards, which holds everything.
    ExportContactsVcf(ContactsScope),
    /// Add a browser-picked contacts file once its existing confirmation dialog is accepted.
    AddPickedContacts(String, Vec<u8>, crate::dialogs::FilePlace),
    /// Run a command for the open dialog: it closes on success and shows the error otherwise.
    Submit(&'static str, Value),
    /// Server settings' Save with a domain typed and not added: `account.trustDomain`'s params,
    /// then `account.update`'s. A domain refused leaves the dialog open, saying why, nothing saved.
    SaveWithDomain(Value, Value),
    /// The open dialog's OK once its field's names are settled (Add calendar, Open another mailbox).
    DialogOk,
    /// Bring the main window to the front (after acting from a message window).
    FocusMain,
    /// Open the File page at a page.
    Backstage(backstage::Page),
    /// Open File › Options, scrolled to the Webex card.
    WebexOptions,
    /// Open File › Options, scrolled to the Teams card.
    TeamsOptions,
    /// Open File › Options at Notifications.
    NotificationsOptions,
    /// Show a notification to try, whatever is silent in Quatrelle (it was asked for).
    TryNotification,
    /// Open File › Info at an account's Nextcloud section (its id), to sign in there.
    NextcloudInfo(String),
    /// Read a typeface the message being written uses (Arial, Calibri…) from the system, so
    /// the editor draws it as it will be read.
    LoadTypeface(String),
    /// An attachment is being dragged out of the window: hand it to the system as a file.
    DragOut(usize),
    /// Choose an Outlook data file and open it.
    OpenDataFile,
    /// Save a new, empty data file where the user picks (upstream issue #360): a mailbox of its
    /// own on this computer.
    NewDataFile,
    /// Go on with an account's unfinished import (the file dialog asks where the file is when it
    /// isn't where it was).
    ResumeImport(String),
    /// Choose an existing data file for the account being added (its mail comes in first).
    PickAccountDataFile,
    /// An action from a message's own window, on that message (its ribbon's and header's buttons,
    /// its attachments, Save As, Print), whatever the main window has selected.
    InWindow(MessageKey, Box<Action>),
    /// The window of a message goes on so many messages in the list (issue #391): the next, or
    /// with -1 the one before.
    StepWindow(MessageKey, i64),
    /// Choose where to write an account's mail as an Outlook data file (a new one, by Save as).
    ExportDataFile(String),
    /// Choose an Outlook data file already there to add an account's mail to (by Open).
    AddToDataFile(String),
    /// Show a folder in the system's file manager.
    OpenFolder(PathBuf),
    /// Choose a folder to move Quatrelle's data into (at the next start).
    MoveDataFolder,
    /// Forget a move asked for.
    CancelDataMove,
    /// Say why something can't be done now, as a command's refusal is said (a message whose
    /// text came first: its attachments are still coming).
    Refuse(String),
    /// What a Teams conversation's box asks of the window: the file dialog, the clipboard's picture.
    Teams(conversations::TeamsAct),
}

/// Whether a Delete button pressed now deletes for good: with Shift held, as Shift+Delete does
/// and as in Outlook (upstream #495).
pub(crate) fn for_good(ui: &egui::Ui) -> bool {
    ui.input(|i| i.modifiers.shift_only())
}

impl Action {
    /// What a Delete button pressed now does: [`Action::DeleteMail`], for good with Shift held.
    /// Not the one a row shows under the pointer, where Shift selects.
    pub(crate) fn delete_mail(ui: &egui::Ui) -> Action {
        Action::DeleteMail { for_good: for_good(ui) }
    }
}
