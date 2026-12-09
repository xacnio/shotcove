//! Annotations, background settings and geometry.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

/// A point in image or canvas pixels.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

pub fn pt(x: f32, y: f32) -> Pt {
    Pt { x, y }
}

/// [x, y, w, h]
pub type Rect = [f32; 4];

pub const SIZES: [f32; 6] = [1., 2., 4., 8., 14., 22.];
pub const FONT_SIZES: [f32; 6] = [14., 20., 28., 38., 52., 72.];
pub const DEFAULT_FONT: &str = "Arial, sans-serif";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Arrow,
    Text,
    Shape,
    Marker,
    Blur,
    Crop,
    Background,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Rect,
    Ellipse,
    Triangle,
    Diamond,
    Pentagon,
    Hexagon,
    Star,
    Line,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArrowKind {
    Classic,
    Open,
    Dots,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlurKind {
    Rect,
    Brush,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextBg {
    None,
    White,
    Black,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VAlign {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, PartialEq, Debug)]
pub struct TextBox {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub font_size: f32,
    pub font: String,
    pub bg: TextBg,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub h_align: HAlign,
    pub v_align: VAlign,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Arrow { style: ArrowKind, from: Pt, to: Pt },
    Shape { shape: Shape, from: Pt, to: Pt },
    Marker { points: Vec<Pt> },
    Blur { from: Pt, to: Pt, block: f32 },
    Text(TextBox),
}

/// `rev` changes with the content, invalidating caches.
#[derive(Clone, PartialEq, Debug)]
pub struct Op {
    pub id: u64,
    pub rev: u64,
    pub color: u32,
    pub size: f32,
    pub kind: Kind,
}

pub fn next_stamp() -> u64 {
    static STAMP: AtomicU64 = AtomicU64::new(1);
    STAMP.fetch_add(1, Ordering::Relaxed)
}

pub fn norm_rect(a: Pt, b: Pt) -> Rect {
    [
        a.x.min(b.x),
        a.y.min(b.y),
        (b.x - a.x).abs(),
        (b.y - a.y).abs(),
    ]
}

pub fn contains([x, y, w, h]: Rect, p: Pt) -> bool {
    p.x >= x && p.x <= x + w && p.y >= y && p.y <= y + h
}

pub fn inflate([x, y, w, h]: Rect, by: f32) -> Rect {
    [x - by, y - by, w + 2. * by, h + 2. * by]
}

pub fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a[0].max(b[0]);
    let y = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    (right > x && bottom > y).then(|| [x, y, right - x, bottom - y])
}

pub fn bounds_of(points: &[Pt]) -> Rect {
    let mut min = pt(f32::MAX, f32::MAX);
    let mut max = pt(f32::MIN, f32::MIN);
    for p in points {
        min = pt(min.x.min(p.x), min.y.min(p.y));
        max = pt(max.x.max(p.x), max.y.max(p.y));
    }
    if points.is_empty() {
        return [0.; 4];
    }
    [min.x, min.y, max.x - min.x, max.y - min.y]
}

pub fn distance_to_segment(p: Pt, a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let t = if length > 0. {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / length).clamp(0., 1.)
    } else {
        0.
    };
    (p.x - (a.x + t * dx)).hypot(p.y - (a.y + t * dy))
}

/// Shift snaps to 45 degrees.
pub fn snap_angle(from: Pt, to: Pt) -> Pt {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    let length = dx.hypot(dy);
    pt(from.x + length * angle.cos(), from.y + length * angle.sin())
}

/// Nearly straight strokes become lines.
pub fn is_straight_path(points: &[Pt]) -> bool {
    if points.len() < 3 {
        return false;
    }
    let (first, last) = (points[0], points[points.len() - 1]);
    let length = (last.x - first.x).hypot(last.y - first.y);
    if length < 25. {
        return false;
    }
    let threshold = (length * 0.04).max(5.);
    points
        .iter()
        .all(|&p| distance_to_segment(p, first, last) <= threshold)
}

