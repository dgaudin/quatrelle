// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Markdown pasted into a message: text that is plainly Markdown (a heading and a list, bold and
//! a link…) goes in formatted. pulldown-cmark reads it (CommonMark, with its tables and
//! strikethrough) and Quatrelle writes the HTML itself, which is then pasted the way HTML from
//! another program is ([`pasted_html`]): the editor's own styles and its cleaning apply.
//!
//! What is hostile in it: the clipboard's text, of any size and nesting, with raw HTML and links
//! to anything. Only [`MARKDOWN_MAX`] bytes of it are read, nesting past [`NESTING_MAX`] is read
//! flat, raw HTML is dropped (never written out), a picture is its description (nothing is
//! fetched), a link is kept only to `http`, `https` or `mailto`, and the reader runs behind
//! `catch_unwind`.

use super::*;
use pulldown_cmark::{Event, Options, Parser, Tag};

/// The most clipboard text read as Markdown, in bytes: past it, text is pasted as it is.
pub const MARKDOWN_MAX: usize = 256 * 1024;

/// The most HTML written of pasted Markdown, in bytes: past it, the text is pasted as it is.
pub const MARKDOWN_HTML_MAX: usize = 4 * MARKDOWN_MAX;

/// Lists, quotes and other boxes open one in another past which Markdown is read flat (their
/// text kept, their boxes not).
const NESTING_MAX: usize = 24;

/// The most table cells read as tables in one text, counting those pulldown-cmark fills in
/// (it pads every row to its header's width, up to a quarter of a million cells a table, all
/// built before the first is read): past it, tables are read as the text they are written as.
/// Real tables are far below it (a hundred rows of twenty columns are 2,100 cells).
const TABLE_CELLS_MAX: usize = 1 << 16;

/// Where a line starts in the HTML written for pasting, and how the editor lays it out: a list's
/// bullet or number, its indent, a quote. html2text keeps the character in the line, after its
/// own prefixes ("• ", "1. ", indents), which [`lay_out`] takes away with it.
const MARK_FIRST: u32 = 0xE040;
const MARK_LAST: u32 = 0xE06F;

/// Where a code block's line starts, after the line's own mark: its first line, the others. A
/// block's lines are laid out together ([`lay_out`]).
const CODE_FIRST: char = '\u{E038}';
const CODE_LINE: char = '\u{E039}';

/// Where a table's cell starts: `CELL_FIRST` plus 4 in its first row, plus its column's
/// alignment (0 as written, 1 left, 2 centred, 3 right). A table's rows are laid out together in
/// columns ([`lay_out`]).
const CELL_FIRST: u32 = 0xE030;
const CELL_LAST: u32 = 0xE037;

/// The marks Quatrelle's conversions put in text (`html.rs`, `fonts.rs`, `rules.rs` and the line
/// marks here): taken out of the clipboard's text, so none can be forged.
fn is_own_mark(c: char) -> bool {
    ('\u{E000}'..='\u{E06F}').contains(&c)
}

/// The first `max` bytes of `text`, cut at a character's edge.
pub(super) fn cut(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or("")
}

/// Whether `text` is plainly Markdown: at least two different signs of it among a heading line
/// (`# `), a list line (`- `, `* `, `1. `), `**bold**` or `__bold__`, `` `code` `` or a fence,
/// a link to the web or to mail (`[text](https://…)`), a quote line (`>`), and a table row
/// (`| … |`) with its rule (`|---|`) under it. One sign alone is ordinary text (a dash in a
/// sentence, a line that starts with a number).
pub fn looks_like_markdown(text: &str) -> bool {
    let text = cut(text, MARKDOWN_MAX);
    // Heading, list, bold, code, link, quote, table.
    let mut signs = [false; 7];
    let mut row_above = false;
    for line in text.lines() {
        let t = line.trim_start();
        let shallow = line.len() - t.len() <= 3;
        signs[0] |= shallow && heading_line(t);
        signs[1] |= list_line(t);
        signs[2] |= paired(t, "**") || paired(t, "__");
        signs[3] |= (shallow && t.starts_with("```")) || paired(t, "`");
        signs[4] |= web_link(t);
        signs[5] |= shallow && t.starts_with('>');
        let rule = table_rule(t);
        signs[6] |= row_above && rule;
        row_above = !rule && t.len() >= 2 && t.starts_with('|') && t.trim_end().ends_with('|');
        if signs.iter().filter(|s| **s).count() >= 2 {
            return true;
        }
    }
    false
}

