// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A named signature in a message being written: put in as the message starts, and changed for
//! another, or taken out, where it stands by then. The one there is found even when the text
//! around it was changed, or the signature itself by hand ([`mime::rich::signatures::place`]),
//! and never in the original quoted under a reply, which may have the same words. What stood
//! there can be put back whole ([`SignatureState`], the window's Undo). Where nobody looks at the
//! message (a command, one behind given another account), only the signature's own words in its own
//! place are taken for it ([`Eyes`]).

use std::ops::Range;

use mime::rich::signatures::{NamedSignature, place, placed, stands};
use mime::rich::{self, Styles};

use super::super::reminder::quote_header;
use super::*;

/// Where a signature goes in a message that has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    /// At this character, on a line of its own (`None`: after what's written).
    At(Option<usize>),
    /// Where a message starts with one: under a new message's text, above a reply's.
    Start,
}

/// Whether the person sees a signature changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Eyes {
    /// Chosen from the menu, the message on screen, with Undo: one changed by hand is found too.
    On,
    /// A command's, or another account's for a message that may not even be on screen: words that
    /// are only like the signature are the person's, and stay.
    Off,
}

/// A message's signature and what it's made of, apart from its text: put back with the text
/// that had it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignatureState {
    signature: String,
    id: String,
    html: String,
    tag: String,
    /// The pictures it alone showed.
    pictures: Vec<mime::InlinePicture>,
}

/// `sig` as it goes into a message: its text and look, or, written in HTML, the mark it stands
/// on; after a `-- ` line with `dashes`.
fn block(sig: &NamedSignature, dashes: bool) -> (String, Styles) {
    let mut text = if dashes { "-- \n".to_string() } else { String::new() };
    let mut styles = Styles::plain(&text);
    if sig.is_html() {
        let mark = rich::SIGNATURE.to_string();
        rich::append(&mut text, &mut styles, &mark, &Styles::plain(&mark));
    } else {
        rich::append(&mut text, &mut styles, sig.text.trim_end(), &sig.styles);
    }
    (text, styles)
}

/// Characters of the first `b` bytes of `text`.
fn chars_to(text: &str, b: usize) -> usize {
    text.get(..b).unwrap_or(text).chars().count()
}

impl Compose {
    /// How much of the text (characters) is the person's own: up to the original quoted in it,
    /// with the line over it.
    fn own_end(&self, words: &mime::QuoteWords) -> usize {
        let all = self.body.chars().count();
        let header = quote_header(&self.body, words).or_else(|| quote_header(&self.body, &mime::QuoteWords::default()));
        let at = match header {
            Some((b, ..)) => chars_to(&self.body, b),
            // A reply whose header isn't one known (another language's): from the line over it.
            None if self.mode.is_some() => {
                // The person's own line across the text has no such lines under it.
                let lines: Vec<&str> = self.body.split('\n').collect();
                let says = |n: usize| lines.get(n).is_some_and(|l| l.contains(':'));
                let over = |n: &usize| self.styles.para(*n).rule && says(n.saturating_add(1)) && says(n.saturating_add(2));
                let Some(line) = (0..lines.len()).find(over) else { return all };
                return lines.iter().take(line).map(|l| l.chars().count().saturating_add(1)).sum();
            }
            None => return all,
        };
        // The rule over it, an empty line, is the quote's.
        let line = self.body.chars().take(at).filter(|c| *c == '\n').count();
        if line > 0 && self.styles.para(line.saturating_sub(1)).rule { at.saturating_sub(1) } else { at }
    }

    /// Where its signature stands (characters), if it's still there: as it was put in, or
    /// changed by hand when the person looks (`eyes`).
    fn signature_place(&self, words: &mime::QuoteWords, eyes: Eyes) -> Option<Range<usize>> {
        let end = self.own_end(words);
        if let Some(at) = self.body.chars().take(end).position(|c| c == rich::SIGNATURE) {
            // One written in HTML stands on its mark, the `-- ` line put before it with it.
            let before: String = self.body.chars().take(at).collect();
            let dashes = if self.signature.starts_with("-- \n") && before.ends_with("-- \n") { 4 } else { 0 };
            return Some(at.saturating_sub(dashes)..at.saturating_add(1));
        }
        if self.signature.contains(rich::SIGNATURE) {
            return None;
        }
        match eyes {
            Eyes::On => place(&self.body, &self.signature, end),
            Eyes::Off => placed(&self.body, &self.signature, end),
        }
    }

