//! Virtualized grid and list, date scrubber, drag selection and loading screen.

use super::{icon, item_ui, model::Model, one_line, spinner, text, tooltip, Action, Mode};
use super::{BACKGROUND, BORDER, SURFACE};
use crate::ui::{accent, tint};
use crate::{i18n::t, i18n::tf, library::Item, ui::px, Gallery};
use gpui::{prelude::*, *};
use std::{
    collections::{hash_map::DefaultHasher, BTreeSet, HashMap},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

const PADDING: f32 = 12.;
const GAP: f32 = 14.;
const ROUND: f32 = 18.;
/// Dark controls with edges close to the window colour.
const CONTROL: u32 = 0x15151cf2;
const RING: u32 = 0x353542ff;
const EDGE: u32 = 0x2a2a35ff;
const MARK: u32 = 0xf6f6fa;
const TITLES: f32 = 32.;
const LINE: f32 = 48.;

pub(super) enum Row {
    Space(f32),
    Header {
        label: SharedString,
        count: usize,
        first: bool,
    },
    Cards(Vec<(usize, usize)>),
    Line(usize, usize),
}

/// Last layout, for pointer handlers.
#[derive(Default)]
pub(super) struct Layout {
    rows: Vec<Row>,
    /// Row offsets, ending with the total.
    offsets: Vec<f32>,
    card_width: f32,
    items: Arc<Vec<Item>>,
}

pub(super) struct Scroller {
    state: ListState,
    shape: u64,
    /// Changing these scrolls to the top.
    key: u64,
}

pub(super) enum Drag {
    Scrubber,
    /// Grab offset on the scrollbar thumb.
    Scrollbar(f32),
    Select {
        start: Point<Pixels>,
        scroll: f32,
        end: Point<Pixels>,
        toggle: bool,
        initial: BTreeSet<String>,
        moved: bool,
    },
}

pub(super) fn columns(mode: Mode, width: f32) -> (usize, f32) {
    let minimum = mode.minimum_width();
    let columns = (((width + GAP) / (minimum + GAP)).floor() as usize).max(1);
    let card = (width - (columns - 1) as f32 * GAP) / columns as f32;
    (columns, card.max(1.))
}

fn image_height(mode: Mode, width: f32) -> f32 {
    if mode == Mode::Xxl {
        width * 9. / 16.
    } else {
        width * 10. / 16.
    }
}

fn rows(model: &Model, mode: Mode, columns: usize) -> Vec<Row> {
    let mut rows = vec![Row::Space(if mode == Mode::List {
        PADDING + TITLES
    } else {
        PADDING
    })];
    let mut place = 0;
    let mut first = true;
    for group in &model.groups {
        if group.members.is_empty() {
            continue;
        }
        if let Some(label) = &group.label {
            rows.push(Row::Header {
                label: label.clone().into(),
                count: group.members.len(),
                first: std::mem::take(&mut first),
            });
        }
        if mode == Mode::List {
            for &index in &group.members {
                rows.push(Row::Line(place, index));
                place += 1;
            }
        } else {
            for chunk in group.members.chunks(columns) {
                let cards = chunk
                    .iter()
                    .map(|&index| {
                        place += 1;
                        (place - 1, index)
                    })
                    .collect();
                rows.push(Row::Cards(cards));
            }
        }
    }
    rows.push(Row::Space(PADDING + super::glass::DOCK_SPACE));
    rows
}

fn header_height(first: bool) -> f32 {
    if first {
        32.
    } else {
        52.
    }
}

fn offsets(rows: &[Row], mode: Mode, width: f32) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(rows.len() + 1);
    let mut total = 0.;
    for row in rows {
        offsets.push(total);
        total += match row {
            Row::Space(height) => *height,
            Row::Header { first, .. } => header_height(*first),
            Row::Line(..) => LINE,
            Row::Cards(_) => image_height(mode, width) + GAP,
        };
    }
    offsets.push(total);
    offsets
}

/// Row and offset at a scroll position.
fn row_at(offsets: &[f32], position: f32) -> (usize, f32) {
    let rows = offsets.len().saturating_sub(1);
    let index = offsets[..rows]
        .partition_point(|&start| start <= position)
        .saturating_sub(1);
    (index, position - offsets.get(index).copied().unwrap_or(0.))
}

/// Year labels, at least 4% apart.
fn year_markers(sections: &[(usize, SharedString)], total: usize) -> Vec<(String, f32)> {
    let mut markers: Vec<(String, f32)> = Vec::new();
    if sections.len() <= 1 || total <= 1 {
        return markers;
    }
    for (start, label) in sections {
        let Some(year) = label
            .split(|c: char| !c.is_ascii_digit())
            .find(|part| part.len() == 4 && (part.starts_with("19") || part.starts_with("20")))
        else {
            continue;
        };
        let top = *start as f32 / (total - 1) as f32;
        let fits = markers
            .last()
            .is_none_or(|(last, at)| last != year && top - at >= 0.04);
        if fits {
            markers.push((year.to_owned(), top));
        }
    }
    markers
}

