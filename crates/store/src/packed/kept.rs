// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How a file is kept in a data file: compressed when that helps, whole or in pieces.

use super::*;

/// The main table: path inside the account's folder → bytes.
pub(super) const FILES: TableDefinition<&str, &[u8]> = TableDefinition::new("files");
/// Big files in pieces: (path, piece) → bytes. The database gives a value whole runs of pages,
/// doubling (a 300 KB message took 512 KB, and imported mail half again its size in waste), so a
/// big file goes in pieces that each fill their pages, and `FILES` keeps a note of it.
pub(super) const PIECES: TableDefinition<(&str, u32), &[u8]> = TableDefinition::new("pieces");
/// The note in `FILES` for a file kept in pieces: this, then its length (8 bytes, little-endian).
/// A file that itself starts with this or [`DEFLATED`] is never kept raw ([`pack`]).
pub(super) const PIECED: &[u8] = b"\0Quatrelle:pieces\0";

/// The note as the fork wrote it before it took its name (see `legacy`): a data file keeps it in
/// its own bytes, so the rename can't simply replace them, and both are read.
const PIECED_OLD: &[u8] = crate::legacy::OLD_PIECED;
/// Files up to this size (as kept: compressed when that helps) stay whole: one page's worth. A
/// bigger value took the next power of two of pages, so it goes in pieces.
pub(super) const WHOLE_MAX: usize = PAGE - PAGE_SLACK;
/// A file kept compressed starts with this, then its deflate stream.
pub(super) const DEFLATED: &[u8] = b"\0Quatrelle:deflate\0";

/// The same, as the fork wrote it before it took its name (see `legacy`): read too.
const DEFLATED_OLD: &[u8] = crate::legacy::OLD_DEFLATED;
/// Files smaller than this aren't worth compressing: they're kept as fixed codes ([`fixed`]).
pub(super) const DEFLATE_MIN: usize = 1024;
/// The most a compressed file may come to (a crafted data file can't fill the memory).
pub(super) const INFLATE_MAX: u64 = 1 << 30;
/// The most set aside at once for a file, before it's read: a file in pieces has a note that says
/// how long it is, and a crafted one can say 1 GiB with no pieces at all.
const RESERVE_MAX: usize = 64 << 20;

#[cfg(test)]
thread_local! {
    /// The most bytes a read of this thread has inflated (the tests' measure of what a read held).
    pub(super) static MOST_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A file as kept: compressed (fast deflate) when that saves a tenth or more — always, for one
/// that starts as a compressed file or a note does; a small one as fixed codes ([`fixed`]),
/// never as its own bytes.
///
/// miniz_oxide is called directly rather than through flate2: in the app, another crate turns
/// flate2's zlib-rs backend on for everyone, and its fastest level (static Huffman tables) kept
/// base64 attachments at 0.995 of their size, so they were stored raw; miniz's level 1 keeps
/// them at about 0.76, and is faster. The stream is the same raw deflate either way.
pub(super) fn pack(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    // A file that starts with one of the data file's own markers (a message can: its bytes are
    // the server's) is kept compressed however little that saves: kept raw, it would be read
    // back as a compressed one, or as the note of one in pieces. Compressed, it reads back as
    // it came, in every build.
    if bytes.starts_with(DEFLATED) || bytes.starts_with(DEFLATED_OLD) || bytes.starts_with(PIECED) || bytes.starts_with(PIECED_OLD) {
        let stream = miniz_oxide::deflate::compress_to_vec(bytes, 1);
        let mut out = Vec::with_capacity(DEFLATED.len() + stream.len());
        out.extend_from_slice(DEFLATED);
        out.extend_from_slice(&stream);
        return out.into();
    }
    if bytes.len() < DEFLATE_MIN {
        return fixed(bytes).into();
    }
    let stream = miniz_oxide::deflate::compress_to_vec(bytes, 1);
    let kept = DEFLATED.len().saturating_add(stream.len());
    if kept >= bytes.len() - bytes.len() / 10 {
        return bytes.into();
    }
    let mut out = Vec::with_capacity(kept);
    out.extend_from_slice(DEFLATED);
    out.extend_from_slice(&stream);
    out.into()
}

/// A small file as kept: [`DEFLATED`], then one deflate block of fixed codes (RFC 1951, 3.2.6),
/// each byte its literal's code. Mail kept on disk isn't there to be read as it came by another
/// program reading the data file, a scanner taking one message's script for the whole file:
/// compressed, a small message would come out as a stored block, its own bytes again (no deflate
/// setting rules those out), so it's written here. Every build reads it as a compressed file.
/// It comes to at most an eighth more, and a few bytes.
fn fixed(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DEFLATED.len() + bytes.len() + bytes.len() / 8 + 3);
    out.extend_from_slice(DEFLATED);
    // Bits go from each byte's lowest; under 8 wait in `held`, never more than 16 with a code.
    let (mut held, mut count) = (0u32, 0u32);
    let mut put = |out: &mut Vec<u8>, bits: u32, len: u32| {
        held |= bits << count;
        count += len;
        while count >= 8 {
            out.push(held.to_le_bytes()[0]);
            held >>= 8;
            count -= 8;
        }
    };
    // The last block (1), of fixed codes (01).
    put(&mut out, 0b011, 3);
    for &b in bytes {
        // Literals 0 to 143 have 8-bit codes from 0x30, the rest 9-bit codes from 0x190; a
        // Huffman code goes from its highest bit.
        let (code, len) = if b < 144 { (0x30 + u32::from(b), 8) } else { (0x190 + u32::from(b) - 144, 9) };
        put(&mut out, code.reverse_bits() >> (32 - len), len);
    }
    // The block's end: code 256, seven zero bits.
    put(&mut out, 0, 7);
    if count > 0 {
        out.push(held.to_le_bytes()[0]);
    }
    out
}

