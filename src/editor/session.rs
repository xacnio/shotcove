//! UI-independent editing state: tools, gestures, annotations and history.

use super::{input::TextEntry, model::*, prefs::Prefs, raster};
use crate::crop::Crop;
use image::RgbaImage;
use std::sync::Arc;

pub struct Patch {
    pub x: u32,
    pub y: u32,
    pub before: RgbaImage,
    pub after: RgbaImage,
}

enum Step {
    Add(Op),
    Modify {
        before: Op,
        after: Op,
    },
    Remove {
        index: usize,
        op: Op,
    },
    Paint(Patch),
    Crop {
        before: Arc<RgbaImage>,
        ops: Vec<Op>,
        after: Arc<RgbaImage>,
    },
}

#[derive(Clone)]
pub struct Brush {
    pub points: Vec<Pt>,
    pub radius: f32,
    pub block: f32,
    pub rev: u64,
}

enum Drag {
    Move { start: Pt, before: Op },
    Handle { index: usize, before: Op },
    Rotate { start: Pt, before: Op },
    Draw,
}

/// Canvas pixels, unclamped.
#[derive(Clone, Copy)]
pub struct Pointer {
    pub at: Pt,
    pub shift: bool,
}

#[derive(PartialEq, Debug)]
pub enum Effect {
    None,
    /// Pressing empty space pans.
    Pan,
}

pub struct Session {
    pub base: Arc<RgbaImage>,
    pub base_rev: u64,
    pub ops: Vec<Op>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    pub tool: Tool,
    pub prefs: Prefs,
    pub selected: Option<u64>,
    pub current: Option<Op>,
    pub brush: Option<Brush>,
    /// Brush outline position, image pixels.
    pub hover: Option<Pt>,
    drag: Option<Drag>,
    /// One history entry per slider drag.
    gesture: Option<Op>,
    pub crop: Crop,
    pub entry: Option<TextEntry>,
    pub zoom: f32,
    pub original_size: (u32, u32),
    pub monitor_rects: Vec<[u32; 4]>,
    pub fit_requested: bool,
    pub prefs_dirty: bool,
}

impl Session {
    pub fn new(
        image: RgbaImage,
        prefs: Prefs,
        is_window: bool,
        monitor_rects: Vec<[u32; 4]>,
    ) -> Self {
        let mut session = Self {
            original_size: image.dimensions(),
            base: Arc::new(image),
            base_rev: next_stamp(),
            ops: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            tool: Tool::Crop,
            prefs,
            selected: None,
            current: None,
            brush: None,
            hover: None,
            drag: None,
            gesture: None,
            crop: Crop::default(),
            entry: None,
            zoom: 1.,
            monitor_rects,
            fit_requested: true,
            prefs_dirty: false,
        };
        // Picked windows start with the background tool, others with crop.
        session.prefs.bg.enabled = is_window;
        if is_window {
            session.tool = Tool::Background;
        } else {
            session.select_all_for_crop();
        }
        session
    }

    pub fn canvas_size(&self) -> (u32, u32) {
        self.prefs.bg.canvas_size(self.base.dimensions())
    }

    pub fn offset(&self) -> Pt {
        let (x, y) = self.prefs.bg.offset();
        pt(x as f32, y as f32)
    }

    fn clamped(&self, at: Pt) -> Pt {
        let (w, h) = self.canvas_size();
        pt(at.x.clamp(0., w as f32), at.y.clamp(0., h as f32))
    }

    fn image_position(&self, at: Pt) -> Pt {
        let (at, offset) = (self.clamped(at), self.offset());
        pt(at.x - offset.x, at.y - offset.y)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.ops.iter().position(|op| op.id == id)
    }

    pub fn selected_op(&self) -> Option<&Op> {
        let id = self.selected?;
        self.ops.iter().find(|op| op.id == id)
    }