/// `# Title` to `###### Title`.
fn heading_line(t: &str) -> bool {
    let hashes = t.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&hashes) && t.get(hashes..).is_some_and(|r| r.starts_with(' ') && !r.trim().is_empty())
}

/// `- item`, `* item`, `+ item`, `1. item`, `1) item`.
fn list_line(t: &str) -> bool {
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let rest = match digits {
        0 => t.strip_prefix(['-', '*', '+']),
        1..=9 => t.get(digits..).and_then(|r| r.strip_prefix(['.', ')'])),
        _ => None,
    };
    rest.is_some_and(|r| r.starts_with(' ') && !r.trim().is_empty())
}

/// `mark` around some text in `t` (`**this**`): the text starts and ends with something other
/// than white space. Each `mark` found is looked past once.
fn paired(t: &str, mark: &str) -> bool {
    let mut from = 0;
    while let Some(i) = t.get(from..).and_then(|r| r.find(mark)).map(|i| i + from) {
        let inner = i + mark.len();
        let opens = t.get(inner..).and_then(|r| r.chars().next()).is_some_and(|c| !c.is_whitespace() && !mark.starts_with(c));
        if opens && let Some(j) = t.get(inner..).and_then(|r| r.find(mark)).map(|j| j + inner) {
            if t.get(..j).and_then(|r| r.chars().next_back()).is_some_and(|c| !c.is_whitespace()) {
                return true;
            }
            from = j;
            continue;
        }
        from = inner;
    }
    false
}

/// `[text](https://…)`, `(http://…)` or `(mailto:…)`.
fn web_link(t: &str) -> bool {
    let (Some(open), Some(close)) = (t.find('['), t.rfind(')')) else { return false };
    let mut from = 0;
    while let Some(i) = t.get(from..).and_then(|r| r.find("](")).map(|i| i + from) {
        let to = t.get(i + 2..).unwrap_or("").get(..8).unwrap_or("").to_ascii_lowercase();
        if open < i && close > i && (to.starts_with("http://") || to.starts_with("https://") || to.starts_with("mailto:")) {
            return true;
        }
        from = i + 2;
    }
    false
}