/// Whether a file as kept (or its first piece) is compressed: it says so in its first bytes.
pub(super) fn deflated(kept: &[u8]) -> bool {
    kept.starts_with(DEFLATED) || kept.starts_with(DEFLATED_OLD)
}

/// A file as kept, back as it was written (what the tests read a value as kept with).
#[cfg(test)]
pub(super) fn unpack(kept: Vec<u8>) -> io::Result<Vec<u8>> {
    unpack_capped(kept, None)
}

/// A file as kept, back as it was written: inflated to [`INFLATE_MAX`] at most (past it, damaged).
/// With a read's `cap`, at most that: refused as it is inflated past it, never more than the cap
/// and a byte held ([`crate::files::too_large`]); without one, as every read always was.
fn unpack_capped(kept: Vec<u8>, cap: Option<u64>) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let Some(stream) = kept.strip_prefix(DEFLATED).or_else(|| kept.strip_prefix(DEFLATED_OLD)) else {
        return match cap {
            Some(max) if kept.len() as u64 > max => Err(crate::files::too_large()),
            _ => Ok(kept),
        };
    };
    let most = inflated_most(cap);
    let mut out = Vec::with_capacity(stream.len().saturating_mul(3).min(RESERVE_MAX).min(usize::try_from(most).unwrap_or(usize::MAX)));
    flate2::read::DeflateDecoder::new(stream).take(most + 1).read_to_end(&mut out)?;
    #[cfg(test)]
    MOST_READ.with(|m| m.set(m.get().max(out.len())));
    if out.len() as u64 > most {
        return Err(too_big(cap));
    }
    Ok(out)
}

/// The most a file may come to once inflated: [`INFLATE_MAX`], or a read's lower cap.
fn inflated_most(cap: Option<u64>) -> u64 {
    cap.map_or(INFLATE_MAX, |max| max.min(INFLATE_MAX))
}

/// A file that comes to more than a read takes: past the read's own cap, too large for it; past
/// [`INFLATE_MAX`], damaged (what every read says of it).
fn too_big(cap: Option<u64>) -> io::Error {
    match cap {
        Some(max) if max < INFLATE_MAX => crate::files::too_large(),
        _ => io::Error::new(io::ErrorKind::InvalidData, "a compressed file is too big"),
    }
}
/// The database's page, and what a page run needs besides the value (its header and the key).
pub(super) const PAGE: usize = 4096;
pub(super) const PAGE_SLACK: usize = 512;

/// The sizes a file of `len` bytes is cut into: pieces filling 16 pages, then the rest in pieces
/// filling 8, 4, 2 and 1 (the last one smaller).
pub(super) fn piece_sizes(len: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut left = len;
    while left > 0 {
        let fits = [16usize, 8, 4, 2, 1].into_iter().map(|pages| pages * PAGE - PAGE_SLACK).find(|cap| *cap <= left);
        let n = fits.unwrap_or(left).min(left);
        out.push(n);
        left -= n;
    }
    out
}

