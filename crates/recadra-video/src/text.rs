//! Text rendering with DirectWrite and Direct2D.

use std::ffi::c_void;

use recadra_core::{Context, Error, Result, Rgba, Size};
use recadra_scenes::{TextAlign, TextSettings, TextVerticalAlign};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::core::{BOOL, HSTRING, IUnknown, Interface, Ref, implement, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::device::Gpu;
use crate::texture::{Texture, TextureFormat};

/// Largest text picture. Longer text is cut off.
const MAX_SIZE: u32 = 8192;

/// Draws text into textures. Belongs to one [`Gpu`].
pub struct TextRenderer {
    context: ID2D1DeviceContext,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
}

fn color(c: Rgba) -> D2D1_COLOR_F {
    let [r, g, b, a] = c.to_f32();
    D2D1_COLOR_F { r, g, b, a }
}

impl TextRenderer {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        // SAFETY: valid device that was created with BGRA support.
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dxgi: IDXGIDevice = gpu.device().cast()?;
            let context = factory
                .CreateDevice(&dxgi)?
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self {
                context,
                factory,
                write,
            })
        }
    }

    fn layout(&self, text: &TextSettings) -> Result<IDWriteTextLayout> {
        // SAFETY: valid factory. Ranges beyond the end of the text are allowed.
        unsafe {
            let weight = if text.style.bold {
                DWRITE_FONT_WEIGHT_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            };
            let style = if text.style.italic {
                DWRITE_FONT_STYLE_ITALIC
            } else {
                DWRITE_FONT_STYLE_NORMAL
            };
            let format = self
                .write
                .CreateTextFormat(
                    &HSTRING::from(&text.font),
                    None,
                    weight,
                    style,
                    DWRITE_FONT_STRETCH_NORMAL,
                    text.size,
                    w!(""),
                )
                .context("The font could not be loaded.")?;
            let (width, height) = match text.area {
                Some(a) => (a.width as f32, a.height as f32),
                None => (MAX_SIZE as f32, MAX_SIZE as f32),
            };
            let wide: Vec<u16> = text.text.encode_utf16().collect();
            let layout = self.write.CreateTextLayout(&wide, &format, width, height)?;
            if text.area.is_none() {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            layout.SetTextAlignment(match text.align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            layout.SetParagraphAlignment(match text.vertical_align {
                TextVerticalAlign::Top => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                TextVerticalAlign::Middle => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                TextVerticalAlign::Bottom => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
            })?;
            let all = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: wide.len() as u32,
            };
            if text.style.underline {
                layout.SetUnderline(true, all)?;
            }
            if text.style.strikethrough {
                layout.SetStrikethrough(true, all)?;
            }
            Ok(layout)
        }
    }

    /// Renders the text. Returns `None` for empty text.
    pub fn render(&self, gpu: &Gpu, text: &TextSettings) -> Result<Option<Texture>> {
        if text.text.trim().is_empty() && text.area.is_none() {
            return Ok(None);
        }
        let layout = self.layout(text)?;
        let outline = text.outline_width;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: valid layout and writable structure.
        unsafe { layout.GetMetrics(&mut metrics) }?;
        // Without a fixed area the picture is as large as the text, plus the outline.
        let (size, origin) = match text.area {
            Some(area) => (area, Vector2 { X: 0.0, Y: 0.0 }),
            None => {
                let side = |v: f32| (v + 2.0 * outline).ceil().clamp(1.0, MAX_SIZE as f32) as u32;
                (
                    Size::new(
                        side(metrics.widthIncludingTrailingWhitespace),
                        side(metrics.height),
                    ),
                    Vector2 {
                        X: outline - metrics.left,
                        Y: outline - metrics.top,
                    },
                )
            }
        };
        let texture = Texture::target(gpu, size, TextureFormat::Bgra)?;
        let surface: IDXGISurface = texture.raw().cast()?;
        let c = &self.context;
        // SAFETY: the surface belongs to the device that `context` was created for.
        // The target is released before returning, also when drawing fails.
        unsafe {
            let bitmap = c.CreateBitmapFromDxgiSurface(
                &surface,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            c.SetTarget(&bitmap);
            c.BeginDraw();
            c.SetTransform(&Matrix3x2::identity());
            // ClearType needs an opaque background, which text over video lacks.
            c.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            c.Clear(Some(
                &text.background.map_or_else(D2D1_COLOR_F::default, color),
            ));
            let drawn = self.draw(&layout, text, origin);
            let ended = c.EndDraw(None, None);
            c.SetTarget(None);
            drawn?;
            ended.context("The text could not be drawn.")?;
        }
        Ok(Some(texture))
    }

    fn draw(&self, layout: &IDWriteTextLayout, text: &TextSettings, origin: Vector2) -> Result<()> {
        // SAFETY: called between BeginDraw and EndDraw with objects of the same
        // factory. The outline renderer only lives during the call.
        unsafe {
            let fill = self
                .context
                .CreateSolidColorBrush(&color(text.color), None)?;
            if text.outline_width > 0.0 {
                let stroke = self
                    .context
                    .CreateSolidColorBrush(&color(text.outline_color), None)?;
                let round = self.factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES1 {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 1.0,
                        dashStyle: D2D1_DASH_STYLE_SOLID,
                        ..Default::default()
                    },
                    None,
                )?;
                let outline: IDWriteTextRenderer = OutlineRenderer {
                    factory: self.factory.clone(),
                    context: self.context.clone(),
                    brush: stroke,
                    // Half of the stroke lies inside the letters and is covered later.
                    width: text.outline_width * 2.0,
                    style: round.into(),
                }
                .into();
                layout.Draw(None, &outline, origin.X, origin.Y)?;
            }
            // Color fonts keep emoji in color.
            self.context.DrawTextLayout(
                origin,
                layout,
                &fill,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
            Ok(())
        }
    }
}

/// Strokes the outline of every glyph.
#[implement(IDWriteTextRenderer)]
struct OutlineRenderer {
    factory: ID2D1Factory1,
    context: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    width: f32,
    style: ID2D1StrokeStyle,
}

impl IDWritePixelSnapping_Impl for OutlineRenderer_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> windows::core::Result<BOOL> {
        Ok(false.into())
    }

    fn GetCurrentTransform(
        &self,
        _: *const c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> windows::core::Result<()> {
        // SAFETY: DirectWrite passes a writable structure.
        unsafe {
            *transform = DWRITE_MATRIX {
                m11: 1.0,
                m22: 1.0,
                ..Default::default()
            };
        }
        Ok(())
    }

    fn GetPixelsPerDip(&self, _: *const c_void) -> windows::core::Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for OutlineRenderer_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        _: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<'_, IUnknown>,
    ) -> windows::core::Result<()> {
        // SAFETY: DirectWrite passes a valid glyph run whose arrays have
        // `glyphCount` entries. The geometry is closed before it is drawn.
        unsafe {
            let run = &*run;
            let Some(face) = run.fontFace.as_ref() else {
                return Err(E_FAIL.into());
            };
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            face.GetGlyphRunOutline(
                run.fontEmSize,
                run.glyphIndices,
                (!run.glyphAdvances.is_null()).then_some(run.glyphAdvances),
                (!run.glyphOffsets.is_null()).then_some(run.glyphOffsets),
                run.glyphCount,
                run.isSideways.as_bool(),
                run.bidiLevel % 2 == 1,
                &sink,
            )?;
            sink.Close()?;
            self.context.SetTransform(&Matrix3x2::translation(x, y));
            self.context
                .DrawGeometry(&path, &self.brush, self.width, &self.style);
            self.context.SetTransform(&Matrix3x2::identity());
        }
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        line: *const DWRITE_UNDERLINE,
        _: Ref<'_, IUnknown>,
    ) -> windows::core::Result<()> {
        // SAFETY: DirectWrite passes a valid structure.
        let line = unsafe { &*line };
        self.stroke_line(x, y + line.offset, line.width, line.thickness);
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        line: *const DWRITE_STRIKETHROUGH,
        _: Ref<'_, IUnknown>,
    ) -> windows::core::Result<()> {
        // SAFETY: DirectWrite passes a valid structure.
        let line = unsafe { &*line };
        self.stroke_line(x, y + line.offset, line.width, line.thickness);
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _: *const c_void,
        _: f32,
        _: f32,
        _: Ref<'_, IDWriteInlineObject>,
        _: BOOL,
        _: BOOL,
        _: Ref<'_, IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

impl OutlineRenderer {
    fn stroke_line(&self, x: f32, y: f32, width: f32, thickness: f32) {
        let rect = D2D_RECT_F {
            left: x,
            top: y,
            right: x + width,
            bottom: y + thickness,
        };
        // SAFETY: called while the context is drawing.
        unsafe {
            self.context
                .DrawRectangle(&rect, &self.brush, self.width, &self.style)
        };
    }
}

/// Installed font families, sorted by name.
pub fn list_fonts() -> Result<Vec<String>> {
    // SAFETY: valid factory. Names are read into buffers of the announced length.
    unsafe {
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut collection = None;
        write.GetSystemFontCollection(&mut collection, false)?;
        let collection = collection.ok_or_else(|| Error::internal("Windows returned no fonts."))?;
        let mut names = Vec::new();
        for index in 0..collection.GetFontFamilyCount() {
            let Ok(strings) = collection
                .GetFontFamily(index)
                .and_then(|f| f.GetFamilyNames())
            else {
                continue;
            };
            let (mut at, mut exists) = (0, BOOL::default());
            let _ = strings.FindLocaleName(w!("en-us"), &mut at, &mut exists);
            let at = if exists.as_bool() { at } else { 0 };
            let Ok(len) = strings.GetStringLength(at) else {
                continue;
            };
            let mut buffer = vec![0u16; len as usize + 1];
            if strings.GetString(at, &mut buffer).is_ok() {
                names.push(String::from_utf16_lossy(&buffer[..len as usize]));
            }
        }
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        Ok(names)
    }
}
