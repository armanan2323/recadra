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
    AudioCodec, AudioMixSettings, Container, RateControl, ReconnectSettings, SecondServer,
    StreamSettings, VideoCodec, VideoSettings,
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
        keys: vec![StreamKey::new(KEY).unwrap()],
        encoders: reports(),
    }
}

const SECOND_KEY: &str = "second_4712";

/// Whether a text contains one of the keys. Only their digits would also be in ports and times.
fn reveals(text: &str) -> bool {
    // The end of the first one is written in another way in an address.
    let first = KEY.split('?').next().unwrap();
    text.contains(first) || text.contains(SECOND_KEY)
}

/// The same stream for two servers.
fn request_both(servers: [&str; 2], reconnect: ReconnectSettings) -> StreamRequest {
    let mut request = request(servers[0], reconnect);
    request.settings.second = SecondServer {
        enabled: true,
        server: servers[1].into(),
    };
    request.keys.push(StreamKey::new(SECOND_KEY).unwrap());
    request
}

fn streamer(engine: &Arc<Engine>) -> (Arc<Streamer>, Receiver<StreamEvent>) {
    let (tx, rx) = unbounded();
    let streamer = Streamer::new(engine.clone(), move |event| {
        let _ = tx.send(event);
    });
    (Arc::new(streamer), rx)
}

fn networks(streamer: &Streamer) -> Vec<NetworkStatus> {
    let servers = streamer.status().stream.unwrap().servers;
    servers.into_iter().map(|s| s.network).collect()
}

fn quick(max_attempts: u32) -> ReconnectSettings {
    ReconnectSettings {
        enabled: true,
        initial_delay_s: 1,
        max_delay_s: 1,
        max_attempts,
    }
}

/// Waits for the end of a stream to a single server.
fn ended(events: &Receiver<StreamEvent>) -> (NetworkStatus, Option<recadra_core::Error>) {
    let (mut servers, error) = all_ended(events);
    assert_eq!(servers.len(), 1);
    (servers.remove(0).network, error)
}

