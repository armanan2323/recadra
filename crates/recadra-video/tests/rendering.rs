//! Renders small pictures and compares pixels. By default this uses the software
//! device of Windows, so results are the same everywhere. The ignored test repeats
//! everything on the real graphics card.

use recadra_core::{Rgba, Size, Vec2};
use recadra_scenes::filter::{ChromaKey, ColorCorrection, Sharpen};
use recadra_scenes::{
    Align, Bounds, BoundsMode, Crop, FilterKind, ScaleFilter, TextSettings, Transform,
    TransitionKind, TransitionSettings,
};
use recadra_video::*;

struct Rig {
    gpu: Gpu,
    renderer: Renderer,
}

type Pixel = [u8; 4];

const RED: Pixel = [0, 0, 255, 255];
const GREEN: Pixel = [0, 255, 0, 255];
const BLUE: Pixel = [255, 0, 0, 255];
const WHITE: Pixel = [255, 255, 255, 255];
const BLACK: Pixel = [0, 0, 0, 255];

impl Rig {
    fn new(gpu: Gpu) -> Self {
        let renderer = Renderer::new(&gpu).unwrap();
        Self { gpu, renderer }
    }

    fn picture(&self, w: u32, h: u32, f: impl Fn(u32, u32) -> Pixel) -> Picture {
        let bytes: Vec<u8> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .flat_map(|(x, y)| f(x, y))
            .collect();
        Texture::from_pixels(
            &self.gpu,
            Size::new(w, h),
            TextureFormat::Bgra,
            &bytes,
            w as usize * 4,
        )
        .unwrap()
        .picture(false)
    }

    fn target(&self, w: u32, h: u32) -> Texture {
        Texture::target(&self.gpu, Size::new(w, h), TextureFormat::Bgra).unwrap()
    }

    fn layer(&self, picture: &Picture, transform: &Transform) -> Layer {
        Layer {
            placement: transform.place(picture.size),
            filter: transform.filter,
            picture: picture.clone(),
            opacity: 1.0,
        }
    }

    fn compose(&self, w: u32, h: u32, layers: &[Layer]) -> Shot {
        let target = self.target(w, h);
        self.renderer
            .compose(&self.gpu, &target, [0.0, 0.0, 0.0, 1.0], layers)
            .unwrap();
        self.shot(&target)
    }

    fn shot(&self, texture: &Texture) -> Shot {
        Shot {
            width: texture.size().width,
            data: read_pixels(&self.gpu, texture).unwrap(),
        }
    }
}

struct Shot {
    width: u32,
    data: Vec<u8>,
}

impl Shot {
    fn at(&self, x: u32, y: u32) -> Pixel {
        let i = (y * self.width + x) as usize * 4;
        self.data[i..i + 4].try_into().unwrap()
    }

    #[track_caller]
    fn expect(&self, x: u32, y: u32, want: Pixel, tolerance: u8) {
        let got = self.at(x, y);
        let ok = got
            .iter()
            .zip(want)
            .all(|(a, b)| a.abs_diff(b) <= tolerance);
        assert!(ok, "pixel {x},{y} is {got:?}, expected {want:?}");
    }
}

fn quarters(x: u32, y: u32, w: u32, h: u32) -> Pixel {
    match (x < w / 2, y < h / 2) {
        (true, true) => RED,
        (false, true) => GREEN,
        (true, false) => BLUE,
        (false, false) => WHITE,
    }
}