    pub fn selection(&self) -> Option<&Op> {
        (self.tool == Tool::Select)
            .then(|| self.selected_op())
            .flatten()
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Lets a moved op be shifted instead of redrawn.
    pub fn moving(&self) -> Option<(u64, Pt)> {
        let Some(Drag::Move { before, .. }) = &self.drag else {
            return None;
        };
        let now = self.ops.iter().find(|op| op.id == before.id)?;
        let (a, b) = (before.bbox(), now.bbox());
        Some((before.id, pt(b[0] - a[0], b[1] - a[1])))
    }

    fn push(&mut self, step: Step) {
        self.undo.push(step);
        self.redo.clear();
    }

    pub fn push_op(&mut self, op: Op) {
        self.ops.push(op.clone());
        self.push(Step::Add(op));
    }

    fn record_change(&mut self, before: Op) {
        let Some(index) = self.index_of(before.id) else {
            return;
        };
        let after = self.ops[index].clone();
        if after.kind != before.kind || after.color != before.color || after.size != before.size {
            self.push(Step::Modify { before, after });
        }
    }

    pub fn modify_selected(&mut self, change: impl FnOnce(&mut Op)) {
        if self.tool != Tool::Select {
            return;
        }
        let Some(index) = self.selected.and_then(|id| self.index_of(id)) else {
            return;
        };
        let before = self.ops[index].clone();
        change(&mut self.ops[index]);
        if self.ops[index] == before {
            return;
        }
        self.ops[index].touch();
        if self.gesture.is_none() {
            self.record_change(before);
        }
    }

    pub fn begin_gesture(&mut self) {
        self.gesture = self.selection().cloned();
    }

    pub fn end_gesture(&mut self) {
        if let Some(before) = self.gesture.take() {
            self.record_change(before);
        }
    }

    pub fn set_color(&mut self, color: u32) {
        self.prefs.color = Hex(color);
        self.modify_selected(|op| op.color = color);
        self.prefs_dirty = true;
    }

    pub fn set_size_idx(&mut self, index: usize) {
        self.prefs.size_idx = index.min(SIZES.len() - 1);
        let (px, block) = (self.prefs.px(), self.prefs.blur_block());
        self.modify_selected(|op| match &mut op.kind {
            Kind::Marker { .. } => op.size = px * 2.2,
            Kind::Blur { block: old, .. } => *old = block,
            _ => op.size = px,
        });
        self.prefs_dirty = true;
    }

    pub fn set_stroke_size(&mut self, size: f32) {
        self.prefs.stroke_size = size;
        self.modify_selected(|op| {
            if matches!(op.kind, Kind::Arrow { .. } | Kind::Shape { .. }) {
                op.size = size;
            }
        });
        self.prefs_dirty = true;
    }

    pub fn set_shape_kind(&mut self, shape: Shape) {
        self.prefs.shape_kind = shape;
        self.modify_selected(|op| {
            if let Kind::Shape { shape: old, .. } = &mut op.kind {
                *old = shape;
            }
        });
        self.prefs_dirty = true;
    }

    pub fn set_arrow_kind(&mut self, style: ArrowKind) {
        self.prefs.arrow_kind = style;
        self.modify_selected(|op| {
            if let Kind::Arrow { style: old, .. } = &mut op.kind {
                *old = style;
            }
        });
        self.prefs_dirty = true;
    }

    pub fn set_blur_kind(&mut self, kind: BlurKind) {
        self.prefs.blur_kind = kind;
        self.hover = None;
        self.prefs_dirty = true;
    }

    fn modify_text(&mut self, change: impl FnOnce(&mut TextBox)) {
        self.modify_selected(|op| {
            if let Kind::Text(text) = &mut op.kind {
                change(text);
            }
        });
        self.prefs_dirty = true;
    }

    pub fn set_font_kind(&mut self, font: String) {
        self.prefs.font_kind = font.clone();
        self.modify_text(|text| text.font = font);
    }

    pub fn set_font_bold(&mut self, value: bool) {
        self.prefs.font_bold = value;
        self.modify_text(|text| text.bold = value);
    }

    pub fn set_font_italic(&mut self, value: bool) {
        self.prefs.font_italic = value;
        self.modify_text(|text| text.italic = value);
    }

    pub fn set_font_underline(&mut self, value: bool) {
        self.prefs.font_underline = value;
        self.modify_text(|text| text.underline = value);
    }

    pub fn set_text_bg(&mut self, bg: TextBg) {
        self.prefs.text_bg = bg;
        self.modify_text(|text| text.bg = bg);
    }

    pub fn set_text_font_size(&mut self, size: f32) {
        self.prefs.text_font_size = size;
        self.modify_text(|text| text.font_size = size);
    }

    pub fn set_text_h_align(&mut self, align: HAlign) {
        self.prefs.text_h_align = align;
        self.modify_text(|text| text.h_align = align);
    }

    pub fn set_text_v_align(&mut self, align: VAlign) {
        self.prefs.text_v_align = align;
        self.modify_text(|text| text.v_align = align);
    }

    pub fn update_bg(&mut self, change: impl FnOnce(&mut Background)) {
        let before = self.prefs.bg;
        change(&mut self.prefs.bg);
        let after = self.prefs.bg;
        if before.enabled != after.enabled || before.padding() != after.padding() {
            self.fit_requested = true;
        }
        self.prefs_dirty = true;
    }

    pub fn deselect(&mut self) {
        self.selected = None;
        self.drag = None;
        self.gesture = None;
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.commit_text();
        self.tool = tool;
        self.hover = None;
        self.current = None;
        self.drag = None;
        if tool != Tool::Select {
            self.deselect();
        }
        if tool == Tool::Crop {
            self.select_all_for_crop();
        } else {
            self.cancel_crop();
        }
    }

    fn switch_to_select(&mut self, id: u64) {
        self.tool = Tool::Select;
        self.hover = None;
        self.selected = Some(id);
    }

    pub fn bring_to_front(&mut self) {
        let Some(index) = self.selected.and_then(|id| self.index_of(id)) else {
            return;
        };
        let op = self.ops.remove(index);
        self.ops.push(op);
    }

    pub fn send_to_back(&mut self) {
        let Some(index) = self.selected.and_then(|id| self.index_of(id)) else {
            return;
        };
        let op = self.ops.remove(index);
        self.ops.insert(0, op);
    }

    pub fn delete_selected(&mut self) {
        let Some(index) = self.selected.and_then(|id| self.index_of(id)) else {
            return;
        };
        let op = self.ops.remove(index);
        self.push(Step::Remove { index, op });
        self.deselect();
    }

    pub fn undo(&mut self) {
        self.commit_text();
        self.cancel_crop();
        self.deselect();
        let Some(step) = self.undo.pop() else { return };
        match &step {
            Step::Add(op) => {
                if let Some(index) = self.index_of(op.id) {
                    self.ops.remove(index);
                }
            }
            Step::Modify { before, .. } => {
                if let Some(index) = self.index_of(before.id) {
                    self.ops[index] = before.clone();
                }
            }
            Step::Remove { index, op } => self.ops.insert((*index).min(self.ops.len()), op.clone()),
            Step::Paint(patch) => self.apply_patch(patch.x, patch.y, &patch.before),
            Step::Crop { before, ops, .. } => {
                self.set_base(before.clone());
                self.ops = ops.clone();
            }
        }
        self.redo.push(step);
    }

    pub fn redo(&mut self) {
        self.commit_text();
        self.cancel_crop();
        self.deselect();
        let Some(step) = self.redo.pop() else { return };
        match &step {
            Step::Add(op) => self.ops.push(op.clone()),
            Step::Modify { after, .. } => {
                if let Some(index) = self.index_of(after.id) {
                    self.ops[index] = after.clone();
                }
            }
            Step::Remove { op, .. } => {
                if let Some(index) = self.index_of(op.id) {
                    self.ops.remove(index);
                }
            }
            Step::Paint(patch) => self.apply_patch(patch.x, patch.y, &patch.after),
            Step::Crop { after, .. } => {
                self.set_base(after.clone());
                self.ops.clear();
            }
        }
        self.undo.push(step);
    }

    fn apply_patch(&mut self, x: u32, y: u32, pixels: &RgbaImage) {
        image::imageops::replace(Arc::make_mut(&mut self.base), pixels, x.into(), y.into());
        self.base_rev = next_stamp();
    }

    fn set_base(&mut self, base: Arc<RgbaImage>) {
        self.base = base;
        self.base_rev = next_stamp();
        self.fit_requested = true;
    }

    pub fn commit_crop(&mut self, cropped: RgbaImage) {
        let before = self.base.clone();
        let ops = std::mem::take(&mut self.ops);
        let after = Arc::new(cropped);
        self.set_base(after.clone());
        self.prefs.bg.enabled = false;
        self.deselect();
        self.push(Step::Crop { before, ops, after });
    }

    pub fn flatten(&self) -> RgbaImage {
        self.scene().flatten()
    }

    pub fn scene(&self) -> raster::Scene<'_> {
        raster::Scene {
            base: &self.base,
            bg: self.prefs.bg,
            ops: &self.ops,
            // Monitor outlines only match the uncropped capture.
            monitors: if self.base.dimensions() == self.original_size {
                &self.monitor_rects
            } else {
                &[]
            },
        }
    }

