// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The settings of the codec links in codec.json, beside the Tap log.
//!
//! Why a separate file: the settings file is one job, apart from the API (Application Programming Interface, lib.rs). lib.rs calls `load` once and
//! `save` after each POST.

use crate::link::LinkConfiguration;
use serde_json::{json, Map, Value};

/// Gives the path of codec.json: beside the Tap log. Why: each Tap setting file is in the same folder as the log.
fn save_path() -> std::path::PathBuf {
    wbs_log::log_path().with_file_name("codec.json")
}

/// Gives a link's settings as JSON (JavaScript Object Notation), the password included. Why: `save` writes it; GET /api/codec leaves the
/// password out (lib.rs).
pub(crate) fn to_json(link: &LinkConfiguration) -> Value {
    json!({
        "name": link.name,
        "tx": {"on": link.transmit.on, "src": link.transmit.source, "codec": link.transmit.codec.name(), "transport": link.transmit.transport.name(), "kbps": link.transmit.kbps,
               "host": link.transmit.host, "port": link.transmit.port, "mount": link.transmit.mount, "password": link.transmit.password, "ttl": link.transmit.ttl, "dialnorm": link.transmit.dialnorm,
               "dialmode": if link.transmit.agile { "agile" } else if link.transmit.preset.is_some() { "preset" } else { "fixed" },
               "presets": link.transmit.presets, "preset": link.transmit.preset.map(|preset_index| ((b'A' + preset_index) as char).to_string())},
        "rx": {"on": link.receive.on, "codec": link.receive.codec.name(), "transport": link.receive.transport.name(), "port": link.receive.port, "group": link.receive.group,
               "url": link.receive.url, "jitter_ms": link.receive.jitter_milliseconds},
    })
}

/// Reads the settings of `links` links from codec.json; a missing or bad link gets its default (each field is
/// checked as a POST would be). Why: the links must stay after a restart of the Tap.
pub(crate) fn load(links: usize) -> Vec<LinkConfiguration> {
    let saved = std::fs::read_to_string(save_path()).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
    (1..=links)
        .map(|link_number| {
            let mut link = LinkConfiguration::default_for(link_number);
            if let Some(saved_link) = saved["links"].get(link_number - 1).and_then(Value::as_object) {
                let mut settings: Map<String, Value> = saved_link.clone();
                settings.insert("link".into(), json!(link_number));
                if let Ok(next) = crate::apply(&link, &settings) {
                    link = next;
                }
            }
            link
        })
        .collect()
}

/// Writes every link's settings to codec.json. Why: `load` reads them back. A write error is ignored.
pub(crate) fn save(all: &[LinkConfiguration]) {
    let saved = json!({"links": all.iter().map(to_json).collect::<Vec<_>>()});
    let _ = std::fs::write(save_path(), saved.to_string());
}
