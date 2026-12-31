# M429 CODEC LINK

<!-- made:blocks -->
## Block diagrams

Solid lines: audio or data. Dotted lines: side chain or control. What each block does: [BLOCKS.md](BLOCKS.md).

### M429 Codec Link Module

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

<!-- /made:blocks -->

<!-- made:top -->
| Module | What it does | Live module | Archive document | Core code |
|---|---|---|---|---|
| **M429 Codec Link Module** | MP3, AAC, AC-3 AND OPUS OVER THE INTERNET | [#codec](https://xtm.wbsps.ca/#codec) | new module | [wbs-codec](https://github.com/WardBeckSystems/M429-Codec-Link.WBSps.ca/tree/main/rust/src) |
<!-- /made:top -->

MP3, AAC (Advanced Audio Coding), Opus and AC-3 to and from one far address over the internet, for the Ward-Beck Audio Tap and the XTM
([XTM.WBSps.ca#123](https://github.com/WardBeckSystems/XTM.WBSps.ca/issues/123)).

On a broadcast job: a remote commentary position, a return feed to the studio, an IFB (Interruptible Foldback) over the internet, or a stream
to a station's web player.

The XTM shows it under **MOIP → CODEC**: ten M429 modules, one for each link.

Each link has two sides:

- **SEND:** any 48 kHz flow (its first two channels; a mono flow goes to both) is coded and sent. It goes over RTP (Real-time Transport Protocol) to
  one far address (unicast), or to a multicast group. It can also go over HTTP as a source on a streaming server.
- **RECEIVE:** RTP on a UDP (User Datagram Protocol) port (unicast, or a multicast group that it joins), or an HTTP stream URL. The audio is
  decoded and goes through a jitter buffer. It is then written on the Tap's clock into the flow **`wbs-codec-rx-<n>`**
  (48 kHz, 2 channels), for the router.

## Manual

<!-- made:manual -->
The same manual is in the console: put the pointer on the module and press **?**.

### M429 Codec Link Module

#### What it is for

The M429 sends sound to a far place over the internet or a private network, and takes the sound that comes back. Use it for a remote studio, a reporter or a web stream.

#### How it works

A codec makes the sound small enough for the network. SEND and RECEIVE are separate, so you can use only one of them. The far end can be another codec on RTP (Real-time Transport Protocol) or a streaming server on HTTP. A buffer, called jitter, keeps the sound steady when the network is not. There are ten links.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **Name** | Shows your label for the link, 8 characters at most. Click it to write. |
| 2 | **SEND input** | Shows the flow that goes out. Click it to pick a flow of 48 kHz. |
| 3 | **TO** | Holds the far address. HOST:PORT sends RTP. An HTTP or HTTPS address with a mount sends to a streaming server. It starts at NOT SET. |
| 4 | **SEND format** | Shows the codec and the bit rate. It starts at OPUS 128 kb/s. The list also has MP3, AAC and AC3. |
| 5 | **SEND lamp** | Is green while the link sends. |
| 6 | **SEND** | Turns the send side on or off. |
| 7 | **FROM** | Holds where the sound comes in: your port, a group and port, or an HTTP address. The ten links start at 5200, 5202 and so on. |
| 8 | **RECEIVE format** | Shows the codec that you expect and the JITTER buffer, from 20 to 1000 ms. JITTER starts at 60 ms. |
| 9 | **RECEIVE lamp** | Is green while sound arrives. |
| 10 | **RECEIVE** | Turns the receive side on or off. |
| 11 | **Level bars** | Show the pair that you send and the pair that you receive. |
| 12 | **OUT** | Shows the flow LINK and its number. It is green with sound. SLIP counts late sound and LOSS shows the lost part in percent. |

#### How to connect two studios

1. Agree with the far studio on the codec and the ports.
2. Click the SEND input and pick your program.
3. Click TO and type the far address and port, for example 10.0.0.5:5004.
4. Pick the same codec as the far studio at SEND format.
5. Push SEND.
6. Type your own port at FROM.
7. Push RECEIVE.

**Result:** The two lamps are green, and LINK is green at OUT when the far studio speaks.

#### How to send a stream to a web radio server

1. Click the SEND input and pick the program.
2. Click TO.
3. Type the address as HTTPS://source:password@host:port/mount.
4. Pick MP3 or AAC at SEND format.
5. Push SEND.

**Result:** The lamp is green and the server has the stream.

#### How to make a bad network sound better

1. Look at LOSS and SLIP at OUT.
2. Click RECEIVE format.
3. Pick a longer JITTER, for example 200 ms.
4. Listen for one minute.

**Result:** SLIP goes up less often. The delay is longer.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| SEND is lit, but the far end hears nothing. | The address or the port is wrong, or a firewall stops the sound. | Compare the port on the two sides. Ask the network engineer to open it. |
| The screen shows NO GSTREAMER. | MP3, AAC, AC3 and HTTP need the program GStreamer. | Install GStreamer, or use OPUS over RTP. |
| RECEIVE is lit, but its lamp is not green. | No sound arrives at your port, or the codec is different. | Ask the far end to send to your address and to use the codec that you expect. |
| A screen shows NO TAP. | The Audio Tap does not run on this computer. | Start the Ward-Beck Audio Tap. |

#### Good to know

- Do not show a TO address with a password to other people.
<!-- /made:manual -->

## Front

<!-- made:front -->
<img src="docs/front.png" alt="The front of the M429 Codec Link Module" height="560">
<!-- /made:front -->

## In its bucket

<!-- made:bucket -->
<img src="docs/bucket.png" alt="The whole bucket: CODEC in the XTM" width="100%">
<!-- /made:bucket -->

## Its board

<!-- made:board -->
Hold the model number M429 for 0.6 s: the board opens.

<img src="docs/pcb.png" alt="The board: IN, GUIDE, CIRCUIT, SETTINGS, OUT" width="100%">
<!-- /made:board -->

## How to use

<!-- made:use -->
Open the XTM at [#codec](https://xtm.wbsps.ca/#codec). The [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap) must run on the same computer.

1. PICK the source at the top SEND screen.
2. TYPE the far address:port below, like 10.0.0.5:5004.
3. PICK the codec on the screen below it.
4. PUSH SEND. Its lamp turns green.
5. TYPE your port at the top RECEIVE screen.
6. PUSH RECEIVE. Its lamp turns green with audio.
7. WATCH LINK turn green at OUT.
<!-- /made:use -->

The steps are in [module.json](module.json). At the far end, the port at FROM is the port that you set at TO. Both ends
use the same codec. Start with OPUS: it needs no GStreamer. To receive only, do the RECEIVE steps alone. The received
sound is in the flow `wbs-codec-rx-<n>`, for the router. If the sound stops or SLIP counts up, pick more JITTER.

RTP and plain HTTP have no encryption: the audio goes in the clear. A streaming server source can use HTTPS (TLS,
Transport Layer Security): set TO to `HTTPS://…` (or `tx.tls`). The server needs a certificate from a public authority;
a self-signed certificate is refused. Over plain HTTP, a password goes only to this computer or a private network
address. For an address on the internet the link does not connect and says to use HTTPS. The same holds for a stream
URL to receive that has a user and password in it.

`codec.json` holds the source passwords. On Linux and macOS only its owner can read it (mode 0600).

## Controls

| Control | What it does |
|---|---|
| NAME (yellow) | The user's label, 8 characters. Click it to type. |
| SEND: INPUT | The flow that it sends; green while it sends. Click it for the list. |
| SEND: TO | The far end: `HOST:PORT` for RTP, or `HTTP[S]://[SOURCE:PASSWORD@]HOST[:PORT]/MOUNT` for a streaming server (port 8000 by default, 443 for HTTPS). Click it to type. Host names and mount points are kept in small letters; set a password with capitals and small letters through the API. |
| SEND: FORMAT | Codec and kb/s (OPUS 32 … 256, MP3 / AAC / AC3 64 … 320). AC3 adds its DIALNORM, 1 … 31 (24 by default), shown as `DN24`. Click it for the list. |
| Lamp, SEND | The lamp is green while it sends and red on an error (the pointer gives it). |
| The bars | What it sends, and below them what it receives (the micro POD-22 bars). |
| RECEIVE: FROM | `PORT`, `GROUP:PORT` (multicast), or an `HTTP://…` stream URL. Click it to type. |
| RECEIVE: FORMAT | The codec it expects over RTP. HTTP shows AUTO, because the stream says what it is. |
| JITTER | The buffer in ms: in the receive FORMAT list, and on the pointer. |
| Lamp, RECEIVE | Green while audio comes, red on an error. |
| OUT | `LINK n`, green while audio comes. Under it, in red only when there are some: "n SLIP" and "x % LOSS". The pointer gives the packets, kb/s, lost, late, network jitter, buffer and concealed samples. |

If MP3, AAC or HTTP is on and GStreamer lacks a part, the module shows a NO GSTREAMER dot alarm with the part.

## Ins and outs

<!-- made:io -->
In: audio; out: audio.
<!-- /made:io -->

## API

<!-- made:api -->
The Tap answers on `http://localhost:8467`. The answers below are from a Tap with no settings, cut where "…" stands. Send a body with `curl -s localhost:8467/<route> -d '<body>'`.

**`GET /api/codec`**: every link's settings (no password) and counts; what GStreamer lacks.

```json
{
  "model": "M429",
  "links": [{ "name": "", "tx": { "…": "11 keys" }, "rx": { "…": "9 keys" }, "n": 1 }, "… 9 more"],
  "kbps": [32, 48, "… 7 more"],
  "gstreamer": { "launch": "/usr/bin/gst-launch-1.0", "missing": [] }
}
```

**`POST /api/codec`**. The answer is the new state, as `GET` gives it.

```jsonc
{"link":1,"name":"REMOTE 1"}
```
<!-- /made:api -->

| Method and path | Body | Answer |
|---|---|---|
| `GET /api/codec` | | `{model, links: [{n, name, tx: {on, src, codec, transport, kbps, host, tls, port, mount, has_password, ttl, dialnorm, dialmode, presets, preset, stats}, rx: {on, codec, transport, port, group, url, jitter_ms, flow, stats}}], kbps, gstreamer: {launch, missing}}`. `stats`: `{running, live, error, packets, kbps_now, lost, late, loss, net_jitter_ms, buffer_ms, slips, concealed, dbfs, dialnorm_now}`. The password is never given. |
| `POST /api/codec` | `{"link": n, "name"?, "tx"?: {…}, "rx"?: {…}}`, any of the fields above (`tx.password` too) | The new GET answer. A side whose settings changed starts again. A bad field gives 400 `{"error"}` and changes nothing. Saved in `codec.json` beside the Tap log. |

Send fields: `on`, `src`, `codec`, `transport`, `kbps`, `host`, `tls` (HTTPS source), `port`, `mount`, `password`, `ttl` (1 … 255),
`dialnorm`, `dialmode` (`fixed`, `preset`, `agile`), `presets` (four values), `preset` (`A` … `D`).
Receive fields: `on`, `codec`, `transport`, `port` (1024 … 65535), `group`, `url`, `jitter_ms` (20 … 2000).
`name` has a maximum of 8 characters. `link` is 1 … 10.

```sh
curl -s localhost:8467/api/codec -d '{"link":1,"tx":{"host":"192.0.2.20","port":5200,"codec":"opus","on":true}}'
curl -s localhost:8467/api/codec -d '{"link":1,"rx":{"port":5200,"codec":"opus","on":true}}'
```

Codecs: `opus`, `mp3`, `aac`, `ac3`. `tx.dialnorm`: 1 … 31 (AC-3 only; 0 is refused). Transports: `rtp`, `http`. Bit rates: 32, 48, 64, 96, 128, 160, 192, 256, 320 kb/s.

## Hooks and handles

<!-- made:hooks -->
### DSP and engine

Crate [`wbs-codec`](https://github.com/WardBeckSystems/M429-Codec-Link.WBSps.ca/tree/main/rust/src)

| Public item | What it does |
|---|---|
| `enum Codec` | The codec of a link. |
| `fn name(self) -> &'static str` (`Codec`) | Gives the name in the API. |
| `fn parse(name: &str) -> Option<Codec>` (`Codec`) | Reads a name of the API. |
| `enum Transport` | How a link travels. |
| `fn name(self) -> &'static str` (`Transport`) | Gives the name in the API. |
| `fn parse(name: &str) -> Option<Transport>` (`Transport`) | Reads a name of the API. |
| `struct TransmitConfiguration` | The send settings of a link. |
| `fn dialnorm_start(&self) -> u8` (`TransmitConfiguration`) | The dialnorm the encoder starts with: the preset in use in PRESET mode, else `dialnorm`. |
| `struct ReceiveConfiguration` | The receive settings of a link. |
| `struct LinkConfiguration` | The settings of one link. |
| `fn default_for(link_number: usize) -> LinkConfiguration` (`LinkConfiguration`) | Gives the default of link `link_number`: both sides off, Opus over RTP at 128 kilobits per second, port 5200 + 2 (link_number − 1), jitter 60 milliseconds. |
| `fn receive_flow(link_number: usize) -> String` | Gives the flow id of link `link_number`'s receive side. |
| `fn plug()` | Registers the CODEC LINK plugin and its signal path, and starts the links that codec.json has on. |
| `const LINKS: usize = 10` | The number of links. |
| `fn status() -> Value` | Gives GET /api/codec. |

### Face

| Export | File | What it is |
|---|---|---|
| `const LINKS` | [web/codec.ts](web/codec.ts) | The number of links. |
| `const fresh` | [web/codec.ts](web/codec.ts) | Gives the bucket before the first reply, and when the Tap does not answer: every link at its default. |
| `const codec` | [web/codec.ts](web/codec.ts) | The one CODEC state of the XTM. |
| `toText(link)` | [web/index.ts](web/index.ts) | Gives the TO text of the send side, as the keyboard edits it. |
| `parseTo(text)` | [web/index.ts](web/index.ts) | Reads a TO text: HOST:PORT (RTP), or HTTP[S]://[SOURCE:PASSWORD@]HOST[:PORT]/MOUNT (a streaming server source, port 8000 by default, 443 for HTTPS). |
| `fromText(link)` | [web/index.ts](web/index.ts) | Gives the FROM text of the receive side. |
| `parseFrom(text)` | [web/index.ts](web/index.ts) | Reads a FROM text: PORT, GROUP:PORT, or an HTTP(S) URL. |
| `class CodecView` | [web/index.ts](web/index.ts) | The view of the CODEC bucket: it draws the modules, moves the meters and handles the clicks. |

`data-*` handles (the code looks for them): `data-cdc`, `data-cdc-bars`, `data-cdc-fmt`, `data-cdc-from`, `data-cdc-name`, `data-cdc-receive`, `data-cdc-rxfmt`, `data-cdc-send`, `data-cdc-src`, `data-cdc-to`.

`data-*` marks (the face writes them; the XTM's shell or CSS reads them): `data-meter-ch`, `data-title`.
<!-- /made:hooks -->

## Build with it

<!-- made:build -->
The crate `wbs-codec` is a member of the workspace of the [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap), where this repo is `modules/Codec-Link.WBSps.ca`. It builds there, not alone. Another crate of the workspace uses it with:

```toml
[dependencies]
wbs-codec = { path = "../../Codec-Link.WBSps.ca/rust" }
```

The example [rust/examples/use_it.rs](rust/examples/use_it.rs):

```rust
//! Makes the settings of an M429 link in code: MP3 at 192 kilobits per second to a far codec. It sends nothing.

use wbs_codec::{receive_flow, Codec, LinkConfiguration, TransmitConfiguration};

fn main() {
    let first = LinkConfiguration::default_for(1); // both sides off, Opus over RTP (Real-time Transport Protocol)
    let link = LinkConfiguration {
        name: "REMOTE".into(),
        transmit: TransmitConfiguration { codec: Codec::Mp3, kbps: 192, host: "codec.example".into(), ..first.transmit.clone() },
        ..first
    };
    println!("{} sends {} to {}:{}", link.name, link.transmit.codec.name(), link.transmit.host, link.transmit.port);
    println!("its receive side writes the flow {}", receive_flow(1));
    assert_eq!((link.transmit.port, receive_flow(1).as_str()), (5200, "wbs-codec-rx-1"));
}
```

Build and test:

```sh
git clone --recurse-submodules https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap && cd Ward-Beck-Audio-Tap
cargo test -p wbs-codec
cargo run -p wbs-codec --example use_it

# the face, in the XTM
git clone --recurse-submodules https://github.com/WardBeckSystems/XTM.WBSps.ca && cd XTM.WBSps.ca
npm install && npx vite
```
<!-- /made:build -->

## Reuse it

<!-- made:reuse -->
- **As a Tap plugin**: `wbs-codec` plugs into the Audio Tap. Put it in the dependencies of `host/`; the host finds its `plug()`. Leave it out, and the Tap runs without it.
- **As a face**: the XTM mounts this repo as `Codec-Link.WBSps.ca/`. The face imports the parts that it shares (the module shell, the dot screens) from the `src/` of the XTM, so it runs inside the XTM or a page with that folder.
- **Licence**: Apache 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)). Keep the notices. Ward-Beck Systems is a trademark; the licence does not cover the name.
<!-- /made:reuse -->

- **As a link, with no code:** send `POST /api/codec` to the Tap. The received audio is an ordinary flow, so each module
  that takes a flow can use it.
- **In Rust:** the crate `wbs-codec` is a plugin of the Audio Tap and builds in its workspace. `plug()` registers it and
  starts the links that `codec.json` has on; `status()` gives the same answer as `GET /api/codec`. The settings types
  (`LinkConfiguration`, `TransmitConfiguration`, `ReceiveConfiguration`, `Codec`, `Transport`) are public. The codecs, the RTP code and the jitter buffer are private
  to the crate. [rust/examples/use_it.rs](rust/examples/use_it.rs) makes the settings of a link.

## Test

<!-- made:test -->
The tests and the procedure by hand: [TEST.md](TEST.md). From the XTM's folder:

```sh
node tools/module-test.mjs Codec-Link.WBSps.ca
```
<!-- /made:test -->

See [TEST.md](TEST.md).

## Decisions (XTM.WBSps.ca#123)

These were taken 2026-12-13 (2026|59) so the work could finish. Say so in the issue to overturn any of them.

| Question | Decision | Why |
|---|---|---|
| Model number and repo | **M429 Codec Link Module**, `Codec-Link.WBSps.ca` | The user's numbering (2026-12-13). M429 is a free number in the M42x range of the catalogue. |
| Opus | In the Tap itself (libopus, crate `opus-codec`): 20 ms stereo frames, in-band FEC, PLC | It needs no GStreamer, so an Opus link runs on every Tap. FEC and PLC rebuild a lost frame. It is the same codec as WEB RTC. |
| MP3 and AAC | Through a `gst-launch-1.0` child that only codes (PCM in, RTP or the stream out, and back) | The Tap has no MP3 or AAC encoder of its own. A child process, as in the Tap's GStreamer streamer, links nothing. The network, the loss counts and the repeats stay in the Tap, so every codec is counted the same way. |
| A lost MP3 / AAC packet | Replaced by a repeat of the last packet, with the lost sequence number and time (up to 8 in a row) | MP3 and AAC decoders conceal nothing on a stream. Without the repeat, each loss would shorten the audio and drain the jitter buffer (a click, then a stall). A longer gap is an outage: the buffer empties and starts again, and the face shows a slip. |
| RTP payloads | MP3: RFC 2250 (static type 14, one 24 ms frame per packet). AAC-LC: RFC 3640 mpeg4-generic AAC-hbr, type 97, config 1190 (48 kHz stereo). Opus: RFC 7587, type 96. AC-3: RFC 4184, type 98, one 32 ms frame per packet. | These are the common formats of codec-to-codec links. Type 14 needs no SDP. One MP3 frame per packet keeps the delay down, and one loss costs 24 ms, not 72. |
| HTTP send | A source with HTTP PUT and Basic authorization (user `source`), the protocol of the common open-source streaming servers. MP3, ADTS AAC, or Ogg Opus. | A station's web player listens to a streaming server, not to RTP. |
| Jitter buffer | 60 ms above one frame by default, 20 … 2000 ms for each link (JITTER) | The test result below is at 60 ms. A poor path needs more. |
| Ports | Link n sends to and listens on 5200 + 2 (n − 1) by default (5200 … 5218) | These are clear of AES67's 5004, and each link has its own. |
| Ten links | One bucket of ten M429 | The house rule: every bucket is ten modules wide. |

## GStreamer (for MP3, AAC and HTTP)

The Tap uses the `gst-launch-1.0` that its GStreamer streamer found. Otherwise it uses `WBS_GST_LAUNCH`, or the PATH.
The parts it needs:

- MP3: `lamemp3enc`, plus `mpg123audiodec` or `avdec_mp3`.
- AAC: `avenc_aac`, `voaacenc` or `fdkaacenc`, plus `avdec_aac` or `fdkaacdec`.
- AC-3: `avenc_ac3`, plus `avdec_ac3` or `a52dec`; `rtpac3pay` and `rtpac3depay`.
- RTP: `rtpstreampay` / `rtpstreamdepay`, `rtpmpapay` / `rtpmpadepay`, `rtpmp4gpay` / `rtpmp4gdepay`.
- HTTP: `decodebin`, plus `oggmux` / `opusenc` for Ogg Opus.

On Debian or Ubuntu, these are the packages `gstreamer1.0-plugins-good`, `gstreamer1.0-plugins-ugly` and
`gstreamer1.0-libav`. On Windows and macOS, use the official GStreamer installer, with its complete set of plugins.

`GET /api/codec` → `gstreamer.missing` lists what is missing.

## MIDI 2.0

The MIDI (Musical Instrument Digital Interface) 2.0 profile is a draft: [midi/README.md](midi/README.md) and
[midi/profile.json](midi/profile.json). `tools/midi2_profiles.py` writes these files. Do not edit them by hand.
The profile publishes no parameters. Control the links with the API above.

## Install in the Tap and the XTM

This repository is a submodule of the Tap at `modules/Codec-Link.WBSps.ca` and of the XTM at `Codec-Link.WBSps.ca`.

- Tap: `Cargo.toml` member `modules/Codec-Link.WBSps.ca/rust` and
  `wbs-codec = { path = "modules/Codec-Link.WBSps.ca/rust" }`; `host/Cargo.toml` `wbs-codec.workspace = true`.
  The host's build.rs plugs it in.
- XTM: the view loads `Codec-Link.WBSps.ca/web/index.ts` when the folder is there (`import.meta.glob`). Without it,
  the XTM has no CODEC key.

To deploy:

1. In the Tap's folder, run `cargo build --release`. To run from source on Linux, run `bash linux/run.sh`.
2. Install the Tap with the "Quick Start" steps in the Tap's README.
3. Run `npm run build` in the XTM. The XTM maintainer publishes the site with `./deploy.sh`.

## Files

| File | Its one job |
|---|---|
| `rust/src/lib.rs` | The API, the checks of each field, the ten links |
| `rust/src/link.rs` | The engine: the send and receive cores, their threads, the flow |
| `rust/src/rtp.rs` | The RTP header, the RFC 4571 framing to the child, the tracker (loss, jitter, repeats) |
| `rust/src/opus.rs` | Opus in the Tap: the packets, the decode with FEC and PLC |
| `rust/src/gstreamer.rs` | The GStreamer child: the pipelines, the parts found |
| `rust/src/net.rs` | UDP send and receive, the HTTP source and the HTTP stream reader |
| `rust/src/fifo.rs` | The jitter buffer |
| `rust/src/store.rs` | codec.json |
| `rust/src/plugin.rs` | The plugin for the Tap host: the route, the devices, the signal path |
| `rust/build.rs` | Writes the endpoint catalogue of the plugin |
| `rust/src/loopback_tests.rs` | The issue's "done when", on this machine |
| `rust/examples/use_it.rs` | The smallest program that uses the settings types |
| `web/index.ts` | The face: ten M429 modules |
| `web/codec.ts` | The state: the poll of /api/codec and the POSTs |
| `web/codec.css` | The face's layout |

## AC-3 and dialnorm (ATSC)

AC-3 (ATSC A/52) carries **dialnorm** in every frame: how far the content's loudness is below full scale, 1 … 31
(A/52 section 5.4.2.8). ATSC A/53 Part 5 requires it to equal the loudness of what is sent; ATSC A/85 says how.

| What A/85:2026-07 says | What this module does |
|---|---|
| Without other agreement, the Target Loudness is −24 LKFS (section 6) | DIALNORM 24 by default |
| Fixed dialnorm: one value, all content brought to it (section 7.3) | DIALNORM FIXED: the number set by hand stays |
| Preset dialnorm: a few values loaded ahead, switched by automation for content of known loudness (section 7.4) | DIALNORM PRESET A … D (24, 27, 21, 31 at first): the automation switches them with POST `{"link": n, "tx": {"preset": "B"}}`, or a LOGIC block. DIALNORM n then sets the preset in use. Each switch starts the encoder again: a short gap (7.4.2) |
| Agile dialnorm: it follows the content's measured loudness (section 7.5) | DIALNORM AGILE: it follows the M437's PROGRAMME loudness of the input (dialogue-gated, `/api/programme?flow=`), once 30 s are counted and only when out of ±2 dB, at most once each 30 s. Each change starts the encoder again: a short gap |
| Gain after the content was measured moves dialnorm by the same dB (section 7.3.5) | Set DIALNORM to what leaves the Tap, not what came in |
| 0 is reserved; a decoder reads it as 31 (A/52 5.4.2.8) | 0 is refused |

The M437 Loudness measures the content the A/85 way and lights AGREE when the dialnorm this link sends is within ±2 dB
(Loudness.WBSps.ca, "PROGRAMME loudness and dialnorm"). The FORMAT screen reads `AC3 192 DN24`, `PB27` on PRESET B, or `AG27`
in AGILE (the dialnorm in the stream now).

Papers: [ATSC A/85](https://www.atsc.org/atsc-documents/a85-techniques-for-establishing-and-maintaining-audio-loudness-for-digital-television/)
(A/85:2026-07 and its Annex M quick reference), [ATSC A/52:2018](https://www.atsc.org/wp-content/uploads/2015/03/A52-2018.pdf).

## Test this repository alone

A clone of this repository is enough: the shared crates come from git. On Linux, first install `libasound2-dev libudev-dev pkg-config`.

```sh
cargo test --locked --manifest-path rust/Cargo.toml
```

## Licence

Apache License 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)).
