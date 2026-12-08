//! Rasterizer shared by screen layers and export.

use super::{
    model::*,
    session::{Brush, Patch},
    text,
};
use image::RgbaImage;
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, IntSize, LineCap, LineJoin, LinearGradient, Mask,
    Paint, Path, PathBuilder, Pixmap, PixmapMut, PixmapPaint, SpreadMode, Stroke, Transform,
};

/// Smooth content needs no more resolution.
const SOFT_LIMIT: f32 = 1024.;
/// Samples per pixelation cell and axis.
const SAMPLES: u32 = 4;

#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub base: &'a RgbaImage,
    pub bg: Background,
    pub ops: &'a [Op],
    pub monitors: &'a [[u32; 4]],
}

/// A separately rasterized region in image pixels.
pub struct Layer {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub pixels: Pixmap,
}

impl Layer {
    /// Layer covering `rect` and the image-to-layer transform.
    fn new([x, y, w, h]: Rect, scale: f32) -> Option<(Layer, Transform)> {
        let (left, top) = ((x * scale).floor(), (y * scale).floor());
        let width = ((x + w) * scale).ceil() - left;
        let height = ((y + h) * scale).ceil() - top;
        let pixels = Pixmap::new(width.max(1.) as u32, height.max(1.) as u32)?;
        let layer = Layer {
            x: left / scale,
            y: top / scale,
            w: pixels.width() as f32 / scale,
            h: pixels.height() as f32 / scale,
            pixels,
        };
        Some((
            layer,
            Transform::from_row(scale, 0., 0., scale, -left, -top),
        ))
    }
}

fn paint(color: u32, alpha: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(
        (color >> 16) as u8,
        (color >> 8) as u8,
        color as u8,
        (alpha * 255.).round() as u8,
    );
    paint.anti_alias = true;
    paint
}

fn polyline(points: impl IntoIterator<Item = Pt>, close: bool) -> Option<Path> {
    let mut points = points.into_iter();
    let first = points.next()?;
    let mut path = PathBuilder::new();
    path.move_to(first.x, first.y);
    let mut any = false;
    for p in points {
        path.line_to(p.x, p.y);
        any = true;
    }
    if !any {
        path.line_to(first.x, first.y);
    }
    if close {
        path.close();
    }
    path.finish()
}

fn circle(center: Pt, radius: f32) -> Option<Path> {
    PathBuilder::from_circle(center.x, center.y, radius)
}

/// Quadratic corners.
fn rounded_rect([x, y, w, h]: Rect, radius: f32) -> Option<Path> {
    let r = radius.min(w / 2.).min(h / 2.).max(0.);
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(x + w - r, y);
    path.quad_to(x + w, y, x + w, y + r);
    path.line_to(x + w, y + h - r);
    path.quad_to(x + w, y + h, x + w - r, y + h);
    path.line_to(x + r, y + h);
    path.quad_to(x, y + h, x, y + h - r);
    path.line_to(x, y + r);
    path.quad_to(x, y, x + r, y);
    path.close();
    path.finish()
}

fn shape_path(shape: Shape, from: Pt, to: Pt) -> Option<Path> {
    let [x, y, w, h] = norm_rect(from, to);
    let (cx, cy) = (x + w / 2., y + h / 2.);
    let around = |count: usize, start: f32, factor: &dyn Fn(usize) -> f32| {
        polyline(
            (0..count).map(|i| {
                let angle = start + i as f32 * std::f32::consts::TAU / count as f32;
                pt(
                    cx + w / 2. * factor(i) * angle.cos(),
                    cy + h / 2. * factor(i) * angle.sin(),
                )
            }),
            true,
        )
    };
    let up = -std::f32::consts::FRAC_PI_2;
    match shape {
        Shape::Line => polyline([from, to], false),
        Shape::Rect => polyline(
            [pt(x, y), pt(x + w, y), pt(x + w, y + h), pt(x, y + h)],
            true,
        ),
        Shape::Ellipse => around(96, 0., &|_| 1.),
        Shape::Triangle => polyline([pt(cx, y), pt(x + w, y + h), pt(x, y + h)], true),
        Shape::Diamond => polyline([pt(cx, y), pt(x + w, cy), pt(cx, y + h), pt(x, cy)], true),
        Shape::Pentagon => around(5, up, &|_| 1.),
        Shape::Hexagon => around(6, 0., &|_| 1.),
        Shape::Star => around(10, up, &|i| if i % 2 == 1 { 0.45 } else { 1. }),
    }
}

