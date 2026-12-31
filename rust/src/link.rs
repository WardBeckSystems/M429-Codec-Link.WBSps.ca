// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! One M429 codec link: its settings, its send side (a flow → a codec → the network) and its receive side (the
//! network → a codec → the jitter buffer → the flow `wbs-codec-rx-<n>`), each on its own thread.
//!
//! Why a separate file: the link is the engine; lib.rs is the API (Application Programming Interface) and store.rs the settings file. The cores
//! (`TransmitCore`, `ReceiveCore`) take and give plain samples and packets, so the loopback test runs them without the MXL (Media eXchange Layer).

use crate::fifo::Fifo;
use crate::gstreamer::{self, GstreamerChild};
use crate::net::{self, Sink};
use crate::opus::{OpusReceiver, OpusTransmitter};
use crate::rtp::{self, Deframer, Got, Track};
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use wbs_mxl::{engine, media_now, ClockedWriter, MxlFlow};
use wbs_rackio::{peaks, peaks_of_double_samples, Reader, MAXIMUM_BLOCK, RING_SECONDS};

/// The rate of every link. Why: the flows, Opus and the decoders' output are 48 kilohertz.
pub(crate) const RATE: u32 = 48_000;
/// The paced step: 5 milliseconds. Why: the same step as the other paced writers (WEB RTC (Real-Time Communication), NDI (Network Device Interface), AES67 (Audio Engineering Society standard 67 for audio over Internet Protocol) receivers).
const STEP: usize = (RATE / 200) as usize;
/// No decoded audio for longer than this: the receive writer stops and the flow's head ages.
/// Why: a far end that went must not look like a live silent source; a public network can pause 100 milliseconds or more.
const HOLD: Duration = Duration::from_millis(500);
/// The bit rates offered, kilobits per second. Why: the steps of the common codecs; 128 kilobits per second is the audit's test point.
pub(crate) const KBPS: [u32; 9] = [32, 48, 64, 96, 128, 160, 192, 256, 320];

/// The codec of a link. Why: the face's CODEC key and the API name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// Opus, 20 milliseconds frames, coded in the Tap.
    Opus,
    /// MP3, 24 milliseconds frames, coded by GStreamer.
    Mp3,
    /// AAC-LC, frames of 1024 samples, coded by GStreamer.
    Aac,
    /// AC-3 (ATSC (Advanced Television Systems Committee) A/52), with dialnorm in every frame. Why: ATSC television sound; A/53 and A/85 need dialnorm.
    Ac3,
}

impl Codec {
    /// Gives the name in the API. Why: one spelling everywhere.
    pub fn name(self) -> &'static str {
        match self {
            Codec::Opus => "opus",
            Codec::Mp3 => "mp3",
            Codec::Aac => "aac",
            Codec::Ac3 => "ac3",
        }
    }
    /// Reads a name of the API. Why: POST /api/codec and codec.json.
    pub fn parse(name: &str) -> Option<Codec> {
        [Codec::Opus, Codec::Mp3, Codec::Aac, Codec::Ac3].into_iter().find(|codec| codec.name() == name)
    }
    /// Gives the codec's frame in samples at 48 kilohertz. Why: the jitter buffer's target is one frame plus JITTER.
    pub(crate) fn frame(self) -> usize {
        match self {
            Codec::Opus => 960,
            Codec::Mp3 => 1152,
            Codec::Aac => 1024,
            Codec::Ac3 => 1536,
        }
    }
    /// Gives the RTP (Real-time Transport Protocol) clock of the codec. Why: MP3 (RFC 2250) counts at 90 kilohertz, AAC (Advanced Audio Coding) and Opus at the audio rate.
    pub(crate) fn clock(self) -> u32 {
        if self == Codec::Mp3 { 90_000 } else { RATE }
    }
    /// Gives the HTTP (HyperText Transfer Protocol) content type. Why: the HTTP source announces it.
    pub(crate) fn mime(self) -> &'static str {
        match self {
            Codec::Opus => "audio/ogg",
            Codec::Mp3 => "audio/mpeg",
            Codec::Aac => "audio/aac",
            Codec::Ac3 => "audio/ac3",
        }
    }
}

/// How a link travels. Why: RTP for codec-to-codec links, HTTP for a streaming server or a web player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// RTP over UDP (User Datagram Protocol), to one address or a multicast group.
    Rtp,
    /// HTTP: a source on a streaming server, or a stream URL (Uniform Resource Locator) to receive.
    Http,
}