    /// Whether its signature is the one put in, untouched: a message given another account takes
    /// that one's. One changed since, or taken out, is the person's own.
    pub(in crate::session) fn signature_untouched(&self, words: &mime::QuoteWords) -> bool {
        self.signature.is_empty() || self.signature_place(words, Eyes::Off).is_some()
    }

    /// The named signature that stands in the message (its id; empty for one the list hasn't):
    /// none when it was taken out by hand.
    pub fn signature_there(&self, words: &mime::QuoteWords) -> Option<&str> {
        self.signature_place(words, Eyes::On).map(|_| self.signature_id.as_str())
    }

    /// The `cid:`s of the pictures its text and its signature show, and the original quoted under
    /// it (which may be the person's own mail, its signature's pictures under the same ids).
    fn shown_pictures(&self) -> HashSet<String> {
        let mut shown: HashSet<String> = rich::pictures(&self.body, &self.styles).into_iter().collect();
        if let Some(q) = &self.quote {
            shown.extend(q.given.iter().map(|(_, cid)| cid.clone()));
            shown.extend(self.inline.iter().filter(|p| names_picture(&q.html, &p.cid)).map(|p| p.cid.clone()));
        }
        if !self.signature_html.is_empty() {
            let named = |p: &&mime::InlinePicture| names_picture(&self.signature_html, &p.cid);
            shown.extend(self.inline.iter().filter(named).map(|p| p.cid.clone()));
        }
        shown
    }

    /// The pictures shown before (`were`) that nothing shows any more, taken out.
    fn drop_pictures(&mut self, were: &HashSet<String>) -> Vec<mime::InlinePicture> {
        let shown = self.shown_pictures();
        let (gone, kept) = std::mem::take(&mut self.inline).into_iter().partition(|p| were.contains(&p.cid) && !shown.contains(&p.cid));
        self.inline = kept;
        gone
    }

    fn take_signature(&mut self) -> SignatureState {
        SignatureState {
            signature: std::mem::take(&mut self.signature),
            id: std::mem::take(&mut self.signature_id),
            html: std::mem::take(&mut self.signature_html),
            tag: std::mem::take(&mut self.signature_tag),
            pictures: Vec::new(),
        }
    }

    /// The text (`text`, `styles`) of another time, and the signature it had then, put back;
    /// what stood there is returned, to be put back in turn.
    pub fn put_back(&mut self, text: String, styles: Styles, was: SignatureState) -> SignatureState {
        let were = self.shown_pictures();
        let mut now = self.take_signature();
        (self.body, self.styles) = (text, styles);
        (self.signature, self.signature_id, self.signature_html, self.signature_tag) = (was.signature, was.id, was.html, was.tag);
        add_pictures(self, was.pictures);
        now.pictures = self.drop_pictures(&were);
        now
    }