fn placement(rig: &Rig) {
    let p = rig.picture(8, 8, |x, y| quarters(x, y, 8, 8));

    // Unscaled at a whole position: an exact copy, everything else untouched.
    let t = Transform {
        position: Vec2::new(4.0, 2.0),
        ..Default::default()
    };
    let s = rig.compose(16, 16, &[rig.layer(&p, &t)]);
    s.expect(3, 2, BLACK, 0);
    s.expect(4, 2, RED, 0);
    s.expect(7, 5, RED, 0);
    s.expect(8, 5, GREEN, 0);
    s.expect(4, 6, BLUE, 0);
    s.expect(11, 9, WHITE, 0);
    s.expect(12, 9, BLACK, 0);

    // A quarter turn clockwise around the centre.
    let t = Transform {
        position: Vec2::new(8.0, 8.0),
        align: Align::Center,
        rotation: 90.0,
        ..Default::default()
    };
    let s = rig.compose(16, 16, &[rig.layer(&p, &t)]);
    s.expect(5, 5, BLUE, 2);
    s.expect(10, 5, RED, 2);
    s.expect(10, 10, GREEN, 2);
    s.expect(5, 10, WHITE, 2);

    let t = Transform {
        flip_horizontal: true,
        ..Default::default()
    };
    let s = rig.compose(8, 8, &[rig.layer(&p, &t)]);
    s.expect(0, 0, GREEN, 0);
    s.expect(7, 7, BLUE, 0);

    // Cropping to the green quarter, enlarged with every filter. Nothing from the
    // neighbouring quarters may bleed in.
    for filter in [
        ScaleFilter::Point,
        ScaleFilter::Bilinear,
        ScaleFilter::Bicubic,
        ScaleFilter::Lanczos,
        ScaleFilter::Area,
    ] {
        let t = Transform {
            crop: Crop {
                left: 4,
                bottom: 4,
                ..Default::default()
            },
            scale: Vec2::new(4.0, 4.0),
            filter,
            ..Default::default()
        };
        let s = rig.compose(16, 16, &[rig.layer(&p, &t)]);
        for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15), (8, 8)] {
            s.expect(x, y, GREEN, 1);
        }
    }

    // Letterboxing.
    let wide = rig.picture(16, 8, |_, _| WHITE);
    let t = Transform {
        bounds: Some(Bounds {
            mode: BoundsMode::Fit,
            size: Vec2::new(16.0, 16.0),
            align: Align::Center,
        }),
        ..Default::default()
    };
    let s = rig.compose(16, 16, &[rig.layer(&wide, &t)]);
    s.expect(8, 3, BLACK, 0);
    s.expect(8, 4, WHITE, 0);
    s.expect(8, 11, WHITE, 0);
    s.expect(8, 12, BLACK, 0);
}

fn blending(rig: &Rig) {
    let base = rig.picture(4, 4, |_, _| BLUE);
    // Half transparent red, premultiplied.
    let glass = rig.picture(4, 4, |_, _| [0, 0, 128, 128]);
    let t = Transform::default();
    let s = rig.compose(4, 4, &[rig.layer(&base, &t), rig.layer(&glass, &t)]);
    s.expect(1, 1, [127, 0, 128, 255], 1);

    // The last layer is in front.
    let red = rig.picture(4, 4, |_, _| RED);
    rig.compose(4, 4, &[rig.layer(&red, &t), rig.layer(&base, &t)])
        .expect(1, 1, BLUE, 0);

    let mut faded = rig.layer(&red, &t);
    faded.opacity = 0.5;
    rig.compose(4, 4, &[faded])
        .expect(1, 1, [0, 0, 128, 255], 1);

    // Opaque pictures ignore garbage in the alpha channel.
    let mut odd = rig.picture(4, 4, |_, _| [0, 255, 0, 0]);
    odd.opaque = true;
    rig.compose(4, 4, &[rig.layer(&odd, &t)])
        .expect(1, 1, GREEN, 0);
}

fn scaling(rig: &Rig) {
    // Fine stripes reduced to a quarter must become even grey, not flicker.
    let stripes = rig.picture(64, 64, |x, _| if x % 2 == 0 { WHITE } else { BLACK });
    for filter in [
        ScaleFilter::Bilinear,
        ScaleFilter::Bicubic,
        ScaleFilter::Lanczos,
        ScaleFilter::Area,
    ] {
        let t = Transform {
            scale: Vec2::new(0.25, 0.25),
            filter,
            ..Default::default()
        };
        let s = rig.compose(16, 16, &[rig.layer(&stripes, &t)]);
        for x in 0..16 {
            s.expect(x, 8, [128, 128, 128, 255], 2);
        }
    }
    // Smooth filters keep flat areas exact and stay within range at edges.
    let edge = rig.picture(
        8,
        8,
        |x, _| if x < 4 { BLACK } else { [200, 200, 200, 255] },
    );
    for filter in [ScaleFilter::Bicubic, ScaleFilter::Lanczos] {
        let t = Transform {
            scale: Vec2::new(3.0, 3.0),
            filter,
            ..Default::default()
        };
        let s = rig.compose(24, 24, &[rig.layer(&edge, &t)]);
        s.expect(0, 12, BLACK, 1);
        s.expect(23, 12, [200, 200, 200, 255], 1);
        assert!(s.at(11, 12)[0] < s.at(12, 12)[0]);
    }
}

