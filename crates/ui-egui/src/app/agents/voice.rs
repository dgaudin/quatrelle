// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sound an agent asks to have sent in a Talk conversation (`talk.sendVoice`): copied off the
//! window's thread as it is asked for ([`hold_sound`]), the question waits for the copy, says its
//! size, and Allow sends that copy, whatever became of the agent's file since. Refused, taken back
//! or not sent, the copy goes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use quatrelle_engine::agents::{HeldSound, NotHeld, hold_sound};

use super::*;

/// A sound being copied, or copied.
#[derive(Clone, Debug, Default)]
pub(crate) struct Held {
    made: Arc<OnceLock<Result<HeldSound, NotHeld>>>,
    /// Set once it's no longer wanted.
    cancelled: Arc<AtomicBool>,
}

impl Held {
    /// The copy is being made.
    pub(super) fn pending(&self) -> bool {
        self.made.get().is_none()
    }

    /// The copy, once it is made: why not, when it can't be, or when it isn't what was copied any
    /// more.
    pub(crate) fn made(&self) -> Option<Result<&HeldSound, NotHeld>> {
        Some(match self.made.get()? {
            Ok(h) if h.unchanged() => Ok(h),
            Ok(_) => Err(NotHeld::Unreadable),
            Err(why) => Err(*why),
        })
    }

    /// Not to be sent: the copy goes, or won't be kept.
    pub(super) fn stop(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(Ok(h)) = self.made.get() {
            h.let_go();
        }
    }
}

impl MailApp {
    /// The sound `command` with `params` would send, being copied; none for another command.
    pub(super) fn held_sound(&mut self, command: &str, params: &Value) -> Option<Held> {
        if command != "talk.sendVoice" {
            return None;
        }
        let path = params.get("path").and_then(Value::as_str)?.to_string();
        let held = Held::default();
        let (made, cancelled) = (held.made.clone(), held.cancelled.clone());
        let run = Box::new(move || {
            if cancelled.load(Ordering::SeqCst) {
                return;
            }
            let copy = hold_sound(&path);
            let _ = made.set(copy);
            // Let go meanwhile: whoever did found no copy to delete.
            if cancelled.load(Ordering::SeqCst)
                && let Some(Ok(h)) = made.get()
            {
                h.let_go();
            }
        });
        let work = crate::Work { run, cancelled: held.cancelled.clone(), first: true };
        if let Err(work) = self.services.background(crate::Lane::Finding, work) {
            (work.run)();
        }
        Some(held)
    }

    /// `command` run for an agent as the user was asked about it: a sound is the copy `held`.
    pub(super) fn agent_run_asked(&mut self, command: &str, params: &Value, held: Option<Held>) -> Result<Value, String> {
        let Some(held) = held else { return self.agent_run(command, params) };
        let mut params = params.clone();
        let copy = held.made().and_then(Result::ok).map(|h| h.path().to_string());
        if let (Some(o), Some(copy)) = (params.as_object_mut(), copy) {
            o.insert("path".into(), Value::String(copy));
        }
        let ran = self.agent_run(command, &params);
        if ran.is_err() {
            held.stop();
        }
        ran
    }
}
