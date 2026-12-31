// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! Opus in the Tap itself (libopus): the sender makes RTP (Real-time Transport Protocol) packets (RFC 7587) of 20 milliseconds stereo frames; the receiver
//! decodes them and fills a lost frame from the next packet's FEC (Forward Error Correction) and libopus's PLC (Packet Loss Concealment).
//!
//! Why a separate file: Opus needs no GStreamer, so an Opus link runs on every Tap; MP3 and AAC (Advanced Audio Coding) go through gst.rs.
//! The decode is the design of WEB RTC (Real-Time Communication)'s (WebRTC.WBSps.ca ingest.rs); a module repository does not import another.

use crate::rtp;
use opus_codec::{Application, Bitrate, Channels, Decoder, Encoder, SampleRate};

/// One Opus frame: 20 milliseconds at 48 kilohertz. Why: the frame of RFC 7587 senders and the step of the concealment.
pub(crate) const FRAME: usize = 960;
/// The RTP payload type of Opus. Why: a dynamic type; 96 is the one that the receivers expect by default.
pub(crate) const PAYLOAD_TYPE: u8 = 96;

/// The native Opus sender of a link: stereo PCM (Pulse-Code Modulation) in, RTP packets out.
///
/// Why: link.rs feeds it the flow's samples each 5 milliseconds and sends what it gives.
pub(crate) struct OpusTransmitter {
    encoder: Encoder,
    accumulated: Vec<f32>,
    sequence: u16,
    timestamp: u32,
    ssrc: u32,
    buffer: Vec<u8>,
}

impl OpusTransmitter {
    /// Makes the encoder at `kbps`, with in-band FEC for 5 % loss.
    ///
    /// Why: a public network loses packets; FEC lets the far end rebuild one lost frame from the next packet.
    pub(crate) fn new(kbps: u32, ssrc: u32) -> Result<Self, String> {
        let mut encoder = Encoder::new(SampleRate::Hz48000, Channels::Stereo, Application::Audio).map_err(|error| format!("the Opus encoder: {error}"))?;
        encoder.set_bitrate(Bitrate::Custom(kbps as i32 * 1000)).map_err(|error| error.to_string())?;
        encoder.set_inband_fec(true).map_err(|error| error.to_string())?;
        encoder.set_packet_loss_perc(5).map_err(|error| error.to_string())?;
        Ok(OpusTransmitter { encoder, accumulated: Vec::new(), sequence: ssrc as u16, timestamp: ssrc.rotate_left(16), ssrc, buffer: vec![0u8; 4000] })
    }

    /// Takes interleaved stereo samples and gives the RTP packets of the whole frames. Why: see the type.
    pub(crate) fn push(&mut self, interleaved: &[f32]) -> Vec<Vec<u8>> {
        self.accumulated.extend(interleaved);
        let mut out = Vec::new();
        while self.accumulated.len() >= FRAME * 2 {
            let byte_count = self.encoder.encode_float(&self.accumulated[..FRAME * 2], &mut self.buffer).unwrap_or(0);
            self.accumulated.drain(..FRAME * 2);
            if byte_count > 0 {
                out.push(rtp::packet(PAYLOAD_TYPE, false, self.sequence, self.timestamp, self.ssrc, &self.buffer[..byte_count]));
            }
            self.sequence = self.sequence.wrapping_add(1);
            self.timestamp = self.timestamp.wrapping_add(FRAME as u32);
        }
        out
    }
}

/// A packet that is this much earlier than expected (samples: one second) is of a new stream, not a late one.
///
/// Why: a codec that starts again takes a new, random clock. Its packets were dropped as late ones until the new clock
/// reached the old one, up to 12 hours.
const NEW_STREAM: i32 = 48_000;

/// The native Opus receiver of a link: RTP payloads in time order in, stereo PCM out, gaps concealed.
///
/// Why: a gap in the RTP time is a lost packet. libopus fills it from the next packet's FEC (the last 20 milliseconds) and its
/// PLC (more), so the flow has no hole.
pub(crate) struct OpusReceiver {
    decoder: Decoder,
    next: Option<u32>,
    out: Vec<f32>,
    /// The samples (each channel) that were concealed.
    pub(crate) concealed: u64,
}