/// A table's rule under its first row: `|---|:---:|`.
fn table_rule(t: &str) -> bool {
    let t = t.trim_end();
    t.contains('|') && t.contains("---") && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// Markdown as HTML that Quatrelle writes itself: headings, emphasis, code, lists, quotes, links
/// to the web or to mail, a table one line a row (its cells between " · ", the first row bold).
/// Raw HTML is dropped, pictures are their description. Empty when it can't be read.
pub fn markdown_html(md: &str) -> String {
    written(md, false).unwrap_or_default()
}

/// Markdown pasted into a message, as text and styles: `None` when it isn't plainly Markdown
/// ([`looks_like_markdown`]), it is longer than [`MARKDOWN_MAX`] or it holds no text, to be
/// pasted as it is. Its lists are the editor's lists and its quotes indented and grey, as the
/// editor writes them; its code is in the monospace font on [`rich::CODE_SHADE`], its tables in
/// columns in that font.
pub fn pasted_markdown(text: &str) -> Option<(String, rich::Styles)> {
    if !looks_like_markdown(text) {
        return None;
    }
    read_markdown_with(text, false, 2000)
}

/// Markdown known to be Markdown (a language model's answer, asked to keep the marks), as text
/// and styles: the same reader as [`pasted_markdown`], without the signs it looks for in a
/// clipboard, with soft line breaks as lines (the editor's text is made of them) and no width
/// cutting a paragraph. `None` past [`MARKDOWN_MAX`] bytes, when the reader failed, or when it
/// holds no text.
pub fn read_markdown(text: &str) -> Option<(String, rich::Styles)> {
    read_markdown_with(text, true, MARKDOWN_HTML_MAX.saturating_add(1))
}

fn read_markdown_with(text: &str, soft_lines: bool, width: usize) -> Option<(String, rich::Styles)> {
    if text.len() > MARKDOWN_MAX {
        return None;
    }
    let html = written_with(text, true, soft_lines, false)?;
    let (text, styles) = pasted_html_at(&html, width, soft_lines);
    let (text, styles) = lay_out(&text, &styles);
    let (text, styles) = if soft_lines { tight_rules(&text, &styles) } else { (text, styles) };
    (!text.trim().is_empty() || styles.paras.iter().any(|p| p.rule || p.list != rich::List::None)).then_some((text, styles))
}

/// A rule's own line, with the empty lines html2text puts around every paragraph taken off
/// either side: the editor's rule is that line, and reading the answer must not add lines.
fn tight_rules(text: &str, styles: &rich::Styles) -> (String, rich::Styles) {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut drop = vec![false; lines.len()];
    for (n, _) in lines.iter().enumerate().filter(|(n, _)| styles.para(*n).rule) {
        if n > 0 && lines.get(n - 1).is_some_and(|l| l.trim().is_empty()) {
            drop[n - 1] = true;
        }
        if lines.get(n + 1).is_some_and(|l| l.trim().is_empty()) {
            drop[n + 1] = true;
        }
    }
    if !drop.iter().any(|d| *d) {
        return (text.to_string(), styles.clone());
    }
    let mut out = String::with_capacity(text.len());
    let mut kept = rich::Styles {
        chars: Vec::with_capacity(styles.chars.len()),
        palette: styles.palette.clone(),
        paras: Vec::with_capacity(styles.paras.len()),
    };
    if kept.palette.is_empty() {
        kept.palette.push(rich::Style::default());
    }
    let mut at = 0usize;
    for (n, line) in lines.iter().enumerate() {
        let len = line.chars().count();
        if !drop[n] {
            if !kept.paras.is_empty() {
                out.push('\n');
                kept.chars.push(styles.chars.get(at.saturating_sub(1)).copied().unwrap_or(0));
            }
            for k in 0..len {
                out.push(line.chars().nth(k).unwrap_or(' '));
                kept.chars.push(styles.chars.get(at + k).copied().unwrap_or(0));
            }
            kept.paras.push(styles.para(n));
        }
        at = at.saturating_add(len).saturating_add(1);
    }
    kept.fit(&out);
    (out, kept)
}

/// How many table cells pulldown-cmark could make of `md`, counted generously (past
/// [`TABLE_CELLS_MAX`] the count stops): each table rule's columns (its `|` and one) for its
/// header, its rule and every line after it up to a blank one, quote marks and indents before
/// them aside.
fn table_cells(md: &str) -> usize {
    let mut cells = 0usize;
    // The columns of the table the lines are in, none outside one.
    let mut columns = 0usize;
    for line in md.lines() {
        let t = line.trim_start_matches(|c: char| c == '>' || c.is_whitespace()).trim_end();
        if t.is_empty() {
            columns = 0;
            continue;
        }
        if columns > 0 {
            cells = cells.saturating_add(columns);
        } else if t.contains('|') && t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t')) {
            columns = t.matches('|').count().saturating_add(1);
            cells = cells.saturating_add(columns.saturating_mul(2));
        }
        if cells > TABLE_CELLS_MAX {
            break;
        }
    }
    cells
}

/// The tags a clipboard's HTML may hold and still carry no formatting of its own: a code block
/// as a web page or an editor puts it there (`<pre><code>`, lines as `<div>`s or `<p>`s,
/// coloured `<span>`s, `<br>`), and the document around it. Any other tag is formatting.
const CODE_BLOCK_TAGS: &[&str] =
    &["pre", "code", "tt", "kbd", "samp", "div", "span", "p", "br", "font", "html", "head", "body", "meta", "style", "title", "link"];

/// The most clipboard HTML looked through for a code block of Markdown, in bytes: past it, the
/// HTML is pasted with its look.
const CODE_BLOCK_HTML_MAX: usize = 8 * MARKDOWN_MAX;

