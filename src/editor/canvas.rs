//! Picture area: zoom, pan, textures, overlays and pointer input.

use super::{model::*, raster, session::Effect, session::Pointer, Editor, Menu};
use crate::ui::accent;
use crate::ui::px;
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    collections::HashMap,
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
};
use tiny_skia::Pixmap;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 3.;
/// Pan room and "fit" margin.
const PAN_PADDING: f32 = 480.;
const FIT_MARGIN: f32 = 60.;
/// Space for the floating bars.
const FIT_TOP: f32 = 128.;
const FIT_BOTTOM: f32 = 70.;

pub struct View {
    /// Offset from the viewport centre.
    pub pan: Point<Pixels>,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    /// At zoom 1, one image pixel is one device pixel.
    pub scale_factor: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            pan: point(gpui::px(0.), gpui::px(0.)),
            bounds: Rc::new(Cell::new(Bounds::default())),
            scale_factor: 1.,
        }
    }
}

impl View {
    /// Window pixels per image pixel.
    pub fn k(&self, zoom: f32) -> f32 {
        zoom / self.scale_factor
    }
}

pub fn origin_of(
    viewport: Bounds<Pixels>,
    (width, height): (u32, u32),
    k: f32,
    pan: Point<Pixels>,
) -> Point<Pixels> {
    viewport.origin
        + pan
        + point(
            (viewport.size.width - gpui::px(width as f32 * k)) / 2.,
            (viewport.size.height - gpui::px(height as f32 * k)) / 2.,
        )
}

fn limit_pan(
    pan: Point<Pixels>,
    viewport: Size<Pixels>,
    (width, height): (u32, u32),
    k: f32,
) -> Point<Pixels> {
    let limit = |value: Pixels, view: Pixels, content: f32| {
        let grid = (content + 2. * f32::from(px(PAN_PADDING))).max(f32::from(view));
        let reach = (grid - f32::from(view)) / 2.;
        gpui::px(f32::from(value).clamp(-reach, reach))
    };
    point(
        limit(pan.x, viewport.width, width as f32 * k),
        limit(pan.y, viewport.height, height as f32 * k),
    )
}

/// Current drag.
pub enum UiDrag {
    Canvas,
    Pan {
        start: Point<Pixels>,
        pan: Point<Pixels>,
    },
    Slider(super::widgets::SliderKind),
    /// Padding side: 0 top, 1 right, 2 bottom, 3 left.
    Side {
        side: usize,
        start: Point<Pixels>,
        padding: [u32; 4],
    },
    /// Corner as outward signs.
    Corner {
        sign: (f32, f32),
        start: Point<Pixels>,
        padding: [u32; 4],
    },
    Saturation,
    Hue,
    TextSelect,
}

struct Placed {
    /// In image pixels.
    area: Rect,
    image: Arc<RenderImage>,
}

#[derive(PartialEq, Clone)]
struct LayerKey {
    rev: u64,
    scale: u32,
    /// Source of a blur.
    below: u64,
    clip: Option<[i32; 4]>,
}

struct Cached {
    key: LayerKey,
    layer: Option<Placed>,
}

#[derive(Default)]
pub struct Gfx {
    base: Option<(u64, Arc<RenderImage>)>,
    background: Option<(u64, Arc<RenderImage>)>,
    ops: HashMap<u64, Cached>,
    brush: Option<(u64, u32, Placed)>,
    /// Textures to release.
    stale: Vec<Arc<RenderImage>>,
}

