// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The plugin that connects the M429 CODEC LINK to the Tap host: the route /api/codec, the devices and the signal
//! path of the receive flows.
//!
//! Why a separate file: the host contract (wbs_plugin::Plugin) is one job, apart from the links. Used by lib.rs
//! (plug() is re-exported) and by the Tap host, which calls plug().

use wbs_plugin::reply::{json_error, loads_object};
use wbs_plugin::{json_reply, Plugin, RouteResult};

/// The CODEC LINK plugin. Why: the host calls its methods for each request and at the start.
struct CodecPlugin;

impl Plugin for CodecPlugin {
    wbs_plugin::endpoints!();
    fn name(&self) -> &'static str {
        "codec"
    }
    fn devices(&self) -> Vec<wbs_plugin::Device> {
        crate::devices()
    }
    fn get(&self, path: &str, _query: &str) -> Option<RouteResult> {
        (path == "/api/codec").then(|| Ok(json_reply(&crate::status())))
    }
    fn post(&self, path: &str, body: &str) -> Option<RouteResult> {
        // A refused change answers 400 with its reason (the face shows it), not 500.
        (path == "/api/codec").then(|| Ok(loads_object(body).and_then(|body| crate::post(&body)).map_or_else(|error| json_error(400, &error), |reply| json_reply(&reply))))
    }
}

/// The application, as it declares itself (wbs_plugin::shape): its name, model, domain and the MXL (Media eXchange Layer) flows it makes.
///
/// Why: the SDP (Session Description Protocol) and the NMOS (Networked Media Open Specifications) senders tag each flow with its app, its domain and the domain's shape.
pub static APP: wbs_plugin::shape::App = wbs_plugin::shape::App { name: "CODEC", model: "M429", domain: wbs_plugin::shape::Domain::Moip, flows: &["wbs-codec-rx-"] };

/// Registers the CODEC LINK plugin and its signal path, and starts the links that codec.json has on.
///
/// Why: the Tap host calls it once at the start. Without it, /api/codec does not exist.
pub fn plug() {
    wbs_plugin::shape::declare(&APP);
    wbs_plugin::register(&CodecPlugin);
    wbs_plugin::path::provide(hop);
    crate::start();
}

/// Gives the signal path of a receive flow `wbs-codec-rx-<n>` (wbs_plugin::path) from the settings in use now.
///
/// Why: user, 2026-12-19: "contract that all modules and DSP (Digital Signal Processing) use the SDP addition mechanism to show flow and
/// construction of flow". `hop_in` does the work on the settings; the tests give their own.
fn hop(flow: &str) -> Option<wbs_plugin::path::Hop> {
    // Why the test first: the signal map (XTM (Ward-Beck XTM console) #25) asks each lookup for every flow of the Tap.
    let link_number = flow.strip_prefix("wbs-codec-rx-")?.parse::<usize>().ok().filter(|number| (1..=crate::LINKS).contains(number))?;
    let (configuration, live) = crate::receive_now(link_number)?;
    hop_in(link_number, &configuration, live)
}

/// Gives the signal path of link `link_number`'s receive flow: the far end (codec, transport, port / group / URL (Uniform Resource Locator)), then the
/// decode, the jitter buffer and the clocked write. Idle when RECEIVE is off or no audio comes now.
///
/// Why: `hop` gives it the settings now. The tests give their own.
fn hop_in(link_number: usize, configuration: &crate::LinkConfiguration, live: bool) -> Option<wbs_plugin::path::Hop> {
    use crate::{Codec, Transport};
    use wbs_plugin::path::Hop;
    let receive = &configuration.receive;
    let module = if configuration.name.is_empty() { format!("M429 CODEC LINK {link_number}") } else { format!("M429 CODEC LINK {link_number} {}", configuration.name) };
    if !receive.on {
        return Some(Hop::new().step(format!("{module}: RECEIVE off")).idle());
    }
    let codec = receive.codec.name().to_uppercase();
    let (origin, decode) = match receive.transport {
        Transport::Rtp => {
            let at = if receive.group.is_empty() { format!("unicast UDP port {}", receive.port) } else { format!("multicast {}:{}", receive.group, receive.port) };
            let decode = match receive.codec {
                Codec::Opus => "Opus decode (libopus, lost packets concealed by FEC and PLC)".to_string(),
                _ => format!("{codec} decode (GStreamer child, a lost packet repeats the last)"),
            };
            (format!("{codec} over RTP from the far codec, {at}"), decode)
        }
        // An HTTP (HyperText Transfer Protocol) stream says its own codec: GStreamer decodebin finds it.
        Transport::Http => (format!("HTTP stream {}", url_safe(&receive.url)), "stream decode (GStreamer decodebin)".to_string()),
    };
    let frame_milliseconds = receive.codec.frame() as f64 * 1000.0 / crate::link::RATE as f64;
    let hop = Hop::new()
        .origin(origin)
        .step(format!("{module}: {decode}"))
        .step(format!("{module}: jitter buffer one {frame_milliseconds:.1} ms frame + {} ms", receive.jitter_milliseconds))
        .step(format!("{module}: clocked write, 48 kHz stereo, 5 ms steps (stops after 500 ms without audio)"));
    Some(if live { hop } else { hop.idle() })
}