    /// Put `sig` in the place of the message's signature (`None`: nothing), or, when it has
    /// none, at `spot`. `salt` makes its pictures' ids its own.
    fn put_signature(&mut self, sig: Option<&NamedSignature>, spot: Spot, eyes: Eyes, dashes: bool, words: &mime::QuoteWords, salt: u64) -> Put {
        self.styles.fit(&self.body);
        let were = self.shown_pictures();
        let there = self.signature_place(words, eyes);
        let mut was = self.take_signature();
        let (text, styles) = sig.map(|s| block(s, dashes)).unwrap_or_default();
        let signature = text.clone();
        let (at, before, after) = match &there {
            Some(r) if sig.is_none() => (self.without_its_lines(r.clone(), words), "", ""),
            Some(r) => (r.clone(), "", ""),
            None if sig.is_none() => (0..0, "", ""),
            None => self.spot_for(spot, words),
        };
        let mut all = before.to_string();
        let mut all_styles = Styles::plain(before);
        rich::append(&mut all, &mut all_styles, &text, &styles);
        rich::append(&mut all, &mut all_styles, after, &Styles::plain(after));
        if let Some(sig) = sig {
            self.signature_html = sig.raw_html.clone();
            let pictures = self.own_cids(sig, &mut all_styles, &was.tag, salt);
            add_pictures(self, pictures);
            self.signature = signature;
            self.signature_id = sig.id.clone();
        }
        // The line it starts takes its layout, not that of the signature taken out.
        let line_start = at.start == 0 || self.body.chars().nth(at.start.saturating_sub(1)) == Some('\n');
        if line_start && !at.is_empty() {
            self.styles.relayout(&self.body, at.start..at.start, |p| *p = rich::Para::default());
        }
        rich::splice(&mut self.body, &mut self.styles, at.clone(), &all, &all_styles);
        was.pictures = self.drop_pictures(&were);
        let end = at.start.saturating_add(all.chars().count());
        Put { at: at.start..end, taken: at.len(), replaced: there.is_some() || sig.is_none(), leads: before == "\n\n", was }
    }

    /// The signature at `at` to be taken out: alone in the message, with the empty lines put in
    /// over it.
    fn without_its_lines(&self, at: Range<usize>, words: &mime::QuoteWords) -> Range<usize> {
        let own: Vec<char> = self.body.chars().take(self.own_end(words)).collect();
        let above = own.get(..at.start).unwrap_or_default();
        let below = own.get(at.end..).unwrap_or_default();
        if above.iter().chain(below).any(|c| !c.is_whitespace()) {
            return at;
        }
        let lines = above.iter().rev().take(2).take_while(|c| **c == '\n').count();
        at.start.saturating_sub(lines)..at.end
    }

    /// Where a signature goes in the message, which has none: the characters it takes the place
    /// of, and what goes before and after it.
    fn spot_for(&self, spot: Spot, words: &mime::QuoteWords) -> (Range<usize>, &'static str, &'static str) {
        let all = self.body.chars().count();
        let own = self.own_end(words);
        let quoted = own < all || self.mode.is_some();
        let nothing = self.body.chars().take(own).all(char::is_whitespace);
        let at = match spot {
            // With nothing written, where the message would have started with it.
            Spot::Start | Spot::At(_) if quoted && (nothing || spot == Spot::Start) => return (0..0, "\n\n", ""),
            _ if nothing => return (0..all, "\n\n", ""),
            Spot::Start => return (all..all, "\n\n", ""),
            Spot::At(Some(at)) => at.min(all),
            // After what's written: above the original quoted.
            Spot::At(None) if own < all => self.body.chars().take(own).collect::<String>().trim_end().chars().count(),
            Spot::At(None) => all,
        };
        let alone = at == 0 || self.body.chars().nth(at.saturating_sub(1)) == Some('\n');
        (at..at, if alone { "" } else { "\n" }, "\n")
    }

    /// The pictures of `sig` under `cid:`s of this message's own, named so in its HTML (put in
    /// the message already) and in `styles`: the window draws a picture once by its `cid:`, and
    /// two signatures' logos often have the same (#440). The tag the message had serves again
    /// unless another picture has it.
    fn own_cids(&mut self, sig: &NamedSignature, styles: &mut Styles, had: &str, salt: u64) -> Vec<mime::InlinePicture> {
        let mut tag = if had.is_empty() { format!("{salt:012x}") } else { had.to_string() };
        let taken = |c: &Compose, tag: &str| {
            sig.pictures.iter().any(|p| {
                let cid = rich::message_signature_cid(&p.cid, tag);
                c.inline.iter().any(|q| q.cid == cid && q.data != p.data)
            })
        };
        if !had.is_empty() && taken(self, &tag) {
            tag = format!("{:012x}", salt ^ 0xFFFF_FFFF_FFFF);
        }
        let mut out = Vec::with_capacity(sig.pictures.len());
        for p in &sig.pictures {
            let cid = rich::message_signature_cid(&p.cid, &tag);
            self.signature_html = rename_picture(&self.signature_html, &p.cid, &cid);
            for st in styles.palette.iter_mut().filter(|st| st.picture.as_deref() == Some(p.cid.as_str())) {
                st.picture = Some(cid.clone());
            }
            out.push(mime::InlinePicture { cid, ..p.clone() });
        }
        self.signature_tag = tag;
        out
    }
}

