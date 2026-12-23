// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sound server of Linux and the BSDs, PulseAudio or PipeWire (which speaks the same protocol),
//! over its socket: no library of the system is linked.
//!
//! The `pulseaudio` crate reads and writes the messages; the connection is ours. Its own client
//! waits for ever for a server that doesn't answer, and passes over what matters here: the
//! microphone or the speakers taken away. One connection serves one recording or one sound, on
//! the thread that asked for it, and closing it is what closes the device.
//!
//! The server is the user's own, but what it says is bounded all the same: a message's size, how
//! long an answer may take, and how much sound it may ask for.

use std::ffi::{CStr, CString, OsString};
use std::io::{self, Read, Write};
use std::ops::ControlFlow;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pulseaudio::protocol::{
    self, AuthParams, AuthReply, ChannelMap, ChannelVolume, Command, CommandReply, CommandTag, CreatePlaybackStreamReply, CreateRecordStreamReply,
    GetSourceInfo, PlaybackStreamParams, Prop, Props, PulseError, RecordStreamParams, SampleFormat, SampleSpec, ServerInfo, SetClientNameReply,
    TagStructReader,
    stream::{BufferAttr, StreamFlags},
};
use quatrelle_sound::{Format, VOICE_RATE};
use quatrelle_ui_egui::{APP_ID, Trouble};

use super::{AHEAD, Device, Ear, Next, TICK, Voice};

/// How long the server has to let us in and open the device.
const ANSWER: Duration = Duration::from_secs(4);
/// How often the server is asked whether a microphone that gives nothing but silence is muted.
const LOOK: Duration = Duration::from_secs(1);
/// The largest message read: the server sends sound by a few tens of kilobytes.
const MAX_MESSAGE: usize = 1 << 20;
/// The most sound sent at once, in bytes.
const MAX_PIECE: usize = 32 << 10;
/// How long a cookie is, in bytes: the server refuses any other length.
const COOKIE: usize = 256;
/// Four bytes a sample.
const SAMPLE: usize = 4;
/// What the speakers are given: the server fits it to them.
const SPEAKERS: Format = Format { channels: 2, rate: 48_000 };

/// The user's sound server.
pub(super) struct Pulse {
    connect: Box<dyn Fn() -> io::Result<UnixStream> + Send + Sync>,
    answer: Duration,
}

impl Default for Pulse {
    fn default() -> Self {
        Self { connect: Box::new(connect), answer: ANSWER }
    }
}

impl Pulse {
    #[cfg(test)]
    pub(super) fn on(connect: impl Fn() -> io::Result<UnixStream> + Send + Sync + 'static, answer: Duration) -> Self {
        Self { connect: Box::new(connect), answer }
    }

    fn link(&self) -> Result<Link, Trouble> {
        let until = Instant::now() + self.answer;
        let socket = (self.connect)().map_err(|e| {
            log::info!("no sound server: {e}");
            Trouble::NoSound
        })?;
        Link::open(socket, until)
    }
}

