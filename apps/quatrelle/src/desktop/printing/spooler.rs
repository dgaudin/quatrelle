// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Printers on Windows, through `winprint` (safe wrappers over the Win32 print spooler and the
//! print tickets): which there are, what each can do, and the PDF drawn to one by Windows' own
//! reader (`Windows.Data.Pdf`), as Edge's print does. No other program is started.
//!
//! What Windows' reader is given is always Quatrelle's own PDF: a PDF attached was turned to
//! pictures before it got in. Everything here runs on a thread of its own: a driver may take
//! seconds to say what it can do, and its queue longer. `winprint` reads what the driver answers,
//! and can break down on it: each call is made behind the guards of `printing.rs`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use quatrelle_engine::Paper;
use quatrelle_ui_egui::{Abilities, PrintJob, PrintOutcome, Printer, Sides};
use winprint::printer::{DxgiPrintContextError, FilePrinter as _, PrinterDevice, TimedPrinter as _, WinPdfPrinter, WinPdfPrinterError};
use winprint::ticket::{
    Copies, FeatureOptionPackWithPredefined as _, PredefinedDuplexType, PredefinedPageOrientation, PrintCapabilities, PrintTicket, PrintTicketBuilder,
};

use super::file::JobFile;

/// How long a document has to get to the queue: a big one on a slow driver takes minutes, and it
/// can be stopped meanwhile.
const SEND_WAIT: Duration = Duration::from_secs(20 * 60);
/// How long one stopped has to end. Stopped between two pages it's cancelled at once; once the
/// spooler has the last one, nothing but the queue stops it.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// Most printers listed.
const MAX_PRINTERS: usize = 200;

/// The printers there are, the user's default one told; none when they couldn't be asked for.
pub(super) fn printers() -> Option<Vec<Printer>> {
    let default = PrinterDevice::user_default().ok().flatten().map(|d| d.name().to_string());
    let all = PrinterDevice::all().inspect_err(|e| log::warn!("printing: the printers couldn't be listed: {}", whole(e))).ok()?;
    Some(all.into_iter().take(MAX_PRINTERS).map(|d| Printer { default: default.as_deref() == Some(d.name()), id: d.name().to_string() }).collect())
}

/// What `printer` can do, as its driver says.
pub(super) fn abilities(printer: &str) -> Abilities {
    let Ok(device) = PrinterDevice::by_os_name(printer) else { return Abilities::default() };
    let can = match PrintCapabilities::fetch(&device) {
        Ok(c) => c,
        Err(e) => {
            log::warn!("printing: what {printer:?} can do isn't known: {}", whole(&e));
            return Abilities::default();
        }
    };
    let mut a = Abilities::default();
    for media in can.page_media_sizes().take(1_000) {
        if let Some(code) = Paper::SIZES.iter().find(|(_, p, _)| is_paper(&media, *p)).map(|(code, ..)| *code)
            && !a.papers.contains(&code)
        {
            a.papers.push(code);
        }
    }
    let both = can
        .duplexes()
        .any(|d| matches!(d.as_predefined_name(), Some(PredefinedDuplexType::TwoSidedLongEdge | PredefinedDuplexType::TwoSidedShortEdge)));
    a.two_sided = Some(both);
    // One that doesn't say how many it makes is given them in the document.
    a.copies = Some(can.max_copies().map_or(1, |c| c.0.max(1)));
    a
}

/// Whether a printer's paper is `paper`, within a millimetre.
fn is_paper(media: &winprint::ticket::PageMediaSize, paper: Paper) -> bool {
    let (w, h) = paper.tenths_of_mm();
    let size = media.size();
    let near = |microns: u32, tenths: u32| microns.abs_diff(tenths.saturating_mul(100)) <= 1_000;
    near(size.width_in_micron(), w) && near(size.height_in_micron(), h)
}

/// `job` drawn to its printer (the user's default one when it names none); given up once
/// `stop`ped, whatever the spooler does with it then.
pub(super) fn print(job: PrintJob, stop: &Arc<AtomicBool>) -> PrintOutcome {
    super::stoppable(stop, STOP_WAIT, move |stop, begun| send(&job, stop, begun).unwrap_or_else(PrintOutcome::Failed))
}

fn send(job: &PrintJob, stop: &AtomicBool, begun: &AtomicBool) -> Result<PrintOutcome, String> {
    let device = match &job.printer {
        Some(name) => PrinterDevice::by_os_name(name).map_err(|e| whole(&e))?,
        None => PrinterDevice::user_default().map_err(|e| whole(&e))?.ok_or(quatrelle_ui_egui::NO_DEFAULT_PRINTER)?,
    };
    let ticket = ticket(&device, job)?;
    let file = JobFile::new(&job.title, &job.pdf)?;
    let mut printer = WinPdfPrinter::new(device);
    printer.set_timeout(Some(SEND_WAIT));
    let sent = printer.print_with_progress(file.path(), ticket, &mut |_| {
        // The queue has the document from here on.
        begun.store(true, Ordering::SeqCst);
        if stop.load(Ordering::SeqCst) { std::ops::ControlFlow::Break(()) } else { std::ops::ControlFlow::Continue(()) }
    });
    match sent {
        Ok(winprint::printer::PrintOutcome::Completed) => Ok(PrintOutcome::Sent),
        Ok(winprint::printer::PrintOutcome::Canceled) => Ok(PrintOutcome::Cancelled),
        // Every page was given over, and what became of them isn't known.
        Err(WinPdfPrinterError::DxgiPrintContextError(
            e @ (DxgiPrintContextError::TimedOut(_) | DxgiPrintContextError::FailedToClosePrintControl(_)),
        )) => Ok(PrintOutcome::Perhaps(whole(&e))),
        Err(e) => Err(whole(&e)),
    }
}

