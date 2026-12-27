//! Tests that need access to internals: slow connections and certificates.

#[path = "../../recadra-encoding/tests/common/mod.rs"]
mod media;
#[path = "../tests/common/server.rs"]
#[allow(dead_code, reason = "shared by several tests")]
mod server;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use media::{Clip, audio_config, picture, setup, video_config};
use parking_lot::Mutex;
use recadra_core::{FrameRate, Result, Size};
use recadra_encoding::{Outcome, PacketSink, Session, SessionConfig, StreamInfo};
use recadra_ffmpeg::Packet;
use recadra_project::{AudioCodec, ReconnectSettings};
use rustls::pki_types::PrivateKeyDer;
use server::{Behaviour, Channel, Server};

use crate::connection::{Link, Next, mark_live};
use crate::{ServerAddress, StreamKey, StreamSink};

const SIZE: Size = Size::new(640, 360);
const FPS: FrameRate = FrameRate::whole(30);

type Packets = Arc<Mutex<Vec<(Packet, usize)>>>;

struct Collect(Packets);

impl PacketSink for Collect {
    fn start(&mut self, _: Vec<StreamInfo>, _: Arc<AtomicBool>) -> Result<()> {
        Ok(())
    }

    fn write(&mut self, packet: Packet, stream: usize) -> Result<()> {
        self.0.lock().push((packet, stream));
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Encodes `frames` pictures with sound into `sink`. Flashes cause additional keyframes.
fn encode(sink: Box<dyn PacketSink>, frames: u64, flashes: bool) -> Result<()> {
    setup();
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let config = SessionConfig {
        name: "test",
        video: video_config(&["libopenh264"], FPS, SIZE),
        audio: Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
    };
    let session = Session::open(config, sink, |_| {})?;
    session.begin(clip.origin, FPS, 0);
    for tick in 0..frames {
        if flashes {
            clip.play(&session, tick);
        } else {
            while !session.push(picture(60, SIZE), tick) {
                std::thread::sleep(Duration::from_millis(2));
            }
            clip.sound_until(clip.origin.as_ns() + FPS.frame_time_ns(tick as i64));
        }
    }
    clip.stop(&session, frames);
    match session
        .wait(Duration::from_secs(30))
        .expect("the session does not end")
    {
        Outcome::Complete => Ok(()),
        Outcome::Failed(e) => Err(e),
    }
}

/// Returns how many pictures were lost and whether a keyframe was requested.
fn jam(flashes: bool) -> (u64, bool) {
    let collected = Packets::default();
    encode(Box::new(Collect(collected.clone())), 400, flashes).unwrap();
    let mut packets = std::mem::take(&mut *collected.lock());
    packets.sort_by_key(|(p, _)| p.dts_ns());
    let pictures = packets.iter().filter(|(_, s)| *s == 0).count();
    let sounds = packets.len() - pictures;

    let link = Link::new(&ReconnectSettings::default());
    let keyframe = Arc::new(AtomicBool::new(false));
    link.set_keyframe_request(keyframe.clone());
    mark_live(&link);
    // The connection accepts nothing for five seconds, then everything.
    let (mut received, mut asked) = (Vec::new(), false);
    let mut take = |link: &Link| {
        while link.status().congestion > 0.0 {
            match link.next() {
                Next::Packet(packet, stream) => received.push((packet, stream)),
                _ => panic!("the stream ended"),
            }
        }
    };
    for (packet, stream) in packets {
        let time = packet.dts_ns().unwrap();
        link.push(packet, stream).unwrap();
        if time > 5_000_000_000 {
            take(&link);
            asked |= keyframe.load(Ordering::Acquire);
        } else {
            assert!(
                !keyframe.load(Ordering::Acquire),
                "keyframes would make the jam worse"
            );
        }
    }
    link.close();
    while let Next::Packet(packet, stream) = link.next() {
        received.push((packet, stream));
    }
    let status = link.status();
    let arrived: Vec<_> = received
        .iter()
        .filter(|(_, s)| *s == 0)
        .map(|(p, _)| p)
        .collect();
    assert_eq!(arrived.len() as u64 + status.dropped, pictures as u64);
    assert_eq!(
        received.len() - arrived.len(),
        sounds,
        "sound must not be lost"
    );
    for pair in arrived.windows(2) {
        let gap = pair[1].dts_ns().unwrap() - pair[0].dts_ns().unwrap();
        assert!(
            gap < 40_000_000 || pair[1].is_key(),
            "decoding would fail after the gap"
        );
    }
    (status.dropped, asked)
}

#[test]
fn a_slow_connection_loses_pictures_but_not_sound() {
    // Keyframes only come every two seconds, so one has to be requested.
    let (dropped, asked) = jam(false);
    assert!((90..200).contains(&dropped), "{dropped}");
    assert!(asked);
    // With many keyframes the stream continues at the last one.
    let (dropped, _) = jam(true);
    assert!((90..160).contains(&dropped), "{dropped}");
}

/// A server with a certificate that nobody has signed.
fn encrypted_server(behaviours: &[Behaviour]) -> Server {
    let names = vec!["localhost".to_owned(), "127.0.0.1".to_owned()];
    let signed = rcgen::generate_simple_self_signed(names).unwrap();
    let key = PrivateKeyDer::try_from(signed.signing_key.serialize_der()).unwrap();
    #[allow(
        deprecated,
        reason = "enough for a local test and needs no further build tools"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![signed.cert.der().clone()], key)
        .unwrap();
    let config = Arc::new(config);
    Server::start_with(
        behaviours,
        Arc::new(move |stream| {
            let connection =
                rustls::ServerConnection::new(config.clone()).map_err(std::io::Error::other)?;
            Ok(Box::new(rustls::StreamOwned::new(connection, stream)) as Box<dyn Channel>)
        }),
    )
}

#[test]
fn encrypted_streams_need_a_valid_certificate() {
    let server = encrypted_server(&[Behaviour::Accept, Behaviour::Accept]);
    let address = ServerAddress::parse(&format!("rtmps://127.0.0.1:{}/live", server.port)).unwrap();
    let key = StreamKey::new("sk_secret_0815").unwrap();
    let sink = || {
        let servers = vec![(address.clone(), key.clone())];
        StreamSink::new(servers, ReconnectSettings::default())
    };

    let error = encode(Box::new(sink()), 30, true).unwrap_err();
    println!("{}", error.log_line());
    assert!(
        error.message.contains("certificate of the server"),
        "{}",
        error.log_line()
    );
    // Only the digits could also be a part of the port.
    assert!(!error.log_line().contains("_0815"));
    {
        let connections = server.connections.lock();
        assert!(connections[0].app.is_empty() && connections[0].key.is_empty());
    }

    // The same connection works when the certificate is accepted, so only the check
    // prevented it before.
    let mut trusting = sink();
    trusting.accept_any_certificate();
    // Short enough for the queue, because the pictures arrive faster than in real time.
    encode(Box::new(trusting), 45, true).unwrap();
    // Not all of them, because the time for the rest at the end is limited. A busy computer may
    // need longer.
    server.wait_for_pictures(1, 1);
    assert_eq!(server.connections.lock()[1].key, "sk_secret_0815");
}
