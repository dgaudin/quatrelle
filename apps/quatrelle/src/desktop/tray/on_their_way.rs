// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The notifications on their way to the desktop: given to a thread of their own, not up yet. One
//! taken back meanwhile (its mail was read, its account taken off, Quatrelle closes) isn't in the
//! list of those up: it's noted here, for the thread to take it back as it comes, or not show it.

/// Those on their way, in the order they left.
#[derive(Default)]
pub(super) struct OnTheirWay {
    next: u64,
    list: Vec<Leaving>,
}

struct Leaving {
    number: u64,
    /// The account whose mail it's about; none when it isn't about mail.
    mail: Option<String>,
    taken_back: bool,
}

impl OnTheirWay {
    /// One leaves: its number here.
    pub(super) fn leaves(&mut self, mail: Option<String>) -> u64 {
        self.next = self.next.wrapping_add(1);
        self.list.push(Leaving { number: self.next, mail, taken_back: false });
        self.next
    }

    /// `number` has come, or won't: whether it's still wanted. (False once it was said to have.)
    pub(super) fn comes(&mut self, number: u64) -> bool {
        match self.list.iter().position(|l| l.number == number) {
            Some(at) => !self.list.remove(at).taken_back,
            None => false,
        }
    }

    /// Those `which` says, by the account whose mail they're about, aren't wanted any more.
    pub(super) fn take_back(&mut self, which: impl Fn(Option<&str>) -> bool) {
        for l in self.list.iter_mut().filter(|l| which(l.mail.as_deref())) {
            l.taken_back = true;
        }
    }

    pub(super) fn any(&self) -> bool {
        !self.list.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_those_taken_back_on_their_way_arent_wanted() {
        let mut way = OnTheirWay::default();
        let [a, b, other] = [Some("a"), Some("b"), None].map(|m| way.leaves(m.map(str::to_string)));
        way.take_back(|mail| mail == Some("a"));
        assert!(!way.comes(a) && way.comes(b) && !way.comes(b), "each said once");
        let late = way.leaves(Some("a".into()));
        way.take_back(|mail| mail.is_none());
        assert!(!way.comes(other) && way.any());
        assert!(way.comes(late), "left since");
        assert!(!way.any());
    }
}
