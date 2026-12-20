// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The plugin that connects the M429 CODEC LINK to the Tap host: the route /api/codec, the devices and the signal
//! path of the receive flows.
//!
//! Why a separate file: the host contract (wbs_plugin::Plugin) is one job, apart from the links. Used by lib.rs
//! (plug() is re-exported) and by the Tap host, which calls plug().

use wbs_plugin::reply::{json_error, loads_obj};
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
        (path == "/api/codec").then(|| Ok(loads_obj(body).and_then(|d| crate::post(&d)).map_or_else(|e| json_error(400, &e), |v| json_reply(&v))))
    }
}

/// The application, as it declares itself (wbs_plugin::shape): its name, model, domain and the MXL flows it makes.
///
/// Why: the SDP and the NMOS senders tag each flow with its app, its domain and the domain's shape.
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
/// Why: user, 2026-12-19: "contract that all modules and DSP use the SDP addition mechanism to show flow and
/// construction of flow". `hop_in` does the work on the settings; the tests give their own.
fn hop(flow: &str) -> Option<wbs_plugin::path::Hop> {
    // Why the test first: the signal map (XTM #25) asks each lookup for every flow of the Tap.
    let n = flow.strip_prefix("wbs-codec-rx-")?.parse::<usize>().ok().filter(|n| (1..=crate::LINKS).contains(n))?;
    let (cfg, live) = crate::rx_now(n)?;
    hop_in(n, &cfg, live)
}

/// Gives the signal path of link `n`'s receive flow: the far end (codec, transport, port / group / URL), then the
/// decode, the jitter buffer and the clocked write. Idle when RECEIVE is off or no audio comes now.
///
/// Why: `hop` gives it the settings now. The tests give their own.
fn hop_in(n: usize, cfg: &crate::LinkCfg, live: bool) -> Option<wbs_plugin::path::Hop> {
    use crate::{Codec, Transport};
    use wbs_plugin::path::Hop;
    let rx = &cfg.rx;
    let module = if cfg.name.is_empty() { format!("M429 CODEC LINK {n}") } else { format!("M429 CODEC LINK {n} {}", cfg.name) };
    if !rx.on {
        return Some(Hop::new().step(format!("{module}: RECEIVE off")).idle());
    }
    let codec = rx.codec.name().to_uppercase();
    let (origin, decode) = match rx.transport {
        Transport::Rtp => {
            let at = if rx.group.is_empty() { format!("unicast UDP port {}", rx.port) } else { format!("multicast {}:{}", rx.group, rx.port) };
            let decode = match rx.codec {
                Codec::Opus => "Opus decode (libopus, lost packets concealed by FEC and PLC)".to_string(),
                _ => format!("{codec} decode (GStreamer child, a lost packet repeats the last)"),
            };
            (format!("{codec} over RTP from the far codec, {at}"), decode)
        }
        // An HTTP stream says its own codec: GStreamer decodebin finds it.
        Transport::Http => (format!("HTTP stream {}", url_safe(&rx.url)), "stream decode (GStreamer decodebin)".to_string()),
    };
    let frame_ms = rx.codec.frame() as f64 * 1000.0 / crate::link::RATE as f64;
    let h = Hop::new()
        .origin(origin)
        .step(format!("{module}: {decode}"))
        .step(format!("{module}: jitter buffer one {frame_ms:.1} ms frame + {} ms", rx.jitter_ms))
        .step(format!("{module}: clocked write, 48 kHz stereo, 5 ms steps (stops after 500 ms without audio)"));
    Some(if live { h } else { h.idle() })
}

/// Gives a stream URL without its user, password and query. Why: the SDP is public; a stream key must not show.
fn url_safe(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let path = if path.is_empty() { String::new() } else { format!("/{path}") };
    if scheme.is_empty() { format!("{host}{path}") } else { format!("{scheme}://{host}{path}") }
}

#[cfg(test)]
mod tests {
    use wbs_plugin::path::Input;
    use wbs_plugin::Plugin;

    #[test]
    fn hop_of_a_receiving_link() {
        let mut c = crate::LinkCfg::default_for(3);
        c.name = "REMOTE1".into();
        c.rx.on = true;
        c.rx.group = "239.1.2.3".into();
        let h = super::hop_in(3, &c, true).unwrap();
        assert!(!h.idle);
        assert_eq!(h.inputs, vec![Input::Origin(format!("OPUS over RTP from the far codec, multicast 239.1.2.3:{}", c.rx.port))]);
        assert_eq!(h.steps[0], "M429 CODEC LINK 3 REMOTE1: Opus decode (libopus, lost packets concealed by FEC and PLC)");
        assert_eq!(h.steps[1], "M429 CODEC LINK 3 REMOTE1: jitter buffer one 20.0 ms frame + 60 ms");
        assert_eq!(h.steps.len(), 3);
        // An HTTP stream: no password or key in the SDP.
        c.rx.transport = crate::Transport::Http;
        c.rx.url = "https://user:pw@radio.example:8000/live.mp3?key=secret".into();
        let h = super::hop_in(3, &c, true).unwrap();
        assert_eq!(h.inputs, vec![Input::Origin("HTTP stream https://radio.example:8000/live.mp3".into())]);
        assert_eq!(h.steps[0], "M429 CODEC LINK 3 REMOTE1: stream decode (GStreamer decodebin)");
    }

    #[test]
    fn hop_idle_when_off_or_silent_and_none_for_other_flows() {
        let mut c = crate::LinkCfg::default_for(1);
        let off = super::hop_in(1, &c, false).unwrap();
        assert!(off.idle && off.inputs.is_empty());
        assert_eq!(off.steps, vec!["M429 CODEC LINK 1: RECEIVE off"]);
        c.rx.on = true;
        let quiet = super::hop_in(1, &c, false).unwrap();
        assert!(quiet.idle && quiet.inputs.len() == 1, "on but no audio: the path stays, idle");
        for other in ["wbs-faders-master", "wbs-codec-rx-0", "wbs-codec-rx-11", "wbs-codec-rx-x", "wbs-codec-tx-1"] {
            assert!(super::hop(other).is_none(), "{other}");
        }
        assert!(super::hop("wbs-codec-rx-1").is_some());
    }

    #[test]
    fn routes() {
        let p = super::CodecPlugin;
        assert!(p.get("/api/codec", "").is_some());
        assert!(p.get("/api/other", "").is_none());
        assert!(p.post("/api/other", "{}").is_none());
        assert!(matches!(p.post("/api/codec", r#"{"link": 99}"#), Some(Ok(wbs_plugin::Reply::Json(400, _)))));
    }

    #[test]
    fn declares_itself() {
        wbs_plugin::shape::declare(&super::APP);
        let a = wbs_plugin::shape::app_of("wbs-codec-rx-3").expect("wbs-codec-rx-3 has its app");
        assert_eq!((a.name, a.domain), ("CODEC", wbs_plugin::shape::Domain::Moip));
    }
}
