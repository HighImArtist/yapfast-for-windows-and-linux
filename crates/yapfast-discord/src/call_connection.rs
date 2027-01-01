//! A call's media connection: this account's microphone out as Opus, and
//! everyone else's in, decoded per speaker for Yapfast to mix; and cameras
//! both ways (`call_video.rs`). It runs on a thread of its own with a small
//! runtime, as a Go Live stream does, over the same voice connection
//! (`voice_connection.rs`).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc as channel,
    },
    time::Duration,
};

use anyhow::Result;
use serde_json::{Value, json};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::{Instant, MissedTickBehavior},
};
use tokio_tungstenite::tungstenite::{Error as WebSocketError, error::ProtocolError};

use crate::{
    call_stats::{CallStats, PING_EVERY, Reported},
    call_video::{self, Camera, Receiving, VideoFrame},
    dave::Dave,
    lateness::Lateness,
    opus, rtp,
    shorten::{LONGEST as LONGEST_CUT, SHORTEST as SHORTEST_CUT, shorten},
    voice::{Connected, FRAME, Listener, MOVE_GRACE, SAMPLE_RATE, Surplus},
    voice_connection::{Closed, Connection, Identity, lock, receive, send_json},
};

/// The microphone's bit rate unless changed; it goes in stereo in Opus's
/// music mode, as songbird sent it when it ran calls.
const BITRATE: i32 = crate::voice::DEFAULT_BITRATE;
/// 20 ms of Opus silence, which Discord's clients send five of when they
/// stop talking.
const SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];
const SILENT_FRAMES: u8 = 5;
/// Op 5's flag for a microphone.
const MICROPHONE: u8 = 1;
/// The speaking flag of someone talking as a priority speaker: while they
/// talk, everyone else in the call plays quieter.
const PRIORITY: u64 = 4;

/// What op 5 says of who speaks by voice, with priority or without.
fn speaking_flags(priority: bool) -> u64 {
    u64::from(MICROPHONE) | if priority { PRIORITY } else { 0 }
}
/// How loud everyone else plays under a priority speaker, 20 dB down, as
/// Discord's web client plays them.
const DUCKED: f32 = 0.1;
/// How often UDP carries a keepalive, so a quiet connection stays open
/// through NAT, as songbird, which ran calls before, sent one.
const KEEPALIVE: Duration = Duration::from_secs(5);
/// A speaker's audio starts playing once this many packets wait, 40 ms:
/// one to play and a cushion of one more for a packet that comes late.
const START: usize = 2;
/// Packets that do come late make a speaker's cushion a packet longer each
/// time, up to this many: 80 ms.
const MOST_CUSHION: usize = 4;
/// After this many frames, a minute, with no packet late, the cushion goes
/// a packet shorter again.
const CALM: u32 = 3000;
/// With low delay, a speaker who for [`SPARE_OVER`] packets, half a second,
/// played this much later than their packets' lateness needs, in ms, catches
/// up.
const SPARE: f32 = 4.0;
const SPARE_OVER: u32 = 25;
/// At most this many packets wait, 400 ms; beyond, the oldest go, so a
/// stall never turns into lasting delay.
const MOST: usize = 20;
/// Packets kept of a speaker at most with the skipped ones: padding can come
/// 70 to a frame.
const MOST_WAITING: usize = 1000;
/// A speaker missing this many packets in a row has stopped: 100 ms.
const GONE: u8 = 5;
/// A decoded frame quieter than this, in mean square of full scale, can be
/// skipped unheard: -50 dBFS. The end of a word, such as an "s" or a
/// vowel dying away, is often quieter than -40 dBFS, and skipping it cut
/// the word short.
const QUIET: f32 = 1e-5;
/// A frame skipped fades into the next over this many samples per channel,
/// 5 ms, so the skip doesn't click.
const SPLICE: usize = FRAME / 4;
/// At most this many datagrams waiting in the socket are read before a
/// tick plays: after a stall, several speakers' audio and a camera's video,
/// as they came.
const CATCH_UP: usize = 64;
/// And for at most this long, a tenth of a tick, so however much a packet
/// costs to read, the next tick's microphone isn't held up. What's left is
/// read between ticks.
const CATCH_UP_TIME: Duration = Duration::from_millis(2);
/// A speaker heard from no more in this long gives up their decoder.
const FORGET: Duration = Duration::from_secs(10);
/// A tick this late means the call stalled rather than woke late: its
/// schedule starts again from now instead of rushing out what it missed.
const STALLED: Duration = Duration::from_millis(100);
/// The microphone's frames follow each other in the timestamps until all of
/// [`LOST_OVER`] of them, half a second, come this much later than that says,
/// in samples: 40 ms.
const LOST: i32 = SAMPLE_RATE as i32 / 25;
const LOST_OVER: u32 = 25;
/// The first silent frame goes out as the microphone pauses, but at least
/// this long after its last frame: a little less than they are apart, as
/// frames of a microphone vary.
const SILENT_AFTER: Duration = Duration::from_millis(15);
/// At this bit rate and up, the microphone is encoded with less delay while
/// that's asked for.
const LOW_DELAY_FROM: i32 = 48_000;
/// While a speaker's audio is dropped for one reason, it's logged again
/// after this many more packets: 10 s.
const STILL_DROPPING: u32 = 500;
/// How long audio waits for the gateway to say whose it is, and how many
/// packets at most, whoever they are from: a second of one person's.
const EARLY_FOR: Duration = Duration::from_millis(400);
const MOST_EARLY: usize = 50;
/// The most SSRCs whose audio is dropped that a call keeps count of.
const MAX_DROPPED: usize = 64;
/// Recovery attempts before a call ends.
pub(crate) const RETRIES: u32 = 3;
/// How long a connection holds before its drop no longer counts with
/// those before.
pub(crate) const STEADY: Duration = Duration::from_secs(60);
/// How much longer each recovery attempt after the first waits.
pub(crate) const RECOVERY_WAIT: Duration = Duration::from_secs(1);
/// How often the call's audio is summed up in the log, at debug level, and
/// looked at for a stretch that went badly.
const DIAGNOSE_EVERY: Duration = Duration::from_secs(5);
/// Ticks' lateness is counted in steps of this many microseconds, up to
/// 32 ms; the last step counts any later.
const LATE_STEP: u64 = 250;
const LATE_STEPS: usize = 128;

/// What the microphone sends: written by Yapfast, read as it comes.
pub(crate) struct Sending {
    pub buffer: Arc<Mutex<VecDeque<f32>>>,
    pub playing: Arc<AtomicBool>,
    /// Samples dropped from the buffer as too old, counted by its writer.
    pub dropped: Arc<AtomicU64>,
    /// Told whenever more waits.
    pub ready: Arc<Notify>,
}

/// Orders for a running call.
pub(crate) enum Order {
    /// Connect to another voice server, as for another channel.
    Move(Identity, oneshot::Sender<Result<()>>),
    /// Send the camera's frames, or stop.
    Film(Option<Camera>),
    /// Ask for these people's cameras, at a quality from 0 to 100 and the
    /// pixels they show at; no others.
    Want(HashMap<u64, (u8, u32)>),
    Leave,
}

/// Starts a call on a thread of its own. The receiver says whether the
/// first connection succeeded.
pub(crate) fn start(
    identity: Identity,
    listener: Arc<dyn Listener>,
    sending: Arc<Mutex<Option<Sending>>>,
    video: channel::SyncSender<VideoFrame>,
    stats: Arc<CallStats>,
    connected: Arc<Connected>,
) -> Result<(mpsc::UnboundedSender<Order>, oneshot::Receiver<Result<()>>)> {
    let (orders, ordered) = mpsc::unbounded_channel();
    let (ready, first) = oneshot::channel();
    std::thread::Builder::new()
        .name("yapfast-discord-call".into())
        .spawn(move || {
            listener.on_call_thread();
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = ready.send(Err(error.into()));
                    return;
                }
            };
            runtime.block_on(run(
                identity, listener, sending, video, stats, connected, ordered, ready,
            ));
        })?;
    Ok((orders, first))
}

/// Why the media loop stopped.
enum Ended {
    Left,
    Moved(Identity, oneshot::Sender<Result<()>>),
    Dropped(anyhow::Error),
}

