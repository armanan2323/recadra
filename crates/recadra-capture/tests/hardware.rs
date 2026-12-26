//! Tests that need a desktop session, a display or a camera.
//!
//! They look at a window that they create themselves. Nothing that is captured is
//! written to disk.

use std::time::{Duration, Instant};

use recadra_capture::*;
use recadra_core::{ErrorKind, Size};
use recadra_scenes::source::{CameraSettings, DisplaySettings, GameSettings};
use recadra_scenes::{CaptureMethod, GameCaptureMode};
use recadra_video::{Gpu, Picture, Renderer, Texture, TextureFormat, read_pixels};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

unsafe extern "system" fn window_proc(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: standard window procedure for a window of this process.
    unsafe {
        match msg {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(w, &mut paint);
                let mut area = RECT::default();
                let _ = GetClientRect(w, &mut area);
                let green = CreateSolidBrush(COLORREF(0x00FF00));
                FillRect(dc, &area, green);
                // The left half is red.
                area.right /= 2;
                let red = CreateSolidBrush(COLORREF(0x0000FF));
                FillRect(dc, &area, red);
                let _ = DeleteObject(green.into());
                let _ = DeleteObject(red.into());
                let _ = EndPaint(w, &paint);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(w, msg, wp, lp),
        }
    }
}

