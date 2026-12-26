//! Placement of a source on the canvas.
//!
//! The same arithmetic runs in the compositor (Rust) and in the preview overlay
//! that draws handles (TypeScript). `tests/fixtures/transforms.json` holds shared
//! test vectors that keep both in agreement.

use recadra_core::{Affine2, Error, Result, Size, Vec2};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Largest coordinate, scale or crop accepted. Keeps matrices well-conditioned.
const LIMIT: f32 = 100_000.0;

/// Anchor points, used for both position and bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Align {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Align {
    /// Anchor as a fraction of width and height.
    pub fn factors(self) -> Vec2 {
        let (x, y) = match self {
            Align::TopLeft => (0.0, 0.0),
            Align::Top => (0.5, 0.0),
            Align::TopRight => (1.0, 0.0),
            Align::Left => (0.0, 0.5),
            Align::Center => (0.5, 0.5),
            Align::Right => (1.0, 0.5),
            Align::BottomLeft => (0.0, 1.0),
            Align::Bottom => (0.5, 1.0),
            Align::BottomRight => (1.0, 1.0),
        };
        Vec2::new(x, y)
    }
}

/// Pixels removed from each edge of the source, before scaling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Crop {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Crop {
    /// The part of `size` that stays visible. At least one pixel always remains.
    pub fn visible(self, size: Size) -> Size {
        Size::new(
            size.width
                .saturating_sub(self.left.saturating_add(self.right))
                .max(1),
            size.height
                .saturating_sub(self.top.saturating_add(self.bottom))
                .max(1),
        )
    }

    /// Limits the crop to `size`, so opposite edges never cross.
    pub fn clamped(self, size: Size) -> Self {
        let left = self.left.min(size.width.saturating_sub(1));
        let top = self.top.min(size.height.saturating_sub(1));
        Self {
            left,
            top,
            right: self.right.min(size.width.saturating_sub(left + 1)),
            bottom: self.bottom.min(size.height.saturating_sub(top + 1)),
        }
    }
}

/// How a source fills its bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BoundsMode {
    /// Fill the box and ignore the aspect ratio.
    Stretch,
    /// Largest size that fits inside the box.
    Fit,
    /// Smallest size that covers the box. The excess is cut off.
    Fill,
    /// Match the width of the box.
    FitWidth,
    /// Match the height of the box.
    FitHeight,
    /// Shrink to fit, but never enlarge.
    MaxOnly,
}

/// A fixed box on the canvas that the source adapts to when its size changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Bounds {
    pub mode: BoundsMode,
    pub size: Vec2,
    /// Position of the source inside the box.
    pub align: Align,
}

/// Resampling filter used when a source is not shown at its original size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ScaleFilter {
    /// Hard pixel edges, for pixel art.
    Point,
    Bilinear,
    #[default]
    Bicubic,
    /// Sharpest result, highest GPU cost.
    Lanczos,
    /// Averages all covered pixels. Best for strong reductions.
    Area,
}

/// Placement of an item on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Transform {
    /// Canvas position of the anchor point.
    pub position: Vec2,
    /// Which point of the item sits at `position`, and the centre of rotation.
    pub align: Align,
    pub scale: Vec2,
    /// Clockwise, in degrees.
    pub rotation: f32,
    pub crop: Crop,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub bounds: Option<Bounds>,
    pub filter: ScaleFilter,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            align: Align::TopLeft,
            scale: Vec2::ONE,
            rotation: 0.0,
            crop: Crop::default(),
            flip_horizontal: false,
            flip_vertical: false,
            bounds: None,
            filter: ScaleFilter::default(),
        }
    }
}

/// A transform resolved for a source of a known size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Maps the unit square to canvas pixels.
    pub matrix: Affine2,
    /// Visible part of the source in pixels: left, top, right, bottom.
    pub source_rect: [f32; 4],
    /// Size on the canvas before rotation.
    pub size: Vec2,
}