impl Transport {
    /// Gives the name in the API. Why: one spelling everywhere.
    pub fn name(self) -> &'static str {
        if self == Transport::Rtp { "rtp" } else { "http" }
    }
    /// Reads a name of the API. Why: POST /api/codec and codec.json.
    pub fn parse(name: &str) -> Option<Transport> {
        match name {
            "rtp" => Some(Transport::Rtp),
            "http" => Some(Transport::Http),
            _ => None,
        }
    }
}

/// The send settings of a link. Why: POST /api/codec sets them; codec.json keeps them.
#[derive(Clone, Debug, PartialEq)]
pub struct TransmitConfiguration {
    /// SEND: true while the link sends.
    pub on: bool,
    /// The flow that it sends (its first two channels; a mono flow to both).
    pub source: String,
    /// The codec it sends.
    pub codec: Codec,
    /// RTP or HTTP.
    pub transport: Transport,
    /// The bit rate, kilobits per second: 32, 48, 64, 96, 128, 160, 192, 256 or 320.
    pub kbps: u32,
    /// RTP: the far codec (a name or an address; a multicast group sends to the group). HTTP: the streaming server.
    pub host: String,
    /// HTTP: true sends the source over TLS (Transport Layer Security), as HTTPS (HyperText Transfer Protocol Secure). Why: the password goes with the request.
    pub tls: bool,
    /// The port of the far end.
    pub port: u16,
    /// HTTP: the mount point ("/live.mp3").
    pub mount: String,
    /// HTTP: the source password. GET /api/codec never gives it.
    pub password: String,
    /// The multicast TTL (Time To Live). Why: a group on a routed plant needs more than 1.
    pub ttl: u32,
    /// AC-3 only: dialnorm, 1–31, the content's loudness below full scale (24 = −24 LKFS (Loudness K-weighted relative to Full Scale)). A/52 5.4.2.8; A/85 7.3.5
    /// writes it unsigned, as here. Why: A/53 Part 5 requires it to equal the loudness of what is sent.
    pub dialnorm: u8,
    /// AC-3 only: AGILE dialnorm (A/85 7.5): it follows the PROGRAMME loudness that the M437 measures of `source`
    /// (/api/programme), starting from `dialnorm`. Else FIXED (A/85 7.3): `dialnorm` as set.
    pub agile: bool,
    /// AC-3 only: PRESET dialnorm (A/85 7.4): four values loaded ahead, A … D, for content of known loudness.
    pub presets: [u8; 4],
    /// The preset in use (0 … 3, A … D) in PRESET mode; None in FIXED or AGILE. Automation switches it (POST tx.preset,
    /// or a LOGIC block); each switch starts the encoder again, a short gap (A/85 7.4.2).
    pub preset: Option<u8>,
}

/// The presets of a new link: the A/85 target first, then a softer, a louder and the softest content.
pub const PRESETS_DEFAULT: [u8; 4] = [24, 27, 21, 31];

impl TransmitConfiguration {
    /// The dialnorm the encoder starts with: the preset in use in PRESET mode, else `dialnorm`.
    pub fn dialnorm_start(&self) -> u8 {
        self.preset.map_or(self.dialnorm, |preset_index| self.presets[preset_index as usize % 4])
    }
}

/// AGILE: the counted blocks before the first change (30 s of programme), and the least time between two changes.
/// Why: each change starts the encoder again (a short gap), so it changes only when dialnorm is out of A/85's ±2 decibels.
pub const AGILE_MINIMUM_BLOCKS: u64 = 300;
pub const AGILE_EVERY: Duration = Duration::from_secs(30);

/// Gives the new dialnorm of an AGILE link, or None: only once the reading is settled and dialnorm `now` no longer
/// agrees with it within ±2 decibels (A/85 section 6). Pure: the send thread asks it, the tests too.
pub fn agile_next(now: u8, programme: Option<f64>, blocks: u64) -> Option<u8> {
    let programme_loudness = programme.filter(|loudness| loudness.is_finite())?;
    if blocks < AGILE_MINIMUM_BLOCKS || (-(now as f64) - programme_loudness).abs() <= 2.0 {
        return None;
    }
    Some((-programme_loudness).round().clamp(1.0, 31.0) as u8)
}

/// The dialnorm of a new link: 24, A/85's Target Loudness of −24 LKFS for content without metadata (A/85 section 6).
pub const DIALNORM_DEFAULT: u8 = 24;

/// The receive settings of a link. Why: POST /api/codec sets them; codec.json keeps them.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceiveConfiguration {
    /// RECEIVE: true while the link receives.
    pub on: bool,
    /// The codec it expects over RTP (an HTTP stream says its own).
    pub codec: Codec,
    /// RTP or HTTP.
    pub transport: Transport,
    /// RTP: the UDP port it listens on.
    pub port: u16,
    /// RTP: the multicast group to join ("" = unicast).
    pub group: String,
    /// HTTP: the stream URL.
    pub url: String,
    /// The jitter buffer above one frame, milliseconds. Why: a public network needs more than a LAN (Local Area Network).
    pub jitter_milliseconds: u32,
}

