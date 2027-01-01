// Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca).
//! The network of the codec links: RTP (Real-time Transport Protocol) over UDP (User Datagram Protocol) to one far address (unicast) or a group (multicast), and HTTP (HyperText Transfer Protocol): the
//! sender is a streaming-server source (HTTP PUT, the protocol of the common open-source streaming servers), the
//! receiver an HTTP GET of a stream URL (Uniform Resource Locator).
//!
//! Why a separate file: the sockets are one job, apart from the codecs (opus.rs, gst.rs) and the link (link.rs).

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Gives `bytes` in base64 (RFC 4648, with padding). Why: the HTTP source logs in with Basic authorization.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::new();
    for chunk in bytes.chunks(3) {
        let triple = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for position in 0..4 {
            encoded.push(if position <= chunk.len() { ALPHABET[(triple >> (18 - 6 * position) & 63) as usize] as char } else { '=' });
        }
    }
    encoded
}

/// A connection to a streaming server. Why: an HTTP source runs over TCP (Transmission Control Protocol) as it is, or
/// inside TLS (Transport Layer Security).
pub(crate) trait Connection: Read + Write + Send {}
impl<Stream: Read + Write + Send> Connection for Stream {}

/// Gives the TLS settings that trust the public certificate authorities (the Mozilla list). Why: an HTTPS (HyperText Transfer Protocol Secure) source must
/// know the server before it sends the password.
pub(crate) fn public_roots() -> Result<Arc<ClientConfig>, String> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    Ok(Arc::new(client_builder()?.with_root_certificates(roots).with_no_client_auth()))
}

/// Starts the TLS settings with the ring provider. Why: the Tap has more than one provider, so one must be named.
fn client_builder() -> Result<rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier>, String> {
    ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().map_err(|error| format!("TLS: {error}"))
}

/// Tells if `address` is this computer or a private network. Why: only there may a password go without TLS.
pub(crate) fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_loopback() || address.is_private() || address.is_link_local(),
        // fc00::/7 is the unique local range, fe80::/10 the link local range.
        IpAddr::V6(address) => address.is_loopback() || address.segments()[0] & 0xfe00 == 0xfc00 || address.segments()[0] & 0xffc0 == 0xfe80,
    }
}

/// Refuses to send a password without TLS to an address on the public internet.
///
/// Why: Basic authorization is only base64; anyone on the path reads it.
fn refuse_clear_password(address: IpAddr) -> Result<(), String> {
    if is_private(address) {
        Ok(())
    } else {
        Err(format!("{address}: plain HTTP would send the password in the clear over the internet: use HTTPS"))
    }
}

/// Gives the request that opens an HTTP source on a streaming server: PUT of `mount`, its type, and the login.
///
/// Why: the streaming servers take a source as an HTTP PUT with Basic authorization (user "source") and then the
/// stream as the body, with no length.
pub(crate) fn source_request(host: &str, mount: &str, password: &str, mime: &str, name: &str) -> String {
    format!(
        "PUT {mount} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Basic {}\r\nUser-Agent: Ward-Beck Codec Link\r\nContent-Type: {mime}\r\nIce-Public: 0\r\nIce-Name: {name}\r\nExpect: 100-continue\r\n\r\n",
        base64(format!("source:{password}").as_bytes())
    )
}

/// Where a sending link sends. Why: link.rs writes each packet (RTP) or chunk (HTTP) to it.
pub(crate) enum Sink {
    Udp(UdpSocket, SocketAddr),
    /// a multicast group, behind the send gate of the Tap (nothing goes out by a local only adapter, such as Wi-Fi)
    Group(wbs_net::GatedSocket, SocketAddr),
    Http(Box<dyn Connection>),
}

/// Gives the address of `host:port` (a name is looked up once). Why: the far end is often a name on the internet.
pub(crate) fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    (host, port).to_socket_addrs().map_err(|error| format!("{host}: {error}"))?.find(SocketAddr::is_ipv4).ok_or(format!("{host}: no IPv4 address"))
}

impl Sink {
    /// Opens a UDP socket for `host:port`; a multicast group gets `ttl` and leaves by the Tap's interface.
    /// Why: an RTP link sends from a socket of its own.
    pub(crate) fn udp(host: &str, port: u16, ttl: u32) -> Result<Sink, String> {
        let to = resolve(host, port)?;
        let multicast = matches!(to.ip(), IpAddr::V4(address) if address.is_multicast());
        let bind = if multicast { wbs_net::host_ip_version_4() } else { Ipv4Addr::UNSPECIFIED };
        let socket = UdpSocket::bind((bind, 0)).map_err(|error| format!("UDP: {error}"))?;
        if multicast {
            let _ = socket.set_multicast_ttl_v4(ttl);
            return Ok(Sink::Group(wbs_net::GatedSocket::bound_to(socket.into(), bind), to));
        }
        Ok(Sink::Udp(socket, to))
    }

