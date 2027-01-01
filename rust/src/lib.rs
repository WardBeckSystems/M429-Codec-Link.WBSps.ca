// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! M429 CODEC LINK (crate wbs-codec): MP3, AAC (Advanced Audio Coding) and Opus to and from one far address over the internet.
//!
//! Why: the user asked for it (XTM.WBSps.ca#123, the DSP (Digital Signal Processing) audit of 2026-12-13): a remote commentary position, a
//! return feed to the studio, an IFB (Interruptible Foldback) over the internet, a stream to a station's web player. The Tap had AES67 (Audio Engineering Society standard 67 for audio over Internet Protocol) /
//! ST 2110-30 and WebRTC Opus, but no MP3 or AAC and no unicast RTP (Real-time Transport Protocol).
//!
//! Ten links (a rack of ten M429 modules). Each link has a send side (any flow → the codec → RTP unicast or
//! multicast, or an HTTP (HyperText Transfer Protocol) source on a streaming server) and a receive side (RTP on a port, or an HTTP stream URL (Uniform Resource Locator) →
//! the codec → the jitter buffer → the flow `wbs-codec-rx-<n>`, 48 kilohertz stereo).
//!
//! - `GET /api/codec`: every link's settings (no password, no login of a receive address) and counts; what GStreamer lacks.
//! - `POST /api/codec` `{"link": n, "name"?, "tx"?: {…}, "rx"?: {…}}`: changes the given fields of link n; the side
//!   whose settings changed starts again. Saved in codec.json.
//!
//! The decisions (XTM.WBSps.ca#123, written with their reasons in the README): Opus in the Tap (libopus, no
//! GStreamer needed); MP3 and AAC through a gst-launch-1.0 child that only codes, the network and loss handling in
//! the Tap; a lost MP3 / AAC packet is replaced by a repeat of the last one; jitter buffer 60 milliseconds by default.
//!
//! Files: `link.rs` (the engine), `rtp.rs`, `opus.rs`, `gst.rs`, `net.rs`, `fifo.rs`, `store.rs`, `plugin.rs`.

mod fifo;
mod gstreamer;
mod link;
mod net;
mod opus;
mod plugin;
mod rtp;
mod store;
#[cfg(test)]
mod loopback_tests;

pub use link::{receive_flow, Codec, LinkConfiguration, ReceiveConfiguration, Transport, TransmitConfiguration};
pub use plugin::plug;

use link::{Run, Stats};
use serde_json::{json, Map, Value};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The number of links. Why: a rack of ten M429 modules (the house rule: every rack ten modules wide).
pub const LINKS: usize = 10;

/// One link: its settings, its running sides and their counts.
struct Link {
    configuration: LinkConfiguration,
    transmit: Option<Run>,
    receive: Option<Run>,
    transmit_stats: Arc<Mutex<Stats>>,
    receive_stats: Arc<Mutex<Stats>>,
}

/// All links. Why: one lock for the settings; the counts have their own locks, which the threads write.
fn links() -> &'static Mutex<Vec<Link>> {
    static ALL_LINKS: OnceLock<Mutex<Vec<Link>>> = OnceLock::new();
    ALL_LINKS.get_or_init(|| {
        Mutex::new(
            store::load(LINKS)
                .into_iter()
                .map(|configuration| Link { configuration, transmit: None, receive: None, transmit_stats: Default::default(), receive_stats: Default::default() })
                .collect(),
        )
    })
}

/// Locks the links. Why: a panic in another thread must not stop the API (Application Programming Interface).
fn lock() -> MutexGuard<'static, Vec<Link>> {
    links().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Gives the label of link `link_number`'s receive flow: the user's name, else "CODEC LINK <number>". Why: the router lists it.
fn receive_label(link_number: usize, configuration: &LinkConfiguration) -> String {
    if configuration.name.is_empty() { format!("CODEC LINK {link_number}") } else { format!("CODEC {}", configuration.name) }
}

/// Starts the sides that are on and not running. Gives the runs that must stop (to drop outside the lock).
///
/// Why: plug() and each POST call it; a side whose settings changed was stopped before.
fn sync(all: &mut [Link]) {
    for (link_index, link) in all.iter_mut().enumerate() {
        let link_number = link_index + 1;
        if link.configuration.transmit.on && link.transmit.is_none() {
            link.transmit = Some(link::start_transmit(link_number, link.configuration.transmit.clone(), link.transmit_stats.clone()));
        }
        if link.configuration.receive.on && link.receive.is_none() {
            link.receive = Some(link::start_receive(link_number, link.configuration.receive.clone(), receive_label(link_number, &link.configuration), link.receive_stats.clone()));
        }
    }
}

