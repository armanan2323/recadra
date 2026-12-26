//! Web pages from a server in this process. Nothing is visible on the screen, and no other
//! server is asked.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use recadra_capture::{BrowserInput, InputStatus, VideoInput};
use recadra_core::Size;
use recadra_scenes::source::BrowserSettings;
use recadra_scenes::{ScaleFilter, SourceKind};
use recadra_video::{Gpu, Renderer, Texture, TextureFormat, read_pixels};
use tempfile::TempDir;

const SIZE: Size = Size {
    width: 320,
    height: 180,
};

const NOTHING: [u8; 4] = [0; 4];
const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];

/// Far more than a page needs, because the computer can be busy with other tests.
const PATIENCE: Duration = Duration::from_secs(40);

/// The tests wait for each other in as many queues, because every browser needs memory.
static QUEUES: [Mutex<()>; 3] = [const { Mutex::new(()) }; 3];
static NEXT_QUEUE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
struct Answer {
    /// Status and further lines of the head.
    head: &'static str,
    body: String,
    delay: Duration,
    /// The connection stays open without an end.
    endless: bool,
}

fn page(body: &str) -> Answer {
    Answer {
        head: "200 OK\r\nContent-Type: text/html",
        body: format!("<!doctype html><meta charset=utf-8>{body}"),
        delay: Duration::ZERO,
        endless: false,
    }
}

#[derive(Default)]
struct Site {
    pages: Mutex<HashMap<&'static str, Answer>>,
    requests: Mutex<Vec<String>>,
}

impl Site {
    /// Starts a server and returns its address.
    fn start() -> (Arc<Self>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let site = Arc::new(Self::default());
        let server = site.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                let site = server.clone();
                std::thread::spawn(move || site.answer(connection));
            }
        });
        (site, address)
    }

    fn put(&self, path: &'static str, answer: Answer) {
        self.pages.lock().unwrap().insert(path, answer);
    }

    fn count(&self, path: &str) -> usize {
        let requests = self.requests.lock().unwrap();
        requests.iter().filter(|r| *r == path).count()
    }

    fn answer(&self, mut connection: TcpStream) -> Option<()> {
        let mut lines = BufReader::new(connection.try_clone().ok()?).lines();
        let path = lines.next()?.ok()?.split(' ').nth(1)?.to_owned();
        while !lines.next()?.ok()?.is_empty() {}
        let known = self.pages.lock().unwrap().get(path.as_str()).cloned();
        self.requests.lock().unwrap().push(path);
        let answer = known.unwrap_or(Answer {
            head: "404 Not Found",
            ..page("<body style='background: red'>There is no such page.")
        });
        std::thread::sleep(answer.delay);
        let Answer { head, body, .. } = answer;
        let length = body.len() + usize::from(answer.endless);
        write!(
            connection,
            "HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )
        .ok()?;
        if answer.endless {
            std::thread::sleep(Duration::from_secs(30));
        }
        Some(())
    }
}

/// The picture of a page with 4 bytes per pixel: blue, green, red, alpha.
struct Shot {
    size: Size,
    pixels: Vec<u8>,
}

impl Shot {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * self.size.width + x) * 4) as usize;
        self.pixels[at..at + 4].try_into().unwrap()
    }

    #[track_caller]
    fn assert(&self, x: u32, y: u32, expected: [u8; 4]) {
        let found = self.at(x, y);
        let same = found.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1);
        assert!(same, "{found:?} instead of {expected:?} at {x}, {y}");
    }
}

struct Rig {
    gpu: Gpu,
    renderer: Renderer,
    data: Option<TempDir>,
    _turn: MutexGuard<'static, ()>,
}

impl Rig {
    fn new() -> Self {
        let queue = NEXT_QUEUE.fetch_add(1, Ordering::Relaxed) % QUEUES.len();
        let turn = QUEUES[queue].lock().unwrap_or_else(|e| e.into_inner());
        let gpu = Gpu::open_software().unwrap();
        Self {
            renderer: Renderer::new(&gpu).unwrap(),
            gpu,
            data: Some(tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()),
            _turn: turn,
        }
    }

    fn data(&self) -> &Path {
        self.data.as_ref().unwrap().path()
    }

    fn open(&self, settings: &BrowserSettings) -> BrowserInput {
        BrowserInput::open(&self.gpu, settings, self.data().into()).unwrap()
    }

