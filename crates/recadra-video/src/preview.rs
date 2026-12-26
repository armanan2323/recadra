//! The preview picture inside the application window.
//!
//! The preview is a DirectComposition visual attached to the main window *behind*
//! its child windows. The user interface is a WebView2 child window with a
//! transparent background, so it leaves a hole where the preview shows through and
//! can still draw menus, dialogs and transform handles on top of it. Frames never
//! pass through the web view.

use recadra_core::{Context, Result, Size};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

use crate::device::Gpu;

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const BUFFERS: u32 = 3;

pub struct PreviewSurface {
    composition: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual2,
    swapchain: IDXGISwapChain1,
    view: Option<ID3D11RenderTargetView>,
    size: Size,
    position: (i32, i32),
    visible: bool,
}

impl PreviewSurface {
    /// Attaches a preview to the window with handle `hwnd`.
    ///
    /// The window must belong to this process, outlive the surface, and have been
    /// created with `WS_EX_NOREDIRECTIONBITMAP`. Otherwise its own background is
    /// drawn between the preview and the user interface.
    pub fn new(gpu: &Gpu, hwnd: isize) -> Result<Self> {
        let size = Size::new(16, 16);
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.width,
            Height: size.height,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        // SAFETY: all interfaces come from successful calls, and `hwnd` is a window
        // of this process. `topmost = false` places the visual behind child windows.
        unsafe {
            let dxgi: IDXGIDevice = gpu.device().cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let swapchain = factory
                .CreateSwapChainForComposition(gpu.device(), &desc, None)
                .context("The preview surface could not be created.")?;
            let composition: IDCompositionDesktopDevice = DCompositionCreateDevice3(&dxgi)?;
            let target = composition
                .CreateTargetForHwnd(HWND(hwnd as *mut _), false)
                .context("The preview could not be attached to the window.")?;
            let visual: IDCompositionVisual2 = composition.CreateVisual()?;
            visual.SetContent(&swapchain)?;
            target.SetRoot(&visual)?;
            composition.Commit()?;
            Ok(Self {
                composition,
                _target: target,
                visual,
                swapchain,
                view: None,
                size,
                position: (0, 0),
                visible: false,
            })
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Moves and resizes the preview, in physical pixels of the window's client
    /// area. An empty size hides it.
    pub fn set_bounds(&mut self, gpu: &Gpu, x: i32, y: i32, size: Size) -> Result<()> {
        let visible = !size.is_empty();
        let moved = self.position != (x, y);
        let resized = visible && self.size != size;
        if !moved && !resized && visible == self.visible {
            return Ok(());
        }
        // SAFETY: every reference to the back buffer is released before resizing,
        // as DXGI requires. The interfaces are valid.
        unsafe {
            if resized {
                self.view = None;
                gpu.context().ClearState();
                self.swapchain
                    .ResizeBuffers(
                        BUFFERS,
                        size.width,
                        size.height,
                        FORMAT,
                        DXGI_SWAP_CHAIN_FLAG(0),
                    )
                    .context("The preview could not be resized.")?;
                self.size = size;
            }
            if visible {
                self.visual.SetContent(&self.swapchain)?;
            } else {
                self.visual.SetContent(None)?;
            }
            self.visual.SetOffsetX2(x as f32)?;
            self.visual.SetOffsetY2(y as f32)?;
            self.composition.Commit()?;
        }
        self.position = (x, y);
        self.visible = visible;
        Ok(())
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Render target for the next preview frame.
    pub fn back_buffer(&mut self, gpu: &Gpu) -> Result<ID3D11RenderTargetView> {
        if let Some(view) = &self.view {
            return Ok(view.clone());
        }
        // SAFETY: buffer zero always exists. With the flip model it refers to the
        // current back buffer, so one view stays valid until the next resize.
        let view = unsafe {
            let texture: ID3D11Texture2D = self.swapchain.GetBuffer(0)?;
            let mut view = None;
            gpu.device()
                .CreateRenderTargetView(&texture, None, Some(&mut view))?;
            view
        };
        let view = view.ok_or_else(|| recadra_core::Error::internal("No preview target."))?;
        self.view = Some(view.clone());
        Ok(view)
    }

    /// Shows the rendered frame. Never waits for the display: when the compositor
    /// is busy, the frame replaces the one that is still queued.
    pub fn present(&self) -> Result<()> {
        // SAFETY: valid swap chain.
        let result = unsafe { self.swapchain.Present(0, DXGI_PRESENT(0)) };
        result.ok().context("The preview could not be shown.")
    }
}
