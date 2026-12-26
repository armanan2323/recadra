//! Streams to a local server and looks at what arrives there.

#[path = "../../recadra-encoding/tests/common/mod.rs"]
mod media;
#[path = "common/server.rs"]
#[allow(dead_code, reason = "shared by several tests")]
mod server;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, unbounded};
use media::{
    Clip, Found, analyse, audio_config, file_sink, finish, setup, temp, undisturbed, video_config,
    wait_for,
};
use recadra_core::{ErrorKind, FrameRate, Size};
use recadra_encoding::{EncoderReport, EncoderState, detect};
use recadra_engine::{Engine, EngineOptions};
use recadra_project::{
    AudioCodec, AudioMixSettings, Container, RateControl, ReconnectSettings, StreamSettings,
    VideoCodec, VideoSettings,
};
use recadra_scenes::{MediaSettings, SceneCollection, SourceKind, Transform};
use recadra_streaming::*;
use server::{AUDIO, Behaviour, Server};

const SIZE: Size = Size::new(640, 360);
const FPS: FrameRate = FrameRate::whole(30);

/// An engine that plays a clip with flashes and beeps.
fn engine(folder: &Path) -> Arc<Engine> {
    setup();
    let path = folder.join("clip.mp4");
    let (mut clip, blocks) = Clip::new(FPS, SIZE);
    let session = media::open(
        video_config(&["libopenh264"], FPS, SIZE),
        Some(audio_config(AudioCodec::Aac, 48_000, blocks)),
        file_sink(&path, Container::Mp4),
    )
    .unwrap();
    session.begin(clip.origin, FPS, 0);
    (0..400).for_each(|tick| clip.play(&session, tick));
    clip.stop(&session, 400);
    finish(&session);

    let mut collection = SceneCollection::new("Test");
    let scene = collection.current_scene.clone();
    let kind = SourceKind::Media(MediaSettings {
        path: path.display().to_string(),
        looping: true,
        restart_when_shown: true,
    });
    collection
        .add_source(&scene, "Clip", kind, Transform::default())
        .unwrap();
    Arc::new(
        Engine::start(EngineOptions {
            video: VideoSettings {
                base: SIZE,
                output: SIZE,
                fps: FPS,
                ..Default::default()
            },
            audio: AudioMixSettings::default(),
            adapter: None,
            software: true,
            collection: Arc::new(collection),
            plugins: Arc::new(|_, _| Err(recadra_core::Error::unsupported("no plugins"))),
            browser_data: std::path::PathBuf::new(),
        })
        .unwrap(),
    )
}

/// Frames that repeat the picture before because the computer was busy.
fn late(engine: &Engine) -> u64 {
    engine.status().graphics.lagged
}

fn reports() -> Vec<EncoderReport> {
    detect(None, "", |info| match info.id {
        "libopenh264" => EncoderState::Available { fps: 300 },
        _ => EncoderState::NotIncluded,
    })
}

const KEY: &str = "sk_test_4711?name=a/b";

fn request(server: &str, reconnect: ReconnectSettings) -> StreamRequest {
    let mut settings = StreamSettings {
        server: server.into(),
        reconnect,
        ..Default::default()
    };
    settings.video.rate_control = RateControl::Cbr { kbps: 1000 };
    StreamRequest {
        settings,
        key: StreamKey::new(KEY).unwrap(),
        encoders: reports(),
    }
}

fn streamer(engine: &Arc<Engine>) -> (Arc<Streamer>, Receiver<StreamEvent>) {
    let (tx, rx) = unbounded();
    let streamer = Streamer::new(engine.clone(), move |event| {
        let _ = tx.send(event);
    });
    (Arc::new(streamer), rx)
}

fn quick(max_attempts: u32) -> ReconnectSettings {
    ReconnectSettings {
        enabled: true,
        initial_delay_s: 1,
        max_delay_s: 1,
        max_attempts,
    }
}

fn ended(events: &Receiver<StreamEvent>) -> (NetworkStatus, Option<recadra_core::Error>) {
    loop {
        match events
            .recv_timeout(Duration::from_secs(20))
            .expect("the stream does not end")
        {
            StreamEvent::Started { server } => assert!(!server.contains("4711")),
            StreamEvent::Ended { network, error, .. } => return (network, error),
        }
    }
}