/// Premultiplied RGBA to straight BGRA.
pub fn texture(pixels: Pixmap) -> Arc<RenderImage> {
    let (width, height) = (pixels.width(), pixels.height());
    let mut data = pixels.take();
    for pixel in data.chunks_exact_mut(4) {
        let a = pixel[3] as u16;
        if a != 255 && a != 0 {
            for value in &mut pixel[..3] {
                *value = ((*value as u16 * 255 + a / 2) / a).min(255) as u8;
            }
        }
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(width, height, data).expect("pixmap size");
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

impl Gfx {
    fn placed(layer: raster::Layer) -> Placed {
        Placed {
            area: [layer.x, layer.y, layer.w, layer.h],
            image: texture(layer.pixels),
        }
    }

    pub fn all_textures(&mut self) -> Vec<Arc<RenderImage>> {
        let mut all = std::mem::take(&mut self.stale);
        all.extend(self.base.take().map(|(_, image)| image));
        all.extend(self.background.take().map(|(_, image)| image));
        all.extend(
            self.ops
                .drain()
                .filter_map(|(_, cached)| cached.layer.map(|l| l.image)),
        );
        all.extend(self.brush.take().map(|(_, _, placed)| placed.image));
        all
    }

    pub fn drop_stale(&mut self, window: &mut Window) {
        for image in self.stale.drain(..) {
            let _ = window.drop_image(image);
        }
    }
}

fn hash_of(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

impl Editor {
    pub(crate) fn canvas_origin(&self) -> Point<Pixels> {
        origin_of(
            self.view.bounds.get(),
            self.session.canvas_size(),
            self.view.k(self.session.zoom),
            self.view.pan,
        )
    }

    fn canvas_bounds(&self) -> Bounds<Pixels> {
        let (width, height) = self.session.canvas_size();
        let k = self.view.k(self.session.zoom);
        Bounds::new(
            self.canvas_origin(),
            size(gpui::px(width as f32 * k), gpui::px(height as f32 * k)),
        )
    }

    pub(crate) fn to_canvas(&self, position: Point<Pixels>) -> Pt {
        let k = self.view.k(self.session.zoom).max(f32::EPSILON);
        let offset = position - self.canvas_origin();
        pt(f32::from(offset.x) / k, f32::from(offset.y) / k)
    }

    pub(crate) fn to_image(&self, position: Point<Pixels>) -> Pt {
        let (at, offset) = (self.to_canvas(position), self.session.offset());
        pt(at.x - offset.x, at.y - offset.y)
    }

    pub(crate) fn to_window(&self, at: Pt) -> Point<Pixels> {
        let k = self.view.k(self.session.zoom);
        let offset = self.session.offset();
        self.canvas_origin()
            + point(
                gpui::px((at.x + offset.x) * k),
                gpui::px((at.y + offset.y) * k),
            )
    }

    fn window_rect(&self, [x, y, w, h]: Rect) -> Bounds<Pixels> {
        let k = self.view.k(self.session.zoom);
        Bounds::new(
            self.to_window(pt(x, y)),
            size(gpui::px(w * k), gpui::px(h * k)),
        )
    }

    pub(crate) fn fit(&mut self) {
        let view = self.view.bounds.get().size;
        let (width, height) = self.session.canvas_size();
        let margin = f32::from(px(FIT_MARGIN));
        let factor = self.view.scale_factor;
        let (top, bottom) = (f32::from(px(FIT_TOP)), f32::from(px(FIT_BOTTOM)));
        let zoom = ((f32::from(view.width) - margin) * factor / width as f32)
            .min((f32::from(view.height) - top - bottom) * factor / height as f32)
            .min(1.);
        self.session.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.view.pan = point(gpui::px(0.), gpui::px((top - bottom) / 2.));
    }

    /// 100%, centred.
    pub(crate) fn actual_size(&mut self) {
        self.session.zoom = 1.;
        self.view.pan = point(gpui::px(0.), gpui::px(0.));
    }

    /// Zooms around `anchor`.
    pub(crate) fn zoom_at(&mut self, anchor: Point<Pixels>, zoom: f32) {
        let at = self.to_canvas(anchor);
        self.session.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let k = self.view.k(self.session.zoom);
        let wanted = anchor - point(gpui::px(at.x * k), gpui::px(at.y * k));
        let canvas = self.session.canvas_size();
        let viewport = self.view.bounds.get();
        let centred = origin_of(viewport, canvas, k, point(gpui::px(0.), gpui::px(0.)));
        self.view.pan = limit_pan(wanted - centred, viewport.size, canvas, k);
    }

    pub(crate) fn zoom_center(&mut self, factor: f32) {
        let center = self.view.bounds.get().center();
        self.zoom_at(center, self.session.zoom * factor);
    }

    /// Updates cached textures.
    pub(crate) fn sync_textures(&mut self) {
        let session = &self.session;
        let gfx = &mut self.gfx;
        // Cap layer resolution.
        let scale = session.zoom.min(1.);
        let scene = session.scene();

        if gfx.base.as_ref().map(|(rev, _)| *rev) != Some(session.base_rev) {
            let image = super::preview(&session.base);
            gfx.stale.extend(
                gfx.base
                    .replace((session.base_rev, image))
                    .map(|(_, image)| image),
            );
        }

        let bg = session.prefs.bg;
        let key = hash_of((
            format!("{bg:?}"),
            session.base.dimensions(),
            scene.background_scale(scale).to_bits(),
            scene.monitors.len(),
        ));
        if gfx.background.as_ref().map(|(old, _)| *old) != Some(key) {
            let next = scene.background(scale).map(|pixels| (key, texture(pixels)));
            gfx.stale
                .extend(std::mem::replace(&mut gfx.background, next).map(|(_, image)| image));
        }

        match &session.brush {
            Some(brush) => {
                let current = gfx.brush.as_ref().map(|(rev, s, _)| (*rev, *s));
                if current != Some((brush.rev, scale.to_bits())) {
                    let next = raster::brush_layer(&session.base, brush, scale)
                        .map(|layer| (brush.rev, scale.to_bits(), Gfx::placed(layer)));
                    gfx.stale
                        .extend(std::mem::replace(&mut gfx.brush, next).map(|(_, _, p)| p.image));
                }
            }
            None => gfx.stale.extend(gfx.brush.take().map(|(_, _, p)| p.image)),
        }

        let viewport = self.view.bounds.get();
        let k = self.view.k(session.zoom);
        let (width, height) = session.canvas_size();
        let origin = origin_of(viewport, (width, height), k, self.view.pan);
        let offset = session.offset();
        // Only the visible part, to keep drawing cheap.
        let visible = [
            f32::from(viewport.left() - origin.x) / k - offset.x,
            f32::from(viewport.top() - origin.y) / k - offset.y,
            f32::from(viewport.size.width) / k,
            f32::from(viewport.size.height) / k,
        ];

        let entry = session
            .entry
            .as_ref()
            .map(|entry| (entry.target, entry.preview()));
        let mut wanted: Vec<(usize, &Op, Option<Rect>)> = session
            .ops
            .iter()
            .enumerate()
            .map(|(index, op)| match &entry {
                Some((Some(id), preview)) if *id == op.id => (index, preview, None),
                _ => (index, op, None),
            })
            .collect();
        if let Some((None, preview)) = &entry {
            wanted.push((session.ops.len(), preview, None));
        }
        if let Some(current) = &session.current {
            wanted.push((session.ops.len(), current, Some(visible)));
        }

        let moving = session.moving();
        let mut alive = Vec::with_capacity(wanted.len());
        for (index, op, clip) in wanted {
            alive.push(op.id);
            let blur = matches!(op.kind, Kind::Blur { .. });
            // Shift while moving; redraw on release.
            if !blur
                && moving.is_some_and(|(id, _)| id == op.id)
                && gfx
                    .ops
                    .get(&op.id)
                    .is_some_and(|c| c.key.scale == scale.to_bits())
            {
                continue;
            }
            let below = if blur {
                let area = op.bbox();
                let revs: Vec<u64> = session.ops[..index.min(session.ops.len())]
                    .iter()
                    .filter(|other| intersect(raster::extent(other), area).is_some())
                    .map(|other| other.rev)
                    .collect();
                hash_of((session.base_rev, revs, format!("{bg:?}")))
            } else {
                0
            };
            let key = LayerKey {
                rev: op.rev,
                scale: scale.to_bits(),
                below,
                clip: clip.map(|r| r.map(|v| v.round() as i32)),
            };
            if gfx.ops.get(&op.id).is_some_and(|c| c.key == key) {
                continue;
            }
            let layer = scene.layer(index, op, scale, clip).map(Gfx::placed);
            let old = gfx.ops.insert(op.id, Cached { key, layer });
            gfx.stale.extend(old.and_then(|c| c.layer).map(|l| l.image));
        }
        let gone: Vec<u64> = gfx
            .ops
            .keys()
            .filter(|id| !alive.contains(id))
            .copied()
            .collect();
        for id in gone {
            let old = gfx.ops.remove(&id);
            gfx.stale.extend(old.and_then(|c| c.layer).map(|l| l.image));
        }
    }

    /// Painting order, as in `sync_textures`.
    fn paint_order(&self) -> Vec<u64> {
        let session = &self.session;
        let mut order: Vec<u64> = session.ops.iter().map(|op| op.id).collect();
        if let Some(entry) = &session.entry {
            if entry.target.is_none() {
                order.push(entry.preview().id);
            }
        }
        order.extend(session.current.as_ref().map(|op| op.id));
        order
    }

    fn paint_picture(&self, window: &mut Window) {
        let bg = self.session.prefs.bg;
        let canvas = self.canvas_bounds();
        window.paint_shadows(
            canvas,
            Corners::all(gpui::px(0.)),
            &[BoxShadow {
                color: hsla(0., 0., 0., 0.25),
                offset: point(gpui::px(0.), px(25.)),
                blur_radius: px(50.),
                spread_radius: px(-12.),
            }],
        );
        let mut image = |bounds: Bounds<Pixels>, radius: f32, data: &Arc<RenderImage>| {
            let _ = window.paint_image(
                bounds,
                Corners::all(gpui::px(radius)),
                data.clone(),
                0,
                false,
            );
        };
        if let Some((_, background)) = &self.gfx.background {
            image(canvas, 0., background);
        }
        let k = self.view.k(self.session.zoom);
        if let Some((_, base)) = &self.gfx.base {
            let (w, h) = self.session.base.dimensions();
            let radius = if bg.enabled {
                bg.border_radius as f32 * k
            } else {
                0.
            };
            image(self.window_rect([0., 0., w as f32, h as f32]), radius, base);
        }
        if let Some((_, _, brush)) = &self.gfx.brush {
            image(self.window_rect(brush.area), 0., &brush.image);
        }
        let moving = self.session.moving();
        for id in self.paint_order() {
            let Some(layer) = self.gfx.ops.get(&id).and_then(|c| c.layer.as_ref()) else {
                continue;
            };
            let mut area = layer.area;
            // Drawn at the drag start position.
            if let Some((moved, delta)) = moving {
                if moved == id {
                    let drawn = self.gfx.ops[&id].key.rev;
                    let now = self.session.selected_op().map(|op| op.rev);
                    if now != Some(drawn) {
                        area[0] += delta.x;
                        area[1] += delta.y;
                    }
                }
            }
            image(self.window_rect(area), 0., &layer.image);
        }
        window.paint_quad(quad(
            canvas.dilate(gpui::px(1.)),
            gpui::px(0.),
            rgba(0x00000000),
            gpui::px(1.),
            rgba(0x00000099),
            BorderStyle::Solid,
        ));
    }

    fn paint_text_entry(&self, window: &mut Window) {
        let Some(entry) = &self.session.entry else {
            return;
        };
        let content = entry.content();
        let line = raster::text_line(content);
        let origin = raster::text_origin(content, line.width);
        let k = self.view.k(self.session.zoom);
        let mut frame = self.window_rect([
            origin.x,
            origin.y - content.font_size * 0.1,
            line.width,
            content.font_size * 1.3,
        ]);
        frame.size.width = frame.size.width.max(px(60.));
        window.paint_quad(quad(
            frame.dilate(gpui::px(2.)),
            gpui::px(0.),
            rgba(0x00000000),
            gpui::px(1.),
            rgb(accent().bright),
            BorderStyle::Dashed,
        ));
        let at = |byte: usize| self.to_window(pt(origin.x + line.caret(byte), origin.y));
        let height = gpui::px(content.font_size * 1.1 * k);
        let selection = entry.selection();
        if !selection.is_empty() {
            let from = at(selection.start);
            let width = at(selection.end).x - from.x;
            window.paint_quad(fill(
                Bounds::new(from, size(width, height)),
                rgba(0x3b82f666),
            ));
        }
        let caret = at(entry.cursor());
        window.paint_quad(fill(
            Bounds::new(caret, size(px(1.5), height)),
            rgb(content_color(entry.preview().color, content.bg)),
        ));
    }

    fn paint_selection(&self, window: &mut Window) {
        let Some(op) = self.session.selection() else {
            return;
        };
        if self.session.entry.is_some() {
            return;
        }
        let zoom = self.session.zoom;
        let amber = rgb(accent().base);
        let frame = inflate(op.bbox(), 5. / zoom + 3.);
        window.paint_quad(quad(
            self.window_rect(frame),
            gpui::px(0.),
            rgba(0x00000000),
            gpui::px(1.5),
            amber,
            BorderStyle::Dashed,
        ));
        if let Some(handle) = op.rotation_handle(zoom) {
            let top = self.to_window(pt(handle.x, frame[1]));
            let end = self.to_window(handle);
            window.paint_quad(fill(
                Bounds::new(
                    point(end.x - gpui::px(0.5), end.y),
                    size(gpui::px(1.), (top.y - end.y).max(gpui::px(0.))),
                ),
                amber,
            ));
            let radius = gpui::px((5. / zoom).max(4.) * self.view.k(zoom));
            window.paint_quad(quad(
                Bounds::new(end - point(radius, radius), size(radius * 2., radius * 2.)),
                radius,
                amber,
                gpui::px(1.),
                rgb(0xffffff),
                BorderStyle::Solid,
            ));
        }
        let diameter = px(10.);
        for handle in op.handles() {
            window.paint_quad(quad(
                Bounds::new(
                    self.to_window(handle) - point(diameter / 2., diameter / 2.),
                    size(diameter, diameter),
                ),
                diameter / 2.,
                rgb(0xffffff),
                gpui::px(2.),
                amber,
                BorderStyle::Solid,
            ));
        }
    }

    /// The brush outline, and the border of an area blur being drawn.
    fn paint_tool_hints(&self, window: &mut Window) {
        if let Some(op) = &self.session.current {
            if matches!(op.kind, Kind::Blur { .. }) {
                window.paint_quad(quad(
                    self.window_rect(op.bbox()),
                    gpui::px(0.),
                    rgba(0x00000000),
                    gpui::px(1.5),
                    rgb(0xffffff),
                    BorderStyle::Dashed,
                ));
            }
        }
        let tool = self.session.tool;
        let radius = match tool {
            Tool::Marker => self.session.prefs.px() * 1.1,
            Tool::Blur => self.session.prefs.brush_radius(),
            _ => return,
        };
        let Some(at) = self.session.hover else { return };
        let radius = gpui::px(radius * self.view.k(self.session.zoom));
        let center = self.to_window(at);
        for (extra, width, color) in [(0.65, 2.5, 0x0000008c), (0., 1.2, 0xffffffe6)] {
            let r = radius + gpui::px(extra);
            window.paint_quad(quad(
                Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                r,
                rgba(0x00000000),
                gpui::px(width),
                rgba(color),
                BorderStyle::Solid,
            ));
        }
    }

    /// Padding resize handles.
    fn padding_hit(&self, position: Point<Pixels>) -> Option<PaddingHandle> {
        if !self.session.prefs.bg.enabled {
            return None;
        }
        let canvas = self.canvas_bounds();
        let (corner, side) = (px(10.), px(7.));
        let corners = [
            (canvas.origin, (-1., -1.)),
            (canvas.top_right(), (1., -1.)),
            (canvas.bottom_right(), (1., 1.)),
            (canvas.bottom_left(), (-1., 1.)),
        ];
        for (at, sign) in corners {
            if (position.x - at.x).abs() <= corner && (position.y - at.y).abs() <= corner {
                return Some(PaddingHandle::Corner(sign));
            }
        }
        let across = position.x >= canvas.left() && position.x <= canvas.right();
        let down = position.y >= canvas.top() && position.y <= canvas.bottom();
        if across && (position.y - canvas.top()).abs() <= side {
            Some(PaddingHandle::Side(0))
        } else if down && (position.x - canvas.right()).abs() <= side {
            Some(PaddingHandle::Side(1))
        } else if across && (position.y - canvas.bottom()).abs() <= side {
            Some(PaddingHandle::Side(2))
        } else if down && (position.x - canvas.left()).abs() <= side {
            Some(PaddingHandle::Side(3))
        } else {
            None
        }
    }

    fn paint_padding_handles(&self, window: &mut Window) {
        if !self.session.prefs.bg.enabled {
            return;
        }
        let canvas = self.canvas_bounds();
        let hovered = self.padding_hit(window.mouse_position());
        let active = match &self.drag {
            Some(UiDrag::Side { side, .. }) => Some(*side),
            _ => match hovered {
                Some(PaddingHandle::Side(side)) => Some(side),
                _ => None,
            },
        };
        let lines = [
            (canvas.origin, size(canvas.size.width, gpui::px(0.)), true),
            (
                canvas.top_right(),
                size(gpui::px(0.), canvas.size.height),
                false,
            ),
            (
                canvas.bottom_left(),
                size(canvas.size.width, gpui::px(0.)),
                true,
            ),
            (canvas.origin, size(gpui::px(0.), canvas.size.height), false),
        ];
        for (side, (at, length, flat)) in lines.into_iter().enumerate() {
            for (thickness, color) in [
                (4., 0x00000059),
                (
                    2.,
                    if active == Some(side) {
                        (accent().base << 8) | 0xff
                    } else {
                        (accent().base << 8) | 0x8c
                    },
                ),
            ] {
                let half = px(thickness / 2.);
                let bounds = if flat {
                    Bounds::new(point(at.x, at.y - half), size(length.width, half * 2.))
                } else {
                    Bounds::new(point(at.x - half, at.y), size(half * 2., length.height))
                };
                window.paint_quad(fill(bounds, rgba(color)));
            }
        }
        let (length, thick) = (px(20.), px(3.));
        let half = length / 2.;
        for (at, (sx, sy)) in [
            (canvas.origin, (-1, -1)),
            (canvas.top_right(), (1, -1)),
            (canvas.bottom_right(), (1, 1)),
            (canvas.bottom_left(), (-1, 1)),
        ] {
            let box_origin = at - point(half, half);
            let edge_y = if sy < 0 {
                box_origin.y
            } else {
                box_origin.y + length - thick
            };
            let edge_x = if sx < 0 {
                box_origin.x
            } else {
                box_origin.x + length - thick
            };
            for bounds in [
                Bounds::new(point(box_origin.x, edge_y), size(length, thick)),
                Bounds::new(point(edge_x, box_origin.y), size(thick, length)),
            ] {
                window.paint_quad(fill(bounds, rgb(accent().base)));
            }
        }
    }

    fn cursor_at(&self, position: Point<Pixels>) -> CursorStyle {
        use CursorStyle::*;
        let corner = |sign: (f32, f32)| {
            if sign.0 == sign.1 {
                ResizeUpLeftDownRight
            } else {
                ResizeUpRightDownLeft
            }
        };
        let side = |side: usize| {
            if side % 2 == 0 {
                ResizeUpDown
            } else {
                ResizeLeftRight
            }
        };
        match &self.drag {
            Some(UiDrag::Pan { .. }) => return ClosedHand,
            Some(UiDrag::Side { side: s, .. }) => return side(*s),
            Some(UiDrag::Corner { sign, .. }) => return corner(*sign),
            _ => {}
        }
        let tool = self.session.tool;
        if tool == Tool::Crop {
            if let Some(handle) = self.crop_handle_at(position) {
                return match handle {
                    0 | 7 => ResizeUpLeftDownRight,
                    2 | 5 => ResizeUpRightDownLeft,
                    1 | 6 => ResizeUpDown,
                    _ => ResizeLeftRight,
                };
            }
        }
        match self.padding_hit(position) {
            Some(PaddingHandle::Corner(sign)) => return corner(sign),
            Some(PaddingHandle::Side(s)) => return side(s),
            Option::None => {}
        }
        if !self.canvas_bounds().contains(&position) {
            return OpenHand;
        }
        if self.session.entry.is_some() {
            return IBeam;
        }
        match tool {
            Tool::Select => Arrow,
            Tool::Marker => None,
            Tool::Blur if self.session.prefs.blur_kind == BlurKind::Brush => None,
            Tool::Crop
                if self
                    .session
                    .crop
                    .rect
                    .is_some_and(|r| contains(r, self.to_canvas(position))) =>
            {
                PointingHand
            }
            _ => Crosshair,
        }
    }

    /// Whether a window position is on the line being typed.
    fn text_byte_at(&self, position: Point<Pixels>) -> Option<usize> {
        let content = self.session.entry.as_ref()?.content();
        let line = raster::text_line(content);
        let origin = raster::text_origin(content, line.width);
        let at = self.to_image(position);
        let area = [
            origin.x - content.font_size * 0.2,
            origin.y - content.font_size * 0.1,
            line.width.max(60. / self.view.k(self.session.zoom)) + content.font_size * 0.4,
            content.font_size * 1.3,
        ];
        contains(area, at).then(|| line.byte_at(at.x - origin.x))
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        let position = event.position;
        let pointer = Pointer {
            at: self.to_canvas(position),
            shift: event.modifiers.shift,
        };
        let pan = UiDrag::Pan {
            start: position,
            pan: self.view.pan,
        };
        let padding = self.session.prefs.bg.padding();
        let on_canvas = self.canvas_bounds().contains(&position);
        let crop_handle = (self.session.tool == Tool::Crop)
            .then(|| self.crop_handle_at(position))
            .flatten();
        let drag = if let Some(handle) = crop_handle {
            self.session.crop_grab(handle);
            Some(UiDrag::Canvas)
        } else if let Some(handle) = self.padding_hit(position) {
            self.session.commit_text();
            Some(match handle {
                PaddingHandle::Corner(sign) => UiDrag::Corner {
                    sign,
                    start: position,
                    padding,
                },
                PaddingHandle::Side(side) => UiDrag::Side {
                    side,
                    start: position,
                    padding,
                },
            })
        } else if let Some(byte) = self.text_byte_at(position) {
            if let Some(entry) = &mut self.session.entry {
                if event.click_count == 2 {
                    entry.select_all();
                } else {
                    entry.move_to(byte, event.modifiers.shift);
                }
            }
            Some(UiDrag::TextSelect)
        } else if self.session.entry.is_some() {
            self.session.commit_text();
            (!on_canvas).then_some(pan)
        } else if !on_canvas {
            Some(pan)
        } else {
            match self.session.pointer_down(pointer, event.click_count) {
                Effect::Pan => Some(pan),
                Effect::None => self.session.dragging().then_some(UiDrag::Canvas),
            }
        };
        // The crop tool tracks its drag itself.
        self.drag = drag
            .or_else(|| (on_canvas && self.session.tool == Tool::Crop).then_some(UiDrag::Canvas));
        self.cursor = self.cursor_at(position);
        cx.notify();
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let position = event.position;
        if self.drag.is_some() && event.pressed_button != Some(MouseButton::Left) {
            // Released outside the window.
            self.release(cx);
        }
        let mut changed = false;
        match &self.drag {
            Some(UiDrag::Canvas) => {
                changed = self.session.pointer_move(Pointer {
                    at: self.to_canvas(position),
                    shift: event.modifiers.shift,
                });
            }
            Some(UiDrag::Pan { start, pan }) => {
                self.view.pan = limit_pan(
                    *pan + (position - *start),
                    self.view.bounds.get().size,
                    self.session.canvas_size(),
                    self.view.k(self.session.zoom),
                );
                changed = true;
            }
            Some(UiDrag::TextSelect) => {
                let at = self.to_image(position);
                if let Some(entry) = &mut self.session.entry {
                    let content = entry.content();
                    let line = raster::text_line(content);
                    let byte = line.byte_at(at.x - raster::text_origin(content, line.width).x);
                    entry.move_to(byte, true);
                    changed = true;
                }
            }
            Some(UiDrag::Side {
                side,
                start,
                padding,
            }) => {
                // "Fit" may change the zoom mid-drag.
                let scale = 1. / self.view.k(self.session.zoom);
                let moved = position - *start;
                let (dx, dy) = (f32::from(moved.x) * scale, f32::from(moved.y) * scale);
                let delta = [-dy, dx, dy, -dx][*side];
                let (side, padding) = (*side, *padding);
                let value = (padding[side] as f32 + delta).round().max(0.);
                let next = if self.pad_locked {
                    let difference = value - padding[side] as f32;
                    padding.map(|p| (p as f32 + difference).round().max(0.) as u32)
                } else {
                    let mut next = self.session.prefs.bg.padding();
                    next[side] = value as u32;
                    next
                };
                self.session.update_bg(|bg| bg.set_padding(next));
                changed = true;
            }
            Some(UiDrag::Corner {
                sign,
                start,
                padding,
            }) => {
                let scale = 1. / self.view.k(self.session.zoom);
                let moved = position - *start;
                let delta = ((sign.0 * f32::from(moved.x) + sign.1 * f32::from(moved.y)) * scale
                    / 2.)
                    .round();
                let next = padding.map(|p| (p as f32 + delta).max(0.) as u32);
                self.session.update_bg(|bg| bg.set_padding(next));
                changed = true;
            }
            Some(UiDrag::Slider(kind)) => {
                let kind = *kind;
                self.slide(kind, position.x);
                changed = true;
            }
            Some(UiDrag::Saturation) => {
                self.pick_saturation(position, window, cx);
                changed = true;
            }
            Some(UiDrag::Hue) => {
                self.pick_hue(position, window, cx);
                changed = true;
            }
            None => {
                let inside = self.view.bounds.get().contains(&position)
                    && self.menu.is_none()
                    && self.picker.is_none();
                if inside {
                    let hover = self.session.hover;
                    self.session.pointer_move(Pointer {
                        at: self.to_canvas(position),
                        shift: event.modifiers.shift,
                    });
                    changed = hover != self.session.hover;
                } else if self.session.hover.take().is_some() {
                    changed = true;
                }
            }
        }
        let cursor = self.cursor_at(position);
        let over_handle = self.session.prefs.bg.enabled;
        if cursor != self.cursor {
            self.cursor = cursor;
            changed = true;
        }
        if changed || (over_handle && self.view.bounds.get().contains(&position)) {
            cx.notify();
        }
    }

    pub(crate) fn release(&mut self, cx: &mut Context<Self>) {
        match self.drag.take() {
            Some(UiDrag::Canvas) => self.session.pointer_up(),
            Some(UiDrag::Slider(_)) => self.session.end_gesture(),
            None => return,
            _ => {}
        }
        cx.notify();
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let delta = match event.delta {
            ScrollDelta::Pixels(delta) => f32::from(delta.y),
            ScrollDelta::Lines(delta) => delta.y,
        };
        if delta == 0. {
            return;
        }
        let factor = if delta > 0. { 1.1 } else { 1. / 1.1 };
        self.zoom_at(event.position, self.session.zoom * factor);
        cx.notify();
    }

    pub(crate) fn viewport(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let bounds = self.view.bounds.clone();
        let editor = cx.entity();
        let measured = editor.clone();
        let monitor_labels = self.crop_labels(cx);
        div()
            .id("editor-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .cursor(self.cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if this.canvas_bounds().contains(&event.position) {
                        this.menu = Some(Menu::Context(event.position));
                        cx.notify();
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(|this, event, _, cx| this.wheel(event, cx)))
            .child(
                canvas(
                    move |area, window, _| {
                        if bounds.replace(area) != area {
                            let editor = measured.clone();
                            window.on_next_frame(move |_, cx| {
                                editor.update(cx, |editor, cx| {
                                    editor.session.fit_requested = true;
                                    cx.notify();
                                });
                            });
                        }
                    },
                    move |area, _, window, cx| {
                        paint_dots(area, window);
                        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                            let this = editor.read(cx);
                            this.paint_picture(window);
                            this.paint_crop(window);
                            this.paint_selection(window);
                            this.paint_tool_hints(window);
                            this.paint_text_entry(window);
                            this.paint_padding_handles(window);
                        });
                        let focus = editor.read(cx).focus.clone();
                        if editor.read(cx).session.entry.is_some() {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(area, editor.clone()),
                                cx,
                            );
                        }
                        // Window-wide, so drags continue outside.
                        let target = editor.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                target.update(cx, |this, cx| this.drag_to(event, window, cx));
                            }
                        });
                        let target = editor.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && event.button == MouseButton::Left
                            {
                                target.update(cx, |this, cx| this.release(cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(monitor_labels)
    }
}

enum PaddingHandle {
    Side(usize),
    Corner((f32, f32)),
}

/// Caret in text colour, unless invisible on the box.
fn content_color(color: u32, bg: TextBg) -> u32 {
    match bg {
        TextBg::White if color == 0xffffff => 0x000000,
        _ => color,
    }
}

fn paint_dots(area: Bounds<Pixels>, window: &mut Window) {
    let step = f32::from(px(20.));
    let (width, height) = (f32::from(area.size.width), f32::from(area.size.height));
    let mut x = step / 2.;
    while x < width {
        let mut y = step / 2.;
        while y < height {
            window.paint_quad(fill(
                Bounds::new(
                    area.origin + point(gpui::px(x - 1.), gpui::px(y - 1.)),
                    size(gpui::px(2.), gpui::px(2.)),
                ),
                rgba(0xffffff09),
            ));
            y += step;
        }
        x += step;
    }
}

#[cfg(test)]
mod tests {
    use super::{limit_pan, origin_of};
    use gpui::{point, size, Bounds};

    #[test]
    fn the_canvas_is_centred_and_pan_is_limited_to_the_margin() {
        let viewport = Bounds::new(
            point(gpui::px(10.), gpui::px(20.)),
            size(gpui::px(600.), gpui::px(400.)),
        );
        let origin = origin_of(
            viewport,
            (400, 200),
            1.,
            point(gpui::px(12.), gpui::px(-8.)),
        );
        assert_eq!(origin, point(gpui::px(122.), gpui::px(112.)));
        let pan = limit_pan(
            point(gpui::px(5000.), gpui::px(-5000.)),
            viewport.size,
            (400, 200),
            1.,
        );
        // (400 + 960 - 600) / 2 and (200 + 960 - 400) / 2.
        assert_eq!(pan, point(gpui::px(380.), gpui::px(-380.)));
    }
}
