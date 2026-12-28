// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What the dialogs' kinds say of themselves: which are alerts, where they show, and where a
//! refused submit puts its error (`impl Dialog` continued from `dialogs.rs`).

use super::*;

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
                    | Dialog::TrustLists { .. }
                    | Dialog::ConfirmDeleteServerRule { .. }
                    | Dialog::ConfirmDeleteTask { .. }
                    | Dialog::TalkEndPoll(_)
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
                    | Dialog::Again(_)
                    | Dialog::RuleAsk(_)
                    | Dialog::RiskyAttachment { .. }
                    | Dialog::RiskyComposeAttachment { .. }
                    | Dialog::RiskyItemFile { .. }
            )
    }

    /// A question asked as Quatrelle closes.
    pub fn about_closing(&self) -> bool {
        matches!(self, Dialog::SaveOnClose(_) | Dialog::LostOnClose { .. } | Dialog::UpdateOnClose(_) | Dialog::EmptyOnClose(_))
    }

    /// Whether this is the list `d` was opened from, back once `d` is done with (upstream #492):
    /// Rules, for one of its rules or a question about one; a folder's Properties, for the sizes
    /// asked for there.
    pub(crate) fn lists(&self, d: &Dialog) -> bool {
        match self {
            Dialog::Rules => {
                matches!(
                    d,
                    Dialog::EditRule(_)
                        | Dialog::RuleAsk(_)
                        | Dialog::ConfirmDeleteServerRule { back: true, .. }
                        | Dialog::ReplaceOutlookRules { back: true, .. }
                )
            }
            Dialog::Formatting => matches!(d, Dialog::EditFormat(_)),
            Dialog::FolderProperties { .. } => matches!(d, Dialog::FolderSize { .. }),
            _ => false,
        }
    }

    /// One only to look at, put away by a click beside it as well; any other keeps what's in it
    /// until Escape or one of its buttons.
    pub fn closes_on_a_click_beside(&self) -> bool {
        matches!(self, Dialog::Preview { .. } | Dialog::Colleague(_) | Dialog::PicturePreview { .. } | Dialog::TalkVoters(_) | Dialog::Shortcuts(_))
    }

    /// A dialog that acts on the message it was opened for: from a message's own window, it shows
    /// there and acts on that window's message (the main window's selection left as it is).
    pub fn for_message_window(&self) -> bool {
        matches!(
            self,
            Dialog::MoveTo { .. }
                | Dialog::ConfirmDelete { .. }
                | Dialog::TrustLists { .. }
                | Dialog::NewCategory { .. }
                | Dialog::QuickStep(_)
                | Dialog::Preview { .. }
                | Dialog::RiskyAttachment { .. }
                | Dialog::AnswerNote(_)
                | Dialog::ProposeTime(_)
                | Dialog::ForwardMeeting(_)
                | Dialog::AcceptProposal(_)
                | Dialog::Again(_)
                | Dialog::Colleague(_)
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
                | Dialog::Merge(_)
                | Dialog::NoAttachment
                | Dialog::Spelling(_)
                | Dialog::WordCount(..)
                | Dialog::Templates(_)
                | Dialog::Properties(_)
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
            | Dialog::RenameAccount { error, .. }
            | Dialog::MoveFolder { error, .. }
            | Dialog::DeleteFolder { error, .. }
            | Dialog::TalkNew { error, .. }
            | Dialog::NewCategory { error, .. } => *error = Some(e),
            Dialog::TalkStatus(b) => b.error = Some(e),
            Dialog::TalkPoll(f) => f.error = Some(e),
            Dialog::TalkThread(f) => f.error = Some(e),
            Dialog::TalkMembers(f) => f.error = Some(e),
            Dialog::TalkRules(f) => f.error = Some(e),
            Dialog::TalkLater(f) => f.error = Some(e),
            Dialog::TalkEntering(f) => f.error = Some(e),
            Dialog::EditRule(f) => f.error = Some(e),
            Dialog::EditFormat(f) => f.error = Some(e),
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
            Dialog::ForwardMeeting(f) => f.error = Some(e),
            Dialog::Group(f) => f.error = Some(e),
            Dialog::AnswerNote(f) => f.error = Some(e),
            Dialog::ProposeTime(f) => f.error = Some(e),
            Dialog::AcceptProposal(f) => f.error = Some(e),
            Dialog::Permissions(f) => f.error = Some(e),
            Dialog::Delegates(f) => f.error = Some(e),
            Dialog::Subscriptions(f) => f.error = Some(e),
            Dialog::Share(f) => f.error = Some(e),
            Dialog::CalendarChange(f) => f.error = Some(e),
            Dialog::CalendarGroupChange(f) => f.error = Some(e),
            Dialog::BookChange(f) => f.error = Some(e),
            Dialog::TaskListChange(f) => f.error = Some(e),
            Dialog::SendCalendar(f) => f.error = Some(e),
            Dialog::CopyCalendar(f) => f.error = Some(e),
            Dialog::SaveView(f) => f.error = Some(e),
            Dialog::Templates(f) => f.error = Some(e),
            Dialog::Signature(f) => f.error = Some(e),
            Dialog::CloudFiles(f) => f.error = Some(e),
            Dialog::LinkRights(f) => f.error = Some(e),
            Dialog::SubscribeCalendar { error, .. } | Dialog::OpenSharedMailbox { error, .. } => *error = Some(e),
            _ => return false,
        }
        true
    }
}