#[test]
fn a_stream_arrives_complete_and_in_sync() {
    let found = undisturbed(stream_a_clip);
    assert!(found.flashes.len() >= 4);
    let near = |t: f64| {
        found
            .beeps
            .iter()
            .map(|b| (b - t).abs())
            .fold(f64::MAX, f64::min)
    };
    let off: Vec<f64> = found.flashes.iter().map(|f| near(*f)).collect();
    assert!(
        off.iter().filter(|o| **o > 6.0).count() <= 1,
        "offsets in ms: {off:?}"
    );
}

/// Streams for a few seconds. Returns what arrived and the number of late frames.
fn stream_a_clip() -> (Found, u64) {
    let (dir, saved) = temp("received.flv");
    let engine = engine(dir.path());
    let server = Server::start(&[Behaviour::Accept]);
    let (streamer, events) = streamer(&engine);
    assert_eq!(streamer.stop().unwrap_err().kind, ErrorKind::InvalidState);
    streamer.start(&request(&server.url(), quick(3))).unwrap();
    assert_eq!(
        streamer
            .start(&request(&server.url(), quick(3)))
            .unwrap_err()
            .kind,
        ErrorKind::InvalidState
    );
    server.wait_for_pictures(0, 120);
    let status = streamer.status();
    assert_eq!(status.phase, StreamPhase::Live);
    let stream = status.stream.unwrap();
    assert!(!format!("{stream:?}").contains("4711"));
    assert!(
        stream.network.sent_bytes > 10_000 && !stream.secure,
        "{stream:?}"
    );
    streamer.stop().unwrap();
    let (network, error) = ended(&events);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(
        (network.dropped, network.interruptions),
        (0, 0),
        "{network:?}"
    );
    assert!(streamer.is_idle() && !engine.is_busy());

    wait_for("the goodbye", || server.connections.lock()[0].finished);
    let connections = server.connections.lock();
    let received = &connections[0];
    assert_eq!(
        (received.app.as_str(), received.key.as_str()),
        ("live", KEY)
    );
    let times: Vec<_> = received.pictures().map(|t| t.time_ms).collect();
    assert_eq!(times[0], 0);
    assert!(
        times.windows(2).all(|t| (32..=35).contains(&(t[1] - t[0]))),
        "{times:?}"
    );
    received.save(&saved);
    let found = analyse(&saved);
    println!("{found:?}");
    (found, late(&engine))
}

/// Formats beyond H.264 need an extension of the protocol.
#[test]
fn av1_is_streamed_with_the_extended_protocol() {
    let found = undisturbed(stream_av1);
    assert!(
        found.flashes.len() >= 2 && found.beeps.len() >= 2,
        "{found:?}"
    );
}

fn stream_av1() -> (Found, u64) {
    let (dir, saved) = temp("received.flv");
    let engine = engine(dir.path());
    let server = Server::start(&[Behaviour::Accept]);
    let (streamer, events) = streamer(&engine);
    let mut request = request(&server.url(), quick(3));
    request.settings.video.codec = VideoCodec::Av1;
    request.encoders = detect(None, "", |info| match info.id {
        "libsvtav1" => EncoderState::Available { fps: 300 },
        _ => EncoderState::NotIncluded,
    });
    streamer.start(&request).unwrap();
    server.wait_for_pictures(0, 90);
    streamer.stop().unwrap();
    let (_, error) = ended(&events);
    assert!(error.is_none(), "{error:?}");
    let connections = server.connections.lock();
    assert_eq!(
        connections[0].codecs,
        ["av01"],
        "the server learns the format"
    );
    connections[0].save(&saved);
    (analyse(&saved), late(&engine))
}

#[test]
fn the_stream_continues_after_an_interruption() {
    let found = undisturbed(interrupt_a_stream);
    assert!(
        found.flashes.len() >= 2 && found.beeps.len() >= 2,
        "{found:?}"
    );
}

