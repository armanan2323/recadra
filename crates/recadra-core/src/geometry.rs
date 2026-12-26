//! 2D geometry used by scene transforms and the compositor.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };
    pub const ONE: Vec2 = Vec2 { x: 1.0, y: 1.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// Pixel dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn aspect(self) -> f32 {
        if self.height == 0 {
            1.0
        } else {
            self.width as f32 / self.height as f32
        }
    }

    /// Largest rectangle with this aspect ratio that fits inside `outer`,
    /// centred.
    pub fn fit_inside(self, outer: Size) -> Rect {
        if self.is_empty() || outer.is_empty() {
            return Rect::default();
        }
        // The limiting axis takes the outer size exactly. Multiplying by a rounded
        // scale instead can fall just short of it and leave a visible gap.
        let (iw, ih) = (self.width as f64, self.height as f64);
        let (ow, oh) = (outer.width as f64, outer.height as f64);
        let (w, h) = if iw * oh >= ih * ow {
            (ow, ih * ow / iw)
        } else {
            (iw * oh / ih, oh)
        };
        let (w, h) = (w as f32, h as f32);
        Rect {
            x: (outer.width as f32 - w) / 2.0,
            y: (outer.height as f32 - h) / 2.0,
            width: w,
            height: h,
        }
    }
}

impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A 2D affine transform. Points are column vectors: `p' = M * p + t`.
///
/// ```text
/// | a  c  tx |
/// | b  d  ty |
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2 {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Affine2 {
    pub const IDENTITY: Affine2 = Affine2 {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    pub const fn translate(x: f32, y: f32) -> Self {
        Affine2 {
            tx: x,
            ty: y,
            ..Self::IDENTITY
        }
    }

    pub const fn scale(x: f32, y: f32) -> Self {
        Affine2 {
            a: x,
            d: y,
            ..Self::IDENTITY
        }
    }

    /// Clockwise rotation in degrees, in a coordinate system where y points down.
    pub fn rotate_deg(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Affine2 {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// The transform that applies `self` first and `next` afterwards.
    pub fn then(self, next: Affine2) -> Affine2 {
        Affine2 {
            a: next.a * self.a + next.c * self.b,
            b: next.b * self.a + next.d * self.b,
            c: next.a * self.c + next.c * self.d,
            d: next.b * self.c + next.d * self.d,
            tx: next.a * self.tx + next.c * self.ty + next.tx,
            ty: next.b * self.tx + next.d * self.ty + next.ty,
        }
    }

    pub fn apply(self, p: Vec2) -> Vec2 {
        Vec2 {
            x: self.a * p.x + self.c * p.y + self.tx,
            y: self.b * p.x + self.d * p.y + self.ty,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec2, b: Vec2) -> bool {
        (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
    }

    #[test]
    fn then_applies_left_to_right() {
        let m = Affine2::scale(2.0, 2.0).then(Affine2::translate(10.0, 0.0));
        assert!(close(m.apply(Vec2::new(1.0, 1.0)), Vec2::new(12.0, 2.0)));
    }

    #[test]
    fn rotation_is_clockwise_with_y_down() {
        let p = Affine2::rotate_deg(90.0).apply(Vec2::new(1.0, 0.0));
        assert!(close(p, Vec2::new(0.0, 1.0)), "{p:?}");
    }

    #[test]
    fn fit_inside_letterboxes() {
        let r = Size::new(1920, 1080).fit_inside(Size::new(1000, 1000));
        assert_eq!((r.width, r.height), (1000.0, 562.5));
        assert_eq!((r.x, r.y), (0.0, 218.75));
    }

    #[test]
    fn fit_inside_handles_empty_sizes() {
        assert_eq!(
            Size::new(0, 10).fit_inside(Size::new(100, 100)),
            Rect::default()
        );
    }
}