fn all_ended(events: &Receiver<StreamEvent>) -> (Vec<ServerStatus>, Option<recadra_core::Error>) {
    loop {
        match events
            .recv_timeout(Duration::from_secs(20))
            .expect("the stream does not end")
        {
            StreamEvent::Started { servers } => {
                assert!(!servers.iter().any(|s| reveals(s)), "{servers:?}");
            }
            StreamEvent::ServerLost { server, .. } => panic!("{server} was given up"),
            StreamEvent::Ended { servers, error, .. } => return (servers, error),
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
    assert!(!reveals(&format!("{stream:?}")), "{stream:?}");
    let [server_status] = &stream.servers[..] else {
        panic!("{stream:?}");
    };
    assert_eq!(server_status.address, server.url());
    assert!(
        server_status.network.sent_bytes > 10_000 && !server_status.secure,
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
    let network = networks(&streamer).remove(0);
    assert_eq!(
        (network.attempt, network.max_attempts, network.interruptions),
        (1, 5, 1)
    );
    assert!(network.retry_in_ms.unwrap() > 50_000);
    assert!(network.problem.unwrap().contains("lost"));
    std::thread::sleep(Duration::from_millis(400));
    streamer.retry_now().unwrap();
    server.wait_for_pictures(1, 60);
    assert_eq!(streamer.status().phase, StreamPhase::Live);
    let network = networks(&streamer).remove(0);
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
    let start = "Reconnecting failed after 2 attempts. ";
    assert!(error.message.starts_with(start), "{}", error.message);
    assert!(!reveals(&error.log_line()), "{}", error.log_line());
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

/// Times of the pictures of a connection, which must not have a gap.
fn steady(received: &server::Received) -> usize {
    let times: Vec<_> = received.pictures().map(|t| t.time_ms).collect();
    assert!(
        times.windows(2).all(|t| (32..=35).contains(&(t[1] - t[0]))),
        "{times:?}"
    );
    times.len()
}

#[test]
fn a_stream_goes_to_two_servers_at_the_same_time() {
    let found = undisturbed(stream_to_both);
    assert!(
        found.flashes.len() >= 2 && found.beeps.len() >= 2,
        "{found:?}"
    );
}

fn stream_to_both() -> (Found, u64) {
    let (dir, saved) = temp("received.flv");
    let engine = engine(dir.path());
    let servers = [(); 2].map(|()| Server::start(&[Behaviour::Accept]));
    let urls = [&servers[0].url()[..], &servers[1].url()];
    let (streamer, events) = streamer(&engine);
    streamer.start(&request_both(urls, quick(3))).unwrap();
    servers.iter().for_each(|s| s.wait_for_pictures(0, 90));
    let stream = streamer.status().stream.unwrap();
    assert!(!reveals(&format!("{stream:?}")), "{stream:?}");
    assert_eq!([0, 1].map(|n| &stream.servers[n].address[..]), urls);
    streamer.stop().unwrap();
    let (ended, error) = all_ended(&events);
    assert!(error.is_none() && ended.len() == 2, "{error:?}");
    assert!(ended.iter().all(|s| s.network.dropped == 0), "{ended:?}");
    for (server, key) in servers.iter().zip([KEY, SECOND_KEY]) {
        wait_for("the goodbye", || server.connections.lock()[0].finished);
        let connections = server.connections.lock();
        assert_eq!(connections[0].key, key);
        steady(&connections[0]);
    }
    // Both got the same.
    let [first, second] = servers.map(|s| std::mem::take(&mut s.connections.lock()[0]));
    assert_eq!(first.pictures().count(), second.pictures().count());
    let all = |r: &server::Received| -> Vec<u8> {
        r.pictures().flat_map(|t| t.data.iter().copied()).collect()
    };
    assert!(all(&first) == all(&second));
    second.save(&saved);
    (analyse(&saved), late(&engine))
}

#[test]
fn one_server_can_be_interrupted_while_the_other_goes_on() {
    let (dir, _) = temp("");
    let engine = engine(dir.path());
    let good = Server::start(&[Behaviour::Accept]);
    let bad = Server::start(&[Behaviour::CutAfter(40), Behaviour::Accept]);
    let (streamer, events) = streamer(&engine);
    let request = request_both([&good.url(), &bad.url()], quick(5));
    streamer.start(&request).unwrap();
    let mut seen = false;
    wait_for("the interruption", || {
        let network = networks(&streamer);
        assert_eq!(network[0].phase, NetworkPhase::Live);
        seen |= network[1].phase == NetworkPhase::Reconnecting;
        seen
    });
    // Viewers of the first one see it all the time.
    assert_eq!(streamer.status().phase, StreamPhase::Live);
    bad.wait_for_pictures(1, 30);
    let status = networks(&streamer);
    assert_eq!((status[0].interruptions, status[1].interruptions), (0, 1));
    assert_eq!(status[0].dropped, 0);
    assert!(status[1].dropped > 5);
    streamer.stop().unwrap();
    assert!(all_ended(&events).1.is_none());
    assert!(steady(&good.connections.lock()[0]) > 60);
    let again = &bad.connections.lock()[1];
    assert_eq!(again.key, SECOND_KEY);
    let first = again.pictures().next().unwrap();
    assert_eq!((first.time_ms, first.data[0] >> 4), (0, 1));
}

#[test]
fn a_server_that_was_given_up_can_be_tried_again() {
    let (dir, _) = temp("");
    let engine = engine(dir.path());
    let good = Server::start(&[Behaviour::CutAfter(200)]);
    let bad = Server::start(&[Behaviour::CutAfter(10), Behaviour::CutAfter(30)]);
    let (streamer, events) = streamer(&engine);
    let off = ReconnectSettings {
        enabled: false,
        ..Default::default()
    };
    let request = request_both([&good.url(), &bad.url()], off);
    streamer.start(&request).unwrap();
    let started = events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(started, StreamEvent::Started { .. }));
    // It is reported once.
    let given_up = |what: &str| match events.recv_timeout(Duration::from_secs(10)) {
        Ok(StreamEvent::ServerLost { server, error }) => {
            assert_eq!(server, bad.url());
            assert!(error.message.contains("lost"), "{}", error.message);
        }
        other => panic!("{what}: {other:?}"),
    };
    given_up("the second connection");
    let problem = networks(&streamer)[1].problem.clone().unwrap();
    assert!(problem.contains("lost"), "{problem}");
    assert_eq!(networks(&streamer)[1].phase, NetworkPhase::Failed);
    assert_eq!(streamer.status().phase, StreamPhase::Live);
    // It does not get the stream any more, so it does not lose pictures either.
    let lost = networks(&streamer)[1].dropped;
    good.wait_for_pictures(0, good.pictures(0) + 20);
    assert_eq!(networks(&streamer)[1].dropped, lost);

    streamer.retry_now().unwrap();
    bad.wait_for_pictures(1, 10);
    let status = networks(&streamer);
    assert_eq!(status[1].phase, NetworkPhase::Live);
    assert_eq!((&status[1].problem, status[0].interruptions), (&None, 0));

    // The stream only fails when nobody gets it any more.
    given_up("the third connection");
    let (ended, error) = all_ended(&events);
    let error = error.expect("the stream must fail");
    assert!(error.message.contains("lost"), "{}", error.message);
    assert_eq!(ended[1].network.interruptions, 2);
    assert!(streamer.is_idle() && !engine.is_busy());
}

#[test]
fn a_stream_starts_on_both_servers_or_on_none() {
    let (dir, _) = temp("");
    let engine = engine(dir.path());
    let (streamer, events) = streamer(&engine);
    for (other, swapped) in [
        (Behaviour::Accept, false),
        (Behaviour::Accept, true),
        (Behaviour::Silent, false),
    ] {
        let good = Server::start(&[other]);
        let bad = Server::start(&[Behaviour::Reject("Unknown stream key")]);
        let mut urls = [good.url(), bad.url()];
        if swapped {
            urls.swap(0, 1);
        }
        let time = Instant::now();
        let request = request_both([&urls[0], &urls[1]], quick(3));
        let error = streamer.start(&request).unwrap_err();
        let text = &error.message;
        assert!(text.contains("Unknown stream key"), "{text}");
        assert!(text.contains(&bad.url()), "{text}");
        assert!(!reveals(&error.log_line()), "{}", error.log_line());
        // Nobody waits for the other one, and it gets no picture.
        assert!(time.elapsed() < Duration::from_secs(5));
        assert_eq!(good.pictures(0), 0);
        assert!(streamer.is_idle() && !engine.is_busy() && events.is_empty());
    }

    let silent = [(); 2].map(|()| Server::start(&[Behaviour::Silent]));
    let request = request_both([&silent[0].url(), &silent[1].url()], quick(3));
    let other = streamer.clone();
    let start = std::thread::spawn(move || other.start(&request));
    wait_for("connecting", || {
        silent.iter().all(|s| s.connections.lock().len() == 1)
    });
    streamer.stop().unwrap();
    let error = start.join().unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled, "{}", error.log_line());
}

#[test]
fn the_same_stream_cannot_go_to_the_same_place_twice() {
    let (dir, _) = temp("");
    let engine = engine(dir.path());
    let (streamer, _) = streamer(&engine);
    let url = "rtmp://127.0.0.1:1/live";
    let mut twice = request_both([url, url], quick(3));
    twice.keys[1] = twice.keys[0].clone();
    let error = streamer.start(&twice).unwrap_err();
    assert_eq!(error.kind, ErrorKind::InvalidInput);
    assert!(error.message.contains("same"), "{}", error.message);
}
