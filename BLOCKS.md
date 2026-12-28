# Block diagrams: Codec-Link.WBSps.ca

Written from `blocks.json` by `tools/block_diagrams.py`; do not edit by hand. Solid lines: audio or data. Dotted lines: side chain or control.

## M429 Codec Link Module

Read from: [rust/src/link.rs](rust/src/link.rs), [rust/src/opus.rs](rust/src/opus.rs), [rust/src/rtp.rs](rust/src/rtp.rs), [rust/src/gstreamer.rs](rust/src/gstreamer.rs), [rust/src/fifo.rs](rust/src/fifo.rs)

```mermaid
flowchart LR
    M429__source(["SOURCE FLOW"])
    M429__peak>"SEND PEAK"]
    M429__programme>"PROGRAMME LOUDNESS"]
    M429__dialnorm[["DIALNORM"]]
    M429__encoder["ENCODER"]
    M429__pack["PACKETIZER"]
    M429__net(["INTERNET SEND"])
    M429__arrive(["INTERNET RECEIVE"])
    M429__track>"SEQUENCE TRACK"]
    M429__decoder["DECODER"]
    M429__meter>"RECEIVE PEAK"]
    M429__buffer["JITTER BUFFER"]
    M429__writer["CLOCKED WRITER"]
    M429__flow(["RECEIVE FLOW"])
    M429__source --> M429__encoder
    M429__encoder --> M429__pack
    M429__pack --> M429__net
    M429__source --> M429__peak
    M429__programme -.-> M429__dialnorm
    M429__dialnorm -.-> M429__encoder
    M429__arrive --> M429__track
    M429__track --> M429__decoder
    M429__decoder --> M429__buffer
    M429__buffer --> M429__writer
    M429__writer --> M429__flow
    M429__decoder --> M429__meter
```

| Block | Role | What it does | Parameters |
|---|---|---|---|
| SOURCE FLOW | input | the picked MXL flow, 48 kHz only; channels 1 and 2 (mono to both), read every 5 ms | – |
| SEND PEAK | meter | peak of the two sent channels | – |
| PROGRAMME LOUDNESS | detector | AC-3 with AGILE and no preset: reads /api/programme of the source every 5 s | – |
| DIALNORM | control | 1 to 31, default 24; AGILE moves it after 300 loudness blocks, when over 2 dB out, at most every 30 s (the encoder restarts) | – |
| ENCODER | processor | Opus in the process (20 ms frames, inband FEC (forward error correction), 5 percent loss); MP3, AAC, AC-3 and Opus over HTTP by gst-launch-1.0; 32 to 320 kbit/s, default 128 | – |
| PACKETIZER | processor | RTP (Real-time Transport Protocol) payload, or an ADTS, Ogg or raw stream for HTTP | – |
| INTERNET SEND | output | UDP (default port 5200 + 2 per link, TTL 16) or an HTTP mount, optionally TLS | – |
| INTERNET RECEIVE | input | UDP port or multicast group, or an HTTP address | – |
| SEQUENCE TRACK | detector | RTP only: counts lost, late and jitter; for MP3, AAC and AC-3 repeats the last packet for up to 8 lost ones | – |
| DECODER | processor | Opus over RTP in the process: inband FEC for the last lost frame, concealment before it (gap at most 1 s); else gst-launch-1.0 to 48 kHz stereo | – |
| RECEIVE PEAK | meter | peak of the decoded audio | – |
| JITTER BUFFER | delay | one codec frame plus the set jitter (default 60 ms); cut back when 100 ms over; silence after an underrun until full again | – |
| CLOCKED WRITER | processor | writes blocks of at least 5 ms on the media clock; stops 500 ms after the last audio | – |
| RECEIVE FLOW | output | wbs-codec-rx-N, 2 channels at 48 kHz | – |
