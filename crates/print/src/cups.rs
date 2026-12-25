// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! CUPS as its programs speak: what `lpstat` and `lpoptions` say of the printers, and what `lp` is
//! told. Pure text: the app runs the programs (each argument on its own, never a shell).
//!
//! What they say isn't Quatrelle's: a printer found on the network chose its own name, and a print
//! server its answers. A name that isn't one CUPS allows is left out, and so many printers and
//! papers are kept at most.

use crate::Paper;

/// Most printers listed, and the longest name one has (CUPS' own limit).
const MAX_PRINTERS: usize = 200;
const MAX_NAME: usize = 127;
/// Most of an answer read, in lines and in words of one.
const MAX_LINES: usize = 2_000;
const MAX_CHOICES: usize = 500;

/// Which sides of the paper are printed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sides {
    #[default]
    One,
    /// Both, turned as a book's leaves (on the long edge of the paper).
    LongEdge,
    /// Both, turned as a calendar's (on the short one).
    ShortEdge,
}

/// What a printer can do, as far as it says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Abilities {
    /// The papers it takes, by their names in [`Paper::SIZES`]; none: it didn't say.
    pub papers: Vec<&'static str>,
    /// The one it's set to.
    pub paper: Option<&'static str>,
    /// Whether it prints on both sides; `None`: it didn't say.
    pub two_sided: Option<bool>,
    /// Most copies it makes by itself; `None`: it didn't say.
    pub copies: Option<u16>,
}

/// Whether `name` is one CUPS gives a printer (or an instance of one, `printer/instance`): no
/// space, no control or invisible character, none that means something in its addresses, and
/// nothing an option could be taken for.
pub fn is_printer(name: &str) -> bool {
    let ok = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['-', '.'])
            && part.chars().all(|c| {
                !c.is_whitespace() && !c.is_control() && !crate::face::ignorable(c) && !matches!(c, '/' | '#' | '\\' | '"' | '\'' | '`' | '$')
            })
    };
    name.len() <= MAX_NAME
        && match name.split_once('/') {
            Some((printer, instance)) => ok(printer) && ok(instance),
            None => ok(name),
        }
}

/// The printers `lpstat -e` lists, one to a line.
pub fn printers(said: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in said.lines().take(MAX_LINES) {
        let name = line.split_whitespace().next().unwrap_or_default();
        if is_printer(name) && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
        if out.len() >= MAX_PRINTERS {
            break;
        }
    }
    out
}

/// The default printer `lpstat -d` says, in English (`system default destination: Studio`).
pub fn default_printer(said: &str) -> Option<String> {
    let name = said.lines().take(MAX_LINES).find_map(|l| l.strip_prefix("system default destination:"))?.trim();
    is_printer(name).then(|| name.to_string())
}

/// What a printer can do, as `lpoptions -p <printer> -l` lists it: an option to a line, its
/// choices after it, the one it's set to starred (`PageSize/Media Size: A5 *A4 Letter`).
pub fn abilities(said: &str) -> Abilities {
    let mut a = Abilities::default();
    for line in said.lines().take(MAX_LINES) {
        let Some((option, choices)) = line.split_once(':') else { continue };
        let key = option.split('/').next().unwrap_or_default().trim().to_ascii_lowercase();
        let choices = || choices.split_whitespace().take(MAX_CHOICES).map(|c| (c.trim_start_matches('*'), c.starts_with('*')));
        match key.as_str() {
            "pagesize" | "media" => {
                for (choice, set) in choices() {
                    let Some(code) = paper_named(choice) else { continue };
                    if !a.papers.contains(&code) {
                        a.papers.push(code);
                    }
                    if set {
                        a.paper = Some(code);
                    }
                }
            }
            "sides" | "duplex" | "efduplex" | "kd03duplex" | "jclduplex" => {
                let both = choices().any(|(c, _)| {
                    let c = c.to_ascii_lowercase();
                    c.contains("tumble") || c.starts_with("two-sided") || c == "true" || c == "duplex"
                });
                a.two_sided = Some(a.two_sided == Some(true) || both);
            }
            _ => {}
        }
    }
    a
}

/// A paper as a printer's description names it: the PWG's name, or its maker's (`A4`, `Letter`,
/// `A4.Fullbleed`, `11x17`, `JB5`).
fn paper_named(choice: &str) -> Option<&'static str> {
    let base = choice.split('.').next().unwrap_or_default().to_ascii_lowercase();
    match base.as_str() {
        "jb5" | "jisb5" => Some("b5"),
        "b5" | "isob5" => None,
        "11x17" | "ledger" => Some("tabloid"),
        _ => Paper::named(&choice.to_ascii_lowercase()).or_else(|| Paper::named(&base)).and_then(Paper::code),
    }
}