/// Left edge and em box top of the line.
pub fn text_origin(content: &TextBox, width: f32) -> Pt {
    let pad = content.font_size * 0.18;
    let x = match content.h_align {
        HAlign::Left => content.x + pad,
        HAlign::Center => content.x + (content.w - width) / 2.,
        HAlign::Right => content.x + content.w - width - pad,
    };
    let y = match content.v_align {
        VAlign::Top => content.y + pad,
        VAlign::Bottom => content.y + content.h - content.font_size - pad,
        VAlign::Center => content.y + (content.h - content.font_size) / 2.,
    };
    pt(x, y)
}

pub fn text_line(content: &TextBox) -> text::Line {
    text::layout(
        &content.text,
        &content.font,
        content.bold,
        content.italic,
        content.font_size,
    )
}

/// All annotations except blur.
fn draw_op(target: &mut PixmapMut, op: &Op, transform: Transform) {
    let ink = paint(op.color, 1.);
    let stroke = Stroke {
        width: op.size,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let mut line = |path: Option<Path>, ink: &Paint| {
        if let Some(path) = path {
            target.stroke_path(&path, ink, &stroke, transform, None);
        }
    };
    match &op.kind {
        Kind::Shape { shape, from, to } => line(shape_path(*shape, *from, *to), &ink),
        Kind::Marker { points } => line(
            polyline(points.iter().copied(), false),
            &paint(op.color, 0.95),
        ),
        Kind::Arrow { style, from, to } => {
            let angle = (to.y - from.y).atan2(to.x - from.x);
            let head = (op.size * 3.5).max(10.);
            let barb = |side: f32| {
                pt(
                    to.x - head * (angle + side).cos(),
                    to.y - head * (angle + side).sin(),
                )
            };
            match style {
                ArrowKind::Dots => {
                    let distance = (to.x - from.x).hypot(to.y - from.y);
                    let step = (op.size * 4.).max(10.);
                    let count = ((distance / step).floor() as usize).max(2);
                    for i in 0..=count {
                        let t = i as f32 / count as f32;
                        let center = pt(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
                        if let Some(dot) = circle(center, op.size * (0.6 + t * 1.4)) {
                            target.fill_path(&dot, &ink, FillRule::Winding, transform, None);
                        }
                    }
                }
                ArrowKind::Open => {
                    line(polyline([*from, *to], false), &ink);
                    line(polyline([barb(-0.45), *to, barb(0.45)], false), &ink);
                }
                ArrowKind::Classic => {
                    let shaft = pt(
                        to.x - head * 0.7 * angle.cos(),
                        to.y - head * 0.7 * angle.sin(),
                    );
                    line(polyline([*from, shaft], false), &ink);
                    if let Some(tip) = polyline([*to, barb(-0.45), barb(0.45)], true) {
                        target.fill_path(&tip, &ink, FillRule::Winding, transform, None);
                    }
                }
            }
        }
        Kind::Text(content) => {
            let mut fill = |[x, y, w, h]: Rect, ink: &Paint| {
                if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
                    target.fill_rect(rect, ink, transform, None);
                }
            };
            match content.bg {
                TextBg::None => {}
                TextBg::White => fill(op.bbox(), &paint(0xffffff, 1.)),
                TextBg::Black => fill(op.bbox(), &paint(0x1b1b1b, 1.)),
            }
            let line = text_line(content);
            let origin = text_origin(content, line.width);
            if content.underline {
                fill(
                    [
                        origin.x,
                        origin.y + content.font_size * 0.88,
                        line.width,
                        (content.font_size * 0.06).round().max(1.),
                    ],
                    &ink,
                );
            }
            let (path, embolden) = line.path(origin.x, origin.y);
            if let Some(path) = path {
                target.fill_path(&path, &ink, FillRule::Winding, transform, None);
                if let Some(width) = embolden {
                    let stroke = Stroke {
                        width,
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    };
                    target.stroke_path(&path, &ink, &stroke, transform, None);
                }
            }
        }
        Kind::Blur { .. } => {}
    }
}

/// Paint bounds.
pub fn extent(op: &Op) -> Rect {
    match &op.kind {
        Kind::Arrow { .. } => inflate(op.bbox(), (op.size * 3.5).max(10.) + 2.),
        Kind::Shape { .. } | Kind::Marker { .. } => inflate(op.bbox(), op.size / 2. + 2.),
        Kind::Blur { .. } => op.bbox(),
        Kind::Text(content) => {
            let line = text_line(content);
            let origin = text_origin(content, line.width);
            let [x, y, w, h] = op.bbox();
            let left = x.min(origin.x);
            let top = y.min(origin.y);
            let right = (x + w).max(origin.x + line.width);
            let bottom = (y + h).max(origin.y + content.font_size * 1.35);
            inflate(
                [left, top, right - left, bottom - top],
                content.font_size * 0.25 + 2.,
            )
        }
    }
}

impl Scene<'_> {
    fn offset(&self) -> Pt {
        let (x, y) = self.bg.offset();
        pt(x as f32, y as f32)
    }

    /// Premultiplied pixel below all annotations.
    fn backdrop_pixel(&self, x: f32, y: f32) -> [u8; 4] {
        let (width, height) = self.base.dimensions();
        let under = || {
            if !self.bg.enabled || self.bg.kind == BgKind::Transparent {
                return [0; 4];
            }
            let color = if self.bg.kind == BgKind::Solid {
                self.bg.color1.0
            } else {
                let (cw, ch) = self.bg.canvas_size((width, height));
                let offset = self.offset();
                gradient_color(
                    &self.bg,
                    cw as f32,
                    ch as f32,
                    pt(x + offset.x, y + offset.y),
                )
            };
            [(color >> 16) as u8, (color >> 8) as u8, color as u8, 255]
        };
        if x < 0. || y < 0. || x >= width as f32 || y >= height as f32 {
            return under();
        }
        let [r, g, b, a] = self.base.get_pixel(x as u32, y as u32).0;
        if a == 255 {
            return [r, g, b, a];
        }
        let below = under();
        let mix = |top: u8, bottom: u8| {
            ((top as u32 * a as u32 + bottom as u32 * (255 - a as u32)) / 255) as u8
        };
        [
            mix(r, below[0]),
            mix(g, below[1]),
            mix(b, below[2]),
            (a as u32 + below[3] as u32 * (255 - a as u32) / 255) as u8,
        ]
    }

    /// Pixelates what is beneath `ops[index]`.
    fn draw_blur(&self, target: &mut PixmapMut, index: usize, op: &Op, transform: Transform) {
        let Kind::Blur { block, .. } = op.kind else {
            return;
        };
        let rect @ [x, y, w, h] = op.bbox();
        if w < 2. || h < 2. {
            return;
        }
        let columns = (w / block).ceil().max(1.) as u32;
        let rows = (h / block).ceil().max(1.) as u32;
        let Some(mut samples) = Pixmap::new(columns * SAMPLES, rows * SAMPLES) else {
            return;
        };
        let (sx, sy) = (samples.width() as f32 / w, samples.height() as f32 / h);
        let width = samples.width();
        for (i, pixel) in samples.data_mut().chunks_exact_mut(4).enumerate() {
            let (column, row) = (i as u32 % width, i as u32 / width);
            pixel.copy_from_slice(
                &self.backdrop_pixel(x + (column as f32 + 0.5) / sx, y + (row as f32 + 0.5) / sy),
            );
        }
        let into_samples = Transform::from_row(sx, 0., 0., sy, -x * sx, -y * sy);
        for (below, other) in self.ops[..index.min(self.ops.len())].iter().enumerate() {
            if intersect(extent(other), rect).is_none() {
                continue;
            }
            match other.kind {
                Kind::Blur { .. } => {
                    self.draw_blur(&mut samples.as_mut(), below, other, into_samples)
                }
                _ => draw_op(&mut samples.as_mut(), other, into_samples),
            }
        }
        let data = samples.data();
        for row in 0..rows {
            for column in 0..columns {
                let mut sum = [0u32; 4];
                for j in 0..SAMPLES {
                    for i in 0..SAMPLES {
                        let at =
                            (((row * SAMPLES + j) * width + column * SAMPLES + i) * 4) as usize;
                        for (total, &value) in sum.iter_mut().zip(&data[at..at + 4]) {
                            *total += value as u32;
                        }
                    }
                }
                let cell = [
                    x + column as f32 * w / columns as f32,
                    y + row as f32 * h / rows as f32,
                    w / columns as f32,
                    h / rows as f32,
                ];
                fill_cell(target, cell, sum, transform, None);
            }
        }
    }

    fn draw(&self, target: &mut PixmapMut, index: usize, op: &Op, transform: Transform) {
        match op.kind {
            Kind::Blur { .. } => self.draw_blur(target, index, op, transform),
            _ => draw_op(target, op, transform),
        }
    }

    /// `index` is `ops.len()` for the one being drawn.
    pub fn layer(&self, index: usize, op: &Op, scale: f32, clip: Option<Rect>) -> Option<Layer> {
        let mut area = extent(op);
        if let Some(clip) = clip {
            area = intersect(area, clip)?;
        }
        let (mut layer, transform) = Layer::new(area, scale)?;
        self.draw(&mut layer.pixels.as_mut(), index, op, transform);
        Some(layer)
    }

    fn casts_shadow(&self) -> bool {
        self.bg.enabled
            && self.bg.shadow_enabled
            && self.bg.border_radius > 0
            && self.bg.kind != BgKind::Transparent
    }

    fn shadow(&self, scale: f32) -> Option<Pixmap> {
        let (width, height) = self.bg.canvas_size(self.base.dimensions());
        let mut shadow = Pixmap::new(
            (width as f32 * scale).ceil() as u32,
            (height as f32 * scale).ceil() as u32,
        )?;
        let offset = self.offset();
        let transform = Transform::from_row(scale, 0., 0., scale, 0., SHADOW_OFFSET * scale);
        let ink = paint(0, 1.);
        // One shadow per monitor in combined captures.
        let shapes: Vec<Option<Path>> = if self.monitors.len() > 1 {
            self.monitors
                .iter()
                .map(|&[x, y, w, h]| {
                    rounded_rect(
                        [offset.x + x as f32, offset.y + y as f32, w as f32, h as f32],
                        0.,
                    )
                })
                .collect()
        } else {
            vec![rounded_rect(
                [
                    offset.x,
                    offset.y,
                    self.base.width() as f32,
                    self.base.height() as f32,
                ],
                self.bg.border_radius as f32,
            )]
        };
        for shape in shapes.into_iter().flatten() {
            shadow.fill_path(&shape, &ink, FillRule::Winding, transform, None);
        }
        let (w, h) = (shadow.width() as usize, shadow.height() as usize);
        let mut alpha: Vec<u8> = shadow.data().chunks_exact(4).map(|p| p[3]).collect();
        // Three box blurs approximate a Gaussian.
        let sigma = SHADOW_BLUR / 2. * scale;
        let radius = ((sigma * 1.88 + 0.5).floor() / 2.).round() as usize;
        for _ in 0..3 {
            box_blur(&mut alpha, w, h, radius);
        }
        for (pixel, a) in shadow.data_mut().chunks_exact_mut(4).zip(alpha) {
            pixel.copy_from_slice(&[0, 0, 0, (a as f32 * SHADOW_ALPHA).round() as u8]);
        }
        Some(shadow)
    }

    fn fill_background(&self, target: &mut Pixmap, scale: f32) {
        let (width, height) = self.bg.canvas_size(self.base.dimensions());
        let (width, height) = (width as f32, height as f32);
        let solid = |color: u32| {
            Color::from_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, 255)
        };
        match self.bg.kind {
            BgKind::Transparent => {}
            BgKind::Solid => target.fill(solid(self.bg.color1.0)),
            BgKind::Gradient => {
                let (from, to) = self.bg.gradient_line(width, height);
                let mut stops = vec![GradientStop::new(0., solid(self.bg.color1.0))];
                if let Some(middle) = self.bg.color3 {
                    stops.push(GradientStop::new(0.5, solid(middle.0)));
                }
                stops.push(GradientStop::new(1., solid(self.bg.color2.0)));
                let shader = LinearGradient::new(
                    tiny_skia::Point::from_xy(from.x * scale, from.y * scale),
                    tiny_skia::Point::from_xy(to.x * scale, to.y * scale),
                    stops,
                    SpreadMode::Pad,
                    Transform::identity(),
                );
                let area = tiny_skia::Rect::from_xywh(
                    0.,
                    0.,
                    target.width() as f32,
                    target.height() as f32,
                );
                if let (Some(shader), Some(area)) = (shader, area) {
                    let fill = Paint {
                        shader,
                        ..Paint::default()
                    };
                    target.fill_rect(area, &fill, Transform::identity(), None);
                }
            }
        }
    }

    /// The resolution the background is drawn at when `scale` is asked for.
    pub fn background_scale(&self, scale: f32) -> f32 {
        let (width, height) = self.bg.canvas_size(self.base.dimensions());
        scale.min(SOFT_LIMIT / width.max(height).max(1) as f32)
    }

    pub fn background(&self, scale: f32) -> Option<Pixmap> {
        if !self.bg.enabled || self.bg.kind == BgKind::Transparent {
            return None;
        }
        let scale = self.background_scale(scale);
        let (width, height) = self.bg.canvas_size(self.base.dimensions());
        let mut pixels = Pixmap::new(
            (width as f32 * scale).ceil() as u32,
            (height as f32 * scale).ceil() as u32,
        )?;
        self.fill_background(&mut pixels, scale);
        if self.casts_shadow() {
            if let Some(shadow) = self.shadow(scale) {
                pixels.draw_pixmap(
                    0,
                    0,
                    shadow.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
        Some(pixels)
    }

    pub fn flatten(&self) -> RgbaImage {
        if !self.bg.enabled && self.ops.is_empty() {
            return self.base.clone();
        }
        let (width, height) = self.bg.canvas_size(self.base.dimensions());
        let Some(mut canvas) = Pixmap::new(width, height) else {
            return self.base.clone();
        };
        let offset = self.offset();
        if self.bg.enabled {
            self.fill_background(&mut canvas, 1.);
            if self.casts_shadow() {
                let scale = self.background_scale(1.);
                if let Some(shadow) = self.shadow(scale) {
                    canvas.draw_pixmap(
                        0,
                        0,
                        shadow.as_ref(),
                        &PixmapPaint {
                            quality: FilterQuality::Bilinear,
                            ..PixmapPaint::default()
                        },
                        Transform::from_scale(1. / scale, 1. / scale),
                        None,
                    );
                }
            }
        }
        if let Some(base) = premultiplied(self.base) {
            let mask = (self.bg.enabled && self.bg.border_radius > 0)
                .then(|| {
                    let shape = rounded_rect(
                        [
                            offset.x,
                            offset.y,
                            self.base.width() as f32,
                            self.base.height() as f32,
                        ],
                        self.bg.border_radius as f32,
                    )?;
                    let mut mask = Mask::new(width, height)?;
                    mask.fill_path(&shape, FillRule::Winding, true, Transform::identity());
                    Some(mask)
                })
                .flatten();
            canvas.draw_pixmap(
                offset.x as i32,
                offset.y as i32,
                base.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                mask.as_ref(),
            );
        }
        let transform = Transform::from_translate(offset.x, offset.y);
        for (index, op) in self.ops.iter().enumerate() {
            self.draw(&mut canvas.as_mut(), index, op, transform);
        }
        demultiplied(canvas)
    }
}

fn gradient_color(bg: &Background, width: f32, height: f32, at: Pt) -> u32 {
    let (from, to) = bg.gradient_line(width, height);
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = (dx * dx + dy * dy).max(f32::EPSILON);
    let t = (((at.x - from.x) * dx + (at.y - from.y) * dy) / length).clamp(0., 1.);
    let (a, b, t) = match bg.color3 {
        Some(middle) if t < 0.5 => (bg.color1.0, middle.0, t * 2.),
        Some(middle) => (middle.0, bg.color2.0, t * 2. - 1.),
        None => (bg.color1.0, bg.color2.0, t),
    };
    let mix = |shift: u32| {
        let (a, b) = (((a >> shift) & 255) as f32, ((b >> shift) & 255) as f32);
        (a + (b - a) * t).round() as u32
    };
    mix(16) << 16 | mix(8) << 8 | mix(0)
}

fn box_blur(alpha: &mut [u8], width: usize, height: usize, radius: usize) {
    if radius == 0 || width == 0 || height == 0 {
        return;
    }
    let window = 2 * radius + 1;
    let mut line = Vec::new();
    let mut pass = |alpha: &mut [u8], start: usize, step: usize, count: usize| {
        line.clear();
        line.extend((0..count).map(|i| alpha[start + i * step] as u32));
        // Outside the canvas there is no shadow.
        let at = |i: isize| line.get(i as usize).copied().unwrap_or(0);
        let r = radius as isize;
        let mut sum: u32 = (-r..=r).map(at).sum();
        for i in 0..count as isize {
            alpha[start + i as usize * step] = (sum / window as u32) as u8;
            sum = sum + at(i + r + 1) - at(i - r);
        }
    };
    for row in 0..height {
        pass(alpha, row * width, 1, width);
    }
    for column in 0..width {
        pass(alpha, column, width, height);
    }
}

/// Average of `SAMPLES`² pixels per cell.
fn fill_cell(
    target: &mut PixmapMut,
    [x, y, w, h]: Rect,
    sum: [u32; 4],
    transform: Transform,
    mask: Option<&Mask>,
) {
    let count = SAMPLES * SAMPLES;
    let [r, g, b, a] = sum.map(|total| total / count);
    if a == 0 {
        return;
    }
    let straight = |value: u32| (value * 255 / a).min(255) as u8;
    let mut ink = Paint::default();
    ink.set_color_rgba8(straight(r), straight(g), straight(b), a as u8);
    ink.anti_alias = false;
    if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
        target.fill_rect(rect, &ink, transform, mask);
    }
}

pub fn premultiplied(image: &RgbaImage) -> Option<Pixmap> {
    let mut data = image.as_raw().clone();
    for pixel in data.chunks_exact_mut(4) {
        let a = pixel[3] as u16;
        if a != 255 {
            for value in &mut pixel[..3] {
                *value = ((*value as u16 * a + 127) / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(image.width(), image.height())?)
}

pub fn demultiplied(pixels: Pixmap) -> RgbaImage {
    let (width, height) = (pixels.width(), pixels.height());
    let mut data = pixels.take();
    for pixel in data.chunks_exact_mut(4) {
        let a = pixel[3] as u16;
        if a != 255 && a != 0 {
            for value in &mut pixel[..3] {
                *value = ((*value as u16 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(width, height, data).expect("pixmap size")
}

fn brush_area(base: &RgbaImage, brush: &Brush) -> Option<Rect> {
    intersect(
        inflate(bounds_of(&brush.points), brush.radius + 1.),
        [0., 0., base.width() as f32, base.height() as f32],
    )
}

fn paint_brush(target: &mut Pixmap, base: &RgbaImage, brush: &Brush, transform: Transform) {
    let Some(mut mask) = Mask::new(target.width(), target.height()) else {
        return;
    };
    let shape = match brush.points.as_slice() {
        [only] => circle(*only, brush.radius),
        points => polyline(points.iter().copied(), false).and_then(|path| {
            let stroke = Stroke {
                width: brush.radius * 2.,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            path.stroke(&stroke, transform.sx.max(1.))
        }),
    };
    let Some(shape) = shape else { return };
    mask.fill_path(&shape, FillRule::Winding, true, transform);

    let (width, height) = base.dimensions();
    let columns = (width as f32 / brush.block).ceil().max(1.);
    let rows = (height as f32 / brush.block).ceil().max(1.);
    let (cw, ch) = (width as f32 / columns, height as f32 / rows);
    let Some([x, y, w, h]) = brush_area(base, brush) else {
        return;
    };
    for row in (y / ch) as u32..((y + h) / ch).ceil().min(rows) as u32 {
        for column in (x / cw) as u32..((x + w) / cw).ceil().min(columns) as u32 {
            let cell = [column as f32 * cw, row as f32 * ch, cw, ch];
            let mut sum = [0u32; 4];
            for j in 0..SAMPLES {
                for i in 0..SAMPLES {
                    let sx = cell[0] + (i as f32 + 0.5) * cw / SAMPLES as f32;
                    let sy = cell[1] + (j as f32 + 0.5) * ch / SAMPLES as f32;
                    let [r, g, b, a] = base
                        .get_pixel((sx as u32).min(width - 1), (sy as u32).min(height - 1))
                        .0;
                    let premultiply = |v: u8| v as u32 * a as u32 / 255;
                    sum[0] += premultiply(r);
                    sum[1] += premultiply(g);
                    sum[2] += premultiply(b);
                    sum[3] += a as u32;
                }
            }
            fill_cell(&mut target.as_mut(), cell, sum, transform, Some(&mask));
        }
    }
}

pub fn brush_layer(base: &RgbaImage, brush: &Brush, scale: f32) -> Option<Layer> {
    let (mut layer, transform) = Layer::new(brush_area(base, brush)?, scale)?;
    paint_brush(&mut layer.pixels, base, brush, transform);
    Some(layer)
}

pub fn brush_patch(base: &RgbaImage, brush: &Brush) -> Option<Patch> {
    let [x, y, w, h] = brush_area(base, brush)?;
    let (left, top) = (x.floor() as u32, y.floor() as u32);
    let width = ((x + w).ceil() as u32).min(base.width()) - left;
    let height = ((y + h).ceil() as u32).min(base.height()) - top;
    let before = image::imageops::crop_imm(base, left, top, width, height).to_image();
    let mut pixels = premultiplied(&before)?;
    paint_brush(
        &mut pixels,
        base,
        brush,
        Transform::from_translate(-(left as f32), -(top as f32)),
    );
    Some(Patch {
        x: left,
        y: top,
        before,
        after: demultiplied(pixels),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn scene<'a>(base: &'a RgbaImage, ops: &'a [Op], bg: Background) -> Scene<'a> {
        Scene {
            base,
            bg,
            ops,
            monitors: &[],
        }
    }

    fn line(color: u32) -> Op {
        Op::new(
            color,
            6.,
            Kind::Shape {
                shape: Shape::Line,
                from: pt(10., 20.),
                to: pt(90., 20.),
            },
        )
    }

    #[test]
    fn a_layer_matches_the_export_pixel_for_pixel() {
        let base = RgbaImage::from_pixel(100, 60, Rgba([0, 0, 0, 255]));
        let ops = [line(0xff0000)];
        let scene = scene(&base, &ops, Background::default());
        let flat = scene.flatten();
        assert_eq!(flat.get_pixel(50, 20).0, [255, 0, 0, 255]);
        let layer = scene.layer(0, &ops[0], 1., None).unwrap();
        let at = |x: f32, y: f32| {
            layer
                .pixels
                .pixel((x - layer.x) as u32, (y - layer.y) as u32)
                .unwrap()
        };
        assert_eq!((at(50., 20.).red(), at(50., 20.).alpha()), (255, 255));
        assert_eq!(base.get_pixel(50, 20).0, [0, 0, 0, 255]);
    }

    #[test]
    fn background_pads_rounds_and_shades_the_picture() {
        let base = RgbaImage::from_pixel(100, 60, Rgba([255, 255, 255, 255]));
        let mut bg = Background {
            enabled: true,
            kind: BgKind::Solid,
            color1: Hex(0x808080),
            ..Background::default()
        };
        bg.set_padding([40, 30, 40, 20]);
        let flat = scene(&base, &[], bg).flatten();
        assert_eq!(flat.dimensions(), (150, 140));
        // No rounding, no shadow.
        assert_eq!(flat.get_pixel(70, 105).0, [128, 128, 128, 255]);
        assert_eq!(flat.get_pixel(20, 40).0, [255, 255, 255, 255]);
        bg.border_radius = 12;
        let flat = scene(&base, &[], bg).flatten();
        assert!(flat.get_pixel(70, 105)[0] < 120, "shadow below the picture");
        assert!(flat.get_pixel(20, 40)[0] < 140, "rounded corner");
        bg.kind = BgKind::Transparent;
        assert_eq!(scene(&base, &[], bg).flatten().get_pixel(0, 0)[3], 0);
    }

    #[test]
    fn gradients_run_along_the_canvas_angle() {
        let base = RgbaImage::new(10, 10);
        let mut bg = Background {
            enabled: true,
            color1: Hex(0),
            color2: Hex(0xffffff),
            angle: 90.,
            ..Background::default()
        };
        let flat = scene(&base, &[], bg).flatten();
        assert!(flat.get_pixel(5, 0)[0] < 10 && flat.get_pixel(5, 129)[0] > 245);
        bg.color3 = Some(Hex(0xff0000));
        let middle = scene(&base, &[], bg).flatten().get_pixel(1, 65).0;
        assert!(middle[0] > 240 && middle[2] < 15, "{middle:?}");
    }

    #[test]
    fn pixelation_includes_the_annotations_below_but_not_above() {
        let base = RgbaImage::from_pixel(100, 60, Rgba([0, 0, 0, 255]));
        let blur = Op::new(
            0,
            1.,
            Kind::Blur {
                from: pt(10., 10.),
                to: pt(90., 40.),
                block: 10.,
            },
        );
        let under = [line(0xff0000), blur.clone()];
        let red = scene(&base, &under, Background::default())
            .flatten()
            .get_pixel(50, 22)[0];
        assert!(red > 40 && red < 255, "{red}");
        let over = [blur, line(0x00ff00)];
        let flat = scene(&base, &over, Background::default()).flatten();
        assert_eq!(flat.get_pixel(50, 20).0, [0, 255, 0, 255]);
        assert_eq!(flat.get_pixel(50, 35).0, [0, 0, 0, 255]);
    }
}
