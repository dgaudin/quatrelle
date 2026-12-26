// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's body on paper as it reads: its letters, its lists and quotes, its tables, its links,
//! its pictures (none asked of the network), and what paper leaves out.

use std::cell::RefCell;
use std::sync::Arc;

use quatrelle_print::{Block, Drawing, Grid, GridCell, Image, Para, Part, Run};

use super::*;

thread_local! {
    /// The bytes given to the pictures' reader.
    static READ: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

/// Stands in for the app's reader: every file is a picture 40 by 20, but a single dot.
fn read(data: &[u8], side: u32) -> Option<(Image, (f32, f32))> {
    assert!(side <= 4_000, "asked for within a page");
    READ.with_borrow_mut(|r| r.push(data.to_vec()));
    let own = if data == b"DOT" { (1.0, 1.0) } else { (40.0, 20.0) };
    Some((Image::over_white(1, 1, &[9, 9, 9, 255])?, own))
}

/// `html` read, its message carrying a picture under `Content-ID: photo`, the open one of a session.
fn open(name: &str, html: &str) -> Session {
    let mut s = sample_session(name);
    s.print_pictures = Some(read);
    READ.take();
    let raw = format!(
        "From: Forge <forge@elsewhere.example>\r\nTo: me@studio.example\r\nSubject: Paper\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=b\r\n\r\n--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n--b\r\nContent-Type: image/png; name=photo.png\r\nContent-ID: <photo>\r\nContent-Disposition: inline\r\nContent-Transfer-Encoding: base64\r\n\r\nUElDVFVSRQ==\r\n--b--\r\n"
    );
    let key = quatrelle_model::MessageKey { uid: 7_001, ..s.list[0].key.clone() };
    let store = s.store.clone().unwrap();
    let mut folder = store.load_folder(&key.account, &key.folder).unwrap();
    folder.messages.insert(0, crate::mime::summary_from_full(raw.as_bytes(), key.clone(), Default::default(), 0, s.clock.now));
    store.save_folder(&key.account, &key.folder, &folder).unwrap();
    store.write_body(&key, raw.as_bytes()).unwrap();
    s.apply(quatrelle_model::Event::FolderChanged { account: key.account.clone(), folder: key.folder.clone() });
    s.run("folder.open", &json!({"account": key.account, "folder": key.folder})).unwrap();
    s.run("list.open", &json!({"key": key.to_id()})).unwrap();
    s
}

fn parts(s: &Session) -> Vec<Part> {
    match s.message_doc().unwrap().blocks.as_slice() {
        [Block::Message(parts)] => parts.clone(),
        other => panic!("{other:?}"),
    }
}

/// Every line, in tables too.
fn lines(parts: &[Part]) -> Vec<Para> {
    let mut out = Vec::new();
    for p in parts {
        match p {
            Part::Lines(l) => out.extend(l.iter().cloned()),
            Part::Table(g) => g.rows.iter().flatten().for_each(|c| out.extend(lines(&c.parts))),
        }
    }
    out
}

fn runs(parts: &[Part]) -> Vec<Run> {
    lines(parts).into_iter().flat_map(|p| p.runs).collect()
}

fn of(runs: &[Run], text: &str) -> Run {
    runs.iter().find(|r| r.text.contains(text)).cloned().unwrap_or_else(|| panic!("no {text}: {runs:?}"))
}

fn said(parts: &[Part]) -> String {
    lines(parts).iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>() + "\n").collect()
}

fn drawings(parts: &[Part]) -> Vec<Arc<Drawing>> {
    runs(parts).into_iter().filter_map(|r| r.picture).collect()
}

fn tables(parts: &[Part]) -> Vec<Grid> {
    let mut out = Vec::new();
    for g in parts.iter().filter_map(|p| if let Part::Table(g) = p { Some(g) } else { None }) {
        out.push(g.clone());
        g.rows.iter().flatten().for_each(|c: &GridCell| out.extend(tables(&c.parts)));
    }
    out
}