/// A colored window with a thread that handles its messages.
struct TestWindow {
    handle: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TestWindow {
    fn open(style: WINDOW_STYLE, area: Option<(i32, i32, i32, i32)>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // SAFETY: plain window creation and message loop on one thread.
            unsafe {
                let instance = GetModuleHandleW(None).unwrap();
                let class = WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance.into(),
                    lpszClassName: w!("RecadraCaptureTest"),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let (x, y, width, height) = area.unwrap_or((120, 120, 400, 300));
                let handle = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                    PCWSTR(class.lpszClassName.0),
                    w!("Recadra capture test"),
                    style | WS_VISIBLE,
                    x,
                    y,
                    width,
                    height,
                    None,
                    None,
                    Some(instance.into()),
                    None,
                )
                .unwrap();
                tx.send(handle.0 as isize).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    DispatchMessageW(&message);
                }
            }
        });
        Self {
            handle: rx.recv().unwrap(),
            thread: Some(thread),
        }
    }

    fn handle(&self) -> HWND {
        HWND(self.handle as *mut _)
    }

    fn resize(&self, width: i32, height: i32) {
        // SAFETY: valid window.
        unsafe {
            SetWindowPos(
                self.handle(),
                None,
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOACTIVATE,
            )
            .unwrap();
            let _ = InvalidateRect(Some(self.handle()), None, true);
        }
    }

    fn close(&mut self) {
        if let Some(thread) = self.thread.take() {
            // SAFETY: valid window. The window procedure ends the message loop.
            unsafe { PostMessageW(Some(self.handle()), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
            thread.join().unwrap();
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        self.close();
    }
}

struct Rig {
    gpu: Gpu,
    renderer: Renderer,
}

impl Rig {
    fn new() -> Self {
        // Coordinates are physical pixels, like in the app.
        // SAFETY: no windows exist on this thread yet.
        unsafe {
            use windows::Win32::UI::HiDpi::*;
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let gpu = Gpu::open(None).unwrap();
        let renderer = Renderer::new(&gpu).unwrap();
        Self { gpu, renderer }
    }

    /// Polls like the graphics thread until `done` accepts a picture.
    fn wait(&self, input: &mut dyn VideoInput, done: impl Fn(&Shot) -> bool) -> Shot {
        let end = Instant::now() + Duration::from_secs(5);
        let mut last = None;
        while Instant::now() < end {
            if let Some(picture) = input.poll(&self.gpu, &self.renderer).unwrap() {
                let shot = self.shot(&picture);
                if done(&shot) {
                    return shot;
                }
                let Size {
                    width: w,
                    height: h,
                } = shot.size;
                last = Some((
                    shot.size,
                    [
                        shot.at(2, 2),
                        shot.at(2, h - 3),
                        shot.at(w - 3, 2),
                        shot.at(w - 3, h - 3),
                        shot.at(w / 2 - 4, 40),
                        shot.at(w / 2 + 4, 40),
                    ],
                ));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        panic!(
            "no matching picture arrived, last size {last:?}, {:?}",
            input.status()
        );
    }

    fn shot(&self, picture: &Picture) -> Shot {
        let target = Texture::target(&self.gpu, picture.size, TextureFormat::Bgra).unwrap();
        self.renderer
            .scale(
                &self.gpu,
                picture,
                &target,
                recadra_scenes::ScaleFilter::Point,
            )
            .unwrap();
        Shot {
            size: picture.size,
            data: read_pixels(&self.gpu, &target).unwrap(),
        }
    }
}

struct Shot {
    size: Size,
    data: Vec<u8>,
}

impl Shot {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y * self.size.width + x) as usize * 4;
        self.data[i..i + 4].try_into().unwrap()
    }

    /// Red on the left and green on the right, right up to the corners.
    fn is_client_area(&self) -> bool {
        let Size {
            width: w,
            height: h,
        } = self.size;
        self.at(2, 2) == RED
            && self.at(2, h - 3) == RED
            && self.at(w - 3, 2) == GREEN
            && self.at(w - 3, h - 3) == GREEN
    }
}

#[test]
#[ignore = "hardware: needs a desktop session"]
fn a_window_is_captured_resized_and_closed() {
    let rig = Rig::new();
    let mut window = TestWindow::open(WS_OVERLAPPEDWINDOW, None);
    let mut input = WindowInput::for_handle(&rig.gpu, window.handle, false, true).unwrap();
    let first = rig.wait(&mut input, Shot::is_client_area);
    assert_eq!(input.status(), InputStatus::Live);
    assert!(
        first.size.width < 400 && first.size.height < 300,
        "no title bar: {}",
        first.size
    );

    window.resize(640, 480);
    let second = rig.wait(&mut input, |s| s.size.width > 500 && s.is_client_area());
    assert_eq!(second.size.width - first.size.width, 240);
    assert_eq!(second.size.height - first.size.height, 180);

    // With the frame, the picture is larger and has a title bar.
    let mut whole = WindowInput::for_handle(&rig.gpu, window.handle, false, false).unwrap();
    let with_frame = rig.wait(&mut whole, |s| {
        s.at(s.size.width / 4, s.size.height / 2) == RED
    });
    assert!(with_frame.size.height > second.size.height);

    window.close();
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        match input.poll(&rig.gpu, &rig.renderer) {
            Err(e) => {
                assert_eq!(e.kind, ErrorKind::NotFound);
                break;
            }
            Ok(_) => assert!(Instant::now() < end, "closing the window went unnoticed"),
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

#[test]
#[ignore = "hardware: needs a display"]
fn displays_are_captured_with_both_methods() {
    let rig = Rig::new();
    let display = recadra_devices::find_display("").unwrap();
    // A window at a known place shows that position and colors are right.
    let window = TestWindow::open(WS_POPUP, Some((display.x + 200, display.y + 200, 200, 100)));
    for (method, required) in [
        (CaptureMethod::GraphicsCapture, true),
        (CaptureMethod::DesktopDuplication, false),
    ] {
        let settings = DisplaySettings {
            method,
            capture_cursor: false,
            ..Default::default()
        };
        let mut input = match open_display(&rig.gpu, &settings) {
            Ok(input) => input,
            // The display may be connected to another graphics card.
            Err(e) if !required && e.kind == ErrorKind::Unsupported => {
                println!("{method:?}: {e}");
                continue;
            }
            Err(e) => panic!("{method:?}: {}", e.log_line()),
        };
        window.resize(200, 100);
        let shot = rig.wait(&mut *input, |s| {
            s.at(210, 210) == RED && s.at(210, 290) == RED && s.at(390, 210) == GREEN
        });
        assert_eq!(shot.size, Size::new(display.width, display.height));
        println!("{method:?}: {} on {}", shot.size, rig.gpu.adapter().name);
    }
}

#[test]
#[ignore = "hardware: needs a display"]
fn duplication_works_on_the_card_that_drives_the_display() {
    let display = recadra_devices::find_display("").unwrap();
    for adapter in recadra_video::list_adapters().unwrap() {
        if adapter.is_software {
            continue;
        }
        let gpu = Gpu::open(Some(&adapter.name)).unwrap();
        let renderer = Renderer::new(&gpu).unwrap();
        let rig = Rig { gpu, renderer };
        let mut input = match DuplicationInput::open(&rig.gpu, &display, true) {
            Ok(input) => input,
            Err(e) => {
                assert_eq!(e.kind, ErrorKind::Unsupported, "{}", e.log_line());
                println!("{}: {e}", adapter.name);
                continue;
            }
        };
        let window = TestWindow::open(WS_POPUP, Some((display.x + 200, display.y + 200, 200, 100)));
        rig.wait(&mut input, |s| {
            s.at(210, 210) == RED && s.at(390, 290) == GREEN
        });
        println!("{}: works", adapter.name);
        drop(window);
        return;
    }
    // Expected on laptops with two graphics cards. Setting the environment variable
    // SHIM_MCCOMPAT=0x800000000 runs this test on the integrated one.
    println!("desktop duplication is not available");
}

#[test]
#[ignore = "hardware: needs a desktop session"]
fn a_fullscreen_program_is_found() {
    let rig = Rig::new();
    let settings = GameSettings {
        mode: GameCaptureMode::AnyFullscreen,
        target: None,
        capture_cursor: false,
    };
    let mut input = GameInput::new(&settings);
    let _ = input.poll(&rig.gpu, &rig.renderer).unwrap();
    // Without a game there is an explanation instead of a picture.
    if let InputStatus::Waiting { reason } = input.status() {
        assert!(reason.contains("fills the screen"), "{reason}");
    }
}

#[test]
#[ignore = "hardware: needs a camera"]
fn the_camera_delivers_pictures_and_is_released() {
    let rig = Rig::new();
    let cameras = recadra_devices::list_cameras().unwrap();
    let Some(camera) = cameras
        .iter()
        .find(|c| c.name.contains("USB"))
        .or(cameras.first())
    else {
        println!("no camera");
        return;
    };
    let settings = CameraSettings {
        device_id: camera.id.clone(),
        device_name: camera.name.clone(),
        format: None,
    };
    // Opening it twice in a row shows that the first use released the camera.
    for _ in 0..2 {
        let mut input = CameraInput::open(&settings);
        let start = Instant::now();
        let (mut frames, mut size) = (0, Size::default());
        while start.elapsed() < Duration::from_secs(8) && frames < 10 {
            if let Some(picture) = input.poll(&rig.gpu, &rig.renderer).unwrap() {
                size = picture.size;
                frames += 1;
            }
            std::thread::sleep(Duration::from_millis(33));
        }
        assert!(frames >= 10, "{} delivered nothing", camera.name);
        println!("{}: {size} after {:?}", camera.name, start.elapsed());
        drop(input);
        std::thread::sleep(Duration::from_millis(500));
    }
}
