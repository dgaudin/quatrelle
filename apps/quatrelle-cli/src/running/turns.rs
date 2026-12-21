// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The changes to a server's rules a `run` hands to the pool, followed in turn: an account's
//! server answers them in the order they went (each by the list read back after it), so an
//! answer is the oldest one's still out. A command's change isn't answered by one that went
//! before it — a rule the session sent again on connecting —, whose success ended the wait
//! though the command's own change was refused after it.

use quatrelle_engine::model::{Event, Job};

use super::{Waiting, answer};

/// Whether `j` changes a server's rules (answered by the list read back after it).
fn changes_rules(j: &Job) -> bool {
    matches!(j, Job::SetServerRules { .. } | Job::SetServerRuleEnabled { .. } | Job::SetServerRule { .. } | Job::DeleteServerRule { .. })
}

/// The rule changes handed to the pool and not answered yet, in the order they went: each one's
/// account, and the number of the job a command waits on it with (`None`: one the session
/// queued, nobody waits on).
#[derive(Default)]
pub(super) struct RuleTurns(Vec<(String, Option<usize>)>);

impl RuleTurns {
    /// `j` handed to the pool; `waiting`, the number of the job waiting on it.
    pub(super) fn sent(&mut self, j: &Job, waiting: Option<usize>) {
        if changes_rules(j) {
            self.0.push((j.account().to_string(), waiting));
        }
    }

    /// The change `e` answers, when it's a change's answer (`read: false`) and one of its
    /// account's is out: `Some(n)`, the job waiting on it; `Some(None)`, one nobody waits on.
    /// Each answer comes in from the pool once, and is looked at here then.
    pub(super) fn answered(&mut self, e: &Event) -> Option<Option<usize>> {
        let Event::ServerRules { account, read: false, .. } = e else { return None };
        let i = self.0.iter().position(|(a, _)| a == account)?;
        Some(self.0.remove(i).1)
    }
}

/// The jobs waiting that `e` answers, taken out of `waiting`; those it says weren't done go into
/// `undone`, with why. `turn` is the rule change `e` answers ([`RuleTurns::answered`]), which
/// answers no other; `failed`, an account that won't come online, and why.
pub(super) fn settle(
    waiting: &mut Vec<Waiting>,
    e: &Event,
    turn: Option<Option<usize>>,
    failed: Option<&(String, String)>,
    undone: &mut Vec<(String, &'static str, String)>,
) {
    let mut i = 0;
    while let Some(w) = waiting.get(i) {
        let answered = match turn {
            Some(n) if changes_rules(&w.job) => answer(&w.job, e).filter(|_| n == Some(w.number)),
            _ => answer(&w.job, e),
        };
        let outcome = answered.or_else(|| failed.filter(|(a, _)| *a == w.account).map(|(_, why)| Err(why.clone())));
        match outcome {
            Some(r) => {
                let w = waiting.remove(i);
                if let Err(why) = r {
                    undone.push((w.account, w.what, why));
                }
            }
            None => i += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> Job {
        Job::SetServerRules { account: "a1".into(), rules: Vec::new(), delete: Vec::new(), categories: Vec::new() }
    }

    fn rules_read(account: &str, read: bool, error: Option<&str>) -> Event {
        Event::ServerRules {
            account: account.into(),
            ids: Vec::new(),
            others: Vec::new(),
            cleared: Vec::new(),
            error: error.map(str::to_string),
            watch: Vec::new(),
            read,
        }
    }

    /// The session sends a rule again on connecting, then the command's change goes: the first
    /// answer (the rule made) isn't the command's; the second, refused, is, and the command's job
    /// isn't done, with what the server said of the rule. Neither a read nor another account's
    /// answer is a turn.
    #[test]
    fn a_rules_change_is_answered_by_its_own_answer_not_one_before_it() {
        let mut turns = RuleTurns::default();
        turns.sent(&set(), None);
        turns.sent(&Job::SyncAll { account: "a1".into() }, None);
        turns.sent(&set(), Some(4));
        let mut waiting = vec![Waiting { job: set(), account: "a1".into(), what: "the server's rules", number: 4 }];
        let mut undone = Vec::new();
        for e in [rules_read("a1", true, None), rules_read("a2", false, None)] {
            let turn = turns.answered(&e);
            assert_eq!(turn, None, "{e:?}");
            settle(&mut waiting, &e, turn, None, &mut undone);
        }
        assert_eq!(waiting.len(), 1, "a read isn't a change's answer");
        let made = rules_read("a1", false, None);
        let turn = turns.answered(&made);
        assert_eq!(turn, Some(None));
        settle(&mut waiting, &made, turn, None, &mut undone);
        assert_eq!(waiting.len(), 1, "not answered by the change before it");
        let why = "the server refused: The rule operations aren't valid. (ErrorInboxRulesValidationError): \"Invoices\": RuleId RuleNotFound";
        let refused = rules_read("a1", false, Some(why));
        let turn = turns.answered(&refused);
        assert_eq!(turn, Some(Some(4)));
        settle(&mut waiting, &refused, turn, None, &mut undone);
        assert!(waiting.is_empty());
        assert_eq!(undone, vec![("a1".to_string(), "the server's rules", why.to_string())], "not done, with why");
        assert_eq!(turns.answered(&refused), None, "nothing else out");
    }
}