impl Placement {
    /// Canvas positions of the corners, clockwise from the top left.
    pub fn corners(&self) -> [Vec2; 4] {
        [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .map(|(x, y)| self.matrix.apply(Vec2::new(x, y)))
    }
}

impl Transform {
    /// Rejects values that cannot be displayed.
    pub fn validate(&self) -> Result<()> {
        let mut values = vec![
            self.position.x,
            self.position.y,
            self.scale.x,
            self.scale.y,
            self.rotation,
        ];
        if let Some(b) = &self.bounds {
            values.extend([b.size.x, b.size.y]);
            if b.size.x < 1.0 || b.size.y < 1.0 {
                return Err(Error::invalid(
                    "The bounding box must be at least 1 pixel in size.",
                ));
            }
        }
        if values.iter().any(|v| !v.is_finite() || v.abs() > LIMIT) {
            return Err(Error::invalid("The position or size is out of range."));
        }
        if self.scale.x <= 0.0 || self.scale.y <= 0.0 {
            return Err(Error::invalid("The scale must be greater than zero."));
        }
        Ok(())
    }

    /// Resolves the transform for a source of `native` size.
    pub fn place(&self, native: Size) -> Placement {
        let crop = self.crop.clamped(native);
        let visible = crop.visible(native);
        let (vw, vh) = (visible.width as f32, visible.height as f32);
        let mut rect = [
            crop.left as f32,
            crop.top as f32,
            crop.left as f32 + vw,
            crop.top as f32 + vh,
        ];

        // `outer` is what alignment and rotation refer to. `inner` is the picture.
        let (outer, inner, offset) = match &self.bounds {
            None => {
                let size = Vec2::new(vw * self.scale.x, vh * self.scale.y);
                (size, size, Vec2::ZERO)
            }
            Some(b) => {
                let (rx, ry) = (b.size.x / vw, b.size.y / vh);
                let (sx, sy) = match b.mode {
                    BoundsMode::Stretch => (rx, ry),
                    BoundsMode::Fit => (rx.min(ry), rx.min(ry)),
                    BoundsMode::Fill => (rx.max(ry), rx.max(ry)),
                    BoundsMode::FitWidth => (rx, rx),
                    BoundsMode::FitHeight => (ry, ry),
                    BoundsMode::MaxOnly => (rx.min(ry).min(1.0), rx.min(ry).min(1.0)),
                };
                let mut size = Vec2::new(vw * sx, vh * sy);
                let f = b.align.factors();
                if b.mode == BoundsMode::Fill {
                    // Cut the excess instead of drawing outside the box.
                    let (cut_x, cut_y) = (
                        (size.x - b.size.x).max(0.0) / sx,
                        (size.y - b.size.y).max(0.0) / sy,
                    );
                    rect[0] += cut_x * f.x;
                    rect[2] -= cut_x * (1.0 - f.x);
                    rect[1] += cut_y * f.y;
                    rect[3] -= cut_y * (1.0 - f.y);
                    size = b.size;
                }
                let offset = Vec2::new((b.size.x - size.x) * f.x, (b.size.y - size.y) * f.y);
                (b.size, size, offset)
            }
        };

        if self.flip_horizontal {
            rect.swap(0, 2);
        }
        if self.flip_vertical {
            rect.swap(1, 3);
        }

        let anchor = self.align.factors();
        let matrix = Affine2::scale(inner.x, inner.y)
            .then(Affine2::translate(
                offset.x - outer.x * anchor.x,
                offset.y - outer.y * anchor.y,
            ))
            .then(Affine2::rotate_deg(self.rotation))
            .then(Affine2::translate(self.position.x, self.position.y));
        Placement {
            matrix,
            source_rect: rect,
            size: inner,
        }
    }

    /// Centres the source on the canvas and scales it to fit.
    pub fn fit_to_canvas(&mut self, canvas: Size) {
        self.set_canvas_bounds(canvas, BoundsMode::Fit);
    }