fn yuv_input(rig: &Rig) {
    // Limited range BT.709: red is 63/102/240, white 235/128/128.
    let size = Size::new(4, 4);
    let luma: Vec<u8> = (0..16).map(|i| if i % 4 < 2 { 63 } else { 235 }).collect();
    let chroma = [102, 240, 128, 128, 102, 240, 128, 128];
    let mut up = FrameUploader::default();
    let picture = up
        .upload(
            &rig.gpu,
            &rig.renderer,
            size,
            &FramePixels::Nv12 {
                luma: &luma,
                luma_stride: 4,
                chroma: &chroma,
                chroma_stride: 4,
                format: YuvFormat::default(),
            },
        )
        .unwrap();
    let s = rig.compose(4, 4, &[rig.layer(&picture, &Transform::default())]);
    s.expect(0, 0, RED, 3);
    s.expect(3, 3, WHITE, 3);

    let row = [63, 102, 63, 240, 235, 128, 235, 128];
    let picture = up
        .upload(
            &rig.gpu,
            &rig.renderer,
            Size::new(4, 1),
            &FramePixels::Yuy2 {
                data: &row,
                stride: 8,
                format: YuvFormat::default(),
            },
        )
        .unwrap();
    let s = rig.compose(4, 1, &[rig.layer(&picture, &Transform::default())]);
    s.expect(0, 0, RED, 3);
    s.expect(3, 0, WHITE, 3);

    // Straight alpha is premultiplied during the upload.
    let picture = up
        .upload(
            &rig.gpu,
            &rig.renderer,
            Size::new(1, 1),
            &FramePixels::Bgra {
                data: &[0, 0, 255, 128],
                stride: 4,
                opaque: false,
            },
        )
        .unwrap();
    rig.compose(1, 1, &[rig.layer(&picture, &Transform::default())])
        .expect(0, 0, [0, 0, 128, 255], 1);
}

fn nv12_output(rig: &Rig) {
    let canvas = rig.picture(16, 16, |x, y| quarters(x, y, 16, 16));
    let mut out: Nv12Readback<i64> = Nv12Readback::new(
        &rig.gpu,
        Size::new(16, 16),
        YuvFormat::default(),
        ScaleFilter::Bicubic,
    )
    .unwrap();
    let mut seen = Vec::new();
    for n in 0..5 {
        assert!(out.submit(&rig.gpu, &rig.renderer, &canvas, n).unwrap());
        let frame = out.take(&rig.gpu, 1, |tag, y, uv| {
            let mut luma = vec![0; 20 * 16];
            y.copy_to(&mut luma, 20);
            let chroma: Vec<Vec<u8>> = uv.rows().map(<[u8]>::to_vec).collect();
            (tag, luma, chroma)
        });
        seen.extend(frame.unwrap());
    }
    while let Some(f) = out
        .take(&rig.gpu, 0, |tag, _, _| (tag, vec![], vec![]))
        .unwrap()
    {
        seen.push(f);
    }
    assert_eq!(
        seen.iter().map(|f| f.0).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4],
        "frames stay in order"
    );
    let (_, luma, chroma) = &seen[0];
    let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
    // Red, green, blue and white in BT.709 limited range.
    assert!(
        near(luma[0], 63) && near(luma[15], 173),
        "{:?}",
        &luma[..16]
    );
    assert!(near(luma[15 * 20], 32) && near(luma[15 * 20 + 15], 235));
    assert!(
        near(chroma[0][0], 102) && near(chroma[0][1], 240),
        "{:?}",
        chroma[0]
    );
    assert!(
        near(chroma[7][0], 240) && near(chroma[7][1], 118),
        "{:?}",
        chroma[7]
    );
    assert!(near(chroma[7][14], 128) && near(chroma[7][15], 128));

    // Scaled output has its own size.
    let mut small: Nv12Readback<()> = Nv12Readback::new(
        &rig.gpu,
        Size::new(8, 8),
        YuvFormat::default(),
        ScaleFilter::Area,
    )
    .unwrap();
    small.submit(&rig.gpu, &rig.renderer, &canvas, ()).unwrap();
    let rows = small
        .take(&rig.gpu, 0, |(), y, _| y.rows().count())
        .unwrap();
    assert_eq!(rows, Some(8));
    assert!(
        Nv12Readback::<()>::new(
            &rig.gpu,
            Size::new(7, 8),
            YuvFormat::default(),
            ScaleFilter::Area
        )
        .is_err()
    );
}

