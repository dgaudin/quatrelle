// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Nextcloud Talk message's text as the common chat text. Talk writes `{key}` where an object
//! stands (a person mentioned, a shared file…) and sends the objects beside the text; the text may
//! be Markdown. All of it comes from strangers: nothing is read as HTML, only `http` and `https`
//! addresses become links, the text and the objects read are capped, and every name is brought
//! to one line. Never a panic.

use quatrelle_model::pim::talk::{MAX_OBJECTS, MAX_TEXT, POLL_QUESTION, RichObject, poll_number, preview_of};
use quatrelle_model::pim::teams::{Attachment, Block, BlockKind, ChatText, Mention, Run, is_bidi, one_line, short_line};

/// Most mentions kept; the ones after are shown as their plain name.
const MAX_MENTIONS: usize = 256;
/// Longest `{key}` between the braces, in characters.
const MAX_KEY: usize = 128;
/// Longest address kept, in characters.
const MAX_URL: usize = 2_000;
/// Deepest list.
const MAX_DEPTH: u8 = 8;
/// Longest path or link of a shared file kept, in characters.
const MAX_PATH: usize = 1_024;

/// The type of an object that is a poll.
pub const POLL: &str = "talk-poll";

/// A Talk message read: its text, the mentions in it (each run's `mention` is one's `id`) and the
/// files and polls it shares (one for each, however often the text names it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkText {
    pub body: ChatText,
    pub mentions: Vec<Mention>,
    pub files: Vec<Attachment>,
}

/// `message` with its `objects` read as a chat text; `markdown` when the room's messages are
/// written in Markdown.
pub fn talk_text(message: &str, objects: &[RichObject], markdown: bool) -> TalkText {
    let text: String = message
        .chars()
        .take(MAX_TEXT)
        .filter_map(|c| match c {
            '\n' => Some(c),
            '\t' => Some(' '),
            c if c.is_control() || is_bidi(c) => None,
            c => Some(c),
        })
        .collect();
    let mut reader = Reader { objects: &objects[..objects.len().min(MAX_OBJECTS)], mentions: Vec::new(), files: Vec::new(), shared: Vec::new() };
    let mut blocks = Vec::new();
    if markdown {
        reader.markdown(&text, &mut blocks);
    } else {
        for line in text.split('\n') {
            reader.push(&mut blocks, BlockKind::Paragraph, line, false);
        }
    }
    // A file the text doesn't name is a card all the same (Talk puts a caption in the text and the
    // file only beside it).
    for object in reader.objects {
        if object.kind == "file" && !one_line(&object.name).is_empty() {
            reader.share(object);
        }
    }
    TalkText { body: ChatText { blocks }, mentions: reader.mentions, files: reader.files }
}

struct Reader<'a> {
    objects: &'a [RichObject],
    mentions: Vec<Mention>,
    files: Vec<Attachment>,
    /// The keys of the objects already given as files or polls.
    shared: Vec<&'a str>,
}

/// The style a piece of text is read in.
#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
}

fn run(text: &str, style: Style) -> Run {
    Run { text: text.to_string(), bold: style.bold, italic: style.italic, ..Run::default() }
}

/// Adds `run`, joined to the last when they look the same.
fn add(runs: &mut Vec<Run>, run: Run) {
    if run.text.is_empty() {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.bold == run.bold
        && last.italic == run.italic
        && last.code == run.code
        && last.link == run.link
        && last.mention.is_none()
        && run.mention.is_none()
    {
        last.text.push_str(&run.text);
        return;
    }
    runs.push(run);
}

/// Whether a web address starts at `at`; the scheme's length when it does.
fn scheme_at(chars: &[char], at: usize) -> Option<usize> {
    for scheme in ["https://", "http://"] {
        let n = scheme.chars().count();
        let rest = chars.get(at..at.saturating_add(n))?;
        if rest.iter().zip(scheme.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b)) && chars.get(at + n).is_some_and(|c| !c.is_whitespace()) {
            return Some(n);
        }
    }
    None
}

/// Whether `url` is a web address a link may go to.
fn web_address(url: &str) -> bool {
    let chars: Vec<char> = url.chars().take(MAX_URL + 1).collect();
    chars.len() <= MAX_URL && scheme_at(&chars, 0).is_some() && chars.iter().all(|c| !c.is_whitespace() && !c.is_control() && !is_bidi(*c))
}

/// A path or address of a shared file, when it is a sane one.
fn kept(text: &Option<String>, web: bool) -> Option<String> {
    let text = text.as_deref()?;
    let ok = text.chars().count() <= MAX_PATH && !text.chars().any(|c| c.is_control() || is_bidi(c));
    (ok && (!web || web_address(text))).then(|| text.to_string())
}