    /// Covers the whole canvas and cuts off what does not fit.
    pub fn fill_canvas(&mut self, canvas: Size) {
        self.set_canvas_bounds(canvas, BoundsMode::Fill);
    }

    /// Covers the whole canvas and ignores the aspect ratio.
    pub fn stretch_to_canvas(&mut self, canvas: Size) {
        self.set_canvas_bounds(canvas, BoundsMode::Stretch);
    }

    fn set_canvas_bounds(&mut self, canvas: Size, mode: BoundsMode) {
        self.position = Vec2::ZERO;
        self.align = Align::TopLeft;
        self.rotation = 0.0;
        self.scale = Vec2::ONE;
        self.bounds = Some(Bounds {
            mode,
            size: Vec2::new(canvas.width as f32, canvas.height as f32),
            align: Align::Center,
        });
    }

    /// Moves the item so that the middle of its outline is the canvas centre.
    pub fn center_on_canvas(&mut self, native: Size, canvas: Size) {
        let c = self.place(native).corners();
        let (min_x, max_x) = c
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        let (min_y, max_y) = c
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
        self.position.x += canvas.width as f32 / 2.0 - (min_x + max_x) / 2.0;
        self.position.y += canvas.height as f32 / 2.0 - (min_y + max_y) / 2.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const HD: Size = Size::new(1920, 1080);

    fn corners(t: &Transform, s: Size) -> [Vec2; 4] {
        t.place(s).corners()
    }

    fn close(a: Vec2, x: f32, y: f32) -> bool {
        (a.x - x).abs() < 0.05 && (a.y - y).abs() < 0.05
    }

    /// The user interface calculates the same positions for its handles. Its tests read
    /// this file. Run with `RECADRA_UPDATE_FIXTURES=1` after changing the arithmetic.
    #[test]
    fn shared_test_vectors_are_current() {
        const ALIGN: [Align; 9] = [
            Align::TopLeft,
            Align::Top,
            Align::TopRight,
            Align::Left,
            Align::Center,
            Align::Right,
            Align::BottomLeft,
            Align::Bottom,
            Align::BottomRight,
        ];
        const MODES: [Option<BoundsMode>; 7] = [
            None,
            Some(BoundsMode::Stretch),
            Some(BoundsMode::Fit),
            Some(BoundsMode::Fill),
            Some(BoundsMode::FitWidth),
            Some(BoundsMode::FitHeight),
            Some(BoundsMode::MaxOnly),
        ];
        let vectors: Vec<_> = (0..126u32)
            .map(|n| {
                let i = n as usize;
                let native = Size::new(320 + n * 37 % 1700, 240 + n * 53 % 900);
                let transform = Transform {
                    position: Vec2::new((n * 71 % 1900) as f32 - 200.0, (n * 43 % 1000) as f32),
                    align: ALIGN[i % 9],
                    scale: Vec2::new(0.25 + (n % 5) as f32 * 0.5, 0.5 + (n % 3) as f32 * 0.25),
                    rotation: [0.0, 90.0, 33.5, -120.0][i / 9 % 4],
                    crop: match n % 4 {
                        0 => Crop::default(),
                        1 => Crop {
                            left: 40,
                            top: 10,
                            right: 5,
                            bottom: 60,
                        },
                        2 => Crop {
                            left: 0,
                            top: 100,
                            right: 100,
                            bottom: 0,
                        },
                        _ => Crop {
                            left: 5000,
                            top: 1,
                            right: 5000,
                            bottom: 1,
                        },
                    },
                    flip_horizontal: n % 2 == 1,
                    flip_vertical: n % 3 == 1,
                    bounds: MODES[i % 7].map(|mode| Bounds {
                        mode,
                        size: Vec2::new(
                            300.0 + (n * 17 % 900) as f32,
                            200.0 + (n * 29 % 700) as f32,
                        ),
                        align: ALIGN[i / 7 % 9],
                    }),
                    filter: ScaleFilter::default(),
                };
                let round = |v: f32| (f64::from(v) * 100.0).round() / 100.0;
                let corners = transform
                    .place(native)
                    .corners()
                    .map(|c| [round(c.x), round(c.y)]);
                serde_json::json!({ "native": native, "transform": transform, "corners": corners })
            })
            .collect();
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/transforms.json"
        );
        let current = serde_json::to_string_pretty(&vectors).unwrap() + "\n";
        if std::env::var_os("RECADRA_UPDATE_FIXTURES").is_some() {
            std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
            std::fs::write(path, &current).unwrap();
        }
        let saved = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        assert!(
            saved == current,
            "tests/fixtures/transforms.json is out of date"
        );
    }