#[allow(
    clippy::too_many_arguments,
    reason = "the call's parts, each its own, as it starts"
)]
async fn run(
    mut identity: Identity,
    listener: Arc<dyn Listener>,
    sending: Arc<Mutex<Option<Sending>>>,
    video: channel::SyncSender<VideoFrame>,
    stats: Arc<CallStats>,
    connected: Arc<Connected>,
    mut orders: mpsc::UnboundedReceiver<Order>,
    mut ready: oneshot::Sender<Result<()>>,
) {
    // A cancelled join drops its receiver. Do not keep its handshake or
    // its media thread alive until the transport deadline.
    let opened = tokio::select! {
        biased;
        _ = ready.closed() => return,
        opened = Connection::open(&identity, codecs(), &[], true) => opened,
    };
    let mut connection = match opened {
        Ok(connection) => {
            if ready.send(Ok(())).is_err() {
                return;
            }
            connection
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let mut media = match Media::new(video, stats, connected) {
        Ok(media) => media,
        Err(error) => {
            listener.disconnected(&format!("{error:#}"));
            return;
        }
    };
    let mut attempts = 0;
    let mut interrupted = None;
    'call: loop {
        let up = std::time::Instant::now();
        let mut ended = match interrupted.take() {
            Some(ended) => ended,
            None => {
                media
                    .run(&mut connection, &listener, &sending, &mut orders)
                    .await
            }
        };
        // Disconnected from the call: kicked from voice, or moved to a
        // channel on another voice server, which Discord names just after.
        // The call waits a while for the move before it ends.
        if let Ended::Dropped(error) = &ended
            && may_be_moved(error)
        {
            ended = tokio::select! {
                biased;
                order = media.wait_for_order(connection.video, &mut orders) => order,
                () = tokio::time::sleep(MOVE_GRACE) => {
                    orders.close();
                    listener.disconnected(&format!("{error:#}"));
                    Ended::Left
                }
            };
        }
        match ended {
            Ended::Left => {
                let _ =
                    tokio::time::timeout(Duration::from_secs(1), connection.ws.close(None)).await;
                return;
            }
            Ended::Moved(to, mut reply) => {
                drop(connection);
                let opened = tokio::select! {
                    biased;
                    _ = reply.closed() => return,
                    opened = Connection::open(&to, codecs(), &[], true) => opened,
                };
                match opened {
                    Ok(moved) => {
                        connection = moved;
                        identity = to;
                        media.reset();
                        attempts = 0;
                        let _ = reply.send(Ok(()));
                    }
                    Err(error) => {
                        let reason = format!("{error:#}");
                        let _ = reply.send(Err(error));
                        listener.disconnected(&reason);
                        return;
                    }
                }
            }
            Ended::Dropped(error) => {
                if up.elapsed() >= STEADY {
                    attempts = 0;
                }
                if crate::voice::invalid_session(&error) {
                    listener.invalidated();
                    return;
                }
                if stops_recovery(&error) || attempts >= RETRIES {
                    listener.disconnected(&format!("{error:#}"));
                    return;
                }
                attempts += 1;
                tracing::info!(
                    close_code = closed(&error),
                    failure = crate::websocket::failure(&error),
                    attempt = attempts,
                    "recovering the Discord call connection"
                );
                let video = connection.video;
                let recover = async {
                    // The first try goes at once. Later tries give the server time.
                    tokio::time::sleep(RECOVERY_WAIT * (attempts - 1)).await;
                    let resume = match connection.resume(&identity).await {
                        Ok(()) => return Ok(None),
                        Err(resume) => resume,
                    };
                    if crate::voice::invalid_session(&resume) || stops_recovery(&resume) {
                        return Err(resume);
                    }
                    tracing::info!(
                        close_code = closed(&resume),
                        "couldn't resume the call; connecting again"
                    );
                    loop {
                        let again = match Connection::open(&identity, codecs(), &[], true).await {
                            Ok(again) => return Ok(Some(again)),
                            Err(again) => again,
                        };
                        if attempts >= RETRIES || !retryable_open(&again) {
                            return Err(again);
                        }
                        tracing::info!(code = ?closed(&again), "retrying the call's voice connection");
                        attempts += 1;
                        tokio::time::sleep(RECOVERY_WAIT * (attempts - 1)).await;
                    }
                };
                let recovered = tokio::select! {
                    biased;
                    order = media.wait_for_order(video, &mut orders) => {
                        interrupted = Some(order);
                        continue 'call;
                    }
                    result = recover => result,
                };
                match recovered {
                    Ok(None) => {}
                    Ok(Some(again)) => {
                        connection = again;
                        media.reset();
                    }
                    Err(again) if crate::voice::invalid_session(&again) => {
                        listener.invalidated();
                        return;
                    }
                    Err(again) if may_be_moved(&again) => {
                        interrupted = Some(Ended::Dropped(again));
                    }
                    Err(again) => {
                        listener.disconnected(&format!("{error:#}; then {again:#}"));
                        return;
                    }
                }
            }
        }
    }
}

/// How much a tick plays, in samples of each channel: 20 ms, a packet, or
/// half of one with low delay, so less of it waits for the next tick.
fn tick_length() -> usize {
    if crate::voice::low_delay() {
        FRAME / 2
    } else {
        FRAME
    }
}

/// How long `samples` of each channel play.
fn lasts(samples: usize) -> Duration {
    Duration::from_micros(samples as u64 * 1_000_000 / u64::from(SAMPLE_RATE))
}

/// Whether a tick reads another datagram waiting in the socket, having read
/// `read` in `taken`.
fn catches_up(read: usize, taken: Duration) -> bool {
    read < CATCH_UP && taken < CATCH_UP_TIME
}

/// Waits until more of the microphone was written, if one plays.
async fn heard_more(sending: &Mutex<Option<Sending>>) {
    let ready = lock(sending).as_ref().map(|sending| sending.ready.clone());
    match ready {
        Some(ready) => ready.notified().await,
        None => std::future::pending().await,
    }
}

/// The timestamps the microphone's frames go out with, on a clock's time.
struct Stamps {
    /// The one after the last frame's.
    next: u32,
    /// The least by which frames came later than it, of those counted so far.
    late: (i32, u32),
}

impl Stamps {
    fn new(next: u32) -> Self {
        Self {
            next,
            late: (i32::MAX, 0),
        }
    }

    /// The timestamp of a frame that goes out `now`: the one after the last
    /// frame's, or what the clock says when more time went by than that: the
    /// pause before a frame that `starts` speech, or sound that was lost.
    /// Frames whose thread was held up come late too, but then all at once,
    /// so what's late for a moment isn't lost. Taken for it, they'd run ahead
    /// of the clock, and the rest of what's said look that much late to
    /// whoever hears it.
    fn stamp(&mut self, now: u32, starts: bool) -> u32 {
        let passed = now.wrapping_sub(self.next) as i32;
        if starts {
            self.next = self.next.wrapping_add(passed.max(0) as u32);
            self.late = (i32::MAX, 0);
        } else {
            self.late = (self.late.0.min(passed), self.late.1 + 1);
            if self.late.1 == LOST_OVER {
                let (lost, _) = std::mem::replace(&mut self.late, (i32::MAX, 0));
                if lost > LOST {
                    self.next = self.next.wrapping_add(lost as u32);
                }
            }
        }
        let stamp = self.next;
        self.pass();
        stamp
    }

    /// 20 ms go by.
    fn pass(&mut self) {
        self.next = self.next.wrapping_add(FRAME as u32);
    }
}

/// Takes the next 20 ms of the microphone into `pcm`, interleaved stereo
/// as it waits, and says whether a whole frame waited; if not, it takes
/// nothing.
fn take_frame(buffer: &mut VecDeque<f32>, pcm: &mut [f32]) -> bool {
    if buffer.len() < pcm.len() {
        return false;
    }
    let length = pcm.len();
    for (out, sample) in pcm.iter_mut().zip(buffer.drain(..length)) {
        *out = sample;
    }
    true
}

/// The voice gateway's close code, when it closed with one.
pub(crate) fn closed(error: &anyhow::Error) -> Option<u16> {
    error
        .downcast_ref::<Closed>()
        .and_then(|closed| closed.code)
}

/// Whether Discord may be moving the call rather than ending it: someone
/// disconnected or moved this account (4014), or the call ended for everyone
/// in it (4022), as it does in a channel a bot moves them all out of.
fn may_be_moved(error: &anyhow::Error) -> bool {
    matches!(closed(error), Some(4014 | 4022))
}

/// A kick, a terminal close or a rate limit ends recovery on this assignment.
pub(crate) fn stops_recovery(error: &anyhow::Error) -> bool {
    matches!(
        closed(error),
        Some(4004 | 4011 | 4012 | 4014 | 4016 | 4017 | 4020 | 4021 | 4022)
    ) || matches!(websocket_error(error), Some(WebSocketError::Http(response)) if response.status().as_u16() == 429)
}

pub(crate) fn websocket_error(error: &anyhow::Error) -> Option<&WebSocketError> {
    error
        .downcast_ref()
        .or_else(|| error.downcast_ref::<Box<WebSocketError>>().map(Box::as_ref))
}

/// A new handshake is worth another try after a transport failure or a crash.
pub(crate) fn retryable_open(error: &anyhow::Error) -> bool {
    fn network(error: &io::Error) -> bool {
        use io::ErrorKind::*;
        // Winsock does not map WSAHOST_NOT_FOUND to an ErrorKind we retry.
        // DNS can briefly fail while the network comes back.
        if cfg!(windows) && error.raw_os_error() == Some(11001) {
            return true;
        }
        matches!(
            error.kind(),
            ConnectionRefused
                | ConnectionReset
                | ConnectionAborted
                | NotConnected
                | BrokenPipe
                | TimedOut
                | UnexpectedEof
                | HostUnreachable
                | NetworkUnreachable
        )
    }

    if let Some(closed) = error.downcast_ref::<Closed>() {
        return matches!(closed.code, None | Some(4015));
    }
    match websocket_error(error) {
        Some(WebSocketError::Io(error)) => network(error),
        Some(WebSocketError::Http(response)) => response.status().is_server_error(),
        Some(
            WebSocketError::ConnectionClosed
            | WebSocketError::Protocol(ProtocolError::ResetWithoutClosingHandshake),
        ) => true,
        Some(_) => false,
        None => {
            error.is::<tokio::time::error::Elapsed>() || error.downcast_ref().is_some_and(network)
        }
    }
}

/// What a call offers: Opus, H264 for the camera both ways, and VP8 to
/// receive.
fn codecs() -> Value {
    json!([
        {"name": "opus", "type": "audio", "priority": 1000, "payload_type": rtp::OPUS},
        {"name": "H264", "type": "video", "priority": 1000, "payload_type": rtp::H264,
         "rtx_payload_type": rtp::H264_RTX, "encode": true, "decode": true},
        {"name": "VP8", "type": "video", "priority": 2000, "payload_type": rtp::VP8,
         "rtx_payload_type": rtp::VP8_RTX, "encode": false, "decode": true},
    ])
}

/// The call's audio and video, kept across moves and reconnections.
struct Media {
    encoder: opus::Encoder,
    /// The bit rate and whether it's constant, as the encoder was last set.
    encoding: (i32, bool),
    application: opus::Application,
    /// One frame of the microphone, in both channels, and its Opus packet.
    pcm: Vec<f32>,
    packet: Vec<u8>,
    /// The RTP packet the microphone's sound goes out in, which keeps its
    /// room from one frame to the next.
    out: Vec<u8>,
    sequence: u16,
    /// The timestamps of what's sent. They go on with the clock while
    /// nothing is, as a microphone's do. WebRTC's jitter
    /// buffer, which plays this account in Discord's clients, takes a pause
    /// the timestamps don't show for packets arriving that much late, raises
    /// its delay to match, and holds back the start of what comes after the
    /// pause.
    stamps: Stamps,
    /// When the call started, and the timestamp it started at.
    started: (std::time::Instant, u32),
    /// The flags op 5 says this account speaks with, 0 while it doesn't,
    /// and the silent frames still to send since it stopped.
    speaking: u64,
    silent: u8,
    /// When the microphone's last frame went out, and when to see whether it
    /// paused, for the silent frames after.
    sent: Option<std::time::Instant>,
    look: Instant,
    /// Everyone else, by their audio SSRC, and whose each SSRC is.
    speakers: HashMap<u32, Speaker>,
    users: HashMap<u32, u64>,
    /// Who last said they speak as a priority speaker.
    priority: HashSet<u64>,
    /// Why each SSRC's audio is being dropped and how many packets have
    /// gone, and whether the microphone was last sent end-to-end encrypted,
    /// as logged.
    dropped: HashMap<u32, (&'static str, u32)>,
    /// Audio whose SSRC nobody was named for yet, oldest first.
    early: VecDeque<Early>,
    encrypting: Option<bool>,
    /// This account's camera, while it films, and everyone else's.
    filming: Option<call_video::Sending>,
    /// The camera stopped while the call was disconnected: a resumed
    /// connection still shows it until it hears so.
    camera_stopped: bool,
    watching: Receiving,
    /// How the connection is doing, for Yapfast to show, and what Discord's
    /// last receiver reports said about this account's packets.
    stats: Arc<CallStats>,
    reported: Reported,
    diagnostics: Diagnostics,
    /// Who the voice server says is connected, for Yapfast to list.
    connected: Arc<Connected>,
}

/// An audio packet that came before the gateway said whose it is.
struct Early {
    ssrc: u32,
    sequence: u16,
    timestamp: u32,
    payload: Vec<u8>,
    arrived: std::time::Instant,
}

/// What a call's audio did over [`DIAGNOSE_EVERY`], for one line in the
/// log at debug level, and at info when it went badly: counts the ticks add to, with no logging of their
/// own.
struct Diagnostics {
    since: std::time::Instant,
    /// The microphone's frames sent, those that went out 10 ms or more
    /// later after the one before than they last, as when its thread was held
    /// up, and the latest of those.
    mic_frames: u32,
    mic_late: u32,
    mic_latest: Duration,
    /// The most samples of the microphone that waited as a frame was taken,
    /// and those its buffer dropped as too old.
    mic_most: usize,
    mic_dropped: u64,
    /// Ticks by how late they came, in [`LATE_STEP`]s, and the latest.
    late: [u32; LATE_STEPS],
    latest: Duration,
    /// The most datagrams a tick read before playing, and the longest that
    /// reading took.
    batch_most: usize,
    batch_longest: Duration,
    /// Audio packets DAVE dropped.
    dave_dropped: u32,
    /// Bad stretches since the last one the log says of, and when that was.
    bad: u32,
    told: Option<Instant>,
}

/// How often a bad stretch goes in the log at most.
const TELL_EVERY: Duration = Duration::from_secs(60);

impl Diagnostics {
    fn new() -> Self {
        Self {
            since: std::time::Instant::now(),
            mic_frames: 0,
            mic_late: 0,
            mic_latest: Duration::ZERO,
            mic_most: 0,
            mic_dropped: 0,
            late: [0; LATE_STEPS],
            latest: Duration::ZERO,
            batch_most: 0,
            batch_longest: Duration::ZERO,
            dave_dropped: 0,
            bad: 0,
            told: None,
        }
    }

    /// A frame of the microphone sent out of `waiting` samples, and when the
    /// one it follows went out.
    fn microphone(&mut self, waiting: usize, last: Option<std::time::Instant>, dropped: u64) {
        self.mic_frames += 1;
        self.mic_most = self.mic_most.max(waiting);
        self.mic_dropped += dropped;
        let late = last.map_or(Duration::ZERO, |last| {
            last.elapsed().saturating_sub(lasts(FRAME))
        });
        self.mic_late += u32::from(late >= lasts(FRAME / 2));
        self.mic_latest = self.mic_latest.max(late);
    }

    fn tick(&mut self, late: Duration) {
        let step = (late.as_micros() as u64 / LATE_STEP).min(LATE_STEPS as u64 - 1);
        self.late[step as usize] += 1;
        self.latest = self.latest.max(late);
    }

    fn read(&mut self, datagrams: usize, took: Duration) {
        self.batch_most = self.batch_most.max(datagrams);
        self.batch_longest = self.batch_longest.max(took);
    }

    /// How late 99 ticks in 100 came at most, to a step.
    fn late_p99(&self) -> Duration {
        let ticks: u32 = self.late.iter().sum();
        let mut counted = 0;
        for (step, count) in self.late.iter().enumerate() {
            counted += count;
            if counted * 100 >= ticks * 99 {
                return Duration::from_micros((step as u64 + 1) * LATE_STEP);
            }
        }
        Duration::ZERO
    }

    /// Logs what was counted since the last time, with what the speakers
    /// counted, and starts again.
    fn log(&mut self, speakers: &mut HashMap<u32, Speaker>) {
        let (mut skipped, mut concealed) = (0, 0);
        // How long the speaker whose packets come latest waits for them, in
        // ms, which is what low delay goes by.
        let mut waits = 0.0f32;
        for speaker in speakers.values_mut() {
            waits = waits.max(speaker.lateness.wanted());
            skipped += std::mem::take(&mut speaker.skipped);
            concealed += std::mem::take(&mut speaker.concealed);
        }
        tracing::debug!(
            ticks = self.late.iter().sum::<u32>(),
            mic_frames = self.mic_frames,
            mic_late = self.mic_late,
            mic_latest_us = self.mic_latest.as_micros() as u64,
            mic_most = self.mic_most,
            mic_dropped = self.mic_dropped,
            late_p99_us = self.late_p99().as_micros() as u64,
            late_most_us = self.latest.as_micros() as u64,
            batch_most = self.batch_most,
            batch_longest_us = self.batch_longest.as_micros() as u64,
            speakers = speakers.len(),
            waits_ms = waits,
            skipped,
            concealed,
            dave_dropped = self.dave_dropped,
            "the call's audio over the last 5 s"
        );
        let heard_badly = self.heard_badly(concealed);
        self.bad += u32::from(heard_badly);
        let tell = heard_badly && self.told.is_none_or(|told| told.elapsed() >= TELL_EVERY);
        if tell {
            // No names or ids: this one is in everyone's log.
            tracing::info!(
                stretches = self.bad,
                skipped,
                concealed,
                dave_dropped = self.dave_dropped,
                waits_ms = waits,
                speakers = speakers.len(),
                late_p99_us = self.late_p99().as_micros() as u64,
                late_most_us = self.latest.as_micros() as u64,
                mic_late = self.mic_late,
                mic_latest_us = self.mic_latest.as_micros() as u64,
                mic_dropped = self.mic_dropped,
                "the call's audio stuttered"
            );
        }
        *self = Self {
            bad: if tell { 0 } else { self.bad },
            told: if tell {
                Some(Instant::now())
            } else {
                self.told
            },
            ..Self::new()
        };
    }

    /// Whether what was counted is enough to hear: a fifth of a second of
    /// sound missing, or this device late with what it plays or records.
    /// Skipped packets aren't: catching up skips where it can't be heard.
    fn heard_badly(&self, concealed: u32) -> bool {
        const PACKETS: u32 = 10;
        concealed + self.dave_dropped >= PACKETS
            || self.late_p99() >= Duration::from_millis(10)
            || self.latest >= Duration::from_millis(60)
            || self.mic_late >= PACKETS
            || self.mic_latest >= Duration::from_millis(100)
    }
}

impl Media {
    fn new(
        video: channel::SyncSender<VideoFrame>,
        stats: Arc<CallStats>,
        connected: Arc<Connected>,
    ) -> Result<Self> {
        let timestamp = rand::random();
        Ok(Self {
            encoder: opus::Encoder::new(2, opus::Application::Audio, BITRATE)?,
            encoding: (BITRATE, false),
            application: opus::Application::Audio,
            pcm: vec![0.0; FRAME * 2],
            packet: vec![0; 1500],
            out: Vec::new(),
            sequence: rand::random(),
            stamps: Stamps::new(timestamp),
            started: (std::time::Instant::now(), timestamp),
            speaking: 0,
            silent: 0,
            sent: None,
            look: Instant::now(),
            speakers: HashMap::new(),
            users: HashMap::new(),
            priority: HashSet::new(),
            dropped: HashMap::new(),
            early: VecDeque::new(),
            encrypting: None,
            filming: None,
            camera_stopped: false,
            watching: Receiving::new(video),
            stats,
            reported: Reported::default(),
            diagnostics: Diagnostics::new(),
            connected,
        })
    }

    /// A new connection: speakers, cameras and their SSRCs start over.
    fn reset(&mut self) {
        self.connected.reset();
        self.speakers.clear();
        self.users.clear();
        self.priority.clear();
        self.dropped.clear();
        self.early.clear();
        self.encrypting = None;
        self.camera_stopped = false;
        self.speaking = 0;
        self.silent = 0;
        self.watching.reset();
        self.reported.reset();
    }

    async fn run(
        &mut self,
        connection: &mut Connection,
        listener: &Arc<dyn Listener>,
        sending: &Mutex<Option<Sending>>,
        orders: &mut mpsc::UnboundedReceiver<Order>,
    ) -> Ended {
        for (op, data) in std::mem::take(&mut connection.early) {
            self.learn(op, &data);
            self.watching.learn(op, &data);
        }
        self.connected.set(connection.dave.users());
        // Each heartbeat measures the ping, which Discord's web client
        // measures this often.
        let interval = connection.interval.min(PING_EVERY);
        let mut heartbeat = tokio::time::interval_at(Instant::now() + interval, interval);
        let mut length = tick_length();
        let mut ticks = tokio::time::interval(lasts(length));
        // Windows wakes timers on its 15.6 ms clock unless the process asks
        // for a finer one, as Yapfast does during calls, so a 20 ms tick
        // can come at 31 ms. Catching up on the ticks missed keeps 50 frames a
        // second each way; delaying them sent and played two thirds of that.
        ticks.set_missed_tick_behavior(MissedTickBehavior::Burst);
        let mut keepalive = tokio::time::interval(KEEPALIVE);
        let mut datagram = vec![0u8; 2048];
        let result: Result<Ended> = async {
            // A new connection hears about the camera again, and what's
            // wanted of others'.
            let stopped = std::mem::take(&mut self.camera_stopped);
            if let Some(filming) = self.filming.as_mut() {
                filming.announce(connection).await?;
            } else if stopped {
                call_video::Sending::clear(connection).await?;
            }
            self.watching.ask(connection).await?;
            loop {
                tokio::select! {
                    order = orders.recv() => match order {
                        None | Some(Order::Leave) => return Ok(Ended::Left),
                        Some(Order::Move(to, reply)) => return Ok(Ended::Moved(to, reply)),
                        Some(Order::Film(Some(camera))) => {
                            let mut filming = call_video::Sending::new(camera, connection.video);
                            filming.announce(connection).await?;
                            self.filming = Some(filming);
                        }
                        Some(Order::Film(None)) => {
                            if self.filming.take().is_some() {
                                call_video::Sending::clear(connection).await?;
                            }
                        }
                        Some(Order::Want(wants)) => {
                            self.watching.want(wants);
                            self.watching.ask(connection).await?;
                        }
                    },
                    frame = async {
                        match self.filming.as_mut() {
                            Some(filming) => filming.next().await,
                            None => std::future::pending().await,
                        }
                    } => match (frame, self.filming.as_mut()) {
                        (Some(frame), Some(filming)) => filming.send(connection, frame).await?,
                        // The camera closed.
                        _ => {
                            self.filming = None;
                            call_video::Sending::clear(connection).await?;
                        }
                    },
                    due = ticks.tick() => {
                        self.diagnostics.tick(due.elapsed());
                        if length != tick_length() {
                            length = tick_length();
                            ticks = tokio::time::interval_at(due + lasts(length), lasts(length));
                            ticks.set_missed_tick_behavior(MissedTickBehavior::Burst);
                        }
                        if due.elapsed() > STALLED {
                            ticks.reset();
                        }
                        // After a stall the ticks missed come at once, and
                        // the select may run them before the packets that
                        // came meanwhile are read: the speakers would then
                        // conceal audio that's sitting in the socket, and
                        // play it late afterwards.
                        let started = std::time::Instant::now();
                        let mut read = 0;
                        while catches_up(read, started.elapsed()) {
                            match connection.udp.try_recv(&mut datagram) {
                                Ok(length) => self.receive(connection, &mut datagram[..length]).await?,
                                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                                Err(error) => return Err(error.into()),
                            }
                            read += 1;
                        }
                        self.diagnostics.read(read, started.elapsed());
                        self.hear(listener, length);
                        self.watching.repair(connection).await?;
                        if self.diagnostics.since.elapsed() >= DIAGNOSE_EVERY {
                            self.diagnostics.log(&mut self.speakers);
                        }
                    }
                    () = heard_more(sending) => self.speak(connection, sending).await?,
                    () = tokio::time::sleep_until(self.look), if self.silent > 0 => {
                        self.pause(connection, sending).await?;
                    }
                    _ = heartbeat.tick() => {
                        connection.heartbeat().await?;
                        self.secure(connection);
                    }
                    _ = keepalive.tick() => {
                        let mut packet = [0u8; 8];
                        packet[..4].copy_from_slice(&connection.ssrc.to_be_bytes());
                        connection.send_call_packet(&packet).await?;
                    }
                    message = receive(&mut connection.ws, &mut connection.seq) => {
                        let handled = connection.handle(message?).await?;
                        // DAVE's messages change the group, and its code,
                        // and say who is connected.
                        self.secure(connection);
                        self.connected.set(connection.dave.users());
                        if let Some((op, data)) = handled {
                            if op == 6 && let Some(round_trip) = Connection::acked(&data) {
                                self.stats.ping(round_trip);
                            }
                            self.learn(op, &data);
                            self.hear_early(&mut connection.dave);
                            if self.watching.learn(op, &data) {
                                self.watching.ask(connection).await?;
                            }
                        }
                    }
                    length = connection.udp.recv(&mut datagram) => {
                        self.receive(connection, &mut datagram[..length?]).await?;
                    }
                }
            }
        }
        .await;
        result.unwrap_or_else(Ended::Dropped)
    }

    /// Waits for a leave or move while disconnected. Camera orders apply
    /// when the call connects again.
    async fn wait_for_order(
        &mut self,
        video: u32,
        orders: &mut mpsc::UnboundedReceiver<Order>,
    ) -> Ended {
        loop {
            match orders.recv().await {
                None | Some(Order::Leave) => return Ended::Left,
                Some(Order::Move(to, reply)) => return Ended::Moved(to, reply),
                Some(Order::Film(camera)) => {
                    self.camera_stopped |= camera.is_none() && self.filming.is_some();
                    self.filming = camera.map(|camera| call_video::Sending::new(camera, video));
                }
                Some(Order::Want(wants)) => self.watching.want(wants),
            }
        }
    }

    /// Notes whether frames leave end-to-end encrypted, the group's privacy
    /// code, and the keys of who is in it.
    fn secure(&self, connection: &Connection) {
        let dave = &connection.dave;
        // Someone who comes or goes makes a new group, with a new code.
        if self
            .stats
            .encryption(dave.encrypting(), dave.privacy_code())
        {
            self.stats.keys(dave.key_pairs());
        }
    }

    /// Learns whose audio each SSRC carries from their speaking messages
    /// and their video ones. Someone already talking when Yapfast joins may
    /// send no speaking message again; their video message, sent for
    /// everyone in the call, names their audio too. Someone who left (13)
    /// takes theirs along, so nothing of them plays or shows them speaking,
    /// and no one else plays quieter for them.
    fn learn(&mut self, op: u64, data: &Value) {
        let ssrc = match op {
            5 => &data["ssrc"],
            12 => &data["audio_ssrc"],
            13 => {
                if let Some(user) = data["user_id"]
                    .as_str()
                    .and_then(|id| id.parse::<u64>().ok())
                {
                    self.users.retain(|_, whose| *whose != user);
                    self.speakers.retain(|_, speaker| speaker.user != user);
                    self.priority.remove(&user);
                }
                return;
            }
            _ => return,
        };
        let user = data["user_id"].as_str().and_then(|id| id.parse().ok());
        if let (Some(user), Some(ssrc)) = (user, ssrc.as_u64().filter(|&ssrc| ssrc != 0)) {
            self.users.insert(ssrc as u32, user);
        }
        if let (5, Some(user)) = (op, user) {
            // Discord's web client counts a priority speaker only while
            // their flags say they speak by voice too.
            let flags = speaking_flags(true);
            if data["speaking"].as_u64().unwrap_or(0) & flags == flags {
                self.priority.insert(user);
            } else {
                self.priority.remove(&user);
            }
        }
    }

    /// Logs why a speaker's audio is dropped when the reason changes, and
    /// every 10 s while it lasts, since it otherwise vanishes unheard. The
    /// first dropped frame's size and Opus TOC byte tell silence from speech.
    fn report_drop(&mut self, ssrc: u32, reason: &'static str, dave: &Dave, frame: &[u8]) {
        let full = self.dropped.len() >= MAX_DROPPED;
        match self.dropped.get_mut(&ssrc) {
            Some((last, count)) if *last == reason => {
                *count += 1;
                if *count % STILL_DROPPING == 0 {
                    tracing::info!(
                        ssrc,
                        reason,
                        dropped = *count,
                        dave = dave.status(),
                        "still dropping a speaker's audio in a call"
                    );
                }
            }
            // Packets can name any SSRC: past this many, a new one isn't
            // kept or logged.
            None if full => {}
            _ => {
                tracing::info!(
                    ssrc,
                    reason,
                    size = frame.len(),
                    toc = frame.first().copied(),
                    dave = dave.status(),
                    "dropping a speaker's audio in a call"
                );
                self.dropped.insert(ssrc, (reason, 1));
            }
        }
    }

    /// Takes up the bit rate chosen in Voice settings, when it changed.
    /// One libopus refuses keeps the last, and says so once, as it isn't
    /// asked again until the setting changes.
    fn follow_bitrate(&mut self) {
        let wanted = (crate::voice::bitrate(), crate::voice::constant_bitrate());
        if wanted == self.encoding {
            return;
        }
        let (bitrate, constant) = wanted;
        let set = self
            .encoder
            .set_bitrate(bitrate)
            .and_then(|()| self.encoder.set_constant_bitrate(constant));
        match set {
            Ok(()) => tracing::info!(bitrate, constant, "the call's microphone bitrate changed"),
            Err(error) => tracing::warn!(%error, bitrate, "the call keeps its bitrate"),
        }
        self.encoding = wanted;
    }

    /// Takes the encoder with less delay, or the usual one, as asked for: only
    /// before someone speaks, as the two don't carry on from each other.
    fn follow_low_delay(&mut self) -> Result<()> {
        let wanted = if crate::voice::low_delay() && self.encoding.0 >= LOW_DELAY_FROM {
            opus::Application::LowDelay
        } else {
            opus::Application::Audio
        };
        if wanted != self.application {
            self.encoder = opus::Encoder::new(2, wanted, self.encoding.0)?;
            self.encoder.set_constant_bitrate(self.encoding.1)?;
            self.application = wanted;
        }
        Ok(())
    }

    /// Sends the microphone while it plays, as soon as each whole 20 ms of
    /// it wait: on a tick of the call's own, they'd wait for 10 ms more on
    /// average, and whatever once waited longer, as after its thread was
    /// held up, would go on waiting for the rest of the call.
    async fn speak(
        &mut self,
        connection: &mut Connection,
        sending: &Mutex<Option<Sending>>,
    ) -> Result<()> {
        loop {
            {
                let sending = lock(sending);
                let Some(sending) = sending
                    .as_ref()
                    .filter(|sending| sending.playing.load(Ordering::Relaxed))
                else {
                    // It paused just now.
                    if self.silent == SILENT_FRAMES
                        && let Some(sent) = self.sent
                    {
                        self.look = Instant::now().max((sent + SILENT_AFTER).into());
                    }
                    return Ok(());
                };
                let mut buffer = lock(&sending.buffer);
                // It waits interleaved; the diagnostics count samples of
                // each channel, as a frame does.
                let waiting = buffer.len() / usize::from(crate::voice::CHANNELS);
                if !take_frame(&mut buffer, &mut self.pcm) {
                    return Ok(());
                }
                let since = self.sent.replace(std::time::Instant::now());
                self.look = Instant::now() + lasts(FRAME) * 2;
                self.diagnostics.microphone(
                    waiting,
                    since.filter(|_| self.silent == SILENT_FRAMES),
                    sending.dropped.swap(0, Ordering::Relaxed),
                );
            }
            self.send(connection).await?;
        }
    }

    /// Encodes and sends the frame of the microphone in `pcm`.
    async fn send(&mut self, connection: &mut Connection) -> Result<()> {
        let marker = self.speaking == 0;
        // Said again when a priority speaker's key goes down or up.
        let flags = speaking_flags(crate::voice::priority());
        if self.speaking != flags {
            send_json(
                &mut connection.ws,
                5,
                json!({"speaking": flags, "delay": 0, "ssrc": connection.ssrc}),
            )
            .await?;
            self.speaking = flags;
        }
        if self.encrypting != Some(connection.dave.encrypting()) {
            self.encrypting = Some(connection.dave.encrypting());
            tracing::info!(
                encrypting = connection.dave.encrypting(),
                dave = connection.dave.status(),
                "the call's microphone is sending"
            );
        }
        self.follow_bitrate();
        // Silent frames went out since, or nothing did.
        let starts = marker || self.silent < SILENT_FRAMES;
        if starts {
            self.follow_low_delay()?;
            self.encoder.start_over()?;
        }
        let (started, first) = self.started;
        let now = started.elapsed().as_micros() as u64 * u64::from(SAMPLE_RATE) / 1_000_000;
        let timestamp = self.stamps.stamp(first.wrapping_add(now as u32), starts);
        let length = self.encoder.encode_float(&self.pcm, &mut self.packet)?;
        let opus = &self.packet[..length];
        if let Some(payload) = connection.dave.encrypt_opus(opus) {
            Self::transmit(
                &mut self.sequence,
                timestamp,
                &mut self.out,
                connection,
                &payload,
                marker,
            )
            .await?;
        }
        self.silent = SILENT_FRAMES;
        Ok(())
    }

    /// Sends five silent frames once the microphone stops, 20 ms apart like
    /// the frames before them, and then says this account stopped speaking.
    /// Sent sooner, they'd make those look late, and a listener wait longer
    /// for the next.
    async fn pause(
        &mut self,
        connection: &mut Connection,
        sending: &Mutex<Option<Sending>>,
    ) -> Result<()> {
        let playing = lock(sending)
            .as_ref()
            .is_some_and(|sending| sending.playing.load(Ordering::Relaxed));
        // 20 ms after this one was due, not after now.
        self.look += lasts(FRAME);
        if playing {
            return Ok(());
        }
        if let Some(payload) = connection.dave.encrypt_opus(&SILENCE) {
            Self::transmit(
                &mut self.sequence,
                self.stamps.next,
                &mut self.out,
                connection,
                &payload,
                false,
            )
            .await?;
        }
        self.stamps.pass();
        self.silent -= 1;
        if self.silent == 0 {
            self.speaking = 0;
            send_json(
                &mut connection.ws,
                5,
                json!({"speaking": 0, "delay": 0, "ssrc": connection.ssrc}),
            )
            .await?;
        }
        Ok(())
    }

    /// Writes `payload` into this account's next audio packet and sends it,
    /// numbered by `sequence`, which goes on to the next packet. The packet is
    /// written into `out`, which the call keeps: a microphone sends 50 frames
    /// a second, and the buffer keeps its room from one to the next.
    async fn transmit(
        sequence: &mut u16,
        timestamp: u32,
        out: &mut Vec<u8>,
        connection: &mut Connection,
        payload: &[u8],
        marker: bool,
    ) -> Result<()> {
        rtp::write_audio_into(out, connection.ssrc, *sequence, timestamp, marker, payload);
        *sequence = sequence.wrapping_add(1);
        let clear = rtp::rtp_clear_len(out).unwrap_or(out.len());
        connection.transport.seal(out, clear)?;
        connection.send_call_packet(out).await?;
        Ok(())
    }

    /// Queues a received Opus packet for its speaker, hands a camera's
    /// packet on, and reads RTCP about this account's packets: their loss,
    /// and what the camera's viewers ask of it.
    async fn receive(&mut self, connection: &mut Connection, datagram: &mut [u8]) -> Result<()> {
        if rtp::is_rtcp(datagram) {
            if let Some(rtcp) = connection.transport.open(datagram, rtp::RTCP_CLEAR) {
                let ours = [connection.ssrc, connection.video];
                self.reported.learn(&self.stats, rtcp, &ours);
                if let Some(filming) = self.filming.as_mut() {
                    filming.feedback(connection, rtcp).await?;
                }
            }
            return Ok(());
        }
        let Some(clear) = rtp::rtp_clear_len(datagram) else {
            return Ok(());
        };
        let Some(plain) = connection.transport.open(datagram, clear) else {
            return Ok(());
        };
        let Some(packet) = rtp::parse(plain) else {
            return Ok(());
        };
        if packet.payload_type != rtp::OPUS {
            self.watching.receive(connection, &packet).await?;
            return Ok(());
        }
        // The voice server fills a line it measures with packets of nothing
        // but padding: they take a number and play nothing.
        if packet.payload.is_empty() {
            self.pass_padding(&packet);
            return Ok(());
        }
        // DAVE keys each sender's frames by who they are, which only the
        // voice gateway tells.
        let Some(&user) = self.users.get(&packet.ssrc) else {
            self.keep_early(&packet);
            self.report_drop(
                packet.ssrc,
                "whose SSRC it is is unknown",
                &connection.dave,
                packet.payload,
            );
            return Ok(());
        };
        self.speaks(&mut connection.dave, user, &packet);
        Ok(())
    }

    /// Takes a packet without audio as one that needn't be waited for.
    fn pass_padding(&mut self, packet: &rtp::Packet<'_>) {
        if let Some(speaker) = self.speakers.get_mut(&packet.ssrc) {
            speaker.skip(packet.sequence, packet.timestamp);
        }
    }

    /// Keeps audio whose SSRC is unknown for a moment: the gateway mostly
    /// names who it is just after they start to speak, and dropping it would
    /// cost their first words.
    fn keep_early(&mut self, packet: &rtp::Packet<'_>) {
        if self.early.len() >= MOST_EARLY {
            self.early.pop_front();
        }
        self.early.push_back(Early {
            ssrc: packet.ssrc,
            sequence: packet.sequence,
            timestamp: packet.timestamp,
            payload: packet.payload.to_vec(),
            arrived: std::time::Instant::now(),
        });
    }

    /// Hears the audio that came before the gateway said whose it is, now
    /// that it did.
    fn hear_early(&mut self, dave: &mut Dave) {
        if self.early.is_empty() {
            return;
        }
        for early in std::mem::take(&mut self.early) {
            if early.arrived.elapsed() >= EARLY_FOR {
                continue;
            }
            let Some(&user) = self.users.get(&early.ssrc) else {
                self.early.push_back(early);
                continue;
            };
            let packet = rtp::Packet {
                payload_type: rtp::OPUS,
                marker: false,
                sequence: early.sequence,
                timestamp: early.timestamp,
                ssrc: early.ssrc,
                payload: &early.payload,
                orientation: None,
            };
            self.speaks(dave, user, &packet);
        }
    }

    /// Takes a packet of `user`'s audio to what plays.
    fn speaks(&mut self, dave: &mut Dave, user: u64, packet: &rtp::Packet<'_>) {
        // Silence passes in the clear even while sealed audio fails.
        let sealed = packet.payload.ends_with(&[0xfa, 0xfa]);
        let Some(opus) = dave.decrypt_opus(user, packet.payload) else {
            self.diagnostics.dave_dropped += 1;
            let reason = dave.unreadable.take().unwrap_or_default();
            self.report_drop(packet.ssrc, reason, dave, packet.payload);
            // Its sequence number carried nothing to play, as Discord's
            // client, which plays by timestamp, takes a frame its decryptor
            // drops, rather than a frame lost to conceal.
            if let Some(speaker) = self.speakers.get_mut(&packet.ssrc) {
                speaker.skip(packet.sequence, packet.timestamp);
            }
            return;
        };
        if sealed && let Some((reason, dropped)) = self.dropped.remove(&packet.ssrc) {
            tracing::info!(
                ssrc = packet.ssrc,
                user,
                reason,
                dropped,
                "hearing a speaker again in a call"
            );
        }
        let speaker = match self.speakers.entry(packet.ssrc) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => match Speaker::new(user) {
                Ok(speaker) => entry.insert(speaker),
                Err(error) => {
                    tracing::warn!(%error, "couldn't decode a speaker");
                    return;
                }
            },
        };
        speaker.user = user;
        speaker.push(packet.sequence, packet.timestamp, opus.into_owned());
    }

    /// Plays everyone's next `length` samples, and forgets those long gone.
    fn hear(&mut self, listener: &Arc<dyn Listener>, length: usize) {
        let now = std::time::Instant::now();
        self.speakers
            .retain(|_, speaker| now.duration_since(speaker.heard) < FORGET);
        let voices: Vec<(u64, &[i16])> = self
            .speakers
            .values_mut()
            .filter_map(|speaker| {
                let user = speaker.user;
                let played = if length < FRAME {
                    speaker.next_soon(now, length)?
                } else {
                    speaker.next()?
                };
                Some((user, played))
            })
            .collect();
        match ducked(&voices, &self.priority) {
            Some(quieter) => {
                let quieter: Vec<(u64, &[i16])> = quieter
                    .iter()
                    .map(|(user, pcm)| (*user, &pcm[..]))
                    .collect();
                listener.tick(&quieter, length);
            }
            None => listener.tick(&voices, length),
        }
    }
}

/// `voices` with everyone but the priority speakers played quieter, while
/// a priority speaker talks; `None` while none does.
fn ducked(voices: &[(u64, &[i16])], priority: &HashSet<u64>) -> Option<Vec<(u64, Vec<i16>)>> {
    voices
        .iter()
        .any(|(user, _)| priority.contains(user))
        .then(|| {
            voices
                .iter()
                .map(|&(user, pcm)| {
                    let pcm = if priority.contains(&user) {
                        pcm.to_vec()
                    } else {
                        pcm.iter()
                            .map(|&sample| (f32::from(sample) * DUCKED) as i16)
                            .collect()
                    };
                    (user, pcm)
                })
                .collect()
        })
}

/// One speaker's audio on its way to the mix: packets in order, waiting a
/// little for those that come late, and decoded one 20 ms frame a tick.
struct Speaker {
    user: u64,
    decoder: opus::Decoder,
    /// Packets by sequence number, oldest first, with their RTP timestamps.
    /// An empty one is a packet end-to-end encryption dropped, which plays as
    /// nothing, unless it held 20 ms of its own.
    waiting: VecDeque<(u16, u32, Vec<u8>)>,
    /// The sequence number to play next, while playing.
    next: Option<u16>,
    /// The RTP timestamp that follows what played last: a dropped packet
    /// with it, before a packet to play with a later one, held that much of
    /// the sender's audio.
    follows: Option<u32>,
    /// Packets missing in a row.
    missing: u8,
    /// Frames skipped for the one after, and concealed, for the log.
    skipped: u32,
    concealed: u32,
    /// Packets kept waiting as one is taken, as many as this speaker's
    /// lateness lately needed.
    cushion: usize,
    /// Frames played since a packet last came late.
    calm: u32,
    /// The last packet concealed as lost, which is late if it still comes.
    given_up: Option<u16>,
    /// Whether the packets wait longer than their lateness needs, as a
    /// sender whose clock runs fast makes them.
    surplus: Surplus,
    /// The last packet decoded, interleaved stereo: room for the longest an
    /// Opus packet can be, 120 ms. Voice comes in 20 ms packets, but music
    /// bots that pass a source's Opus through can send 40 or 60 ms ones.
    pcm: Vec<i16>,
    /// What of `pcm` is still to play, 20 ms a tick.
    left: std::ops::Range<usize>,
    /// How late the packets come. With low delay it says how long they wait,
    /// rather than the cushion.
    lateness: Lateness,
    /// With low delay, what's decoded and still to play, after the
    /// `given` samples that played last.
    ready: Vec<i16>,
    given: usize,
    /// How much of the packet to play next was made up while it hadn't come,
    /// in samples of each channel.
    made_up: usize,
    /// The least by which packets played later than they had to, in ms,
    /// of those counted so far, and by how much the last [`SPARE_OVER`] did.
    over: (f32, u32),
    spare: f32,
    heard: std::time::Instant,
}

/// The most samples per channel an Opus packet decodes to: 120 ms.
const LONGEST: usize = FRAME * 6;

/// Interleaved channels of received audio.
const CHANNELS: usize = crate::voice::CHANNELS as usize;

/// Fades the start of a skipped frame, which carries on from what played
/// before it, into the start of the frame that plays instead.
fn splice(skipped: &[i16], into: &mut [i16]) {
    for (at, (sample, old)) in into.iter_mut().zip(skipped).enumerate() {
        let weight = (at / CHANNELS) as f32 / SPLICE as f32;
        *sample = (f32::from(*old) * (1.0 - weight) + f32::from(*sample) * weight).round() as i16;
    }
}

/// Whether sequence number `a` comes before `b`, across wrapping.
fn before(a: u16, b: u16) -> bool {
    a != b && b.wrapping_sub(a) < 0x8000
}

impl Speaker {
    fn new(user: u64) -> Result<Self> {
        Ok(Self {
            user,
            decoder: opus::Decoder::new(crate::voice::CHANNELS)?,
            waiting: VecDeque::with_capacity(MOST + 1),
            next: None,
            follows: None,
            missing: 0,
            skipped: 0,
            concealed: 0,
            cushion: START - 1,
            calm: 0,
            given_up: None,
            surplus: Surplus::with_cushion(START - 1),
            pcm: vec![0; LONGEST * usize::from(crate::voice::CHANNELS)],
            left: 0..0,
            lateness: Lateness::new(),
            ready: Vec::new(),
            given: 0,
            made_up: 0,
            over: (f32::INFINITY, 0),
            spare: 0.0,
            heard: std::time::Instant::now(),
        })
    }

    fn push(&mut self, sequence: u16, timestamp: u32, opus: Vec<u8>) {
        self.push_at(std::time::Instant::now(), sequence, timestamp, opus);
    }

    fn push_at(&mut self, now: std::time::Instant, sequence: u16, timestamp: u32, opus: Vec<u8>) {
        self.heard = now;
        self.lateness
            .note(now, timestamp, self.next.is_none() && self.queued() == 0);
        self.insert(sequence, timestamp, opus);
    }

    /// Notes that packet `sequence` came but has nothing to play, so it
    /// isn't concealed as lost: senders' packets that end-to-end encryption
    /// drops, which can come many to a frame.
    fn skip(&mut self, sequence: u16, timestamp: u32) {
        self.insert(sequence, timestamp, Vec::new());
    }

    fn insert(&mut self, sequence: u16, timestamp: u32, opus: Vec<u8>) {
        if !opus.is_empty() && self.came_late(sequence, timestamp) {
            self.given_up = None;
            self.calm = 0;
            self.set_cushion((self.cushion + 1).min(MOST_CUSHION));
        }
        if self.next.is_some_and(|next| before(sequence, next)) {
            return;
        }
        let at = self
            .waiting
            .iter()
            .rposition(|(waiting, _, _)| !before(sequence, *waiting))
            .map_or(0, |at| at + 1);
        if at > 0 && self.waiting[at - 1].0 == sequence {
            // A packet with something to play takes a skipped one's place.
            if self.waiting[at - 1].2.is_empty() {
                self.waiting[at - 1] = (sequence, timestamp, opus);
            }
            return;
        }
        self.waiting.insert(at, (sequence, timestamp, opus));
        // Skipped packets don't count, as they hold nothing to wait for,
        // but a run of them is bounded too. A stopped speaker stays
        // stopped: dropped packets piling up mustn't start it.
        while self.queued() > MOST || self.waiting.len() > MOST_WAITING {
            self.waiting.pop_front();
            if self.next.is_some() {
                self.next = self.waiting.front().map(|(sequence, _, _)| *sequence);
            }
        }
    }

    /// Whether a packet comes after its turn to play was concealed. One
    /// with the timestamp of a later turn isn't late: its sender had stopped
    /// talking for a moment.
    fn came_late(&self, sequence: u16, timestamp: u32) -> bool {
        self.given_up == Some(sequence)
            || (self.missing > 0
                && self.next == Some(sequence)
                && self
                    .follows
                    .is_some_and(|follows| (follows.wrapping_sub(timestamp) as i32) > 0))
    }

    fn set_cushion(&mut self, cushion: usize) {
        self.cushion = cushion;
        self.surplus.set_cushion(cushion);
    }

    /// The packets waiting with something to play.
    fn queued(&self) -> usize {
        self.waiting
            .iter()
            .filter(|(_, _, opus)| !opus.is_empty())
            .count()
    }

    /// Whether a dropped packet with `timestamp` held 20 ms of the sender's
    /// audio: it follows what played, and the next packet to play comes
    /// after it. Dropped packets that share a timestamp with a packet to
    /// play, or come in the same 20 ms as many do, held none.
    fn held_time(&self, timestamp: u32) -> bool {
        self.follows == Some(timestamp)
            && self
                .waiting
                .iter()
                .find(|(_, _, opus)| !opus.is_empty())
                .is_some_and(|(_, later, _)| (later.wrapping_sub(timestamp) as i32) > 0)
    }

    /// The next `length` samples of each channel, less than 20 ms, as soon
    /// as the packets' lateness lets them play: nothing while waiting to
    /// start or once stopped.
    fn next_soon(&mut self, now: std::time::Instant, length: usize) -> Option<&[i16]> {
        self.ready.drain(..self.given.min(self.ready.len()));
        self.given = 0;
        // What longer ticks left.
        let left = std::mem::take(&mut self.left);
        self.ready.extend_from_slice(&self.pcm[left]);
        while self.ready.len() < length * CHANNELS {
            let Some(samples) = self.decode_next(Some((now, length))) else {
                break;
            };
            self.ready
                .extend_from_slice(&self.pcm[..samples * CHANNELS]);
            self.catch_up();
        }
        if self.ready.is_empty() {
            return None;
        }
        self.given = length * CHANNELS;
        if self.ready.len() < self.given {
            self.ready.resize(self.given, 0);
        }
        Some(&self.ready[..self.given])
    }

    /// Notes how much later than it has to the packet with `timestamp`
    /// plays: by what's still `ready` before it, and by whole ticks of
    /// `length`, as a packet is only ever taken on one.
    fn note_spare(&mut self, now: std::time::Instant, timestamp: u32, length: usize) {
        let ready = lasts(self.ready.len() / CHANNELS).as_secs_f32() * 1000.0;
        let tick = lasts(length).as_secs_f32() * 1000.0;
        let over = self.lateness.late(now, timestamp) - self.lateness.wanted();
        let over = ready + (over / tick).floor() * tick;
        self.over = (self.over.0.min(over), self.over.1 + 1);
        if self.over.1 >= SPARE_OVER {
            self.spare = self.over.0;
            self.over = (f32::INFINITY, 0);
        }
    }

    /// Takes some of what's ready out while a speaker plays later than they
    /// have to, where it goes unheard.
    fn catch_up(&mut self) {
        if self.spare < SPARE {
            return;
        }
        let samples = self.spare * SAMPLE_RATE as f32 / 1000.0;
        let most = (samples as usize).clamp(SHORTEST_CUT, LONGEST_CUT);
        let cut = shorten(&mut self.ready, CHANNELS, most);
        if cut > 0 {
            let cut = lasts(cut).as_secs_f32() * 1000.0;
            self.spare -= cut;
            self.over.0 -= cut;
            self.skipped += 1;
        }
    }

    /// The next 20 ms, or nothing while waiting to start or once stopped.
    fn next(&mut self) -> Option<&[i16]> {
        self.ready.clear();
        self.given = 0;
        if self.left.is_empty() {
            let samples = self.decode_next(None)?;
            self.left = 0..samples * usize::from(crate::voice::CHANNELS);
        }
        let start = self.left.start;
        let end = self
            .left
            .end
            .min(start + FRAME * usize::from(crate::voice::CHANNELS));
        self.left.start = end;
        Some(&self.pcm[start..end])
    }

    /// Whether a speaker who is quiet starts to play: once enough packets
    /// wait, or with low delay, once the first is as late as the latest
    /// come.
    fn starts(&self, soon: Option<(std::time::Instant, usize)>) -> bool {
        let Some((now, _)) = soon else {
            return self.queued() > self.cushion;
        };
        self.waiting
            .iter()
            .find(|(_, _, opus)| !opus.is_empty())
            .is_some_and(|(_, timestamp, _)| {
                self.lateness.late(now, *timestamp) >= self.lateness.wanted()
            })
    }

    /// Decodes the next packet into `pcm`, or conceals a missing one, and
    /// says how many samples per channel it made. With low delay, `soon` is
    /// the time and how long a tick plays, which is all that's made up of a
    /// packet that may still come.
    fn decode_next(&mut self, soon: Option<(std::time::Instant, usize)>) -> Option<usize> {
        let frame = FRAME * usize::from(crate::voice::CHANNELS);
        let (late, gone) = match soon {
            Some((_, length)) => (length, GONE * (FRAME / length) as u8),
            None => (FRAME, GONE),
        };
        let next = match self.next {
            Some(next) => next,
            None if self.starts(soon) => self.waiting.front()?.0,
            None => return None,
        };
        let mut next = next;
        let mut undecided = false;
        loop {
            match self.waiting.front() {
                Some((sequence, _, _)) if before(*sequence, next) => {}
                // Dropped, and what comes after, which says whether it held
                // time, hasn't come yet: a frame is concealed meanwhile, as
                // for one that's late. Not for long, as someone whose every
                // packet is dropped has to stop.
                Some((sequence, timestamp, opus))
                    if *sequence == next
                        && opus.is_empty()
                        && self.follows == Some(*timestamp)
                        && self.missing + 1 < gone
                        && self.queued() == 0 =>
                {
                    undecided = true;
                    break;
                }
                // Dropped, but it held 20 ms of the sender's audio: that's
                // concealed in its place, as Discord's clients, which play
                // by timestamp, conceal it, rather than played from the next
                // packet early, which would leave the cushion short.
                Some((sequence, timestamp, opus))
                    if *sequence == next && opus.is_empty() && self.held_time(*timestamp) =>
                {
                    self.waiting.pop_front();
                    break;
                }
                // Lost, but as much was made up while it could still come.
                Some((sequence, _, _))
                    if *sequence != next && soon.is_some() && self.made_up >= FRAME =>
                {
                    self.given_up = Some(next);
                    self.made_up = 0;
                    next = next.wrapping_add(1);
                    continue;
                }
                // Skipped: the one after plays in its place.
                Some((sequence, _, opus)) if *sequence == next && opus.is_empty() => {
                    next = next.wrapping_add(1);
                }
                _ => break,
            }
            self.waiting.pop_front();
        }
        self.next = Some(next);
        self.calm += 1;
        if self.calm >= CALM {
            self.calm = 0;
            self.set_cushion((self.cushion - 1).max(START - 1));
        }
        let front = self.waiting.front().filter(|_| !undecided);
        let decoded = match front {
            Some(&(sequence, timestamp, _)) if sequence == next => {
                self.missing = 0;
                self.made_up = 0;
                if let Some((now, length)) = soon {
                    self.note_spare(now, timestamp, length);
                }
                let mut decoded = self.decode(next);
                if let Ok(samples) = decoded
                    && soon.is_none()
                    && self.skips(samples)
                {
                    let mut skipped = [0i16; SPLICE * CHANNELS];
                    skipped.copy_from_slice(&self.pcm[..SPLICE * CHANNELS]);
                    decoded = self.decode(next.wrapping_add(1));
                    if decoded.is_ok() {
                        splice(&skipped, &mut self.pcm);
                        self.skipped += 1;
                    }
                }
                decoded
            }
            waiting => {
                self.missing = self.missing.saturating_add(1);
                if self.missing >= gone && waiting.is_none() {
                    // Stopped talking: wait for them to start again.
                    self.next = None;
                    self.follows = None;
                    self.missing = 0;
                    self.given_up = None;
                    self.made_up = 0;
                    self.surplus = Surplus::with_cushion(self.cushion);
                    return None;
                }
                let concealed = match waiting {
                    // Nothing after it has come either: it's late rather
                    // than lost, so it plays next. Each frame concealed so
                    // makes the queue a frame longer, as far as the packets'
                    // lateness, or the sender's slow clock, needs.
                    None => {
                        self.made_up += late;
                        self.decoder.conceal(&mut self.pcm[..late * CHANNELS])
                    }
                    // The next packet carries this one's forward error
                    // correction.
                    Some((sequence, _, opus))
                        if *sequence == next.wrapping_add(1)
                            && !opus.is_empty()
                            && (soon.is_none() || self.made_up == 0) =>
                    {
                        self.next = Some(next.wrapping_add(1));
                        self.given_up = Some(next);
                        self.decoder.decode(opus, &mut self.pcm[..frame], true)
                    }
                    Some(_) => {
                        self.next = Some(next.wrapping_add(1));
                        self.given_up = Some(next);
                        let made_up = std::mem::take(&mut self.made_up);
                        let rest = match soon {
                            Some(_) => FRAME.saturating_sub(made_up).max(FRAME / 4),
                            None => FRAME,
                        };
                        self.decoder.conceal(&mut self.pcm[..rest * CHANNELS])
                    }
                };
                if let Ok(samples) = concealed {
                    self.concealed += 1;
                    self.follows = self
                        .follows
                        .map(|follows| follows.wrapping_add(samples as u32));
                }
                concealed
            }
        };
        match decoded {
            Ok(samples) if samples > 0 => Some(samples),
            // A packet libopus can't read, or one that decodes to nothing,
            // is a missing frame like any other: Opus conceals 20 ms on from
            // the last frame that played, so the mix hears the sound carry on
            // rather than a hole where a word was. A stream's playout
            // conceals a broken frame the same way.
            decoded => {
                if let Err(error) = decoded {
                    tracing::debug!(%error, "a call's audio packet didn't decode");
                }
                match self.decoder.conceal(&mut self.pcm[..frame]) {
                    Ok(samples) => Some(samples),
                    Err(error) => {
                        tracing::debug!(%error, "couldn't conceal a call's audio frame");
                        None
                    }
                }
            }
        }
    }

    /// Decodes packet `sequence`, the first waiting, into `pcm`.
    fn decode(&mut self, sequence: u16) -> Result<usize> {
        let (_, timestamp, opus) = self.waiting.pop_front().expect("a waiting packet");
        self.next = Some(sequence.wrapping_add(1));
        let decoded = self.decoder.decode(&opus, &mut self.pcm, false);
        if let Ok(samples) = decoded {
            self.follows = Some(timestamp.wrapping_add(samples as u32));
        }
        if decoded.is_err() {
            tracing::debug!(
                sequence,
                length = opus.len(),
                head = ?&opus[..opus.len().min(12)],
                tail = ?&opus[opus.len().saturating_sub(4)..],
                "an undecodable call audio packet"
            );
        }
        decoded
    }

    /// Counts what waits after a packet was taken, beyond the cushion, and
    /// says whether to skip the frame it decoded to, `samples` long, for the
    /// one after.
    fn skips(&mut self, samples: usize) -> bool {
        self.surplus.note(self.queued());
        let following = self.next.is_some_and(|next| {
            self.waiting
                .front()
                .is_some_and(|(sequence, _, opus)| *sequence == next && !opus.is_empty())
        });
        // A long packet, as music bots send, would skip more than a frame.
        if !following || samples != FRAME {
            return false;
        }
        let played = &self.pcm[..samples * usize::from(crate::voice::CHANNELS)];
        self.surplus.skips(|| {
            let power = played
                .iter()
                .map(|sample| (f32::from(*sample) / 32768.0).powi(2))
                .sum::<f32>()
                / played.len() as f32;
            power < QUIET
        })
    }
}

#[cfg(test)]
mod tests {
    /// The RTP timestamp of a sender's packet `sequence`, one 20 ms frame a
    /// packet.
    fn at(sequence: u16) -> u32 {
        u32::from(sequence) * FRAME as u32
    }

    use super::*;

    #[test]
    fn expired_credentials_are_not_resumed_or_reidentified() {
        for code in [4006, 4009, 4014, 4015] {
            let error = anyhow::Error::new(Closed {
                code: Some(code),
                reason: String::new(),
            })
            .context("voice resume");
            assert_eq!(
                crate::voice::invalid_session(&error),
                matches!(code, 4006 | 4009)
            );
            assert_eq!(retryable_open(&error), code == 4015);
        }
    }

    #[cfg(windows)]
    #[test]
    fn voice_recovery_retries_after_a_winsock_dns_error() {
        let dns_error = io::Error::from_raw_os_error(11001);
        let error = anyhow::Error::new(Box::new(WebSocketError::Io(dns_error)))
            .context("couldn't reach the voice server");

        assert!(retryable_open(&error));
    }

    #[test]
    fn a_frame_follows_the_last_ones_timestamp_unless_time_went_by() {
        const LENGTH: u32 = FRAME as u32;
        for start in [5000, u32::MAX - 3 * LENGTH] {
            let at = |frame: u32| start.wrapping_add(frame * LENGTH);
            let mut stamps = Stamps::new(start);
            // After its thread was held up for 200 ms, a microphone's frames
            // come together. They still follow each other.
            for frame in 0..100 {
                let now = if (30..40).contains(&frame) { 40 } else { frame };
                assert_eq!(stamps.stamp(at(now), frame == 0), at(frame));
            }
            // Sound that was lost shows half a second or so after.
            let after: Vec<u32> = (110..170)
                .map(|now| at(now).wrapping_sub(stamps.stamp(at(now), false)) / LENGTH)
                .collect();
            assert_eq!((after[0], after[59]), (10, 0));
            // A pause shows at once, and the time never goes back.
            assert_eq!(stamps.stamp(at(300), true), at(300));
            assert_eq!(stamps.stamp(at(200), true), at(301));
        }
    }

    #[test]
    fn a_tick_takes_only_a_whole_frame_of_the_microphone() {
        let mut pcm = vec![1.0; FRAME * 2];
        let mut buffer: VecDeque<f32> = (0..FRAME).map(|at| at as f32).collect();
        assert!(!take_frame(&mut buffer, &mut pcm));
        assert_eq!(buffer.len(), FRAME, "what waited stays for the next tick");
        buffer.extend((FRAME..FRAME * 3).map(|at| at as f32));
        assert!(take_frame(&mut buffer, &mut pcm));
        // Interleaved as it waited: a stereo microphone's channels stay
        // apart, and a mono one comes already in both.
        assert_eq!(&pcm[..4], &[0.0, 1.0, 2.0, 3.0]);
        assert_eq!(pcm[FRAME * 2 - 1], (FRAME * 2 - 1) as f32);
        assert_eq!(buffer.front(), Some(&(FRAME as f32 * 2.0)));
    }

    fn tone(encoder: &mut opus::Encoder, frame: usize) -> Vec<u8> {
        let pcm: Vec<f32> = (0..FRAME)
            .map(|at| {
                ((frame * FRAME + at) as f32 * 330.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5
            })
            .collect();
        let mut packet = vec![0; 1500];
        let length = encoder.encode_float(&pcm, &mut packet).unwrap();
        packet.truncate(length);
        packet
    }

    #[test]
    fn a_speaker_waits_reorders_conceals_and_stops() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        let packets: Vec<Vec<u8>> = (0..8).map(|frame| tone(&mut encoder, frame)).collect();
        // One packet isn't enough to start.
        speaker.push(65_534, at(65_534), packets[0].clone());
        assert!(speaker.next().is_none(), "waits for 40 ms");
        speaker.push(65_535, at(65_535), packets[1].clone());
        // The fourth arrives before the third, across the wrap.
        speaker.push(1, at(1), packets[3].clone());
        speaker.push(0, at(0), packets[2].clone());
        for _ in 0..4 {
            assert_eq!(speaker.next().map(<[i16]>::len), Some(FRAME * 2));
        }
        assert!(speaker.waiting.is_empty());
        // A packet that comes too late is dropped, not played.
        speaker.push(65_535, at(65_535), packets[1].clone());
        assert!(speaker.waiting.is_empty());
        // Packet 2 is lost: it's concealed from packet 3's error correction.
        speaker.push(3, at(3), packets[5].clone());
        assert!(speaker.next().is_some(), "packet 2, rebuilt");
        assert!(speaker.next().is_some(), "packet 3");
        // Then silence: concealed briefly, then the speaker stops.
        let played = std::iter::from_fn(|| speaker.next().map(|_| ())).count();
        assert_eq!(played, usize::from(GONE) - 1);
        assert!(speaker.next.is_none());
    }

    #[test]
    fn a_broken_packet_plays_concealment_rather_than_leaving_a_hole() {
        // A packet Opus can't read is a missing frame, not a frame of silence:
        // the mix hears the sound carry on from the last frame that played,
        // where a hole would be 20 ms of nothing in the middle of a word.
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        let packets: Vec<Vec<u8>> = (0..6).map(|frame| tone(&mut encoder, frame)).collect();
        for sequence in 0..START as u16 {
            speaker.push(
                sequence,
                at(sequence),
                packets[usize::from(sequence)].clone(),
            );
        }
        let mut played = Vec::new();
        for _ in 0..START {
            played.push(speaker.next().expect("a packet to play").to_vec());
        }
        speaker.push(START as u16, at(START as u16), vec![0xff]);
        let concealed = speaker
            .next()
            .expect("a broken packet still gets its 20 ms")
            .to_vec();
        assert_eq!(concealed.len(), FRAME * 2);
        assert!(
            concealed.iter().any(|&sample| sample != 0),
            "the slot was silence, not concealment"
        );
        assert_ne!(
            concealed,
            played[START - 1],
            "the slot replayed the frame before it"
        );
        // The broken packet was its own slot, so the sound after it plays.
        assert!(speaker.waiting.is_empty());
        speaker.push(START as u16 + 1, at(START as u16 + 1), packets[4].clone());
        assert!(speaker.next().is_some(), "packet 4 plays as itself");
    }

    #[test]
    fn a_missing_packet_beside_a_broken_one_is_concealed_not_replayed() {
        // Packet 3 is lost and packet 4, which would carry its forward error
        // correction, can't be read: 3's slot is made up from the sound
        // before it rather than played again, and 4 gets its own concealing
        // turn, which is Opus's promise for a packet it can't read.
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        let packets: Vec<Vec<u8>> = (0..6).map(|frame| tone(&mut encoder, frame)).collect();
        for sequence in 0..3 {
            speaker.push(
                sequence,
                at(sequence),
                packets[usize::from(sequence)].clone(),
            );
        }
        let mut played = Vec::new();
        for _ in 0..3 {
            played.push(speaker.next().expect("a packet to play").to_vec());
        }
        speaker.push(4, at(4), vec![0xff]);
        let concealed = speaker.next().expect("3's slot, made up").to_vec();
        assert_eq!(concealed.len(), FRAME * 2);
        assert_ne!(concealed, played[2], "3's slot replayed packet 2");
        assert_eq!(
            speaker.next().map(<[i16]>::len),
            Some(FRAME * 2),
            "4's slot, made up too"
        );
        assert!(speaker.waiting.is_empty());
        speaker.push(5, at(5), packets[5].clone());
        assert!(speaker.next().is_some(), "packet 5 plays as itself");
    }

    #[test]
    fn the_end_of_speech_plays_to_the_last_frame() {
        // 1.5 s of speech, a word dying away at -45 dBFS, then the five
        // silent frames Discord's clients send as they stop, one packet a
        // tick. None is skipped: the 20 ms waiting is the cushion, not a
        // surplus, and the dying word isn't quiet enough to go unheard.
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        let mut packets: Vec<Vec<u8>> = (0..75).map(|frame| tone(&mut encoder, frame)).collect();
        for frame in 75..78 {
            let pcm: Vec<f32> = (0..FRAME)
                .map(|at| ((frame * FRAME + at) as f32 * 0.04).sin() * 0.008)
                .collect();
            let mut packet = vec![0; 1500];
            let length = encoder.encode_float(&pcm, &mut packet).unwrap();
            packet.truncate(length);
            packets.push(packet);
        }
        packets.extend(std::iter::repeat_n(
            SILENCE.to_vec(),
            usize::from(SILENT_FRAMES),
        ));
        let mut played = 0;
        for tick in 0..packets.len() + 20 {
            if let Some(packet) = packets.get(tick) {
                speaker.push(tick as u16, at(tick as u16), packet.clone());
            }
            played += usize::from(speaker.next().is_some());
        }
        // Then concealed briefly before the speaker stops.
        assert_eq!(played, packets.len() + usize::from(GONE) - 1);
    }

    #[test]
    fn a_late_packet_is_concealed_then_played() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        let packets: Vec<Vec<u8>> = (0..5).map(|frame| tone(&mut encoder, frame)).collect();
        for sequence in 0..3 {
            speaker.push(
                sequence,
                at(sequence),
                packets[usize::from(sequence)].clone(),
            );
        }
        for _ in 0..3 {
            assert!(speaker.next().is_some());
        }
        // Packet 3 is late: its 20 ms is concealed rather than silent.
        let concealed = speaker.next().expect("a concealed frame");
        assert!(concealed.iter().any(|sample| *sample != 0));
        // It comes, and plays next, with packet 4 waiting behind it.
        speaker.push(3, at(3), packets[3].clone());
        speaker.push(4, at(4), packets[4].clone());
        assert!(speaker.next().is_some());
        assert_eq!(speaker.next, Some(4));
        assert_eq!(speaker.waiting.len(), 1);
    }

    #[test]
    fn a_skipped_frame_fades_into_the_next() {
        let skipped = [1000i16; SPLICE * CHANNELS];
        let mut next = vec![-1000i16; FRAME * CHANNELS];
        splice(&skipped, &mut next);
        assert_eq!(&next[..2], &[1000, 1000]);
        assert!(next.windows(2).all(|pair| pair[1] <= pair[0]), "no jump");
        assert!(
            next[SPLICE * CHANNELS..]
                .iter()
                .all(|sample| *sample == -1000)
        );
    }

    /// A skipped frame's start carries on from the frame that played before
    /// it, as the decoder made it right after, so the splice starts where
    /// playing left off: even into a frame of the opposite phase, it moves
    /// no faster than the tone itself.
    #[test]
    fn a_splice_carries_on_from_what_played() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        // A tone, inverted from frame 4, which plays in frame 3's place.
        for sequence in 0..6u16 {
            let sign = if sequence >= 4 { -1.0 } else { 1.0 };
            let pcm: Vec<f32> = (0..FRAME)
                .map(|at| {
                    let at = usize::from(sequence) * FRAME + at;
                    sign * (at as f32 * 330.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5
                })
                .collect();
            let mut packet = vec![0; 1500];
            let length = encoder.encode_float(&pcm, &mut packet).unwrap();
            packet.truncate(length);
            speaker.push(sequence, at(sequence), packet);
        }
        let mut played: Vec<i16> = Vec::new();
        for _ in 0..3 {
            played.extend_from_slice(speaker.next().unwrap());
        }
        // Frames to spare for a whole second: the next one goes.
        speaker.surplus = Surplus::with_cushion(START - 1);
        for _ in 0..50 {
            speaker.surplus.note(10);
        }
        played.extend_from_slice(speaker.next().unwrap());
        assert_eq!(speaker.next, Some(5), "frame 3 was skipped");
        let steps = |samples: &[i16]| {
            samples
                .iter()
                .zip(&samples[CHANNELS..])
                .map(|(a, b)| (i32::from(*b) - i32::from(*a)).abs())
                .max()
                .unwrap()
        };
        let joined = 3 * FRAME * CHANNELS;
        // The tone's own steps, after the decoder settles.
        let tone = steps(&played[FRAME * CHANNELS..joined]);
        let splice = steps(&played[joined - CHANNELS..joined + SPLICE * CHANNELS + CHANNELS]);
        assert!(
            splice <= tone * 5 / 4,
            "the splice steps {splice}, the tone {tone}"
        );
    }

    #[test]
    fn a_long_packet_plays_over_as_many_ticks() {
        // A music bot passing a source's Opus through can send 60 ms
        // packets: each plays as three 20 ms frames, then the next.
        let mut encoder = opus::Encoder::new(2, opus::Application::Audio, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        let music: Vec<f32> = (0..FRAME * 3 * 2)
            .map(|at| (at as f32 * 0.01).sin() * 0.25)
            .collect();
        for sequence in 0..START as u16 {
            let mut packet = vec![0; 4000];
            let length = encoder.encode_float(&music, &mut packet).unwrap();
            packet.truncate(length);
            speaker.push(sequence, at(sequence), packet);
        }
        for tick in 0..START * 3 {
            assert_eq!(
                speaker.next().map(<[i16]>::len),
                Some(FRAME * 2),
                "tick {tick}"
            );
            assert_eq!(speaker.waiting.len(), START - 1 - tick / 3);
        }
    }

    #[test]
    fn padding_in_a_call_is_neither_lost_nor_dropped_audio() {
        let (frames, _) = channel::sync_channel(1);
        let mut media = Media::new(frames, Arc::default(), Arc::default()).unwrap();
        let mut dave = Dave::new(1, 2);
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        fn packet(sequence: u16, payload: &[u8]) -> rtp::Packet<'_> {
            rtp::Packet {
                payload_type: rtp::OPUS,
                marker: false,
                sequence,
                timestamp: at(sequence.min(3)),
                ssrc: 100,
                payload,
                orientation: None,
            }
        }
        media.pass_padding(&packet(0, &[]));
        assert!(media.speakers.is_empty(), "nobody spoke yet");
        for sequence in 0..4 {
            let payload = tone(&mut encoder, usize::from(sequence));
            media.speaks(&mut dave, 7, &packet(sequence, &payload));
        }
        for sequence in 4..26 {
            media.pass_padding(&packet(sequence, &[]));
        }
        for _ in 0..4 {
            assert!(media.speakers.get_mut(&100).unwrap().next().is_some());
        }
        assert_eq!(media.speakers[&100].concealed, 0);
        assert_eq!(media.diagnostics.dave_dropped, 0);
        assert!(media.dropped.is_empty());
    }

    /// The voice server measures a line with a burst of padding, tens of
    /// packets to a speaker's one: none of their audio goes for it.
    #[test]
    fn a_burst_of_padding_costs_no_audio() {
        for cushion in [START - 1, MOST_CUSHION] {
            for padding in [15, 37, 70] {
                let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
                let mut speaker = Speaker::new(7).unwrap();
                speaker.set_cushion(cushion);
                let mut sequence = 0;
                for frame in 0..200u32 {
                    let packet = tone(&mut encoder, frame as usize);
                    speaker.push(sequence, frame * FRAME as u32, packet);
                    sequence += 1;
                    if (100..110).contains(&frame) {
                        for _ in 0..padding {
                            speaker.skip(sequence, frame * FRAME as u32);
                            sequence += 1;
                        }
                    }
                    speaker.next();
                }
                assert_eq!(speaker.concealed, 0, "{padding} to a packet");
                assert_eq!(speaker.queued(), cushion, "{padding} to a packet");
            }
        }
    }

    #[test]
    fn hears_the_first_words_of_someone_named_a_moment_later() {
        let (frames, _) = channel::sync_channel(1);
        let mut media = Media::new(frames, Arc::default(), Arc::default()).unwrap();
        let mut dave = Dave::new(1, 2);
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        for sequence in 0..13u16 {
            for ssrc in [100, 200] {
                let payload = tone(&mut encoder, usize::from(sequence));
                media.keep_early(&rtp::Packet {
                    payload_type: rtp::OPUS,
                    marker: false,
                    sequence,
                    timestamp: at(sequence),
                    ssrc,
                    payload: &payload,
                    orientation: None,
                });
            }
        }
        media.hear_early(&mut dave);
        assert!(media.speakers.is_empty(), "nobody knows who it is");
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1}));
        media.hear_early(&mut dave);
        assert_eq!(media.speakers[&100].waiting.len(), 13);
        assert_eq!(media.speakers[&100].user, 7);
        assert!(!media.speakers.contains_key(&200), "still unknown");
        // Too long ago to still be worth hearing, and never more than a second.
        for early in &mut media.early {
            early.arrived -= EARLY_FOR;
        }
        media.learn(5, &json!({"user_id": "8", "ssrc": 200, "speaking": 1}));
        media.hear_early(&mut dave);
        assert!(!media.speakers.contains_key(&200) && media.early.is_empty());
        for sequence in 0..200 {
            let payload = [0xf8, 0xff, 0xfe];
            media.keep_early(&rtp::Packet {
                payload_type: rtp::OPUS,
                marker: false,
                sequence,
                timestamp: 0,
                ssrc: 300,
                payload: &payload,
                orientation: None,
            });
        }
        assert_eq!(media.early.len(), MOST_EARLY);
    }

    #[test]
    fn learns_whose_audio_from_speaking_and_video_messages() {
        let (frames, _) = channel::sync_channel(1);
        let mut media = Media::new(frames, Arc::default(), Arc::default()).unwrap();
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1}));
        // Already talking when Yapfast joined: only op 12 names their audio.
        media.learn(
            12,
            &json!({"user_id": "8", "audio_ssrc": 200, "video_ssrc": 0, "streams": []}),
        );
        media.learn(
            12,
            &json!({"user_id": "9", "audio_ssrc": 0, "video_ssrc": 0}),
        );
        assert_eq!(media.users, HashMap::from([(100, 7), (200, 8)]));
    }

    /// A priority speaker plays everyone else quieter while they talk, and
    /// only while their last speaking message said so.
    #[test]
    fn a_priority_speaker_plays_everyone_else_quieter() {
        let (frames, _) = channel::sync_channel(1);
        let mut media = Media::new(frames, Arc::default(), Arc::default()).unwrap();
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1 | 4}));
        media.learn(5, &json!({"user_id": "8", "ssrc": 200, "speaking": 1}));
        let voice = [1000_i16; 4];
        let quieter = ducked(&[(7, &voice[..]), (8, &voice[..])], &media.priority).unwrap();
        assert_eq!(quieter, [(7, voice.to_vec()), (8, vec![100; 4])]);
        assert!(
            ducked(&[(8, &voice[..])], &media.priority).is_none(),
            "nobody's quieter while the priority speaker is silent"
        );
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1}));
        assert!(media.priority.is_empty(), "no longer a priority speaker");
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 2 | 4}));
        assert!(media.priority.is_empty(), "priority counts only by voice");
    }

    /// Someone who leaves stops playing and showing as speaking at once,
    /// rather than for as long as their buffered audio and its concealment
    /// last, their SSRC no longer names them, and a priority speaker who
    /// left no longer makes everyone else quieter.
    #[test]
    fn someone_who_left_is_no_longer_heard() {
        let (frames, _) = channel::sync_channel(1);
        let mut media = Media::new(frames, Arc::default(), Arc::default()).unwrap();
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1 | 4}));
        media.learn(5, &json!({"user_id": "8", "ssrc": 200, "speaking": 1}));
        for (ssrc, user) in [(100, 7), (200, 8)] {
            media.speakers.insert(ssrc, Speaker::new(user).unwrap());
        }
        media.learn(13, &json!({"user_id": "7"}));
        assert_eq!(media.users, HashMap::from([(200, 8)]));
        assert_eq!(media.speakers.keys().copied().collect::<Vec<_>>(), [200]);
        assert!(media.priority.is_empty(), "a priority speaker who left");
    }

    /// Plays `seconds` of someone talking without a pause, their packets
    /// sent `ppm` slower than the ticks (faster if negative) and each
    /// arriving up to `jitter` ms late, and returns how many came too late
    /// to play and the most that waited.
    fn talk_without_a_pause(ppm: f64, jitter: u64, seconds: u64) -> (usize, usize) {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        // Speech has quiet moments: 60 ms in every 200 here.
        let packets: Vec<Vec<u8>> = (0..50)
            .map(|frame| {
                if frame % 10 >= 7 {
                    let mut packet = vec![0; 1500];
                    let length = encoder.encode_float(&[0.0; FRAME], &mut packet).unwrap();
                    packet.truncate(length);
                    packet
                } else {
                    tone(&mut encoder, frame)
                }
            })
            .collect();
        let mut random = 12_345u64;
        let mut arrivals: Vec<(u64, u16)> = (0..seconds * 50)
            .map(|index| {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                let late = (random >> 33) % (jitter * 1000 + 1);
                let sent = (index as f64 * 20_000.0 * (1.0 + ppm * 1e-6)) as u64;
                (sent + late, index as u16)
            })
            .collect();
        arrivals.sort();
        let (mut late, mut most) = (0, 0);
        let mut arrivals = arrivals.into_iter().peekable();
        for tick in 0..seconds * 50 {
            while let Some((_, sequence)) = arrivals.next_if(|(at, _)| *at <= tick * 20_000) {
                if speaker.next.is_some_and(|next| before(sequence, next)) {
                    late += 1;
                }
                speaker.push(
                    sequence,
                    at(sequence),
                    packets[usize::from(sequence) % 50].clone(),
                );
            }
            most = most.max(speaker.waiting.len());
            speaker.next();
        }
        (late, most)
    }

    /// What someone heard of a sender in a call.
    struct Heard {
        /// From a packet being sent to its frame being mixed, on average.
        delay_ms: f64,
        /// Frames made up because their packet hadn't come.
        concealed: u32,
        cushion: usize,
    }

    /// Hears `seconds` of someone who talks 3 s at a time with a second
    /// between, each packet coming as late as `lateness` says, in ms, for its
    /// number and a random number from 0 to 1.
    fn hear_talk(seconds: u64, lateness: impl Fn(u64, f64) -> f64) -> Heard {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let quiet = {
            let mut packet = vec![0; 1500];
            let length = encoder.encode_float(&[0.0; FRAME], &mut packet).unwrap();
            packet.truncate(length);
            packet
        };
        let loud = tone(&mut encoder, 0);
        let mut speaker = Speaker::new(7).unwrap();
        let mut random = 12_345u64;
        let mut arrivals: Vec<(f64, u16, u64)> = (0..seconds * 50)
            .filter(|frame| frame % 200 < 150)
            .enumerate()
            .map(|(sequence, frame)| {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                let chance = (random >> 33) as f64 / (1u64 << 31) as f64;
                let sent = frame as f64 * 20.0;
                (
                    sent + lateness(sequence as u64, chance),
                    sequence as u16,
                    frame,
                )
            })
            .collect();
        let sent: HashMap<u16, f64> = arrivals
            .iter()
            .map(|(_, sequence, frame)| (*sequence, *frame as f64 * 20.0))
            .collect();
        arrivals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut arrivals = arrivals.into_iter().peekable();
        let (mut delays, mut played) = (0.0, 0u32);
        let (mut concealed, mut ends) = (0, 0);
        for tick in 0..seconds * 50 {
            // Ticks fall anywhere between two packets: here, halfway.
            let now = tick as f64 * 20.0 + 10.0;
            while let Some((_, sequence, frame)) = arrivals.next_if(|(at, ..)| *at <= now) {
                let packet = if frame % 10 >= 7 { &quiet } else { &loud };
                speaker.push(sequence, frame as u32 * FRAME as u32, packet.clone());
            }
            let before = (speaker.concealed, speaker.next.is_some());
            speaker.next();
            if speaker.concealed == before.0
                && let Some(next) = speaker.next
            {
                delays += now - sent[&next.wrapping_sub(1)];
                played += 1;
            }
            concealed = speaker.concealed;
            ends += u32::from(before.1 && speaker.next.is_none());
        }
        Heard {
            delay_ms: delays / f64::from(played),
            // Each time they stop talking conceals a few, whatever waited.
            concealed: concealed - ends * u32::from(GONE - 1),
            cushion: speaker.cushion,
        }
    }

    /// Packets that keep time wait for one more, not two.
    #[test]
    fn a_steady_sender_is_heard_within_40_ms() {
        let heard = hear_talk(60, |_, chance| chance * 8.0);
        assert!(heard.delay_ms <= 31.0, "{:.1} ms", heard.delay_ms);
        assert_eq!((heard.concealed, heard.cushion), (0, START - 1));
    }

    /// A sender whose packets keep coming late gets a longer cushion, so
    /// only the first few have to be made up.
    #[test]
    fn late_packets_make_the_cushion_longer() {
        let heard = hear_talk(60, |number, _| if number % 40 == 30 { 45.0 } else { 0.0 });
        assert!(heard.cushion > START - 1);
        assert!(heard.concealed <= 4, "{} frames made up", heard.concealed);
    }

    /// And it goes shorter again once they keep time.
    #[test]
    fn a_calm_minute_makes_the_cushion_shorter() {
        let bad = |number: u64, _| {
            if number < 500 && number % 40 == 30 {
                45.0
            } else {
                0.0
            }
        };
        assert!(hear_talk(20, bad).cushion > START - 1);
        assert_eq!(hear_talk(400, bad).cushion, START - 1);
    }

    /// Someone who stops for a moment isn't late when they go on.
    #[test]
    fn a_pause_isnt_lateness() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        for sequence in 0..START as u16 {
            speaker.push(sequence, at(sequence), tone(&mut encoder, 0));
        }
        for _ in 0..START + 2 {
            speaker.next();
        }
        // The next in number, four frames later in time.
        let resumed = START as u16;
        speaker.push(resumed, at(resumed + 4), tone(&mut encoder, 1));
        assert_eq!(speaker.cushion, START - 1);
    }

    /// [`hear_talk`] with low delay, `lost` packets in a hundred never
    /// coming.
    fn hear_talk_soon(seconds: u64, lost: f64, lateness: impl Fn(u64, f64) -> f64) -> Heard {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        // A voice at 125 Hz with quiet moments, which cuts have to fit in.
        let packets: Vec<Vec<u8>> = (0..150)
            .map(|frame| {
                let pcm: [f32; FRAME] = std::array::from_fn(|at| {
                    let turn = (frame * FRAME + at) as f32 * std::f32::consts::TAU / 384.0;
                    let loud = if frame % 10 >= 7 { 0.001 } else { 0.2 };
                    loud * (turn.sin() + 0.5 * (turn * 2.0).sin() + 0.3 * (turn * 5.0).sin())
                });
                let mut packet = vec![0; 1500];
                let length = encoder.encode_float(&pcm, &mut packet).unwrap();
                packet.truncate(length);
                packet
            })
            .collect();
        let start = std::time::Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let mut speaker = Speaker::new(7).unwrap();
        let mut random = 12_345u64;
        let mut chance = || {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (random >> 33) as f64 / (1u64 << 31) as f64
        };
        let frames: Vec<u64> = (0..seconds * 50)
            .filter(|frame| frame % 200 < 150)
            .collect();
        let mut arrivals: Vec<(f64, u16)> = Vec::new();
        for (sequence, frame) in frames.iter().enumerate() {
            let late = lateness(sequence as u64, chance());
            if chance() * 100.0 >= lost {
                // One never overtakes another.
                let came = *frame as f64 * 20.0 + late;
                let last = arrivals.last().map_or(0.0, |(at, _)| *at);
                arrivals.push((came.max(last), sequence as u16));
            }
        }
        let mut arrivals = arrivals.into_iter().peekable();
        let (mut delays, mut played) = (0.0, 0u32);
        let (mut concealed, mut ends) = (0, 0);
        for tick in 0..seconds * 100 {
            let now = tick as f64 * 10.0 + 3.0;
            while let Some((came, sequence)) = arrivals.next_if(|(came, _)| *came <= now) {
                let frame = frames[usize::from(sequence)];
                speaker.push_at(
                    at(came),
                    sequence,
                    frame as u32 * FRAME as u32,
                    packets[(frame % 200) as usize].clone(),
                );
            }
            let before = (speaker.concealed, speaker.next);
            if let Some(sound) = speaker.next_soon(at(now), FRAME / 2) {
                assert_eq!(sound.len(), FRAME);
            }
            if speaker.concealed == before.0
                && let Some(next) = speaker.next
                && speaker.next != before.1
            {
                let ready = lasts(speaker.ready.len() / CHANNELS).as_secs_f64() * 1000.0;
                let sent = frames[usize::from(next.wrapping_sub(1))] as f64 * 20.0;
                delays += now + ready - 20.0 - sent;
                played += 1;
            }
            concealed = speaker.concealed;
            ends += u32::from(before.1.is_some() && speaker.next.is_none());
        }
        Heard {
            delay_ms: delays / f64::from(played),
            // In steps of 10 ms; each stop makes up to 90 ms of them.
            concealed: concealed.saturating_sub(ends * 9),
            cushion: speaker.lateness.wanted() as usize,
        }
    }

    /// With low delay packets that keep time wait for the next tick and
    /// little more, and nothing has to be made up for it.
    #[test]
    fn a_steady_sender_is_heard_sooner_with_low_delay() {
        let heard = hear_talk_soon(60, 0.0, |_, chance| chance * 4.0);
        assert!(heard.delay_ms <= 14.0, "{:.1} ms", heard.delay_ms);
        assert!(heard.concealed <= 2, "{} steps made up", heard.concealed);
    }

    /// And those that don't wait as long as they need to.
    #[test]
    fn late_packets_wait_longer_with_low_delay() {
        let heard = hear_talk_soon(120, 0.0, |_, chance| chance * 40.0);
        assert!(heard.cushion >= 36, "waits {} ms", heard.cushion);
        assert!(heard.delay_ms <= 54.0, "{:.1} ms", heard.delay_ms);
        assert!(heard.concealed <= 12, "{} steps made up", heard.concealed);
    }

    /// A packet that never comes is made up once, not once while it's
    /// waited for and again after, which would add 20 ms each time.
    #[test]
    fn lost_packets_dont_add_delay_with_low_delay() {
        let heard = hear_talk_soon(120, 5.0, |_, chance| chance * 4.0);
        assert!(heard.delay_ms <= 16.0, "{:.1} ms", heard.delay_ms);
    }

    /// Packets held up once, which then come together, are late for that
    /// moment, and nobody waits longer for the rest of what's said.
    #[test]
    fn a_hiccup_is_soon_forgotten_with_low_delay() {
        let calm = hear_talk_soon(60, 0.0, |_, chance| chance * 4.0);
        let held_up = |packet: u64, chance: f64| match packet {
            500..520 => 400.0 - (packet - 500) as f64 * 20.0,
            _ => chance * 4.0,
        };
        let heard = hear_talk_soon(60, 0.0, held_up);
        let added = heard.delay_ms - calm.delay_ms;
        assert!(added <= 9.0, "{added:.1} ms more on average");
        assert!(heard.cushion <= 8, "waits {} ms", heard.cushion);
    }

    /// Half an hour of a sender whose sound card runs 100 ppm slow or fast,
    /// 180 ms in all, is heard as soon and as whole as one that keeps time.
    #[test]
    fn a_senders_clock_that_drifts_adds_nothing_with_low_delay() {
        // Three packets in four are of someone talking.
        let ms = |packet: u64, ppm: f64| packet as f64 / 0.75 * 20.0 * ppm / 1e6;
        for ppm in [100.0, -100.0] {
            let heard = hear_talk_soon(1700, 0.0, |packet, chance| {
                chance * 4.0 + 1.0 + ms(packet, ppm)
            });
            let drifted = ms(1700 * 50 * 3 / 4 / 2, ppm);
            let delay = heard.delay_ms - drifted;
            assert!((5.0..=17.0).contains(&delay), "{ppm} ppm: {delay:.1} ms");
            assert!(
                heard.concealed <= 40,
                "{ppm} ppm: {} made up",
                heard.concealed
            );
            assert!(heard.cushion <= 14, "{ppm} ppm: waits {} ms", heard.cushion);
        }
    }

    #[test]
    #[ignore = "prints what each kind of connection is heard like"]
    fn measures_the_delay_of_connections() {
        let print = |name: &str, heard: Heard| {
            println!(
                "{name}: {:.1} ms, {} frames made up, cushion {}",
                heard.delay_ms, heard.concealed, heard.cushion
            );
        };
        print("cable, up to 3 ms late", hear_talk(300, |_, c| c * 3.0));
        print("good, up to 9 ms late", hear_talk(300, |_, c| c * 9.0));
        print("Wi-Fi, up to 20 ms late", hear_talk(300, |_, c| c * 20.0));
        print("poor, up to 45 ms late", hear_talk(300, |_, c| c * 45.0));
        let hiccups = |n: u64, c: f64| if n % 500 < 2 { 50.0 } else { c * 3.0 };
        print(
            "cable with a 50 ms hiccup every 10 s",
            hear_talk(300, hiccups),
        );
        println!("with low delay, in steps of 10 ms, and the wait they need in ms:");
        print("cable", hear_talk_soon(300, 0.0, |_, c| c * 3.0));
        print("good", hear_talk_soon(300, 0.0, |_, c| c * 9.0));
        print("Wi-Fi", hear_talk_soon(300, 0.0, |_, c| c * 20.0));
        print("poor", hear_talk_soon(300, 0.0, |_, c| c * 45.0));
        print("hiccups", hear_talk_soon(300, 0.0, hiccups));
        print("good, 2% lost", hear_talk_soon(300, 2.0, |_, c| c * 9.0));
    }

    #[test]
    fn a_slow_senders_clock_doesnt_make_them_choppy() {
        // A sound card 50 ppm slow takes 90 ms in 30 minutes; 2000 ppm
        // takes as much in 45 s.
        let (late, _) = talk_without_a_pause(2000.0, 15, 120);
        assert!(late < 10, "{late} packets came too late to play");
    }

    #[test]
    fn a_fast_senders_clock_doesnt_build_up_delay() {
        let (_, most) = talk_without_a_pause(-2000.0, 15, 120);
        assert!(most <= START + 2, "{most} packets waited");
    }

    /// A sender whose every other packet end-to-end encryption drops, as a
    /// user's log showed for hours, plays a frame a tick, not half speed.
    #[test]
    fn dropped_packets_play_as_nothing_rather_than_lost() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        for frame in 0..10u16 {
            // Each dropped packet shares the next frame's timestamp.
            speaker.push(frame * 2, at(frame), tone(&mut encoder, usize::from(frame)));
            speaker.skip(frame * 2 + 1, at(frame + 1));
        }
        for tick in 0..10 {
            assert!(speaker.next().is_some(), "tick {tick}");
        }
        // All ten played; only the last skipped packet is left, which the
        // next tick passes over.
        assert_eq!(speaker.queued(), 0, "{:?}", speaker.waiting);
        assert_eq!(speaker.next, Some(19));
    }

    /// A burst of dropped packets between two frames, as at the start of
    /// people's speech in that log, neither pushes frames out of the queue
    /// nor plays as half a second concealed.
    #[test]
    fn a_burst_of_dropped_packets_keeps_the_frames_around_it() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        // The burst comes within a frame, sharing a timestamp.
        speaker.push(0, at(0), tone(&mut encoder, 0));
        for sequence in 1..=30 {
            speaker.skip(sequence, at(1));
        }
        for (frame, sequence) in (31..34).enumerate() {
            speaker.push(
                sequence,
                at(frame as u16 + 1),
                tone(&mut encoder, frame + 1),
            );
        }
        assert_eq!(speaker.queued(), 4);
        for _ in 0..4 {
            assert!(speaker.next().is_some());
        }
        assert!(speaker.waiting.is_empty(), "{:?}", speaker.waiting);
        // A packet that comes after its sequence number was skipped plays.
        speaker.skip(34, at(4));
        speaker.push(34, at(4), tone(&mut encoder, 5));
        assert_eq!(speaker.queued(), 1);
        // Skipped ones alone don't start a speaker.
        let mut quiet = Speaker::new(8).unwrap();
        for sequence in 0..10 {
            quiet.skip(sequence, at(sequence));
        }
        assert!(quiet.next().is_none());
    }

    /// A sender whose frames all stop decrypting, as when their key for a
    /// new epoch hasn't come, stops after 100 ms and stays silent: the
    /// dropped packets that pile up while it's stopped don't start it again
    /// to conceal frames that never were.
    #[test]
    fn dropped_packets_alone_dont_start_a_stopped_speaker() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        for sequence in 0..10u16 {
            speaker.push(
                sequence,
                at(sequence),
                tone(&mut encoder, usize::from(sequence)),
            );
        }
        let mut sounding = 0;
        for tick in 0..400u16 {
            if tick >= 10 {
                speaker.skip(tick, at(tick));
            }
            sounding += usize::from(speaker.next().is_some());
        }
        // Ten frames, then concealed until it's gone.
        assert_eq!(sounding, 10 + usize::from(GONE) - 1);
        assert!(speaker.next.is_none());
        // Speech that decrypts again plays at once.
        for sequence in 400..403u16 {
            speaker.push(
                sequence,
                at(sequence),
                tone(&mut encoder, usize::from(sequence)),
            );
        }
        assert!(speaker.next().is_some());
        assert_eq!(speaker.next, Some(401));
    }

    /// What a call's thread does through a 300 ms stall on a machine where
    /// reading a packet is slow, `catch_up` deciding how many a tick reads
    /// before it plays: someone talking, a camera's video at 300 packets a
    /// second, and RTCP. Time is counted, not measured: a datagram of
    /// audio takes 100 µs, RTCP 150 and video 300, about fifty times what
    /// opening and parsing one takes here (0.6 to 3 µs, and DAVE about as
    /// much again for audio), as on a slow processor that a game keeps busy. Between ticks it reads a packet at a time, and a due
    /// tick waits for the packet being read, as `select!` does. Returns the
    /// longest a tick's microphone waited, once due, for the tick before to
    /// finish reading (the stall's missed ticks come at once, so each waits
    /// for the last), the audio packets that came too late to play, and the
    /// ticks from the stall on that played nothing for the speaker.
    fn through_a_stall(catch_up: impl Fn(usize, Duration) -> bool) -> (Duration, usize, usize) {
        #[derive(Clone, Copy)]
        enum Kind {
            Audio(u16),
            Video,
            Rtcp,
        }
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let packet = tone(&mut encoder, 0);
        let mut speaker = Speaker::new(7).unwrap();
        let micros = |micros: u64| Duration::from_micros(micros);
        let (stall, stalled_for, end) = (micros(1_000_000), micros(300_000), micros(3_000_000));
        let mut arrivals: Vec<(Duration, Kind)> = Vec::new();
        for frame in 0..(end.as_micros() / 20_000) as u16 {
            arrivals.push((
                micros(3_000 + u64::from(frame) * 20_000),
                Kind::Audio(frame),
            ));
        }
        for at in (0..end.as_micros() as u64).step_by(3_333) {
            arrivals.push((micros(at + 500), Kind::Video));
        }
        for at in (0..end.as_micros() as u64).step_by(100_000) {
            arrivals.push((micros(at + 7_000), Kind::Rtcp));
        }
        arrivals.sort_by_key(|(at, _)| *at);
        let cost = |kind: Kind| match kind {
            Kind::Audio(_) => micros(100),
            Kind::Video => micros(300),
            Kind::Rtcp => micros(150),
        };
        let mut socket = arrivals.into_iter().peekable();
        let mut read = |now: &mut Duration, speaker: &mut Speaker, late: &mut usize| {
            let (_, kind) = socket.next_if(|(at, _)| *at <= *now)?;
            if let Kind::Audio(sequence) = kind {
                if speaker.next.is_some_and(|next| before(sequence, next)) {
                    *late += 1;
                }
                speaker.push(sequence, at(sequence), packet.clone());
            }
            *now += cost(kind);
            Some(())
        };
        let (mut now, mut due, mut sent) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let (mut held, mut late, mut silent) = (Duration::ZERO, 0, 0);
        while due < end {
            if now >= stall && now < stall + stalled_for {
                // Held up by something else, not by reading.
                now = stall + stalled_for;
                sent = now;
            }
            if now < due {
                // Between ticks: one packet, or wait for the next to come.
                if read(&mut now, &mut speaker, &mut late).is_none() {
                    now = due.min(now + micros(100));
                }
                continue;
            }
            // A tick: the microphone goes out, the socket is read, and
            // everyone plays.
            held = held.max(now - due.max(sent));
            sent = now;
            let started = now;
            let mut count = 0;
            while catch_up(count, now - started)
                && read(&mut now, &mut speaker, &mut late).is_some()
            {
                count += 1;
            }
            let played = speaker.next().is_some();
            if due >= stall && !played {
                silent += 1;
            }
            due += micros(20_000);
        }
        (held, late, silent)
    }

    #[test]
    fn reading_after_a_stall_doesnt_hold_up_the_microphone() {
        let (held, late, silent) = through_a_stall(catches_up);
        // Never longer than the budget and a packet.
        assert!(
            held <= CATCH_UP_TIME + Duration::from_micros(300),
            "{held:?}"
        );
        // The speaker's audio was all read in time to play, and played on
        // every tick from the stall on, concealed while it waited.
        assert_eq!((late, silent), (0, 0));
        // Reading up to 64 packets whatever they cost held the ticks up.
        let (held, _, _) = through_a_stall(|read, _| read < CATCH_UP);
        assert!(held > Duration::from_millis(10), "{held:?}");
    }

    /// A sender's 48 frames, one packet a tick, with two more packets that
    /// DAVE drops after the 20th: each holding a frame's time of its own if
    /// `own_time`, coming on their own ticks, or else sharing the 20th's
    /// timestamp and coming with it. Returns the ticks that sounded and the
    /// fewest packets that waited to play after a tick once the dropped
    /// ones were passed, two ticks after the second came.
    fn two_dropped(own_time: bool) -> (usize, usize) {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        // By tick, what comes: (sequence, timestamp, dropped).
        let mut ticks: Vec<Vec<(u16, u32, bool)>> = Vec::new();
        for frame in 0..48u16 {
            let sequence = if frame < 20 { frame } else { frame + 2 };
            let timestamp = if own_time { at(sequence) } else { at(frame) };
            ticks.push(vec![(sequence, timestamp, false)]);
            if frame == 19 {
                let dropped = [(20, at(20), true), (21, at(21), true)];
                if own_time {
                    ticks.extend(dropped.map(|packet| vec![packet]));
                } else {
                    ticks
                        .last_mut()
                        .unwrap()
                        .extend(dropped.map(|(sequence, _, _)| (sequence, at(19), true)));
                }
            }
        }
        let (mut sounded, mut fewest) = (0, usize::MAX);
        for tick in 0..ticks.len() + 20 {
            for &(sequence, timestamp, dropped) in ticks.get(tick).into_iter().flatten() {
                if dropped {
                    speaker.skip(sequence, timestamp);
                } else {
                    speaker.push(sequence, timestamp, tone(&mut encoder, tick));
                }
            }
            sounded += usize::from(speaker.next().is_some());
            if (24..ticks.len()).contains(&tick) {
                fewest = fewest.min(speaker.queued());
            }
        }
        (sounded, fewest)
    }

    /// Dropped packets each a frame later than the last, as from a sender
    /// some of whose frames don't decrypt, held 20 ms of their audio:
    /// concealed in their place, they keep the sender's timing, and the
    /// 20 ms cushion that waits for late packets. Played from the next
    /// packet instead, the frames after come 40 ms early, and nothing was
    /// left waiting for a late one.
    #[test]
    fn dropped_packets_that_held_time_are_concealed_in_place() {
        let (sounded, fewest) = two_dropped(true);
        assert_eq!(sounded, 50 + usize::from(GONE) - 1);
        assert_eq!(fewest, START - 1);
    }

    /// Dropped packets that share a timestamp held no time of their own,
    /// as in the log #176 fixed: they play as nothing, and the frames
    /// around them keep the cushion.
    #[test]
    fn dropped_packets_sharing_a_timestamp_play_as_nothing() {
        let (sounded, fewest) = two_dropped(false);
        assert_eq!(sounded, 48 + usize::from(GONE) - 1);
        assert_eq!(fewest, START - 1);
    }

    #[test]
    fn diagnostics_count_the_microphone_and_late_ticks() {
        let mut diagnostics = Diagnostics::new();
        let now = std::time::Instant::now();
        let ago = |milliseconds| now.checked_sub(Duration::from_millis(milliseconds));
        for (waiting, last) in [(FRAME, None), (FRAME, ago(0)), (FRAME * 3, ago(50))] {
            diagnostics.microphone(waiting, last, 10);
        }
        assert_eq!((diagnostics.mic_frames, diagnostics.mic_late), (3, 1));
        assert!(diagnostics.mic_latest >= Duration::from_millis(30));
        assert_eq!(
            (diagnostics.mic_most, diagnostics.mic_dropped),
            (FRAME * 3, 30)
        );
        // 99 ticks on time and one 40 ms late: 99 in 100 within the first
        // step, and the latest beyond the steps counted.
        for _ in 0..99 {
            diagnostics.tick(Duration::from_micros(100));
        }
        diagnostics.tick(Duration::from_millis(40));
        assert_eq!(diagnostics.late_p99(), Duration::from_micros(LATE_STEP));
        assert_eq!(diagnostics.latest, Duration::from_millis(40));
        diagnostics.tick(Duration::from_millis(40));
        assert_eq!(
            diagnostics.late_p99(),
            Duration::from_micros(LATE_STEP * LATE_STEPS as u64)
        );
        let mut speakers = HashMap::from([(1, Speaker::new(7).unwrap())]);
        speakers.get_mut(&1).unwrap().concealed = 3;
        assert!(!Diagnostics::new().heard_badly(9));
        assert!(Diagnostics::new().heard_badly(10));
        assert!(diagnostics.heard_badly(0), "played 40 ms late");
        diagnostics.log(&mut speakers);
        assert!(diagnostics.told.is_some() && diagnostics.bad == 0);
        // Another within the minute is counted, and said with the next.
        diagnostics.dave_dropped = 10;
        diagnostics.log(&mut speakers);
        assert_eq!(diagnostics.bad, 1);
        assert_eq!(speakers[&1].concealed, 0);
        assert_eq!(diagnostics.mic_frames, 0);
    }

    #[test]
    fn a_long_stall_keeps_only_the_newest() {
        let mut encoder = opus::Encoder::new(1, opus::Application::Voice, BITRATE).unwrap();
        let mut speaker = Speaker::new(7).unwrap();
        let packet = tone(&mut encoder, 0);
        for sequence in 0..(MOST as u16 + 10) {
            speaker.push(sequence, at(sequence), packet.clone());
        }
        assert_eq!(speaker.waiting.len(), MOST);
        assert_eq!(
            speaker.waiting.front().map(|(sequence, _, _)| *sequence),
            Some(10)
        );
    }
}