/// Whether a file's type is a sound's (`audio/…`).
fn is_sound(mime: &str) -> bool {
    mime.split_once('/').is_some_and(|(kind, _)| kind.trim().eq_ignore_ascii_case("audio"))
}

impl<'a> Reader<'a> {
    fn push(&mut self, blocks: &mut Vec<Block>, kind: BlockKind, line: &str, md: bool) {
        if kind == BlockKind::Paragraph && self.is_card_only(line) {
            return;
        }
        let runs = self.inline(line, md);
        if !runs.is_empty() {
            blocks.push(Block { kind, runs });
        }
    }

    fn markdown(&mut self, text: &str, blocks: &mut Vec<Block>) {
        let mut fence: Option<Vec<&str>> = None;
        for line in text.split('\n') {
            if line.trim_start().starts_with("```") {
                match fence.take() {
                    Some(lines) => code(blocks, &lines),
                    None => fence = Some(Vec::new()),
                }
                continue;
            }
            if let Some(lines) = fence.as_mut() {
                lines.push(line);
                continue;
            }
            let indent = line.chars().take_while(|c| *c == ' ').count();
            let rest = line.trim_start_matches(' ');
            if indent < 4
                && let Some(quoted) = rest.strip_prefix('>')
            {
                self.push(blocks, BlockKind::Quote, quoted.strip_prefix(' ').unwrap_or(quoted), true);
            } else if let Some((ordered, item)) = list_item(rest) {
                let depth = u8::try_from(indent / 2 + 1).unwrap_or(MAX_DEPTH).min(MAX_DEPTH);
                self.push(blocks, BlockKind::Item { ordered, depth }, item, true);
            } else {
                self.push(blocks, BlockKind::Paragraph, line, true);
            }
        }
        if let Some(lines) = fence {
            code(blocks, &lines);
        }
    }