/// The settings of one link. Why: one module of the face.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkConfiguration {
    /// The user's label (yellow, 8 characters); "" = none.
    pub name: String,
    /// The send side.
    pub transmit: TransmitConfiguration,
    /// The receive side.
    pub receive: ReceiveConfiguration,
}

impl LinkConfiguration {
    /// Gives the default of link `link_number`: both sides off, Opus over RTP at 128 kilobits per second, port 5200 + 2 (link_number − 1), jitter 60 milliseconds.
    ///
    /// Why: the ports of the links do not meet AES67's 5004 and each link has its own; Opus needs no GStreamer.
    pub fn default_for(link_number: usize) -> LinkConfiguration {
        let port = 5200 + 2 * (link_number as u16 - 1);
        LinkConfiguration {
            name: String::new(),
            transmit: TransmitConfiguration { on: false, source: String::new(), codec: Codec::Opus, transport: Transport::Rtp, kbps: 128, host: String::new(), tls: false, port, mount: "/live".into(), password: String::new(), ttl: 16, dialnorm: DIALNORM_DEFAULT, agile: false, presets: PRESETS_DEFAULT, preset: None },
            receive: ReceiveConfiguration { on: false, codec: Codec::Opus, transport: Transport::Rtp, port, group: String::new(), url: String::new(), jitter_milliseconds: 60 },
        }
    }
}

/// The send side's codec: native Opus RTP, or a GStreamer child (MP3 / AAC RTP, and every HTTP stream).
///
/// Why: link.rs and the loopback test feed it samples and send what it gives.
pub(crate) enum TransmitCore {
    Opus(OpusTransmitter, Vec<Vec<u8>>),
    Gstreamer(GstreamerChild, Option<Deframer>),
}

impl TransmitCore {
    /// Makes the send codec. Why: one call for each start of a sending link.
    pub(crate) fn new(codec: Codec, transport: Transport, kbps: u32, dialnorm: u8, ssrc: u32, label: &str) -> Result<TransmitCore, String> {
        if codec == Codec::Opus && transport == Transport::Rtp {
            return Ok(TransmitCore::Opus(OpusTransmitter::new(kbps, ssrc)?, Vec::new()));
        }
        let (aac_encoder, _, _) = gstreamer::elements();
        let child = GstreamerChild::start(label, &gstreamer::transmit_text(codec, transport, kbps, dialnorm, &aac_encoder))?;
        Ok(TransmitCore::Gstreamer(child, (transport == Transport::Rtp).then(Deframer::default)))
    }

    /// Takes interleaved stereo samples. Why: the paced reader gives each 5 milliseconds of the flow.
    pub(crate) fn push(&mut self, interleaved: &[f32]) -> Result<(), String> {
        match self {
            TransmitCore::Opus(encoder, out) => {
                out.extend(encoder.push(interleaved));
                Ok(())
            }
            TransmitCore::Gstreamer(child, _) => {
                let bytes: Vec<u8> = interleaved.iter().flat_map(|sample| sample.to_le_bytes()).collect();
                if child.write(&bytes) { Ok(()) } else { Err(format!("GStreamer stopped: {}", child.last_error())) }
            }
        }
    }

    /// Gives what is ready to send: RTP packets, or HTTP stream chunks. Why: the sender writes them to the sink.
    pub(crate) fn pull(&mut self) -> Vec<Vec<u8>> {
        match self {
            TransmitCore::Opus(_, out) => std::mem::take(out),
            TransmitCore::Gstreamer(child, deframer) => {
                let chunks: Vec<Vec<u8>> = child.out.try_iter().collect();
                match deframer {
                    Some(deframer) => chunks.iter().flat_map(|chunk| deframer.push(chunk)).collect(),
                    None => chunks,
                }
            }
        }
    }
}

/// The receive side's codec: native Opus, or a GStreamer child; and for RTP the tracker (loss, repeats).
///
/// Why: link.rs and the loopback test give it what the network gives and take the samples.
pub(crate) struct ReceiveCore {
    codec: Codec,
    transport: Transport,
    decoder: ReceiveDecoder,
    pub(crate) track: Track,
    epoch: Instant,
    pcm: Vec<f32>,
    /// Bytes of the GStreamer output not yet a whole stereo float sample.
    rest: Vec<u8>,
    pub(crate) http_bytes: u64,
    /// The name of the decoder program in the log, and when it started last.
    label: String,
    started: Instant,
}