    /// Opens the HTTP source: connects (inside TLS when `security` is given), sends the PUT, and waits for 100 or
    /// 200. Why: see `source_request`. Without TLS, a password goes only to this computer or a private network.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn http(host: &str, port: u16, mount: &str, password: &str, mime: &str, name: &str, security: Option<Arc<ClientConfig>>) -> Result<Sink, String> {
        let to = resolve(host, port)?;
        if security.is_none() && !password.is_empty() {
            refuse_clear_password(to.ip())?;
        }
        let socket = TcpStream::connect_timeout(&to, Duration::from_secs(5)).map_err(|error| format!("{host}:{port}: {error}"))?;
        socket.set_write_timeout(Some(Duration::from_secs(2))).ok();
        socket.set_read_timeout(Some(Duration::from_secs(5))).ok();
        socket.set_nodelay(true).ok();
        let mut stream: Box<dyn Connection> = match security {
            Some(settings) => {
                let server = ServerName::try_from(host.to_string()).map_err(|error| format!("{host}: {error}"))?;
                let session = ClientConnection::new(settings, server).map_err(|error| format!("TLS: {error}"))?;
                Box::new(StreamOwned::new(session, socket))
            }
            None => Box::new(socket),
        };
        // Why: with TLS, the first write does the handshake, so no request leaves before the certificate is checked.
        stream.write_all(source_request(host, mount, password, mime, name).as_bytes()).and_then(|()| stream.flush()).map_err(|error| format!("{host}:{port}: {error}"))?;
        let mut head = [0u8; 512];
        let byte_count = stream.read(&mut head).map_err(|error| format!("the server did not answer: {error}"))?;
        let line = String::from_utf8_lossy(&head[..byte_count]).lines().next().unwrap_or("").to_string();
        if !(line.contains(" 100") || line.contains(" 200")) {
            return Err(format!("the server: {line}"));
        }
        Ok(Sink::Http(stream))
    }

    /// Sends one packet or chunk. Why: link.rs calls it for each; an error ends an HTTP source (it opens again).
    pub(crate) fn send(&mut self, packet: &[u8]) -> Result<(), String> {
        match self {
            Sink::Udp(socket, to) => socket.send_to(packet, *to).map(|_| ()).map_err(|error| error.to_string()),
            Sink::Group(socket, to) => socket.send_to(packet, *to).map(|_| ()).map_err(|error| error.to_string()),
            Sink::Http(stream) => stream.write_all(packet).and_then(|()| stream.flush()).map_err(|error| error.to_string()),
        }
    }
}

/// Gives the address that the receiver binds: 127.0.0.1 in the profile Local only, else the multicast group, else every
/// interface. Why: Local only hears no other computer (Ward-Beck-Audio-Tap#115). A socket on the group takes no packet
/// that somebody sends straight to the port, and none of another group. Windows cannot bind a group.
fn receive_address(loopback_only: bool, group: Option<Ipv4Addr>) -> Ipv4Addr {
    match group {
        _ if loopback_only => Ipv4Addr::LOCALHOST,
        Some(group_address) if cfg!(unix) => group_address,
        _ => Ipv4Addr::UNSPECIFIED,
    }
}

/// The most packets (or parts of a stream) that wait for the decoder. Why: every machine that reaches the port can send, and
/// faster than the decoder works. What waits is memory.
pub(crate) const MOST_WAITING: usize = 1024;

/// Hands a packet to the decoder, or drops it while MOST_WAITING wait. Gives false when the link ended.
/// Why: see `MOST_WAITING`. A lost packet is concealed like one that the network lost.
fn hand_over(out: &SyncSender<(Vec<u8>, Instant)>, packet: &[u8]) -> bool {
    !matches!(out.try_send((packet.to_vec(), Instant::now())), Err(TrySendError::Disconnected(_)))
}