fn sections(rows: &[Row]) -> Vec<(usize, SharedString)> {
    rows.iter()
        .skip(1)
        .enumerate()
        .filter_map(|(index, row)| match row {
            Row::Header { label, .. } => Some((index, label.clone())),
            _ => None,
        })
        .collect()
}

struct Style {
    mode: Mode,
    width: f32,
    gallery: WeakEntity<Gallery>,
    items: Arc<Vec<Item>>,
    selected: BTreeSet<String>,
    tags: Arc<HashMap<String, (String, String)>>,
    icons: Arc<HashMap<String, Arc<Image>>>,
    /// Ctrl/Cmd held: hide card overlays.
    bare: bool,
}

fn pulse() -> AnyElement {
    div()
        .size_full()
        .rounded(px(ROUND))
        .bg(rgba(0xffffff14))
        .with_animation(
            "loading",
            Animation::new(std::time::Duration::from_secs(2)).repeat(),
            |block, t| block.opacity(0.75 + 0.25 * (t * std::f32::consts::TAU).cos()),
        )
        .into_any_element()
}

fn broken() -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(icon("Monitor", 0x2d2d2d, 28.))
        .into_any_element()
}

fn thumbnail(item: &Item, size: crate::thumbnail::Size, round: f32) -> Option<Img> {
    let source = match (&item.path, &item.drive_id) {
        (Some(path), _) => crate::thumbnail::source(path.clone(), item.modified, size),
        (None, Some(id)) => crate::thumbnail::drive_source(id.clone(), 480),
        (None, None) => return None,
    };
    Some(
        img(source)
            .size_full()
            .rounded(px(round))
            .object_fit(ObjectFit::Cover)
            .with_loading(pulse)
            .with_fallback(broken),
    )
}

fn app_icon(style: &Style, item: &Item, size: f32, color: u32) -> AnyElement {
    match item.app.as_ref().and_then(|app| style.icons.get(app)) {
        Some(image) => img(image.clone())
            .size(px(size))
            .flex_shrink_0()
            .into_any_element(),
        None => icon("Window", color, size - 1.).into_any_element(),
    }
}

fn app_name(item: &Item) -> SharedString {
    match &item.app {
        Some(app) => app.clone().into(),
        None => t("gallery.sidebar.appGeneral"),
    }
}

fn date_text(item: &Item) -> String {
    item.date
        .map(|date| text::date_time(date.naive_local()))
        .unwrap_or_default()
}

fn interactive(element: Stateful<Div>, style: &Style, item: &Item) -> Stateful<Div> {
    let open = {
        let gallery = style.gallery.clone();
        let name = item.name.clone();
        move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
            let _ = gallery.update(cx, |this, cx| {
                this.focus_items(window);
                if event.modifiers().secondary() {
                    this.toggle_selected(&name, cx);
                } else if !this.items.selected.is_empty() {
                    this.items.selected = [name.clone()].into();
                    cx.notify();
                } else {
                    this.show_preview(name.clone(), window, cx);
                }
            });
        }
    };
    let gallery = style.gallery.clone();
    let item = item.clone();
    element.cursor_pointer().on_click(open).on_mouse_down(
        MouseButton::Right,
        move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            let _ = gallery.update(cx, |this, cx| {
                this.open_menu(item.clone(), event.position, window, cx)
            });
        },
    )
}

fn checkbox(
    style: &Style,
    place: usize,
    name: &str,
    group: SharedString,
    size: f32,
) -> Stateful<Div> {
    let selected = style.selected.contains(name);
    let gallery = style.gallery.clone();
    let name = name.to_owned();
    div()
        .id(("select", place))
        .absolute()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .cursor_pointer()
        .map(|check| {
            if selected {
                check
                    .border_color(rgba(CONTROL))
                    .bg(rgb(accent().bright))
                    .shadow_md()
                    .child(icon("Check", BACKGROUND, size - 9.))
            } else {
                check
                    .border_color(rgba(RING))
                    .bg(rgba(CONTROL))
                    .shadow_md()
                    .invisible()
                    .group_hover(group, |style| style.visible())
            }
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            let _ = gallery.update(cx, |this, cx| {
                this.focus_items(window);
                this.toggle_selected(&name, cx);
            });
        })
}

