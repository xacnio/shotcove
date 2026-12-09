//! Sidebar application filter: the busiest ones, plus a searchable list.

use super::{icon, label, nav, nav_all, nav_row, section, tooltip, MUTED};
use crate::ui::accent;
use crate::{application::local, i18n::t, library::Item, ui::px, Gallery};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputState};
use std::collections::HashMap;

/// Rows shown before the rest are folded away.
const SHOWN: usize = 5;

/// The empty name is for screenshots without an application.
pub(super) fn rank(items: &[Item]) -> Vec<(String, usize)> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for item in items {
        *counts
            .entry(item.app.as_deref().unwrap_or_default())
            .or_default() += 1;
    }
    let mut ranked: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(app, count)| (app.to_owned(), count))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| super::model::compare_names(&a.0, &b.0))
    });
    ranked
}

/// The chosen row is always shown; a single row is never folded.
fn shown(ranked: &[(String, usize)], chosen: Option<&str>) -> Vec<usize> {
    if ranked.len() <= SHOWN + 1 {
        return (0..ranked.len()).collect();
    }
    let mut rows: Vec<usize> = (0..SHOWN).collect();
    rows.extend(
        ranked
            .iter()
            .position(|(app, _)| Some(app.as_str()) == chosen)
            .filter(|index| *index >= SHOWN),
    );
    rows
}

fn title(app: &str) -> SharedString {
    if app.is_empty() {
        t("gallery.sidebar.appGeneral")
    } else {
        app.to_owned().into()
    }
}

impl Gallery {
    fn app_row(
        &self,
        id: &'static str,
        index: usize,
        app: &str,
        count: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active = self.view.filters.app.as_deref() == Some(app);
        let glyph = match self.view.icons.get(app) {
            Some(image) => img(image.clone())
                .size(px(14.))
                .flex_shrink_0()
                .into_any_element(),
            None => {
                icon("Window", if active { accent().bright } else { MUTED }, 14.).into_any_element()
            }
        };
        let chosen = app.to_owned();
        nav_row((id, index), Some(glyph), title(app), active, None)
            .debug_selector(move || format!("{id}-{index}"))
            .tooltip(tooltip(title(app)))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(0x555555))
                    .child(count.to_string()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.view.filters.app = Some(chosen.clone());
                this.close_app_picker(window, cx);
            }))
    }

    pub(super) fn app_section(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ranked = &self.view.library.apps;
        if ranked.is_empty() {
            return None;
        }
        let rows = shown(ranked, self.view.filters.app.as_deref());
        let hidden = ranked.len() - rows.len();
        let rows: Vec<_> = rows
            .into_iter()
            .map(|index| {
                let (app, count) = &ranked[index];
                self.app_row("app", index, app, *count, cx)
            })
            .collect();
        let more = (hidden > 0).then(|| {
            let text = if crate::i18n::language() == "tr" {
                format!("{hidden} uygulama daha")
            } else {
                format!("{hidden} more apps")
            };
            nav("more-apps", Some("ChevronDown"), text, false)
                .debug_selector(|| "more-apps".to_owned())
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    this.open_app_picker(event.position(), window, cx)
                }))
        });
        let all = nav_all(
            "all-apps",
            t("gallery.sidebar.appAll"),
            self.view.filters.app.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.view.filters.app = None;
            cx.notify();
        }));
        Some(
            div().flex_shrink_0().child(section()).child(
                super::rows()
                    .px_2()
                    .pb_2()
                    .child(label(t("gallery.sidebar.app")))
                    .child(all)
                    .children(rows)
                    .children(more),
            ),
        )
    }

    fn open_app_picker(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.view.app_picker = Some(at);
        if let Some(search) = &self.view.app_search {
            search.update(cx, |input: &mut InputState, cx| {
                input.set_value("", window, cx);
                input.set_placeholder(local("Search apps", "Uygulama ara"), window, cx);
                input.focus(window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn close_app_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.app_picker.take().is_some() {
            if let Some(focus) = &self.items.focus {
                window.focus(focus);
            }
        }
        cx.notify();
    }

    fn app_matches(&self, cx: &App) -> Vec<usize> {
        let query = self
            .view
            .app_search
            .as_ref()
            .map(|search| search.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        self.view
            .library
            .apps
            .iter()
            .enumerate()
            .filter(|(_, (app, _))| title(app).to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect()
    }

    pub(super) fn choose_first_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.app_picker.is_none() {
            return;
        }
        if let Some(index) = self.app_matches(cx).first() {
            self.view.filters.app = Some(self.view.library.apps[*index].0.clone());
            self.close_app_picker(window, cx);
        }
    }

    pub(super) fn app_picker(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.view.app_picker?;
        let rows: Vec<_> = self
            .app_matches(cx)
            .into_iter()
            .map(|index| {
                let (app, count) = &self.view.library.apps[index];
                self.app_row("pick-app", index, app, *count, cx)
            })
            .collect();
        let empty = rows.is_empty().then(|| {
            div()
                .px_2()
                .py_3()
                .text_size(px(12.))
                .text_color(rgb(MUTED))
                .child(local("No matching apps", "Eşleşen uygulama yok"))
        });
        let panel = div()
            .debug_selector(|| "app-picker".to_owned())
            .w(px(260.))
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .occlude()
            .rounded(px(16.))
            .border_1()
            .border_color(rgba(super::glass::EDGE))
            .bg(rgba(super::glass::SHEET))
            .shadow_lg()
            .font_family("Manrope")
            .line_height(relative(1.5))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_app_picker(window, cx)))
            .children(self.view.app_search.as_ref().map(Input::new))
            .child(
                div()
                    .id("app-list")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows)
                    .children(empty),
            );
        Some(
            deferred(
                anchored()
                    .position(point(px(super::SIDEBAR + 4.), at.y - px(60.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(panel.with_animation(
                        "app-picker",
                        crate::ui::entrance(180),
                        |panel, t| panel.opacity(t),
                    )),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::shown;

    fn ranked(count: usize) -> Vec<(String, usize)> {
        (0..count)
            .map(|index| (format!("app{index}"), count - index))
            .collect()
    }

    #[test]
    fn only_the_busiest_and_the_chosen_get_a_row() {
        assert_eq!(shown(&ranked(6), None), [0, 1, 2, 3, 4, 5]);
        assert_eq!(shown(&ranked(20), None), [0, 1, 2, 3, 4]);
        assert_eq!(shown(&ranked(20), Some("app2")), [0, 1, 2, 3, 4]);
        assert_eq!(shown(&ranked(20), Some("app17")), [0, 1, 2, 3, 4, 17]);
    }
}
