//! Crop tool. The rectangle is in canvas pixels and may extend past the canvas.

use crate::ui::accent;
use crate::{
    editor::{
        model::{contains, norm_rect, pt, Pt, Rect, Tool},
        session::Session,
        Editor,
    },
    gallery_ui::icon,
    i18n::{t, tf},
    shot,
    ui::px,
};
use gpui::{prelude::*, *};
use image::RgbaImage;

#[derive(Clone, Copy)]
enum Drag {
    New(Pt, Pt),
    Move(Pt, Rect),
    Handle(usize, Rect),
}

#[derive(Default)]
pub struct Crop {
    pub rect: Option<Rect>,
    drag: Option<Drag>,
    /// Full-image rectangle: a drag inside starts a new one.
    fresh: bool,
    pub picking_window: bool,
}

impl Crop {
    pub fn drawing(&self) -> Option<Rect> {
        match self.drag {
            Some(Drag::New(from, to)) => Some(norm_rect(from, to)),
            _ => None,
        }
    }
}

/// Handle positions, row by row.
pub fn handles([x, y, w, h]: Rect) -> [Pt; 8] {
    [
        pt(x, y),
        pt(x + w / 2., y),
        pt(x + w, y),
        pt(x, y + h / 2.),
        pt(x + w, y + h / 2.),
        pt(x, y + h),
        pt(x + w / 2., y + h),
        pt(x + w, y + h),
    ]
}

fn normalized([mut x, mut y, mut w, mut h]: Rect) -> Rect {
    if w < 0. {
        x += w;
        w = -w;
    }
    if h < 0. {
        y += h;
        h = -h;
    }
    [x, y, w, h]
}

fn move_handle([x, y, w, h]: Rect, index: usize, to: Pt) -> Rect {
    let (mut left, mut top, mut right, mut bottom) = (x, y, x + w, y + h);
    if matches!(index, 0 | 3 | 5) {
        left = to.x;
    }
    if matches!(index, 2 | 4 | 7) {
        right = to.x;
    }
    if index <= 2 {
        top = to.y;
    }
    if index >= 5 {
        bottom = to.y;
    }
    normalized([left, top, right - left, bottom - top])
}

impl Session {
    pub fn whole_canvas(&self) -> Rect {
        let (w, h) = self.canvas_size();
        [0., 0., w as f32, h as f32]
    }

    /// Presets only apply at the captured size.
    pub fn is_uncropped(&self) -> bool {
        self.canvas_size() == self.original_size
    }

    pub fn select_all_for_crop(&mut self) {
        self.crop = Crop {
            rect: Some(self.whole_canvas()),
            fresh: true,
            ..Crop::default()
        };
    }

    pub fn cancel_crop(&mut self) {
        self.crop = Crop::default();
    }

    pub fn set_crop(&mut self, rect: Rect) {
        self.commit_text();
        self.tool = Tool::Crop;
        self.deselect();
        self.hover = None;
        self.crop = Crop {
            rect: Some(rect),
            ..Crop::default()
        };
    }

    pub fn crop_grab(&mut self, handle: usize) {
        if let Some(rect) = self.crop.rect {
            self.crop.fresh = false;
            self.crop.drag = Some(Drag::Handle(handle, rect));
        }
    }

    pub fn crop_press(&mut self, at: Pt) {
        if let Some(rect) = self.crop.rect {
            if !self.crop.fresh && contains(rect, at) {
                self.crop.drag = Some(Drag::Move(at, rect));
                return;
            }
        }
        self.crop.rect = None;
        self.crop.fresh = false;
        self.crop.drag = Some(Drag::New(at, at));
    }

    /// `raw` may leave the canvas; `inside` is clamped.
    pub fn crop_move(&mut self, raw: Pt, inside: Pt) -> bool {
        match &mut self.crop.drag {
            Some(Drag::New(_, to)) => *to = inside,
            Some(Drag::Move(start, [x, y, w, h])) => {
                self.crop.rect = Some([*x + raw.x - start.x, *y + raw.y - start.y, *w, *h]);
            }
            Some(Drag::Handle(index, base)) => {
                self.crop.rect = Some(move_handle(*base, *index, raw));
            }
            None => return false,
        }
        true
    }