    fn poll(&self, input: &mut BrowserInput) -> Option<Shot> {
        let picture = input.poll(&self.gpu, &self.renderer).unwrap()?;
        let copy = Texture::target(&self.gpu, picture.size, TextureFormat::Bgra).unwrap();
        self.renderer
            .scale(&self.gpu, &picture, &copy, ScaleFilter::Point)
            .unwrap();
        assert!(!picture.opaque, "pages can be transparent");
        Some(Shot {
            size: picture.size,
            pixels: read_pixels(&self.gpu, &copy).unwrap(),
        })
    }

    /// Polls until the picture is as expected.
    #[track_caller]
    fn wait(&self, input: &mut BrowserInput, done: impl Fn(&Shot) -> bool) -> Shot {
        let started = Instant::now();
        loop {
            let shot = self.poll(input);
            if let Some(shot) = shot.filter(&done) {
                assert_eq!(input.status(), InputStatus::Live);
                return shot;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "no such picture, the page is {:?}",
                input.status()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Polls until the page has a problem, and returns its description.
    #[track_caller]
    fn problem(&self, input: &mut BrowserInput) -> String {
        let started = Instant::now();
        loop {
            self.poll(input);
            if let InputStatus::Failed { reason } = input.status() {
                assert!(self.poll(input).is_none(), "the page is still shown");
                return reason;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "no problem, the page is {:?}",
                input.status()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Ends processes of the browser. `kind` is empty for the first one, which starts the others.
    fn end(&self, kind: &str) {
        let script = format!(
            "foreach ($attempt in 1..60) {{
                $all = Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" |
                    Where-Object {{ $_.CommandLine -like '*{}*' }}
                $found = $all | Where-Object {{ ('{kind}' -eq '' -and $_.CommandLine -notlike '*--type=*') -or
                    ('{kind}' -ne '' -and $_.CommandLine -like '*--type={kind}*') }}
                try {{
                    $found | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction Stop }}
                    if ($found) {{ exit 0 }}
                }} catch {{}}
                # The browser can be about to replace this process.
                Start-Sleep -Milliseconds 250
            }}
            exit 1",
            self.data().file_name().unwrap().display()
        );
        let done = Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .status()
            .unwrap();
        assert!(done.success(), "no process of the browser: {kind}");
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // The browser needs a moment to end and keeps its files open until then.
        let folder = self.data.take().unwrap().keep();
        for _ in 0..300 {
            if std::fs::remove_dir_all(&folder).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !std::thread::panicking() {
            panic!("the browser did not end");
        }
    }
}

fn settings(url: String, css: &str) -> BrowserSettings {
    BrowserSettings {
        url,
        size: SIZE,
        css: css.into(),
        reload_when_shown: false,
    }
}

const BLOCKS: &str = "<style>
    body { margin: 0; background: black }
    i { position: absolute; top: 0; width: 40px; height: 40px }
</style>
<i style='left: 0; background: rgb(255, 0, 0)'></i>
<i style='left: 40px; background: rgba(0, 255, 0, .5)'></i>
<i style='left: 80px; background: white; opacity: .2'></i>
<i style='left: auto; right: 0; top: auto; bottom: 0; background: rgb(0, 0, 255)'></i>";

#[test]
fn keeps_transparency_and_uses_the_styles() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put("/", page(BLOCKS));
    // Without styles the page looks like its author wanted.
    let mut input = rig.open(&settings(format!("{address}/"), ""));
    assert_eq!(input.status(), InputStatus::Starting);
    // Already the first picture is the whole page.
    let shot = rig.wait(&mut input, |_| true);
    assert_eq!(shot.size, SIZE);
    shot.assert(20, 20, RED);
    shot.assert(60, 20, [0, 128, 0, 255]);
    shot.assert(160, 90, [0, 0, 0, 255]);

    let clear = "body { background: transparent }";
    let changed = SourceKind::Browser(settings(format!("{address}/"), clear));
    assert!(input.update(&changed));
    let shot = rig.wait(&mut input, |s| s.at(160, 90) == NOTHING);
    // Colors are multiplied by alpha, like in all pictures with transparency.
    shot.assert(20, 20, RED);
    shot.assert(60, 20, [0, 128, 0, 128]);
    shot.assert(100, 20, [51, 51, 51, 51]);
    shot.assert(310, 170, BLUE);
    shot.assert(130, 20, NOTHING);
    assert_eq!(site.count("/"), 1, "styles do not load the page again");
}

#[test]
fn follows_new_settings_without_starting_again() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put("/", page(BLOCKS));
    let mut wanted = settings(format!("{address}/"), "body { background: transparent }");
    let mut input = rig.open(&wanted);
    rig.wait(&mut input, |s| s.at(20, 20) == RED);

    wanted.size = Size::new(500, 300);
    assert!(input.update(&SourceKind::Browser(wanted.clone())));
    // The page arranges itself for the new size.
    let shot = rig.wait(&mut input, |s| {
        s.size == wanted.size && s.at(490, 290) == BLUE
    });
    shot.assert(20, 20, RED);
    shot.assert(310, 170, NOTHING);
    assert_eq!(site.count("/"), 1);

    // Another address needs another page.
    for other in [format!("{address}/next"), " ".into()] {
        wanted.url = other;
        assert!(!input.update(&SourceKind::Browser(wanted.clone())));
    }
    assert!(BrowserInput::open(&rig.gpu, &wanted, rig.data().into()).is_err());
}

#[test]
fn shows_only_complete_pages() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put(
        "/",
        page(
            "<body style='background: rgb(255, 0, 0)'><script>
            setTimeout(() => { location = '/next' }, 1000);
            </script>",
        ),
    );
    site.put(
        "/next",
        page("<body style='background: rgb(0, 0, 255)'><script src='/late'></script>"),
    );
    site.put(
        "/late",
        Answer {
            head: "200 OK\r\nContent-Type: text/javascript",
            body: "document.body.style.background = 'rgb(0, 255, 0)'".into(),
            delay: Duration::from_millis(700),
            endless: false,
        },
    );
    let mut input = rig.open(&settings(format!("{address}/"), ""));
    rig.wait(&mut input, |s| s.at(20, 20) == RED);
    // The old page stays until the next one is complete, so nothing in between is visible.
    let shot = rig.wait(&mut input, |s| s.at(20, 20) != RED);
    shot.assert(20, 20, GREEN);
    shot.assert(300, 170, GREEN);
}

