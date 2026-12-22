// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Quatrelle closed while a voice message goes, or is kept and wasn't sent: it is asked
//! first, as for a message on its way, and what would be lost is named; closing anyway is the user's
//! word that it goes.

use quatrelle_engine::model::pim::talk::VOICE_KEPT;

use super::*;

const KEPT: &str =
    "Voice messages not sent: 1 (Agenda). Closing Quatrelle deletes them: cancel and send them from their conversation, or close anyway.";
const GOING: &str = "Voice messages still being sent: 1. They may not go if Quatrelle closes now: wait a moment, or close anyway.";

/// The window's close button: whether the close went ahead, and what the window asks.
fn close(r: &mut Rig) -> (bool, Vec<String>) {
    let viewport = egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() };
    let input = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, r.size)),
        viewports: std::iter::once((egui::ViewportId::ROOT, viewport)).collect(),
        ..Default::default()
    };
    let a = &mut r.a;
    let mut out = r.ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let told = out.viewport_output.remove(&egui::ViewportId::ROOT).map(|v| v.commands).unwrap_or_default();
    (!told.contains(&egui::ViewportCommand::CancelClose), r.texts())
}

fn asks(seen: &[String], what: &str) -> bool {
    seen.iter().any(|t| t == what)
}

/// Nothing recorded, nothing asked. Recorded and not sent, or refused by the server: asked, Cancel
/// keeps it, and it is asked again the next time.
#[test]
fn a_voice_message_not_sent_is_said_before_quatrelle_closes() {
    let mut r = Rig::new("talk-close-kept", vec![]);
    assert!(close(&mut r).0, "nothing to lose");
    r.record(2_000);
    r.click("Stop");
    let (closed, seen) = close(&mut r);
    assert!(!closed && asks(&seen, "Close Quatrelle?") && asks(&seen, KEPT), "{seen:?}");
    r.click("Cancel");
    assert!(r.a.ui.dialog.is_none() && r.kept().len() == 1 && r.file.exists());
    r.click("Send");
    r.went(1, Some(VOICE_KEPT));
    // From another conversation, which doesn't show it: its own is named.
    open(&mut r.a, "r2");
    r.frames(1);
    let (closed, seen) = close(&mut r);
    assert!(!closed && asks(&seen, KEPT), "{seen:?}");
    r.click("Close anyway");
    let (closed, _) = close(&mut r);
    assert!(closed, "the user's word: asked once");
}

/// Still going: it may not arrive. Once the server has it, nothing is asked.
#[test]
fn a_voice_message_on_its_way_is_said_before_quatrelle_closes() {
    let mut r = Rig::new("talk-close-going", vec![]);
    r.record(2_000);
    r.click("Stop");
    r.click("Send");
    let (closed, seen) = close(&mut r);
    assert!(!closed && asks(&seen, GOING) && !seen.iter().any(|t| t.starts_with("Voice messages not sent")), "{seen:?}");
    r.click("Cancel");
    r.went(1, None);
    assert!(close(&mut r).0);
}

/// Closed while recording: the microphone closes, and what was said is asked about.
#[test]
fn closing_while_recording_asks_too() {
    let mut r = Rig::new("talk-close-recording", vec![]);
    r.record(3_000);
    let (closed, seen) = close(&mut r);
    assert!(!closed && !r.sound.listening() && asks(&seen, KEPT), "{seen:?}");
    assert_eq!(r.kept(), [(row_id("sample", "r1"), Stage::Ready)]);
}

/// A message being written is asked about first; saved or not, the voice message still is after, for
/// no draft keeps it.
#[test]
fn a_voice_message_is_said_after_the_messages_being_written() {
    for answer in ["Save", "Don't save"] {
        let mut r = Rig::new("talk-close-written", vec![]);
        r.record(2_000);
        r.click("Stop");
        r.a.run("mail.new", json!({}));
        r.a.run("compose.update", json!({"subject": "Half written"}));
        r.a.session.module = quatrelle_engine::Module::Talk;
        r.frames(2);
        let (closed, seen) = close(&mut r);
        assert!(!closed && asks(&seen, "Save the message you're writing?") && !asks(&seen, KEPT), "{seen:?}");
        r.click(answer);
        assert!(r.sees(KEPT), "{answer}: {:?}", r.texts());
        r.click("Close anyway");
        assert!(close(&mut r).0, "{answer}");
    }
}
