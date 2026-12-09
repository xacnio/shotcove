//! Shared controls of settings, wizard and dialogs.

use crate::ui::{accent, tint};
use crate::{
    gallery_ui::{glass, icon},
    ui::px,
};
use gpui::{prelude::*, *};
use gpui_component::{
    input::{Input, InputEvent, InputState},
    tooltip::Tooltip,
    Sizable as _,
};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{Arc, OnceLock},
};

pub const STONE_950: u32 = 0x121218;
pub const STONE_900: u32 = 0x1c1c25;
pub const STONE_800: u32 = 0x2a2a35;
pub const STONE_700: u32 = 0x3a3a47;
pub const STONE_600: u32 = 0x4c4c5a;
pub const STONE_500: u32 = 0x80808e;
pub const STONE_400: u32 = 0xa0a0ad;
pub const STONE_300: u32 = 0xc8c8d2;
pub const STONE_200: u32 = 0xe4e4ec;
pub const STONE_100: u32 = 0xf4f4f8;
pub const AMBER_400: u32 = 0xffb900;
pub const EMERALD_300: u32 = 0x5ee9b5;
pub const EMERALD_400: u32 = 0x00d492;
pub const RED_400: u32 = 0xff6467;
pub const SKY_300: u32 = 0x74d4ff;
pub const SKY_400: u32 = 0x00bcff;
pub const SKY_500: u32 = 0x00a6f4;
pub const BLUE_400: u32 = 0x51a2ff;

/// `0xRRGGBB` with opacity in percent.
pub fn alpha(color: u32, percent: u32) -> Rgba {
    rgba((color << 8) | (percent * 255 / 100))
}

pub fn text(size: f32, line: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(line))
        .text_color(rgb(color))
}

pub fn sm(color: u32) -> Div {
    text(14., 20., color)
}

pub fn xs(color: u32) -> Div {
    text(12., 16., color)
}

pub fn one_line(element: Div) -> Div {
    element
        .w_full()
        .overflow_hidden()
        .text_ellipsis()
        .line_clamp(1)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Default,
    Primary,
    Danger,
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Tone,
    enabled: bool,
) -> Stateful<Div> {
    let base = capsule(id).px(px(16.));
    let base = match tone {
        Tone::Default => base
            .text_color(rgb(STONE_100))
            .bg(rgba(0xffffff12))
            .border_color(rgba(0xffffff1f)),
        Tone::Primary => base
            .text_color(rgb(accent().ink))
            .bg(glass::amber())
            .border_color(tint(accent().soft, 0x80)),
        Tone::Danger => base
            .text_color(rgb(RED_400))
            .bg(alpha(RED_400, 14))
            .border_color(alpha(RED_400, 30)),
    };
    base.map(|button| {
        if enabled {
            button.cursor_pointer().hover(move |style| match tone {
                Tone::Default => style.bg(rgba(0xffffff22)),
                Tone::Primary => style.opacity(0.9),
                Tone::Danger => style.bg(alpha(RED_400, 24)),
            })
        } else {
            button.opacity(0.45)
        }
    })
    .child(label.into())
}

fn capsule(id: impl Into<ElementId>) -> Stateful<Div> {
    text(13., 18., STONE_100)
        .id(id)
        .flex_shrink_0()
        .h(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded_full()
        .border_1()
        .font_weight(FontWeight::BOLD)
}

pub fn outline_button(id: impl Into<ElementId>) -> Stateful<Div> {
    capsule(id)
        .px(px(14.))
        .border_color(rgba(0xffffff1f))
        .bg(rgba(0xffffff0f))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(0xffffff1f)))
}

pub fn add_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    text(13., 18., STONE_300)
        .id(id)
        .h(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded(px(14.))
        .border_1()
        .border_dashed()
        .border_color(rgba(0xffffff33))
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .hover(|style| style.bg(rgba(0xffffff0d)).text_color(rgb(STONE_100)))
        .child(icon("Plus", STONE_300, 13.))
        .child(label.into())
}