fn card(place: usize, index: usize, style: &Style) -> Stateful<Div> {
    let item = &style.items[index];
    let small = style.mode == Mode::Small;
    let selected = style.selected.contains(&item.name);
    let group = SharedString::from(format!("card-{place}"));
    let badge = |color: Rgba| {
        div()
            .id(("badge", place))
            .absolute()
            .top_2()
            .right_2()
            .size(px(20.))
            .rounded_full()
            .bg(color)
            .shadow_md()
            .flex()
            .items_center()
            .justify_center()
    };
    // Buttons must not open the card.
    let quick = |id: &'static str, glyph: &'static str, key: &str, action: Action| {
        let gallery = style.gallery.clone();
        let item = item.clone();
        div()
            .id((id, place))
            .size(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(move |style| {
                style.bg(if action == Action::Delete {
                    rgba(0xfb2c3655)
                } else {
                    rgba(0xffffff2b)
                })
            })
            .tooltip(tooltip(if action == Action::Favorite {
                item_ui::favorite_label(item.is_favorite())
            } else {
                t(key)
            }))
            .child(icon(
                glyph,
                if action == Action::Delete {
                    0xff6467
                } else {
                    MARK
                },
                13.,
            ))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let _ = gallery.update(cx, |this, cx| {
                    this.act(action, vec![item.clone()], window, cx)
                });
            })
    };
    let height = image_height(style.mode, style.width);
    let bare = style.bare;
    let edge = group.clone();
    let actions = div()
        .absolute()
        .top_2()
        .right(px(if item.drive_id.is_some() { 34. } else { 8. }))
        .invisible()
        .group_hover(group.clone(), |style| style.visible())
        .flex()
        .gap(px(2.))
        .p(px(2.))
        .rounded_full()
        .border_1()
        .border_color(rgba(RING))
        .bg(rgba(CONTROL))
        .shadow_lg()
        .child(quick(
            "quick-favorite",
            if item.is_favorite() {
                "StarFilled"
            } else {
                "Star"
            },
            "",
            Action::Favorite,
        ))
        .when(!small, |actions| {
            actions.child(quick(
                "quick-open",
                "ExternalLink",
                "gallery.card.open",
                Action::Open,
            ))
        })
        .child(quick(
            "quick-copy",
            "Copy",
            "gallery.card.copy",
            Action::Copy,
        ))
        .child(quick(
            "quick-delete",
            "Trash",
            "gallery.card.delete",
            Action::Delete,
        ));
    let line = |size: f32, height: f32, color: Rgba| {
        one_line(div())
            .text_size(px(size))
            .line_height(px(height))
            .h(px(height))
            .text_color(color)
    };
    let dots = item
        .tags
        .iter()
        .filter_map(|id| style.tags.get(id))
        .map(|(_, color)| {
            div()
                .size(px(7.))
                .flex_shrink_0()
                .rounded_full()
                .bg(item_ui::tag_color(color))
        });
    let time = item
        .date
        .map(|date| date.format("%H:%M").to_string())
        .unwrap_or_default();
    let caption = div()
        .absolute()
        .left(px(7.))
        .right(px(7.))
        .bottom(px(7.))
        .px(px(if small { 8. } else { 11. }))
        .py(px(if small { 3. } else { 6. }))
        .rounded(px(12.))
        .border_1()
        .border_color(rgba(EDGE))
        .bg(rgba(0x101016dc))
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div().flex_1().min_w_0().child(
                        line(if small { 11. } else { 12.5 }, 18., rgb(0xf2f2f4))
                            .font_weight(FontWeight::BOLD)
                            .child(
                                item.title
                                    .clone()
                                    .map_or_else(|| t("common.screenshot"), SharedString::from),
                            ),
                    ),
                )
                .when(item.is_favorite(), |row| {
                    row.child(icon("StarFilled", crate::ui::accent().bright, 11.))
                })
                .when(!small, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(rgba(0xffffff7a))
                            .child(time),
                    )
                }),
        )
        .when(!small, |caption| {
            caption.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(app_icon(style, item, 12., 0x8a8a92))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(line(11., 15., rgba(0xffffff7a)).child(app_name(item))),
                    )
                    .children(dots),
            )
        });
    let element = div()
        .id(("image", place))
        .debug_selector(move || format!("card-{place}"))
        .group(group.clone())
        .relative()
        .flex_shrink_0()
        .w(px(style.width))
        .h(px(height))
        .rounded(px(ROUND))
        .bg(rgba(0xffffff0d))
        .shadow_md()
        // `Cover` paints past the bounds; clip it.
        .overflow_hidden()
        // Inset 1px, or the image rim shows outside the rounded corners.
        .child(div().absolute().inset(gpui::px(1.)).children(thumbnail(
            item,
            style.mode.picture(),
            ROUND - 1.,
        )))
        .when(!style.bare, |card| {
            card.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(72.))
                    .rounded(px(ROUND))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x000000b8), 0.),
                        linear_color_stop(rgba(0x00000000), 1.),
                    ))
                    .invisible()
                    .group_hover(group.clone(), |style| style.visible()),
            )
            .when(item.drive_id.is_some(), |card| {
                card.child(if item.path.is_some() {
                    badge(rgb(0x00bc7d))
                        .tooltip(tooltip(t("gallery.card.synced")))
                        .child(icon("Check", BACKGROUND, 10.))
                } else {
                    badge(rgba(0x0f0f0fb3))
                        .tooltip(tooltip(t("gallery.card.cloudOnly")))
                        .child(icon("Cloud", accent().bright, 11.))
                })
            })
            .child(caption)
            .child(actions)
            .child(
                checkbox(style, place, &item.name, group, 20.)
                    .top(px(10.))
                    .left(px(10.)),
            )
        })
        // Drawn after the shade so the edge stays visible.
        .child(
            div()
                .debug_selector(move || format!("{}-{place}", if bare { "bare" } else { "frame" }))
                .absolute()
                .inset_0()
                .rounded(px(ROUND))
                .border_1()
                .border_color(rgba(EDGE))
                .group_hover(edge, |style| style.border_color(rgba(RING))),
        )
        .when(selected, |card| {
            card.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(ROUND))
                    .border_2()
                    .border_color(rgb(accent().bright)),
            )
        });
    interactive(element, style, item)
}

