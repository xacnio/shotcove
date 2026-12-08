//! Toolbar, tool options and bottom bar.

use super::{
    model::*,
    text,
    widgets::{chip, divider, heading, icon_button, tooltip, uppercase, SliderKind},
    Editor, Menu,
};
use crate::ui::{accent, tint};
use crate::{
    gallery_ui::{glass, icon},
    i18n::t,
    pipeline,
    ui::px,
};
use gpui::{prelude::*, *};

const TOOLS: [(Tool, &str, &str); 8] = [
    (Tool::Select, "select", "Select"),
    (Tool::Arrow, "arrow", "Arrow"),
    (Tool::Text, "text", "Text"),
    (Tool::Shape, "shape", "Shape"),
    (Tool::Marker, "marker", "Pen"),
    (Tool::Blur, "blur", "Blur"),
    (Tool::Crop, "crop", "Crop"),
    (Tool::Background, "bg", "Background"),
];

pub const DRAW_COLORS: [u32; 16] = [
    0xef4444, 0xf97316, 0xf59e0b, 0xeab308, 0x84cc16, 0x22c55e, 0x10b981, 0x06b6d4, 0x3b82f6,
    0x6366f1, 0x8b5cf6, 0xec4899, 0xffffff, 0xcbd5e1, 0x57534e, 0x1c1917,
];

const SHAPES: [(Shape, &str, &str); 8] = [
    (Shape::Rect, "rect", "▭"),
    (Shape::Ellipse, "ellipse", "○"),
    (Shape::Triangle, "triangle", "△"),
    (Shape::Diamond, "diamond", "◇"),
    (Shape::Pentagon, "pentagon", "⬠"),
    (Shape::Hexagon, "hexagon", "⬡"),
    (Shape::Star, "star", "☆"),
    (Shape::Line, "line", "╱"),
];

fn label_width(text: &str, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let mut font = font("Manrope");
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text.to_owned().into(), px(size), &[run], None)
            .width,
    )
}

impl Editor {
    /// Option groups: (arrow, text, shape, blur, background).
    fn groups(&self) -> (bool, bool, bool, bool, bool) {
        let tool = self.session.tool;
        let selected = self.session.selection().map(|op| &op.kind);
        (
            tool == Tool::Arrow || matches!(selected, Some(Kind::Arrow { .. })),
            tool == Tool::Text || matches!(selected, Some(Kind::Text(_))),
            tool == Tool::Shape || matches!(selected, Some(Kind::Shape { .. })),
            tool == Tool::Blur || matches!(selected, Some(Kind::Blur { .. })),
            tool == Tool::Background,
        )
    }