/// Starts the links that codec.json has on. Why: plug() calls it at the start of the Tap.
pub(crate) fn start() {
    sync(&mut lock());
}

/// Gives a copy of the numbers of one side. Why: the thread of the link waits for this lock, so it is held for the copy only.
fn copy_of(stats: &Mutex<Stats>) -> Stats {
    stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// Gives GET /api/codec. Why: the M429 face draws each link from it.
pub fn status() -> Value {
    let all = lock();
    let links: Vec<Value> = all
        .iter()
        .enumerate()
        .map(|(link_index, link)| {
            let mut reply = store::to_json(&link.configuration);
            let has_password = !link.configuration.transmit.password.is_empty();
            reply["n"] = json!(link_index + 1);
            reply["tx"].as_object_mut().map(|transmit_object| transmit_object.remove("password"));
            reply["tx"]["has_password"] = json!(has_password);
            // A login or a key in the receive address is not given either: only that there is one.
            let shown = plugin::url_safe(&link.configuration.receive.url);
            reply["rx"]["has_login"] = json!(shown != link.configuration.receive.url);
            reply["rx"]["url"] = json!(shown);
            reply["rx"]["flow"] = json!(link::receive_flow(link_index + 1));
            reply["tx"]["stats"] = link::stats_json(&copy_of(&link.transmit_stats));
            reply["rx"]["stats"] = link::stats_json(&copy_of(&link.receive_stats));
            reply
        })
        .collect();
    json!({
        "model": "M429",
        "links": links,
        "kbps": link::KBPS,
        "gstreamer": {"launch": gstreamer::launch().to_string_lossy(), "missing": gstreamer::missing()},
    })
}

/// Reads a text field. Why: each field's error names the field.
fn text(body: &Map<String, Value>, key: &str, maximum_length: usize) -> Result<Option<String>, String> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::String(text)) if text.chars().count() <= maximum_length => Ok(Some(text.trim().to_string())),
        Some(_) => Err(format!("{key}: a text of up to {maximum_length} characters")),
    }
}

/// Reads a whole number field within `lo ..= hi`. Why: ports, rates, jitter and TTL (Time To Live) are bounded.
fn number(body: &Map<String, Value>, key: &str, low: u64, high: u64) -> Result<Option<u64>, String> {
    match body.get(key) {
        None => Ok(None),
        Some(value) => value.as_u64().filter(|number| (low..=high).contains(number)).map(Some).ok_or(format!("{key}: {low} … {high}")),
    }
}

/// Reads a yes/no field. Why: the ON keys.
fn flag(body: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match body.get(key) {
        None => Ok(None),
        Some(value) => value.as_bool().map(Some).ok_or(format!("{key}: true or false")),
    }
}

/// Gives the settings of a link after the fields of `body` (a POST body or a codec.json link), or the first error.
///
/// Why: POST /api/codec and store::load check every field the same way; nothing changes on an error.
pub(crate) fn apply(current: &LinkConfiguration, body: &Map<String, Value>) -> Result<LinkConfiguration, String> {
    let mut next = current.clone();
    if let Some(name) = text(body, "name", 8)? {
        next.name = name.to_uppercase();
    }
    apply_transmit(&mut next.transmit, body)?;
    apply_receive(&mut next.receive, body)?;
    Ok(next)
}

/// Applies the `tx` object of `body`, when there is one. Why: the send side has its own fields and errors.
fn apply_transmit(transmit: &mut TransmitConfiguration, body: &Map<String, Value>) -> Result<(), String> {
    match body.get("tx") {
        None => Ok(()),
        Some(value) => transmit.apply(value.as_object().ok_or("tx: an object")?),
    }
}

/// Applies the `rx` object of `body`, when there is one. Why: the receive side has its own fields and errors.
fn apply_receive(receive: &mut ReceiveConfiguration, body: &Map<String, Value>) -> Result<(), String> {
    match body.get("rx") {
        None => Ok(()),
        Some(value) => receive.apply(value.as_object().ok_or("rx: an object")?),
    }
}

