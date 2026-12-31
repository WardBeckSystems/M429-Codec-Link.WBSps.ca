// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The loopback tests of XTM.WBSps.ca#123's "done when": a sweep sent and received on this machine over real UDP (User Datagram Protocol)
//! (and HTTP (HyperText Transfer Protocol)), in real time, for each codec at 128 kilobits per second: the end-to-end delay is under 250 milliseconds, and 2 % packet loss
//! gives no stall (the jitter buffer never runs empty).
//!
//! Why here: the cores (link.rs `TransmitCore`, `ReceiveCore`) and the jitter buffer are the code that the Tap runs; only the
//! MXL (Media eXchange Layer) flow at each end is left out. The loss is made in the test (each lost packet is not sent), as a network
//! emulator would, so it needs no root. MP3 and AAC (Advanced Audio Coding) need GStreamer; without it their tests say so and pass.

use crate::fifo::Fifo;
use crate::link::{planar, Codec, ReceiveCore, Transport, TransmitCore};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

const RATE: f64 = 48_000.0;
/// One 5 milliseconds tick, as the Tap's threads run.
const STEP: usize = 240;
/// The run: 8 s; the burst at 1.5 s; the loss from 3 s.
const RUN_SECONDS: f64 = 8.0;
const BURST_SECONDS: f64 = 1.5;
const LOSS_FROM_SECONDSECONDS: f64 = 3.0;

/// Gives the test signal at sample `sample_index`: a log sweep 100 hertz → 10 kilohertz at −12 decibels full scale, and a 20 milliseconds 1 kilohertz burst at
/// −1 decibels full scale at BURST_SECONDS. Why: the sweep is the audit's signal; the burst marks the time for the delay.
fn signal(sample_index: usize) -> f32 {
    let time = sample_index as f64 / RATE;
    let (start_frequency, end_frequency) = (100.0f64, 10_000.0f64);
    let sweep_rate = (end_frequency / start_frequency).ln() / RUN_SECONDS;
    let sweep = 0.25 * (2.0 * std::f64::consts::PI * start_frequency * ((sweep_rate * time).exp() - 1.0) / sweep_rate).sin();
    let burst = if (BURST_SECONDS..BURST_SECONDS + 0.02).contains(&time) { 0.9 * (2.0 * std::f64::consts::PI * 1000.0 * time).sin() } else { 0.0 };
    (if burst != 0.0 { burst } else { sweep }) as f32
}

/// A small fixed random sequence: true for about the percentage in its second field of calls. Why: the same packets are lost each run.
struct Loss(u64, f64);
impl Loss {
    fn lose(&mut self) -> bool {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64 / (1u64 << 31) as f64) < self.1 / 100.0
    }
}

/// What a run measured. Why: the tests check it against the issue's numbers.
struct Result {
    delay_milliseconds: f64,
    underruns: u64,
    lost: u64,
    sent: u64,
    tail_rms: f64,
}