impl Op {
    pub fn new(color: u32, size: f32, kind: Kind) -> Self {
        let id = next_stamp();
        Self {
            id,
            rev: id,
            color,
            size,
            kind,
        }
    }

    pub fn touch(&mut self) {
        self.rev = next_stamp();
    }

    pub fn text(&self) -> Option<&TextBox> {
        match &self.kind {
            Kind::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn bbox(&self) -> Rect {
        match &self.kind {
            Kind::Arrow { from, to, .. } => norm_rect(*from, *to),
            Kind::Shape { from, to, .. } | Kind::Blur { from, to, .. } => norm_rect(*from, *to),
            Kind::Marker { points } => bounds_of(points),
            Kind::Text(text) => [text.x, text.y, text.w, text.h],
        }
    }

    fn is_segment(&self) -> bool {
        matches!(
            self.kind,
            Kind::Arrow { .. }
                | Kind::Shape {
                    shape: Shape::Line,
                    ..
                }
        )
    }

    pub fn hit(&self, p: Pt, zoom: f32) -> bool {
        let reach = (8. / zoom).max(self.size / 2. + 4.);
        match &self.kind {
            Kind::Arrow { from, to, .. } => distance_to_segment(p, *from, *to) <= reach,
            Kind::Marker { points } => points
                .windows(2)
                .any(|w| distance_to_segment(p, w[0], w[1]) <= reach),
            Kind::Shape { shape, from, to } => {
                let rect = norm_rect(*from, *to);
                let [x, y, w, h] = rect;
                match shape {
                    Shape::Line => distance_to_segment(p, *from, *to) <= reach,
                    // Rectangles and ellipses are hit on their outline.
                    Shape::Rect => {
                        contains(inflate(rect, reach), p) && !contains(inflate(rect, -reach), p)
                    }
                    Shape::Ellipse => {
                        if w < 2. || h < 2. {
                            return false;
                        }
                        let dx = (p.x - (x + w / 2.)) / (w / 2.);
                        let dy = (p.y - (y + h / 2.)) / (h / 2.);
                        (dx.hypot(dy) - 1.).abs() * w.min(h) / 2. <= reach
                    }
                    _ => contains(inflate(rect, 4.), p),
                }
            }
            Kind::Blur { .. } | Kind::Text(_) => contains(inflate(self.bbox(), 4.), p),
        }
    }

    /// Segment ends or box corners.
    pub fn handles(&self) -> Vec<Pt> {
        match &self.kind {
            Kind::Arrow { from, to, .. } => vec![*from, *to],
            Kind::Shape { from, to, .. } if self.is_segment() => vec![*from, *to],
            Kind::Marker { .. } => Vec::new(),
            _ => {
                let [x, y, w, h] = self.bbox();
                vec![pt(x, y), pt(x + w, y), pt(x, y + h), pt(x + w, y + h)]
            }
        }
    }

    pub fn rotation_handle(&self, zoom: f32) -> Option<Pt> {
        if !matches!(self.kind, Kind::Arrow { .. }) {
            return None;
        }
        let [x, y, w, _] = self.bbox();
        Some(pt(x + w / 2., y - 28. / zoom))
    }

    pub fn translated(&self, dx: f32, dy: f32) -> Op {
        let mut op = self.clone();
        let shift = |p: &mut Pt| {
            p.x += dx;
            p.y += dy;
        };
        match &mut op.kind {
            Kind::Arrow { from, to, .. }
            | Kind::Shape { from, to, .. }
            | Kind::Blur { from, to, .. } => {
                shift(from);
                shift(to);
            }
            Kind::Marker { points } => points.iter_mut().for_each(shift),
            Kind::Text(text) => {
                text.x += dx;
                text.y += dy;
            }
        }
        op.touch();
        op
    }

    /// `self` is the op at drag start.
    pub fn with_handle(&self, index: usize, p: Pt) -> Op {
        let mut op = self.clone();
        let segment = self.is_segment();
        let handles = self.handles();
        match &mut op.kind {
            Kind::Arrow { from, to, .. } => *(if index == 0 { from } else { to }) = p,
            Kind::Shape { from, to, .. } if segment => *(if index == 0 { from } else { to }) = p,
            Kind::Shape { from, to, .. } | Kind::Blur { from, to, .. } => {
                *from = handles[3 - index];
                *to = p;
            }
            Kind::Text(text) => {
                let anchor = handles[3 - index];
                let height = text.h;
                text.x = anchor.x.min(p.x);
                text.y = anchor.y.min(p.y);
                text.w = (p.x - anchor.x).abs().max(20.);
                text.h = (p.y - anchor.y).abs().max(20.);
                text.font_size = (text.font_size * text.h / height).round().max(6.);
            }
            Kind::Marker { .. } => {}
        }
        op.touch();
        op
    }

    /// Rotates an arrow around its middle.
    pub fn rotated(&self, start: Pt, now: Pt) -> Op {
        let mut op = self.clone();
        if let Kind::Arrow { from, to, .. } = &mut op.kind {
            let center = pt((from.x + to.x) / 2., (from.y + to.y) / 2.);
            let angle = (now.y - center.y).atan2(now.x - center.x)
                - (start.y - center.y).atan2(start.x - center.x);
            let (sin, cos) = angle.sin_cos();
            let turn = |p: Pt| {
                pt(
                    center.x + (p.x - center.x) * cos - (p.y - center.y) * sin,
                    center.y + (p.x - center.x) * sin + (p.y - center.y) * cos,
                )
            };
            (*from, *to) = (turn(*from), turn(*to));
        }
        op.touch();
        op
    }
}

/// "#rrggbb"
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hex(pub u32);

pub fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => u32::from_str_radix(digits, 16).ok(),
        3 => u32::from_str_radix(&digits.chars().flat_map(|c| [c, c]).collect::<String>(), 16).ok(),
        _ => None,
    }
}