/// Receives RTP on `port` (and joins `group` when it is a multicast address) until `stop`; each packet goes to
/// `out` with its arrival time. Why: link.rs reads them on its own thread, and the socket never blocks the stop.
pub(crate) fn udp_source(port: u16, group: Option<Ipv4Addr>, out: SyncSender<(Vec<u8>, Instant)>, stop: Arc<AtomicBool>) -> Result<(), String> {
    let bind = receive_address(wbs_common::profile::gates().loopback_only, group);
    let socket = UdpSocket::bind((bind, port)).map_err(|error| format!("UDP port {port}: {error}"))?;
    if let Some(group_address) = group {
        // the gate of each multicast join of the Tap: Local only joins nothing, and nothing joins on a local only adapter
        let host = wbs_net::host_ip_version_4();
        if let Some(refusal) = wbs_net::refuse_join_on_address(group_address, host) {
            return Err(format!("join {group_address}: {refusal}"));
        }
        socket.join_multicast_v4(&group_address, &host).map_err(|error| format!("join {group_address}: {error}"))?;
    }
    socket.set_read_timeout(Some(Duration::from_millis(100))).ok();
    wbs_common::spawn_named("codec-udp-rx", move || {
        let mut buffer = vec![0u8; 65536];
        while !stop.load(Ordering::Relaxed) {
            if let Ok((byte_count, _)) = socket.recv_from(&mut buffer) {
                if !hand_over(&out, &buffer[..byte_count]) {
                    break;
                }
            }
        }
    });
    Ok(())
}

/// Tells if `url` is plain HTTP with a user or password in it. Why: the reader sends them as Basic authorization.
fn has_clear_login(url: &str) -> bool {
    url.split_once("://").is_some_and(|(scheme, rest)| scheme.eq_ignore_ascii_case("http") && rest.split(['/', '?', '#']).next().is_some_and(|authority| authority.contains('@')))
}

/// Looks up `host_and_port` and gives only private addresses, or the reason for the refusal. Why: a plain HTTP URL with
/// a login must not send it over the internet (see `refuse_clear_password`).
fn private_addresses(host_and_port: &str) -> std::io::Result<Vec<SocketAddr>> {
    let addresses: Vec<SocketAddr> = host_and_port.to_socket_addrs()?.collect();
    for address in &addresses {
        refuse_clear_password(address.ip()).map_err(|reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason))?;
    }
    Ok(addresses)
}