pub fn track() -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .rounded_full()
        .bg(rgba(0x00000055))
}

pub fn segment(id: impl Into<ElementId>, chosen: bool) -> Stateful<Div> {
    text(12.5, 18., STONE_400)
        .id(id)
        .px(px(14.))
        .py(px(4.))
        .rounded_full()
        .font_weight(FontWeight::BOLD)
        .cursor_pointer()
        .map(|choice| {
            if chosen {
                choice.bg(glass::amber()).text_color(rgb(accent().ink))
            } else {
                choice.hover(|style| style.text_color(rgb(STONE_100)))
            }
        })
}

pub fn link(id: impl Into<ElementId>, color: u32, hover: u32) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .text_color(rgb(color))
        .hover(move |style| style.text_color(rgb(hover)))
}

pub fn toggle(id: impl Into<ElementId>, checked: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .w(px(44.))
        .h(px(24.))
        .p(px(2.))
        .rounded_full()
        .flex()
        .items_center()
        .cursor_pointer()
        .map(|switch| {
            if checked {
                switch.justify_end().bg(glass::amber())
            } else {
                switch.bg(rgba(0xffffff24))
            }
        })
        .child(
            div()
                .size(px(20.))
                .rounded_full()
                .bg(rgb(0xffffff))
                .shadow_sm(),
        )
}

pub fn radio(checked: bool) -> Div {
    div()
        .flex_shrink_0()
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(rgb(if checked { accent().base } else { STONE_600 }))
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |radio| {
            radio.child(div().size(px(8.)).rounded_full().bg(rgb(accent().base)))
        })
}

pub fn row(label: impl Into<SharedString>, hint: Option<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .py_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(sm(STONE_200).child(label.into()))
                .when_some(hint, |column, hint| {
                    column.child(xs(STONE_500).mt(px(2.)).child(hint))
                }),
        )
}

pub fn controls() -> Div {
    div().flex_shrink_0().flex().items_center().gap_2()
}

pub fn card(
    title: Option<SharedString>,
    right: Option<AnyElement>,
    entries: Vec<AnyElement>,
) -> Div {
    // Flex columns all the way down: a flex box in a block parent is only as wide as its content.
    glass::panel()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .rounded(px(18.))
        .when_some(title, |card, title| {
            card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .pt_3()
                    .child(xs(STONE_400).font_weight(FontWeight::BOLD).child(title))
                    .children(right),
            )
        })
        .child(
            div()
                .px_4()
                .flex()
                .flex_col()
                .children(entries.into_iter().enumerate().map(|(index, entry)| {
                    div()
                        .flex()
                        .flex_col()
                        .when(index > 0, |line| {
                            line.border_t_1().border_color(rgba(0xffffff14))
                        })
                        .child(entry)
                })),
        )
}

pub fn icon_toggle(
    id: impl Into<ElementId>,
    glyph: &str,
    size: f32,
    active: bool,
    hint: Option<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .map(|button| {
            if active {
                button.bg(tint(accent().base, 0x3d))
            } else {
                button.hover(|style| style.bg(rgba(0xffffff17)))
            }
        })
        .when_some(hint, |button, hint| {
            button.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
        })
        .child(icon(
            glyph,
            if active { accent().bright } else { STONE_400 },
            size,
        ))
}

// Text fields

struct Field {
    state: Entity<InputState>,
    placeholder: SharedString,
    _changes: Subscription,
}

/// Text fields created on demand, cached by key.
#[derive(Default)]
pub struct Inputs(HashMap<String, Field>);

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Line,
    Password,
    Lines,
}