pub fn hex_text(color: u32) -> String {
    format!("#{color:06x}")
}

impl Serialize for Hex {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex_text(self.0))
    }
}

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(Hex(parse_hex(&text).unwrap_or(0)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BgKind {
    Solid,
    Gradient,
    Transparent,
}

pub const SHADOW_BLUR: f32 = 30.;
pub const SHADOW_OFFSET: f32 = 15.;
pub const SHADOW_ALPHA: f32 = 0.4;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Background {
    #[serde(skip)]
    pub enabled: bool,
    #[serde(rename = "type")]
    pub kind: BgKind,
    pub color1: Hex,
    pub color2: Hex,
    pub color3: Option<Hex>,
    pub angle: f32,
    pub padding_top: u32,
    pub padding_right: u32,
    pub padding_bottom: u32,
    pub padding_left: u32,
    pub shadow_enabled: bool,
    pub border_radius: u32,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: BgKind::Gradient,
            color1: Hex(0x6366f1),
            color2: Hex(0xa855f7),
            color3: None,
            angle: 135.,
            padding_top: 60,
            padding_right: 60,
            padding_bottom: 60,
            padding_left: 60,
            shadow_enabled: true,
            border_radius: 0,
        }
    }
}

impl Background {
    /// Effective left and top padding.
    pub fn offset(&self) -> (u32, u32) {
        if self.enabled {
            (self.padding_left, self.padding_top)
        } else {
            (0, 0)
        }
    }

    pub fn canvas_size(&self, (width, height): (u32, u32)) -> (u32, u32) {
        if self.enabled {
            (
                width + self.padding_left + self.padding_right,
                height + self.padding_top + self.padding_bottom,
            )
        } else {
            (width, height)
        }
    }

    /// [top, right, bottom, left]
    pub fn padding(&self) -> [u32; 4] {
        [
            self.padding_top,
            self.padding_right,
            self.padding_bottom,
            self.padding_left,
        ]
    }

