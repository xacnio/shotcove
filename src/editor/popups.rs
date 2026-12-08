//! Popups, menus and toast of the editor.

use super::{
    chrome::caption,
    model::{Background, *},
    prefs::{Preset, BG_PRESETS},
    session::Session,
    text,
    widgets::{tooltip, uppercase, SliderKind},
    Editor, Menu,
};
use crate::ui::{accent, tint};
use crate::{config::ImageFormat, gallery_ui::icon, i18n::t, ui::px};
use gpui::{prelude::*, *};
use gpui_component::input::Input;
use std::sync::Arc;

pub const GOOGLE_FONTS: &[&str] = &[
    "Inter",
    "Roboto",
    "Open Sans",
    "Lato",
    "Montserrat",
    "Poppins",
    "Nunito",
    "Raleway",
    "Oswald",
    "Ubuntu",
    "Barlow",
    "DM Sans",
    "Outfit",
    "Manrope",
    "Karla",
    "Quicksand",
    "Cabin",
    "Fira Sans",
    "Exo 2",
    "Kanit",
    "Titillium Web",
    "Oxygen",
    "Dosis",
    "Mulish",
    "Rubik",
    "Cairo",
    "Comfortaa",
    "Nunito Sans",
    "Jost",
    "Urbanist",
    "Plus Jakarta Sans",
    "Sora",
    "Lexend",
    "Figtree",
    "Albert Sans",
    "Space Grotesk",
    "Encode Sans",
    "Josefin Sans",
    "Varela Round",
    "Catamaran",
    "Signika",
    "Yanone Kaffeesatz",
    "Hind",
    "Noto Sans",
    "Merriweather",
    "Playfair Display",
    "Lora",
    "Libre Baskerville",
    "PT Serif",
    "Arvo",
    "Bitter",
    "Crimson Text",
    "Spectral",
    "Alegreya",
    "Cormorant Garamond",
    "Cinzel",
    "Zilla Slab",
    "Domine",
    "Noto Serif",
    "IM Fell English",
    "Inconsolata",
    "Source Code Pro",
    "Fira Code",
    "JetBrains Mono",
    "Space Mono",
    "Share Tech Mono",
    "Courier Prime",
    "Anton",
    "Bebas Neue",
    "Righteous",
    "Fredoka One",
    "Boogaloo",
    "Lilita One",
    "Russo One",
    "Orbitron",
    "Press Start 2P",
    "Abril Fatface",
    "Patua One",
    "Francois One",
    "Black Han Sans",
    "Dancing Script",
    "Pacifico",
    "Lobster",
    "Shadows Into Light",
    "Indie Flower",
    "Sacramento",
    "Great Vibes",
    "Caveat",
    "Satisfy",
    "Kaushan Script",
    "Courgette",
    "Permanent Marker",
    "Amatic SC",
    "Cookie",
    "Tangerine",
    "Pinyon Script",
    "Alex Brush",
    "Italianno",
    "Clicker Script",
];

pub fn google_font_id(name: &str) -> String {
    if name.contains(' ') {
        format!("'{name}', sans-serif")
    } else {
        format!("{name}, sans-serif")
    }
}