/// A file kept in pieces: its length.
pub(super) fn pieced_len(note: &[u8]) -> Option<u64> {
    let rest = note.strip_prefix(PIECED).or_else(|| note.strip_prefix(PIECED_OLD))?;
    Some(u64::from_le_bytes(rest.get(..8)?.try_into().ok()?))
}

/// An account's tables in a write transaction: files whole or in pieces.
pub(super) struct Tables<'t> {
    pub(super) files: redb::Table<'t, &'static str, &'static [u8]>,
    pub(super) pieces: redb::Table<'t, (&'static str, u32), &'static [u8]>,
}

impl Tables<'_> {
    pub(super) fn has(&self, key: &str) -> io::Result<bool> {
        Ok(self.files.get(key).map_err(other)?.is_some())
    }

    /// Keep `bytes` at `key` (replacing what was there), compressed when that helps.
    pub(super) fn put(&mut self, key: &str, bytes: &[u8]) -> io::Result<()> {
        self.put_kept(key, &pack(bytes))
    }

    /// Keep bytes already as kept (compressed or not), whole or in pieces.
    pub(super) fn put_kept(&mut self, key: &str, bytes: &[u8]) -> io::Result<()> {
        self.drop_pieces(key)?;
        if bytes.len() <= WHOLE_MAX {
            self.files.insert(key, bytes).map_err(other)?;
            return Ok(());
        }
        let mut note = PIECED.to_vec();
        note.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        self.files.insert(key, note.as_slice()).map_err(other)?;
        let mut at = 0;
        for (i, n) in piece_sizes(bytes.len()).into_iter().enumerate() {
            let piece = bytes.get(at..at + n).ok_or_else(|| other("piece out of range"))?;
            self.pieces.insert((key, u32::try_from(i).map_err(other)?), piece).map_err(other)?;
            at += n;
        }
        Ok(())
    }

    /// Take the file at `key` out: its bytes as kept (still compressed), when it was there.
    pub(super) fn take_kept(&mut self, key: &str) -> io::Result<Option<Vec<u8>>> {
        let Some(v) = self.files.remove(key).map_err(other)?.map(|g| g.value().to_vec()) else { return Ok(None) };
        let Some(len) = pieced_len(&v) else { return Ok(Some(v)) };
        let mut out = Vec::with_capacity(usize::try_from(len).unwrap_or(0).min(RESERVE_MAX));
        for (_, piece) in self.pieces.extract_from_if((key, 0)..=(key, u32::MAX), |_, _| true).map_err(other)?.flatten() {
            out.extend_from_slice(piece.value());
        }
        Ok(Some(out))
    }

    /// A file and its pieces gone, without reading what they held.
    pub(super) fn drop_kept(&mut self, key: &str) -> io::Result<()> {
        let pieced = self.files.remove(key).map_err(other)?.is_some_and(|g| pieced_len(g.value()).is_some());
        if pieced { self.drop_pieces(key) } else { Ok(()) }
    }

    fn drop_pieces(&mut self, key: &str) -> io::Result<()> {
        self.pieces.retain_in((key, 0)..=(key, u32::MAX), |_, _| false).map_err(other)
    }
}

/// A file from a read transaction: whole, or put together from its pieces, and uncompressed.
///
/// A compressed file in pieces is uncompressed as its pieces are read, never held compressed
/// whole besides: a source of 30 MB kept in 23 MB held both at once while it was uncompressed,
/// and the search index's readers, several such sources at a time, held most of what its pass
/// added to the app's memory.
pub(super) fn read_file(
    tx: &redb::ReadTransaction,
    files: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
) -> io::Result<Option<Vec<u8>>> {
    read_file_capped(tx, files, key, None)
}

/// [`read_file`], at most `max` bytes as written: a longer file is refused as it is read (one
/// kept whole before it is copied, a compressed one as it is inflated, one kept as it is in pieces
/// before its pieces are read), never held past `max` and a byte. Only a read that asks for it
/// has a cap: [`read_file`] reads a file of any length, as it always did.
pub(super) fn read_file_within(
    tx: &redb::ReadTransaction,
    files: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    max: u64,
) -> io::Result<Option<Vec<u8>>> {
    read_file_capped(tx, files, key, Some(max))
}