fn effects(rig: &Rig) {
    let run = |picture: &Picture, filters: &[FilterKind]| {
        let mut chain = EffectChain::default();
        let out = chain
            .apply(&rig.gpu, &rig.renderer, picture, filters.iter())
            .unwrap();
        let s = rig.compose(8, 8, &[rig.layer(&out, &Transform::default())]);
        (out.opaque, s)
    };
    let screen = rig.picture(8, 8, |x, _| if x < 4 { GREEN } else { [60, 80, 200, 255] });

    // The key color becomes transparent, the subject keeps its color.
    let (opaque, s) = run(&screen, &[FilterKind::ChromaKey(ChromaKey::default())]);
    assert!(!opaque);
    s.expect(1, 4, BLACK, 2);
    s.expect(7, 4, [60, 80, 200, 255], 3);

    // Two filters in a row both take effect.
    let grey = FilterKind::ColorCorrection(ColorCorrection {
        saturation: -1.0,
        ..Default::default()
    });
    let half = FilterKind::ColorCorrection(ColorCorrection {
        opacity: 0.5,
        ..Default::default()
    });
    let white = rig.picture(8, 8, |_, _| WHITE);
    let (_, s) = run(&white, &[grey, half]);
    s.expect(4, 4, [128, 128, 128, 255], 2);

    // Sharpening leaves flat areas alone and raises contrast at edges.
    let edge = rig.picture(8, 8, |x, _| {
        if x < 4 {
            [100, 100, 100, 255]
        } else {
            [150, 150, 150, 255]
        }
    });
    let (_, s) = run(&edge, &[FilterKind::Sharpen(Sharpen { amount: 0.5 })]);
    s.expect(1, 4, [100, 100, 100, 255], 1);
    s.expect(3, 4, [75, 75, 75, 255], 2);
    s.expect(4, 4, [175, 175, 175, 255], 2);

    // An opaque source with a meaningless alpha channel survives a filter.
    let mut odd = rig.picture(8, 8, |_, _| [40, 50, 60, 0]);
    odd.opaque = true;
    let (opaque, s) = run(&odd, &[FilterKind::Sharpen(Sharpen { amount: 0.5 })]);
    assert!(opaque);
    s.expect(4, 4, [40, 50, 60, 255], 1);
}

fn transitions(rig: &Rig) {
    let a = rig.picture(64, 4, |_, _| RED);
    let b = rig.picture(64, 4, |_, _| BLUE);
    let run = |kind, progress| {
        let target = rig.target(64, 4);
        let settings = TransitionSettings {
            kind,
            duration_ms: 300,
            color: Rgba::BLACK,
        };
        rig.renderer
            .transition(&rig.gpu, &target, &a, &b, &settings, progress)
            .unwrap();
        rig.shot(&target)
    };
    use TransitionKind::*;
    for kind in [
        Fade,
        FadeToColor,
        SlideLeft,
        SlideRight,
        WipeLeft,
        WipeRight,
    ] {
        for x in [0, 32, 63] {
            run(kind, 0.0).expect(x, 1, RED, 0);
            run(kind, 1.0).expect(x, 1, BLUE, 0);
        }
    }
    run(Fade, 0.5).expect(10, 1, [128, 0, 128, 255], 1);
    run(FadeToColor, 0.5).expect(10, 1, BLACK, 1);
    // Moving left: the new picture comes in from the right.
    let s = run(SlideLeft, 0.25);
    s.expect(20, 1, RED, 0);
    s.expect(60, 1, BLUE, 0);
    let s = run(WipeRight, 0.25);
    s.expect(4, 1, BLUE, 0);
    s.expect(40, 1, RED, 0);
    run(Cut, 0.0).expect(10, 1, BLUE, 0);
}