    pub fn pointer_down(&mut self, pointer: Pointer, clicks: usize) -> Effect {
        if self.entry.is_some() {
            self.commit_text();
            return Effect::None;
        }
        let at = self.image_position(pointer.at);
        match self.tool {
            Tool::Select => return self.select_down(at, clicks),
            Tool::Crop => {
                self.crop_press(self.clamped(pointer.at));
                return Effect::None;
            }
            _ => {}
        }
        self.cancel_crop();
        self.selected = None;
        let color = self.prefs.color.0;
        let kind = match self.tool {
            Tool::Text => {
                self.start_text(at);
                return Effect::None;
            }
            Tool::Blur if self.prefs.blur_kind == BlurKind::Brush => {
                self.brush = Some(Brush {
                    points: vec![at],
                    radius: self.prefs.brush_radius(),
                    block: self.prefs.blur_block(),
                    rev: next_stamp(),
                });
                self.drag = Some(Drag::Draw);
                return Effect::None;
            }
            Tool::Blur => (
                self.prefs.px(),
                Kind::Blur {
                    from: at,
                    to: at,
                    block: self.prefs.blur_block(),
                },
            ),
            Tool::Marker => (self.prefs.px() * 2.2, Kind::Marker { points: vec![at] }),
            Tool::Arrow => (
                self.prefs.stroke_size,
                Kind::Arrow {
                    style: self.prefs.arrow_kind,
                    from: at,
                    to: at,
                },
            ),
            Tool::Shape => (
                self.prefs.stroke_size,
                Kind::Shape {
                    shape: self.prefs.shape_kind,
                    from: at,
                    to: at,
                },
            ),
            _ => return Effect::None,
        };
        self.current = Some(Op::new(color, kind.0, kind.1));
        self.drag = Some(Drag::Draw);
        Effect::None
    }