/// Gives a stream URL without its user, password and query. Why: the SDP is public, and so are GET /api/codec and an
/// error text; a login or a stream key must not show.
pub(crate) fn url_safe(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(host_part, path_part)| (host_part, path_part));
    let host = host.rsplit_once('@').map_or(host, |(_, host_name)| host_name);
    let path = if path.is_empty() { String::new() } else { format!("/{path}") };
    if scheme.is_empty() { format!("{host}{path}") } else { format!("{scheme}://{host}{path}") }
}

/// Gives `text` without the login and the key of `url`: the whole URL becomes its safe form, and what is left of its
/// login or its query is taken out. Why: the HTTP reader names the URL in its errors, and GET /api/codec shows them.
pub(crate) fn without_login(text: &str, url: &str) -> String {
    let mut clean = text.replace(url, &url_safe(url));
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let login = authority.rsplit_once('@').map_or("", |(login, _)| login);
    let query = rest.split_once('?').map_or("", |(_, query)| query);
    for secret in [login, query].into_iter().chain(login.split(':')).filter(|secret| !secret.is_empty()) {
        clean = clean.replace(secret, "…");
    }
    clean
}

#[cfg(test)]
mod tests {
    use wbs_plugin::path::Input;
    use wbs_plugin::Plugin;

    #[test]
    fn hop_of_a_receiving_link() {
        let mut configuration = crate::LinkConfiguration::default_for(3);
        configuration.name = "REMOTE1".into();
        configuration.receive.on = true;
        configuration.receive.group = "239.1.2.3".into();
        let hop = super::hop_in(3, &configuration, true).unwrap();
        assert!(!hop.idle);
        assert_eq!(hop.inputs, vec![Input::Origin(format!("OPUS over RTP from the far codec, multicast 239.1.2.3:{}", configuration.receive.port))]);
        assert_eq!(hop.steps[0], "M429 CODEC LINK 3 REMOTE1: Opus decode (libopus, lost packets concealed by FEC and PLC)");
        assert_eq!(hop.steps[1], "M429 CODEC LINK 3 REMOTE1: jitter buffer one 20.0 ms frame + 60 ms");
        assert_eq!(hop.steps.len(), 3);
        // An HTTP stream: no password or key in the SDP.
        configuration.receive.transport = crate::Transport::Http;
        configuration.receive.url = "https://user:pw@radio.example:8000/live.mp3?key=secret".into();
        let hop = super::hop_in(3, &configuration, true).unwrap();
        assert_eq!(hop.inputs, vec![Input::Origin("HTTP stream https://radio.example:8000/live.mp3".into())]);
        assert_eq!(hop.steps[0], "M429 CODEC LINK 3 REMOTE1: stream decode (GStreamer decodebin)");
    }

    #[test]
    fn an_error_text_loses_the_login_and_the_key() {
        let url = "https://user:pw@radio.example:8000/live.mp3?key=secret";
        assert_eq!(super::without_login(&format!("{url}: status code 401"), url), "https://radio.example:8000/live.mp3: status code 401");
        // The reader can write the address in another form: the login and the key still go.
        let clean = super::without_login("https://user:pw@radio.example:8000/live.mp3?key=secret&x=1: refused for user", url);
        assert!(!clean.contains("pw") && !clean.contains("secret") && !clean.contains("user"), "{clean}");
        assert_eq!(super::without_login("radio.example: no route", "http://radio.example/live"), "radio.example: no route");
    }

    #[test]
    fn hop_idle_when_off_or_silent_and_none_for_other_flows() {
        let mut configuration = crate::LinkConfiguration::default_for(1);
        let off = super::hop_in(1, &configuration, false).unwrap();
        assert!(off.idle && off.inputs.is_empty());
        assert_eq!(off.steps, vec!["M429 CODEC LINK 1: RECEIVE off"]);
        configuration.receive.on = true;
        let quiet = super::hop_in(1, &configuration, false).unwrap();
        assert!(quiet.idle && quiet.inputs.len() == 1, "on but no audio: the path stays, idle");
        for other in ["wbs-faders-master", "wbs-codec-rx-0", "wbs-codec-rx-11", "wbs-codec-rx-x", "wbs-codec-tx-1"] {
            assert!(super::hop(other).is_none(), "{other}");
        }
        assert!(super::hop("wbs-codec-rx-1").is_some());
    }

    #[test]
    fn routes() {
        let plugin = super::CodecPlugin;
        assert!(plugin.get("/api/codec", "").is_some());
        assert!(plugin.get("/api/other", "").is_none());
        assert!(plugin.post("/api/other", "{}").is_none());
        assert!(matches!(plugin.post("/api/codec", r#"{"link": 99}"#), Some(Ok(wbs_plugin::Reply::Json(400, _)))));
    }

    #[test]
    fn declares_itself() {
        wbs_plugin::shape::declare(&super::APP);
        let app = wbs_plugin::shape::app_of("wbs-codec-rx-3").expect("wbs-codec-rx-3 has its app");
        assert_eq!((app.name, app.domain), ("CODEC", wbs_plugin::shape::Domain::Moip));
    }
}