/// Reads one field of a `tx` or `rx` object and stores it: the side's settings, the object, the field's name.
type FieldHandler<Side> = fn(&mut Side, &Map<String, Value>, &str) -> Result<(), String>;

/// The fields of a `tx` object by name, in the order of the checks.
///
/// Why: the order matters; `dialnorm` sets the preset in use or the fixed value, by the mode and presets before it.
/// A/52 5.4.2.8: 1–31; 0 is reserved (a decoder reads it as 31), so it is refused. A/85 7.3 FIXED, 7.4 PRESET, 7.5 AGILE.
const TRANSMIT_FIELDS: &[(&str, FieldHandler<TransmitConfiguration>)] = &[
    ("on", |transmit, body, name| set_flag(&mut transmit.on, body, name)),
    ("src", |transmit, body, name| set_text(&mut transmit.source, body, name, 128)),
    ("codec", |transmit, body, name| set_parsed(&mut transmit.codec, body, name, Codec::parse, "tx.codec: opus, mp3, aac or ac3")),
    ("transport", |transmit, body, name| set_parsed(&mut transmit.transport, body, name, Transport::parse, "tx.transport: rtp or http")),
    ("kbps", set_bit_rate),
    ("host", set_host),
    ("tls", |transmit, body, name| set_flag(&mut transmit.tls, body, name)),
    ("port", |transmit, body, name| {
        if let Some(value) = number(body, name, 1, 65535)? { transmit.port = value as u16; }
        Ok(())
    }),
    ("mount", set_mount),
    ("password", |transmit, body, name| set_text(&mut transmit.password, body, name, 64)),
    ("ttl", |transmit, body, name| {
        if let Some(value) = number(body, name, 1, 255)? { transmit.ttl = value as u32; }
        Ok(())
    }),
    ("dialmode", set_dialnorm_mode),
    ("presets", set_presets),
    ("preset", set_preset_in_use),
    ("dialnorm", set_dialnorm),
];

/// The fields of an `rx` object by name, in the order of the checks.
const RECEIVE_FIELDS: &[(&str, FieldHandler<ReceiveConfiguration>)] = &[
    ("on", |receive, body, name| set_flag(&mut receive.on, body, name)),
    ("codec", |receive, body, name| set_parsed(&mut receive.codec, body, name, Codec::parse, "rx.codec: opus, mp3, aac or ac3")),
    ("transport", |receive, body, name| set_parsed(&mut receive.transport, body, name, Transport::parse, "rx.transport: rtp or http")),
    ("port", |receive, body, name| {
        if let Some(value) = number(body, name, 1024, 65535)? { receive.port = value as u16; }
        Ok(())
    }),
    ("group", set_group),
    ("url", set_address),
    ("jitter_ms", |receive, body, name| {
        if let Some(value) = number(body, name, 20, 2000)? { receive.jitter_milliseconds = value as u32; }
        Ok(())
    }),
];

/// Stores a yes/no field, when it is given.
fn set_flag(setting: &mut bool, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = flag(body, name)? { *setting = value; }
    Ok(())
}

/// Stores a text field, when it is given.
fn set_text(setting: &mut String, body: &Map<String, Value>, name: &str, maximum_length: usize) -> Result<(), String> {
    if let Some(value) = text(body, name, maximum_length)? { *setting = value; }
    Ok(())
}

/// Stores a field that is one of a few words, when it is given.
fn set_parsed<Choice>(setting: &mut Choice, body: &Map<String, Value>, name: &str, parse: fn(&str) -> Option<Choice>, refusal: &str) -> Result<(), String> {
    if let Some(value) = text(body, name, 8)? { *setting = parse(&value).ok_or(refusal)?; }
    Ok(())
}

/// `tx.kbps`: one of the offered bit rates.
fn set_bit_rate(transmit: &mut TransmitConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = number(body, name, 32, 320)? {
        transmit.kbps = *link::KBPS.iter().find(|offered| **offered as u64 == value).ok_or(format!("tx.kbps: one of {:?}", link::KBPS))?;
    }
    Ok(())
}

/// `tx.host`: the far end.
fn set_host(transmit: &mut TransmitConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = text(body, name, 253)? {
        if value.chars().any(|character| !(character.is_ascii_alphanumeric() || ".-:".contains(character))) { return Err("tx.host: a name or an address".into()); }
        transmit.host = value;
    }
    Ok(())
}