impl Inputs {
    /// `changed` receives typed text.
    pub fn get<V: 'static>(
        &mut self,
        key: impl Into<String>,
        value: &str,
        placeholder: impl Into<SharedString>,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<V>,
        changed: impl Fn(&mut V, String, &mut Context<V>) + 'static,
    ) -> Entity<InputState> {
        let placeholder = placeholder.into();
        let field = self.0.entry(key.into()).or_insert_with(|| {
            let state = cx.new(|cx| {
                let state = InputState::new(window, cx);
                match kind {
                    Kind::Line => state,
                    Kind::Password => state.masked(true),
                    Kind::Lines => state.multi_line(true).rows(2),
                }
                .default_value(value.to_owned())
                .placeholder(placeholder.clone())
            });
            let mut last = value.to_owned();
            let changes = cx.subscribe(&state, move |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = state.read(cx).value().to_string();
                    if value != last {
                        last = value.clone();
                        changed(this, value, cx);
                    }
                }
            });
            Field {
                state,
                placeholder: placeholder.clone(),
                _changes: changes,
            }
        });
        if field.placeholder != placeholder {
            field.placeholder = placeholder.clone();
            field.state.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx)
            });
        }
        field.state.clone()
    }

    pub fn value(&self, key: &str, cx: &App) -> String {
        self.0
            .get(key)
            .map(|field| field.state.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Syncs external changes unless focused.
    pub fn show(&self, key: &str, value: &str, window: &mut Window, cx: &mut App) {
        let Some(field) = self.0.get(key) else {
            return;
        };
        let state = field.state.read(cx);
        if state.value().as_ref() != value && !state.focus_handle(cx).is_focused(window) {
            let value = value.to_owned();
            field
                .state
                .update(cx, |state, cx| state.set_value(value, window, cx));
        }
    }

    pub fn forget(&mut self, key: &str) {
        self.0.remove(key);
    }
}

pub fn lines_field(state: &Entity<InputState>) -> Div {
    frame()
        .rounded(px(14.))
        .p(px(4.))
        .child(Input::new(state).appearance(false).small().h(px(52.)))
}

pub fn field(state: &Entity<InputState>) -> Div {
    frame()
        .h(px(34.))
        .px(px(4.))
        .flex()
        .flex_col()
        .justify_center()
        .rounded_full()
        .child(Input::new(state).appearance(false).small())
}

fn frame() -> Div {
    div()
        .border_1()
        .border_color(rgba(0xffffff1c))
        .bg(rgba(0x00000040))
        .text_color(rgb(STONE_100))
}

// Popups and dialogs

/// Any outside press or scroll closes the menu.
fn backdrop(window: &Window, close: Rc<dyn Fn(&mut Window, &mut App)>) -> Deferred {
    let viewport = window.viewport_size();
    let on_press = close.clone();
    deferred(
        anchored()
            .position(point(gpui::px(0.), gpui::px(0.)))
            .child(
                div()
                    .w(viewport.width)
                    .h(viewport.height)
                    .occlude()
                    .on_any_mouse_down(move |_, window, cx| {
                        cx.stop_propagation();
                        on_press(window, cx)
                    })
                    .on_scroll_wheel(move |_, window, cx| close(window, cx)),
            ),
    )
    .with_priority(1)
}

/// Anchored below its `relative()` parent, flipping if needed.
pub fn popup(
    window: &Window,
    right: bool,
    content: impl IntoElement,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let corner = if right {
        Corner::TopRight
    } else {
        Corner::TopLeft
    };
    div()
        .absolute()
        .top_full()
        .map(|anchor| {
            if right {
                anchor.right_0()
            } else {
                anchor.left_0()
            }
        })
        .size_0()
        .child(backdrop(window, Rc::new(close)))
        .child(
            deferred(
                anchored()
                    .anchor(corner)
                    .snap_to_window_with_margin(px(8.))
                    .child(div().occlude().pt(px(6.)).child(content)),
            )
            .with_priority(2),
        )
}

pub fn select<V: 'static>(
    id: impl Into<SharedString>,
    options: &[SharedString],
    selected: usize,
    open: bool,
    window: &Window,
    cx: &mut Context<V>,
    set_open: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
    picked: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
) -> Div {
    let id: SharedString = id.into();
    let set_open = Rc::new(set_open);
    let picked = Rc::new(picked);
    let view = cx.weak_entity();
    let toggle_open = set_open.clone();
    let close = set_open.clone();
    let menu = open.then(|| {
        let entries = options.iter().enumerate().map(|(index, label)| {
            let picked = picked.clone();
            let set_open = set_open.clone();
            let chosen = index == selected;
            text(13., 20., if chosen { accent().bright } else { STONE_100 })
                .id((id.clone(), index))
                .px(px(10.))
                .py(px(5.))
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .rounded(px(9.))
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|style| style.bg(rgba(0xffffff14)))
                .child(label.clone())
                .when(chosen, |entry| {
                    entry.child(icon("Check", accent().bright, 12.))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    set_open(this, false, cx);
                    picked(this, index, window, cx);
                    cx.notify();
                }))
        });
        popup(
            window,
            false,
            div()
                .min_w(px(112.))
                .p(px(4.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .rounded(px(14.))
                .border_1()
                .border_color(rgba(glass::EDGE))
                .bg(rgb(0x20202a))
                .shadow_lg()
                .children(entries.collect::<Vec<_>>()),
            move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    close(this, false, cx);
                    cx.notify();
                });
            },
        )
    });
    div()
        .relative()
        .child(
            text(13., 18., STONE_100)
                .id(id)
                .h(px(34.))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .rounded_full()
                .border_1()
                .border_color(if open {
                    rgb(accent().base)
                } else {
                    rgba(0xffffff1f)
                })
                .bg(rgba(0xffffff0f))
                .px(px(14.))
                .font_weight(FontWeight::BOLD)
                .cursor_pointer()
                .hover(|style| style.bg(rgba(0xffffff1a)))
                .child(one_line(
                    div().child(options.get(selected).cloned().unwrap_or_default()),
                ))
                .child(icon("ChevronDown", STONE_400, 12.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    toggle_open(this, !open, cx);
                    cx.notify();
                })),
        )
        .children(menu)
}