#[test]
fn a_body_keeps_its_letters_lists_and_quotes() {
    let s = open(
        "paper-letters",
        r##"<h1>Title</h1><p>Plain <b>bold</b> <i>slanted</i> <u>under</u> <s>struck</s> <span style="color:#c00000">red</span> <span style="background:#ffff00">marked</span> <code>code</code> <span style="font-size:18pt">large</span></p><hr><ul><li>item</li></ul><blockquote type="cite"><p>quoted</p><blockquote type="cite"><p>twice</p></blockquote></blockquote>"##,
    );
    let p = parts(&s);
    let r = runs(&p);
    assert!(of(&r, "bold").bold && of(&r, "slanted").italic && of(&r, "under").underline && !of(&r, "Plain").bold);
    let struck = of(&r, "struck");
    assert!(struck.strike && !struck.text.contains('\u{336}'), "its line is drawn, not written: {struck:?}");
    assert_eq!((of(&r, "red").color, of(&r, "marked").background), (Some([0xC0, 0, 0]), Some([255, 255, 0])));
    assert_eq!((of(&r, "large").size, of(&r, "code").family.as_deref()), (Some(18.0), Some(quatrelle_print::MONOSPACE)));
    let l = lines(&p);
    let line = |t: &str| l.iter().find(|p| p.runs.iter().any(|r| r.text.contains(t))).unwrap();
    assert!(line("Title").title && of(&r, "Title").size > Some(14.0) && !line("Plain").title);
    assert!(line("item").mark >= 2 && l.iter().any(|p| p.rule));
    assert_eq!((line("quoted").quotes, line("twice").quotes, line("Plain").quotes), (1, 2, 0));
    assert!(!said(&p).contains('>'), "quotes have a line, not a mark");
    done(s);
}

/// A link says its address when asked to, and when its words don't.
#[test]
fn links_say_their_address_when_asked() {
    let mut s = open(
        "paper-links",
        r#"<p>See <a href="https://example.com/plan?utm_source=mail"><b>the</b> plan</a>, <a href="https://www.example.com/">example.com</a>, <a href="mailto:zoe@studio.example">Zoe</a>.</p>"#,
    );
    let p = parts(&s);
    assert_eq!(said(&p).trim(), "See the plan, example.com, Zoe.");
    let link = of(&runs(&p), "plan");
    assert!(link.underline && link.color.is_some());
    s.run("print.pageSetup", &json!({"style": "memo", "links": true})).unwrap();
    assert_eq!(said(&parts(&s)).trim(), "See the plan (https://example.com/plan), example.com, Zoe (zoe@studio.example).");
    // The text alone, as before.
    s.run("print.pageSetup", &json!({"style": "memo", "text": true})).unwrap();
    let doc = s.message_doc().unwrap();
    assert!(doc.blocks.is_empty() && doc.body.contains("plan") && READ.take().is_empty(), "{doc:?}");
    done(s);
}

/// A dark page isn't printed, and its pale words are made to be read; a box keeps its own colour.
#[test]
fn a_dark_page_prints_on_white() {
    let s = open(
        "paper-dark",
        r##"<body bgcolor="#101010"><table width="100%" bgcolor="#101010"><tr><td><table width="500"><tr><td style="color:#ffffff">white words</td></tr><tr><td style="color:#ffe066">yellow words</td></tr><tr><td style="color:#999999">grey words</td></tr><tr><td bgcolor="#203040" style="color:#ffffff">in a box</td></tr></table></td></tr></table></body>"##,
    );
    let p = parts(&s);
    let r = runs(&p);
    assert_eq!(of(&r, "white").color, Some([0, 0, 0]));
    let [red, green, blue] = of(&r, "yellow").color.unwrap();
    assert!(red < 140 && red > blue && green > blue, "still a yellow: {red} {green} {blue}");
    let grey = of(&r, "grey").color.unwrap();
    assert!(grey[0] > 30 && grey[0] < 0x99, "{grey:?}");
    assert_eq!(of(&r, "in a box").color, Some([255; 3]));
    let fills: Vec<_> = tables(&p)
        .iter()
        .flat_map(|g| std::iter::once(g.background).chain(g.rows.iter().flatten().map(|c| c.background)).collect::<Vec<_>>())
        .flatten()
        .collect();
    assert_eq!(fills, [[0x20, 0x30, 0x40]], "the box's, not the page's");
    assert!(!r.iter().any(|r| r.background.is_some()), "{r:?}");
    done(s);
}