#[test]
fn explains_problems_and_tries_again() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    let mut wanted = settings(format!("{address}/later"), "");
    let mut input = rig.open(&wanted);
    let reason = rig.problem(&mut input);
    assert!(reason.contains("404"), "{reason}");
    // As soon as the page exists, it appears by itself.
    site.put("/later", page("<body style='background: rgb(0, 255, 0)'>"));
    rig.wait(&mut input, |s| s.at(20, 20) == GREEN);
    assert!(site.count("/later") >= 2);

    // A port that nobody listens to.
    let free = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    wanted.url = format!("http://{free}/");
    let reason = rig.problem(&mut rig.open(&wanted));
    assert!(reason.contains("server is running"), "{reason}");

    site.put(
        "/file",
        Answer {
            head: "200 OK\r\nContent-Type: application/zip\r\nContent-Disposition: attachment",
            ..page("")
        },
    );
    for (url, word) in [
        (format!("{address}/file"), "file"),
        ("http://".into(), "not valid"),
    ] {
        wanted.url = url;
        let mut input = rig.open(&wanted);
        let started = Instant::now();
        while !rig.problem(&mut input).contains(word) {
            assert!(started.elapsed() < Duration::from_secs(10), "{word}");
        }
    }

    // A file that a page offers does not disturb the page.
    site.put(
        "/offer",
        page(
            "<body style='background: rgb(255, 0, 0)'><script>
            setTimeout(() => { location = '/file' }, 500);
            setTimeout(() => { document.body.style.background = 'rgb(0, 255, 0)' }, 2000);
            </script>",
        ),
    );
    wanted.url = format!("{address}/offer");
    let mut input = rig.open(&wanted);
    rig.wait(&mut input, |s| s.at(20, 20) == RED);
    rig.wait(&mut input, |s| s.at(20, 20) == GREEN);
    assert_eq!((site.count("/offer"), site.count("/file")), (1, 2));
}