fn read_file_capped(
    tx: &redb::ReadTransaction,
    files: &impl ReadableTable<&'static str, &'static [u8]>,
    key: &str,
    cap: Option<u64>,
) -> io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    let Some(kept) = files.get(key).map_err(other)? else { return Ok(None) };
    // Kept whole and as it is, a value past the cap is refused before it is copied out.
    if let Some(max) = cap {
        let value = kept.value();
        if pieced_len(value).is_none() && !deflated(value) && value.len() as u64 > max {
            return Err(crate::files::too_large());
        }
    }
    let v = kept.value().to_vec();
    drop(kept);
    #[cfg(test)]
    MOST_READ.with(|m| m.set(m.get().max(v.len())));
    let Some(len) = pieced_len(&v) else { return unpack_capped(v, cap).map(Some) };
    let most = inflated_most(cap);
    let pieces = tx.open_table(PIECES).map_err(other)?;
    let mut reader = PieceReader { pieces: pieces.range((key, 0)..=(key, u32::MAX)).map_err(other)?, piece: None, at: 0, read: 0, failed: false };
    // Whether it's compressed: its first bytes, read before anything else (both prefixes are
    // the same length, so either is told from the same bytes).
    let mut head = Vec::with_capacity(DEFLATED.len());
    (&mut reader).take(DEFLATED.len() as u64).read_to_end(&mut head)?;
    let out = if head == DEFLATED || head == DEFLATED_OLD {
        let room = usize::try_from(len).unwrap_or(0).saturating_mul(3).min(RESERVE_MAX).min(usize::try_from(most).unwrap_or(usize::MAX));
        let mut out = Vec::with_capacity(room);
        let inflated = flate2::read::DeflateDecoder::new(&mut reader).take(most + 1).read_to_end(&mut out);
        #[cfg(test)]
        MOST_READ.with(|m| m.set(m.get().max(out.len())));
        if reader.failed {
            return Err(inflated.err().unwrap_or_else(|| io::Error::other("a piece couldn't be read")));
        }
        // Past a read's cap, refused at once: what follows isn't read.
        if cap.is_some() && out.len() as u64 > most {
            return Err(too_big(cap));
        }
        // What follows the stream, if anything, counted with the rest: a piece missing is told
        // as such whether or not the stream ended well without it.
        io::copy(&mut reader, &mut io::sink())?;
        if reader.read != len {
            return Err(pieces_missing(key));
        }
        inflated?;
        if out.len() as u64 > most {
            return Err(too_big(cap));
        }
        out
    } else {
        if let Some(max) = cap
            && len > max
        {
            return Err(crate::files::too_large());
        }
        let mut out = Vec::with_capacity(usize::try_from(len).unwrap_or(0).min(RESERVE_MAX));
        out.extend_from_slice(&head);
        reader.read_to_end(&mut out)?;
        if reader.read != len {
            return Err(pieces_missing(key));
        }
        out
    };
    Ok(Some(out))
}

fn pieces_missing(key: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{key}: pieces missing"))
}

/// A file's pieces read one after another, as one stream of its bytes as kept, counted.
struct PieceReader<'a> {
    pieces: redb::Range<'a, (&'static str, u32), &'static [u8]>,
    piece: Option<redb::AccessGuard<'a, &'static [u8]>>,
    /// How far into `piece`.
    at: usize,
    /// Bytes read, all told.
    read: u64,
    /// A piece couldn't be read (the error was given).
    failed: bool,
}

impl io::Read for PieceReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Some(p) = &self.piece {
                let rest = p.value().get(self.at..).unwrap_or_default();
                if !rest.is_empty() {
                    let n = rest.len().min(buf.len());
                    if let (Some(to), Some(from)) = (buf.get_mut(..n), rest.get(..n)) {
                        to.copy_from_slice(from);
                    }
                    self.at = self.at.saturating_add(n);
                    self.read = self.read.saturating_add(n as u64);
                    return Ok(n);
                }
            }
            match self.pieces.next() {
                Some(Ok((_, piece))) => {
                    self.piece = Some(piece);
                    self.at = 0;
                }
                Some(Err(e)) => {
                    self.failed = true;
                    return Err(other(e));
                }
                None => {
                    self.piece = None;
                    return Ok(0);
                }
            }
        }
    }
}

#[cfg(test)]
impl Packs {
    /// Whose pieces an account's data file holds, one for each, in order.
    pub(super) fn pieces_of(&self, account: &str) -> Vec<String> {
        use redb::ReadableTable;
        let tx = self.db(account, false).unwrap().unwrap().begin_read().unwrap();
        tx.open_table(PIECES).unwrap().iter().unwrap().flatten().map(|(k, _)| k.value().0.to_string()).collect()
    }
}