/// Where a signature was put ([`Compose::put_signature`]): its characters, how many went, in
/// place of the one there or not, whether it was put under empty lines to write on, and what
/// was there.
struct Put {
    at: Range<usize>,
    taken: usize,
    replaced: bool,
    leads: bool,
    was: SignatureState,
}

/// Where HTML names the picture `cid` (its whole id: one may start as another does): the bytes
/// of the id.
fn picture_names<'a>(html: &'a str, cid: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    let whole = |rest: &str| rest.chars().next().is_none_or(|c| matches!(c, '"' | '\'' | ')' | '&' | '>') || c.is_whitespace());
    html.match_indices("cid:").filter_map(move |(b, tag)| {
        let at = b.saturating_add(tag.len());
        let rest = html.get(at..)?.strip_prefix(cid)?;
        whole(rest).then(|| at..at.saturating_add(cid.len()))
    })
}

fn names_picture(html: &str, cid: &str) -> bool {
    picture_names(html, cid).next().is_some()
}

fn rename_picture(html: &str, cid: &str, to: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut from = 0usize;
    for r in picture_names(html, cid) {
        out.push_str(html.get(from..r.start).unwrap_or_default());
        out.push_str(to);
        from = r.end;
    }
    out.push_str(html.get(from..).unwrap_or_default());
    out
}

impl Session {
    /// The signature a message from `account` starts with (a new one, or a `reply`), as it goes
    /// in its text (empty: none), and which it is.
    pub(in crate::session) fn starting_signature(&self, account: &str, reply: bool) -> (String, String) {
        let Some(sig) = self.account_signature(account, reply) else { return Default::default() };
        (block(sig, self.prefs.signature_dashes).0, sig.id.clone())
    }

    /// The signature the message being made was started with, given its look (its text went in
    /// plain), or the HTML it stands for, and its pictures.
    pub(in crate::session) fn style_signature(&mut self) {
        let list = self.signatures();
        let salt = self.random() >> 16;
        let (dashes, words) = (self.prefs.signature_dashes, &self.quote_words);
        let Some(c) = self.compose.as_mut() else { return };
        let Some(sig) = by_id(&list, &c.signature_id).filter(|_| !c.signature.is_empty()) else { return };
        let (text, mut styles) = block(sig, dashes);
        let end = c.own_end(words);
        let Some(at) = stands(&c.body, &c.signature, end).filter(|_| text == c.signature) else { return };
        c.signature_html = sig.raw_html.clone();
        // Under their own ids, unless the original quoted has other pictures under them.
        let taken = |p: &mime::InlinePicture| c.inline.iter().any(|q| q.cid == p.cid && q.data != p.data);
        let pictures = if sig.pictures.iter().any(taken) { c.own_cids(sig, &mut styles, "", salt) } else { sig.pictures.clone() };
        c.styles.fit(&c.body);
        rich::splice(&mut c.body, &mut c.styles, at, &text, &styles);
        add_pictures(c, pictures);
    }

    /// The signature called `name` in the message being written (`None`: none), the cursor being
    /// at `at`: what `compose.insertSignature` answers, and what was there, for the window's Undo.
    pub fn change_signature(&mut self, name: Option<&str>, at: usize) -> Result<(serde_json::Value, SignatureState), CmdError> {
        let unknown = || CmdError::Params("no signature has that name".into());
        let sig = name.map(|n| self.signature_named(n).cloned().ok_or_else(unknown)).transpose()?;
        self.choose_signature(sig.as_ref(), Spot::At(Some(at)), Eyes::On)
    }