    fn select_down(&mut self, at: Pt, clicks: usize) -> Effect {
        if clicks == 2 {
            let hit = self.ops.iter().rev().find(|op| op.hit(at, self.zoom));
            if let Some((id, true)) = hit.map(|op| (op.id, op.text().is_some())) {
                self.edit_text(id);
                return Effect::None;
            }
        }
        if let Some(op) = self.selected_op().cloned() {
            let reach = (10. / self.zoom).max(8.);
            let near = |p: Pt| (at.x - p.x).hypot(at.y - p.y) <= reach;
            if op.rotation_handle(self.zoom).is_some_and(near) {
                self.drag = Some(Drag::Rotate {
                    start: at,
                    before: op,
                });
                return Effect::None;
            }
            if let Some(index) = op.handles().into_iter().position(near) {
                self.drag = Some(Drag::Handle { index, before: op });
                return Effect::None;
            }
        }
        let hit = self.ops.iter().rev().find(|op| op.hit(at, self.zoom));
        match hit.cloned() {
            Some(op) => {
                self.selected = Some(op.id);
                self.drag = Some(Drag::Move {
                    start: at,
                    before: op,
                });
                Effect::None
            }
            None => {
                self.selected = None;
                Effect::Pan
            }
        }
    }

    /// Returns whether the view changed.
    pub fn pointer_move(&mut self, pointer: Pointer) -> bool {
        if self.tool == Tool::Crop {
            return self.crop_move(pointer.at, self.clamped(pointer.at));
        }
        let at = self.image_position(pointer.at);
        if let Some(drag) = &self.drag {
            let next = match drag {
                Drag::Move { start, before } => {
                    let (dx, dy) = (at.x - start.x, at.y - start.y);
                    Some(if dx == 0. && dy == 0. {
                        before.clone()
                    } else {
                        before.translated(dx, dy)
                    })
                }
                Drag::Handle { index, before } => Some(before.with_handle(*index, at)),
                Drag::Rotate { start, before } => Some(before.rotated(*start, at)),
                Drag::Draw => None,
            };
            if let Some(next) = next {
                if let Some(index) = self.index_of(next.id) {
                    self.ops[index] = next;
                }
                return true;
            }
        }
        let brushing = self.tool == Tool::Marker
            || (self.tool == Tool::Blur && self.prefs.blur_kind == BlurKind::Brush);
        if brushing {
            self.hover = Some(at);
        }
        if !matches!(self.drag, Some(Drag::Draw)) {
            return brushing;
        }
        if let Some(brush) = &mut self.brush {
            brush.points.push(at);
            brush.rev = next_stamp();
            return true;
        }
        let Some(op) = &mut self.current else {
            return brushing;
        };
        let snapped = |from: Pt| {
            if pointer.shift {
                snap_angle(from, at)
            } else {
                at
            }
        };
        match &mut op.kind {
            Kind::Marker { points } => points.push(at),
            Kind::Arrow { from, to, .. }
            | Kind::Shape { from, to, .. }
            | Kind::Blur { from, to, .. } => *to = snapped(*from),
            Kind::Text(_) => {}
        }
        op.touch();
        true
    }