/// A row's colours are its cells': pale words are made darker only where what's printed under them
/// is pale too, whichever box around gives it.
#[test]
fn pale_words_stay_on_what_is_dark_under_them() {
    let s = open(
        "paper-grounds",
        r##"<div style="color:#222"><p>Invoice</p><table border="1"><thead><tr style="background:#1f5fbf;color:white"><th>by its row</th><th>Price</th></tr></thead><tr><td>plain</td><td style="color:#fff">on nothing</td></tr></table><table border="1"><thead style="background:#1f5fbf;color:#fff"><tr><td>by its section</td><td>x</td></tr></thead></table><table border="1" bgcolor="#1f5fbf"><tr><td style="color:#fff">by its table</td><td bgcolor="#ffffff" style="color:#fff">in a pale cell</td></tr></table><div style="background:#1f5fbf;width:400px"><table border="1"><tr><td style="color:#fff">by a box around</td><td>x</td></tr></table></div></div>"##,
    );
    let r = runs(&parts(&s));
    for said in ["by its row", "by its section", "by its table", "by a box around"] {
        assert_eq!(of(&r, said).color, Some([255; 3]), "{said}");
    }
    for said in ["on nothing", "in a pale cell"] {
        assert_eq!(of(&r, said).color, Some([0; 3]), "{said}");
    }
    assert!(of(&r, "by its row").bold && !of(&r, "plain").bold && !of(&r, "by its section").bold, "a heading is bold");
    done(s);
}

/// Its text alone is what the reading pane shows of it, line by line: nothing it hides, nor what
/// its plain part says otherwise.
#[test]
fn the_text_alone_leaves_out_what_is_hidden() {
    let mut s = open(
        "paper-hidden",
        r#"<div style="display:none">PREHEADER</div><h1>Shown</h1><table border="1"><tr><th>Item</th><th>Price</th></tr><tr><td>Chair</td><td>12</td></tr></table><p style="display:none">NONE</p><blockquote type="cite">quoted</blockquote><p><img src="cid:photo" alt="Chart"></p>"#,
    );
    s.run("print.pageSetup", &json!({"style": "memo", "text": true})).unwrap();
    let doc = s.message_doc().unwrap();
    assert!(doc.blocks.is_empty() && READ.take().is_empty());
    for hidden in ["PREHEADER", "NONE"] {
        assert!(!doc.body.contains(hidden), "{}", doc.body);
    }
    for line in ["Shown", "Item | Price", "Chair | 12", "> quoted", "[Chart]"] {
        assert!(doc.body.lines().any(|l| l == line), "{line}: {}", doc.body);
    }
    done(s);
}

/// Words that are themselves an address, of another site than the link's: the true one is said,
/// asked for or not, without the marks that turn letters around.
#[test]
fn a_link_that_says_another_address_is_told() {
    let s = open(
        "paper-misleading",
        "<p>One <a href='https://evil.example/a\u{202e}b\u{2066}'>https://bank.example</a>. Two <a href='https://bank.example@evil.example/'>www.bank.example/login</a>. Three <a href='https://www.bank.example/in?x=1'>bank.example</a>. Four <a href='mailto:eve@evil.example'>ann@bank.example</a>. Five <a href='https://evil.example/f'>report.pdf</a>. Six <a href='https://evil.example/'>the bank</a>. Seven <a href='https://login.bank.example/'>https://bank.example/in</a>.</p>",
    );
    assert_eq!(
        said(&parts(&s)).trim(),
        "One https://bank.example (https://evil.example/ab). Two www.bank.example/login (https://bank.example@evil.example/). Three bank.example. Four ann@bank.example (eve@evil.example). Five report.pdf. Six the bank. Seven https://bank.example/in."
    );
    done(s);
}