    /// Put `sig` in the message being written, in place of its signature (`None`: that one is
    /// taken out), else at `spot`. Answers where it went, where the cursor goes for one that was
    /// at `spot`, and what was there.
    pub(crate) fn choose_signature(
        &mut self,
        sig: Option<&NamedSignature>,
        spot: Spot,
        eyes: Eyes,
    ) -> Result<(serde_json::Value, SignatureState), CmdError> {
        let salt = self.random() >> 16;
        let (dashes, words) = (self.prefs.signature_dashes, &self.quote_words);
        let c = self.compose.as_mut().ok_or_else(|| CmdError::Disabled("no message is being written".into()))?;
        if c.sending {
            return Err(CmdError::Disabled("the message is being sent".into()));
        }
        let put = c.put_signature(sig, spot, eyes, dashes, words, salt);
        // The cursor stays where it was in the text. Put in at the cursor, it goes after it;
        // under empty lines, to the first one, to write there.
        let cursor = match spot {
            _ if !put.replaced && put.leads && put.at.start == 0 => 0,
            Spot::At(Some(x)) if put.replaced && x <= put.at.start => x,
            Spot::At(Some(x)) if put.replaced && x >= put.at.start.saturating_add(put.taken) => {
                x.saturating_sub(put.at.start.saturating_add(put.taken)).saturating_add(put.at.end)
            }
            _ => put.at.end,
        };
        let inserted = sig.is_some().then_some(put.at.start);
        let end = c.body.chars().count();
        Ok((serde_json::json!({"inserted": inserted, "end": put.at.end, "cursor": cursor.min(end)}), put.was))
    }

    /// A message opened again (a draft): which named signature stands in it, so that it can be
    /// changed for another. One written in HTML by its code, else the one whose words stand on
    /// lines of their own: the longest (one can begin as another does), the account's before the
    /// others.
    pub(in crate::session) fn recognise_signature(&self, c: &mut Compose) {
        if !c.signature_html.is_empty() {
            let text = |html: &str| signature_text(html);
            let mine = text(&c.signature_html);
            let same = self.signatures.iter().find(|s| s.is_html() && text(&s.raw_html) == mine);
            c.signature_id = same.map(|s| s.id.clone()).unwrap_or_default();
            return;
        }
        let own = c.own_end(&self.quote_words);
        let account = &c.account;
        let its = |id: &str| [false, true].into_iter().any(|reply| self.account_signature(account, reply).is_some_and(|s| s.id == id));
        let mut all: Vec<&NamedSignature> = self.signatures.iter().filter(|s| !s.is_html()).collect();
        all.sort_by_key(|s| (std::cmp::Reverse(s.text.trim_end().len()), !its(&s.id)));
        let found = all.into_iter().find_map(|s| stands(&c.body, &s.text, own).map(|r| (s.id.clone(), r)));
        let Some((id, mut at)) = found else { return };
        // The `-- ` line over it is part of it (its space may have gone on the way).
        let above: String = c.body.chars().take(at.start).collect();
        let dashes =
            ["-- \n", "--\n"].into_iter().find(|d| above.ends_with(d) && above.strip_suffix(d).is_some_and(|b| b.is_empty() || b.ends_with('\n')));
        at.start = at.start.saturating_sub(dashes.map_or(0, |d| d.chars().count()));
        c.signature = c.body.chars().skip(at.start).take(at.len()).collect();
        c.signature_id = id;
    }

    /// The HTML of `c`'s signature when it's one written in HTML that stands in the text as its
    /// words (a message kept by a version that put them there): it goes out in their place.
    pub(in crate::session) fn html_for_words(&self, c: &Compose) -> String {
        let own = |reply| self.account_signature(&c.account, reply);
        let sig = by_id(&self.signatures, &c.signature_id).or_else(|| own(c.mode.is_some())).or_else(|| own(c.mode.is_none()));
        let is = |s: &&NamedSignature| s.is_html() && [false, true].into_iter().any(|dashes| signature_block(&s.text, dashes) == c.signature);
        sig.filter(is).map(|s| s.raw_html.clone()).unwrap_or_default()
    }
}
