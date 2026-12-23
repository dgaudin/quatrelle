// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The connection to the sound server, with a server made of the same protocol at its other end.
//! No server of the computer is looked for.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use pulseaudio::protocol::{Request, SourceInfo};

use super::*;
use crate::media::sound::lock;

/// Never waited in full: a test that waits so long has failed.
const LONG: Duration = Duration::from_secs(60);
const STREAM: u32 = 7;

/// The server's end of a connection.
struct Server {
    socket: UnixStream,
    asked: Vec<Command>,
    /// Its microphone is muted.
    muted: bool,
    /// Sound received; played at once, it asks for as much again.
    sound: Vec<u8>,
    plays: bool,
}

impl Server {
    /// The next message: what was asked and its number. `None` at the connection's end.
    fn next(&mut self) -> Option<(u32, Command)> {
        loop {
            let mut head = [0; protocol::DESCRIPTOR_SIZE];
            self.socket.read_exact(&mut head).ok()?;
            let head = protocol::read_descriptor(&mut &head[..]).unwrap();
            let mut body = vec![0; head.length as usize];
            self.socket.read_exact(&mut body).ok()?;
            if head.channel != u32::MAX {
                assert_eq!(head.channel, STREAM);
                self.sound.extend(body);
                if self.plays {
                    self.tell(&Command::Request(Request { channel: STREAM, length: head.length }));
                }
                continue;
            }
            let (seq, command) = Command::read_tag_prefixed(&mut &body[..], protocol::MAX_VERSION).unwrap();
            self.asked.push(command.clone());
            return Some((seq, command));
        }
    }

    fn reply(&mut self, seq: u32, reply: &impl CommandReply) {
        protocol::write_reply_message(&mut self.socket, seq, reply, protocol::MAX_VERSION).unwrap();
    }

    fn tell(&mut self, command: &Command) {
        // The other end may be gone already.
        let _ = protocol::write_command_message(&mut self.socket, u32::MAX, command, protocol::MAX_VERSION);
    }

    /// Lets the other end in, and has a microphone: one that repeats the speakers if `monitor`.
    /// Then what it asks for a stream.
    fn up_to_stream(&mut self, monitor: bool) -> Option<(u32, Command)> {
        loop {
            let (seq, command) = self.next()?;
            match command {
                Command::Auth(auth) => {
                    assert_eq!((auth.cookie.len(), auth.supports_shm, auth.supports_memfd), (256, false, false));
                    self.reply(seq, &AuthReply { version: protocol::MAX_VERSION, ..AuthReply::default() });
                }
                Command::SetClientName(_) => self.reply(seq, &SetClientNameReply { client_id: 1 }),
                Command::GetServerInfo => {
                    self.reply(seq, &ServerInfo { default_source_name: Some(c"desk".into()), ..ServerInfo::default() });
                }
                Command::GetSourceInfo(which) => {
                    assert_eq!(which.name.as_deref(), Some(c"desk"));
                    let monitor_of_sink_index = monitor.then_some(3);
                    self.source(seq, monitor_of_sink_index);
                }
                stream => return Some((seq, stream)),
            }
        }
    }

    /// What it says of its microphone.
    fn source(&mut self, seq: u32, monitor_of_sink_index: Option<u32>) {
        let (name, muted) = (c"desk".into(), self.muted);
        self.reply(seq, &SourceInfo { name, muted, monitor_of_sink_index, ..SourceInfo::default() });
    }

    /// The microphone hears `samples`.
    fn hears(&mut self, samples: &[f32]) {
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
        protocol::write_memblock(&mut self.socket, STREAM, &bytes, 0).unwrap();
    }

    /// Asked about its microphone again, which it has said once: it is `muted` now.
    fn asked_again(&mut self, muted: bool) {
        let (seq, asked) = self.next().expect("the microphone is still listened to");
        assert!(matches!(asked, Command::GetSourceInfo(GetSourceInfo { index: None, name: Some(n) }) if n.as_c_str() == c"desk"));
        self.muted = muted;
        self.source(seq, None);
    }

    /// Everything until the other end closes.
    fn until_closed(mut self) -> Self {
        while self.next().is_some() {}
        self
    }
}

/// A sound server that does `work`, and the way to it.
fn server(work: impl FnOnce(Server) -> Server + Send + 'static) -> (Pulse, JoinHandle<Server>) {
    server_within(LONG, work)
}

