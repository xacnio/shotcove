//! Small controls of the editor.

use super::{canvas::UiDrag, Editor};
use crate::ui::accent;
use crate::{
    gallery_ui::{glass, icon},
    ui::px,
};
use gpui::{prelude::*, *};
use gpui_component::tooltip::Tooltip;

pub fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text: SharedString = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// Uppercase with Turkish dotted İ.
pub fn uppercase(text: &str) -> String {
    if crate::i18n::language() == "tr" {
        text.replace('i', "İ").to_uppercase()
    } else {
        text.to_uppercase()
    }
}

pub fn heading(text: SharedString) -> Div {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgba(0xffffff66))
        .child(uppercase(&text))
}

pub fn divider() -> Div {
    div().h(px(18.)).w_px().flex_shrink_0().bg(rgba(0xffffff24))
}

pub fn chip(id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .h(px(28.))
        .min_w(px(32.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .rounded_full()
        .cursor_pointer()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .map(|el| {
            if active {
                el.bg(glass::amber()).text_color(rgb(0x221500))
            } else {
                el.bg(rgba(0xffffff12))
                    .text_color(rgb(0xdcdce0))
                    .hover(|s| s.bg(rgba(0xffffff24)).text_color(rgb(0xffffff)))
            }
        })
}

pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    side: f32,
    glyph_size: f32,
    active: bool,
    enabled: bool,
) -> Stateful<Div> {
    let id: ElementId = id.into();
    let group = SharedString::from(format!("icon-{id}"));
    let color = if active { 0x221500 } else { 0xc8c8d0 };
    let hovered = group.clone();
    div()
        .id(id)
        .group(group)
        .size(px(side))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .when(active, |el| el.bg(glass::amber()))
        .when(!enabled, |el| el.opacity(0.25))
        .when(enabled, |el| el.cursor_pointer())
        .when(enabled && !active, |el| {
            el.hover(|s| s.bg(rgba(0xffffff1a)))
        })
        .child(
            icon(glyph, color, glyph_size).when(enabled && !active, |el| {
                el.group_hover(hovered, |s| s.text_color(rgb(0xffffff)))
            }),
        )
}

#[derive(Clone, Copy, PartialEq)]
pub enum SliderKind {
    Stroke(f32),
    Angle,
    Radius,
}

impl SliderKind {
    fn name(self) -> &'static str {
        match self {
            SliderKind::Stroke(_) => "slider-stroke",
            SliderKind::Angle => "slider-angle",
            SliderKind::Radius => "slider-radius",
        }
    }

    fn range(self) -> (f32, f32) {
        match self {
            SliderKind::Stroke(max) => (1., max),
            SliderKind::Angle => (0., 360.),
            SliderKind::Radius => (0., 50.),
        }
    }
}

const THUMB: f32 = 14.;

impl Editor {
    pub(crate) fn anchor(&self, name: &'static str) -> impl IntoElement {
        let anchors = self.anchors.clone();
        canvas(
            move |bounds, _, _| {
                anchors.borrow_mut().insert(name, bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub(crate) fn anchor_bounds(&self, name: &str) -> Bounds<Pixels> {
        self.anchors.borrow().get(name).copied().unwrap_or_default()
    }

    pub(crate) fn slide(&mut self, kind: SliderKind, x: Pixels) {
        let track = self.anchor_bounds(kind.name());
        let usable = f32::from(track.size.width - px(THUMB));
        if usable <= 0. {
            return;
        }
        let (min, max) = kind.range();
        let ratio = (f32::from(x - track.left() - px(THUMB / 2.)) / usable).clamp(0., 1.);
        let value = (min + ratio * (max - min)).round();
        match kind {
            SliderKind::Stroke(_) => self.session.set_stroke_size(value),
            SliderKind::Angle => self.session.update_bg(|bg| bg.angle = value),
            SliderKind::Radius => self.session.update_bg(|bg| bg.border_radius = value as u32),
        }
    }

    pub(crate) fn slider(
        &self,
        kind: SliderKind,
        value: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (min, max) = kind.range();
        let ratio = ((value - min) / (max - min)).clamp(0., 1.);
        let usable = width - THUMB;
        div()
            .id(kind.name())
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .h(px(18.))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(7.))
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(0x3d3d3d)),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(7.))
                    .w(px(usable * ratio + THUMB / 2.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(accent().base)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(usable * ratio))
                    .top(px(2.))
                    .size(px(THUMB))
                    .rounded_full()
                    .bg(rgb(accent().base)),
            )
            .child(self.anchor(kind.name()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.session.begin_gesture();
                    this.drag = Some(UiDrag::Slider(kind));
                    this.slide(kind, event.position.x);
                    cx.notify();
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn headings_are_upper_cased() {
        assert_eq!(super::uppercase("Mode"), "MODE");
    }
}