fn text(rig: &Rig) {
    let writer = TextRenderer::new(&rig.gpu).unwrap();
    let mut settings = TextSettings {
        text: "HHH".into(),
        size: 40.0,
        ..Default::default()
    };
    let plain = writer.render(&rig.gpu, &settings).unwrap().unwrap();
    let ink = |t: &Texture, want: fn(Pixel) -> bool| {
        let s = rig.shot(t);
        s.data
            .chunks(4)
            .filter(|p| want((*p).try_into().unwrap()))
            .count()
    };
    assert!(
        plain.size().width > 40 && plain.size().height > 30,
        "{}",
        plain.size()
    );
    assert!(ink(&plain, |p| p == WHITE) > 100);
    assert!(
        ink(&plain, |p| p == [0; 4]) > 100,
        "the background is transparent"
    );

    settings.outline_width = 4.0;
    settings.outline_color = Rgba::rgb(255, 0, 0);
    let outlined = writer.render(&rig.gpu, &settings).unwrap().unwrap();
    assert!(outlined.size().width >= plain.size().width + 8);
    assert!(ink(&outlined, |p| p == RED) > 100);
    assert!(
        ink(&outlined, |p| p == WHITE) > 100,
        "the letters stay on top of the outline"
    );

    settings.area = Some(Size::new(200, 100));
    settings.background = Some(Rgba::rgb(0, 0, 255));
    let boxed = writer.render(&rig.gpu, &settings).unwrap().unwrap();
    assert_eq!(boxed.size(), Size::new(200, 100));
    rig.shot(&boxed).expect(199, 99, BLUE, 0);

    let empty = TextSettings {
        text: "  ".into(),
        ..Default::default()
    };
    assert!(writer.render(&rig.gpu, &empty).unwrap().is_none());
    // A missing font falls back to another one instead of failing.
    let odd = TextSettings {
        font: "No Such Font".into(),
        text: "x".into(),
        ..Default::default()
    };
    assert!(writer.render(&rig.gpu, &odd).unwrap().is_some());
}

macro_rules! software {
    ($($name:ident),*) => { mod software { $(
        #[test]
        fn $name() { super::$name(&super::Rig::new(recadra_video::Gpu::open_software().unwrap())); }
    )* } };
}
software!(
    placement,
    blending,
    scaling,
    yuv_input,
    nv12_output,
    effects,
    transitions,
    text
);

#[test]
#[ignore = "hardware: needs a graphics card"]
fn everything_on_the_real_graphics_card() {
    for adapter in list_adapters().unwrap() {
        if adapter.is_software {
            continue;
        }
        println!("{}", adapter.name);
        let rig = Rig::new(Gpu::open(Some(&adapter.name)).unwrap());
        for check in [
            placement,
            blending,
            scaling,
            yuv_input,
            nv12_output,
            effects,
            transitions,
            text,
        ] {
            check(&rig);
        }
        assert!(rig.gpu.lost_reason().is_none());
    }
}

#[test]
fn invalid_pixel_data_is_refused() {
    let gpu = Gpu::open_software().unwrap();
    let make = |len: usize, stride| {
        Texture::from_pixels(
            &gpu,
            Size::new(4, 4),
            TextureFormat::Bgra,
            &vec![0; len],
            stride,
        )
    };
    assert!(make(64, 16).is_ok());
    assert!(make(63, 16).is_err());
    assert!(make(64, 15).is_err());
}

#[test]
fn fonts_are_listed() {
    let fonts = list_fonts().unwrap();
    assert!(
        fonts.iter().any(|f| f == "Segoe UI"),
        "{} fonts",
        fonts.len()
    );
}