    #[test]
    fn default_shows_the_source_at_its_own_size() {
        let c = corners(&Transform::default(), HD);
        assert!(close(c[0], 0.0, 0.0) && close(c[2], 1920.0, 1080.0));
    }

    #[test]
    fn centre_anchor_rotates_in_place() {
        let t = Transform {
            position: Vec2::new(500.0, 500.0),
            align: Align::Center,
            rotation: 90.0,
            ..Default::default()
        };
        let c = corners(&t, Size::new(200, 100));
        // The top-left corner moves to the top right.
        assert!(close(c[0], 550.0, 400.0), "{:?}", c[0]);
        assert!(close(c[2], 450.0, 600.0), "{:?}", c[2]);
    }

    #[test]
    fn crop_removes_pixels_before_scaling() {
        let t = Transform {
            crop: Crop {
                left: 100,
                top: 50,
                right: 100,
                bottom: 50,
            },
            scale: Vec2::new(2.0, 2.0),
            ..Default::default()
        };
        let p = t.place(Size::new(400, 200));
        assert_eq!(p.source_rect, [100.0, 50.0, 300.0, 150.0]);
        assert_eq!(p.size, Vec2::new(400.0, 200.0));
    }

    #[test]
    fn excessive_crop_leaves_one_pixel() {
        let t = Transform {
            crop: Crop {
                left: 5000,
                top: 5000,
                right: 5000,
                bottom: 5000,
            },
            ..Default::default()
        };
        let p = t.place(Size::new(100, 100));
        assert_eq!(p.size, Vec2::new(1.0, 1.0));
        assert!(p.source_rect.iter().all(|v| (0.0..=100.0).contains(v)));
    }

    #[test]
    fn fit_letterboxes_and_fill_crops() {
        let square = Size::new(1000, 1000);
        let mut t = Transform::default();
        t.fit_to_canvas(HD);
        let p = t.place(square);
        assert_eq!(p.size, Vec2::new(1080.0, 1080.0));
        assert!(close(p.corners()[0], 420.0, 0.0));

        t.fill_canvas(HD);
        let p = t.place(square);
        assert_eq!(p.size, Vec2::new(1920.0, 1080.0));
        assert!(close(p.corners()[0], 0.0, 0.0) && close(p.corners()[2], 1920.0, 1080.0));
        // 1920x1920 scaled, so (1920 - 1080) / 1.92 source rows are hidden.
        assert!((p.source_rect[1] - 218.75).abs() < 0.01);
        assert!((p.source_rect[3] - 781.25).abs() < 0.01);
    }

    #[test]
    fn bounds_keep_their_size_when_the_source_changes() {
        let mut t = Transform::default();
        t.fit_to_canvas(HD);
        for size in [
            Size::new(640, 480),
            Size::new(3840, 2160),
            Size::new(100, 1000),
        ] {
            let p = t.place(size);
            assert!(p.size.x <= 1920.01 && p.size.y <= 1080.01);
            assert!((p.size.x - 1920.0).abs() < 0.05 || (p.size.y - 1080.0).abs() < 0.05);
        }
    }

