// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Attachments made pages of what's printed: pictures, text, PDFs and attached messages, drawn
//! here (no other program is started for them); the others are named as not printed.
//!
//! What's hostile here: every byte of them. A PDF's pages are drawn to pictures with the reading
//! pane's bounds and guard (`look/thumbs.rs`), so none of what its sender wrote goes to the
//! printing system: only dots. Pictures are decoded within the bounds they're shown with. So many
//! pages and bytes are made at most, and what's past them is said.

use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_engine::print::{Block, Image, Run};
use quatrelle_engine::{PrintFile, PrintFileIs};

use super::*;
use crate::look::thumbs::{self, Fit};

/// Most pages made of all the PDFs attached, and most bytes of their pictures.
pub(crate) const MAX_SHEETS: usize = 200;
const MAX_BYTES: usize = 160 << 20;
/// The dots to an inch their pages are drawn at, and the longest side of a picture kept.
const DOTS: u32 = 200;
const MAX_PICTURE: u32 = 2_400;

/// How an attachment's printing goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Printed {
    /// All of it is in the pages.
    Whole,
    /// Its first pages, of so many.
    First(usize, usize),
    /// Not a kind drawn here.
    NotDrawn,
    /// It couldn't be read.
    Unreadable,
}

/// The attachments made pages: nothing yet, being made, or made.
#[derive(Default)]
pub(crate) enum Attached {
    #[default]
    None,
    Making(Arc<AtomicBool>, std::sync::mpsc::Receiver<Result<Made, String>>),
    Made(Arc<Made>),
}

/// What they came to: their pages, and how it went with each, in their order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Made {
    pub(crate) blocks: Vec<Block>,
    pub(crate) files: Vec<(String, Printed)>,
}

impl Drop for Attached {
    fn drop(&mut self) {
        if let Attached::Making(stop, _) = self {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// The pages of `files`, one after the other, each from the top of a page; given up when
/// `stop`ped. `fonts` draw the text of PDFs that don't carry theirs.
pub(crate) fn make(files: Vec<PrintFile>, fonts: &thumbs::Fonts, stop: &AtomicBool) -> Made {
    let mut out = Made::default();
    let (mut sheets, mut bytes) = (0usize, 0usize);
    for file in files {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let name = |out: &mut Made| {
            out.blocks.push(Block::PageBreak);
            out.blocks.push(Block::Text(vec![vec![Run { text: file.name.clone(), bold: true, size: Some(11.0), ..Default::default() }], Vec::new()]));
        };
        let how = match &file.what {
            PrintFileIs::Text(text) => {
                name(&mut out);
                out.blocks.push(Block::Text(text.lines().map(|l| vec![Run { text: l.replace('\t', "    "), ..Default::default() }]).collect()));
                Printed::Whole
            }
            PrintFileIs::Message(doc) => {
                name(&mut out);
                out.blocks.extend(memo(doc));
                Printed::Whole
            }
            PrintFileIs::Picture(data) => match picture(data).filter(|(i, _)| bytes.saturating_add(i.bytes()) <= MAX_BYTES) {
                Some((image, points)) => {
                    bytes += image.bytes();
                    name(&mut out);
                    out.blocks.push(Block::Picture { image, points: Some(points) });
                    Printed::Whole
                }
                None => Printed::Unreadable,
            },
            PrintFileIs::Pdf(data) => {
                let data = Arc::new(data.clone());
                let (mut done, mut total) = (0usize, 1usize);
                while done < total && sheets < MAX_SHEETS && bytes < MAX_BYTES && !stop.load(Ordering::Relaxed) {
                    let Some((page, count, points)) =
                        thumbs::pdf_page_on_paper(&data, done, Fit::Dots(DOTS), quatrelle_engine::print::MAX_SIDE, fonts.clone())
                    else {
                        break;
                    };
                    let Some(image) = dots(&page) else { break };
                    bytes += image.bytes();
                    total = count;
                    done += 1;
                    sheets += 1;
                    out.blocks.push(Block::Sheet { image, points: Some(points) });
                }
                match done {
                    0 => Printed::Unreadable,
                    n if n < total => Printed::First(n, total),
                    _ => Printed::Whole,
                }
            }
            PrintFileIs::Other => Printed::NotDrawn,
            PrintFileIs::Unreadable => Printed::Unreadable,
        };
        out.files.push((file.name.clone(), how));
    }
    out
}

/// An attached message as it prints: its title, its header, its body.
fn memo(doc: &Doc) -> Vec<Block> {
    let line = |text: &str, bold: bool, size: f32| vec![Run { text: text.to_string(), bold, size: Some(size), ..Default::default() }];
    let mut lines = vec![line(&doc.title, true, 14.0)];
    lines.extend(doc.header.iter().map(|(k, v)| {
        vec![Run { text: format!("{k}: "), bold: true, ..Default::default() }, Run { text: v.replace('\n', ", "), ..Default::default() }]
    }));
    lines.push(Vec::new());
    lines.extend(doc.body.lines().map(|l| line(l, false, 10.5)));
    let mut out = vec![Block::Text(lines)];
    out.extend(doc.blocks.iter().cloned());
    out
}

/// A picture of a message's body: its dots, at most `side` across and down, and its own size.
/// Behind the decoder's own guard and bounds, as one attached is.
pub(crate) fn body_picture(data: &[u8], side: u32) -> Option<(Image, (f32, f32))> {
    let (img, _, own) = crate::reading::decode_pixels_bounded(data, side, u32::MAX)?;
    Some((dots(&img)?, (own.x, own.y)))
}

/// A picture attached, and its size on paper, 96 dots to an inch.
fn picture(data: &[u8]) -> Option<(Image, (f32, f32))> {
    let (img, _, own) = crate::reading::decode_pixels_bounded(data, MAX_PICTURE, u32::MAX)?;
    Some((dots(&img)?, (own.x * 0.75, own.y * 0.75)))
}

/// A picture's dots on white paper.
fn dots(img: &egui::ColorImage) -> Option<Image> {
    let rgba: Vec<u8> = img
        .pixels
        .iter()
        .flat_map(|p| {
            // What's see-through lets the paper's white through (the colours have their share already).
            let white = 255 - p.a();
            [p.r().saturating_add(white), p.g().saturating_add(white), p.b().saturating_add(white), 255]
        })
        .collect();
    Image::over_white(u32::try_from(img.size[0]).ok()?, u32::try_from(img.size[1]).ok()?, &rgba)
}