#[test]
fn shows_pages_that_never_finish() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put("/", page(&format!("{BLOCKS}<img src='/endless'>")));
    site.put(
        "/endless",
        Answer {
            head: "200 OK\r\nContent-Type: image/png",
            endless: true,
            ..page("")
        },
    );
    let mut input = rig.open(&settings(format!("{address}/"), ""));
    rig.wait(&mut input, |s| s.at(20, 20) == RED);
}

#[test]
fn rests_while_it_is_hidden() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put(
        "/",
        page(
            "<body style='background: rgb(0, 255, 0)'><script>
            const tell = () => fetch('/' + document.visibilityState);
            document.addEventListener('visibilitychange', tell);
            // Something always moves.
            let n = 0;
            const move = () => { document.title = n++; requestAnimationFrame(move) };
            move();
            window.name = 'the same page';
            </script>",
        ),
    );
    let mut input = rig.open(&settings(format!("{address}/"), ""));
    rig.wait(&mut input, |s| s.at(20, 20) == GREEN);
    let told = |path: &str, times: usize| {
        let started = Instant::now();
        while site.count(path) < times {
            assert!(started.elapsed() < Duration::from_secs(10), "not {path}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    for round in 1..=3 {
        let seen = site.count("/visible");
        input.hide();
        told("/hidden", round);
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(600) {
            // The page is there from the first moment, without a gap.
            let shot = rig.poll(&mut input).expect("the last picture stays");
            shot.assert(20, 20, GREEN);
            shot.assert(300, 170, GREEN);
            std::thread::sleep(Duration::from_millis(5));
        }
        told("/visible", seen + 1);
    }
    assert_eq!(site.count("/"), 1, "the page goes on where it was");
}

#[test]
fn goes_on_after_a_short_break() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put(
        "/",
        page(
            "<body><script>
            let n = 0;
            setInterval(() => document.body.style.background = `rgb(0, ${n++ % 200}, 255)`, 20);
            </script>",
        ),
    );
    let mut input = rig.open(&settings(format!("{address}/"), ""));
    rig.wait(&mut input, |s| s.at(20, 20)[0] == 255);
    for _ in 0..20 {
        // So short that the page may not notice it.
        input.hide();
        let now = rig.wait(&mut input, |_| true).at(20, 20);
        rig.wait(&mut input, |s| {
            s.at(20, 20)[0] == 255 && s.at(20, 20) != now
        });
    }
}

#[test]
fn frees_itself_from_pages_that_hang() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put(
        "/stuck",
        page(
            "<body style='background: rgb(255, 0, 0)'><script>
            setTimeout(() => { fetch('/busy').finally(() => { for (;;); }) }, 1500);
            </script>",
        ),
    );
    site.put("/good", page("<body style='background: rgb(0, 255, 0)'>"));
    let mut wanted = settings(format!("{address}/stuck"), "");
    let mut input = rig.open(&wanted);
    rig.wait(&mut input, |s| s.at(20, 20) == RED);
    while site.count("/busy") == 0 {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(300));
    drop(input);
    wanted.url = format!("{address}/good");
    let mut input = rig.open(&wanted);
    rig.wait(&mut input, |s| s.at(20, 20) == GREEN);
}

#[test]
fn survives_crashes() {
    let rig = Rig::new();
    let (site, address) = Site::start();
    site.put("/", page(BLOCKS));
    let mut input = rig.open(&settings(format!("{address}/"), ""));
    rig.wait(&mut input, |s| s.at(20, 20) == RED);

    rig.end("renderer");
    let reason = rig.problem(&mut input);
    assert!(reason.contains("crashed"), "{reason}");
    rig.wait(&mut input, |s| s.at(20, 20) == RED);
    assert_eq!(site.count("/"), 2);

    // The browser replaces this process by itself. The picture can be missing for a moment.
    rig.end("gpu-process");
    std::thread::sleep(Duration::from_millis(500));
    rig.wait(&mut input, |s| s.at(20, 20) == RED);

    rig.end("");
    let started = Instant::now();
    let error = loop {
        if let Err(e) = input.poll(&rig.gpu, &rig.renderer) {
            break e;
        }
        assert!(started.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(error.message.contains("ended"), "{error}");
    drop(input);
    // The program opens the source again after such an error.
    let mut input = rig.open(&settings(format!("{address}/"), ""));
    rig.wait(&mut input, |s| s.at(20, 20) == RED);
}