/// The Markdown a clipboard holds as a code block (copied from a web page or an editor that
/// showed it as code): its text (`text`, or the HTML's own when that is empty) when it is
/// plainly Markdown and the HTML carries no formatting of its own, only the tags of
/// [`CODE_BLOCK_TAGS`] (whatever their `style` and `class`: syntax highlighting). `None`
/// otherwise, for the HTML to be pasted with its look, as before. One pass over the HTML's
/// tags, at most [`CODE_BLOCK_HTML_MAX`] bytes of it.
pub fn code_block_markdown(html: &str, text: &str) -> Option<String> {
    if html.len() > CODE_BLOCK_HTML_MAX {
        return None;
    }
    let mut code_only = true;
    super::deep::tags(html, |name, _, _| {
        code_only = CODE_BLOCK_TAGS.contains(&name);
        code_only
    });
    if !code_only {
        return None;
    }
    let text = if text.trim().is_empty() {
        let read = std::panic::catch_unwind(|| html2text::config::plain_no_decorate().string_from_read(html.as_bytes(), 2000));
        let Ok(Ok(own)) = read else { return None };
        own.trim_end().to_string()
    } else {
        text.to_string()
    };
    (text.len() <= MARKDOWN_MAX && looks_like_markdown(&text)).then_some(text)
}

