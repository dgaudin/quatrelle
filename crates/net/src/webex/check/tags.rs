// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The form of a message's HTML: the names of its tags and of their attributes, never a value nor a
//! text. A name is said by the words it's made of, those HTML and Webex use: anything else in it,
//! which whoever wrote the message chose, is a question mark.

/// The most of a message's HTML read, and the most tags and attributes taken from it.
const MAX_HTML: usize = 32 << 10;
const MAX_TAGS: usize = 200;
const MAX_ATTRIBUTES: usize = 10;

/// The words a name is said with.
const WORDS: &[&str] = &[
    // HTML's tags.
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "del",
    "div",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "li",
    "ol",
    "p",
    "pre",
    "s",
    "span",
    "strong",
    "sub",
    "sup",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "u",
    "ul", // Its attributes.
    "alt",
    "class",
    "dir",
    "height",
    "href",
    "lang",
    "rel",
    "role",
    "src",
    "start",
    "style",
    "target",
    "title",
    "width", // What a mention may be named with.
    "all",
    "data",
    "email",
    "everyone",
    "group",
    "here",
    "id",
    "link",
    "mention",
    "mentioned",
    "name",
    "object",
    "people",
    "person",
    "room",
    "space",
    "spark",
    "teams",
    "text",
    "type",
    "url",
    "user",
    "uuid",
    "value",
    "webex",
    "x",
    "key",
    "ref",
];

/// The opening tags of a message's HTML, each with its attributes' names: `spark-mention[data-object-id
/// data-object-type]`. For the fuzz target too.
#[doc(hidden)]
pub fn tags_of(html: &str) -> Vec<String> {
    let mut end = html.len().min(MAX_HTML);
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    let mut rest = html.get(..end).unwrap_or_default();
    let mut tags = Vec::new();
    while let Some((_, after)) = rest.split_once('<') {
        let (inside, others) = tag_end(after);
        rest = others;
        if let Some(tag) = named(inside) {
            tags.push(tag);
        }
        if tags.len() >= MAX_TAGS {
            break;
        }
    }
    tags
}

/// What a tag holds, to the `>` that ends it (one in quotes doesn't), and what comes after.
fn tag_end(text: &str) -> (&str, &str) {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (None, '>') => return (text.get(..at).unwrap_or_default(), text.get(at + 1..).unwrap_or_default()),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    ("", "")
}

/// A tag's name and its attributes'; `None` for a closing tag, a comment, or what is no tag.
fn named(inside: &str) -> Option<String> {
    let name_end = inside.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inside.len());
    let (name, attributes) = inside.split_at(name_end);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut names: Vec<String> = attribute_names(attributes).into_iter().map(words).collect();
    names.sort();
    names.dedup();
    let name = words(name);
    Some(if names.is_empty() { name } else { format!("{name}[{}]", names.join(" ")) })
}

fn attribute_names(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = text;
    while names.len() < MAX_ATTRIBUTES {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/' || c == '=');
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '/')).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        if name.is_empty() {
            break;
        }
        names.push(name);
        let after = after.trim_start();
        rest = match after.strip_prefix('=').map(str::trim_start) {
            None => after,
            Some(value) => match value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                Some(q) => value.get(1..).and_then(|v| v.split_once(q)).map_or("", |(_, after)| after),
                None => value.find(char::is_whitespace).and_then(|at| value.get(at..)).unwrap_or(""),
            },
        };
    }
    names
}

/// A name, the words nobody knows in it as question marks.
fn words(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let known = |w: &str| if WORDS.contains(&w) { w.to_string() } else { "?".to_string() };
    if name.len() > 60 { "?".into() } else { name.split('-').map(known).collect::<Vec<_>>().join("-") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_is_said_by_its_names() {
        let html = "<p>Hello <spark-mention data-object-type=\"person\" data-object-id='Y2lz>zoe'>Zoe</spark-mention>,<br/>see <a href=https://x.example/zoe>this</a></p>";
        assert_eq!(tags_of(html), ["p", "spark-mention[data-object-id data-object-type]", "br", "a[href]"]);
        assert_eq!(tags_of("<SPAN Class = \"zoe\" title>x"), ["span[class title]"]);
    }

    /// Hostile: whoever writes the message chooses the names: theirs are never said.
    #[test]
    fn a_name_put_in_a_tag_is_not_said() {
        assert_eq!(tags_of("<zoe-lima data-zoe-id=1 zoe@contoso.example=2 \u{1b}[31m=3>"), ["?-?[? data-?-id]"]);
        assert_eq!(tags_of(&format!("<{}>", "a-".repeat(5000))), ["?"]);
        assert_eq!(tags_of("<data-zoe>"), ["data-?"]);
    }

    /// Hostile: broken, endless or huge HTML costs little and gives little.
    #[test]
    fn broken_html_gives_what_it_can() {
        for (html, tags) in [
            ("", 0),
            ("<", 0),
            ("<p", 0),
            ("<p a=\"", 0),
            ("< p>", 0),
            ("<!-- <p> -->", 0),
            ("</p>", 0),
            ("<p a=\"x>y\">", 1),
            ("<é>", 0),
            ("<<p>>", 0),
        ] {
            assert_eq!(tags_of(html).len(), tags, "{html}");
        }
        assert_eq!(tags_of(&"<p>".repeat(100_000)).len(), MAX_TAGS);
        assert_eq!(tags_of(&"<".repeat(1 << 20)).len(), 0);
        assert_eq!(tags_of(&format!("<p {}>", "a ".repeat(5000))), ["p[a]"]);
        // Cut in the middle of a letter.
        assert_eq!(tags_of(&format!("<p>{}", "\u{20ac}".repeat(MAX_HTML))), ["p"]);
    }
}
