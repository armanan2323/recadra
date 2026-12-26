//! Windows Graphics Capture.

use recadra_core::{Context, Error, ErrorKind, Result, Size, Timestamp, now};
use recadra_devices::window::client_insets;
use recadra_devices::{DisplayInfo, init_com};
use recadra_video::{Gpu, Picture, Renderer, Texture, TextureFormat};
use windows::Foundation::TimeSpan;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::core::{Interface, factory};

use crate::{InputStatus, VideoInput};

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// Frames that Windows may prepare ahead. Two are enough, because every frame is
/// copied and returned at once.
const BUFFERS: i32 = 2;

/// The first frame after a resize is often incomplete, and a window that does not
/// change any more sends no other. The capture is restarted when no frames arrive for
/// this time, because a new capture always begins with a complete frame.
const RESIZE_QUIET_NS: i64 = 100_000_000;

/// Frames after a resize that prove that the window keeps updating by itself.
const RESIZE_FRAMES: u32 = 3;

/// Captures one display, window or visual.
pub struct GraphicsCapture {
    target: Target,
    item: GraphicsCaptureItem,
    stream: Stream,
    cursor: bool,
    /// Leave out the title bar and borders of the window.
    client_only: bool,
    /// Pixels to leave out at each edge: left, top, right, bottom.
    insets: [u32; 4],
    copy: Option<Texture>,
    /// Content size of the latest frame, before insets.
    content: Size,
    /// Time of the latest frame and number of frames since the last resize. `None`
    /// once the picture is known to be complete.
    resizing: Option<(Timestamp, u32)>,
}

#[derive(Clone, Copy)]
enum Target {
    Display(HMONITOR),
    Window(HWND),
    /// Something that this program composes itself and that no window shows.
    Visual,
}

// SAFETY: handles are plain numbers that are valid on every thread.
unsafe impl Send for Target {}

/// A running capture session. Ends when it is dropped.
struct Stream {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
}

impl Stream {
    fn start(gpu: &Gpu, item: &GraphicsCaptureItem, cursor: bool) -> Result<Self> {
        let size = at_least_one(item.Size()?);
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device(gpu)?,
            FORMAT,
            BUFFERS,
            size,
        )?;
        let session = pool.CreateCaptureSession(item)?;
        session.SetIsCursorCaptureEnabled(cursor)?;
        // Both need recent versions of Windows 11 and only improve the result: no
        // colored frame around the captured area, and more than 60 updates per second.
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000 });
        session
            .StartCapture()
            .context("Windows did not allow the capture to start.")?;
        Ok(Self {
            pool,
            session,
            size,
        })
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Ends the capture immediately instead of when the last reference goes away.
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Creates the objects that say what is captured.
fn items() -> Result<IGraphicsCaptureItemInterop> {
    init_com();
    Ok(factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?)
}

/// The device in the form that WinRT expects.
fn winrt_device(gpu: &Gpu) -> Result<IDirect3DDevice> {
    let dxgi: IDXGIDevice = gpu.device().cast()?;
    // SAFETY: valid DXGI device.
    Ok(unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?.cast()?)
}