impl Device for Pulse {
    fn listen(&self, ear: &mut dyn Ear) -> Result<(), Trouble> {
        let mut link = self.link()?;
        let (microphone, muted) = link.microphone()?;
        // Muted or not, it opens: the user may turn it on on the way.
        ear.muted(muted);
        let asked = RecordStreamParams {
            // What the file is made of: the server fits the microphone to it.
            sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 1, sample_rate: VOICE_RATE },
            channel_map: ChannelMap::mono(),
            source_name: Some(microphone.clone()),
            buffer_attr: BufferAttr { fragment_size: bytes_in(Format { channels: 1, rate: VOICE_RATE }, 2 * TICK), ..BufferAttr::default() },
            flags: flags(),
            props: named(Prop::MediaName, c"Voice message"),
            ..RecordStreamParams::default()
        };
        // Let go while the server took its time: the microphone isn't asked for, nor waited for once
        // it is (a wireless headset takes seconds), which ends the connection and closes it.
        let wanted = || ear.wanted();
        if !wanted() {
            return Ok(());
        }
        let stream: CreateRecordStreamReply =
            link.ask_while(&Command::CreateRecordStream(asked), &wanted).map_err(|e| e.trouble(Trouble::NoMicrophone))?;
        let format = shape(stream.sample_spec)?;
        let mut kept = Vec::new();
        // Whether it gives nothing but silence, and what was last asked about that, when, and
        // whether it was answered: one question at a time, or a server that takes longer than the
        // time between two would never be heard.
        let (mut hushed, mut asked): (bool, Option<(u32, Instant, bool)>) = (false, None);
        loop {
            let went_on = match link.next()? {
                Some(Said::Sound(channel, bytes)) if channel == stream.channel => {
                    kept.extend(bytes);
                    let whole = kept.len() - kept.len() % (usize::from(format.channels) * SAMPLE);
                    let samples: Vec<f32> = kept.drain(..whole).as_slice().as_chunks().0.iter().copied().map(f32::from_le_bytes).collect();
                    if !samples.is_empty() {
                        let was = std::mem::replace(&mut hushed, samples.iter().all(|s| *s == 0.0));
                        // It begins: whether it was muted is asked now.
                        asked = asked.filter(|_| was);
                    }
                    ear.heard(format, &samples)
                }
                Some(Said::Reply(seq, about)) if asked.is_some_and(|(n, ..)| n == seq) => {
                    asked = asked.map(|(n, at, _)| (n, at, true));
                    if let Some(source) = source(&about, link.version) {
                        ear.muted(source.muted);
                    }
                    ear.heard(format, &[])
                }
                Some(Said::Gone(channel)) if channel == stream.channel => return Err(Trouble::Lost),
                _ => ear.heard(format, &[]),
            };
            if went_on == ControlFlow::Break(()) {
                return Ok(());
            }
            if hushed && asked.is_none_or(|(_, at, answered)| at.elapsed() >= if answered { LOOK } else { self.answer.max(LOOK) }) {
                asked = Some((link.send(&question(&microphone))?, Instant::now(), false));
            }
        }
    }

    fn speak(&self, voice: &mut dyn Voice) -> Result<(), Trouble> {
        let mut link = self.link()?;
        let frame = usize::from(SPEAKERS.channels) * SAMPLE;
        let asked = PlaybackStreamParams {
            sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: SPEAKERS.rate },
            channel_map: ChannelMap::stereo(),
            buffer_attr: BufferAttr {
                target_length: bytes_in(SPEAKERS, AHEAD),
                // Heard from the first sample on, and after a gap too: a sound shorter than what
                // the server would wait for by itself would never start.
                pre_buffering: frame as u32,
                minimum_request_length: bytes_in(SPEAKERS, TICK),
                ..BufferAttr::default()
            },
            flags: flags(),
            props: named(Prop::MediaName, c"Conversation"),
            ..PlaybackStreamParams::default()
        };
        let stream: CreatePlaybackStreamReply = link.ask(&Command::CreatePlaybackStream(asked)).map_err(|e| e.trouble(Trouble::NoSound))?;
        if shape(stream.sample_spec)? != SPEAKERS {
            return Err(Trouble::NoSound);
        }
        // What the server keeps ahead of what is heard, and how much of it is to be given.
        let mut target = usable(stream.buffer_attr.target_length);
        let mut room = (stream.requested_bytes as usize).min(target);
        let mut last = Last::None;
        loop {
            let waiting = match last {
                Last::None | Last::Heard => 0,
                // The server may have it all in the speakers' own buffer: it says when it is heard.
                Last::Given | Last::Asked(_) => (target.saturating_sub(room) / frame).max(1),
            };
            match voice.turn(SPEAKERS, waiting, room / frame) {
                Next::More(samples) if samples.is_empty() => {}
                Next::More(samples) => {
                    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).take(room).collect();
                    room -= bytes.len();
                    last = Last::Given;
                    link.give(stream.channel, &bytes)?;
                }
                Next::Forget => {
                    last = Last::None;
                    link.send(&Command::FlushPlaybackStream(stream.channel))?;
                }
                Next::Over if last == Last::Given => last = Last::Asked(link.send(&Command::DrainPlaybackStream(stream.channel))?),
                Next::Over => {}
                Next::Stop => return Ok(()),
            }
            match link.next()? {
                Some(Said::More(channel, bytes)) if channel == stream.channel => room = room.saturating_add(bytes as usize).min(target),
                Some(Said::Ahead(channel, bytes)) if channel == stream.channel => {
                    target = usable(bytes);
                    room = room.min(target);
                }
                Some(Said::Gone(channel)) if channel == stream.channel => return Err(Trouble::Lost),
                Some(Said::Reply(seq, _) | Said::Refused(seq, _)) if last == Last::Asked(seq) => last = Last::Heard,
                _ => {}
            }
        }
    }
}

/// Where the last of what was given is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    /// Nothing was given.
    None,
    /// With the server.
    Given,
    /// There too, and the server was asked by that number to say when it is heard.
    Asked(u32),
    Heard,
}

