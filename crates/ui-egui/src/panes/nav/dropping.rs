// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What is dropped on the folder pane's rows.

/// What was dropped on `resp`, if it is a `T`. egui's `dnd_release_payload::<T>()` takes the
/// payload before it tries the type, so asking for the wrong one loses the drop for the right
/// one: every drop in this pane asks through here.
pub(super) fn dropped<T: std::any::Any + Send + Sync>(resp: &egui::Response) -> Option<std::sync::Arc<T>> {
    if egui::DragAndDrop::has_payload_of_type::<T>(&resp.ctx) { resp.dnd_release_payload::<T>() } else { None }
}