/// True when this Windows version supports the capture API.
pub fn is_supported() -> bool {
    init_com();
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

impl GraphicsCapture {
    /// Captures a whole display.
    pub fn display(gpu: &Gpu, display: &DisplayInfo, cursor: bool) -> Result<Self> {
        let handle = HMONITOR(display.handle as *mut _);
        // SAFETY: a stale handle makes the call fail.
        let item = unsafe { items()?.CreateForMonitor(handle) }
            .context("The display cannot be captured.")?;
        Self::start(gpu, Target::Display(handle), item, cursor, false)
    }

    /// Captures a window, also while other windows cover it.
    pub fn window(gpu: &Gpu, handle: isize, cursor: bool, client_only: bool) -> Result<Self> {
        let handle = HWND(handle as *mut _);
        // SAFETY: a stale handle makes the call fail.
        let item = unsafe { items()?.CreateForWindow(handle) }
            .context("This window cannot be captured.")?;
        Self::start(gpu, Target::Window(handle), item, cursor, client_only)
    }

    /// Captures a visual of this program, with its transparency.
    pub(crate) fn visual(gpu: &Gpu, item: GraphicsCaptureItem) -> Result<Self> {
        Self::start(gpu, Target::Visual, item, false, false)
    }

    fn start(
        gpu: &Gpu,
        target: Target,
        item: GraphicsCaptureItem,
        cursor: bool,
        client_only: bool,
    ) -> Result<Self> {
        Ok(Self {
            target,
            stream: Stream::start(gpu, &item, cursor)?,
            item,
            cursor,
            client_only,
            insets: [0; 4],
            copy: None,
            content: Size::default(),
            resizing: None,
        })
    }

    /// True after the captured window was closed or the display was removed.
    ///
    /// The capture API has an event for this, but it only arrives on threads that
    /// process window messages.
    pub fn is_closed(&self) -> bool {
        // SAFETY: both functions accept stale handles.
        unsafe {
            match self.target {
                Target::Window(w) => !IsWindow(Some(w)).as_bool(),
                Target::Display(m) => {
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    !GetMonitorInfoW(m, &mut info).as_bool()
                }
                Target::Visual => false,
            }
        }
    }

    /// Takes the newest waiting frame and copies it. Returns whether there was one.
    pub fn update(&mut self, gpu: &Gpu) -> Result<bool> {
        let mut newest: Option<Direct3D11CaptureFrame> = None;
        // An empty queue is reported as an error without a failure code.
        while let Ok(frame) = self.stream.pool.TryGetNextFrame() {
            if let Some(old) = newest.replace(frame) {
                let _ = old.Close();
            }
        }
        let Some(frame) = newest else {
            if self
                .resizing
                .is_some_and(|(t, _)| now() - t > RESIZE_QUIET_NS)
            {
                self.resizing = None;
                self.stream = Stream::start(gpu, &self.item, self.cursor)?;
            }
            return Ok(false);
        };
        let result = self.copy_frame(gpu, &frame);
        let size = frame.ContentSize();
        // Returns the buffer to Windows.
        let _ = frame.Close();
        result?;
        let size = at_least_one(size?);
        if size != self.stream.size {
            self.stream
                .pool
                .Recreate(&winrt_device(gpu)?, FORMAT, BUFFERS, size)?;
            self.stream.size = size;
            self.resizing = Some((now(), 0));
        } else if let Some((_, frames)) = self.resizing {
            self.resizing = (frames + 1 < RESIZE_FRAMES).then(|| (now(), frames + 1));
        }
        Ok(true)
    }

    fn copy_frame(&mut self, gpu: &Gpu, frame: &Direct3D11CaptureFrame) -> Result<()> {
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: capture surfaces are always Direct3D 11 textures.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }?;
        // After a resize the content can be larger than the buffer for one frame.
        let content = frame.ContentSize()?;
        let width = content.Width.clamp(1, self.stream.size.Width) as u32;
        let height = content.Height.clamp(1, self.stream.size.Height) as u32;
        // Borders change with the size, for example when a window is maximized.
        if self.content != Size::new(width, height) {
            self.content = Size::new(width, height);
            self.insets = match self.target {
                Target::Window(w) if self.client_only => {
                    client_insets(w.0 as isize).unwrap_or_default()
                }
                _ => [0; 4],
            };
        }
        let [l, t, r, b] = self.insets;
        let (left, top) = (l.min(width - 1), t.min(height - 1));
        let right = width.saturating_sub(r).max(left + 1);
        let bottom = height.saturating_sub(b).max(top + 1);
        let size = Size::new(right - left, bottom - top);
        let copy = match &self.copy {
            Some(t) if t.size() == size => t,
            _ => self
                .copy
                .insert(Texture::target(gpu, size, TextureFormat::Bgra)?),
        };
        // SAFETY: the box lies inside the source and has the size of the target.
        // Both textures use the same format.
        unsafe {
            gpu.context().CopySubresourceRegion(
                copy.raw(),
                0,
                0,
                0,
                0,
                &texture,
                0,
                Some(&D3D11_BOX {
                    left,
                    top,
                    front: 0,
                    right,
                    bottom,
                    back: 1,
                }),
            );
        }
        Ok(())
    }

    /// The latest picture.
    pub fn picture(&self) -> Option<Picture> {
        // Windows can have transparent corners.
        let opaque = matches!(self.target, Target::Display(_));
        self.copy.as_ref().map(|t| t.picture(opaque))
    }
}

fn at_least_one(size: SizeInt32) -> SizeInt32 {
    SizeInt32 {
        Width: size.Width.max(1),
        Height: size.Height.max(1),
    }
}

impl VideoInput for GraphicsCapture {
    fn poll(&mut self, gpu: &Gpu, _: &Renderer) -> Result<Option<Picture>> {
        if self.is_closed() {
            return Err(Error::new(
                ErrorKind::DeviceLost,
                "The display was disconnected.",
            ));
        }
        self.update(gpu)?;
        Ok(self.picture())
    }

    fn status(&self) -> InputStatus {
        if self.copy.is_some() {
            InputStatus::Live
        } else {
            InputStatus::Starting
        }
    }
}
