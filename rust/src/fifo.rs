// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The jitter buffer of a receiving link: the decoded audio goes in when it arrives; the paced writer (link.rs)
//! takes the samples out on the clock.
//!
//! Why a separate file: to absorb the network's jitter is one job, apart from the decode and the flow (link.rs).
//! The design of WEB RTC (Real-Time Communication)'s buffer (WebRTC.WBSps.ca fifo.rs), with the jitter set for each link: a public network
//! needs more than a LAN (Local Area Network). A module repository does not import another, so it is a copy.

use std::collections::VecDeque;

/// The buffer above its target that is kept before the oldest samples go: 100 milliseconds.
///
/// Why: a peer whose clock is faster than the Tap's fills the buffer slowly. Without a limit, the delay grows.
pub(crate) const HEADROOM_SECONDS: f64 = 0.100;

/// The samples of one receiving link between the network and the ring, with its underruns and overruns.
///
/// Why: the paced writer writes `rate` samples each second on the TAI (International Atomic Time) clock, whatever the network does.
pub(crate) struct Fifo {
    channels: Vec<VecDeque<f64>>,
    rate: u32,
    /// The largest frame seen, in samples.
    frame: usize,
    /// True after the buffer filled to its target; false again when it goes empty.
    primed: bool,
    /// The jitter that the buffer absorbs above one frame, in samples (the link's JITTER setting).
    jitter: usize,
    /// True when the frame is the codec's, given at the start (`with_frame`); it does not grow with a burst.
    fixed: bool,
    pub(crate) underruns: u64,
    pub(crate) overruns: u64,
}

impl Fifo {
    /// Makes an empty buffer of `channel_count` channels at `rate` hertz that absorbs `jitter_milliseconds` above one frame.
    /// Why: each receiving link has one; its JITTER setting is the trade of delay against dropouts.
    pub(crate) fn new(channel_count: usize, rate: u32, jitter_milliseconds: u32) -> Self {
        let jitter = (rate as u64 * jitter_milliseconds as u64 / 1000) as usize;
        Fifo { channels: vec![VecDeque::new(); channel_count], rate, frame: 0, primed: false, jitter, fixed: false, underruns: 0, overruns: 0 }
    }

    /// Makes the buffer with the codec's frame (Opus 960, AAC (Advanced Audio Coding) 1024, MP3 1152 samples) fixed.
    ///
    /// Why: a decoder that starts with a burst (the MP3 parser gives its first three frames at once) must not raise
    /// the target, and with it the delay, for the whole life of the link.
    pub(crate) fn with_frame(channel_count: usize, rate: u32, jitter_milliseconds: u32, frame: usize) -> Self {
        Fifo { frame, fixed: true, ..Fifo::new(channel_count, rate, jitter_milliseconds) }
    }

    /// Gives the level the buffer fills to before it gives audio. Why: `take` waits for it after an empty buffer.
    pub(crate) fn target(&self) -> usize {
        self.frame + self.jitter
    }

    /// Gives the samples in the buffer (each channel). Why: GET /api/codec gives `.buffer_ms`.
    pub(crate) fn buffered_samples(&self) -> usize {
        self.channels.first().map_or(0, VecDeque::len)
    }

    /// Puts one decoded frame into the buffer. Above the target plus HEADROOM_SECONDS, the oldest samples go down to the
    /// target (one overrun). Why: the link calls this for each decoded block; it never writes the ring itself.
    pub(crate) fn push(&mut self, frame: &[Vec<f64>]) {
        let frame_samples = frame.iter().map(Vec::len).min().unwrap_or(0);
        if frame.len() != self.channels.len() || frame_samples == 0 {
            return;
        }
        if !self.fixed {
            self.frame = self.frame.max(frame_samples).min(self.rate as usize / 10);
        }
        for (queue, channel_samples) in self.channels.iter_mut().zip(frame) {
            queue.extend(&channel_samples[..frame_samples]);
        }
        if self.buffered_samples() > self.target() + (self.rate as f64 * HEADROOM_SECONDS) as usize {
            let drop = self.buffered_samples() - self.target();
            for queue in &mut self.channels {
                queue.drain(..drop);
            }
            self.overruns += 1;
        }
    }

    /// Takes `sample_count` samples of each channel. Before the buffer has filled to its target, and when it goes empty, the
    /// missing samples are silence; going empty while primed is one underrun.
    ///
    /// Why: the ring must move by exactly `sample_count` samples on the clock.
    pub(crate) fn take(&mut self, sample_count: usize) -> Vec<Vec<f64>> {
        if !self.primed && self.buffered_samples() >= self.target() {
            // Start at the target, not above it: a block that arrived over the target would stay as delay for the
            // life of the link.
            let extra = self.buffered_samples() - self.target();
            for queue in &mut self.channels {
                queue.drain(..extra);
            }
            self.primed = true;
        }
        let have = if self.primed { self.buffered_samples().min(sample_count) } else { 0 };
        if self.primed && have < sample_count {
            self.underruns += 1;
            self.primed = false;
        }
        self.channels
            .iter_mut()
            .map(|queue| {
                let mut samples: Vec<f64> = queue.drain(..have).collect();
                samples.resize(sample_count, 0.0);
                samples
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jittered_frames_pass_without_a_slip() {
        let mut fifo = Fifo::new(2, 48_000, 30);
        // 20 milliseconds frames that arrive up to 10 milliseconds early or late; the writer takes 5 milliseconds each 5 milliseconds.
        let frame = vec![vec![0.5; 960]; 2];
        let mut arrive: Vec<f64> = (0..200).map(|frame_index| (frame_index as f64 * 20.0 + [10.0, -8.0, 0.0][frame_index % 3]).max(0.0)).collect();
        arrive.sort_by(f64::total_cmp);
        let (mut next, mut started) = (0usize, false);
        for time_milliseconds in (0..4000).step_by(5) {
            while next < arrive.len() && arrive[next] <= time_milliseconds as f64 {
                fifo.push(&frame);
                next += 1;
            }
            let out = fifo.take(240);
            started |= out[0][0] != 0.0;
        }
        assert!(started);
        assert_eq!((fifo.underruns, fifo.overruns), (0, 0));
    }

    #[test]
    fn a_fixed_frame_does_not_grow_with_a_burst() {
        let mut fifo = Fifo::with_frame(1, 48_000, 80, 1152);
        fifo.push(&[vec![0.1; 3456]]);
        assert_eq!(fifo.target(), 1152 + 3840);
    }

    #[test]
    fn empty_and_full_each_count_one() {
        let mut fifo = Fifo::new(1, 48_000, 30);
        fifo.push(&[vec![0.1; 7000]]);
        assert_eq!(fifo.take(6240)[0][0], 0.1, "primed at the target (100 ms frame + 30 ms)");
        let _ = fifo.take(1000);
        assert_eq!(fifo.underruns, 1, "went empty while primed");
        for _ in 0..12 {
            fifo.push(&[vec![0.1; 960]]);
        }
        assert_eq!(fifo.overruns, 1, "above the target and the headroom");
        assert_eq!(fifo.buffered_samples(), fifo.target());
    }
}