    pub fn set_padding(&mut self, [top, right, bottom, left]: [u32; 4]) {
        self.padding_top = top;
        self.padding_right = right;
        self.padding_bottom = bottom;
        self.padding_left = left;
    }

    /// Templates have no middle colour.
    pub fn apply(&mut self, template: &crate::config::BgTemplate) {
        self.enabled = true;
        self.kind = if template.bg_type == "solid" {
            BgKind::Solid
        } else {
            BgKind::Gradient
        };
        self.color1 = Hex(parse_hex(&template.color1).unwrap_or(self.color1.0));
        self.color2 = Hex(parse_hex(&template.color2).unwrap_or(self.color2.0));
        self.color3 = None;
        self.angle = template.angle;
        self.set_padding([template.padding; 4]);
        self.border_radius = template.border_radius;
        self.shadow_enabled = template.shadow;
    }

    pub fn template(&self) -> crate::config::BgTemplate {
        crate::config::BgTemplate {
            bg_type: if self.kind == BgKind::Solid {
                "solid".into()
            } else {
                "gradient".into()
            },
            color1: hex_text(self.color1.0),
            color2: hex_text(self.color2.0),
            angle: self.angle,
            padding: self.padding_top,
            border_radius: self.border_radius,
            shadow: self.shadow_enabled,
        }
    }

    /// Gradient end points.
    pub fn gradient_line(&self, width: f32, height: f32) -> (Pt, Pt) {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let half = ((width * cos).abs() + (height * sin).abs()) / 2.;
        let (cx, cy) = (width / 2., height / 2.);
        (
            pt(cx - half * cos, cy - half * sin),
            pt(cx + half * cos, cy + half * sin),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrow() -> Op {
        Op::new(
            0,
            4.,
            Kind::Arrow {
                style: ArrowKind::Classic,
                from: pt(0., 0.),
                to: pt(100., 0.),
            },
        )
    }

    #[test]
    fn arrows_are_hit_near_the_shaft_and_rotate_about_their_middle() {
        let op = arrow();
        assert!(op.hit(pt(50., 5.), 1.));
        assert!(!op.hit(pt(50., 20.), 1.));
        let turned = op.rotated(pt(100., 0.), pt(50., 50.));
        let Kind::Arrow { from, to, .. } = turned.kind else {
            unreachable!()
        };
        assert!((from.x - 50.).abs() < 0.01 && (from.y + 50.).abs() < 0.01);
        assert!((to.x - 50.).abs() < 0.01 && (to.y - 50.).abs() < 0.01);
        assert_ne!(turned.rev, op.rev);
    }

    #[test]
    fn resizing_a_text_box_scales_its_font_with_the_height() {
        let op = Op::new(
            0,
            1.,
            Kind::Text(TextBox {
                text: "a".into(),
                x: 10.,
                y: 10.,
                w: 100.,
                h: 50.,
                font_size: 28.,
                font: DEFAULT_FONT.into(),
                bg: TextBg::None,
                bold: false,
                italic: false,
                underline: false,
                h_align: HAlign::Left,
                v_align: VAlign::Center,
            }),
        );
        let bigger = op.with_handle(3, pt(210., 110.));
        let text = bigger.text().unwrap();
        assert_eq!((text.x, text.y, text.w, text.h), (10., 10., 200., 100.));
        assert_eq!(text.font_size, 56.);
    }

    #[test]
    fn straight_strokes_and_snapped_angles() {
        assert!(is_straight_path(&[pt(0., 0.), pt(50., 2.), pt(100., 0.)]));
        assert!(!is_straight_path(&[pt(0., 0.), pt(50., 40.), pt(100., 0.)]));
        let snapped = snap_angle(pt(0., 0.), pt(100., 8.));
        assert!(snapped.y.abs() < 0.01 && snapped.x > 100.);
    }
}