/// The time between two starts of a decoder program that ends. Why: as the send side; a pipeline that cannot run must not
/// start as fast as the computer can.
const AGAIN: Duration = Duration::from_secs(2);

/// Starts the decoder program of a receiving link. Why: the start of the link and each later start use the same pipeline.
fn start_decoder(codec: Codec, transport: Transport, label: &str) -> Result<GstreamerChild, String> {
    let (_, aac_decoder, mp3_decoder) = gstreamer::elements();
    GstreamerChild::start(label, &gstreamer::receive_text(codec, transport, &aac_decoder, &mp3_decoder))
}

enum ReceiveDecoder {
    Opus(OpusReceiver),
    Gstreamer(GstreamerChild),
}

impl ReceiveCore {
    /// Makes the receive codec. Why: one call for each start of a receiving link.
    pub(crate) fn new(codec: Codec, transport: Transport, label: &str) -> Result<ReceiveCore, String> {
        let decoder = if codec == Codec::Opus && transport == Transport::Rtp {
            ReceiveDecoder::Opus(OpusReceiver::new()?)
        } else {
            ReceiveDecoder::Gstreamer(start_decoder(codec, transport, label)?)
        };
        Ok(ReceiveCore { label: label.to_string(), started: Instant::now(), codec, transport, decoder, track: Track::default(), epoch: Instant::now(), pcm: Vec::new(), rest: Vec::new(), http_bytes: 0 })
    }

    /// Starts the decoder program again when it ended and AGAIN has passed since its last start. True when it did.
    ///
    /// Why: it ends at data that it cannot read. The link then stayed silent until a person turned it off and on.
    pub(crate) fn start_again(&mut self, now: Instant) -> bool {
        let ReceiveDecoder::Gstreamer(child) = &mut self.decoder else { return false };
        if now.saturating_duration_since(self.started) < AGAIN || child.alive() {
            return false;
        }
        self.started = now;
        let Ok(next) = start_decoder(self.codec, self.transport, &self.label) else { return false };
        *child = next;
        self.rest.clear();
        true
    }

    /// Takes one packet (RTP) or chunk (HTTP) that arrived at `at`. Why: the network thread gives each.
    pub(crate) fn push(&mut self, data: &[u8], at: Instant) -> Result<(), String> {
        if self.transport == Transport::Http {
            self.http_bytes += data.len() as u64;
            return match &mut self.decoder {
                ReceiveDecoder::Gstreamer(child) => {
                    if child.write(data) { Ok(()) } else { Err(format!("GStreamer stopped: {}", child.last_error())) }
                }
                ReceiveDecoder::Opus(_) => Ok(()),
            };
        }
        let repeat = self.codec != Codec::Opus;
        let Got::Packet { repeats, rtp } = self.track.packet(data, at, self.epoch, self.codec.clock(), repeat) else { return Ok(()) };
        match &mut self.decoder {
            ReceiveDecoder::Opus(decoder) => {
                let pcm = decoder.packet(rtp.timestamp, rtp.payload);
                self.pcm.extend(pcm);
                Ok(())
            }
            ReceiveDecoder::Gstreamer(child) => {
                let mut all: Vec<u8> = repeats.iter().flat_map(|repeat| rtp::frame(repeat)).collect();
                all.extend(rtp::frame(data));
                if child.write(&all) { Ok(()) } else { Err(format!("GStreamer stopped: {}", child.last_error())) }
            }
        }
    }

    /// Gives the decoded interleaved stereo samples so far. Why: the jitter buffer takes them.
    pub(crate) fn pull(&mut self) -> Vec<f32> {
        if let ReceiveDecoder::Gstreamer(child) = &mut self.decoder {
            for chunk in child.out.try_iter() {
                self.rest.extend(chunk);
            }
            let whole = self.rest.len() / 8 * 8;
            self.pcm.extend(self.rest[..whole].chunks_exact(4).map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])));
            self.rest.drain(..whole);
        }
        std::mem::take(&mut self.pcm)
    }

    /// Gives the samples that libopus concealed (each channel). Why: the face shows them on the pointer.
    pub(crate) fn concealed(&self) -> u64 {
        match &self.decoder {
            ReceiveDecoder::Opus(decoder) => decoder.concealed,
            ReceiveDecoder::Gstreamer(_) => 0,
        }
    }

    /// Gives the last GStreamer error, or "" while it runs. Why: the face shows why a link has no audio.
    pub(crate) fn gstreamer_error(&mut self) -> String {
        match &mut self.decoder {
            ReceiveDecoder::Gstreamer(child) => {
                if child.alive() { String::new() } else { format!("GStreamer stopped: {}", child.last_error()) }
            }
            ReceiveDecoder::Opus(_) => String::new(),
        }
    }
}

