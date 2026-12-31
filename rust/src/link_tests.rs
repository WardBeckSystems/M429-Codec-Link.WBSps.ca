// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The tests of link.rs.

use super::*;

/// A decoder program that ended starts again, and not before its time. It needs GStreamer on this computer.
#[test]
fn a_decoder_that_ended_starts_again() {
    if !wbs_common::which("gst-launch-1.0") {
        return;
    }
    let mut core = ReceiveCore::new(Codec::Mp3, Transport::Http, "TEST").unwrap();
    let ReceiveDecoder::Gstreamer(child) = &mut core.decoder else { panic!("an HTTP link decodes with GStreamer") };
    // the end of its input ends the program
    child.stdin.take();
    let until = Instant::now() + Duration::from_secs(20);
    while core.gstreamer_error().is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!core.gstreamer_error().is_empty(), "the program ended");
    let started = core.started;
    assert!(!core.start_again(started + AGAIN / 2) && !core.gstreamer_error().is_empty());
    assert!(core.start_again(started + AGAIN));
    assert!(core.gstreamer_error().is_empty() && core.push(b"more", Instant::now()).is_ok());
    assert!(!core.start_again(started + AGAIN * 3), "it runs");
}

#[test]
fn names_round_trip() {
    for codec in [Codec::Opus, Codec::Mp3, Codec::Aac, Codec::Ac3] {
        assert_eq!(Codec::parse(codec.name()), Some(codec));
    }
    assert_eq!(Transport::parse("http"), Some(Transport::Http));
    assert_eq!(Codec::parse("flac"), None);
    assert_eq!(receive_flow(3), "wbs-codec-rx-3");
    assert_eq!(LinkConfiguration::default_for(1).receive.port, 5200);
    assert_eq!(LinkConfiguration::default_for(10).transmit.port, 5218);
    assert_eq!(planar(&[1.0, 2.0, 3.0, 4.0]), vec![vec![1.0, 3.0], vec![2.0, 4.0]]);
}