fn interrupt_a_stream() -> (Found, u64) {
    let (dir, saved) = temp("received.flv");
    let engine = engine(dir.path());
    let server = Server::start(&[Behaviour::CutAfter(40), Behaviour::Accept]);
    let (streamer, events) = streamer(&engine);
    let mut request = request(&server.url(), quick(5));
    // Without an early retry the test would take too long.
    request.settings.reconnect.initial_delay_s = 60;
    request.settings.reconnect.max_delay_s = 60;
    streamer.start(&request).unwrap();
    wait_for("the interruption", || {
        streamer.status().phase == StreamPhase::Reconnecting
    });
    let network = streamer.status().stream.unwrap().network;
    assert_eq!(
        (network.attempt, network.max_attempts, network.interruptions),
        (1, 5, 1)
    );
    assert!(network.retry_in_ms.unwrap() > 50_000);
    assert!(network.problem.unwrap().contains("lost"));
    std::thread::sleep(Duration::from_millis(400));
    streamer.retry_now().unwrap();
    server.wait_for_pictures(1, 60);
    let status = streamer.status();
    assert_eq!(status.phase, StreamPhase::Live);
    let network = status.stream.unwrap().network;
    assert_eq!((network.attempt, network.problem), (0, None));
    assert!(network.dropped > 5, "{}", network.dropped);
    streamer.stop().unwrap();
    let (network, error) = ended(&events);
    assert!(
        error.is_none() && network.interruptions == 1,
        "{error:?} {network:?}"
    );

    // The second connection is complete in itself.
    let connections = server.connections.lock();
    let received = &connections[1];
    assert_eq!(received.key, KEY);
    let first = received.pictures().next().unwrap();
    assert_eq!(
        (first.time_ms, first.data[0] >> 4),
        (0, 1),
        "it starts with a keyframe"
    );
    assert!(received.tags.iter().any(|t| t.kind == AUDIO));
    received.save(&saved);
    (analyse(&saved), late(&engine))
}

#[test]
fn it_gives_up_after_the_last_attempt() {
    let (dir, _) = temp("");
    let engine = engine(dir.path());
    let server = Server::start(&[Behaviour::CutAfter(10)]);
    let (streamer, events) = streamer(&engine);
    streamer.start(&request(&server.url(), quick(2))).unwrap();
    let (network, error) = ended(&events);
    let error = error.expect("the stream must fail");
    assert!(
        error.message.contains("after 2 attempts"),
        "{}",
        error.message
    );
    assert!(!error.log_line().contains("4711"));
    assert_eq!(network.interruptions, 1);
    assert!(streamer.is_idle() && !engine.is_busy());

    let server = Server::start(&[Behaviour::CutAfter(10), Behaviour::Accept]);
    let off = ReconnectSettings {
        enabled: false,
        ..Default::default()
    };
    streamer.start(&request(&server.url(), off)).unwrap();
    let error = ended(&events).1.expect("the stream must fail");
    assert!(
        error.message.contains("connection to the server was lost"),
        "{}",
        error.message
    );
}

#[test]
fn problems_while_connecting_are_explained() {
    let (dir, _) = temp("");
    let engine = engine(dir.path());
    let (streamer, events) = streamer(&engine);

    let server = Server::start(&[Behaviour::Reject("Unknown stream key")]);
    let error = streamer
        .start(&request(&server.url(), quick(3)))
        .unwrap_err();
    assert!(
        error
            .message
            .contains("The server says: Unknown stream key."),
        "{}",
        error.message
    );

    // Nothing listens on this port any more.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let error = streamer
        .start(&request(&format!("rtmp://127.0.0.1:{port}/live"), quick(3)))
        .unwrap_err();
    assert!(
        error.message.contains("server address"),
        "{}",
        error.log_line()
    );
    println!("{}", error.log_line());

    let error = streamer
        .start(&request("rtmp://host.invalid/live", quick(3)))
        .unwrap_err();
    assert!(error.message.contains("not found"), "{}", error.log_line());

    let server = Server::start(&[Behaviour::Silent]);
    let (other, slow) = (streamer.clone(), request(&server.url(), quick(3)));
    let start = std::thread::spawn(move || other.start(&slow));
    wait_for("connecting", || {
        streamer.status().phase == StreamPhase::Connecting && server.connections.lock().len() == 1
    });
    let time = Instant::now();
    streamer.stop().unwrap();
    let error = start.join().unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled, "{}", error.log_line());
    assert!(time.elapsed() < Duration::from_secs(2));
    assert!(streamer.is_idle() && !engine.is_busy() && events.is_empty());
}