    pub fn pointer_up(&mut self) {
        if self.tool == Tool::Crop {
            self.crop_release();
            return;
        }
        match self.drag.take() {
            Some(
                Drag::Move { before, .. }
                | Drag::Handle { before, .. }
                | Drag::Rotate { before, .. },
            ) => self.record_change(before),
            Some(Drag::Draw) => self.finish_drawing(),
            None => {}
        }
    }

    fn finish_drawing(&mut self) {
        if let Some(brush) = self.brush.take() {
            if let Some(patch) = raster::brush_patch(&self.base, &brush) {
                self.apply_patch(patch.x, patch.y, &patch.after);
                self.push(Step::Paint(patch));
            }
            return;
        }
        let Some(mut op) = self.current.take() else {
            return;
        };
        let moved = match &op.kind {
            Kind::Marker { points } => points.len() > 2,
            Kind::Arrow { from, to, .. }
            | Kind::Shape { from, to, .. }
            | Kind::Blur { from, to, .. } => {
                (to.x - from.x).abs() > 3. || (to.y - from.y).abs() > 3.
            }
            Kind::Text(_) => false,
        };
        if !moved {
            return;
        }
        if let Kind::Marker { points } = &op.kind {
            if is_straight_path(points) {
                op.kind = Kind::Shape {
                    shape: Shape::Line,
                    from: points[0],
                    to: points[points.len() - 1],
                };
                op.touch();
            }
        }
        let id = op.id;
        self.push_op(op);
        if self.tool != Tool::Marker {
            self.switch_to_select(id);
        }
    }

    pub fn start_text(&mut self, at: Pt) {
        let entry = TextEntry::new(at, &self.prefs);
        self.entry = Some(entry);
    }

    pub fn edit_text(&mut self, id: u64) {
        let Some(op) = self.ops.iter().find(|op| op.id == id) else {
            return;
        };
        self.selected = Some(id);
        self.entry = TextEntry::edit(op);
    }

    pub fn cancel_text(&mut self) {
        self.entry = None;
    }

