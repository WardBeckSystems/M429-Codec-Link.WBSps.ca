// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! RTP (Real-time Transport Protocol) for the codec links: the header (RFC 3550), the RFC 4571 framing to and from the GStreamer child, and the
//! receive tracker (loss, jitter, bit rate, and the repeat of a lost packet).
//!
//! Why a separate file: the packets are one job, which the unit tests check without a network or GStreamer. Users:
//! opus.rs (the native Opus packets), gst.rs (the framing), link.rs (the tracker).

use std::time::Instant;

/// One RTP packet, parsed. Why: the tracker reads its sequence number, time and payload.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rtp<'a> {
    pub payload_type: u8,
    pub sequence: u16,
    pub timestamp: u32,
    pub ssrc: u32,
    pub marker: bool,
    pub payload: &'a [u8],
}

/// Gives the packet `bytes` parsed, or None when it is not RTP version 2 or is cut short.
///
/// Why: a codec link takes anything on its port; what is not RTP is counted as an error, not decoded.
pub(crate) fn parse(bytes: &[u8]) -> Option<Rtp<'_>> {
    if bytes.len() < 12 || bytes[0] >> 6 != 2 {
        return None;
    }
    let cc = (bytes[0] & 0x0f) as usize;
    let mut off = 12 + 4 * cc;
    if bytes[0] & 0x10 != 0 {
        // The header extension: 4 bytes, then its length in 32-bit words.
        let extension_words = *bytes.get(off + 2)? as usize * 256 + *bytes.get(off + 3)? as usize;
        off += 4 + 4 * extension_words;
    }
    let mut end = bytes.len();
    if bytes[0] & 0x20 != 0 {
        end = end.checked_sub(*bytes.last()? as usize)?;
    }
    (off <= end).then(|| Rtp {
        payload_type: bytes[1] & 0x7f,
        marker: bytes[1] & 0x80 != 0,
        sequence: u16::from_be_bytes([bytes[2], bytes[3]]),
        timestamp: u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        ssrc: u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        payload: &bytes[off..end],
    })
}

/// Gives an RTP packet: version 2, no padding, no extension, no CSRC. Why: the native Opus sender makes its packets.
pub(crate) fn packet(payload_type: u8, marker: bool, sequence: u16, timestamp: u32, ssrc: u32, payload: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(12 + payload.len());
    packet.push(0x80);
    packet.push((payload_type & 0x7f) | if marker { 0x80 } else { 0 });
    packet.extend(sequence.to_be_bytes());
    packet.extend(timestamp.to_be_bytes());
    packet.extend(ssrc.to_be_bytes());
    packet.extend(payload);
    packet
}

/// Gives `packet` framed as RFC 4571: a 2-byte length, then the packet. Why: the GStreamer child reads a stream of
/// packets on its stdin (rtpstreamdepay).
pub(crate) fn frame(packet: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(2 + packet.len());
    framed.extend((packet.len().min(65535) as u16).to_be_bytes());
    framed.extend(&packet[..packet.len().min(65535)]);
    framed
}

/// Cuts an RFC 4571 stream into packets, across reads of any size. Why: the GStreamer child writes its packets on
/// its stdout as one stream (rtpstreampay); a read can end inside a packet.
#[derive(Default)]
pub(crate) struct Deframer {
    buffer: Vec<u8>,
}

impl Deframer {
    /// Adds the bytes of one read and gives the whole packets in them. Why: the reader thread calls it per read.
    pub(crate) fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buffer.extend(data);
        let mut out = Vec::new();
        let mut at = 0;
        while self.buffer.len() >= at + 2 {
            let length = u16::from_be_bytes([self.buffer[at], self.buffer[at + 1]]) as usize;
            if self.buffer.len() < at + 2 + length {
                break;
            }
            out.push(self.buffer[at + 2..at + 2 + length].to_vec());
            at += 2 + length;
        }
        self.buffer.drain(..at);
        out
    }
}

/// The most lost packets that the tracker fills with repeats. Why: a longer gap is an outage, not a loss; the
/// jitter buffer then goes empty and starts again, which the face shows as a slip.
pub(crate) const MAXIMUM_REPEAT: u16 = 8;