/// What `lp` is told to print a file, but the file itself (which goes after `--`): its title, the
/// printer (the default one when none), how many copies, the paper and its sides.
pub fn lp_arguments(title: &str, printer: Option<&str>, copies: u16, paper: Option<Paper>, sides: Option<Sides>) -> Vec<String> {
    let mut args: Vec<String> = vec!["-t".into(), title.into()];
    if let Some(p) = printer {
        args.extend(["-d".into(), p.into()]);
    }
    if copies > 1 {
        // Whole documents one after the other, not each page so many times.
        args.extend(["-n".into(), copies.min(crate::MAX_COPIES).to_string(), "-o".into(), "collate=true".into()]);
    }
    if let Some(name) = paper.and_then(Paper::pwg) {
        args.extend(["-o".into(), format!("media={name}")]);
    }
    if let Some(sides) = sides {
        let said = match sides {
            Sides::One => "one-sided",
            Sides::LongEdge => "two-sided-long-edge",
            Sides::ShortEdge => "two-sided-short-edge",
        };
        args.extend(["-o".into(), format!("sides={said}")]);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printers_are_read_by_name() {
        let said = "Studio_Laser\nPhoto-A3\nStudio_Laser\n\nEntrée\nDesk/draft\n";
        assert_eq!(printers(said), ["Studio_Laser", "Photo-A3", "Entrée", "Desk/draft"]);
        assert_eq!(default_printer("system default destination: Studio_Laser\n").as_deref(), Some("Studio_Laser"));
        assert_eq!(default_printer("no system default destination\n"), None);
    }

    /// A printer on the network chooses its name: one that could be taken for an option, a path, a
    /// command, or that hides what it is isn't offered.
    #[test]
    fn a_printer_with_a_hostile_name_is_left_out() {
        for name in
            ["-oraw", "--", "../etc", "a/b/c", "a#b", "$(id)", "`id`", "a\"b", "x\u{202E}y", "x\u{200B}y", "\u{7}", "", "/", "a/", "/a", "a/-o"]
        {
            assert!(!is_printer(name), "{name:?}");
        }
        assert!(!is_printer(&"n".repeat(MAX_NAME + 1)));
        assert_eq!(printers("-oraw\nGood\nx\u{202E}y\n"), ["Good"]);
        assert_eq!(default_printer("system default destination: -oraw"), None);
        assert!(printers(&(0..100_000).map(|i| format!("p{i}\n")).collect::<String>()).len() <= MAX_PRINTERS);
    }

    #[test]
    fn what_a_printer_can_do() {
        let said = "PageSize/Media Size: Photo4x6 A5 *A4 Letter Legal JB5 B5 A3 11x17 A4.Fullbleed Custom.WIDTHxHEIGHT\n\
                    Duplex/2-Sided Printing: *None DuplexNoTumble DuplexTumble\nColorModel/Output Mode: Gray *RGB\n";
        let a = abilities(said);
        assert_eq!(a.papers, ["a5", "a4", "letter", "legal", "b5", "a3", "tabloid"]);
        assert_eq!((a.paper, a.two_sided), (Some("a4"), Some(true)));
        // One printed by IPP says it its own way; one that prints on one side says that, or nothing.
        assert_eq!(abilities("sides/Sides: *one-sided two-sided-long-edge\nmedia/Media: *na_letter_8.5x11in iso_a4_210x297mm").two_sided, Some(true));
        assert_eq!(abilities("media/Media: *na_letter_8.5x11in iso_a4_210x297mm").papers, ["letter", "a4"]);
        assert_eq!(abilities("Duplex/Duplex: *None").two_sided, Some(false));
        assert_eq!(abilities("PageSize/Media Size: *A4"), Abilities { papers: vec!["a4"], paper: Some("a4"), ..Default::default() });
        for odd in ["", ":", "PageSize", "PageSize/:", "PageSize/x: *", &"PageSize: ".repeat(50_000), &"a\n".repeat(50_000)] {
            assert_eq!(abilities(odd).papers, Vec::<&str>::new(), "{}", odd.len());
        }
    }

    #[test]
    fn what_lp_is_told() {
        assert_eq!(lp_arguments("Agenda", None, 1, None, None), ["-t", "Agenda"]);
        let args = lp_arguments("-d other; rm", Some("Studio"), 3, Some(Paper::A4), Some(Sides::LongEdge));
        assert_eq!(
            args,
            [
                "-t",
                "-d other; rm",
                "-d",
                "Studio",
                "-n",
                "3",
                "-o",
                "collate=true",
                "-o",
                "media=iso_a4_210x297mm",
                "-o",
                "sides=two-sided-long-edge"
            ]
        );
        assert!(lp_arguments("x", None, u16::MAX, None, None).contains(&"999".to_string()));
    }
}