/// Splits interleaved stereo into two channels. Why: the jitter buffer and the ring are planar.
pub(crate) fn planar(interleaved: &[f32]) -> Vec<Vec<f64>> {
    let mut channels = vec![Vec::new(), Vec::new()];
    for frame in interleaved.chunks_exact(2) {
        channels[0].push(frame[0] as f64);
        channels[1].push(frame[1] as f64);
    }
    channels
}

/// The counts of one side of a link, for GET /api/codec. Why: the threads write them, the API reads them.
#[derive(Default, Clone)]
pub(crate) struct Stats {
    pub running: bool,
    pub error: String,
    pub packets: u64,
    pub bytes: u64,
    pub kbps: f64,
    pub lost: u64,
    pub late: u64,
    pub loss: f64,
    pub jitter_milliseconds: f64,
    pub buffer_milliseconds: u32,
    pub slips: u64,
    pub concealed: u64,
    pub live: bool,
    pub peak: Vec<f32>,
    /// AC-3: the dialnorm in the stream now (AGILE moves it); 0 for the other codecs.
    pub dialnorm: u8,
    /// For the bit rate: the bytes and the time at the last whole second.
    mark: Option<(Instant, u64)>,
}

impl Stats {
    /// Adds `byte_count` bytes and renews the bit rate once a second. Why: the face shows kilobits per second.
    fn count(&mut self, byte_count: u64) {
        self.bytes += byte_count;
        let now = Instant::now();
        match self.mark {
            Some((then, bytes_then)) if now.duration_since(then) >= Duration::from_secs(1) => {
                self.kbps = (self.bytes - bytes_then) as f64 * 8.0 / 1000.0 / now.duration_since(then).as_secs_f64();
                self.mark = Some((now, self.bytes));
            }
            None => self.mark = Some((now, self.bytes)),
            _ => {}
        }
    }
}