/// Runs `codec` over RTP (Real-time Transport Protocol) on this machine in real time: transmit core → UDP (2 % lost from LOSS_FROM_SECONDS) → receive core →
/// jitter buffer (60 milliseconds, the default) → output, all on the 5 milliseconds tick.
fn rtp_run(codec: Codec) -> Result {
    let mut transmit_core = TransmitCore::new(codec, Transport::Rtp, 128, crate::link::DIALNORM_DEFAULT, 0x5eed, "test TX").unwrap();
    let mut receive_core = ReceiveCore::new(codec, Transport::Rtp, "test RX").unwrap();
    let receiver_socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    receiver_socket.set_nonblocking(true).unwrap();
    let send = UdpSocket::bind("127.0.0.1:0").unwrap();
    let to = receiver_socket.local_addr().unwrap();
    let mut fifo = Fifo::with_frame(2, 48_000, 60, codec.frame());
    let mut loss = Loss(7, 2.0);
    let (mut out, mut sent, mut dropped) = (Vec::<f32>::new(), 0u64, 0u64);
    let ticks = (RUN_SECONDS * RATE) as usize / STEP;
    let start = Instant::now();
    let mut buffer = vec![0u8; 65536];
    for tick in 0..ticks {
        let due = start + Duration::from_micros((tick * STEP) as u64 * 1_000_000 / 48_000);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let interleaved: Vec<f32> = (tick * STEP..(tick + 1) * STEP).flat_map(|sample_index| [signal(sample_index), signal(sample_index)]).collect();
        transmit_core.push(&interleaved).unwrap();
        let lossy = tick * STEP >= (LOSS_FROM_SECONDSECONDS * RATE) as usize;
        for packet in transmit_core.pull() {
            if lossy && loss.lose() {
                dropped += 1;
                continue;
            }
            send.send_to(&packet, to).unwrap();
            sent += 1;
        }
        while let Ok((byte_count, _)) = receiver_socket.recv_from(&mut buffer) {
            receive_core.push(&buffer[..byte_count], Instant::now()).unwrap();
        }
        let pcm = receive_core.pull();
        if !pcm.is_empty() {
            fifo.push(&planar(&pcm));
        }
        out.extend(&fifo.take(STEP)[0].iter().map(|sample| *sample as f32).collect::<Vec<_>>());
    }
    let onset = out.iter().position(|sample| sample.abs() > 0.6).expect("the burst came through");
    let tail = &out[out.len() - 2 * 48_000..];
    Result {
        delay_milliseconds: (onset as f64 - BURST_SECONDS * RATE) * 1000.0 / RATE,
        underruns: fifo.underruns,
        lost: dropped,
        sent,
        tail_rms: (tail.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt(),
    }
}

/// Tells if GStreamer has what MP3 and AAC links need. Why: without it those tests say so and pass.
fn gstreamer_available() -> bool {
    let missing = crate::gstreamer::missing();
    if !missing.is_empty() {
        eprintln!("GStreamer lacks {missing:?}: the MP3 / AAC loopback is not run");
    }
    missing.is_empty()
}

/// Checks one codec's run against the issue's numbers. Why: the four codec tests check the same.
fn check(codec: Codec) {
    let result = rtp_run(codec);
    eprintln!(
        "{}: delay {:.0} ms, {} of {} packets lost after {LOSS_FROM_SECONDSECONDS} s, underruns {}, tail RMS {:.3}",
        codec.name(), result.delay_milliseconds, result.lost, result.sent + result.lost, result.underruns, result.tail_rms
    );
    assert!(result.delay_milliseconds > 0.0 && result.delay_milliseconds < 250.0, "{}: end-to-end {:.0} ms (< 250)", codec.name(), result.delay_milliseconds);
    // at least two: AC-3 sends one 32 milliseconds frame a packet, about 62 packets in the lossy 2 s, so 2 % is 1 or 2
    assert!(result.lost >= 2, "the loss was made ({} packets)", result.lost);
    assert_eq!(result.underruns, 0, "{}: no stall at 2 % loss", codec.name());
    assert!(result.tail_rms > 0.1, "{}: the sweep still plays at the end ({:.3})", codec.name(), result.tail_rms);
}

#[test]
fn opus_rtp_loopback_under_250_milliseconds_and_no_stall_at_2_percent_loss() {
    check(Codec::Opus);
}

#[test]
fn mp3_rtp_loopback_under_250_milliseconds_and_no_stall_at_2_percent_loss() {
    if gstreamer_available() {
        check(Codec::Mp3);
    }
}

#[test]
fn aac_rtp_loopback_under_250_milliseconds_and_no_stall_at_2_percent_loss() {
    if gstreamer_available() {
        check(Codec::Aac);
    }
}

#[test]
fn ac3_rtp_loopback_under_250_milliseconds_and_no_stall_at_2_percent_loss() {
    if gstreamer_available() {
        check(Codec::Ac3);
    }
}

#[test]
fn an_http_stream_plays() {
    if !gstreamer_available() {
        return;
    }
    use std::io::Write;
    use std::sync::atomic::AtomicBool;
    use std::sync::{mpsc, Arc, Mutex};
    // A stream server on this machine: the MP3 that the HTTP send core makes, live, after a 200.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/live.mp3", listener.local_addr().unwrap().port());
    let serve = std::thread::spawn(move || {
        let (mut connection, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = std::io::Read::read(&mut connection, &mut request);
        connection.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n").unwrap();
        let mut transmit_core = TransmitCore::new(Codec::Mp3, Transport::Http, 128, crate::link::DIALNORM_DEFAULT, 1, "test HTTP TX").unwrap();
        let start = Instant::now();
        for tick in 0..(4 * 200) {
            let due = start + Duration::from_millis(5 * tick as u64);
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
            let interleaved: Vec<f32> = (tick * STEP..(tick + 1) * STEP).flat_map(|sample_index| [signal(sample_index), signal(sample_index)]).collect();
            transmit_core.push(&interleaved).unwrap();
            for chunk in transmit_core.pull() {
                if connection.write_all(&chunk).is_err() {
                    return;
                }
            }
        }
    });
    let (output_sender, output_receiver) = mpsc::sync_channel(crate::net::MOST_WAITING);
    let stop = Arc::new(AtomicBool::new(false));
    crate::net::http_source(url, output_sender, stop.clone(), Arc::new(Mutex::new(String::new())));
    let mut receive_core = ReceiveCore::new(Codec::Mp3, Transport::Http, "test HTTP RX").unwrap();
    let mut got = Vec::new();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) && got.len() < 2 * 48_000 * 2 {
        if let Ok((chunk, at)) = output_receiver.recv_timeout(Duration::from_millis(5)) {
            receive_core.push(&chunk, at).unwrap();
        }
        got.extend(receive_core.pull());
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = serve.join();
    let rms = (got.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>() / got.len().max(1) as f64).sqrt();
    eprintln!("http: {} s decoded, RMS {rms:.3}", got.len() / 2 / 48_000);
    assert!(got.len() >= 2 * 48_000 * 2, "2 s of audio from the HTTP stream");
    assert!(rms > 0.1, "the sweep came through ({rms:.3})");
}