/// Reads the HTTP stream at `url` until `stop`, in chunks to `out`; a broken stream opens again after 2 s, and each
/// error goes to `last_error`. While MOST_WAITING parts wait, it does not read on. Why: a station's stream or a far codec's HTTP output is one endless GET.
pub(crate) fn http_source(url: String, out: SyncSender<(Vec<u8>, Instant)>, stop: Arc<AtomicBool>, last_error: Arc<std::sync::Mutex<String>>) {
    wbs_common::spawn_named("codec-http-rx", move || {
        let builder = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).timeout_read(Duration::from_secs(5));
        let agent = if has_clear_login(&url) { builder.resolver(private_addresses).build() } else { builder.build() };
        while !stop.load(Ordering::Relaxed) {
            match agent.get(&url).call() {
                Ok(response) => {
                    last_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
                    let mut rd = response.into_reader();
                    let mut buffer = vec![0u8; 8192];
                    while !stop.load(Ordering::Relaxed) {
                        match rd.read(&mut buffer) {
                            Ok(0) | Err(_) => break,
                            Ok(byte_count) => {
                                if out.send((buffer[..byte_count].to_vec(), Instant::now())).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
                Err(error) => *last_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = crate::plugin::without_login(&format!("{url}: {error}"), &url),
            }
            for _ in 0..20 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sender that is faster than the decoder fills the queue up to its limit only.
    #[test]
    fn the_queue_of_packets_has_an_end() {
        let (sender, receiver) = std::sync::mpsc::sync_channel(MOST_WAITING);
        for _ in 0..MOST_WAITING * 3 {
            assert!(hand_over(&sender, b"packet"));
        }
        assert_eq!(receiver.try_iter().count(), MOST_WAITING);
        drop(receiver);
        assert!(!hand_over(&sender, b"packet"), "the link ended");
    }

    #[test]
    fn local_only_receives_on_this_computer_only() {
        let group = Ipv4Addr::new(239, 1, 2, 3);
        assert_eq!(receive_address(true, None), Ipv4Addr::LOCALHOST);
        assert_eq!(receive_address(true, Some(group)), Ipv4Addr::LOCALHOST);
        assert_eq!(receive_address(false, None), Ipv4Addr::UNSPECIFIED);
        // a packet sent straight to the port is not of the group
        assert_eq!(receive_address(false, Some(group)), if cfg!(unix) { group } else { Ipv4Addr::UNSPECIFIED });
    }

    #[test]
    fn base64_of_rfc4648() {
        for (input, expected) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
    }

    #[test]
    fn the_source_request_logs_in_as_source() {
        let request = source_request("radio.example", "/live.mp3", "hackme", "audio/mpeg", "LINK 1");
        assert!(request.starts_with("PUT /live.mp3 HTTP/1.1\r\n"));
        assert!(request.contains(&format!("Authorization: Basic {}\r\n", base64(b"source:hackme"))));
        assert!(request.contains("Content-Type: audio/mpeg\r\n") && request.ends_with("\r\n\r\n"));
    }

    #[test]
    fn an_http_source_streams_to_a_server() {
        // A server on this machine that answers 200 and keeps what it gets.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = std::thread::spawn(move || {
            let (mut connection, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 1024];
            let byte_count = connection.read(&mut request).unwrap();
            connection.write_all(b"HTTP/1.0 200 OK\r\n\r\n").unwrap();
            let mut body = Vec::new();
            connection.read_to_end(&mut body).unwrap();
            (String::from_utf8_lossy(&request[..byte_count]).to_string(), body)
        });
        let mut sink = Sink::http("127.0.0.1", port, "/m", "pw", "audio/mpeg", "L1", None).unwrap();
        sink.send(b"frame1").unwrap();
        sink.send(b"frame2").unwrap();
        drop(sink);
        let (request, body) = got.join().unwrap();
        assert!(request.starts_with("PUT /m "));
        assert_eq!(body, b"frame1frame2");
    }

    #[test]
    fn a_password_never_goes_in_the_clear_to_the_internet() {
        // 192.0.2.1 is a documentation address (RFC 5737): it counts as public, and nothing is sent to it.
        let refused = Sink::http("192.0.2.1", 8000, "/m", "pw", "audio/mpeg", "L1", None).err().unwrap();
        assert!(refused.contains("use HTTPS"), "{refused}");
        for address in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.9", "169.254.3.4", "::1", "fd00::1", "fe80::1"] {
            assert!(is_private(address.parse().unwrap()), "{address}");
        }
        for address in ["8.8.8.8", "192.0.2.1", "172.32.0.1", "2001:db8::1"] {
            assert!(!is_private(address.parse().unwrap()), "{address}");
        }
        assert!(has_clear_login("http://user:word@radio.example/live") && has_clear_login("HTTP://user@radio.example"));
        assert!(!has_clear_login("https://user:word@radio.example/live") && !has_clear_login("http://radio.example/a@b"));
        assert!(private_addresses("192.0.2.1:80").is_err() && private_addresses("127.0.0.1:80").is_ok());
    }

    #[test]
    fn an_https_source_checks_the_certificate_and_encrypts() {
        let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
        let certificate = certified.cert.der().clone();
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into());
        let server = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![certificate.clone()], key)
                .unwrap(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // The first connection fails in the handshake; the second is served and gives what it got.
        let got = std::thread::spawn(move || {
            let mut received = Vec::new();
            for _ in 0..2 {
                let (socket, _) = listener.accept().unwrap();
                let mut stream = StreamOwned::new(rustls::ServerConnection::new(server.clone()).unwrap(), socket);
                let mut request = vec![0u8; 1024];
                let Ok(byte_count) = stream.read(&mut request) else { continue };
                received.extend_from_slice(&request[..byte_count]);
                stream.write_all(b"HTTP/1.0 200 OK\r\n\r\n").unwrap();
                stream.flush().unwrap();
                // The end of the source has no TLS closing message, so the read ends with an error after the data.
                let _ = stream.read_to_end(&mut received);
            }
            String::from_utf8_lossy(&received).to_string()
        });
        // The public certificate authorities did not sign this certificate: no request may leave.
        assert!(Sink::http("127.0.0.1", port, "/m", "pw", "audio/mpeg", "L1", Some(public_roots().unwrap())).is_err());
        let mut roots = rustls::RootCertStore::empty();
        roots.add(certificate).unwrap();
        let trusted = Arc::new(client_builder().unwrap().with_root_certificates(roots).with_no_client_auth());
        let mut sink = Sink::http("127.0.0.1", port, "/m", "pw", "audio/mpeg", "L1", Some(trusted)).unwrap();
        sink.send(b"frame1").unwrap();
        drop(sink);
        let received = got.join().unwrap();
        assert!(received.starts_with("PUT /m ") && received.ends_with("frame1"), "{received}");
    }
}