/// The receive side of an RTP link: the counts for the face, and the repeats of lost packets.
///
/// Why: MP3 and AAC (Advanced Audio Coding) decoders have no loss concealment of their own on a stream; a lost packet would shorten the
/// audio and drain the jitter buffer. The tracker sends the last packet again in its place (with the lost sequence
/// number and time), so the decoder's output keeps its length. Opus does not use the repeat: libopus has FEC (Forward Error Correction) and
/// PLC (Packet Loss Concealment, opus.rs).
#[derive(Default)]
pub(crate) struct Track {
    /// The next sequence number expected.
    next: Option<u16>,
    last_timestamp: u32,
    /// The RTP time between the last two packets (the frame length), for the time of a repeat.
    step: u32,
    last_payload: Vec<u8>,
    last_payload_type: u8,
    ssrc: u32,
    pub received: u64,
    pub lost: u64,
    pub late: u64,
    pub bytes: u64,
    /// RFC 3550 interarrival jitter, in RTP time units (× 16 kept as the RFC does).
    jitter16: f64,
    transit: Option<f64>,
}

/// What the tracker made of one packet. Why: the caller decodes these in order.
pub(crate) enum Got<'a> {
    /// The packet, and before it the repeats that fill a gap (each a whole RTP packet).
    Packet { repeats: Vec<Vec<u8>>, rtp: Rtp<'a> },
    /// A packet older than the one expected, or a repeat: dropped.
    Late,
    /// Not RTP.
    Bad,
}