    pub fn crop_release(&mut self) {
        if let Some(Drag::New(from, to)) = self.crop.drag.take() {
            // A click selects the whole image.
            self.crop.rect = Some(
                if (to.x - from.x).abs() > 3. || (to.y - from.y).abs() > 3. {
                    norm_rect(from, to)
                } else {
                    self.whole_canvas()
                },
            );
        }
    }

    pub fn apply_crop(&mut self) {
        let Some([x, y, w, h]) = self.crop.rect.filter(|r| r[2] >= 4. && r[3] >= 4.) else {
            self.cancel_crop();
            return;
        };
        // Flattens background and annotations. Whole pixels avoid seams.
        let source = self.flatten();
        let (left, top) = (x.floor() as i64, y.floor() as i64);
        let width = ((x + w).ceil() as i64 - left).max(1) as u32;
        let height = ((y + h).ceil() as i64 - top).max(1) as u32;
        // Outside the canvas stays transparent.
        let mut output = RgbaImage::new(width, height);
        image::imageops::replace(&mut output, &source, -left, -top);
        self.cancel_crop();
        self.commit_crop(output);
    }
}

fn monitor_name(names: &[String], index: usize) -> SharedString {
    names
        .get(index)
        .filter(|name| !name.is_empty())
        .map(|name| name.clone().into())
        .unwrap_or_else(|| tf("editor.monitorCrop", &[&(index + 1)]))
}

impl Editor {
    pub(crate) fn has_monitor_presets(&self) -> bool {
        self.session.tool == Tool::Crop
            && self.session.is_uncropped()
            && self.meta.monitor_rects.len() > 1
    }

    pub(crate) fn has_window_presets(&self) -> bool {
        self.session.tool == Tool::Crop
            && self.session.is_uncropped()
            && !self.meta.windows.is_empty()
    }

    fn screen_rect(&self, [x, y, w, h]: Rect) -> Bounds<Pixels> {
        let k = self.view.k(self.session.zoom);
        let origin = self.canvas_origin();
        Bounds::new(
            origin + point(gpui::px(x * k), gpui::px(y * k)),
            size(gpui::px(w * k), gpui::px(h * k)),
        )
    }

    /// Handle under the pointer.
    pub(crate) fn crop_handle_at(&self, position: Point<Pixels>) -> Option<usize> {
        let rect = self.session.crop.rect?;
        let k = self.view.k(self.session.zoom);
        let origin = self.canvas_origin();
        let reach = f32::from(px(7.));
        handles(rect).iter().position(|handle| {
            let at = origin + point(gpui::px(handle.x * k), gpui::px(handle.y * k));
            f32::from(at.x - position.x).abs() <= reach
                && f32::from(at.y - position.y).abs() <= reach
        })
    }