/// A running side: its stop flag and its thread. Why: a change of settings stops it and starts a new one.
pub(crate) struct Run {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Gives the flow id of link `link_number`'s receive side. Why: one name rule for the Tap, the router and the face.
pub fn receive_flow(link_number: usize) -> String {
    format!("wbs-codec-rx-{link_number}")
}

/// Starts the send side of link `link_number`. Why: lib.rs calls it when the send side is turned on or its settings change.
pub(crate) fn start_transmit(link_number: usize, configuration: TransmitConfiguration, stats: Arc<Mutex<Stats>>) -> Run {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let thread = wbs_common::spawn_named("codec-tx", move || transmit_loop(link_number, configuration, stats, thread_stop));
    Run { stop, thread: Some(thread) }
}

/// Sets the error of a side. Why: every failure is shown on the face the same way.
fn fail(stats: &Arc<Mutex<Stats>>, error: impl Into<String>) {
    let mut side = stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    side.error = error.into();
    side.live = false;
}

/// The send thread: each 5 milliseconds it reads the flow's new samples, codes them and sends what is ready.
///
/// Why: the codec and the network must never hold the Tap's audio; a failure is shown and tried again each 2 s.
fn transmit_loop(link_number: usize, configuration: TransmitConfiguration, stats: Arc<Mutex<Stats>>, stop: Arc<AtomicBool>) {
    let label = format!("CODEC LINK {link_number} TX");
    let agile = configuration.agile && configuration.preset.is_none() && configuration.codec == Codec::Ac3;
    let mut dialnorm = configuration.dialnorm_start();
    let mut moved = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if let Some(why) = wbs_common::profile::refuse_transmit() {
            fail(&stats, why);
            sleep_unless(&stop, 2000);
            continue;
        }
        let ssrc = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since_epoch| since_epoch.subsec_nanos())) ^ (link_number as u32) << 24;
        let sink = match configuration.transport {
            Transport::Rtp => Sink::udp(&configuration.host, configuration.port, configuration.ttl),
            Transport::Http => configuration
                .tls
                .then(net::public_roots)
                .transpose()
                .and_then(|security| Sink::http(&configuration.host, configuration.port, &configuration.mount, &configuration.password, configuration.codec.mime(), &label, security)),
        };
        let (mut sink, mut core) = match sink.and_then(|sink| TransmitCore::new(configuration.codec, configuration.transport, configuration.kbps, dialnorm, ssrc, &label).map(|core| (sink, core))) {
            Ok(opened) => opened,
            Err(error) => {
                fail(&stats, error);
                sleep_unless(&stop, 2000);
                continue;
            }
        };
        {
            let mut side = stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            side.running = true;
            side.dialnorm = if configuration.codec == Codec::Ac3 { dialnorm } else { 0 };
        }
        let mut looked = Instant::now();
        let (mut reader, mut cursor, mut tries) = (None::<Reader>, 0usize, Instant::now() - Duration::from_secs(10));
        let mut peak = Vec::new();
        let mut failure = String::new();
        while !stop.load(Ordering::Relaxed) && failure.is_empty() {
            std::thread::sleep(Duration::from_millis(5));
            // AGILE: each 5 s the M437's reading of the input; a new dialnorm starts the encoder again.
            if agile && looked.elapsed() >= Duration::from_secs(5) {
                looked = Instant::now();
                let query = format!("flow={}", configuration.source);
                let reply = wbs_plugin::route_get("/api/programme", &query).and_then(|response| wbs_plugin::params::reply_value(&response)).unwrap_or_default();
                if let Some(next_dialnorm) = agile_next(dialnorm, reply["programme"].as_f64(), reply["blocks"].as_u64().unwrap_or(0)).filter(|_| moved.elapsed() >= AGILE_EVERY) {
                    wbs_log::information("codec", &format!("{label}: AGILE dialnorm {dialnorm} -> {next_dialnorm} (PROGRAMME {} LKFS)", reply["programme"]));
                    (dialnorm, moved) = (next_dialnorm, Instant::now());
                    break;
                }
            }
            if reader.is_none() && tries.elapsed() >= Duration::from_secs(1) {
                tries = Instant::now();
                match Reader::open(&configuration.source) {
                    Some(opened_reader) if opened_reader.rate() == RATE => {
                        cursor = opened_reader.head().unwrap_or(0);
                        reader = Some(opened_reader);
                        stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).error.clear();
                    }
                    Some(other_reader) => fail(&stats, format!("{}: {} Hz (48 kHz only)", configuration.source, other_reader.rate())),
                    None => fail(&stats, if configuration.source.is_empty() { "no input".to_string() } else { format!("{} not found", configuration.source) }),
                }
            }
            if let Some(open_reader) = &reader {
                let Some(head) = open_reader.head() else {
                    reader = None;
                    continue;
                };
                let ring_length = open_reader.ring_length().max(1);
                let mut available = (head + ring_length - cursor) % ring_length;
                if available > MAXIMUM_BLOCK {
                    cursor = (head + ring_length - MAXIMUM_BLOCK) % ring_length;
                    available = MAXIMUM_BLOCK;
                }
                if available > 0 {
                    let block = open_reader.read(cursor, available);
                    cursor = (cursor + available) % ring_length;
                    let (left, right) = match block.as_slice() {
                        [] => continue,
                        [m] => (m.clone(), m.clone()),
                        [left_channel, right_channel, ..] => (left_channel.clone(), right_channel.clone()),
                    };
                    peaks(&[left.clone(), right.clone()], &mut peak);
                    let interleaved: Vec<f32> = left.iter().zip(&right).flat_map(|(left_sample, right_sample)| [*left_sample, *right_sample]).collect();
                    if let Err(error) = core.push(&interleaved) {
                        failure = error;
                    }
                }
            }
            let mut sent = (0u64, 0u64);
            for packet in core.pull() {
                if let Err(error) = sink.send(&packet) {
                    // UDP to an unreachable far end gives an error each packet; only HTTP ends on it.
                    if configuration.transport == Transport::Http {
                        failure = format!("the server closed: {error}");
                        break;
                    }
                    continue;
                }
                sent.0 += 1;
                sent.1 += packet.len() as u64;
            }
            let mut side = stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if sent.0 > 0 {
                side.packets += sent.0;
                side.live = true;
            }
            side.count(sent.1);
            side.peak = peak.clone();
        }
        if !failure.is_empty() {
            fail(&stats, failure);
            sleep_unless(&stop, 2000);
        }
    }
    let mut side = stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    side.running = false;
    side.live = false;
}

