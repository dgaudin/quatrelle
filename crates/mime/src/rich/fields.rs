// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail merge: the fields of a message's text (`«First name»`) replaced by what a list says of
//! someone, each in the look of the field it replaces; in a pasted table's code too, which is
//! HTML of Quatrelle's own writing. What's put in is text wherever it goes, never code.

use std::ops::Range;

use super::*;

/// `text` and `styles` with each of the stretches `with` (characters, in their order, apart)
/// replaced by its text, in the look of the stretch's first character; a line it adds is laid out
/// as the one it's added to. In one pass, however many there are.
pub fn put_in(text: &mut String, styles: &mut Styles, with: &[(Range<usize>, String)]) {
    styles.fit(text);
    let mut out = String::with_capacity(text.len());
    let mut chars: Vec<u16> = Vec::with_capacity(styles.chars.len());
    let mut paras = vec![styles.para(0)];
    let (mut line, mut end) = (0usize, 0usize);
    let mut next = with.iter().peekable();
    for (i, (c, &look)) in text.chars().zip(&styles.chars).enumerate() {
        while let Some((at, add)) = next.next_if(|(at, _)| at.start == i) {
            end = end.max(at.end);
            for a in add.chars() {
                out.push(a);
                chars.push(look);
                if a == '\n' {
                    paras.push(Para { rule: false, ..styles.para(line) });
                }
            }
        }
        line = line.saturating_add(usize::from(c == '\n'));
        if i >= end {
            out.push(c);
            chars.push(look);
            if c == '\n' {
                paras.push(styles.para(line));
            }
        }
    }
    *text = out;
    styles.chars = chars;
    styles.paras = paras;
    styles.fit(text);
}

/// The tags a run of text is written with: a field may have one in its middle (half of it bold).
const RUN_TAGS: [&str; 9] = ["a", "b", "code", "font", "i", "s", "span", "strong", "u"];