/// `tx.mount`: the mount point on the streaming server.
fn set_mount(transmit: &mut TransmitConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = text(body, name, 64)? {
        if !value.starts_with('/') || value.contains(char::is_whitespace) { return Err("tx.mount: starts with /".into()); }
        transmit.mount = value;
    }
    Ok(())
}

/// `tx.dialmode`: AC-3 dialnorm FIXED, PRESET or AGILE.
fn set_dialnorm_mode(transmit: &mut TransmitConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = text(body, name, 8)? {
        (transmit.agile, transmit.preset) = match value.to_ascii_lowercase().as_str() {
            "fixed" => (false, None),
            "agile" => (true, None),
            "preset" => (false, Some(transmit.preset.unwrap_or(0))),
            _ => return Err("tx.dialmode: fixed, preset or agile".into()),
        };
    }
    Ok(())
}

/// `tx.presets`: the four preset dialnorms, A … D.
fn set_presets(transmit: &mut TransmitConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(presets_value) = body.get(name) {
        let presets_array = presets_value.as_array().filter(|array| array.len() == 4).ok_or("tx.presets: four dialnorms, A … D")?;
        for (preset_index, value) in presets_array.iter().enumerate() {
            transmit.presets[preset_index] = value.as_u64().filter(|dialnorm| (1..=31).contains(dialnorm)).ok_or("tx.presets: each 1 … 31")? as u8;
        }
    }
    Ok(())
}

/// `tx.preset`: the preset in use, A … D (or 1 … 4): PRESET mode. Why: the automation's switch (A/85 7.4).
fn set_preset_in_use(transmit: &mut TransmitConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(preset_value) = body.get(name).filter(|preset_value| !preset_value.is_null()) {
        let preset_index = match preset_value {
            Value::String(letter) if letter.len() == 1 && ("A"..="D").contains(&letter.to_ascii_uppercase().as_str()) => letter.to_ascii_uppercase().as_bytes()[0] - b'A',
            _ => preset_value.as_u64().filter(|preset_number| (1..=4).contains(preset_number)).ok_or("tx.preset: A … D")? as u8 - 1,
        };
        (transmit.agile, transmit.preset) = (false, Some(preset_index));
    }
    Ok(())
}

/// `tx.dialnorm`: it sets the preset in use in PRESET mode, else the fixed one; a whole setting (it has the presets, as
/// saved) sets the fixed one.
fn set_dialnorm(transmit: &mut TransmitConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = number(body, name, 1, 31)? {
        match transmit.preset.filter(|_| !body.contains_key("presets")) {
            Some(preset_index) => transmit.presets[preset_index as usize] = value as u8,
            None => transmit.dialnorm = value as u8,
        }
    }
    Ok(())
}

/// `rx.group`: the multicast group to join, or empty.
fn set_group(receive: &mut ReceiveConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = text(body, name, 15)? {
        if !(value.is_empty() || value.parse::<Ipv4Addr>().is_ok_and(|address| address.is_multicast())) { return Err("rx.group: empty or a multicast address".into()); }
        receive.group = value;
    }
    Ok(())
}

/// `rx.url`: the HTTP stream to play, or empty.
fn set_address(receive: &mut ReceiveConfiguration, body: &Map<String, Value>, name: &str) -> Result<(), String> {
    if let Some(value) = text(body, name, 512)? {
        if !(value.is_empty() || value.starts_with("http://") || value.starts_with("https://")) { return Err("rx.url: http:// or https://".into()); }
        // GET /api/codec shows the address without its login and key. A page that sends that text back changes nothing,
        // so the login stays; to take a login out, send an empty address first.
        let is_shown_form = !receive.url.is_empty() && value.eq_ignore_ascii_case(&plugin::url_safe(&receive.url));
        if !is_shown_form {
            receive.url = value;
        }
    }
    Ok(())
}

impl TransmitConfiguration {
    /// Applies the fields of a `tx` object, or gives the first error.
    ///
    /// Why: `apply` calls it on a copy, so an error part of the way through changes nothing.
    fn apply(&mut self, body: &Map<String, Value>) -> Result<(), String> {
        for (name, handler) in TRANSMIT_FIELDS {
            handler(self, body, name)?;
        }
        if self.on && self.host.is_empty() { return Err("tx.host: the far end, before ON".into()); }
        Ok(())
    }
}