const HEADER_HEIGHT: f32 = 22.;
const ROW_HEIGHT: f32 = 54.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FontRow {
    Header(&'static str),
    System(usize),
    Added(usize),
    Google(usize),
}

/// Grouped font search results.
pub fn font_rows(search: &str, added: &[super::prefs::CustomFont]) -> Vec<FontRow> {
    let query = search.to_lowercase();
    let matches = |label: &str| query.is_empty() || label.to_lowercase().contains(&query);
    let mut rows = Vec::new();
    let mut section = |title: &'static str, found: Vec<FontRow>| {
        if !found.is_empty() {
            rows.push(FontRow::Header(title));
            rows.extend(found);
        }
    };
    section(
        "System",
        text::SYSTEM_FONTS
            .iter()
            .enumerate()
            .filter(|(_, (_, label))| matches(label))
            .map(|(i, _)| FontRow::System(i))
            .collect(),
    );
    section(
        "Added",
        added
            .iter()
            .enumerate()
            .filter(|(_, font)| matches(&font.label))
            .map(|(i, _)| FontRow::Added(i))
            .collect(),
    );
    section(
        "Google Fonts",
        GOOGLE_FONTS
            .iter()
            .enumerate()
            .filter(|(_, name)| {
                let id = google_font_id(name);
                matches(name) && !added.iter().any(|font| font.id == id)
            })
            .map(|(i, _)| FontRow::Google(i))
            .collect(),
    );
    rows
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorTarget {
    Solid,
    Start,
    Middle,
    End,
}

impl ColorTarget {
    pub fn anchor(self) -> &'static str {
        match self {
            ColorTarget::Solid => "color-solid",
            ColorTarget::Start => "color-start",
            ColorTarget::Middle => "color-middle",
            ColorTarget::End => "color-end",
        }
    }

    fn title(self) -> &'static str {
        match self {
            ColorTarget::Solid => "editor.gradient.bgColor",
            ColorTarget::Start => "editor.gradient.startColor",
            ColorTarget::Middle => "editor.gradient.midColor",
            ColorTarget::End => "editor.gradient.endColor",
        }
    }

    fn of(self, bg: &Background) -> u32 {
        match self {
            ColorTarget::Solid | ColorTarget::Start => bg.color1.0,
            ColorTarget::Middle => bg.color3.unwrap_or(bg.color1).0,
            ColorTarget::End => bg.color2.0,
        }
    }

    fn set(self, bg: &mut Background, color: u32) {
        match self {
            ColorTarget::Solid | ColorTarget::Start => bg.color1 = Hex(color),
            ColorTarget::Middle => bg.color3 = Some(Hex(color)),
            ColorTarget::End => bg.color2 = Hex(color),
        }
    }
}

/// Colour picker.
pub struct Picker {
    pub target: ColorTarget,
    hue: f32,
    saturation: f32,
    value: f32,
}

const PICKER_WIDTH: f32 = 224.;

pub fn to_hsv(color: u32) -> (f32, f32, f32) {
    let [_, r, g, b] = color.to_be_bytes().map(|v| v as f32 / 255.);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let hue = if delta == 0. {
        0.
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.)
    } else if max == g {
        (b - r) / delta + 2.
    } else {
        (r - g) / delta + 4.
    };
    (hue / 6., if max == 0. { 0. } else { delta / max }, max)
}

pub fn from_hsv(hue: f32, saturation: f32, value: f32) -> u32 {
    let channel = |n: f32| {
        let k = (n + hue * 6.).rem_euclid(6.);
        let v = value - value * saturation * k.min(4. - k).clamp(0., 1.);
        (v * 255.).round() as u32
    };
    channel(5.) << 16 | channel(3.) << 8 | channel(1.)
}

/// Rendered as an image: GPUI gradients have only two stops.
pub fn gradient_pixels(preset: &Preset, width: u32, height: u32) -> image::RgbaImage {
    let radians = preset.angle.to_radians();
    let (dx, dy) = (radians.sin(), -radians.cos());
    let (w, h) = (width as f32, height as f32);
    let length = (w * dx).abs() + (h * dy).abs();
    let stops: Vec<[f32; 3]> = [Some(preset.color1), preset.color3, Some(preset.color2)]
        .into_iter()
        .flatten()
        .map(|color| {
            let [_, r, g, b] = color.0.to_be_bytes();
            [r as f32, g as f32, b as f32]
        })
        .collect();
    image::RgbaImage::from_fn(width, height, |x, y| {
        let along = (x as f32 + 0.5 - w / 2.) * dx + (y as f32 + 0.5 - h / 2.) * dy;
        let t = (along / length + 0.5).clamp(0., 1.) * (stops.len() - 1) as f32;
        let index = (t as usize).min(stops.len() - 2);
        let mix = t - index as f32;
        let (a, b) = (stops[index], stops[index + 1]);
        let channel = |i: usize| (a[i] + (b[i] - a[i]) * mix).round() as u8;
        image::Rgba([channel(0), channel(1), channel(2), 255])
    })
}