#[test]
fn a_tables_headings_and_columns_are_told() {
    let s = open(
        "paper-table",
        r#"<p>Costs</p><table border="1" width="400"><thead><tr><th>Item</th><th>Price</th></tr></thead><tr><td colspan="2" align="right">all</td></tr><tr><td width="100">A</td><td>1</td></tr></table>"#,
    );
    let g = &tables(&parts(&s))[0];
    assert_eq!(g.width, Some(quatrelle_print::Width::Pt(300.0)), "a screen's pixels, 96 to the inch");
    assert!(g.rows[0].iter().all(|c| c.heading) && !g.rows[1][0].heading);
    assert_eq!((g.rows[1][0].span, g.rows[1][0].side), (2, Some(quatrelle_print::Side::Right)));
    assert_eq!(g.rows[2][0].width, Some(quatrelle_print::Width::Pt(75.0)));
    assert!(g.rows[0][0].borders.iter().all(Option::is_some));
    done(s);
}

/// The message's own pictures print; one on the web only when it's already shown, and none is
/// asked for; a tracking one never, a missing one as its description.
#[test]
fn pictures_print_without_the_network() {
    const CHART: &str = "https://pictures.example/chart.png";
    let mut s = open(
        "paper-pictures",
        r#"<p><img src="cid:photo" width="80" alt="photo"></p><p><img src="data:image/png;base64,RE9U" alt="dot"><img src="data:image/png;base64,VFdP" alt="two"></p><p><img src="https://pictures.example/chart.png" alt="The chart"></p><p>end<img src="https://pictures.example/open.gif" width="1" height="1"></p>"#,
    );
    s.take_jobs();
    let p = parts(&s);
    assert_eq!(READ.take(), [b"PICTURE".to_vec(), b"DOT".to_vec(), b"TWO".to_vec()]);
    let d = drawings(&p);
    assert_eq!((d[0].own, d[0].width), ((30.0, 15.0), Some(quatrelle_print::Width::Pt(60.0))));
    assert!(said(&p).contains("[The chart]") && !said(&p).contains("open.gif"));
    assert!(s.take_jobs().is_empty(), "nothing is fetched to print");
    // Here, but not to be shown for this message: another one's, kept from before.
    s.pictures.insert(CHART.into(), crate::Picture::Ready(Arc::new(b"CHART".to_vec())));
    assert_eq!(drawings(&parts(&s)).len(), 2, "the dot that sets no size isn't one");
    // Allowed, and still on its way: its description, and it isn't waited for.
    s.pictures.clear();
    s.run("message.showPictures", &json!({})).unwrap();
    s.take_jobs();
    assert!(said(&parts(&s)).contains("[The chart]") && s.take_jobs().is_empty());
    READ.take();
    s.pictures.insert(CHART.into(), crate::Picture::Ready(Arc::new(b"CHART".to_vec())));
    assert_eq!(drawings(&parts(&s)).len(), 3);
    assert!(READ.take().contains(&b"CHART".to_vec()) && s.take_jobs().is_empty());
    done(s);
}

/// Thousands of pictures, tables in tables: so many are read, and it ends.
#[test]
fn a_hostile_body_is_held() {
    let many: String = (0..3_000).map(|i| format!("<img src=\"data:image/png;base64,{i:04}\">")).collect();
    let deep = format!("{}deep{}", "<table><tr><td>".repeat(3_000), "</td></tr></table>".repeat(3_000));
    let s = open("paper-hostile", &format!("<table><tr><td>{many}</td></tr></table>{deep}"));
    let began = std::time::Instant::now();
    parts(&s);
    let read = READ.take().len();
    assert!((1..=400).contains(&read), "{read}");
    assert!(began.elapsed().as_secs() < 20);
    // Stopped, no more are read.
    let work = s.read_work().unwrap();
    let _ = work.make(&std::sync::atomic::AtomicBool::new(true));
    assert!(READ.take().is_empty());
    done(s);
}

/// Mail in plain text is as it was.
#[test]
fn plain_text_prints_as_its_text() {
    let mut s = sample_session("paper-plain");
    let plain = s.list.iter().map(|m| m.key.clone()).collect::<Vec<_>>();
    let mut seen = 0;
    for key in plain {
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        let Some(m) = s.reading.as_ref().and_then(|r| r.parsed.clone()).filter(|m| !m.had_html) else { continue };
        let doc = s.message_doc().unwrap();
        assert!(doc.blocks.is_empty() && doc.body == m.text);
        seen += 1;
    }
    assert!(seen > 0);
    done(s);
}