fn server_within(answer: Duration, work: impl FnOnce(Server) -> Server + Send + 'static) -> (Pulse, JoinHandle<Server>) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    // A question never asked ends the test instead of being waited for.
    theirs.set_read_timeout(Some(LONG)).unwrap();
    let ours = Mutex::new(Some(ours));
    let connect = move || lock(&ours).take().ok_or_else(|| io::ErrorKind::ConnectionRefused.into());
    let done = std::thread::spawn(move || work(Server { socket: theirs, asked: Vec::new(), muted: false, sound: Vec::new(), plays: false }));
    (Pulse::on(connect, answer), done)
}

fn spec(channels: u8, sample_rate: u32) -> SampleSpec {
    SampleSpec { format: SampleFormat::Float32Le, channels, sample_rate }
}

/// An ear that stops once it has heard enough samples. Last, whether the microphone was said to be
/// muted, each time it was.
struct Heard(usize, Vec<f32>, Vec<Format>, Vec<bool>);

impl Ear for Heard {
    fn wanted(&self) -> bool {
        true
    }

    fn heard(&mut self, format: Format, samples: &[f32]) -> ControlFlow<()> {
        self.1.extend(samples);
        self.2.push(format);
        if self.1.len() >= self.0 { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }

    fn muted(&mut self, muted: bool) {
        self.3.push(muted);
    }
}

fn listen(pulse: &Pulse, enough: usize) -> (Result<(), Trouble>, Heard) {
    let mut ear = Heard(enough, Vec::new(), Vec::new(), Vec::new());
    (pulse.listen(&mut ear), ear)
}

fn microphone_open(s: &mut Server, seq: u32) {
    s.reply(seq, &CreateRecordStreamReply { channel: STREAM, sample_spec: spec(1, 16_000), ..CreateRecordStreamReply::default() });
}

/// The user's microphone is recorded in the file's own shape, and closed by leaving.
#[test]
fn the_microphone_is_heard_and_closed() {
    let said: Vec<f32> = (0..1_000u16).map(|n| f32::from(n) / 1_000.0).collect();
    let theirs = said.clone();
    let (pulse, done) = server(move |mut s| {
        let (seq, _) = s.up_to_stream(false).unwrap();
        microphone_open(&mut s, seq);
        // Cut anywhere: a message may end within a sample.
        let bytes: Vec<u8> = theirs.iter().flat_map(|v| v.to_le_bytes()).collect();
        for piece in bytes.chunks(1_001) {
            protocol::write_memblock(&mut s.socket, STREAM, piece, 0).unwrap();
        }
        s.until_closed()
    });
    let (ended, ear) = listen(&pulse, 1_000);
    assert_eq!((ended, ear.1), (Ok(()), said));
    assert!(ear.2.iter().all(|f| *f == Format { channels: 1, rate: 16_000 }));
    let server = done.join().unwrap();
    let Some(Command::CreateRecordStream(asked)) = server.asked.last() else { panic!("{:?}", server.asked.last()) };
    assert_eq!((asked.source_name.as_deref(), asked.sample_spec, asked.flags.no_move), (Some(c"desk"), spec(1, 16_000), true));
}

/// An ear nobody wants any more once that is so.
struct LetGo(Arc<AtomicBool>);

impl Ear for LetGo {
    fn wanted(&self) -> bool {
        !self.0.load(Ordering::SeqCst)
    }

    fn heard(&mut self, _: Format, _: &[f32]) -> ControlFlow<()> {
        panic!("the microphone was opened");
    }

    fn muted(&mut self, _: bool) {}
}

/// Let go, or given up, while the server took its time to let us in: it is never asked for the
/// microphone, whose light would come on after the window said it isn't open.
#[test]
fn a_microphone_let_go_while_it_opens_is_never_asked_for() {
    let (pulse, done) = server(|mut s| {
        assert!(s.up_to_stream(false).is_none(), "the microphone is asked for");
        s
    });
    assert_eq!(pulse.listen(&mut LetGo(Arc::new(AtomicBool::new(true)))), Ok(()));
    assert!(matches!(done.join().unwrap().asked.last(), Some(Command::GetSourceInfo(_))));
}

/// Let go once the microphone was asked for and before it opens: the connection ends at once, and
/// with it what was asked, whenever the server would have answered.
#[test]
fn a_microphone_let_go_after_it_was_asked_for_isnt_waited_for() {
    let over = Arc::new(AtomicBool::new(false));
    let theirs = over.clone();
    let (pulse, done) = server(move |mut s| {
        assert!(matches!(s.up_to_stream(false), Some((_, Command::CreateRecordStream(_)))));
        theirs.store(true, Ordering::SeqCst);
        // Never answered: only the other end can end this.
        s.until_closed()
    });
    let since = Instant::now();
    assert!(pulse.listen(&mut LetGo(over)).is_err());
    assert!(since.elapsed() < LONG, "not waited for");
    done.join().unwrap();
}

/// Stops once it was told so many times whether the microphone is muted.
struct Told(usize, Vec<bool>);

impl Ear for Told {
    fn wanted(&self) -> bool {
        true
    }