fn cells(cells: [AnyElement; 7]) -> [Div; 7] {
    let mut index = 0;
    cells.map(|content| {
        index += 1;
        let cell = div().min_w_0();
        match index {
            1 => cell.w(px(72.)).flex_shrink_0().pl_1().pr_3(),
            2 | 3 => cell.flex_1().pr_4(),
            4 => cell.w(px(130.)).flex_shrink_0().pr_4(),
            5 => cell.w(px(115.)).flex_shrink_0().pr_4(),
            6 => cell.w(px(80.)).flex_shrink_0().pr_4().flex().justify_end(),
            _ => cell.w(px(52.)).flex_shrink_0().flex().justify_center(),
        }
        .child(content)
    })
}

fn list_line(place: usize, index: usize, style: &Style) -> Stateful<Div> {
    let item = &style.items[index];
    let selected = style.selected.contains(&item.name);
    let group = SharedString::from(format!("line-{place}"));
    let picture = div()
        .relative()
        .w(px(56.))
        .h(px(36.))
        .rounded(px(6.))
        .overflow_hidden()
        .bg(rgb(SURFACE))
        .children(thumbnail(item, crate::thumbnail::Size::CARD, 6.))
        .child(
            checkbox(style, place, &item.name, group.clone(), 16.)
                .top_1()
                .left_1(),
        );
    let source = |id: &'static str, glyph: &str, hint: SharedString| {
        div()
            .id((id, place))
            .tooltip(tooltip(hint))
            .child(icon(glyph, 0x3d3d3d, 11.))
    };
    let element = div()
        .id(("image", place))
        .debug_selector(move || format!("card-{place}"))
        .group(group)
        .h(px(LINE))
        .w_full()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgba(0x22222266))
        .text_size(px(12.))
        .map(|line| {
            if selected {
                line.bg(tint(accent().base, 0x14))
                    .border_1()
                    .border_color(tint(accent().base, 0x4d))
            } else {
                line.hover(|style| style.bg(rgba(0x16161699)))
            }
        })
        .children(cells([
            picture.into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(item.is_favorite(), |cell| {
                    cell.child(icon("StarFilled", crate::ui::accent().bright, 11.))
                })
                .child(
                    div().flex_1().min_w_0().child(
                        one_line(div())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xe3e3e3))
                            .child(
                                item.title
                                    .clone()
                                    .map_or_else(|| t("common.screenshot"), SharedString::from),
                            ),
                    ),
                )
                .into_any_element(),
            one_line(div())
                .text_color(rgb(0x666666))
                .child(item.name.clone())
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(rgb(0x666666))
                .child(app_icon(style, item, 14., 0x2d2d2d))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(one_line(div()).child(app_name(item))),
                )
                .into_any_element(),
            div()
                .whitespace_nowrap()
                .text_color(rgb(0x3d3d3d))
                .child(date_text(item))
                .into_any_element(),
            div()
                .whitespace_nowrap()
                .text_color(rgb(0x3d3d3d))
                .child(text::format_size(item.size))
                .into_any_element(),
            div()
                .flex()
                .gap_1()
                .when(item.path.is_some(), |icons| {
                    icons.child(source("local", "Monitor", t("gallery.card.local")))
                })
                .when(item.drive_id.is_some(), |icons| {
                    icons.child(source("drive", "Cloud", t("gallery.card.drive")))
                })
                .into_any_element(),
        ]));
    interactive(element, style, item)
}

fn titles(top: f32) -> Div {
    let title = |key: &str| {
        div()
            .whitespace_nowrap()
            .child(text::upper(&t(&format!("gallery.listHeader.{key}"))))
            .into_any_element()
    };
    div()
        .absolute()
        .left(px(PADDING))
        .right(px(PADDING))
        .top(px(top))
        .h(px(TITLES))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(rgb(BORDER))
        .rounded(px(8.))
        .bg(rgba(0x1c1c24f5))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0x3d3d3d))
        .children(cells([
            div().into_any_element(),
            title("title"),
            title("filename"),
            title("app"),
            title("date"),
            title("size"),
            title("source"),
        ]))
}