impl Track {
    /// Counts the packet `bytes` that arrived at `now` (clock in RTP time units: `clock` hertz) and gives what to decode.
    ///
    /// Why: link.rs calls it for each packet of a receiving RTP link.
    pub(crate) fn packet<'a>(&mut self, bytes: &'a [u8], now: Instant, epoch: Instant, clock: u32, repeat: bool) -> Got<'a> {
        let Some(header) = parse(bytes) else { return Got::Bad };
        let mut repeats = Vec::new();
        if let Some(expected) = self.next {
            if header.ssrc != self.ssrc {
                // A new sender (a restart): start again, no loss counted.
                self.step = 0;
            } else {
                let gap = header.sequence.wrapping_sub(expected);
                if gap >= 0x8000 {
                    self.late += 1;
                    return Got::Late;
                }
                self.lost += gap as u64;
                if repeat && gap > 0 && gap <= MAXIMUM_REPEAT && !self.last_payload.is_empty() {
                    let step = if self.step > 0 { self.step } else { header.timestamp.wrapping_sub(self.last_timestamp) / (gap as u32 + 1) };
                    for missing_index in 0..gap {
                        let timestamp = self.last_timestamp.wrapping_add(step.wrapping_mul(missing_index as u32 + 1));
                        repeats.push(packet(self.last_payload_type, false, expected.wrapping_add(missing_index), timestamp, self.ssrc, &self.last_payload));
                    }
                }
                let time_step = header.timestamp.wrapping_sub(self.last_timestamp);
                if gap == 0 && time_step > 0 && time_step < clock {
                    self.step = time_step;
                }
            }
        }
        // RFC 3550 A.8: the interarrival jitter.
        let arrival = now.duration_since(epoch).as_secs_f64() * clock as f64;
        let transit = arrival - header.timestamp as f64;
        if let Some(previous) = self.transit {
            let deviation = (transit - previous).abs();
            if deviation < clock as f64 {
                self.jitter16 += deviation - self.jitter16 / 16.0;
            }
        }
        self.transit = Some(transit);
        self.next = Some(header.sequence.wrapping_add(1));
        self.last_timestamp = header.timestamp;
        self.ssrc = header.ssrc;
        self.last_payload_type = header.payload_type;
        self.last_payload.clear();
        self.last_payload.extend_from_slice(header.payload);
        self.received += 1;
        self.bytes += bytes.len() as u64;
        Got::Packet { repeats, rtp: header }
    }

    /// Gives the interarrival jitter in milliseconds. Why: the face shows it on the pointer.
    pub(crate) fn jitter_milliseconds(&self, clock: u32) -> f64 {
        self.jitter16 / 16.0 * 1000.0 / clock.max(1) as f64
    }

    /// Gives the share of packets lost, 0 … 1. Why: the face shows LOSS.
    pub(crate) fn loss(&self) -> f64 {
        let all = self.received + self.lost;
        if all == 0 { 0.0 } else { self.lost as f64 / all as f64 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_round_trips() {
        let packet = packet(96, true, 65535, 0xdead_beef, 7, b"abc");
        let header = parse(&packet).unwrap();
        assert_eq!((header.payload_type, header.marker, header.sequence, header.timestamp, header.ssrc, header.payload), (96, true, 65535, 0xdead_beef, 7, &b"abc"[..]));
        assert!(parse(&packet[..11]).is_none(), "too short");
        assert!(parse(&[0u8; 12]).is_none(), "version 0");
    }

    #[test]
    fn padding_and_extension_are_skipped() {
        let mut packet = packet(14, false, 1, 2, 3, b"");
        packet[0] |= 0x10 | 0x20;
        packet.extend([0xbe, 0xde, 0, 1, 9, 9, 9, 9]); // a one-word extension
        packet.extend(b"mp3");
        packet.extend([0, 0, 3]); // 3 bytes of padding
        assert_eq!(parse(&packet).unwrap().payload, b"mp3");
    }

    #[test]
    fn the_stream_framing_survives_any_cut() {
        let first = packet(14, false, 1, 0, 1, &[1; 300]);
        let second = packet(14, false, 2, 0, 1, &[2; 5]);
        let stream: Vec<u8> = [frame(&first), frame(&second)].concat();
        for cut in 0..stream.len() {
            let mut deframer = Deframer::default();
            let mut got = deframer.push(&stream[..cut]);
            got.extend(deframer.push(&stream[cut..]));
            assert_eq!(got, vec![first.clone(), second.clone()], "cut at {cut}");
        }
    }

    /// Feeds packets of sequence numbers `sequences` (frame 1152 at 90 kilohertz → 2160 time units) and gives the tracker and
    /// the sequence numbers that it gave to decode, repeats included.
    fn run(sequences: &[u16], repeat: bool) -> (Track, Vec<(u16, u32)>) {
        let mut tracker = Track::default();
        let epoch = Instant::now();
        let mut out = Vec::new();
        for &sequence_number in sequences {
            let packet_bytes = packet(14, false, sequence_number, sequence_number as u32 * 2160, 9, &[sequence_number as u8]);
            if let Got::Packet { repeats, rtp } = tracker.packet(&packet_bytes, epoch, epoch, 90_000, repeat) {
                for repeat in &repeats {
                    let header = parse(repeat).unwrap();
                    out.push((header.sequence, header.timestamp));
                }
                out.push((rtp.sequence, rtp.timestamp));
            }
        }
        (tracker, out)
    }

    #[test]
    fn a_lost_packet_is_counted_and_repeated_with_its_own_number_and_time() {
        let (tracker, out) = run(&[1, 2, 3, 5, 6], true);
        assert_eq!((tracker.received, tracker.lost), (5, 1));
        assert_eq!(out.iter().map(|entry| entry.0).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5, 6], "4 filled");
        assert_eq!(out[3].1, 4 * 2160, "the repeat has the lost packet's time");
        assert!((tracker.loss() - 1.0 / 6.0).abs() < 1e-9);
    }

    #[test]
    fn opus_counts_the_loss_but_gets_no_repeat() {
        let (tracker, out) = run(&[1, 2, 4], false);
        assert_eq!(tracker.lost, 1);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn a_late_packet_is_dropped_and_the_numbers_wrap() {
        let (tracker, out) = run(&[65534, 65535, 0, 65535, 1], true);
        assert_eq!((tracker.late, tracker.lost), (1, 0));
        assert_eq!(out.iter().map(|entry| entry.0).collect::<Vec<_>>(), vec![65534, 65535, 0, 1]);
    }

    #[test]
    fn a_long_outage_is_not_filled() {
        let (tracker, out) = run(&[1, 2, 30], true);
        assert_eq!(tracker.lost, 27);
        assert_eq!(out.len(), 3, "more than MAX_REPEAT lost: no repeats");
    }
}