pub type SwatchKey = (u32, u32, Option<u32>, u32, u32, u32);

fn surface(id: &'static str, background: u32) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .occlude()
        .rounded(crate::ui::px(16.))
        .border_1()
        .border_color(rgba(crate::gallery_ui::glass::EDGE))
        .bg(rgb(background))
        .shadow_2xl()
}

impl Editor {
    fn swatch(&self, preset: &Preset, width: u32, height: u32) -> Arc<RenderImage> {
        let key = (
            preset.color1.0,
            preset.color2.0,
            preset.color3.map(|c| c.0),
            preset.angle as u32,
            width,
            height,
        );
        self.swatches
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| super::preview(&gradient_pixels(preset, width, height)))
            .clone()
    }

    fn current_gradient(&self) -> Preset {
        let bg = &self.session.prefs.bg;
        Preset {
            color1: bg.color1,
            color2: bg.color2,
            color3: bg.color3,
            angle: bg.angle,
        }
    }

    pub(crate) fn gradient_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = matches!(self.menu, Some(Menu::Gradient));
        div()
            .id("gradient-swatch")
            .relative()
            .flex_shrink_0()
            .w(px(40.))
            .h(px(24.))
            .rounded_md()
            .border_2()
            .border_color(if open {
                rgba(0xffffffb3)
            } else {
                rgba(0x2d2d2d99)
            })
            .cursor_pointer()
            .child(
                img(self.swatch(&self.current_gradient(), 80, 48))
                    .size_full()
                    .rounded(px(4.)),
            )
            .child(self.anchor("gradient"))
            .tooltip(tooltip(t("editor.gradient.title")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_menu(Menu::Gradient);
                cx.notify();
            }))
    }

    pub(crate) fn color_circle(
        &self,
        target: ColorTarget,
        color: u32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(target.anchor())
            .relative()
            .flex_shrink_0()
            .size(px(24.))
            .rounded_full()
            .border_2()
            .border_color(rgb(0x2d2d2d))
            .hover(|s| s.border_color(rgb(0x999999)))
            .bg(rgb(color))
            .cursor_pointer()
            .child(self.anchor(target.anchor()))
            .tooltip(tooltip(t(target.title())))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toggle_picker(target, window, cx);
            }))
    }

    pub(crate) fn toggle_picker(
        &mut self,
        target: ColorTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.take().is_some_and(|p| p.target == target) {
            cx.notify();
            return;
        }
        let color = target.of(&self.session.prefs.bg);
        let (hue, saturation, value) = to_hsv(color);
        self.picker = Some(Picker {
            target,
            hue,
            saturation,
            value,
        });
        self.hex_input
            .update(cx, |input, cx| input.set_value(hex_text(color), window, cx));
        cx.notify();
    }

    fn apply_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.picker else { return };
        let target = picker.target;
        let color = from_hsv(picker.hue, picker.saturation, picker.value);
        self.session.update_bg(|bg| target.set(bg, color));
        self.hex_input
            .update(cx, |input, cx| input.set_value(hex_text(color), window, cx));
    }

    pub(crate) fn hex_typed(&mut self, cx: &mut Context<Self>) {
        let value = self.hex_input.read(cx).value();
        let (Some(picker), Some(color)) = (self.picker.as_mut(), parse_hex(value.trim())) else {
            return;
        };
        let target = picker.target;
        // Echoes of our own writes would lose the hue of greys.
        if target.of(&self.session.prefs.bg) == color {
            return;
        }
        (picker.hue, picker.saturation, picker.value) = to_hsv(color);
        self.session.update_bg(|bg| target.set(bg, color));
        cx.notify();
    }

    pub(crate) fn pick_saturation(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = self.anchor_bounds("picker-sv");
        let Some(picker) = &mut self.picker else {
            return;
        };
        if area.size.width <= gpui::px(0.) {
            return;
        }
        picker.saturation =
            (f32::from(position.x - area.left()) / f32::from(area.size.width)).clamp(0., 1.);
        picker.value =
            1. - (f32::from(position.y - area.top()) / f32::from(area.size.height)).clamp(0., 1.);
        self.apply_picker(window, cx);
    }

    pub(crate) fn pick_hue(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = self.anchor_bounds("picker-hue");
        let Some(picker) = &mut self.picker else {
            return;
        };
        if area.size.width <= gpui::px(0.) {
            return;
        }
        picker.hue =
            (f32::from(position.x - area.left()) / f32::from(area.size.width)).clamp(0., 0.9999);
        self.apply_picker(window, cx);
    }

    fn color_picker(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let picker = self.picker.as_ref()?;
        let anchor = self.anchor_bounds(picker.target.anchor());
        let left = anchor
            .left()
            .min(window.viewport_size().width - px(PICKER_WIDTH + 8.));
        let pure = rgb(from_hsv(picker.hue, 1., 1.));
        let ring = |x: DefiniteLength, y: DefiniteLength| {
            div()
                .absolute()
                .left(x)
                .top(y)
                .ml(px(-6.))
                .mt(px(-6.))
                .size(px(12.))
                .rounded_full()
                .border_2()
                .border_color(rgb(0xffffff))
        };
        let square = div()
            .id("picker-sv")
            .relative()
            .h(px(130.))
            .w_full()
            .cursor(CursorStyle::Crosshair)
            .bg(linear_gradient(
                90.,
                linear_color_stop(rgb(0xffffff), 0.),
                linear_color_stop(pure, 1.),
            ))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x00000000), 0.),
                        linear_color_stop(rgba(0x000000ff), 1.),
                    )),
            )
            .child(ring(
                relative(picker.saturation),
                relative(1. - picker.value),
            ))
            .child(self.anchor("picker-sv"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.drag = Some(super::canvas::UiDrag::Saturation);
                    this.pick_saturation(event.position, window, cx);
                    cx.notify();
                }),
            );
        let hues = div()
            .id("picker-hue")
            .relative()
            .h(px(12.))
            .w_full()
            .flex()
            .cursor_pointer()
            .children((0..6).map(|i| {
                let stop = |at: u32| rgb(from_hsv(at as f32 / 6., 1., 1.));
                div().flex_1().h_full().bg(linear_gradient(
                    90.,
                    linear_color_stop(stop(i), 0.),
                    linear_color_stop(stop(i + 1), 1.),
                ))
            }))
            .child(ring(relative(picker.hue), relative(0.5)))
            .child(self.anchor("picker-hue"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.drag = Some(super::canvas::UiDrag::Hue);
                    this.pick_hue(event.position, window, cx);
                    cx.notify();
                }),
            );
        Some(
            surface("color-picker", 0x20202a)
                .top(anchor.bottom() + px(8.))
                .left(left)
                .w(px(PICKER_WIDTH))
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.anchor("picker"))
                .child(square)
                .child(hues)
                .child(Input::new(&self.hex_input)),
        )
    }

    fn gradient_popup(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let anchor = self.anchor_bounds("gradient");
        let bg = self.session.prefs.bg;
        let current = self.current_gradient();
        let custom = self.grad_presets.len();
        let swatches = self
            .grad_presets
            .iter()
            .chain(BG_PRESETS.iter())
            .enumerate()
            .map(|(index, preset)| {
                let preset = *preset;
                let is_custom = index < custom;
                let active = current.same_colors(&preset);
                let group = SharedString::from(format!("preset-{index}"));
                let button = div()
                    .id(("preset", index))
                    .size(px(28.))
                    .rounded_lg()
                    .border_2()
                    .cursor_pointer()
                    .border_color(if active {
                        rgb(0xffffff)
                    } else if is_custom {
                        tint(accent().bright, 0x80)
                    } else {
                        rgba(0x00000000)
                    })
                    .when(!active && !is_custom, |el| {
                        el.opacity(0.75).hover(|s| s.opacity(1.))
                    })
                    .child(
                        img(self.swatch(&preset, 48, 48))
                            .size_full()
                            .rounded(px(6.)),
                    )
                    .when(is_custom, |el| {
                        el.tooltip(tooltip(t("editor.gradient.customPreset")))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.update_bg(|bg| {
                            bg.color1 = preset.color1;
                            bg.color2 = preset.color2;
                            bg.color3 = preset.color3;
                            if is_custom {
                                bg.angle = preset.angle;
                            }
                        });
                        cx.notify();
                    }));
                div()
                    .group(group.clone())
                    .relative()
                    .child(button)
                    .when(is_custom, |el| {
                        el.child(
                            div()
                                .id(("preset-remove", index))
                                .absolute()
                                .top(px(-4.))
                                .right(px(-4.))
                                .size(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(rgb(0xef4444))
                                .cursor_pointer()
                                .invisible()
                                .group_hover(group, |s| s.visible())
                                .child(icon("X", 0xffffff, 9.))
                                .tooltip(tooltip(t("editor.gradient.remove")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_preset(index);
                                    cx.notify();
                                })),
                        )
                    })
            })
            .collect::<Vec<_>>();
        let add = div()
            .id("preset-add")
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_lg()
            .border_2()
            .border_dashed()
            .border_color(rgb(0x2d2d2d))
            .cursor_pointer()
            .text_sm()
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(0x666666))
            .hover(|s| {
                s.border_color(rgb(accent().bright))
                    .text_color(rgb(accent().bright))
            })
            .child("+")
            .tooltip(tooltip(t("editor.gradient.saveAsPreset")))
            .on_click(cx.listener(|this, _, _, cx| {
                this.add_preset();
                cx.notify();
            }));
        let middle = bg.color3;
        surface("gradient-popup", 0x20202a)
            .top(anchor.bottom() + px(8.))
            .left(anchor.left())
            .w(px(288.))
            .p_3()
            .child(self.anchor("menu"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .mb_3()
                    .children(swatches)
                    .child(add),
            )
            .child(div().border_t_1().border_color(rgb(0x222222)).mb_3())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.color_circle(ColorTarget::Start, bg.color1.0, cx))
                    .when_some(middle, |el, color| {
                        el.child(self.color_circle(ColorTarget::Middle, color.0, cx))
                    })
                    .child(self.color_circle(ColorTarget::End, bg.color2.0, cx))
                    .child(
                        div()
                            .id("mid-color")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0x3d3d3d))
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x666666))
                            .hover(|s| s.border_color(rgb(0x999999)).text_color(rgb(0xc8c8c8)))
                            .child(if middle.is_some() { "−" } else { "+" })
                            .tooltip(tooltip(t(if middle.is_some() {
                                "editor.gradient.removeMid"
                            } else {
                                "editor.gradient.addMid"
                            })))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.picker = None;
                                this.session.update_bg(|bg| {
                                    bg.color3 = match bg.color3 {
                                        Some(_) => None,
                                        None => Some(bg.color1),
                                    }
                                });
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(self.slider(SliderKind::Angle, bg.angle, 80., cx))
                    .child(
                        div()
                            .w(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .text_xs()
                            .text_color(rgb(0x999999))
                            .child(format!("{}°", bg.angle.round())),
                    ),
            )
    }

    pub(crate) fn toggle_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_menu(Menu::Fonts);
        if matches!(self.menu, Some(Menu::Fonts)) {
            self.font_search.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
            self.refresh_fonts();
        }
        cx.notify();
    }

    pub(crate) fn refresh_fonts(&mut self) {
        let added = &self.custom_fonts;
        let rows = font_rows(&self.search, added);
        self.font_list.reset(rows.len());
        self.font_rows = rows;
    }

    fn font_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(&row) = self.font_rows.get(index) else {
            return div().into_any_element();
        };
        let (label, id, lazy, added): (SharedString, String, bool, bool) = match row {
            FontRow::Header(title) => {
                return div()
                    .h(px(HEADER_HEIGHT))
                    .w_full()
                    .flex()
                    .items_center()
                    .px_3()
                    .text_size(px(9.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0x666666))
                    .child(uppercase(title))
                    .into_any_element();
            }
            FontRow::System(i) => {
                let (id, label) = text::SYSTEM_FONTS[i];
                (label.into(), id.into(), false, false)
            }
            FontRow::Added(i) => {
                let font = &self.custom_fonts[i];
                (font.label.clone().into(), font.id.clone(), false, true)
            }
            FontRow::Google(i) => {
                let name = GOOGLE_FONTS[i];
                (name.into(), google_font_id(name), true, false)
            }
        };
        if lazy {
            self.preview_font(&label, cx);
        }
        let selected = self
            .session
            .selection()
            .and_then(|op| op.text())
            .map_or(&self.session.prefs.font_kind, |t| &t.font)
            == &id;
        let group = SharedString::from(format!("font-{index}"));
        let family = SharedString::from(text::family_name(&id).to_owned());
        let name = label.clone();
        let remove = id.clone();
        div()
            .id(("font-row", index))
            .group(group.clone())
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .cursor_pointer()
            .when(selected, |el| el.bg(tint(accent().bright, 0x1a)))
            .hover(|s| s.bg(rgba(0x222222b3)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .mb(px(2.))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .text_size(px(10.))
                                    .text_color(rgb(0x666666))
                                    .child(label.clone()),
                            )
                            .when(lazy, |el| el.child(icon("Download", 0x3d3d3d, 9.))),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .text_ellipsis()
                            .line_clamp(1)
                            .text_size(px(14.))
                            .line_height(relative(1.4))
                            .font_family(family)
                            .text_color(rgb(0xe3e3e3))
                            .child("Shotcove"),
                    ),
            )
            .when(selected, |el| el.child(icon("Check", accent().bright, 11.)))
            .when(added, |el| {
                el.child(
                    div()
                        .id(("font-remove", index))
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .hover(|s| s.bg(rgba(0xef444433)))
                        .child(icon("X", 0x999999, 10.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_font(&remove);
                            cx.notify();
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.menu = None;
                window.focus(&this.focus);
                if lazy {
                    this.add_google_font(name.clone(), cx);
                } else {
                    this.session.set_font_kind(id.clone());
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn font_popup(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let anchor = self.anchor_bounds("fonts");
        let left = anchor.left().min(window.viewport_size().width - px(292.));
        let height: f32 = self
            .font_rows
            .iter()
            .map(|row| match row {
                FontRow::Header(_) => HEADER_HEIGHT,
                _ => ROW_HEIGHT,
            })
            .sum();
        let editor = cx.entity();
        surface("font-popup", 0x20202a)
            .top(anchor.bottom() + px(6.))
            .left(left)
            .w(px(284.))
            .flex()
            .flex_col()
            .child(self.anchor("menu"))
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(rgba(0x222222cc))
                    .child(Input::new(&self.font_search)),
            )
            .child(if self.font_rows.is_empty() {
                div()
                    .py(px(20.))
                    .flex()
                    .justify_center()
                    .text_xs()
                    .text_color(rgb(0x666666))
                    .child("No fonts found")
                    .into_any_element()
            } else {
                div()
                    .h(px(height.min(360.)))
                    .child(
                        list(self.font_list.clone(), move |index, _, cx| {
                            editor.update(cx, |this, cx| this.font_row(index, cx))
                        })
                        .size_full(),
                    )
                    .into_any_element()
            })
    }

    fn format_menu(&self, copy: bool, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let anchor = self.anchor_bounds(if copy { "copy" } else { "save" });
        let view = window.viewport_size();
        surface("format-menu", 0x20202a)
            .bottom(view.height - anchor.top() + px(8.))
            .right(view.width - anchor.right())
            .p_1()
            .flex()
            .items_center()
            .gap_1()
            .child(self.anchor("menu"))
            .children(
                [
                    ("png", ImageFormat::Png),
                    ("jpg", ImageFormat::Jpg),
                    ("webp", ImageFormat::Webp),
                    ("avif", ImageFormat::Avif),
                    ("bmp", ImageFormat::Bmp),
                ]
                .into_iter()
                .map(|(label, format)| {
                    div()
                        .id(label)
                        .px(px(10.))
                        .py(px(6.))
                        .rounded_lg()
                        .cursor_pointer()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xc8c8c8))
                        .hover(|s| s.bg(rgb(0x222222)).text_color(rgb(0xf5f5f5)))
                        .child(label.to_ascii_uppercase())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.menu = None;
                            if copy {
                                this.copy_as(format.clone(), cx);
                            } else {
                                this.finish(
                                    crate::pipeline::Target::Folder,
                                    Some(format.clone()),
                                    window,
                                    cx,
                                );
                            }
                        }))
                }),
            )
    }

    fn tag_menu(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let anchor = self.anchor_bounds("tags");
        let view = window.viewport_size();
        surface("tag-menu", 0x20202a)
            .bottom(view.height - anchor.top() + px(8.))
            .right(view.width - anchor.right())
            .min_w(px(200.))
            .max_w(px(320.))
            .py_2()
            .flex()
            .flex_col()
            .child(self.anchor("menu"))
            .child(caption(t("gallery.tags.assignTags")).px_3().pb(px(6.)))
            .children(self.tags.iter().enumerate().map(|(index, tag)| {
                let active = self.meta.capture.tags.contains(&tag.id);
                let color = rgb(parse_hex(&tag.color).unwrap_or(0x999999));
                let id = tag.id.clone();
                div()
                    .id(("tag", index))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px_3()
                    .py(px(6.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(rgb(0xc8c8c8))
                    .hover(|s| s.bg(rgb(0x222222)))
                    .child(
                        div()
                            .size(px(12.))
                            .flex_shrink_0()
                            .rounded_full()
                            .border_2()
                            .border_color(color)
                            .when(active, |el| el.bg(color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .line_clamp(1)
                            .child(tag.name.clone()),
                    )
                    .when(active, |el| el.child(icon("Check", accent().bright, 11.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_tag(&id);
                        cx.notify();
                    }))
            }))
    }

    fn run(
        action: fn(&mut Session),
        cx: &mut Context<Self>,
    ) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
        Box::new(cx.listener(move |this, _, _, cx| {
            action(&mut this.session);
            this.menu = None;
            cx.notify();
        }))
    }

    fn context_menu(&self, at: Point<Pixels>, cx: &mut Context<Self>) -> Stateful<Div> {
        let item = |id: &'static str, key: &str, enabled: bool, danger: bool| {
            div()
                .id(id)
                .w_full()
                .px(px(14.))
                .py_2()
                .text_xs()
                .text_color(rgb(if danger { 0xf87171 } else { 0xc8c8c8 }))
                .when(danger, |el| el.font_weight(FontWeight::MEDIUM))
                .map(|el| {
                    if enabled {
                        el.cursor_pointer().hover(move |s| {
                            if danger {
                                s.bg(rgba(0xef444433))
                            } else {
                                s.bg(rgb(0x222222)).text_color(rgb(0xf5f5f5))
                            }
                        })
                    } else {
                        el.opacity(0.4)
                    }
                })
                .child(t(key))
        };
        let line = || div().my_1().border_t_1().border_color(rgba(0x3d3d3d99));
        let selected = self.session.selection().is_some();
        let (undo, redo) = (self.session.can_undo(), self.session.can_redo());
        surface("context-menu", 0x20202a)
            .left(at.x)
            .top(at.y)
            .min_w(px(160.))
            .py_1()
            .flex()
            .flex_col()
            .child(self.anchor("menu"))
            .when(selected, |el| {
                el.child(
                    item("ctx-front", "editor.context.bringForward", true, false)
                        .on_click(Self::run(Session::bring_to_front, cx)),
                )
                .child(
                    item("ctx-back", "editor.context.sendBack", true, false)
                        .on_click(Self::run(Session::send_to_back, cx)),
                )
                .child(line())
                .child(
                    item("ctx-delete", "editor.context.delete", true, true)
                        .on_click(Self::run(Session::delete_selected, cx)),
                )
                .child(line())
            })
            .child(
                item("ctx-undo", "editor.context.undo", undo, false)
                    .when(undo, |el| el.on_click(Self::run(Session::undo, cx))),
            )
            .child(
                item("ctx-redo", "editor.context.redo", redo, false)
                    .when(redo, |el| el.on_click(Self::run(Session::redo, cx))),
            )
    }

    pub(crate) fn popups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let bg = self.session.prefs.bg;
        let gradient =
            self.session.tool == Tool::Background && bg.enabled && bg.kind == BgKind::Gradient;
        if matches!(self.menu, Some(Menu::Gradient)) && !gradient {
            self.menu = None;
        }
        let solid = self.session.tool == Tool::Background && bg.enabled && bg.kind == BgKind::Solid;
        if self.picker.as_ref().is_some_and(|p| match p.target {
            ColorTarget::Solid => !solid,
            _ => !matches!(self.menu, Some(Menu::Gradient)),
        }) {
            self.picker = None;
        }
        let mut layers = Vec::new();
        match self.menu {
            Some(Menu::Fonts) => layers.push(self.font_popup(window, cx).into_any_element()),
            Some(Menu::Gradient) => layers.push(self.gradient_popup(cx).into_any_element()),
            Some(Menu::Copy) => layers.push(self.format_menu(true, window, cx).into_any_element()),
            Some(Menu::Save) => layers.push(self.format_menu(false, window, cx).into_any_element()),
            Some(Menu::Tags) => layers.push(self.tag_menu(window, cx).into_any_element()),
            Some(Menu::Context(at)) => layers.push(
                crate::ui::appear("context-menu", 180, self.context_menu(at, cx))
                    .into_any_element(),
            ),
            None => {}
        }
        if let Some(picker) = self.color_picker(window, cx) {
            layers.push(picker.into_any_element());
        }
        if let Some((_, message)) = &self.toast {
            let footer = self.anchor_bounds("footer");
            layers.push(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .bottom(window.viewport_size().height - footer.top() + px(16.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px_4()
                            .py_2()
                            .rounded_full()
                            .bg(rgb(0x20202a))
                            .border_1()
                            .border_color(rgba(crate::gallery_ui::glass::EDGE))
                            .shadow_2xl()
                            .text_sm()
                            .text_color(rgb(0xf5f5f5))
                            .child(message.clone()),
                    )
                    .into_any_element(),
            );
        }
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::{
        font_rows, from_hsv, google_font_id, gradient_pixels, to_hsv, FontRow, Hex, Preset,
    };

    #[test]
    fn hsv_round_trips() {
        for color in [
            0x000000, 0xffffff, 0xef4444, 0x22c55e, 0x3b82f6, 0x8b5cf6, 0x57534e,
        ] {
            let (h, s, v) = to_hsv(color);
            assert_eq!(from_hsv(h, s, v), color, "{color:06x}");
        }
        assert_eq!(from_hsv(0., 1., 1.), 0xff0000);
        assert_eq!(from_hsv(1. / 3., 1., 1.), 0x00ff00);
    }

    #[test]
    fn swatches_follow_css_angles_with_a_middle_colour() {
        let preset = Preset {
            color1: Hex(0xff0000),
            color2: Hex(0x0000ff),
            color3: Some(Hex(0x00ff00)),
            angle: 90.,
        };
        let image = gradient_pixels(&preset, 101, 3);
        assert!(image.get_pixel(0, 1).0[0] > 240);
        assert!(image.get_pixel(50, 1).0[1] > 240);
        assert!(image.get_pixel(100, 1).0[2] > 240);
    }

    #[test]
    fn the_font_picker_groups_and_filters() {
        let added = [super::super::prefs::CustomFont {
            id: google_font_id("Open Sans"),
            label: "Open Sans".into(),
        }];
        let rows = font_rows("open", &added);
        assert_eq!(rows, [FontRow::Header("Added"), FontRow::Added(0)]);
        let rows = font_rows("", &[]);
        assert_eq!(rows[0], FontRow::Header("System"));
        assert!(rows.contains(&FontRow::Header("Google Fonts")));
        assert!(font_rows("zzzz", &added).is_empty());
        assert_eq!(google_font_id("Inter"), "Inter, sans-serif");
    }
}