fn row(row: &Row, style: &Style) -> AnyElement {
    let element = div().w_full().px(px(PADDING));
    match row {
        Row::Space(height) => element.h(px(*height)).into_any_element(),
        Row::Header {
            label,
            count,
            first,
        } => element
            .h(px(header_height(*first)))
            .flex()
            .items_end()
            .child(
                div()
                    .w_full()
                    .pb(px(10.))
                    .px(px(4.))
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xf2f2f4))
                            .child(label.clone()),
                    )
                    .child(div().text_size(px(11.)).text_color(rgba(0xffffff66)).child(
                        if style.mode == Mode::List {
                            count.to_string()
                        } else {
                            text::item_count(*count, None)
                        },
                    )),
            )
            .into_any_element(),
        Row::Cards(cards) => element
            .pb(px(GAP))
            .flex()
            .gap(px(GAP))
            .children(
                cards
                    .iter()
                    .map(|&(place, index)| card(place, index, style)),
            )
            .into_any_element(),
        Row::Line(place, index) => element
            .child(list_line(*place, *index, style))
            .into_any_element(),
    }
}

fn number(value: usize) -> String {
    let separator = if crate::i18n::language() == "tr" {
        '.'
    } else {
        ','
    };
    let digits = value.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            text.push(separator);
        }
        text.push(digit);
    }
    text
}

fn centered() -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
}