/// What the writer closes at an element's end.
enum Open {
    /// Its closing tag (empty: nothing).
    Tag(&'static str),
    /// A list (its closing tag): taken off the lists open.
    List(&'static str),
    /// An item: taken off the items open.
    Item,
    /// A quote (its closing tag): one fewer open.
    Quote(&'static str),
    /// A code block.
    Code,
    /// A table row.
    Row,
}

/// The HTML writer's state.
struct Writer {
    out: String,
    /// Line marks for pasting ([`MARK_FIRST`]), and quotes without `> ` before each line.
    marks: bool,
    /// A soft line break is a line of the editor's text, not a space.
    soft_lines: bool,
    /// A page to read, not to paste ([`markdown_page`]): tables with their cells and lines, boxes
    /// ticked or not.
    page: bool,
    open: Vec<Open>,
    /// The lists open (numbered or not), and for each item open how many paragraphs it has had.
    lists: Vec<bool>,
    items: Vec<usize>,
    quotes: usize,
    in_code: bool,
    in_head: bool,
    in_link: bool,
    cells: usize,
    /// The columns' alignments of the table being read.
    aligns: Vec<pulldown_cmark::Alignment>,
}

impl Writer {
    /// The mark that starts a line of the given kind (0 none, 1 bullet, 2 number) at `indent`.
    fn mark(&mut self, kind: u32, indent: usize) {
        if !self.marks || (kind == 0 && indent == 0 && self.quotes == 0) {
            return;
        }
        let indent = u32::try_from((indent + self.quotes.min(1)).min(7)).unwrap_or(7);
        let quote = if self.quotes > 0 { 8 } else { 0 };
        if let Some(c) = char::from_u32(MARK_FIRST + kind * 16 + quote + indent) {
            self.out.push(c);
        }
    }

    /// A line that isn't an item's first: indented under the lists it is in.
    fn line_mark(&mut self) {
        let depth = self.lists.len();
        self.mark(0, depth);
    }

    /// A code block's line starts here (`mark`: [`CODE_FIRST`] or [`CODE_LINE`]), when pasting.
    fn code_mark(&mut self, mark: char) {
        if self.marks {
            self.out.push(mark);
        }
    }

    fn text(&mut self, t: &str) {
        for c in t.chars().filter(|c| !is_own_mark(*c)) {
            match c {
                '&' => self.out.push_str("&amp;"),
                '<' => self.out.push_str("&lt;"),
                '>' => self.out.push_str("&gt;"),
                '"' => self.out.push_str("&quot;"),
                '\n' if self.in_code => {
                    self.out.push('\n');
                    self.line_mark();
                    self.code_mark(CODE_LINE);
                }
                c => self.out.push(c),
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        // Boxes open past the cap are read flat: their text stays, they don't.
        let deep = self.open.len() >= NESTING_MAX;
        let open = match tag {
            _ if deep => Open::Tag(""),
            Tag::Paragraph if self.items.last().is_some() && self.open.last().is_some_and(|o| matches!(o, Open::Item)) => {
                // An item's paragraphs: its first on the bullet's line, the others under it.
                if let Some(n) = self.items.last_mut() {
                    *n += 1;
                    if *n > 1 {
                        self.out.push_str("<br>");
                        self.line_mark();
                    }
                }
                Open::Tag("")
            }
            Tag::Paragraph => {
                self.out.push_str("<p>");
                self.line_mark();
                Open::Tag("</p>")
            }
            Tag::Heading { level, .. } => {
                let (open, close) = match level {
                    pulldown_cmark::HeadingLevel::H1 => ("<h1>", "</h1>"),
                    pulldown_cmark::HeadingLevel::H2 => ("<h2>", "</h2>"),
                    pulldown_cmark::HeadingLevel::H3 => ("<h3>", "</h3>"),
                    pulldown_cmark::HeadingLevel::H4 => ("<h4>", "</h4>"),
                    pulldown_cmark::HeadingLevel::H5 => ("<h5>", "</h5>"),
                    pulldown_cmark::HeadingLevel::H6 => ("<h6>", "</h6>"),
                };
                self.out.push_str(open);
                self.line_mark();
                Open::Tag(close)
            }
            Tag::BlockQuote(_) => {
                self.quotes += 1;
                // Pasted, a quote is indented and grey (its lines' marks say so), without the
                // `> ` html2text would write before each of them.
                if self.marks {
                    self.out.push_str("<div>");
                    Open::Quote("</div>")
                } else if self.page {
                    self.out.push_str(page::QUOTE);
                    Open::Quote(page::QUOTE_END)
                } else {
                    self.out.push_str("<blockquote>");
                    Open::Quote("</blockquote>")
                }
            }
            // (A page's own notes about itself, between `---` at its top, are said as they are written.)
            Tag::CodeBlock(_) | Tag::MetadataBlock(_) => {
                self.out.push_str(if self.page { page::CODE } else { "<pre><code>" });
                self.line_mark();
                self.code_mark(CODE_FIRST);
                self.in_code = true;
                Open::Code
            }
            Tag::List(first) => {
                self.lists.push(first.is_some());
                match first {
                    Some(n) if n != 1 => {
                        self.out.push_str(&format!("<ol start=\"{n}\">"));
                        Open::List("</ol>")
                    }
                    Some(_) => {
                        self.out.push_str("<ol>");
                        Open::List("</ol>")
                    }
                    None => {
                        self.out.push_str("<ul>");
                        Open::List("</ul>")
                    }
                }
            }
            Tag::Item => {
                self.out.push_str("<li>");
                let kind = if self.lists.last().copied().unwrap_or(false) { 2 } else { 1 };
                self.mark(kind, self.lists.len().saturating_sub(1));
                self.items.push(0);
                Open::Item
            }
            Tag::Table(aligns) => {
                self.aligns = aligns;
                if self.page {
                    self.out.push_str(page::TABLE);
                    Open::Tag(page::TABLE_END)
                } else {
                    Open::Tag("")
                }
            }
            Tag::TableHead | Tag::TableRow => {
                self.out.push_str(if self.page { "<tr>" } else { "<div>" });
                self.line_mark();
                self.in_head = matches!(tag, Tag::TableHead);
                self.cells = 0;
                Open::Row
            }
            Tag::TableCell if self.page => {
                self.out.push_str(&page::cell(self.aligns.get(self.cells), self.in_head));
                self.cells += 1;
                Open::Tag(if self.in_head { "</strong></td>" } else { "</td>" })
            }
            Tag::TableCell => {
                if self.marks {
                    let align = match self.aligns.get(self.cells) {
                        Some(pulldown_cmark::Alignment::Left) => 1,
                        Some(pulldown_cmark::Alignment::Center) => 2,
                        Some(pulldown_cmark::Alignment::Right) => 3,
                        _ => 0,
                    };
                    if let Some(c) = char::from_u32(CELL_FIRST + if self.in_head { 4 } else { 0 } + align) {
                        self.out.push(c);
                    }
                } else if self.cells > 0 {
                    self.out.push_str(" · ");
                }
                self.cells += 1;
                if self.in_head {
                    self.out.push_str("<strong>");
                    Open::Tag("</strong>")
                } else {
                    Open::Tag("")
                }
            }
            Tag::Emphasis => {
                self.out.push_str("<em>");
                Open::Tag("</em>")
            }
            Tag::Strong => {
                self.out.push_str("<strong>");
                Open::Tag("</strong>")
            }
            Tag::Strikethrough => {
                self.out.push_str("<del>");
                Open::Tag("</del>")
            }
            Tag::Link { dest_url, .. } if !self.in_link && safe_link(&dest_url) => {
                self.out.push_str("<a href=\"");
                self.text(dest_url.trim());
                self.out.push_str("\">");
                self.in_link = true;
                Open::Tag("</a>")
            }
            // A picture is its description (the text inside it); raw HTML blocks are dropped
            // (their HTML comes as events of its own, dropped too); a link to anything else and
            // what isn't read here (footnotes, definitions) leave their text alone.
            _ => Open::Tag(""),
        };
        self.open.push(open);
    }

    fn end(&mut self) {
        match self.open.pop() {
            Some(Open::Tag(close)) => {
                if close == "</a>" {
                    self.in_link = false;
                }
                self.out.push_str(close);
            }
            Some(Open::List(close)) => {
                self.lists.pop();
                self.out.push_str(close);
            }
            Some(Open::Item) => {
                self.items.pop();
                self.out.push_str("</li>");
            }
            Some(Open::Quote(close)) => {
                self.quotes = self.quotes.saturating_sub(1);
                self.out.push_str(close);
            }
            Some(Open::Code) => {
                self.in_code = false;
                // The block's last line break (and the marks after it) would start an empty line.
                while self.out.ends_with(is_own_mark) {
                    self.out.pop();
                }
                if self.out.ends_with('\n') {
                    self.out.pop();
                }
                self.out.push_str("</code></pre>");
            }
            Some(Open::Row) => {
                self.in_head = false;
                self.out.push_str(if self.page { "</tr>" } else { "</div>" });
            }
            None => {}
        }
    }
}

/// A link kept: to the web or to mail.
fn safe_link(url: &str) -> bool {
    let l = url.trim().get(..8).unwrap_or(url.trim()).to_ascii_lowercase();
    l.starts_with("https://") || l.starts_with("http://") || l.starts_with("mailto:")
}

/// [`markdown_html`], with line marks for pasting (`marks`). `None` when the reader failed, or
/// what it wrote went past [`MARKDOWN_HTML_MAX`].
fn written(md: &str, marks: bool) -> Option<String> {
    written_with(md, marks, false, false)
}

/// [`written`], with soft line breaks kept as lines (`soft_lines`): the editor's text is made of
/// lines, and a model needn't write the two spaces Markdown wants behind each. `page`: to be read
/// ([`markdown_page`]), not pasted.
fn written_with(md: &str, marks: bool, soft_lines: bool, page: bool) -> Option<String> {
    let md = cut(md, MARKDOWN_MAX);
    // Tables only while the cells they would make are within the budget.
    let mut options = Options::ENABLE_STRIKETHROUGH;
    if table_cells(md) <= TABLE_CELLS_MAX {
        options |= Options::ENABLE_TABLES;
    }
    if page {
        options |= Options::ENABLE_TASKLISTS | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    }
    let done = std::panic::catch_unwind(|| {
        let mut w = Writer {
            out: String::with_capacity(md.len() + md.len() / 2),
            marks,
            soft_lines,
            page,
            open: Vec::new(),
            lists: Vec::new(),
            items: Vec::new(),
            quotes: 0,
            in_code: false,
            in_head: false,
            in_link: false,
            cells: 0,
            aligns: Vec::new(),
        };
        for event in Parser::new_ext(md, options) {
            if w.out.len() > MARKDOWN_HTML_MAX {
                return None;
            }
            match event {
                Event::Start(tag) => w.start(tag),
                Event::End(_) => w.end(),
                Event::Text(t) => w.text(&t),
                Event::Code(t) => {
                    w.out.push_str("<code>");
                    w.text(&t);
                    w.out.push_str("</code>");
                }
                Event::SoftBreak if w.soft_lines => {
                    w.out.push_str("<br>");
                    w.line_mark();
                }
                Event::SoftBreak => w.out.push('\n'),
                Event::HardBreak => {
                    w.out.push_str("<br>");
                    w.line_mark();
                }
                Event::Rule => w.out.push_str("<hr>"),
                Event::TaskListMarker(done) => w.out.push_str(if done { "\u{2611} " } else { "\u{2610} " }),
                // Raw HTML is never written out; the rest isn't read here.
                Event::Html(_) | Event::InlineHtml(_) | Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
            }
        }
        (w.out.len() <= MARKDOWN_HTML_MAX).then_some(w.out)
    });
    done.ok().flatten()
}

mod lines;
mod page;
use lines::lay_out;
pub use page::{is_markdown, markdown_page};

#[cfg(test)]
mod tests;