/// What the printer is told: its own settings, with the paper, the way it's turned, the sides and
/// the copies asked for, as far as it has them; but for the copies, never fewer than asked.
fn ticket(device: &PrinterDevice, job: &PrintJob) -> Result<PrintTicket, String> {
    let own = || match job.copies {
        0 | 1 => Ok(PrintTicket::default_for(device).unwrap_or_default()),
        _ => Err(quatrelle_ui_egui::COPIES_NOT_SAID.to_string()),
    };
    let Ok(can) = PrintCapabilities::fetch(device) else { return own() };
    let Ok(mut ticket) = PrintTicketBuilder::new(device) else { return own() };
    let told = |what: &str, r: Result<(), winprint::ticket::PrintTicketBuilderError>| {
        if let Err(e) = r {
            log::warn!("printing: the printer doesn't take {what}: {}", whole(&e));
        }
    };
    if let Some(media) = can.page_media_sizes().find(|m| is_paper(m, job.paper)) {
        told("the paper", ticket.merge(media));
    }
    let turned = if job.landscape { PredefinedPageOrientation::Landscape } else { PredefinedPageOrientation::Portrait };
    if let Some(o) = can.page_orientations().find(|o| o.as_predefined_name() == Some(turned)) {
        told("the page's way", ticket.merge(o));
    }
    if let Some(sides) = job.sides {
        let wanted = match sides {
            Sides::One => PredefinedDuplexType::OneSided,
            Sides::LongEdge => PredefinedDuplexType::TwoSidedLongEdge,
            Sides::ShortEdge => PredefinedDuplexType::TwoSidedShortEdge,
        };
        if let Some(d) = can.duplexes().find(|d| d.as_predefined_name() == Some(wanted)) {
            told("the sides", ticket.merge(d));
        }
    }
    if job.copies > 1 {
        ticket.merge(Copies(job.copies)).map_err(|e| format!("the printer doesn't take the copies: {}", whole(&e)))?;
    }
    ticket.build().or_else(|_| own())
}

/// An error with what caused it, each in its own words, fit to be shown.
fn whole(e: &dyn std::error::Error) -> String {
    let mut said = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause.filter(|_| said.len() < 500) {
        said = format!("{said}: {c}");
        cause = c.source();
    }
    super::said(&said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_printers_are_listed_and_one_that_isnt_there_says_so() {
        assert!(printers().is_some());
        assert_eq!(abilities("No such printer"), Abilities::default());
        let job = PrintJob {
            title: "x".into(),
            pdf: b"%PDF-1.7".to_vec(),
            printer: Some("No such printer".into()),
            copies: 1,
            paper: Paper::A4,
            landscape: false,
            sides: None,
        };
        assert!(matches!(print(job, &Arc::default()), PrintOutcome::Failed(_)));
    }

    /// A document with an upright setup and one on its side, printed for real by the driver of
    /// "Microsoft Print to PDF" to a file: never on paper. It needs a printer whose port is a
    /// file, named by `QUATRELLE_PRINTER` (its file by `QUATRELLE_PRINTED`):
    /// `Add-PrinterPort -Name <file>; Add-Printer -Name <name> -DriverName 'Microsoft Print To PDF' -PortName <file>`.
    #[test]
    #[ignore = "needs a printer whose port is a file"]
    fn a_document_is_printed_to_a_file() {
        use quatrelle_engine::print::{Doc, Setup, pdf};
        let (Ok(printer), Ok(file)) = (std::env::var("QUATRELLE_PRINTER"), std::env::var("QUATRELLE_PRINTED")) else {
            panic!("QUATRELLE_PRINTER and QUATRELLE_PRINTED say which");
        };
        let a = abilities(&printer);
        println!("{a:?}");
        assert!(a.papers.contains(&"a4") && a.papers.contains(&"letter"));
        for (paper, landscape) in [(Paper::A4, false), (Paper::LETTER, true)] {
            let _ = std::fs::remove_file(&file);
            let setup = Setup { landscape, ..Setup::on(paper) };
            let doc = Doc { title: "Storyboard review".into(), body: "One line\n".repeat(120), setup, ..Default::default() };
            let job = PrintJob {
                title: "Storyboard: review?".into(),
                pdf: pdf(&doc, None).unwrap(),
                printer: Some(printer.clone()),
                copies: 1,
                paper,
                landscape,
                sides: None,
            };
            let began = std::time::Instant::now();
            assert_eq!(print(job, &Arc::default()), PrintOutcome::Sent);
            println!("{paper:?} {landscape}: {:?}", began.elapsed());
            let written = (0..100).find_map(|_| {
                std::thread::sleep(Duration::from_millis(100));
                std::fs::read(&file).ok().filter(|b| b.windows(5).any(|w| w == b"%%EOF"))
            });
            let written = written.expect("the printed file");
            let text = String::from_utf8_lossy(&written).into_owned();
            println!("{}", text.split("/MediaBox").nth(1).unwrap_or_default().chars().take(40).collect::<String>());
            assert!(written.len() > 1_000);
        }
        // Stopped before it began, nothing is printed.
        let doc = pdf(&Doc { title: "x".into(), ..Default::default() }, None).unwrap();
        let job = PrintJob { title: "x".into(), pdf: doc, printer: Some(printer), copies: 1, paper: Paper::A4, landscape: false, sides: None };
        assert_eq!(print(job, &Arc::new(AtomicBool::new(true))), PrintOutcome::Cancelled);
    }
}