/// Sleeps `milliseconds`, waking early on `stop`. Why: a stopped link must end at once, not after its retry wait.
fn sleep_unless(stop: &AtomicBool, milliseconds: u64) {
    let until = Instant::now() + Duration::from_millis(milliseconds);
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Starts the receive side of link `link_number`. Why: lib.rs calls it when the receive side is turned on or its settings change.
pub(crate) fn start_receive(link_number: usize, configuration: ReceiveConfiguration, label: String, stats: Arc<Mutex<Stats>>) -> Run {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let thread = wbs_common::spawn_named("codec-rx", move || receive_loop(link_number, configuration, label, stats, thread_stop));
    Run { stop, thread: Some(thread) }
}

/// The most packets that one pass of the receive thread decodes.
const MOST_EACH_PASS: usize = 64;

/// The packets of a source with the time each one came, and the flag that stops the source.
type Source = (Receiver<(Vec<u8>, Instant)>, Arc<AtomicBool>);

/// Opens the network side of a receiving link.
fn open_source(configuration: &ReceiveConfiguration, network_error: &Arc<Mutex<String>>) -> Result<Source, String> {
    let (packet_sender, packet_receiver) = sync_channel::<(Vec<u8>, Instant)>(net::MOST_WAITING);
    let stop = Arc::new(AtomicBool::new(false));
    match configuration.transport {
        Transport::Rtp => {
            let group = configuration.group.parse::<Ipv4Addr>().ok().filter(Ipv4Addr::is_multicast);
            net::udp_source(configuration.port, group, packet_sender, stop.clone())?;
        }
        Transport::Http => net::http_source(configuration.url.clone(), packet_sender, stop.clone(), network_error.clone()),
    }
    Ok((packet_receiver, stop))
}

/// Starts the decoder of a receiving link again when it ended (`ReceiveCore::start_again`). An HTTP stream is then opened
/// again too.
///
/// Why: some streams tell their format at the start only, and a new decoder must hear it.
fn follow_decoder(core: &mut ReceiveCore, configuration: &ReceiveConfiguration, network_error: &Arc<Mutex<String>>, source: (&mut Receiver<(Vec<u8>, Instant)>, &mut Arc<AtomicBool>)) {
    if !core.start_again(Instant::now()) || configuration.transport != Transport::Http {
        return;
    }
    if let Ok(next) = open_source(configuration, network_error) {
        source.1.store(true, Ordering::Relaxed);
        (*source.0, *source.1) = next;
    }
}

/// The receive thread: the network's packets into the codec, the samples into the jitter buffer, and each 5 milliseconds the
/// due samples on the TAI (International Atomic Time) clock into `wbs-codec-rx-<n>`.
///
/// Why: the flow moves on the Tap's clock whatever the network does; a gap shows as a slip, never as a stall.
fn receive_loop(link_number: usize, configuration: ReceiveConfiguration, label: String, stats: Arc<Mutex<Stats>>, stop: Arc<AtomicBool>) {
    let network_error = Arc::new(Mutex::new(String::new()));
    let (mut packet_receiver, mut net_stop) = match open_source(&configuration, &network_error) {
        Ok(opened) => opened,
        Err(error) => {
            fail(&stats, error);
            return;
        }
    };
    let mut core = match ReceiveCore::new(configuration.codec, configuration.transport, &label) {
        Ok(core) => core,
        Err(error) => {
            fail(&stats, error);
            net_stop.store(true, Ordering::Relaxed);
            return;
        }
    };
    let mxl_engine = engine();
    let flow_id = receive_flow(link_number);
    let flow = Arc::new(MxlFlow::new(&mxl_engine.shared_memory_base_folder(), &mxl_engine.domain_id(), &flow_id, &label, RATE, 2, RATE as usize * RING_SECONDS, 256, "rack"));
    wbs_mxl::register_flow(flow.clone());
    stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).running = true;
    let mut fifo = Fifo::with_frame(2, RATE, configuration.jitter_milliseconds, configuration.codec.frame());
    let mut writer = ClockedWriter::default();
    let (mut slips_before, mut writing, mut last) = (0u64, false, None::<Instant>);
    let mut peak = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let mut got = 0u64;
        let mut bytes = 0u64;
        let mut failure = String::new();
        match packet_receiver.recv_timeout(Duration::from_millis(2)) {
            Ok((packet, at)) => {
                bytes += packet.len() as u64;
                got += 1;
                if let Err(error) = core.push(&packet, at) {
                    failure = error;
                }
                // Some packets each pass. Why: with a sender faster than the decoder, a pass with no limit never ended, and the
                // link could not be stopped.
                for (packet, at) in packet_receiver.try_iter().take(MOST_EACH_PASS) {
                    bytes += packet.len() as u64;
                    got += 1;
                    if let Err(error) = core.push(&packet, at) {
                        failure = error;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => failure = "the network side ended".into(),
        }
        let pcm = core.pull();
        if !pcm.is_empty() {
            let channels = planar(&pcm);
            peaks_of_double_samples(&channels, &mut peak);
            fifo.push(&channels);
            last = Some(Instant::now());
        }
        let now = Instant::now();
        let live = last.is_some_and(|last_audio| now.duration_since(last_audio) <= HOLD);
        if !live && writing {
            // The far end stopped: the head ages, and the next audio starts a new writer at "now".
            writing = false;
            slips_before += writer.slips;
            writer = ClockedWriter::default();
            fifo = Fifo::with_frame(2, RATE, configuration.jitter_milliseconds, configuration.codec.frame());
            peak.iter_mut().for_each(|peak_value| *peak_value = 0.0);
        }
        if live {
            writing = true;
            let media_time = media_now(RATE);
            let due = writer.due(media_time, RATE).min(MAXIMUM_BLOCK);
            if due >= STEP {
                let channels = fifo.take(due);
                writer.write_at(&flow, media_time, &channels);
            }
        }
        if failure.is_empty() {
            failure = core.gstreamer_error();
        }
        follow_decoder(&mut core, &configuration, &network_error, (&mut packet_receiver, &mut net_stop));
        if failure.is_empty() {
            failure = network_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        }
        let mut side = stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        side.error = failure;
        side.packets += got;
        side.count(bytes);
        side.lost = core.track.lost;
        side.late = core.track.late;
        side.loss = core.track.loss();
        side.jitter_milliseconds = core.track.jitter_milliseconds(configuration.codec.clock());
        side.buffer_milliseconds = (fifo.buffered_samples() as f64 * 1000.0 / RATE as f64).round() as u32;
        side.slips = slips_before + writer.slips + fifo.underruns + fifo.overruns;
        side.concealed = core.concealed();
        side.live = live;
        side.peak = peak.clone();
    }
    net_stop.store(true, Ordering::Relaxed);
    wbs_mxl::unregister_flow(&flow.flow_id);
    flow.close();
    let mut side = stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    side.running = false;
    side.live = false;
}

/// Gives the level of a peak in decibels full scale (−120 for silence). Why: the face's bars read decibels full scale.
fn dbfs(peak: f32) -> f64 {
    if peak > 1e-6 { (20.0 * (peak as f64).log10() * 10.0).round() / 10.0 } else { -120.0 }
}

/// Gives a side's counts as JSON (JavaScript Object Notation). Why: GET /api/codec.
pub(crate) fn stats_json(stats: &Stats) -> Value {
    json!({
        "running": stats.running, "live": stats.live, "error": stats.error, "packets": stats.packets,
        "kbps_now": (stats.kbps * 10.0).round() / 10.0, "lost": stats.lost, "late": stats.late,
        "loss": (stats.loss * 10000.0).round() / 10000.0, "net_jitter_ms": (stats.jitter_milliseconds * 10.0).round() / 10.0,
        "buffer_ms": stats.buffer_milliseconds, "slips": stats.slips, "concealed": stats.concealed,
        "dbfs": stats.peak.iter().map(|peak| dbfs(*peak)).collect::<Vec<_>>(),
        "dialnorm_now": (stats.dialnorm > 0).then_some(stats.dialnorm),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A decoder program that ended starts again, and not before its time. It needs GStreamer on this computer.
    #[test]
    fn a_decoder_that_ended_starts_again() {
        if !wbs_common::which("gst-launch-1.0") {
            return;
        }
        let mut core = ReceiveCore::new(Codec::Mp3, Transport::Http, "TEST").unwrap();
        let ReceiveDecoder::Gstreamer(child) = &mut core.decoder else { panic!("an HTTP link decodes with GStreamer") };
        // the end of its input ends the program
        child.stdin.take();
        let until = Instant::now() + Duration::from_secs(20);
        while core.gstreamer_error().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!core.gstreamer_error().is_empty(), "the program ended");
        let started = core.started;
        assert!(!core.start_again(started + AGAIN / 2) && !core.gstreamer_error().is_empty());
        assert!(core.start_again(started + AGAIN));
        assert!(core.gstreamer_error().is_empty() && core.push(b"more", Instant::now()).is_ok());
        assert!(!core.start_again(started + AGAIN * 3), "it runs");
    }

    #[test]
    fn names_round_trip() {
        for codec in [Codec::Opus, Codec::Mp3, Codec::Aac, Codec::Ac3] {
            assert_eq!(Codec::parse(codec.name()), Some(codec));
        }
        assert_eq!(Transport::parse("http"), Some(Transport::Http));
        assert_eq!(Codec::parse("flac"), None);
        assert_eq!(receive_flow(3), "wbs-codec-rx-3");
        assert_eq!(LinkConfiguration::default_for(1).receive.port, 5200);
        assert_eq!(LinkConfiguration::default_for(10).transmit.port, 5218);
        assert_eq!(planar(&[1.0, 2.0, 3.0, 4.0]), vec![vec![1.0, 3.0], vec![2.0, 4.0]]);
    }
}
