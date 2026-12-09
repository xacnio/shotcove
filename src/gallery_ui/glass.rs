//! Translucent glass styling. GPUI cannot blur behind panels, so floating surfaces are nearly
//! opaque.

use super::{icon, shortcut_icon, tooltip};
use crate::ui::{accent, tint};
use crate::{ui::px, Gallery};
use gpui::{prelude::*, *};

pub(crate) fn backdrop() -> Rgba {
    if crate::ui::glass() {
        rgba(0x121218a8)
    } else {
        rgb(0x121218)
    }
}

pub(crate) const SHEET: u32 = 0x20202af7;
pub(crate) const EDGE: u32 = 0xffffff1f;

pub(crate) fn panel() -> Div {
    div()
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgba(0xffffff17), 0.),
            linear_color_stop(rgba(0xffffff0a), 1.),
        ))
        .border_1()
        .border_color(rgba(0xffffff1c))
        .shadow_lg()
}

pub(super) fn pill() -> Div {
    panel()
        .h(px(40.))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
}

pub(crate) fn floating() -> Div {
    div()
        .occlude()
        .flex()
        .items_center()
        .gap(px(6.))
        .p(px(6.))
        .rounded_full()
        .border_1()
        .border_color(rgba(0xffffff26))
        .bg(rgba(0x20202aee))
        .shadow_xl()
}

pub(crate) fn amber() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(accent().top), 0.),
        linear_color_stop(rgb(accent().base), 1.),
    )
}

pub(super) fn amber_wash() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(tint(accent().top, 0x4d), 0.),
        linear_color_stop(tint(accent().base, 0x29), 1.),
    )
}

/// Height reserved for the capture bar.
pub(super) const DOCK_SPACE: f32 = 72.;

impl Gallery {
    pub(super) fn dock(&self, cx: &mut Context<Self>) -> Option<Div> {
        let settings = crate::current_config();
        if settings.shortcuts.is_empty() || !self.items.selected.is_empty() {
            return None;
        }
        // Icons only when there are many.
        let named = settings.shortcuts.len() <= 4;
        let buttons = settings
            .shortcuts
            .into_iter()
            .enumerate()
            .map(|(index, slot)| {
                let hint = crate::desktop::slot_label(&slot, &settings.language);
                let main = index == 0;
                let color = if main { accent().ink } else { 0xdcdce0 };
                div()
                    .id(("capture", index))
                    .h(px(40.))
                    .min_w(px(40.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .when(named, |button| button.px_4())
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(color))
                    .map(|button| {
                        if main {
                            button.bg(amber()).hover(|style| style.opacity(0.9))
                        } else {
                            button.hover(|style| style.bg(rgba(0xffffff1a)))
                        }
                    })
                    .tooltip(tooltip(hint))
                    .child(icon(shortcut_icon(&slot), color, 15.))
                    .when(named, |button| {
                        button.child(crate::desktop::short_label(&slot, &settings.language))
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.run_slot(&slot, window, cx)),
                    )
            });
        Some(
            div()
                .absolute()
                .bottom(px(16.))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    floating()
                        .id("capture-dock")
                        .debug_selector(|| "capture-dock".to_owned())
                        .children(buttons),
                ),
        )
    }
}