impl ReceiveConfiguration {
    /// Applies the fields of an `rx` object, or gives the first error.
    ///
    /// Why: `apply` calls it on a copy, so an error part of the way through changes nothing.
    fn apply(&mut self, body: &Map<String, Value>) -> Result<(), String> {
        for (name, handler) in RECEIVE_FIELDS {
            handler(self, body, name)?;
        }
        if self.on && self.transport == Transport::Http && self.url.is_empty() { return Err("rx.url: the stream, before ON".into()); }
        Ok(())
    }
}

/// Applies POST /api/codec, saves, and gives the new status. Why: the face's keys and screens send it.
pub(crate) fn post(body: &Map<String, Value>) -> Result<Value, String> {
    let link_number = body.get("link").and_then(Value::as_u64).filter(|number| (1..=LINKS as u64).contains(number)).ok_or(format!("link: 1 … {LINKS}"))? as usize;
    let mut stopped = Vec::new();
    {
        let mut all = lock();
        let link = &mut all[link_number - 1];
        let next = apply(&link.configuration, body)?;
        if next.transmit != link.configuration.transmit {
            stopped.extend(link.transmit.take());
            *link.transmit_stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Stats::default();
        }
        if next.receive != link.configuration.receive || next.name != link.configuration.name {
            stopped.extend(link.receive.take());
            *link.receive_stats.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Stats::default();
        }
        link.configuration = next;
        store::save(&all.iter().map(|link| link.configuration.clone()).collect::<Vec<_>>());
    }
    // The old threads end outside the lock (an HTTP connect can take seconds); then the new ones start.
    drop(stopped);
    sync(&mut lock());
    Ok(status())
}

/// Gives the settings of link `link_number` (1 …) and whether its receive side has audio now (None: no such link).
///
/// Why: the signal path of `wbs-codec-rx-<n>` (plugin.rs hop) is told from the settings in use and the live lamp.
pub(crate) fn receive_now(link_number: usize) -> Option<(LinkConfiguration, bool)> {
    let all = lock();
    let link = all.get(link_number.checked_sub(1)?)?;
    let live = link.receive.is_some() && link.receive_stats.lock().is_ok_and(|stats| stats.live);
    Some((link.configuration.clone(), live))
}