    pub(crate) fn paint_crop(&self, window: &mut Window) {
        let amber = rgb(accent().base);
        let outline = |window: &mut Window, bounds, style| {
            window.paint_quad(quad(
                bounds,
                gpui::px(0.),
                rgba(0x00000000),
                gpui::px(1.5),
                amber,
                style,
            ));
        };
        if let Some(rect) = self.session.crop.drawing() {
            outline(window, self.screen_rect(rect), BorderStyle::Dashed);
            return;
        }
        let Some(rect) = self.session.crop.rect else {
            return;
        };
        let as_array = |b: Bounds<Pixels>| {
            [
                f32::from(b.left()).round() as i32,
                f32::from(b.top()).round() as i32,
                f32::from(b.size.width).round() as i32,
                f32::from(b.size.height).round() as i32,
            ]
        };
        let canvas = self.screen_rect(self.session.whole_canvas());
        let selected = self.screen_rect(rect);
        for [x, y, w, h] in shot::subtract_rect(as_array(canvas), as_array(selected)) {
            window.paint_quad(fill(
                Bounds::new(
                    point(gpui::px(x as f32), gpui::px(y as f32)),
                    size(gpui::px(w as f32), gpui::px(h as f32)),
                ),
                rgba(0x00000073),
            ));
        }
        outline(window, selected, BorderStyle::Solid);
        let diameter = px(10.);
        let k = self.view.k(self.session.zoom);
        for handle in handles(rect) {
            let at = self.canvas_origin() + point(gpui::px(handle.x * k), gpui::px(handle.y * k));
            window.paint_quad(quad(
                Bounds::new(
                    at - point(diameter / 2., diameter / 2.),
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

    /// Size label, Apply/Cancel and monitor names.
    pub(crate) fn crop_labels(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut elements = Vec::new();
        if self.session.tool != Tool::Crop {
            return elements;
        }
        let area = self.view.bounds.get();
        let k = self.view.k(self.session.zoom);
        let origin = self.canvas_origin() - area.origin;
        let screen = |x: f32, y: f32| origin + point(gpui::px(x * k), gpui::px(y * k));
        // Centres an element of unknown width on a point.
        let centred = |at: Point<Pixels>| {
            div()
                .absolute()
                .left(at.x - px(300.))
                .top(at.y)
                .w(px(600.))
                .flex()
                .justify_center()
        };
        if self.meta.monitor_rects.len() > 1
            && self.session.base.dimensions() == self.session.original_size
        {
            let offset = self.session.offset();
            for (index, &[x, y, w, h]) in self.meta.monitor_rects.iter().enumerate() {
                let at = screen(
                    x as f32 + offset.x + w as f32 / 2.,
                    (y + h) as f32 + offset.y,
                );
                elements.push(
                    centred(point(at.x, at.y - px(22.)))
                        .child(
                            div()
                                .px_2()
                                .py(px(1.))
                                .rounded_full()
                                .bg(rgba(0x00000099))
                                .border_1()
                                .border_color(rgba(0xffffff1a))
                                .text_size(px(9.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(0xffffffb3))
                                .child(monitor_name(&self.meta.monitor_names, index)),
                        )
                        .into_any_element(),
                );
            }
        }
        let drawing = self.session.crop.drawing();
        let Some(rect @ [x, y, w, h]) = drawing.or(self.session.crop.rect) else {
            return elements;
        };
        // Move labels inside the selection if the bars would cover them.
        let covered = |left: Pixels, top: Pixels, width: Pixels, height: Pixels| {
            let bounds = Bounds::new(area.origin + point(left, top), size(width, height));
            top + height > area.size.height - px(4.)
                || ["footer", "zoom"]
                    .iter()
                    .any(|bar| self.anchor_bounds(bar).intersects(&bounds))
        };
        let clear = area.size.height - px(68.);
        let below = screen(x + w / 2., y + h);
        let right = screen(x + w, y + h);
        let height = px(32.);
        // Below the selection, else above, else inside.
        let buttons = (drawing.is_none() && rect != self.session.whole_canvas()).then(|| {
            let under = right.y + px(8.);
            let above = screen(x, y).y - height - px(8.);
            if !covered(right.x - px(240.), under, px(240.), height) {
                (under, false)
            } else if above >= px(128.) {
                (above, false)
            } else {
                (right.y.min(clear) - height - px(8.), true)
            }
        });
        let mut label_top = below.y + px(12.);
        if covered(below.x - px(60.), label_top, px(120.), px(24.)) {
            label_top = (below.y - px(30.)).min(clear - px(26.));
        }
        if let Some((top, true)) = buttons {
            label_top = label_top.min(top - px(30.));
        }
        elements.push(
            centred(point(below.x, label_top))
                .child(
                    div()
                        .debug_selector(|| "crop-size".to_owned())
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(rgba(0x000000b8))
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xffffff))
                        .child(format!("{} × {}", w.round(), h.round())),
                )
                .into_any_element(),
        );
        let Some((top, _)) = buttons else {
            return elements;
        };
        let button = |id: &'static str, glyph: &'static str, label: SharedString, primary: bool| {
            let color = if primary { 0x0f0f0f } else { 0xe3e3e3 };
            div()
                .id(id)
                .occlude()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(6.))
                .px_3()
                .h(px(32.))
                .rounded_full()
                .shadow_lg()
                .bg(rgb(if primary { accent().bright } else { 0x20202a }))
                .hover(move |s| s.bg(rgb(if primary { accent().soft } else { 0x2d2d2d })))
                .text_sm()
                .when(primary, |el| el.font_weight(FontWeight::SEMIBOLD))
                .text_color(rgb(color))
                .child(icon(glyph, color, 14.))
                .child(label)
        };
        let width = px(260.);
        let row = div().absolute().top(top).w(width).flex().gap(px(6.));
        let row = if right.x - origin.x < width {
            row.left(origin.x.max(gpui::px(0.)))
        } else {
            row.left(right.x - width).justify_end()
        };
        elements.push(
            row.child(
                div()
                    .debug_selector(|| "crop-buttons".to_owned())
                    .flex()
                    .gap(px(6.))
                    .child(
                        button("crop-apply", "Check", t("editor.crop.apply"), true).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.session.apply_crop();
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button("crop-cancel", "X", t("editor.crop.cancel"), false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.session.cancel_crop();
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .into_any_element(),
        );
        elements
    }

    pub(crate) fn crop_options(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::editor::widgets::{chip, divider, heading};
        let mut items = Vec::new();
        if self.has_monitor_presets() {
            items.push(heading(t("editor.monitors")).into_any_element());
            for (index, &[x, y, w, h]) in self.meta.monitor_rects.iter().enumerate() {
                let rect = [x as f32, y as f32, w as f32, h as f32];
                // Left click crops; right click selects.
                items.push(
                    chip(("monitor", index), false)
                        .child(monitor_name(&self.meta.monitor_names, index))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.set_crop(rect);
                            this.session.apply_crop();
                            cx.notify();
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _, _, cx| {
                                this.session.set_crop(rect);
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                );
            }
            if self.has_window_presets() {
                items.push(divider().into_any_element());
            }
        }
        if self.has_window_presets() {
            let open = self.session.crop.picking_window;
            let text = if open { 0xe3e3e3 } else { 0xc8c8c8 };
            items.push(
                div()
                    .id("crop-by-window")
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .h(px(28.))
                    .rounded_full()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(if open { 0x666666 } else { 0x2d2d2d }))
                    .bg(rgb(if open { 0x222222 } else { 0x161616 }))
                    .hover(|style| style.border_color(rgb(0x666666)))
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(text))
                    .child(icon("Crop", text, 12.))
                    .child(t("editor.cropByWindow"))
                    .child(icon("ChevronDown", 0x999999, 10.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.crop.picking_window = !this.session.crop.picking_window;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        items
    }

    /// Window picker overlay.
    pub(crate) fn window_picker(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let k = self.view.k(self.session.zoom);
        let origin = self.canvas_origin();
        let rects: Vec<[i32; 4]> = self
            .meta
            .windows
            .iter()
            .map(|w| {
                [
                    (f32::from(origin.x) + w.x as f32 * k).round() as i32,
                    (f32::from(origin.y) + w.y as f32 * k).round() as i32,
                    (w.w as f32 * k).round() as i32,
                    (w.h as f32 * k).round() as i32,
                ]
            })
            .collect();
        let holes = rects.clone();
        div()
            .id("window-crop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                this.session.crop.picking_window = false;
                cx.notify();
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let whole = [
                            f32::from(bounds.left()) as i32,
                            f32::from(bounds.top()) as i32,
                            f32::from(bounds.size.width) as i32,
                            f32::from(bounds.size.height) as i32,
                        ];
                        for [x, y, w, h] in shot::uncovered(whole, &holes) {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(gpui::px(x as f32), gpui::px(y as f32)),
                                    size(gpui::px(w as f32), gpui::px(h as f32)),
                                ),
                                rgba(0x000000b3),
                            ));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            // Reversed, so topmost windows end up on top.
            .children(self.meta.windows.iter().zip(rects).enumerate().rev().map(
                |(index, (target, [x, y, w, h]))| {
                    let rect = [
                        target.x as f32,
                        target.y as f32,
                        target.w as f32,
                        target.h as f32,
                    ];
                    let group = SharedString::from(format!("window-{index}"));
                    div()
                        .id(("window", index))
                        .group(group.clone())
                        .occlude()
                        .absolute()
                        .left(gpui::px(x as f32))
                        .top(gpui::px(y as f32))
                        .w(gpui::px(w as f32))
                        .h(gpui::px(h as f32))
                        .cursor_pointer()
                        .border_2()
                        .border_color(rgba(0xffffff00))
                        .hover(|style| style.border_color(rgba(0xffffffb3)))
                        .child(
                            div()
                                .absolute()
                                .bottom(px(10.))
                                .left(px(10.))
                                .max_w(relative(0.85))
                                .invisible()
                                .group_hover(group, |style| style.visible())
                                .flex()
                                .items_center()
                                .gap_2()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded_lg()
                                .bg(rgba(0x000000bf))
                                .child(match &target.icon {
                                    Some(icon) => img(icon.clone())
                                        .size(px(20.))
                                        .flex_shrink_0()
                                        .into_any_element(),
                                    None => div()
                                        .size(px(20.))
                                        .flex_shrink_0()
                                        .rounded_sm()
                                        .bg(rgb(0x3d3d3d))
                                        .into_any_element(),
                                })
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .line_clamp(1)
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(0xffffff))
                                        .child(target.label.clone()),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.session.set_crop(rect);
                            this.session.apply_crop();
                            cx.notify();
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _, _, cx| {
                                this.session.set_crop(rect);
                                cx.notify();
                            }),
                        )
                },
            ))
            .child(
                div()
                    .absolute()
                    .top(px(80.))
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px_4()
                            .py(px(6.))
                            .rounded_full()
                            .bg(rgba(0x00000099))
                            .text_xs()
                            .text_color(rgb(0xc8c8c8))
                            .child(t("editor.cropByWindowHint")),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{move_handle, pt, RgbaImage, Session};
    use crate::editor::prefs::Prefs;

    #[test]
    fn dragging_a_handle_past_the_opposite_edge_flips_the_selection() {
        let base = [10., 20., 100., 50.];
        assert_eq!(move_handle(base, 7, pt(60., 40.)), [10., 20., 50., 20.]);
        assert_eq!(move_handle(base, 3, pt(150., 0.)), [110., 20., 40., 50.]);
        assert_eq!(move_handle(base, 1, pt(0., 5.)), [10., 5., 100., 65.]);
    }

    #[test]
    fn applying_a_crop_keeps_the_background_and_can_be_undone() {
        let image = RgbaImage::new(100, 80);
        let mut session = Session::new(image, Prefs::default(), true, Vec::new());
        session.set_crop([0., 0., 50.5, 40.]);
        session.apply_crop();
        assert_eq!(session.base.dimensions(), (51, 40));
        assert!(!session.prefs.bg.enabled);
        assert!(!session.is_uncropped());
        session.undo();
        assert_eq!(session.base.dimensions(), (100, 80));
    }

    #[test]
    fn a_click_selects_everything_and_the_fresh_rectangle_is_redrawn() {
        let mut session = Session::new(RgbaImage::new(100, 80), Prefs::default(), false, vec![]);
        session.crop_press(pt(10., 10.));
        session.crop_move(pt(40., 30.), pt(40., 30.));
        session.crop_release();
        assert_eq!(session.crop.rect, Some([10., 10., 30., 20.]));
        // Inside a drawn rectangle the drag moves it.
        session.crop_press(pt(20., 20.));
        session.crop_move(pt(25., 20.), pt(25., 20.));
        session.crop_release();
        assert_eq!(session.crop.rect, Some([15., 10., 30., 20.]));
        session.crop_press(pt(90., 70.));
        session.crop_release();
        assert_eq!(session.crop.rect, Some([0., 0., 100., 80.]));
    }
}