/// The stream stays with its device: when that goes away the stream goes with it, rather than
/// recording from another microphone or being heard from the computer's loudspeakers.
fn flags() -> StreamFlags {
    StreamFlags { no_move: true, adjust_latency: true, ..StreamFlags::default() }
}

/// How the server's volume and privacy panels name us.
fn named(prop: Prop, name: &CStr) -> Props {
    let mut props = Props::new();
    props.set(prop, name);
    props
}

/// How many bytes last `time`.
fn bytes_in(format: Format, time: Duration) -> u32 {
    let samples = u64::from(format.rate) * time.as_millis() as u64 / 1000;
    u32::try_from(samples * u64::from(format.channels) * SAMPLE as u64).unwrap_or(u32::MAX)
}

/// The length of the server's buffer, a whole number of samples and no more than two seconds of
/// them, whatever it says.
fn usable(length: u32) -> usize {
    let frame = u32::from(SPEAKERS.channels) * SAMPLE as u32;
    let length = length.clamp(frame, bytes_in(SPEAKERS, Duration::from_secs(2)));
    (length - length % frame) as usize
}

/// The server's word on a stream's shape: ours, or one that can be read.
fn shape(spec: SampleSpec) -> Result<Format, Trouble> {
    let readable = spec.format == SampleFormat::Float32Le && spec.channels > 0;
    readable.then_some(Format { channels: spec.channels.into(), rate: spec.sample_rate }).ok_or(Trouble::NoSound)
}

/// Why something asked wasn't had.
enum Refusal {
    Said(PulseError),
    /// No answer, or none that can be read.
    None,
}

impl Refusal {
    /// `missing` is the trouble of there being no such device.
    fn trouble(self, missing: Trouble) -> Trouble {
        match self {
            Refusal::Said(PulseError::NoEntity) => missing,
            // Of the microphone only: nothing keeps an app from being heard.
            Refusal::Said(PulseError::AccessDenied) if missing == Trouble::NoMicrophone => Trouble::Refused,
            Refusal::Said(PulseError::Busy) => Trouble::Busy,
            _ => Trouble::NoSound,
        }
    }
}

/// What the server says.
enum Said {
    /// To what was asked by that number: what follows the number.
    Reply(u32, Vec<u8>),
    Refused(u32, PulseError),
    /// Sound of that stream.
    Sound(u32, Vec<u8>),
    /// That stream is to be given so many bytes more.
    More(u32, u32),
    /// So many bytes are now kept ahead of what is heard of that stream.
    Ahead(u32, u32),
    /// That stream was taken away.
    Gone(u32),
}

/// A connection to the server.
struct Link {
    socket: UnixStream,
    /// When the device must be open.
    until: Instant,
    version: u16,
    /// The number of the next thing asked.
    seq: u32,
    /// Received and not read yet.
    inbox: Vec<u8>,
}

impl Link {
    fn open(socket: UnixStream, until: Instant) -> Result<Self, Trouble> {
        socket
            .set_nonblocking(false)
            .and_then(|()| socket.set_read_timeout(Some(TICK)))
            .and_then(|()| socket.set_write_timeout(Some(ANSWER)))
            .map_err(|e| {
                log::warn!("the sound server's socket can't be used: {e}");
                Trouble::NoSound
            })?;
        let mut link = Self { socket, until, version: protocol::MAX_VERSION, seq: 0, inbox: Vec::new() };
        let auth = AuthParams { version: protocol::MAX_VERSION, supports_shm: false, supports_memfd: false, cookie: cookie() };
        let ours: AuthReply = link.ask(&Command::Auth(auth)).map_err(|e| e.trouble(Trouble::NoSound))?;
        link.version = ours.version.min(protocol::MAX_VERSION);
        if link.version < protocol::MIN_VERSION {
            log::warn!("the sound server is too old: its protocol is {}", link.version);
            return Err(Trouble::NoSound);
        }
        let mut props = named(Prop::ApplicationName, c"Quatrelle");
        if let Ok(id) = CString::new(APP_ID) {
            props.set(Prop::ApplicationId, id.as_c_str());
            props.set(Prop::ApplicationIconName, id.as_c_str());
        }
        let _: SetClientNameReply = link.ask(&Command::SetClientName(props)).map_err(|e| e.trouble(Trouble::NoSound))?;
        Ok(link)
    }