/// Gives one device for each link that is on. Why: /api/plugins, IS-12 and the schematic list the links.
pub(crate) fn devices() -> Vec<wbs_plugin::Device> {
    lock()
        .iter()
        .enumerate()
        .filter(|(_, link)| link.configuration.transmit.on || link.configuration.receive.on)
        .map(|(link_index, link)| wbs_plugin::Device {
            id: format!("link{}", link_index + 1),
            label: format!("M429 CODEC LINK {}{}", link_index + 1, if link.configuration.name.is_empty() { String::new() } else { format!(" {}", link.configuration.name) }),
            kind: "codec-link".into(),
            on: link.transmit_stats.lock().is_ok_and(|stats| stats.live) || link.receive_stats.lock().is_ok_and(|stats| stats.live),
            writes: if link.configuration.receive.on { vec![link::receive_flow(link_index + 1)] } else { vec![] },
            reads: if link.configuration.transmit.on && !link.configuration.transmit.source.is_empty() { vec![link.configuration.transmit.source.clone()] } else { vec![] },
            endpoints: vec!["/api/codec".into()],
            extra: json!({"tx": format!("{} {} {}:{}", link.configuration.transmit.codec.name(), link.configuration.transmit.transport.name(), link.configuration.transmit.host, link.configuration.transmit.port),
                          "rx": format!("{} {} :{}", link.configuration.receive.codec.name(), link.configuration.receive.transport.name(), link.configuration.receive.port)}),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object_of(text: &str) -> Map<String, Value> {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn fields_are_checked_and_nothing_changes_on_an_error() {
        let first = LinkConfiguration::default_for(1);
        let ok = apply(&first, &object_of(r#"{"name": "remote1", "tx": {"codec": "mp3", "kbps": 128, "host": "codec.example", "port": 5004}, "rx": {"jitter_ms": 200}}"#)).unwrap();
        assert_eq!((ok.name.as_str(), ok.transmit.codec, ok.transmit.kbps, ok.transmit.host.as_str(), ok.receive.jitter_milliseconds), ("REMOTE1", Codec::Mp3, 128, "codec.example", 200));
        for bad in [
            r#"{"tx": {"kbps": 100}}"#,
            r#"{"tx": {"codec": "flac"}}"#,
            r#"{"tx": {"on": true}}"#,
            r#"{"tx": {"host": "a b"}}"#,
            r#"{"tx": {"mount": "live"}}"#,
            r#"{"rx": {"group": "10.0.0.1"}}"#,
            r#"{"rx": {"url": "ftp://x"}}"#,
            r#"{"rx": {"transport": "http", "on": true}}"#,
            r#"{"rx": {"port": 80}}"#,
            r#"{"name": "TOO LONG NAME"}"#,
        ] {
            assert!(apply(&first, &object_of(bad)).is_err(), "{bad}");
        }
    }

    /// Each field name alone, with the one saved value it changes and its refusal of a bad value: (side, name, value,
    /// bad value, refusal). The rows are in the order of the checks.
    const EACH_FIELD: [(&str, &str, &str, &str, &str); 22] = [
        ("tx", "on", "false", "1", "on: true or false"),
        ("tx", "src", r#""wbs-source""#, "1", "src: a text of up to 128 characters"),
        ("tx", "codec", r#""mp3""#, r#""wav""#, "tx.codec: opus, mp3, aac or ac3"),
        ("tx", "transport", r#""http""#, r#""tcp""#, "tx.transport: rtp or http"),
        ("tx", "kbps", "192", "31", "kbps: 32 … 320"),
        ("tx", "host", r#""codec.example""#, r#""a host""#, "tx.host: a name or an address"),
        ("tx", "tls", "true", "1", "tls: true or false"),
        ("tx", "port", "8000", "0", "port: 1 … 65535"),
        ("tx", "mount", r#""/studio""#, r#""studio""#, "tx.mount: starts with /"),
        ("tx", "password", r#""test-only""#, "1", "password: a text of up to 64 characters"),
        ("tx", "ttl", "32", "256", "ttl: 1 … 255"),
        ("tx", "dialmode", r#""agile""#, r#""auto""#, "tx.dialmode: fixed, preset or agile"),
        ("tx", "presets", "[20,21,22,23]", "[20]", "tx.presets: four dialnorms, A … D"),
        ("tx", "preset", r#""C""#, r#""E""#, "tx.preset: A … D"),
        ("tx", "dialnorm", "23", "32", "dialnorm: 1 … 31"),
        ("rx", "on", "true", "1", "on: true or false"),
        ("rx", "codec", r#""mp3""#, r#""wav""#, "rx.codec: opus, mp3, aac or ac3"),
        ("rx", "transport", r#""http""#, r#""tcp""#, "rx.transport: rtp or http"),
        ("rx", "port", "6000", "80", "port: 1024 … 65535"),
        ("rx", "group", r#""239.1.2.3""#, r#""10.0.0.1""#, "rx.group: empty or a multicast address"),
        ("rx", "url", r#""https://codec.example/live""#, r#""ftp://codec.example""#, "rx.url: http:// or https://"),
        ("rx", "jitter_ms", "500", "19", "jitter_ms: 20 … 2000"),
    ];

    #[test]
    fn each_field_name_changes_its_own_setting() {
        // Send ON needs a far end, so the start has one and ON is set to true here; every other row sets its own value.
        let first = apply(&LinkConfiguration::default_for(1), &object_of(r#"{"tx": {"host": "far.example"}}"#)).unwrap();
        for (side, name, value, _, _) in EACH_FIELD {
            let value = if (side, name) == ("tx", "on") { "true" } else { value };
            let next = apply(&first, &object_of(&format!(r#"{{"{side}": {{"{name}": {value}}}}}"#))).unwrap();
            let mut expected = store::to_json(&first);
            expected[side][name] = serde_json::from_str(value).unwrap();
            // The preset in use and AGILE are each a dialnorm mode too.
            match name {
                "preset" => expected[side]["dialmode"] = json!("preset"),
                "dialmode" => assert_eq!(expected[side]["preset"], Value::Null),
                _ => {}
            }
            assert_eq!(store::to_json(&next), expected, "{side}.{name}");
        }
    }

    #[test]
    fn each_field_name_has_its_refusal_and_its_place_in_the_order() {
        let first = LinkConfiguration::default_for(1);
        for (side, name, _, bad, refusal) in EACH_FIELD {
            let body = object_of(&format!(r#"{{"{side}": {{"{name}": {bad}}}}}"#));
            assert_eq!(apply(&first, &body).unwrap_err(), refusal, "{side}.{name}");
        }
        for pair in EACH_FIELD.windows(2) {
            let [(side, name, _, bad, refusal), (next_side, next_name, _, next_bad, _)] = pair else { unreachable!() };
            if side != next_side {
                continue;
            }
            let body = object_of(&format!(r#"{{"{side}": {{"{next_name}": {next_bad}, "{name}": {bad}}}}}"#));
            assert_eq!(apply(&first, &body).unwrap_err(), *refusal, "{side}.{name} before {next_name}");
        }
    }

    #[test]
    fn every_field_is_stored() {
        let body = object_of(
            r#"{"name": "REMOTE1",
                "tx": {"on": true, "src": "wbs-source", "codec": "ac3", "transport": "http", "kbps": 192, "host": "codec.example", "tls": true, "port": 8000,
                       "mount": "/studio", "password": "test-only", "ttl": 32, "dialnorm": 23, "dialmode": "preset", "presets": [20, 21, 22, 23], "preset": "C"},
                "rx": {"on": true, "codec": "mp3", "transport": "http", "port": 6000, "group": "239.1.2.3", "url": "https://codec.example/live", "jitter_ms": 500}}"#,
        );
        let next = apply(&LinkConfiguration::default_for(1), &body).unwrap();
        assert_eq!(store::to_json(&next), Value::Object(body));
    }

    #[test]
    fn each_refusal_names_the_field_in_the_order_of_the_checks() {
        let first = LinkConfiguration::default_for(1);
        for (bad, refusal) in [
            (r#"{"name": 1, "tx": 1}"#, "name: a text of up to 8 characters"),
            (r#"{"tx": 1, "rx": 1}"#, "tx: an object"),
            (r#"{"rx": 1}"#, "rx: an object"),
            (r#"{"tx": {"mount": "live"}, "rx": {"port": 80}}"#, "tx.mount: starts with /"),
            (r#"{"tx": {"on": true, "preset": "E"}}"#, "tx.preset: A … D"),
            (r#"{"tx": {"on": true}, "rx": {"port": 80}}"#, "tx.host: the far end, before ON"),
        ] {
            assert_eq!(apply(&first, &object_of(bad)).unwrap_err(), refusal, "{bad}");
        }
    }

    /// dialnorm FIXED, PRESET or AGILE (A/85 7.3, 7.4, 7.5); AGILE moves only once settled and out of ±2 decibels.
    #[test]
    fn dialnorm_fixed_preset_or_agile() {
        let first = LinkConfiguration::default_for(1);
        assert!(apply(&first, &object_of(r#"{"tx": {"dialmode": "AGILE"}}"#)).unwrap().transmit.agile);
        assert!(!apply(&first, &object_of(r#"{"tx": {"dialmode": "fixed"}}"#)).unwrap().transmit.agile);
        assert!(apply(&first, &object_of(r#"{"tx": {"dialmode": "auto"}}"#)).is_err());
        // PRESET (A/85 7.4): the automation picks A … D; dialnorm then sets the preset in use
        let preset_second = apply(&first, &object_of(r#"{"tx": {"preset": "B"}}"#)).unwrap();
        assert_eq!((preset_second.transmit.preset, preset_second.transmit.dialnorm_start(), preset_second.transmit.agile), (Some(1), 27, false));
        let dialnorm_changed = apply(&preset_second, &object_of(r#"{"tx": {"dialnorm": 26}}"#)).unwrap();
        assert_eq!((dialnorm_changed.transmit.presets, dialnorm_changed.transmit.dialnorm), ([24, 26, 21, 31], 24));
        let preset_fourth = apply(&dialnorm_changed, &object_of(r#"{"tx": {"preset": 4}}"#)).unwrap();
        assert_eq!(preset_fourth.transmit.dialnorm_start(), 31);
        assert_eq!(apply(&preset_fourth, &object_of(r#"{"tx": {"dialmode": "fixed"}}"#)).unwrap().transmit.dialnorm_start(), 24);
        assert!(apply(&first, &object_of(r#"{"tx": {"preset": "E"}}"#)).is_err());
        assert!(apply(&first, &object_of(r#"{"tx": {"presets": [24, 0, 21, 31]}}"#)).is_err());
        let saved = store::to_json(&preset_fourth);
        assert_eq!(apply(&first, saved.as_object().unwrap()).unwrap().transmit, preset_fourth.transmit, "saved and read back");
        use link::agile_next;
        assert_eq!(agile_next(24, Some(-27.4), 400), Some(27), "out of ±2 dB: it moves");
        assert_eq!(agile_next(24, Some(-25.9), 400), None, "within ±2 dB: it stays");
        assert_eq!(agile_next(24, Some(-30.0), 100), None, "not settled yet");
        assert_eq!(agile_next(24, None, 400), None);
        assert_eq!(agile_next(24, Some(-45.0), 400), Some(31));
    }

    #[test]
    fn tls_is_set_and_saved() {
        let first = LinkConfiguration::default_for(1);
        assert!(!first.transmit.tls);
        let secured = apply(&first, &object_of(r#"{"tx": {"transport": "http", "tls": true}}"#)).unwrap();
        assert!(secured.transmit.tls);
        assert_eq!(apply(&first, store::to_json(&secured).as_object().unwrap()).unwrap().transmit, secured.transmit);
        assert!(apply(&first, &object_of(r#"{"tx": {"tls": "yes"}}"#)).is_err());
    }

    #[test]
    fn the_status_never_gives_the_password() {
        let reply = status();
        assert_eq!(reply["links"].as_array().unwrap().len(), LINKS);
        assert!(reply["links"][0]["tx"].get("password").is_none());
        assert_eq!(reply["links"][0]["rx"]["flow"], "wbs-codec-rx-1");
        assert!(post(&object_of(r#"{"link": 0}"#)).is_err());
    }

    /// Link 9 only, off: the login and the key of its receive address stay in the settings and are not given.
    #[test]
    fn the_status_never_gives_the_login_of_a_receive_address() {
        let secret = "https://user:pw@radio.example:8000/live.mp3?key=secret";
        let reply = post(&object_of(&format!(r#"{{"link": 9, "rx": {{"url": "{secret}"}}}}"#))).unwrap();
        let receive = &reply["links"][LINKS - 2]["rx"];
        assert_eq!((receive["url"].as_str(), receive["has_login"].as_bool()), (Some("https://radio.example:8000/live.mp3"), Some(true)));
        assert!(!status().to_string().contains("pw@") && !status().to_string().contains("key=secret"));
        // The page sends the address back as it got it (in any case of letters): the login stays.
        post(&object_of(r#"{"link": 9, "rx": {"url": "https://RADIO.example:8000/live.mp3"}}"#)).unwrap();
        assert_eq!(store::load(LINKS)[LINKS - 2].receive.url, secret);
        // Another address takes its place, and an address with no login says so.
        let reply = post(&object_of(r#"{"link": 9, "rx": {"url": "https://radio.example:8000/other.mp3"}}"#)).unwrap();
        let receive = &reply["links"][LINKS - 2]["rx"];
        assert_eq!((receive["url"].as_str(), receive["has_login"].as_bool()), (Some("https://radio.example:8000/other.mp3"), Some(false)));
        assert_eq!(store::load(LINKS)[LINKS - 2].receive.url, "https://radio.example:8000/other.mp3");
        post(&object_of(r#"{"link": 9, "rx": {"url": ""}}"#)).unwrap();
    }

    /// Link 10 only, both sides off: nothing is sent and no thread starts. A test keeps its settings file in a folder of
    /// its own (wbs_log), so the file of a running Tap is not touched.
    #[test]
    fn a_post_is_applied_saved_and_answered() {
        let body = object_of(r#"{"link": 10, "name": "studio", "tx": {"host": "codec.example", "password": "test-only"}}"#);
        let reply = post(&body).unwrap();
        let link = &reply["links"][LINKS - 1];
        assert_eq!((link["name"].as_str(), link["tx"]["host"].as_str()), (Some("STUDIO"), Some("codec.example")));
        assert!(link["tx"].get("password").is_none());
        let saved = store::load(LINKS);
        assert_eq!((saved[LINKS - 1].name.as_str(), saved[LINKS - 1].transmit.password.as_str()), ("STUDIO", "test-only"));
    }
}