    #[test]
    fn max_only_never_enlarges() {
        let t = Transform {
            bounds: Some(Bounds {
                mode: BoundsMode::MaxOnly,
                size: Vec2::new(500.0, 500.0),
                align: Align::Center,
            }),
            ..Default::default()
        };
        assert_eq!(t.place(Size::new(100, 50)).size, Vec2::new(100.0, 50.0));
        assert_eq!(t.place(Size::new(1000, 500)).size, Vec2::new(500.0, 250.0));
    }

    #[test]
    fn flip_mirrors_the_picture_but_not_the_outline() {
        let t = Transform {
            flip_horizontal: true,
            ..Default::default()
        };
        let p = t.place(HD);
        assert_eq!(p.source_rect, [1920.0, 0.0, 0.0, 1080.0]);
        assert_eq!(p.corners(), Transform::default().place(HD).corners());
    }

    #[test]
    fn centring_works_for_rotated_items() {
        let mut t = Transform {
            rotation: 30.0,
            ..Default::default()
        };
        t.center_on_canvas(Size::new(300, 100), HD);
        let c = corners(&t, Size::new(300, 100));
        let mid = Vec2::new((c[0].x + c[2].x) / 2.0, (c[0].y + c[2].y) / 2.0);
        assert!(close(mid, 960.0, 540.0), "{mid:?}");
    }

    #[test]
    fn validation_rejects_unusable_values() {
        let ok = Transform::default();
        assert!(ok.validate().is_ok());
        assert!(
            Transform {
                rotation: f32::NAN,
                ..ok
            }
            .validate()
            .is_err()
        );
        assert!(
            Transform {
                scale: Vec2::new(0.0, 1.0),
                ..ok
            }
            .validate()
            .is_err()
        );
        assert!(
            Transform {
                position: Vec2::new(1e9, 0.0),
                ..ok
            }
            .validate()
            .is_err()
        );
    }

    fn any_align() -> impl Strategy<Value = Align> {
        prop::sample::select(vec![
            Align::TopLeft,
            Align::Top,
            Align::TopRight,
            Align::Left,
            Align::Center,
            Align::Right,
            Align::BottomLeft,
            Align::Bottom,
            Align::BottomRight,
        ])
    }

    proptest! {
        #[test]
        fn placement_is_always_finite_and_inside_the_source(
            w in 1u32..8000, h in 1u32..8000,
            crop in (0u32..9000, 0u32..9000, 0u32..9000, 0u32..9000),
            scale in (0.01f32..20.0, 0.01f32..20.0),
            rotation in -720f32..720.0,
            align in any_align(),
            bounds in prop::option::of((0usize..6, 1f32..5000.0, 1f32..5000.0, any_align())),
        ) {
            let modes = [
                BoundsMode::Stretch, BoundsMode::Fit, BoundsMode::Fill,
                BoundsMode::FitWidth, BoundsMode::FitHeight, BoundsMode::MaxOnly,
            ];
            let t = Transform {
                position: Vec2::new(10.0, 20.0), align,
                scale: Vec2::new(scale.0, scale.1), rotation,
                crop: Crop { left: crop.0, top: crop.1, right: crop.2, bottom: crop.3 },
                bounds: bounds.map(|(m, x, y, a)| Bounds { mode: modes[m], size: Vec2::new(x, y), align: a }),
                ..Default::default()
            };
            let p = t.place(Size::new(w, h));
            prop_assert!(p.corners().iter().all(|c| c.is_finite()));
            prop_assert!(p.size.x > 0.0 && p.size.y > 0.0);
            let [l, top, r, b] = p.source_rect;
            prop_assert!(l >= -0.01 && r <= w as f32 + 0.01 && l < r, "{:?}", p.source_rect);
            prop_assert!(top >= -0.01 && b <= h as f32 + 0.01 && top < b, "{:?}", p.source_rect);
        }
    }
}