    /// The object a `{key}` names, when there is one worth showing.
    fn object(&self, key: &str) -> Option<&'a RichObject> {
        let objects = self.objects;
        objects.iter().find(|o| o.key == key && !one_line(&o.name).is_empty())
    }

    /// Whether `line` is only the marker of a file or a poll that is, or now becomes, a card: the
    /// card says it, the text has no line for it.
    fn is_card_only(&mut self, line: &str) -> bool {
        let Some(key) = line.trim().strip_prefix('{').and_then(|l| l.strip_suffix('}')) else { return false };
        match self.object(key) {
            Some(object) if object.kind == "file" || object.kind == POLL => self.share(object),
            _ => false,
        }
    }

    /// The file or the poll `object` as what the message shares, once; whether it is so (made now or
    /// before). A poll without a plain number can't be asked for: it stays its name.
    fn share(&mut self, object: &'a RichObject) -> bool {
        if self.shared.contains(&object.key.as_str()) {
            return true;
        }
        if self.files.len() >= MAX_OBJECTS {
            return false;
        }
        if object.kind == POLL {
            if poll_number(&object.id).is_none() {
                return false;
            }
            self.shared.push(&object.key);
            self.files.push(Attachment::Poll { id: object.id.clone(), question: short_line(&object.name, POLL_QUESTION) });
            return true;
        }
        self.shared.push(&object.key);
        self.files.push(Attachment::Shared {
            id: object.id.clone(),
            name: one_line(&object.name),
            path: kept(&object.path, false),
            link: kept(&object.link, true),
            size: object.size,
            mime: object.mime.clone().filter(|m| m.chars().count() <= 255 && !m.chars().any(char::is_control)),
            preview: preview_of(object),
            audio: object.mime.as_deref().is_some_and(is_sound),
            // Said by the message's own type (`chat/messages.rs`).
            voice: false,
            no_save: object.no_save,
        });
        true
    }

    /// The run an object stands for; a file or a poll is also shared.
    fn object_run(&mut self, object: &'a RichObject, style: Style) -> Run {
        let name = one_line(&object.name);
        let people = ["user", "guest", "user-group", "group", "call", "federated_user", "federated-user"];
        if people.contains(&object.kind.as_str()) && self.mentions.len() < MAX_MENTIONS {
            let id = u32::try_from(self.mentions.len()).unwrap_or(u32::MAX);
            let text = if name.starts_with('@') { name } else { format!("@{name}") };
            self.mentions.push(Mention { id, text: text.clone(), user_id: Some(object.id.clone()).filter(|i| !i.is_empty()) });
            return Run { mention: Some(id), ..run(&text, style) };
        }
        if object.kind == "file" || object.kind == POLL {
            self.share(object);
        }
        run(&name, style)
    }

    /// One line's runs.
    fn inline(&mut self, line: &str, md: bool) -> Vec<Run> {
        let chars: Vec<char> = line.chars().collect();
        let mut runs: Vec<Run> = Vec::new();
        let mut buf = String::new();
        let mut style = Style::default();
        let mut i = 0usize;
        macro_rules! flush {
            () => {
                if !buf.is_empty() {
                    add(&mut runs, run(&buf, style));
                    buf.clear();
                }
            };
        }
        while let Some(&c) = chars.get(i) {
            let prev = i.checked_sub(1).and_then(|p| chars.get(p)).copied();
            if c == '{'
                && let Some(len) = chars.get(i + 1..).and_then(|r| r.iter().take(MAX_KEY + 1).position(|x| *x == '}'))
                && len > 0
            {
                let key: String = chars[i + 1..i + 1 + len].iter().collect();
                if !key.chars().any(|k| k.is_whitespace() || k == '{')
                    && let Some(object) = self.object(&key)
                {
                    flush!();
                    let made = self.object_run(object, style);
                    add(&mut runs, made);
                    i += len + 2;
                    continue;
                }
            }
            if md
                && c == '`'
                && let Some(end) = chars.get(i + 1..).and_then(|r| r.iter().position(|x| *x == '`'))
                && end > 0
            {
                flush!();
                let text: String = chars[i + 1..i + 1 + end].iter().collect();
                add(&mut runs, Run { code: true, ..run(&text, style) });
                i += end + 2;
                continue;
            }
            if md
                && c == '['
                && let Some((label, url, next)) = link_at(&chars, i)
            {
                flush!();
                add(&mut runs, Run { link: Some(url), ..run(&label, style) });
                i = next;
                continue;
            }
            if (c == 'h' || c == 'H')
                && !prev.is_some_and(char::is_alphanumeric)
                && let Some(n) = scheme_at(&chars, i)
            {
                let mut end = i + n;
                while chars.get(end).is_some_and(|x| !x.is_whitespace() && *x != '<' && *x != '>') && end - i < MAX_URL {
                    end += 1;
                }
                while end > i + n && chars.get(end - 1).is_some_and(|x| ".,;:!?)'\"*_".contains(*x)) {
                    end -= 1;
                }
                if end > i + n {
                    flush!();
                    let url: String = chars[i..end].iter().collect();
                    add(&mut runs, Run { link: Some(url.clone()), ..run(&url, style) });
                    i = end;
                    continue;
                }
            }
            if md && (c == '*' || c == '_') {
                let n = if chars.get(i + 1) == Some(&c) { 2 } else { 1 };
                let after = chars.get(i + n).copied();
                let active = if n == 2 { style.bold } else { style.italic };
                let opens = !active
                    && after.is_some_and(|a| !a.is_whitespace())
                    && (c == '*' || !prev.is_some_and(char::is_alphanumeric))
                    && chars.get(i + n..).is_some_and(|r| r.windows(n).any(|w| w.iter().all(|x| *x == c)));
                let closes = active && prev.is_some_and(|p| !p.is_whitespace()) && (c == '*' || !after.is_some_and(char::is_alphanumeric));
                if opens || closes {
                    flush!();
                    if n == 2 {
                        style.bold = !style.bold;
                    } else {
                        style.italic = !style.italic;
                    }
                } else {
                    buf.extend(std::iter::repeat_n(c, n));
                }
                i += n;
                continue;
            }
            buf.push(c);
            i += 1;
        }
        flush!();
        runs
    }
}

/// A code block's lines as one block.
fn code(blocks: &mut Vec<Block>, lines: &[&str]) {
    let text = lines.join("\n");
    if !text.trim().is_empty() {
        blocks.push(Block { kind: BlockKind::Code, runs: vec![Run { code: true, ..run(&text, Style::default()) }] });
    }
}

/// A list item's text (and whether it is numbered), when `line` starts one.
fn list_item(line: &str) -> Option<(bool, &str)> {
    for mark in ["- ", "* ", "+ "] {
        if let Some(item) = line.strip_prefix(mark) {
            return Some((false, item));
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        return line.get(digits..)?.strip_prefix(". ").map(|item| (true, item));
    }
    None
}

/// `[label](address)` at `at`: the label, the web address and where the text goes on.
fn link_at(chars: &[char], at: usize) -> Option<(String, String, usize)> {
    let close = chars.get(at + 1..)?.iter().take(MAX_URL).position(|c| *c == ']')? + at + 1;
    if close == at + 1 || chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let mut depth = 1u32;
    let mut end = close + 2;
    while let Some(c) = chars.get(end) {
        if end - close > MAX_URL {
            return None;
        }
        match c {
            '(' => depth = depth.saturating_add(1),
            ')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        end += 1;
    }
    chars.get(end)?;
    let url: String = chars[close + 2..end].iter().collect();
    let label: String = chars[at + 1..close].iter().collect();
    (web_address(&url) && !label.contains('[')).then_some((label, url, end + 1))
}

#[cfg(test)]
mod tests;