    pub fn commit_text(&mut self) {
        let Some(entry) = self.entry.take() else {
            return;
        };
        let text = entry.text().trim().to_owned();
        match entry.target {
            Some(id) => {
                let Some(index) = self.index_of(id) else {
                    return;
                };
                if text.is_empty() {
                    let op = self.ops.remove(index);
                    self.push(Step::Remove { index, op });
                    self.deselect();
                } else if self.ops[index].text().is_some_and(|old| old.text != text) {
                    let before = self.ops[index].clone();
                    if let Kind::Text(old) = &mut self.ops[index].kind {
                        old.text = text;
                    }
                    self.ops[index].touch();
                    self.record_change(before);
                }
            }
            None if !text.is_empty() => {
                let mut op = entry.preview();
                if let Kind::Text(content) = &mut op.kind {
                    content.text = text;
                    content.w = super::input::fitted_width(content);
                }
                let id = op.id;
                self.push_op(op);
                self.switch_to_select(id);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    pub fn session() -> Session {
        let image = RgbaImage::from_pixel(200, 100, Rgba([10, 20, 30, 255]));
        let mut session = Session::new(image, Prefs::default(), false, Vec::new());
        session.set_tool(Tool::Arrow);
        session
    }

    fn drag(session: &mut Session, from: (f32, f32), to: (f32, f32)) {
        let at = |(x, y): (f32, f32)| Pointer {
            at: pt(x, y),
            shift: false,
        };
        session.pointer_down(at(from), 1);
        session.pointer_move(at(to));
        session.pointer_up();
    }

    #[test]
    fn drawing_selects_the_annotation_and_every_change_can_be_undone() {
        let mut session = session();
        drag(&mut session, (10., 10.), (110., 10.));
        assert_eq!(session.tool, Tool::Select);
        assert!(session.selection().is_some());

        drag(&mut session, (60., 10.), (60., 40.));
        assert_eq!(session.ops[0].bbox()[1], 40.);
        session.set_color(0x00ff00);
        session.delete_selected();
        assert!(session.ops.is_empty());

        session.undo();
        assert_eq!(session.ops[0].color, 0x00ff00);
        session.undo();
        assert_eq!(session.ops[0].color, 0xef4444);
        session.undo();
        assert_eq!(session.ops[0].bbox()[1], 10.);
        session.undo();
        assert!(session.ops.is_empty() && !session.can_undo());
        for _ in 0..4 {
            session.redo();
        }
        assert!(session.ops.is_empty() && !session.can_redo());
    }

    #[test]
    fn undo_follows_the_annotation_after_reordering() {
        let mut session = session();
        drag(&mut session, (10., 10.), (110., 10.));
        let first = session.ops[0].id;
        session.set_tool(Tool::Arrow);
        drag(&mut session, (10., 60.), (110., 60.));
        session.send_to_back();
        assert_eq!(session.ops[1].id, first);
        session.undo();
        assert_eq!(session.ops.len(), 1);
        assert_eq!(session.ops[0].id, first);
    }

    #[test]
    fn a_slider_drag_is_one_history_entry() {
        let mut session = session();
        drag(&mut session, (10., 10.), (110., 10.));
        session.begin_gesture();
        for size in [5., 9., 12.] {
            session.set_stroke_size(size);
        }
        session.end_gesture();
        session.undo();
        assert_eq!(session.ops[0].size, 2.);
    }

    #[test]
    fn straight_marker_strokes_become_lines_and_the_pen_stays_active() {
        let mut session = session();
        session.set_tool(Tool::Marker);
        session.pointer_down(
            Pointer {
                at: pt(10., 10.),
                shift: false,
            },
            1,
        );
        for x in [30., 60., 90.] {
            session.pointer_move(Pointer {
                at: pt(x, 10.5),
                shift: false,
            });
        }
        session.pointer_up();
        assert_eq!(session.tool, Tool::Marker);
        assert!(matches!(
            session.ops[0].kind,
            Kind::Shape {
                shape: Shape::Line,
                ..
            }
        ));
    }

    #[test]
    fn brush_blur_changes_the_picture_and_undo_restores_it() {
        let mut image = RgbaImage::from_pixel(80, 80, Rgba([0, 0, 0, 255]));
        for (x, _, pixel) in image.enumerate_pixels_mut() {
            if x % 8 < 4 {
                *pixel = Rgba([255, 255, 255, 255]);
            }
        }
        let mut session = Session::new(image.clone(), Prefs::default(), false, Vec::new());
        session.set_tool(Tool::Blur);
        session.set_blur_kind(BlurKind::Brush);
        drag(&mut session, (20., 40.), (60., 40.));
        let grey = session.base.get_pixel(40, 40)[0];
        assert!((80..=175).contains(&grey), "{grey}");
        assert_eq!(session.base.get_pixel(0, 0), image.get_pixel(0, 0));
        session.undo();
        assert_eq!(*session.base, image);
        session.redo();
        assert_eq!(session.base.get_pixel(40, 40)[0], grey);
    }

    #[test]
    fn typed_text_is_trimmed_selected_and_editable_again() {
        let mut session = session();
        session.set_tool(Tool::Text);
        session.pointer_down(
            Pointer {
                at: pt(20., 20.),
                shift: false,
            },
            1,
        );
        session.entry.as_mut().unwrap().insert("  Merhaba  ");
        session.commit_text();
        assert_eq!(session.ops[0].text().unwrap().text, "Merhaba");
        assert_eq!(session.tool, Tool::Select);

        let id = session.ops[0].id;
        session.edit_text(id);
        session.entry.as_mut().unwrap().insert(" dünya");
        session.commit_text();
        assert_eq!(session.ops[0].text().unwrap().text, "Merhaba dünya");

        session.edit_text(id);
        session.entry.as_mut().unwrap().select_all();
        session.entry.as_mut().unwrap().insert("");
        session.commit_text();
        assert!(session.ops.is_empty());
        session.undo();
        assert_eq!(session.ops[0].text().unwrap().text, "Merhaba dünya");
    }

    #[test]
    fn empty_space_pans_and_padding_asks_for_a_new_fit() {
        let mut session = session();
        session.set_tool(Tool::Select);
        let effect = session.pointer_down(
            Pointer {
                at: pt(150., 80.),
                shift: false,
            },
            1,
        );
        assert_eq!(effect, Effect::Pan);
        session.fit_requested = false;
        session.update_bg(|bg| bg.color1 = Hex(1));
        assert!(!session.fit_requested);
        session.update_bg(|bg| bg.enabled = true);
        assert!(session.fit_requested);
        assert_eq!(session.canvas_size(), (320, 220));
    }
}