/// `close` makes outside presses dismiss.
pub fn dialog(
    id: &'static str,
    darkness: u32,
    card: impl IntoElement,
    close: Option<Box<dyn Fn(&mut Window, &mut App)>>,
) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(alpha(0x000000, darkness))
        .when_some(close, |layer, close| {
            layer.on_mouse_down(MouseButton::Left, move |_, window, cx| close(window, cx))
        })
        .child(card)
}

pub fn dialog_card(width: f32) -> Div {
    div()
        .w_full()
        .max_w(px(width))
        .max_h(relative(0.85))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(20.))
        .border_1()
        .border_color(rgba(0xffffff1f))
        .bg(rgb(STONE_900))
        .shadow_2xl()
        .occlude()
}

// Window chrome

pub fn logo(size: f32) -> Img {
    static LOGO: OnceLock<Arc<RenderImage>> = OnceLock::new();
    let logo = LOGO.get_or_init(|| {
        let mut pixels = image::load_from_memory(include_bytes!("../../assets/logo.png"))
            .expect("decode bundled logo")
            .resize(160, 160, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        // GPUI textures are BGRA.
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
    });
    img(logo.clone()).size(px(size)).flex_shrink_0()
}

pub fn avatar(photo: Option<Arc<Image>>, name: &str, size: f32) -> Div {
    let avatar = div()
        .flex_shrink_0()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center();
    match photo {
        Some(photo) => avatar.overflow_hidden().child(
            img(photo)
                .size(px(size))
                .rounded_full()
                .object_fit(ObjectFit::Cover),
        ),
        None => avatar
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgb(0x8e51ff), 0.),
                linear_color_stop(rgb(0x155dfc), 1.),
            ))
            .text_size(px(14.))
            .font_weight(FontWeight::BOLD)
            .text_color(white())
            .child(
                name.chars()
                    .next()
                    .unwrap_or('G')
                    .to_uppercase()
                    .to_string(),
            ),
    }
}