fn loading(local: usize) -> Div {
    let listed = *crate::engine::LISTED.lock().unwrap();
    let items = |count: usize| tf("gallery.loadingSteps.items", &[&number(count)]).to_string();
    let step = |done: bool, name: SharedString, detail: String| {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .size(px(16.))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(9.))
                    .font_weight(FontWeight::BOLD)
                    .bg(rgba(if done { 0x00bc7d33 } else { 0xfe9a0026 }))
                    .text_color(rgb(if done { 0x00d492 } else { accent().bright }))
                    .child(if done { "✓" } else { "·" }),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if done { 0xc8c8c8 } else { 0xe3e3e3 }))
                    .child(name),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(0x666666))
                    .child(detail),
            )
    };
    let drive = match listed {
        Some((count, page)) => format!(
            "{}{}…",
            items(count),
            tf("gallery.loadingSteps.page", &[&page])
        ),
        None => t("gallery.loadingSteps.connecting").to_string(),
    };
    let fraction = listed.map_or(0.08, |(count, _)| {
        (count as f32 / count.max(1000) as f32).min(0.95)
    });
    centered().child(
        div()
            .w(px(288.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(28.))
            .child(spinner("loading-spinner", 32.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(step(true, t("gallery.loadingSteps.local"), items(local)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(step(false, t("gallery.loadingSteps.drive"), drive))
                            .child(
                                div().ml_6().h_1().rounded_full().bg(rgb(BORDER)).child(
                                    div()
                                        .h_full()
                                        .w(relative(fraction))
                                        .rounded_full()
                                        .bg(tint(accent().base, 0x99)),
                                ),
                            ),
                    ),
            ),
    )
}

fn thumb_height(view: f32, total: f32) -> f32 {
    (view * view / total.max(1.)).max(48.).min(view.max(0.))
}

impl Gallery {
    pub(super) fn scroll_position(&self) -> f32 {
        let Some(scroller) = &self.view.scroller else {
            return 0.;
        };
        let top = scroller.state.logical_scroll_top();
        let offsets = &self.view.layout.offsets;
        let start = offsets
            .get(top.item_ix)
            .or(offsets.last())
            .copied()
            .unwrap_or(0.);
        start + f32::from(top.offset_in_item) / crate::ui::scale()
    }

    fn view_height(&self) -> f32 {
        f32::from(self.view.main_bounds.get().size.height) / crate::ui::scale()
    }

    fn maximum_scroll(&self) -> f32 {
        let total = self.view.layout.offsets.last().copied().unwrap_or(0.);
        (total - self.view_height()).max(0.)
    }

    fn scroll_to_position(&self, position: f32) {
        let offsets = &self.view.layout.offsets;
        if let (Some(scroller), false) = (&self.view.scroller, offsets.is_empty()) {
            let (item_ix, offset) = row_at(offsets, position.clamp(0., self.maximum_scroll()));
            scroller.state.scroll_to(ListOffset {
                item_ix,
                offset_in_item: px(offset),
            });
        }
    }

    fn scrub(&mut self, y: Pixels) {
        let track = self.view.track_bounds.get();
        let ratio = f32::from(y - track.origin.y) / f32::from(track.size.height).max(1.);
        let rows = self.view.layout.rows.len().saturating_sub(2);
        let target = (ratio.clamp(0., 1.) * rows.saturating_sub(1) as f32).round() as usize;
        if let Some(scroller) = &self.view.scroller {
            scroller.state.scroll_to(ListOffset {
                item_ix: if target == 0 { 0 } else { target + 1 },
                offset_in_item: gpui::px(0.),
            });
        }
        let sections = sections(&self.view.layout.rows);
        self.view.scrub_label = sections
            .iter()
            .rfind(|(start, _)| *start <= target)
            .or(sections.first())
            .map(|(_, label)| label.clone());
    }

    /// Includes off-screen cards.
    fn cards_in(&self, area: Bounds<Pixels>) -> BTreeSet<String> {
        let layout = &self.view.layout;
        let main = self.view.main_bounds.get();
        let scale = crate::ui::scale();
        let scroll = self.scroll_position();
        let mut names = BTreeSet::new();
        let mut add = |bounds: Bounds<Pixels>, index: usize| {
            if bounds.intersects(&area) {
                names.insert(layout.items[index].name.clone());
            }
        };
        for (at, row) in layout.rows.iter().enumerate() {
            let top = main.origin.y + gpui::px((layout.offsets[at] - scroll) * scale);
            let height = layout.offsets[at + 1] - layout.offsets[at];
            match row {
                Row::Cards(cards) => {
                    for (column, &(_, index)) in cards.iter().enumerate() {
                        let left = PADDING + column as f32 * (layout.card_width + GAP);
                        let bounds = Bounds::new(
                            point(main.origin.x + px(left), top),
                            size(px(layout.card_width), px(height - GAP)),
                        );
                        add(bounds, index);
                    }
                }
                Row::Line(_, index) => {
                    let bounds = Bounds::new(
                        point(main.origin.x + px(PADDING), top),
                        size(main.size.width - px(PADDING * 2.), px(LINE)),
                    );
                    add(bounds, *index);
                }
                _ => {}
            }
        }
        names
    }

    fn marquee(&self) -> Option<Bounds<Pixels>> {
        let Some(Drag::Select {
            start,
            scroll,
            end,
            moved: true,
            ..
        }) = &self.view.drag
        else {
            return None;
        };
        // The anchor moves with the content.
        let anchored = start.y - px(self.scroll_position() - scroll);
        Some(Bounds::from_corners(
            point(start.x.min(end.x), anchored.min(end.y)),
            point(start.x.max(end.x), anchored.max(end.y)),
        ))
    }

    fn select_marquee(&mut self) {
        let Some(area) = self.marquee() else {
            return;
        };
        let inside = self.cards_in(area);
        if let Some(Drag::Select {
            toggle, initial, ..
        }) = &self.view.drag
        {
            self.items.selected = if *toggle {
                initial.symmetric_difference(&inside).cloned().collect()
            } else {
                inside
            };
        }
    }

    fn start_selection(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = Bounds::new(event.position, size(gpui::px(1.), gpui::px(1.)));
        if !self.cards_in(at).is_empty() {
            return;
        }
        self.focus_items(window);
        let toggle = event.modifiers.secondary();
        let initial = if toggle {
            self.items.selected.clone()
        } else {
            self.items.selected.clear();
            BTreeSet::new()
        };
        self.view.drag = Some(Drag::Select {
            start: event.position,
            scroll: self.scroll_position(),
            end: event.position,
            toggle,
            initial,
            moved: false,
        });
        cx.notify();
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        match &mut self.view.drag {
            Some(Drag::Scrubber) => self.scrub(position.y),
            Some(Drag::Scrollbar(grab)) => {
                let grab = *grab;
                let track = self.view.track_bounds.get();
                let view = self.view_height();
                let total = self.view.layout.offsets.last().copied().unwrap_or(0.);
                let thumb = thumb_height(view, total);
                let top = f32::from(position.y - track.origin.y) / crate::ui::scale() - grab;
                self.scroll_to_position(top / (view - thumb).max(1.) * self.maximum_scroll());
            }
            Some(Drag::Select {
                start, end, moved, ..
            }) => {
                let distance =
                    f32::from(position.x - start.x).hypot(f32::from(position.y - start.y));
                if !*moved && distance < 4. {
                    return;
                }
                *moved = true;
                *end = position;
                self.select_marquee();
            }
            None => return,
        }
        cx.notify();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.view.drag = None;
        self.view.scrub_label = None;
        cx.notify();
    }

    pub(super) fn drag_tracker(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.view.drag.as_ref()?;
        let gallery = cx.weak_entity();
        Some(canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let moving = gallery.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = moving.update(cx, |this, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag_to(event.position, cx);
                        } else {
                            this.end_drag(cx);
                        }
                    });
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        let _ = gallery.update(cx, |this, cx| this.end_drag(cx));
                    }
                });
            },
        ))
    }

    /// Clipped to the content.
    pub(super) fn marquee_box(&self) -> Option<AnyElement> {
        let area = self.marquee()?;
        let view = self.view.main_bounds.get();
        let corner = area.origin - view.origin;
        Some(
            deferred(
                anchored().position(view.origin).child(
                    div()
                        .relative()
                        .w(view.size.width)
                        .h(view.size.height)
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .left(corner.x)
                                .top(corner.y)
                                .w(area.size.width)
                                .h(area.size.height)
                                .rounded_sm()
                                .border_1()
                                .border_color(tint(accent().base, 0xd9))
                                .bg(tint(accent().base, 0x26)),
                        ),
                ),
            )
            .into_any_element(),
        )
    }

    pub(super) fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let model = self.view.model.clone();
        let mode = self.view.mode;
        let total_items = self.view.library.items.len();
        // Size is unknown on the first frame.
        let measure = {
            let seen = self.view.main_bounds.clone();
            canvas(
                move |bounds, window, _| {
                    if seen.get() != bounds {
                        seen.set(bounds);
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| (),
            )
            .absolute()
            .size_full()
        };
        let main = div().relative().flex_1().min_w_0().h_full().child(measure);
        let outer = div().flex_1().min_h_0().flex();

        if model.items.is_empty() {
            self.view.layout = Rc::new(Layout::default());
            if total_items == 0 && self.cloud_busy && self.view.drive_connected {
                return outer.child(main.child(loading(self.images.len())));
            }
            let message = if total_items == 0 {
                t("gallery.empty")
            } else {
                t("gallery.noMatch")
            };
            return outer.child(
                main.child(
                    centered()
                        .debug_selector(|| "gallery-empty".to_owned())
                        .gap_3()
                        .text_color(rgb(0x3d3d3d))
                        .child(icon("Monitor", 0x3d3d3d, 48.))
                        .child(div().text_sm().child(message)),
                ),
            );
        }

        let tags: Arc<HashMap<_, _>> = Arc::new(
            self.view
                .tags
                .iter()
                .map(|tag| (tag.id.clone(), (tag.name.clone(), tag.color.clone())))
                .collect(),
        );
        let window_width = f32::from(window.viewport_size().width) / crate::ui::scale();
        let view_height = self.view_height();
        let scrubber = model.groups.iter().filter(|g| g.label.is_some()).count() > 1;
        let build = |bar: f32| {
            let width = (window_width - super::SIDEBAR - bar - PADDING * 2.).max(90.);
            let (count, card_width) = columns(mode, width);
            let rows = rows(&model, mode, count);
            let offsets = offsets(&rows, mode, card_width);
            (card_width, rows, offsets)
        };
        let mut bar = if scrubber { 20. } else { 8. };
        let mut built = build(bar);
        if !scrubber && view_height > 0. && built.2.last().is_some_and(|&t| t <= view_height) {
            bar = 0.;
            built = build(bar);
        }
        let (card_width, rows, offsets) = built;

        let mut shape = DefaultHasher::new();
        (card_width.to_bits(), mode, rows.len()).hash(&mut shape);
        for offset in &offsets {
            offset.to_bits().hash(&mut shape);
        }
        let shape = shape.finish();
        let mut key = DefaultHasher::new();
        let filters = &self.view.filters;
        (filters.source, &filters.app, mode, filters.sort).hash(&mut key);
        (filters.group, filters.date, filters.start, filters.end).hash(&mut key);
        let key = key.finish();
        let state = match &mut self.view.scroller {
            Some(scroller) => {
                if scroller.key != key {
                    scroller.state.reset(rows.len());
                } else if scroller.shape != shape || scroller.state.item_count() != rows.len() {
                    let top = scroller.state.logical_scroll_top();
                    scroller.state.reset(rows.len());
                    scroller.state.scroll_to(top);
                }
                (scroller.key, scroller.shape) = (key, shape);
                scroller.state.clone()
            }
            None => {
                let state = ListState::new(rows.len(), ListAlignment::Top, px(400.));
                self.view.scroller = Some(Scroller {
                    state: state.clone(),
                    shape,
                    key,
                });
                state
            }
        };

        self.view.layout = Rc::new(Layout {
            rows,
            offsets,
            card_width,
            items: model.items.clone(),
        });
        self.select_marquee();
        let style = Style {
            mode,
            width: card_width,
            gallery: cx.weak_entity(),
            items: model.items.clone(),
            selected: self.items.selected.clone(),
            tags,
            icons: self.view.icons.clone(),
            bare: window.modifiers().secondary(),
        };
        let layout = self.view.layout.clone();
        let scroll = self.scroll_position();
        let main = main
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| this.start_selection(event, window, cx)),
            )
            .child(
                list(state, move |index, _, _| {
                    layout
                        .rows
                        .get(index)
                        .map_or_else(|| div().into_any_element(), |r| row(r, &style))
                })
                .size_full(),
            )
            .when(mode == Mode::List, |main| {
                main.child(titles((PADDING - scroll).max(0.)))
            });
        let outer = outer.child(main);
        if scrubber {
            outer.child(self.scrubber(cx))
        } else if bar > 0. {
            outer.child(self.scrollbar(cx))
        } else {
            outer
        }
    }

    fn track_measure(&self) -> impl IntoElement {
        let track = self.view.track_bounds.clone();
        canvas(move |bounds, _, _| track.set(bounds), |_, _, _, _| ())
            .absolute()
            .size_full()
    }

    /// Date scrubber.
    fn scrubber(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = self.view_height();
        let total = self.view.layout.offsets.last().copied().unwrap_or(0.);
        let maximum = self.maximum_scroll();
        let ratio = if maximum > 0. {
            (self.scroll_position() / maximum).clamp(0., 1.)
        } else {
            0.
        };
        let thumb = if total > view && total > 0. {
            (view / total).max(0.04)
        } else {
            1.
        };
        let top = ratio * (1. - thumb);
        let dragging = matches!(self.view.drag, Some(Drag::Scrubber));
        let width = if dragging { 8. } else { 6. };
        let bubble = || {
            div()
                .absolute()
                .right(px(30.))
                .whitespace_nowrap()
                .border_1()
                .shadow_lg()
        };
        let mut track = div()
            .id("scrubber")
            .debug_selector(|| "scrubber".to_owned())
            .relative()
            .w(px(20.))
            .h_full()
            .flex_shrink_0()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.view.drag = Some(Drag::Scrubber);
                    this.scrub(event.position.y);
                    cx.notify();
                }),
            )
            .child(self.track_measure())
            .child(
                div()
                    .absolute()
                    .top_2()
                    .bottom_2()
                    .left(px(8.5))
                    .w(px(3.))
                    .rounded_full()
                    .bg(rgba(0x22222299)),
            )
            .child(
                div()
                    .absolute()
                    .left(px((20. - width) / 2.))
                    .w(px(width))
                    .top(relative(top))
                    .h(relative(thumb))
                    .rounded_full()
                    .bg(rgb(if dragging { accent().bright } else { 0x3d3d3d })),
            );
        if !dragging {
            return track;
        }
        let group = self.view.filters.group;
        if (super::model::GROUP_DAY..=super::model::GROUP_YEAR).contains(&group) {
            let rows = &self.view.layout.rows;
            let markers = year_markers(&sections(rows), rows.len().saturating_sub(2));
            track = track.children(markers.into_iter().map(|(year, at)| {
                bubble()
                    .top(relative(at))
                    .mt(px(-10.))
                    .px(px(10.))
                    .py(px(2.))
                    .rounded_md()
                    .border_color(rgb(0x2d2d2d))
                    .bg(rgba(0x222222f2))
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xe3e3e3))
                    .child(year)
            }));
        }
        track.when_some(self.view.scrub_label.clone(), |track, label| {
            track.child(
                bubble()
                    .top(relative(top + thumb / 2.))
                    .mt(px(-14.))
                    .px_3()
                    .py(px(6.))
                    .rounded_lg()
                    .border_color(rgb(0x3d3d3d))
                    .bg(rgb(SURFACE))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xf5f5f5))
                    .child(label),
            )
        })
    }

    /// Scrollbar without a date scrubber.
    fn scrollbar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = self.view_height();
        let total = self.view.layout.offsets.last().copied().unwrap_or(0.);
        let thumb = thumb_height(view, total);
        let maximum = self.maximum_scroll();
        let top = if maximum > 0. {
            (self.scroll_position() / maximum).clamp(0., 1.) * (view - thumb)
        } else {
            0.
        };
        div()
            .id("scrollbar")
            .relative()
            .w(px(8.))
            .h_full()
            .flex_shrink_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let track = this.view.track_bounds.get();
                    let at =
                        f32::from(event.position.y - track.origin.y) / crate::ui::scale() - top;
                    // A click on the track jumps there.
                    let grab = if (0. ..=thumb).contains(&at) {
                        at
                    } else {
                        thumb / 2.
                    };
                    this.view.drag = Some(Drag::Scrollbar(grab));
                    this.drag_to(event.position, cx);
                }),
            )
            .child(self.track_measure())
            .child(
                div()
                    .id("scrollbar-thumb")
                    .absolute()
                    .w_full()
                    .top(px(top))
                    .h(px(thumb))
                    .rounded(px(4.))
                    .bg(rgb(0x3d3d3d))
                    .hover(|style| style.bg(rgb(0x666666))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{columns, row_at, year_markers, Mode};

    #[test]
    fn columns_follow_the_css_grid() {
        // Auto-fill columns.
        assert_eq!(columns(Mode::Medium, 890.).0, 3);
        assert_eq!(columns(Mode::Xxl, 400.), (1, 400.));
        assert_eq!(columns(Mode::Small, 314.), (2, 150.));
    }

    #[test]
    fn positions_map_to_rows_and_years_are_spaced() {
        let offsets = [0., 20., 48., 208., 248.];
        assert_eq!(row_at(&offsets, 0.), (0, 0.));
        assert_eq!(row_at(&offsets, 50.), (2, 2.));
        assert_eq!(row_at(&offsets, 900.).0, 3);
        let sections = [
            (0, "JUNE 1, 2026".into()),
            (40, "MAY 2, 2026".into()),
            (50, "MAY 2, 2025".into()),
            (51, "MAY 2, 2024".into()),
        ];
        let years: Vec<_> = year_markers(&sections, 100)
            .into_iter()
            .map(|(year, _)| year)
            .collect();
        assert_eq!(years, ["2026", "2025"]);
    }
}