impl OpusReceiver {
    /// Makes the decoder (48 kilohertz stereo). Why: each receiving Opus link has one.
    pub(crate) fn new() -> Result<Self, String> {
        let decoder = Decoder::new(SampleRate::Hz48000, Channels::Stereo).map_err(|error| format!("the Opus decoder: {error}"))?;
        Ok(OpusReceiver { decoder, next: None, out: vec![0.0; 5760 * 2], concealed: 0 })
    }

    /// Decodes the payload at RTP time `timestamp`, after the concealment of a gap before it (up to 1 s). Gives
    /// interleaved stereo. A packet before the time expected gives nothing, unless it is of a new stream (`NEW_STREAM`).
    ///
    /// Why: link.rs gives each packet that the tracker passes (rtp.rs, no repeats for Opus).
    pub(crate) fn packet(&mut self, timestamp: u32, data: &[u8]) -> Vec<f32> {
        let mut pcm = Vec::new();
        if let Some(expected) = self.next {
            let mut gap = timestamp.wrapping_sub(expected) as i32;
            if gap < -NEW_STREAM {
                // The far codec started again: its clock is another one. Nothing was lost.
                gap = 0;
            }
            if gap < 0 {
                return pcm;
            }
            // PLC and FEC work in steps of 2.5 milliseconds (120 samples).
            let mut left = (gap.min(48_000) as usize) / 120 * 120;
            while left > 0 {
                let sample_count = left.min(FRAME);
                // The last step takes the FEC of this packet: the data of the frame just before it.
                let (source, fec) = if left <= FRAME { (data, true) } else { (&[][..], false) };
                let got = self.decoder.decode_float(source, &mut self.out[..sample_count * 2], fec).unwrap_or(0);
                pcm.extend_from_slice(&self.out[..got * 2]);
                self.concealed += sample_count as u64;
                left -= sample_count;
            }
        }
        if let Ok(sample_count) = self.decoder.decode_float(data, &mut self.out, false) {
            pcm.extend_from_slice(&self.out[..sample_count * 2]);
            self.next = Some(timestamp.wrapping_add(sample_count as u32));
        }
        pcm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives `frame_count` frames of a 1 kilohertz tone, interleaved stereo. Why: the tests need real audio.
    fn tone(frame_count: usize) -> Vec<f32> {
        (0..frame_count * FRAME).flat_map(|sample_index| {
            let sample = (0.3 * (2.0 * std::f64::consts::PI * 1000.0 * sample_index as f64 / 48_000.0).sin()) as f32;
            [sample, sample]
        }).collect()
    }

    #[test]
    fn frames_round_trip_and_a_lost_one_is_concealed() {
        let mut transmitter = OpusTransmitter::new(128, 0x1234_5678).unwrap();
        let mut packets = Vec::new();
        for chunk in tone(6).chunks(480) {
            packets.extend(transmitter.push(chunk));
        }
        assert_eq!(packets.len(), 6, "one packet per 20 ms");
        let headers: Vec<_> = packets.iter().map(|packet| rtp::parse(packet).unwrap()).collect();
        assert!(headers.windows(2).all(|pair| pair[1].sequence == pair[0].sequence.wrapping_add(1) && pair[1].timestamp == pair[0].timestamp.wrapping_add(FRAME as u32)));
        let mut receiver = OpusReceiver::new().unwrap();
        let mut decoded_samples = 0;
        for (packet_index, header) in headers.iter().enumerate() {
            if packet_index == 3 {
                continue; // lost
            }
            decoded_samples += receiver.packet(header.timestamp, header.payload).len() / 2;
        }
        assert_eq!(decoded_samples, 6 * FRAME, "frame 3 was filled");
        assert_eq!(receiver.concealed, FRAME as u64);
        assert!(receiver.packet(headers[1].timestamp, headers[1].payload).is_empty(), "a late packet gives nothing");
        // The far codec starts again, with a clock far behind the old one.
        let again = headers[0].timestamp.wrapping_sub(1 << 30);
        assert_eq!(receiver.packet(again, headers[0].payload).len() / 2, FRAME);
        assert_eq!(receiver.packet(again.wrapping_add(FRAME as u32), headers[1].payload).len() / 2, FRAME);
        assert_eq!(receiver.concealed, FRAME as u64, "nothing was lost");
    }
}
