// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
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