    /// The user's microphone, by its name, and whether it is muted. Where there is none the server
    /// offers what the speakers play instead (their "monitor"): never recorded, it isn't the user's
    /// voice.
    fn microphone(&mut self) -> Result<(CString, bool), Trouble> {
        let server: ServerInfo = self.ask(&Command::GetServerInfo).map_err(|e| e.trouble(Trouble::NoSound))?;
        let name = server.default_source_name.filter(|n| !n.is_empty()).ok_or(Trouble::NoMicrophone)?;
        let said = self.answer(&question(&name), &|| true).map_err(|e| e.trouble(Trouble::NoMicrophone))?;
        let source = source(&said, self.version).unwrap_or_else(|| Source { muted: false, monitor: name.to_bytes().ends_with(b".monitor") });
        if source.monitor { Err(Trouble::NoMicrophone) } else { Ok((name, source.muted)) }
    }

    /// Asks, and reads the answer.
    fn ask<R: CommandReply>(&mut self, what: &Command) -> Result<R, Refusal> {
        self.ask_while(what, &|| true)
    }

    /// [`Link::ask`], for as long as the answer is `wanted`.
    fn ask_while<R: CommandReply>(&mut self, what: &Command, wanted: &dyn Fn() -> bool) -> Result<R, Refusal> {
        let body = self.answer(what, wanted)?;
        TagStructReader::new(&mut body.as_slice(), self.version).read().map_err(|e| {
            log::warn!("the sound server's answer can't be read: {e}");
            Refusal::None
        })
    }

    /// Asks, and waits for the answer until the device must be open, or it isn't `wanted` any more.
    fn answer(&mut self, what: &Command, wanted: &dyn Fn() -> bool) -> Result<Vec<u8>, Refusal> {
        let seq = self.send(what).map_err(|_| Refusal::None)?;
        while Instant::now() < self.until {
            if !wanted() {
                return Err(Refusal::None);
            }
            match self.next().map_err(|_| Refusal::None)? {
                Some(Said::Reply(to, body)) if to == seq => return Ok(body),
                Some(Said::Refused(to, why)) if to == seq => {
                    log::info!("the sound server refuses: {why}");
                    return Err(Refusal::Said(why));
                }
                _ => {}
            }
        }
        log::warn!("the sound server doesn't answer");
        Err(Refusal::None)
    }

    /// Asks without waiting: the number the answer will have.
    fn send(&mut self, what: &Command) -> Result<u32, Trouble> {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let mut bytes = Vec::new();
        protocol::encode_command_message(&mut bytes, seq, what, self.version).map_err(|_| Trouble::Lost)?;
        self.write(&bytes)?;
        Ok(seq)
    }

    /// Gives a stream sound to play.
    fn give(&mut self, channel: u32, sound: &[u8]) -> Result<(), Trouble> {
        for piece in sound.chunks(MAX_PIECE) {
            let mut bytes = Vec::with_capacity(protocol::DESCRIPTOR_SIZE + piece.len());
            protocol::write_memblock(&mut bytes, channel, piece, 0).map_err(|_| Trouble::Lost)?;
            self.write(&bytes)?;
        }
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        self.socket.write_all(bytes).map_err(|e| {
            log::warn!("the sound server is gone: {e}");
            Trouble::Lost
        })
    }

