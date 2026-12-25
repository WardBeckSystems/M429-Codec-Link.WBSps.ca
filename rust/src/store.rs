// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The settings of the codec links in codec.json, beside the Tap log.
//!
//! Why a separate file: the settings file is one job, apart from the API (Application Programming Interface, lib.rs). lib.rs calls `load` once and
//! `save` after each POST.

use crate::link::LinkConfiguration;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::Path;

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
               "host": link.transmit.host, "tls": link.transmit.tls, "port": link.transmit.port, "mount": link.transmit.mount, "password": link.transmit.password, "ttl": link.transmit.ttl, "dialnorm": link.transmit.dialnorm,
               "dialmode": if link.transmit.agile { "agile" } else if link.transmit.preset.is_some() { "preset" } else { "fixed" },
               "presets": link.transmit.presets, "preset": link.transmit.preset.map(|preset_index| ((b'A' + preset_index) as char).to_string())},
        "rx": {"on": link.receive.on, "codec": link.receive.codec.name(), "transport": link.receive.transport.name(), "port": link.receive.port, "group": link.receive.group,
               "url": link.receive.url, "jitter_ms": link.receive.jitter_milliseconds},
    })
}

/// Reads the settings of `links` links from codec.json; a missing or bad link gets its default (each field is
/// checked as a POST would be). Why: the links must stay after a restart of the Tap.
pub(crate) fn load(links: usize) -> Vec<LinkConfiguration> {
    // Why: a codec.json of an earlier version has the default file mode, and it holds the passwords.
    restrict(&save_path());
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
    if let Err(error) = write_private(&save_path(), &saved.to_string()) {
        wbs_log::warn("CODEC", &format!("save {}: {error}", save_path().display()));
    }
}

/// Lets only the owner read and write `path` (mode 0600). Why: codec.json holds the source passwords. Windows has no
/// file mode: there the folder of the user's profile keeps other users out.
fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Writes `contents` to a new file that only the owner can read, then puts it in the place of `path`.
///
/// Why: the passwords must not be readable by another user at any moment, also not between a write and a change of the
/// mode; and a stop in the middle of a write keeps the old file.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    let temporary = path.with_extension("json.new");
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&temporary)?.write_all(contents.as_bytes())?;
    std::fs::rename(&temporary, path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_settings_file_is_for_the_owner_only() {
        let folder = std::env::temp_dir().join(format!("wbs-codec-store-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("codec.json");
        // A file of an earlier version: everyone can read it.
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        restrict(&path);
        assert_eq!(mode_of(&path), 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&path, "new").unwrap();
        assert_eq!((mode_of(&path), std::fs::read_to_string(&path).unwrap().as_str()), (0o600, "new"));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