    fn heard(&mut self, _: Format, _: &[f32]) -> ControlFlow<()> {
        if self.1.len() >= self.0 { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }

    fn muted(&mut self, muted: bool) {
        self.1.push(muted);
    }
}

/// A microphone muted in the settings, or by the keyboard's key, opens all the same, and is said to
/// be: as it opens; as soon as it falls silent, for the user may have muted it since; and again
/// while it stays so, for they may have turned it on and not have spoken yet.
#[test]
fn a_muted_microphone_opens_and_is_said_to_be() {
    let (pulse, done) = server(|mut s| {
        s.muted = true;
        let (seq, asked) = s.up_to_stream(false).unwrap();
        assert!(matches!(asked, Command::CreateRecordStream(_)), "opened: it may be turned on on the way");
        microphone_open(&mut s, seq);
        s.hears(&[0.5; 100]);
        s.hears(&[0.0; 100]);
        s.asked_again(true);
        s.asked_again(false);
        s.until_closed()
    });
    let mut ear = Told(3, Vec::new());
    assert_eq!(pulse.listen(&mut ear), Ok(()));
    assert_eq!(ear.1, [true, true, false]);
    done.join().unwrap();
}

/// A server that takes longer to answer than it is asked again is heard all the same.
#[test]
fn a_slow_answer_about_the_microphone_is_heard() {
    let (pulse, done) = server(|mut s| {
        let (seq, _) = s.up_to_stream(false).unwrap();
        microphone_open(&mut s, seq);
        s.hears(&[0.0; 100]);
        let (seq, asked) = s.next().unwrap();
        assert!(matches!(asked, Command::GetSourceInfo(_)));
        std::thread::sleep(super::LOOK + Duration::from_millis(300));
        s.muted = true;
        s.source(seq, None);
        s.until_closed()
    });
    let mut ear = Told(2, Vec::new());
    assert_eq!(pulse.listen(&mut ear), Ok(()));
    assert_eq!(ear.1, [false, true]);
    done.join().unwrap();
}

/// A microphone that hears something isn't asked about.
#[test]
fn a_microphone_that_hears_isnt_asked_about() {
    let (pulse, done) = server(|mut s| {
        let (seq, _) = s.up_to_stream(false).unwrap();
        microphone_open(&mut s, seq);
        for _ in 0..50 {
            s.hears(&[0.0, 0.000_1]);
        }
        s.until_closed()
    });
    let (ended, ear) = listen(&pulse, 100);
    assert_eq!((ended, ear.3), (Ok(()), vec![false]));
    let asked = done.join().unwrap().asked;
    assert!(matches!(asked.last(), Some(Command::CreateRecordStream(_))), "{asked:?}");
}

/// Without a microphone the server offers what the speakers play: it isn't recorded.
#[test]
fn what_the_speakers_play_isnt_a_microphone() {
    let (pulse, done) = server(|mut s| {
        assert!(s.up_to_stream(true).is_none(), "nothing is recorded");
        s
    });
    assert_eq!(listen(&pulse, 1).0, Err(Trouble::NoMicrophone));
    done.join().unwrap();
}

#[test]
fn a_microphone_taken_away_is_lost() {
    for on_its_own in [true, false] {
        let (pulse, done) = server(move |mut s| {
            let (seq, _) = s.up_to_stream(false).unwrap();
            microphone_open(&mut s, seq);
            protocol::write_memblock(&mut s.socket, STREAM, &[0; 400], 0).unwrap();
            if on_its_own {
                s.tell(&Command::RecordStreamKilled(STREAM));
                s.until_closed()
            } else {
                // The whole server goes.
                s
            }
        });
        let done = std::thread::spawn(move || drop(done.join().unwrap()));
        let (ended, ear) = listen(&pulse, usize::MAX);
        assert_eq!((ended, ear.1.len()), (Err(Trouble::Lost), 100));
        done.join().unwrap();
    }
}

#[test]
fn what_the_server_refuses_is_said() {
    let refusals = [
        (PulseError::AccessDenied, Trouble::Refused),
        (PulseError::NoEntity, Trouble::NoMicrophone),
        (PulseError::Busy, Trouble::Busy),
        (PulseError::Internal, Trouble::NoSound),
    ];
    for (why, t) in refusals {
        let (pulse, done) = server(move |mut s| {
            let (seq, _) = s.up_to_stream(false).unwrap();
            protocol::write_error(&mut s.socket, seq, &why).unwrap();
            s.until_closed()
        });
        assert_eq!(listen(&pulse, 1).0, Err(t));
        done.join().unwrap();
    }
    // Nobody at the address.
    let nobody = Pulse::on(|| Err(io::ErrorKind::ConnectionRefused.into()), LONG);
    assert_eq!(listen(&nobody, 1).0, Err(Trouble::NoSound));
}

/// A server that takes the connection and says nothing.
#[test]
fn a_server_that_doesnt_answer_is_given_up() {
    let (pulse, done) = server_within(Duration::from_millis(1), Server::until_closed);
    assert_eq!(listen(&pulse, 1).0, Err(Trouble::NoSound));
    done.join().unwrap();
}

/// A message of gigabytes ends the connection rather than being waited for.
#[test]
fn a_message_without_end_isnt_waited_for() {
    for channel in [STREAM, u32::MAX] {
        for (length, waited_for) in [(MAX_MESSAGE as u32, true), (MAX_MESSAGE as u32 + 1, false), (u32::MAX, false)] {
            let mut inbox = Vec::new();
            let head = protocol::Descriptor { length, channel, offset: 0, flags: protocol::DescriptorFlags::empty() };
            protocol::write_descriptor(&mut inbox, &head).unwrap();
            let socket = UnixStream::pair().unwrap().0;
            let mut link = Link { socket, until: Instant::now() + LONG, version: protocol::MAX_VERSION, seq: 0, inbox };
            assert_eq!(link.message().is_ok(), waited_for, "{length} bytes");
        }
    }
}

/// Gives a sound of so many samples, and notes what it was asked.
struct Given {
    left: usize,
    rooms: Vec<usize>,
    /// Goes on from another place once, when it is over.
    again: usize,
}

impl Voice for Given {
    fn turn(&mut self, format: Format, waiting: usize, room: usize) -> Next {
        assert_eq!(format, SPEAKERS);
        self.rooms.push(room);
        if self.left == 0 && self.again > 0 {
            self.left = std::mem::take(&mut self.again);
            return Next::Forget;
        }
        let some = self.left.min(room);
        self.left -= some;
        match (some, waiting) {
            (0, 0) if self.left == 0 => Next::Stop,
            (0, _) if self.left == 0 => Next::Over,
            _ => Next::More(vec![0.25; some * 2]),
        }
    }
}

/// Speakers that ask for `target` bytes ahead, and play at once what they are given.
fn speakers(mut s: Server, target: u32) -> Server {
    let (seq, _) = s.up_to_stream(false).unwrap();
    let buffer_attr = BufferAttr { target_length: target, ..BufferAttr::default() };
    let open =
        CreatePlaybackStreamReply { channel: STREAM, requested_bytes: target, buffer_attr, sample_spec: spec(2, 48_000), ..Default::default() };
    s.reply(seq, &open);
    s.plays = true;
    while let Some((seq, command)) = s.next() {
        if matches!(command, Command::DrainPlaybackStream(STREAM) | Command::FlushPlaybackStream(STREAM)) {
            let _ = protocol::write_ack_message(&mut s.socket, seq);
        }
    }
    s
}

/// A sound is given as the server asks for it, and is over when the server says it was heard.
#[test]
fn a_sound_is_given_and_heard_whole() {
    let (pulse, done) = server(|s| speakers(s, 8 * 1_000));
    let mut voice = Given { left: 10_500, rooms: Vec::new(), again: 0 };
    assert_eq!(pulse.speak(&mut voice), Ok(()));
    let server = done.join().unwrap();
    assert_eq!(server.sound.len(), 10_500 * 8);
    assert!(voice.rooms.iter().all(|r| *r <= 1_000), "no more ahead than the server wants");
    let Some(Command::CreatePlaybackStream(asked)) = server.asked.get(2) else { panic!("{:?}", server.asked) };
    assert_eq!((asked.sample_spec, asked.buffer_attr.target_length, asked.buffer_attr.pre_buffering), (spec(2, 48_000), 76_800, 8));
    assert_eq!(server.asked.last(), Some(&Command::DrainPlaybackStream(STREAM)));
}

/// Sought on its last note, it goes on: the server forgets what was left, and says again when the
/// rest was heard.
#[test]
fn a_sound_over_can_go_on() {
    let (pulse, done) = server(|s| speakers(s, 8 * 1_000));
    assert_eq!(pulse.speak(&mut Given { left: 500, rooms: Vec::new(), again: 700 }), Ok(()));
    let server = done.join().unwrap();
    assert_eq!(server.sound.len(), 1_200 * 8);
    let rest: Vec<_> = server.asked.iter().skip(3).cloned().collect();
    assert_eq!(rest, [Command::FlushPlaybackStream(STREAM), Command::DrainPlaybackStream(STREAM)]);
}

/// A server that wants gigabytes gets two seconds of sound, one that wants nothing gets some.
#[test]
fn a_server_cant_ask_for_everything() {
    for (target, most) in [(u32::MAX, 96_000), (0, 1)] {
        let (pulse, done) = server(move |s| speakers(s, target));
        let mut voice = Given { left: 40, rooms: Vec::new(), again: 0 };
        // Asked for nothing, there is no room until it asks: here, never.
        if target == 0 {
            voice.left = 0;
        }
        assert_eq!(pulse.speak(&mut voice), Ok(()));
        assert!(voice.rooms.iter().all(|r| *r <= most), "{:?}", voice.rooms);
        done.join().unwrap();
    }
}

#[test]
fn speakers_taken_away_are_lost() {
    let (pulse, done) = server(|mut s| {
        let (seq, _) = s.up_to_stream(false).unwrap();
        let open = CreatePlaybackStreamReply { channel: STREAM, sample_spec: spec(2, 48_000), ..Default::default() };
        s.reply(seq, &open);
        s.tell(&Command::PlaybackStreamKilled(STREAM));
        s.until_closed()
    });
    assert_eq!(pulse.speak(&mut Given { left: 100, rooms: Vec::new(), again: 0 }), Err(Trouble::Lost));
    done.join().unwrap();
}

/// The places a server's own library looks in, in its order; none over the network.
#[test]
fn the_server_is_looked_for_where_it_says() {
    let at = |set: &[(&str, &str)]| {
        let env = |name: &str| set.iter().find(|(n, _)| *n == name).map(|(_, v)| OsString::from(v));
        servers(env).into_iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(at(&[]), ["/var/run/pulse/native"]);
    assert_eq!(at(&[("XDG_RUNTIME_DIR", "/run/user/1")]), ["/run/user/1/pulse/native", "/var/run/pulse/native"]);
    assert_eq!(at(&[("PULSE_RUNTIME_PATH", "/a"), ("XDG_RUNTIME_DIR", "b")]), ["/a/native", "/var/run/pulse/native"]);
    let named = "{abc}unix:/run/flatpak/pulse/native /b tcp:studio.example studio.example unix:c";
    assert_eq!(at(&[("PULSE_SERVER", named), ("XDG_RUNTIME_DIR", "/run/user/1")]), ["/run/flatpak/pulse/native", "/b"]);
}

/// Messages of any bytes are read or left, never more.
#[test]
fn junk_from_the_server_is_left() {
    for body in [&b""[..], b"L", b"L\0\0\0\x02", b"L\0\0\0\x63L\0\0\0\0x\xff\xff\xff\xff", b"\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff"] {
        assert!(said(body, protocol::MAX_VERSION).is_none(), "{body:?}");
        assert_eq!(source(body, protocol::MAX_VERSION), None);
    }
    // An error of a number nobody knows is a refusal all the same.
    assert!(matches!(said(b"L\0\0\0\0L\0\0\0\x05L\0\0\x99\x99", protocol::MAX_VERSION), Some(Said::Refused(5, PulseError::Unknown))));
}

/// What is read of a source is the same in every version of the protocol, and one cut short is no
/// word on it.
#[test]
fn a_source_is_read_whatever_the_servers_version() {
    for version in [protocol::MIN_VERSION, 15, 24, protocol::MAX_VERSION] {
        for (muted, speakers) in [(true, None), (false, Some(3)), (true, Some(0)), (false, None)] {
            let said = SourceInfo { name: c"desk".into(), muted, monitor_of_sink_index: speakers, ..SourceInfo::default() };
            let mut bytes = Vec::new();
            protocol::write_reply_message(&mut bytes, 1, &said, version).unwrap();
            // After the message's descriptor, its tag and its number.
            let about = &bytes[protocol::DESCRIPTOR_SIZE + 10..];
            assert_eq!(source(about, version), Some(Source { muted, monitor: speakers.is_some() }), "{version}");
            assert!((0..30).all(|n| source(&about[..n], version).is_none()), "{version}");
        }
    }
}