/// `code` (a pasted table's) with each field in its text replaced: what stands between guillemets
/// is asked of `say`, which answers what goes in its place, or nothing when it's no field. A
/// field's own tags stay, around what replaces it. How many were replaced.
pub fn put_in_code(code: &str, mut say: impl FnMut(&str) -> Option<String>) -> (String, usize) {
    let mut out = String::with_capacity(code.len());
    let mut put = 0usize;
    let mut rest = code;
    while let Some(at) = rest.find('«') {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        // In a tag, it's an attribute's.
        let in_tag = out.rfind('<').is_some_and(|open| out.get(open..).is_some_and(|tag| !tag.contains('>')));
        match field_at(from).filter(|_| !in_tag) {
            Some((name, tags, len)) if let Some(said) = say(&name) => {
                out.push_str(&esc(&said));
                out.push_str(&tags);
                put = put.saturating_add(1);
                rest = from.get(len..).unwrap_or_default();
            }
            _ => {
                out.push('«');
                rest = from.get('«'.len_utf8()..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    (out, put)
}

/// What stands between the guillemet `code` starts with and the next one that closes it: its
/// text, the tags in it, and how long it all is. None over the end of a cell or a line.
fn field_at(code: &str) -> Option<(String, String, usize)> {
    let (mut name, mut tags) = (String::new(), String::new());
    let mut at = '«'.len_utf8();
    // Far more than a field's longest name with its tags.
    while at < 16_384 {
        let rest = code.get(at..)?;
        let c = rest.chars().next()?;
        match c {
            '»' => return Some((name, tags, at.saturating_add(c.len_utf8()))),
            '«' | '\n' => return None,
            '<' => {
                let tag = rest.get(..rest.find('>')?.saturating_add(1))?;
                let called = tag.trim_start_matches(['<', '/']).split(|c: char| !c.is_ascii_alphanumeric()).next()?;
                if !RUN_TAGS.contains(&called) {
                    return None;
                }
                tags.push_str(tag);
                at = at.saturating_add(tag.len());
            }
            '&' => {
                let entity = rest.get(..rest.find(';')?.saturating_add(1))?;
                name.push(match entity {
                    "&amp;" => '&',
                    "&lt;" => '<',
                    "&gt;" => '>',
                    "&quot;" => '"',
                    "&nbsp;" => ' ',
                    _ => return None,
                });
                at = at.saturating_add(entity.len());
            }
            c => {
                name.push(c);
                at = at.saturating_add(c.len_utf8());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold(text: &str, range: Range<usize>) -> Styles {
        let mut st = Styles::plain(text);
        st.restyle(text, range, |s| Style { bold: true, ..s.clone() });
        st
    }

    #[test]
    fn a_field_replaced_keeps_its_look() {
        let mut text = "Hello «N»!\nBye «N»".to_string();
        let mut st = bold(&text, 6..9);
        st.paras[1].align = Align::Center;
        put_in(&mut text, &mut st, &[(6..9, "Claire\nMartin".into()), (15..18, "you".into())]);
        assert_eq!(text, "Hello Claire\nMartin!\nBye you");
        assert_eq!(to_html(&text, &st).matches("<b>").count(), 2, "both lines of it");
        assert!(!st.style(5).bold && st.style(6).bold && st.style(18).bold && !st.style(19).bold);
        assert_eq!([0, 1, 2].map(|n| st.para(n).align), [Align::Left, Align::Left, Align::Center]);
        assert_eq!(st.chars.len(), text.chars().count());
    }

    #[test]
    fn a_field_replaced_by_nothing_goes() {
        let mut text = "«N»".to_string();
        let mut st = bold(&text, 0..3);
        put_in(&mut text, &mut st, &[(0..3, String::new())]);
        assert_eq!((text.as_str(), st.paras.len()), ("", 1));
    }

    #[test]
    fn what_goes_in_a_tables_code_is_text() {
        let say = |n: &str| (n == "R&D <x>").then(|| "<img src=x> «R&D <x>» \"q\"".to_string());
        let code = "<table><tr><td title=\"«R&amp;D &lt;x&gt;»\"><b>«R&amp;D</b>&nbsp;<i>&lt;x&gt;»</i></td><td>«other» « q »</td></tr></table>";
        let (out, put) = put_in_code(code, say);
        assert_eq!(put, 1);
        assert_eq!(
            out,
            "<table><tr><td title=\"«R&amp;D &lt;x&gt;»\"><b>&lt;img src=x&gt; «R&amp;D &lt;x&gt;» &quot;q&quot;</b><i></i></td><td>«other» « q »</td></tr></table>"
        );
        // Not over two cells.
        assert_eq!(put_in_code("<td>«a</td><td>b»</td>", |_| Some("x".into())).1, 0);
    }

    proptest::proptest! {
        #[test]
        fn any_code_is_looked_through(code in "[«»<>/=\"&;a-z \n]{0,120}", said in "\\PC{0,20}") {
            let (same, none) = put_in_code(&code, |_| None);
            proptest::prop_assert_eq!((same.as_str(), none), (code.as_str(), 0));
            let _ = put_in_code(&code, |_| Some(said.clone()));
        }

        #[test]
        fn the_styles_fit_what_was_put_in(text in "[a-z\n«»]{0,40}", cuts in proptest::collection::vec((0usize..45, 0usize..6, "[a-z\n]{0,5}"), 0..5)) {
            let mut at = 0;
            let with: Vec<(Range<usize>, String)> = cuts.into_iter().map(|(gap, len, add)| {
                let start = at + gap % 9;
                at = start + len + 1;
                (start..at, add)
            }).collect();
            let (mut out, mut st) = (text.clone(), Styles::plain(&text));
            put_in(&mut out, &mut st, &with);
            proptest::prop_assert_eq!(st.chars.len(), out.chars().count());
            proptest::prop_assert_eq!(st.paras.len(), out.split('\n').count());
        }
    }
}
