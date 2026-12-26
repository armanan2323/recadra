//! A small RTMP server for tests. It records what it receives and can misbehave.

use std::collections::HashMap;
use std::io::{Read, Result, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// What happens to a connection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Behaviour {
    Accept,
    /// Answers the request to publish with an error.
    Reject(&'static str),
    /// Cuts the connection after a number of pictures.
    CutAfter(usize),
    /// Accepts the connection and never answers.
    Silent,
}

pub struct Tag {
    pub kind: u8,
    pub time_ms: u32,
    pub data: Vec<u8>,
}

pub const AUDIO: u8 = 8;
pub const VIDEO: u8 = 9;

#[derive(Default)]
pub struct Received {
    pub app: String,
    pub key: String,
    /// Additional video formats that the client announced.
    pub codecs: Vec<String>,
    /// The client said goodbye instead of disappearing.
    pub finished: bool,
    pub tags: Vec<Tag>,
}

impl Received {
    pub fn pictures(&self) -> impl Iterator<Item = &Tag> {
        // The first message contains the settings of the decoder. Newer formats have a
        // different header, marked by the highest bit.
        self.tags.iter().filter(|t| {
            t.kind == VIDEO
                && match t.data[..] {
                    [first, ..] if first & 0x80 != 0 => matches!(first & 0x0F, 1 | 3),
                    [_, second, ..] => second == 1,
                    _ => false,
                }
        })
    }

    /// Saves everything as an FLV file.
    pub fn save(&self, path: &Path) {
        let mut out = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
        for tag in &self.tags {
            let size = tag.data.len() as u32;
            out.push(tag.kind);
            out.extend(&size.to_be_bytes()[1..]);
            out.extend(&tag.time_ms.to_be_bytes()[1..]);
            out.push((tag.time_ms >> 24) as u8);
            out.extend([0, 0, 0]);
            out.extend(&tag.data);
            out.extend((size + 11).to_be_bytes());
        }
        std::fs::write(path, out).unwrap();
    }
}

pub trait Channel: Read + Write + Send {}
impl<T: Read + Write + Send> Channel for T {}

type Wrap = dyn Fn(TcpStream) -> Result<Box<dyn Channel>> + Send + Sync;

pub struct Server {
    pub port: u16,
    pub connections: Arc<Mutex<Vec<Received>>>,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// Connection n behaves like entry n of the list. There are no further connections.
    pub fn start(behaviours: &[Behaviour]) -> Self {
        Self::start_with(
            behaviours,
            Arc::new(|stream| Ok(Box::new(stream) as Box<dyn Channel>)),
        )
    }

    pub fn start_with(behaviours: &[Behaviour], wrap: Arc<Wrap>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let connections = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (list, stopped, behaviours) = (connections.clone(), stop.clone(), behaviours.to_vec());
        std::thread::spawn(move || {
            for behaviour in behaviours {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let (list, wrap, stopped) = (list.clone(), wrap.clone(), stopped.clone());
                let index = {
                    let mut list = list.lock();
                    list.push(Received::default());
                    list.len() - 1
                };
                std::thread::spawn(move || {
                    stream.set_nodelay(true).unwrap();
                    let served = wrap(stream).and_then(|mut channel| {
                        if behaviour == Behaviour::Silent {
                            while !stopped.load(Ordering::Relaxed) {
                                std::thread::sleep(Duration::from_millis(20));
                            }
                            return Ok(());
                        }
                        serve(&mut *channel, behaviour, &|change| {
                            change(&mut list.lock()[index]);
                        })
                    });
                    if let Err(e) = served {
                        println!("server: connection {index} ended: {e}");
                    }
                });
            }
        });
        Self {
            port,
            connections,
            stop,
        }
    }

    pub fn url(&self) -> String {
        format!("rtmp://127.0.0.1:{}/live", self.port)
    }

    pub fn pictures(&self, connection: usize) -> usize {
        self.connections
            .lock()
            .get(connection)
            .map_or(0, |c| c.pictures().count())
    }

    pub fn wait_for_pictures(&self, connection: usize, count: usize) {
        let start = Instant::now();
        loop {
            let arrived = self.pictures(connection);
            if arrived >= count {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "only {arrived} of {count} pictures arrive"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default, Clone)]
struct Chunks {
    time: u32,
    delta: u32,
    extended: bool,
    len: usize,
    kind: u8,
    body: Vec<u8>,
}

fn bytes<const N: usize>(from: &mut dyn Channel) -> Result<[u8; N]> {
    let mut buf = [0; N];
    from.read_exact(&mut buf)?;
    Ok(buf)
}

fn int24(b: &[u8]) -> u32 {
    u32::from_be_bytes([0, b[0], b[1], b[2]])
}

/// Reads until a message is complete.
fn read_message(
    from: &mut dyn Channel,
    chunk_size: usize,
    streams: &mut HashMap<u32, Chunks>,
) -> Result<(u8, u32, Vec<u8>)> {
    loop {
        let first = bytes::<1>(from)?[0];
        let id = match first & 63 {
            0 => 64 + bytes::<1>(from)?[0] as u32,
            1 => 64 + u16::from_le_bytes(bytes::<2>(from)?) as u32,
            n => n as u32,
        };
        let chunks = streams.entry(id).or_default();
        let format = first >> 6;
        let mut field = 0;
        if format < 3 {
            field = int24(&bytes::<3>(from)?);
            chunks.extended = field == 0xFF_FFFF;
        }
        if format < 2 {
            chunks.len = int24(&bytes::<3>(from)?) as usize;
            chunks.kind = bytes::<1>(from)?[0];
        }
        if format == 0 {
            bytes::<4>(from)?;
        }
        if chunks.extended {
            let long = u32::from_be_bytes(bytes::<4>(from)?);
            if format < 3 {
                field = long;
            }
        }
        if chunks.body.is_empty() {
            match format {
                0 => (chunks.time, chunks.delta) = (field, 0),
                1 | 2 => {
                    chunks.delta = field;
                    chunks.time += field;
                }
                _ => chunks.time += chunks.delta,
            }
        }
        let part = (chunks.len - chunks.body.len()).min(chunk_size);
        let start = chunks.body.len();
        chunks.body.resize(start + part, 0);
        from.read_exact(&mut chunks.body[start..])?;
        if chunks.body.len() == chunks.len {
            return Ok((chunks.kind, chunks.time, std::mem::take(&mut chunks.body)));
        }
    }
}

fn send(to: &mut dyn Channel, kind: u8, stream: u32, body: &[u8]) -> Result<()> {
    let mut out = vec![3, 0, 0, 0];
    out.extend(&(body.len() as u32).to_be_bytes()[1..]);
    out.push(kind);
    out.extend(stream.to_le_bytes());
    for (n, part) in body.chunks(128).enumerate() {
        if n > 0 {
            out.push(0xC3);
        }
        out.extend(part);
    }
    to.write_all(&out)?;
    to.flush()
}

fn text(value: &str) -> Vec<u8> {
    let mut out = vec![2];
    out.extend((value.len() as u16).to_be_bytes());
    out.extend(value.as_bytes());
    out
}

fn number(value: f64) -> Vec<u8> {
    let mut out = vec![0];
    out.extend(value.to_be_bytes());
    out
}

fn object(fields: &[(&str, &str)]) -> Vec<u8> {
    let mut out = vec![3];
    for (key, value) in fields {
        out.extend(&text(key)[1..]);
        out.extend(text(value));
    }
    out.extend([0, 0, 9]);
    out
}

/// Texts and numbers of a command. Objects are searched for texts only.
struct Command {
    texts: Vec<String>,
    id: f64,
}

fn parse(body: &[u8]) -> Command {
    let read_text = |at: usize| {
        let len = u16::from_be_bytes([body[at], body[at + 1]]) as usize;
        (
            String::from_utf8_lossy(&body[at + 2..at + 2 + len]).into_owned(),
            at + 2 + len,
        )
    };
    let mut command = Command {
        texts: Vec::new(),
        id: 0.0,
    };
    let (mut at, mut in_object, mut numbers) = (0, false, 0);
    while at < body.len() {
        if in_object {
            let (key, next) = read_text(at);
            at = next;
            if key.is_empty() {
                (in_object, at) = (false, at + 1);
                continue;
            }
            command.texts.push(key);
        }
        at += 1;
        match body[at - 1] {
            0 => {
                if numbers == 0 {
                    command.id = f64::from_be_bytes(body[at..at + 8].try_into().unwrap());
                }
                numbers += 1;
                at += 8;
            }
            1 => at += 1,
            2 => {
                let (value, next) = read_text(at);
                command.texts.push(value);
                at = next;
            }
            3 => in_object = true,
            10 => {
                // An array of texts, used for the list of codecs.
                let count = u32::from_be_bytes(body[at..at + 4].try_into().unwrap());
                at += 4;
                for _ in 0..count {
                    let (value, next) = read_text(at + 1);
                    command.texts.push(value);
                    at = next;
                }
            }
            _ => {}
        }
    }
    command
}

/// Gives access to what the server has received so far.
type Update<'a> = dyn Fn(&mut dyn FnMut(&mut Received)) + 'a;

fn serve(channel: &mut dyn Channel, behaviour: Behaviour, update: &Update<'_>) -> Result<()> {
    // Handshake
    bytes::<1>(channel)?;
    let mut hello = vec![0; 1536];
    channel.read_exact(&mut hello)?;
    let mut answer = vec![3];
    answer.extend([0; 1536]);
    answer.extend(&hello);
    channel.write_all(&answer)?;
    channel.flush()?;
    channel.read_exact(&mut hello)?;

    let (mut chunk_size, mut streams, mut pictures) = (128, HashMap::new(), 0);
    loop {
        let (kind, time_ms, body) = read_message(channel, chunk_size, &mut streams)?;
        match kind {
            1 => chunk_size = u32::from_be_bytes(body[..4].try_into().unwrap()) as usize,
            20 => {
                let command = parse(&body);
                let after = |name: &str| {
                    let at = command.texts.iter().position(|t| t == name);
                    at.and_then(|i| command.texts.get(i + 1))
                        .cloned()
                        .unwrap_or_default()
                };
                match command.texts[0].as_str() {
                    "connect" => {
                        let known = |t: &&String| ["av01", "hvc1", "vp09"].contains(&t.as_str());
                        let codecs: Vec<_> = command.texts.iter().filter(known).collect();
                        update(&mut |r| {
                            r.app = after("app");
                            r.codecs = codecs.iter().map(|t| (*t).clone()).collect();
                        });
                        send(channel, 5, 0, &2_500_000u32.to_be_bytes())?;
                        let mut reply = [text("_result"), number(command.id)].concat();
                        reply.extend(object(&[("fmsVer", "FMS/3,0,1,123")]));
                        reply.extend(object(&[
                            ("level", "status"),
                            ("code", "NetConnection.Connect.Success"),
                        ]));
                        send(channel, 20, 0, &reply)?;
                    }
                    "createStream" => {
                        let reply =
                            [text("_result"), number(command.id), vec![5], number(1.0)].concat();
                        send(channel, 20, 0, &reply)?;
                    }
                    "publish" => {
                        update(&mut |r| r.key = after("publish"));
                        let status = match behaviour {
                            Behaviour::Reject(reason) => object(&[
                                ("level", "error"),
                                ("code", "NetStream.Publish.BadName"),
                                ("description", reason),
                            ]),
                            _ => object(&[
                                ("level", "status"),
                                ("code", "NetStream.Publish.Start"),
                                ("description", "ready"),
                            ]),
                        };
                        let reply = [text("onStatus"), number(0.0), vec![5], status].concat();
                        send(channel, 20, 1, &reply)?;
                    }
                    "FCUnpublish" | "deleteStream" => update(&mut |r| r.finished = true),
                    _ => {}
                }
            }
            18 => {
                // The name "@setDataFrame" is only used on the way to the server.
                let prefix = text("@setDataFrame");
                let data = body.strip_prefix(&prefix[..]).unwrap_or(&body).to_vec();
                update(&mut |r| {
                    r.tags.push(Tag {
                        kind,
                        time_ms,
                        data: data.clone(),
                    })
                });
            }
            AUDIO | VIDEO => {
                pictures += usize::from(kind == VIDEO);
                update(&mut |r| {
                    r.tags.push(Tag {
                        kind,
                        time_ms,
                        data: body.clone(),
                    })
                });
                // The settings of the decoder are also a video message.
                if matches!(behaviour, Behaviour::CutAfter(n) if pictures > n) {
                    return Ok(());
                }
            }
            _ => {}
        }
    }
}