    /// The next thing the server says; `None` when it said nothing for a [`TICK`], or something
    /// that isn't for us.
    fn next(&mut self) -> Result<Option<Said>, Trouble> {
        if let Some(message) = self.message()? {
            return Ok(message);
        }
        let mut bytes = [0; 16 << 10];
        match self.socket.read(&mut bytes) {
            Ok(0) => Err(Trouble::Lost),
            Ok(n) => {
                self.inbox.extend(bytes.iter().take(n));
                Ok(self.message()?.flatten())
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => Ok(None),
            Err(e) => {
                log::warn!("the sound server is gone: {e}");
                Err(Trouble::Lost)
            }
        }
    }

    /// A whole message received, taken out of what was: `Some(None)` is one that isn't for us.
    fn message(&mut self) -> Result<Option<Option<Said>>, Trouble> {
        let Some(mut head) = self.inbox.get(..protocol::DESCRIPTOR_SIZE) else { return Ok(None) };
        let head = protocol::read_descriptor(&mut head).map_err(|_| Trouble::Lost)?;
        let length = head.length as usize;
        if length > MAX_MESSAGE {
            log::warn!("the sound server sends a message of {length} bytes");
            return Err(Trouble::Lost);
        }
        let end = protocol::DESCRIPTOR_SIZE + length;
        let Some(body) = self.inbox.get(protocol::DESCRIPTOR_SIZE..end) else { return Ok(None) };
        let said = if head.channel == u32::MAX { self::said(body, self.version) } else { Some(Said::Sound(head.channel, body.to_vec())) };
        self.inbox.drain(..end);
        Ok(Some(said))
    }
}

/// A message that isn't sound; `None` for one that isn't for us, or that can't be read.
fn said(mut body: &[u8], version: u16) -> Option<Said> {
    let whole = body;
    let (tag, seq) = {
        let mut head = TagStructReader::new(&mut body, version);
        (head.read_enum::<CommandTag>().ok()?, head.read_u32().ok()?)
    };
    match tag {
        CommandTag::Reply => Some(Said::Reply(seq, body.to_vec())),
        CommandTag::Error => Some(Said::Refused(seq, TagStructReader::new(&mut body, version).read_enum().unwrap_or(PulseError::Unknown))),
        _ => match Command::read_tag_prefixed(&mut &*whole, version).ok()?.1 {
            Command::Request(r) => Some(Said::More(r.channel, r.length)),
            // Its name for the stream is the one the others call its channel.
            Command::PlaybackBufferAttrChanged(c) => Some(Said::Ahead(c.stream_index, c.buffer_attr.target_length)),
            Command::PlaybackStreamKilled(channel) | Command::RecordStreamKilled(channel) => Some(Said::Gone(channel)),
            _ => None,
        },
    }
}

/// What asks about the source of that name.
fn question(name: &CStr) -> Command {
    Command::GetSourceInfo(GetSourceInfo { index: None, name: Some(name.to_owned()) })
}

/// What matters here of a source.
#[derive(Debug, PartialEq, Eq)]
struct Source {
    /// Muted, by a key or in the settings: it gives zeros.
    muted: bool,
    /// It repeats what speakers play.
    monitor: bool,
}

/// What the server says of a source. Only what comes first is read, which is the same in every
/// version of the protocol: the rest changes from a server to the next.
fn source(mut about: &[u8], version: u16) -> Option<Source> {
    let mut about = TagStructReader::new(&mut about, version);
    about.read_index().ok()?;
    about.read_string().ok()?;
    about.read_string().ok()?;
    about.read::<SampleSpec>().ok()?;
    about.read::<ChannelMap>().ok()?;
    about.read_index().ok()?;
    about.read::<ChannelVolume>().ok()?;
    let muted = about.read_bool().ok()?;
    let monitor = about.read_index().ok()?.is_some();
    Some(Source { muted, monitor })
}

/// What lets the user's apps in, when the server doesn't know them by their user: zeros when there
/// is none, as its own library sends.
fn cookie() -> Vec<u8> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = env("HOME");
    let places = [
        env("PULSE_COOKIE"),
        env("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config"))).map(|c| c.join("pulse/cookie")),
        home.map(|h| h.join(".pulse-cookie")),
    ];
    let mut cookie = Vec::with_capacity(COOKIE);
    if let Some(file) = places.into_iter().flatten().find_map(|p| std::fs::File::open(p).ok()) {
        let _ = file.take(COOKIE as u64).read_to_end(&mut cookie);
    }
    cookie.resize(COOKIE, 0);
    cookie
}

/// Connects to the first of the user's servers that is there.
fn connect() -> io::Result<UnixStream> {
    let mut why = io::Error::from(io::ErrorKind::NotFound);
    for place in servers(|name| std::env::var_os(name)) {
        match UnixStream::connect(&place) {
            Ok(socket) => return Ok(socket),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// Where a server's socket may be, as its own library looks. One named by `PULSE_SERVER` is the
/// only one tried; one over the network isn't used.
fn servers(env: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let env = |name: &str| env(name).filter(|v| !v.is_empty());
    if let Some(named) = env("PULSE_SERVER") {
        let named = named.to_string_lossy();
        return named.split_whitespace().filter_map(local).map(PathBuf::from).collect();
    }
    let folder = |name: &str, within: &str| env(name).map(|d| Path::new(&d).join(within)).filter(|p| p.is_absolute());
    let own = [folder("PULSE_RUNTIME_PATH", "native"), folder("XDG_RUNTIME_DIR", "pulse/native")];
    own.into_iter().flatten().chain([PathBuf::from("/var/run/pulse/native")]).collect()
}

/// The path in one of `PULSE_SERVER`'s addresses, when it is of this computer: `unix:/path` or
/// `/path`, after the computer's name between braces if it has one.
fn local(address: &str) -> Option<&str> {
    let address = address.strip_prefix('{').and_then(|a| a.split_once('}')).map_or(address, |(_, a)| a);
    Some(address.strip_prefix("unix:").unwrap_or(address)).filter(|p| p.starts_with('/'))
}

#[cfg(test)]
mod tests;