    pub(crate) fn header(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let template = self.template.is_some();
        let tools = TOOLS
            .into_iter()
            .filter(move |(tool, _, _)| {
                !template || matches!(tool, Tool::Select | Tool::Background)
            })
            .map(|(tool, key, glyph)| {
                icon_button(key, glyph, 36., 18., self.session.tool == tool, true)
                    .tooltip(tooltip(t(&format!("editor.tools.{key}"))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_tool(tool);
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();
        glass::floating()
            .id("editor-header")
            .gap(px(2.))
            .children(tools)
            .child(
                div()
                    .mx(px(6.))
                    .h(px(22.))
                    .w_px()
                    .flex_shrink_0()
                    .bg(rgba(0xffffff24)),
            )
            .child(
                icon_button("undo", "Undo", 38., 16., false, self.session.can_undo())
                    .tooltip(tooltip(t("editor.actions.undo")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.undo();
                        cx.notify();
                    })),
            )
            .child(
                icon_button("redo", "Redo", 38., 16., false, self.session.can_redo())
                    .tooltip(tooltip(t("editor.actions.redo")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.redo();
                        cx.notify();
                    })),
            )
    }

    pub(crate) fn options(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (arrow, text, shape, blur, background) = self.groups();
        let mut items = self.crop_options(cx);
        if arrow {
            self.arrow_options(&mut items, cx);
        }
        if text {
            self.text_options(&mut items, cx);
        }
        if shape {
            self.shape_options(&mut items, cx);
        }
        if blur {
            self.blur_options(&mut items, cx);
        }
        if background {
            self.background_options(&mut items, cx);
        }
        if self.session.selection().is_some() {
            items.push(self.selection_actions(cx).into_any_element());
        }
        let palette = self.palette(cx);
        if palette.is_none() && items.is_empty() {
            return None;
        }
        if palette.is_some() && !items.is_empty() {
            items.insert(0, divider().into_any_element());
        }
        Some(
            glass::floating()
                .id("editor-options")
                .max_w_full()
                .min_h(px(44.))
                .flex_wrap()
                .justify_center()
                .gap(px(8.))
                .px_3()
                .rounded(px(22.))
                .children(palette)
                .children(items),
        )
    }

    fn palette(&self, cx: &mut Context<Self>) -> Option<Div> {
        let tool = self.session.tool;
        if matches!(tool, Tool::Crop | Tool::Background) {
            return None;
        }
        let (arrow, text, shape, _, _) = self.groups();
        let sizes = tool != Tool::Text && !text && !arrow && !shape;
        let selected = self.session.selection().map(|op| op.color);
        let current = self.session.prefs.color.0;
        let swatches = DRAW_COLORS.into_iter().enumerate().map(|(index, color)| {
            let active = selected.unwrap_or(current) == color;
            div()
                .id(("color", index))
                .size(px(18.))
                .flex_shrink_0()
                .rounded_full()
                .bg(rgb(color))
                .border_2()
                .border_color(if active {
                    rgb(0xffffff)
                } else {
                    rgba(0xffffff26)
                })
                .when(!active, |el| el.opacity(0.85).hover(|s| s.opacity(1.)))
                .cursor_pointer()
                .tooltip(tooltip(hex_text(color)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.session.set_color(color);
                    cx.notify();
                }))
        });
        let swatches = swatches.collect::<Vec<_>>();
        let dots = [3., 5., 7., 10., 13., 17.]
            .into_iter()
            .zip(["extraThin", "thin", "medium", "thick", "extraThick", "huge"])
            .enumerate()
            .map(|(index, (dot, key))| {
                let active = self.session.prefs.size_idx == index;
                div()
                    .id(("size", index))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .map(|el| {
                        if active {
                            el.bg(glass::amber())
                        } else {
                            el.hover(|s| s.bg(rgba(0xffffff1a)))
                        }
                    })
                    .child(div().size(px(dot)).rounded_full().bg(rgb(if active {
                        0x221500
                    } else {
                        0xc8c8d0
                    })))
                    .tooltip(tooltip(t(&format!("editor.sizes.{key}"))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_size_idx(index);
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex().items_center().gap(px(4.)).children(swatches))
                .when(sizes, |el| {
                    el.child(divider())
                        .child(div().flex().items_center().gap(px(2.)).children(dots))
                }),
        )
    }

    fn stroke_slider(&self, items: &mut Vec<AnyElement>, max: f32, cx: &mut Context<Self>) {
        let size = self
            .session
            .selection()
            .filter(|op| matches!(op.kind, Kind::Arrow { .. } | Kind::Shape { .. }))
            .map_or(self.session.prefs.stroke_size, |op| op.size);
        items.push(heading(t("editor.ctx.thickness")).into_any_element());
        items.push(
            self.slider(SliderKind::Stroke(max), size, 80., cx)
                .into_any_element(),
        );
        items.push(
            div()
                .w(px(20.))
                .flex_shrink_0()
                .text_xs()
                .text_color(rgb(0x999999))
                .child(format!("{}", size.round()))
                .into_any_element(),
        );
    }

    fn arrow_options(&self, items: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let current = match self.session.selection().map(|op| &op.kind) {
            Some(Kind::Arrow { style, .. }) => *style,
            _ => self.session.prefs.arrow_kind,
        };
        items.push(heading(t("editor.ctx.arrowStyle")).into_any_element());
        for (style, key) in [
            (ArrowKind::Classic, "classic"),
            (ArrowKind::Open, "open"),
            (ArrowKind::Dots, "dots"),
        ] {
            items.push(
                chip(key, current == style)
                    .child(t(&format!("editor.arrowKinds.{key}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_arrow_kind(style);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        items.push(divider().into_any_element());
        self.stroke_slider(items, 15., cx);
    }

    fn shape_options(&self, items: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let current = match self.session.selection().map(|op| &op.kind) {
            Some(Kind::Shape { shape, .. }) => *shape,
            _ => self.session.prefs.shape_kind,
        };
        items.push(heading(t("editor.ctx.shape")).into_any_element());
        for (shape, key, glyph) in SHAPES {
            items.push(
                chip(key, current == shape)
                    .font_family("Segoe UI Symbol")
                    .child(glyph)
                    .tooltip(tooltip(t(&format!("editor.shapes.{key}"))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_shape_kind(shape);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        items.push(divider().into_any_element());
        self.stroke_slider(items, 20., cx);
    }

    fn blur_options(&self, items: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        items.push(heading(t("editor.ctx.mode")).into_any_element());
        for (kind, key) in [(BlurKind::Rect, "rect"), (BlurKind::Brush, "brush")] {
            items.push(
                chip(key, self.session.prefs.blur_kind == kind)
                    .child(t(&format!("editor.blurs.{key}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_blur_kind(kind);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
    }

    fn text_options(&self, items: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let prefs = &self.session.prefs;
        let selected = self.session.selection().and_then(|op| op.text());
        let font = selected.map_or(&prefs.font_kind, |t| &t.font).clone();
        let bold = selected.map_or(prefs.font_bold, |t| t.bold);
        let italic = selected.map_or(prefs.font_italic, |t| t.italic);
        let underline = selected.map_or(prefs.font_underline, |t| t.underline);
        let size = selected.map_or(prefs.text_font_size, |t| t.font_size);
        let bg = selected.map_or(prefs.text_bg, |t| t.bg);
        let h_align = selected.map_or(prefs.text_h_align, |t| t.h_align);
        let v_align = selected.map_or(prefs.text_v_align, |t| t.v_align);

        items.push(heading(t("editor.ctx.font")).into_any_element());
        let label: SharedString = text::SYSTEM_FONTS
            .iter()
            .find(|(id, _)| *id == font)
            .map(|(_, label)| SharedString::from(*label))
            .or_else(|| {
                self.custom_fonts
                    .iter()
                    .find(|f| f.id == font)
                    .map(|f| f.label.clone().into())
            })
            .unwrap_or_else(|| "Font".into());
        let open = matches!(self.menu, Some(Menu::Fonts));
        items.push(
            div()
                .id("font-button")
                .relative()
                .flex_shrink_0()
                .h(px(28.))
                .max_w(px(140.))
                .px_2()
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .border_1()
                .border_color(if open {
                    tint(accent().bright, 0x66)
                } else {
                    rgba(0xffffff1a)
                })
                .bg(if open {
                    tint(accent().bright, 0x1a)
                } else {
                    rgba(0xffffff12)
                })
                .cursor_pointer()
                .text_xs()
                .text_color(rgb(if open { accent().soft } else { 0xe3e3e3 }))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .line_clamp(1)
                        .font_family(SharedString::from(text::family_name(&font).to_owned()))
                        .child(label),
                )
                .child(icon("ChevronDown", 0x666666, 10.))
                .child(self.anchor("fonts"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_fonts(window, cx);
                }))
                .into_any_element(),
        );
        for (id, letter, on, key) in [
            ("bold", "B", bold, "editor.ctx.bold"),
            ("italic", "I", italic, "editor.ctx.italic"),
            ("underline", "U", underline, "editor.ctx.underline"),
        ] {
            items.push(
                chip(id, on)
                    .w(px(28.))
                    .min_w(px(28.))
                    .px_0()
                    .text_sm()
                    .map(|el| match id {
                        "bold" => el.font_weight(FontWeight::BOLD),
                        "italic" => el.italic(),
                        _ => el.underline(),
                    })
                    .child(letter)
                    .tooltip(tooltip(t(key)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match id {
                            "bold" => this.session.set_font_bold(!on),
                            "italic" => this.session.set_font_italic(!on),
                            _ => this.session.set_font_underline(!on),
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        items.push(divider().into_any_element());
        items.push(heading(t("editor.ctx.size")).into_any_element());
        for (index, value) in FONT_SIZES.into_iter().enumerate() {
            items.push(
                chip(("font-size", index), size == value)
                    .child(format!("{value}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_text_font_size(value);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        items.push(divider().into_any_element());
        items.push(heading(t("editor.ctx.box")).into_any_element());
        for (value, key, id) in [
            (TextBg::None, "none", "box-none"),
            (TextBg::White, "white", "box-white"),
            (TextBg::Black, "black", "box-black"),
        ] {
            items.push(
                chip(id, bg == value)
                    .child(t(&format!("editor.textBgs.{key}")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_text_bg(value);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let align = |id: &'static str, glyph: &'static str, active: bool, hint: &'static str| {
            div()
                .id(id)
                .size(px(24.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .map(|el| {
                    if active {
                        el.bg(glass::amber())
                    } else {
                        el.hover(|s| s.bg(rgba(0xffffff1a)))
                    }
                })
                .child(icon(glyph, if active { 0x0f0f0f } else { 0x999999 }, 13.))
                .tooltip(tooltip(hint))
        };
        items.push(divider().into_any_element());
        let horizontal = [
            (HAlign::Left, "left", "AlignLeft", "h-left"),
            (HAlign::Center, "center", "AlignCenter", "h-center"),
            (HAlign::Right, "right", "AlignRight", "h-right"),
        ]
        .map(|(value, hint, glyph, id)| {
            align(id, glyph, h_align == value, hint).on_click(cx.listener(move |this, _, _, cx| {
                this.session.set_text_h_align(value);
                cx.notify();
            }))
        });
        let vertical = [
            (VAlign::Top, "top", "AlignTop", "v-top"),
            (VAlign::Center, "center", "AlignMiddleV", "v-center"),
            (VAlign::Bottom, "bottom", "AlignBottom", "v-bottom"),
        ]
        .map(|(value, hint, glyph, id)| {
            align(id, glyph, v_align == value, hint).on_click(cx.listener(move |this, _, _, cx| {
                this.session.set_text_v_align(value);
                cx.notify();
            }))
        });
        items.push(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex().gap(px(2.)).children(horizontal))
                .child(divider())
                .child(div().flex().gap(px(2.)).children(vertical))
                .into_any_element(),
        );
    }

    fn background_options(&self, items: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let bg = self.session.prefs.bg;
        items.push(
            chip("bg-enabled", bg.enabled)
                .child(t(if bg.enabled {
                    "editor.bgEnabled"
                } else {
                    "editor.bgDisabled"
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session.update_bg(|bg| {
                        bg.enabled = !bg.enabled;
                        if bg.enabled {
                            bg.border_radius = 12;
                        }
                    });
                    cx.notify();
                }))
                .into_any_element(),
        );
        if bg.enabled {
            items.push(divider().into_any_element());
            items.push(heading(t("editor.ctx.type")).into_any_element());
            for (kind, key) in [
                (BgKind::Gradient, "gradient"),
                (BgKind::Solid, "solid"),
                (BgKind::Transparent, "transparent"),
            ] {
                items.push(
                    chip(key, bg.kind == kind)
                        .child(t(&format!("editor.ctx.{key}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update_bg(|bg| bg.kind = kind);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if bg.kind != BgKind::Transparent {
                items.push(divider().into_any_element());
            }
            if bg.kind == BgKind::Gradient {
                items.push(self.gradient_button(cx).into_any_element());
            }
            if bg.kind == BgKind::Solid {
                items.push(
                    self.color_circle(super::popups::ColorTarget::Solid, bg.color1.0, cx)
                        .into_any_element(),
                );
            }
            items.push(divider().into_any_element());
            items.push(heading(t("editor.ctx.spacing")).into_any_element());
            let locked = self.pad_locked;
            items.push(
                div()
                    .id("pad-lock")
                    .size(px(24.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .child(icon(
                        if locked { "Lock" } else { "Unlock" },
                        if locked { accent().bright } else { 0x666666 },
                        13.,
                    ))
                    .tooltip(tooltip(t(if locked {
                        "editor.ctx.unlock"
                    } else {
                        "editor.ctx.locked"
                    })))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pad_locked = !this.pad_locked;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            let [top, right, bottom, left] = bg.padding();
            items.push(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(10.))
                    .text_color(rgb(0x999999))
                    .child(format!("{top}↑ {right}→ {bottom}↓ {left}←"))
                    .into_any_element(),
            );
            items.push(divider().into_any_element());
            let shadow = bg.shadow_enabled;
            items.push(
                div()
                    .id("shadow")
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(13.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .map(|el| {
                                if shadow {
                                    el.bg(rgb(accent().base))
                                        .child(icon("Check", 0x0f0f0f, 11.))
                                } else {
                                    el.border_1().border_color(rgb(0x666666))
                                }
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0xc8c8c8))
                            .child(t("editor.ctx.shadow")),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session
                            .update_bg(|bg| bg.shadow_enabled = !bg.shadow_enabled);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        items.push(divider().into_any_element());
        items.push(heading(t("editor.ctx.corner")).into_any_element());
        items.push(
            self.slider(SliderKind::Radius, bg.border_radius as f32, 64., cx)
                .into_any_element(),
        );
        items.push(
            div()
                .w(px(20.))
                .flex_shrink_0()
                .text_xs()
                .text_color(rgb(0x999999))
                .child(format!("{}", bg.border_radius))
                .into_any_element(),
        );
    }

    fn selection_actions(&self, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, color: u32, hover: u32| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_full()
                .cursor_pointer()
                .text_xs()
                .whitespace_nowrap()
                .text_color(rgb(color))
                .hover(move |s| s.bg(rgba(hover)))
        };
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .child(divider())
            .child(
                button("front", 0x999999, 0x2d2d2dff)
                    .child(t("editor.bringForward"))
                    .tooltip(tooltip(t("editor.actions.bringForward")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.bring_to_front();
                        cx.notify();
                    })),
            )
            .child(
                button("back", 0x999999, 0x2d2d2dff)
                    .child(t("editor.sendBack"))
                    .tooltip(tooltip(t("editor.actions.sendBack")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.send_to_back();
                        cx.notify();
                    })),
            )
            .child(divider())
            .child(
                button("delete", 0xf87171, 0xef444433)
                    .font_weight(FontWeight::MEDIUM)
                    .child(icon("X", 0xf87171, 12.))
                    .child(t("editor.deleteLabel"))
                    .tooltip(tooltip(t("editor.actions.delete")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.delete_selected();
                        cx.notify();
                    })),
            )
    }

    pub(crate) fn footer(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let width = f32::from(window.viewport_size().width);
        // Icon-only actions in narrow windows.
        let compact = self.actions_width(window) > width - 80. * crate::ui::scale();
        let (zoom, actions) = self.footer_actions(compact, cx);
        div()
            .absolute()
            .bottom(px(10.))
            .left(px(10.))
            .right(px(10.))
            .flex()
            .items_end()
            .justify_between()
            .gap(px(8.))
            .child(zoom)
            .child(actions)
    }

    /// Footer right side width with labels.
    fn actions_width(&self, window: &Window) -> f32 {
        let scale = crate::ui::scale();
        let button = |key: &str| {
            let weight = FontWeight::MEDIUM;
            (12. * 2. + 15. + 6.) * scale + label_width(&t(key), 14., weight, window)
        };
        // Zoom controls, divider and gaps.
        let mut width = (4. * 32. + 48. + 1. + 5. * 2.) * scale;
        width += (1. + 12. * 2.) * scale;
        if self.template.is_some() {
            return width + button("editor.saveAsTemplate");
        }
        let split = 24. * scale;
        width += button("editor.copy") + split;
        width += button("editor.copyAndSave");
        width += button("editor.save") + split + 2. * 6. * scale;
        if self.drive_connected {
            width += button("editor.drive") + 6. * scale;
        }
        if self.direct_ready {
            width += button("editor.directLink") + 6. * scale;
        }
        if !self.tags.is_empty() {
            width += (1. + 2. * 12. + 20. + 10. + 6.) * scale
                + label_width(&t("gallery.tags.title"), 12., FontWeight::NORMAL, window);
        }
        width
    }

    fn footer_actions(&self, compact: bool, cx: &mut Context<Self>) -> (Div, Div) {
        let zoom_button = |id: &'static str, key: &str| {
            div()
                .id(id)
                .size(px(36.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xffffff1a)))
                .tooltip(tooltip(t(key)))
        };
        let zoom = glass::floating()
            .flex_shrink_0()
            .gap(px(2.))
            .child(self.anchor("zoom"))
            .child(
                zoom_button("fit", "editor.actions.fitScreen")
                    .child(icon("Maximize2", 0xc8c8d0, 14.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fit();
                        cx.notify();
                    })),
            )
            .child(
                zoom_button("actual-size", "editor.actions.actualSize")
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xc8c8d0))
                    .child("1:1")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.actual_size();
                        cx.notify();
                    })),
            )
            .child(divider())
            .child(
                zoom_button("zoom-out", "editor.actions.zoomOut")
                    .child(icon("Minus", 0xc8c8d0, 14.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.zoom_center(1. / 1.15);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("zoom-percent")
                    .w(px(48.))
                    .flex_shrink_0()
                    .py_1()
                    .flex()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(0xffffff1a)))
                    .text_xs()
                    .text_color(rgb(0xc8c8d0))
                    .child(format!("{}%", (self.session.zoom * 100.).round()))
                    .tooltip(tooltip(t("editor.actions.fitScreen")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fit();
                        cx.notify();
                    })),
            )
            .child(
                zoom_button("zoom-in", "editor.actions.zoomIn")
                    .child(icon("Plus", 0xc8c8d0, 14.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.zoom_center(1.15);
                        cx.notify();
                    })),
            );

        let busy = self.busy;
        let action = |id: &'static str, glyph: &'static str, key: &str, style: u8| {
            let color = if style == 0 { 0x221500 } else { 0xececee };
            div()
                .id(id)
                .flex_shrink_0()
                .h(px(36.))
                .px_3()
                .flex()
                .items_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .cursor_pointer()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .when(busy, |el| el.opacity(0.4))
                .map(|el| match style {
                    0 => el
                        .rounded_full()
                        .bg(glass::amber())
                        .hover(|s| s.opacity(0.9)),
                    1 => el.rounded_full().hover(|s| s.bg(rgba(0xffffff1a))),
                    _ => el
                        .rounded_l(px(18.))
                        .bg(rgba(0xffffff12))
                        .hover(|s| s.bg(rgba(0xffffff1f))),
                })
                .child(icon(glyph, color, 15.))
                .when(!compact, |el| el.child(t(key)))
        };
        let split =
            |main: Stateful<Div>, name: &'static str, menu: Menu, cx: &mut Context<Self>| {
                div()
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .gap(px(1.))
                    .child(main)
                    .child(
                        div()
                            .id(SharedString::from(format!("{name}-formats")))
                            .h(px(36.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded_r(px(18.))
                            .bg(rgba(0xffffff12))
                            .cursor_pointer()
                            .when(busy, |el| el.opacity(0.4))
                            .hover(|s| s.bg(rgba(0xffffff1f)))
                            .child(icon("ChevronDown", 0x999999, 13.))
                            .tooltip(tooltip(t("editor.formatSelect")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_menu(menu);
                                cx.notify();
                            })),
                    )
                    .child(self.anchor(name))
            };

        let mut actions = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(if compact { 4. } else { 6. }));
        if self.template.is_some() {
            actions = actions.child(
                action("save-template", "Download", "editor.saveAsTemplate", 0)
                    .on_click(cx.listener(|this, _, window, cx| this.save_template(window, cx))),
            );
        } else {
            let copy = action("copy", "Copy", "editor.copy", 2)
                .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
            let save = action("save", "Download", "editor.save", 2).on_click(cx.listener(
                |this, _, window, cx| this.finish(pipeline::Target::Folder, None, window, cx),
            ));
            actions = actions
                .child(split(copy, "copy", Menu::Copy, cx))
                .child(
                    action("copy-save", "CopySave", "editor.copyAndSave", 1)
                        .tooltip(tooltip(t("editor.copyAndSave")))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.copy_and_save(window, cx)),
                        ),
                )
                .child(split(save, "save", Menu::Save, cx))
                .when(self.drive_connected, |el| {
                    el.child(
                        action("drive", "DriveCopy", "editor.drive", 0)
                            .tooltip(tooltip(t("editor.driveTitle")))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.finish(pipeline::Target::DriveLink, None, window, cx)
                            })),
                    )
                })
                .when(self.direct_ready, |el| {
                    el.child(
                        action("direct-link", "ExternalLink", "editor.directLink", 1)
                            .tooltip(tooltip(t("editor.directLinkTitle")))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.finish(pipeline::Target::DirectLink, None, window, cx)
                            })),
                    )
                });
        }

        let tags = (self.template.is_none() && !self.tags.is_empty()).then(|| {
            let open = matches!(self.menu, Some(Menu::Tags));
            let chosen: Vec<u32> = self
                .meta
                .capture
                .tags
                .iter()
                .filter_map(|id| self.tags.iter().find(|tag| &tag.id == id))
                .filter_map(|tag| parse_hex(&tag.color))
                .collect();
            div()
                .id("tags")
                .relative()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .px_3()
                .h(px(36.))
                .rounded_full()
                .cursor_pointer()
                .text_size(px(12.))
                .map(|el| {
                    if open {
                        el.bg(rgba(0xffffff26)).text_color(rgb(0xffffff))
                    } else {
                        el.text_color(rgb(0xc8c8d0))
                            .hover(|s| s.bg(rgba(0xffffff1a)))
                    }
                })
                .child(if chosen.is_empty() {
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(0x3d3d3d))
                } else {
                    div().flex().gap(px(2.)).children(
                        chosen
                            .into_iter()
                            .map(|color| div().size(px(10.)).rounded_full().bg(rgb(color))),
                    )
                })
                .when(!compact, |el| el.child(t("gallery.tags.title")))
                .child(self.anchor("tags"))
                .tooltip(tooltip(t("editor.tags")))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_menu(Menu::Tags);
                    cx.notify();
                }))
        });

        let actions = glass::floating()
            .flex_shrink_0()
            .child(self.anchor("footer"))
            .child(actions)
            .when_some(tags, |el, tags| el.child(divider()).child(tags));
        (zoom, actions)
    }
}

pub fn caption(text: SharedString) -> Div {
    div()
        .text_size(px(10.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(0x666666))
        .child(uppercase(&text))
}
