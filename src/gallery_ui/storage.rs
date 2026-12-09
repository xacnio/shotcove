//! Disk and Drive usage and the "Free Up Space" panel.

use super::{icon, one_line, text, BACKGROUND, BORDER, MUTED, SURFACE};
use crate::ui::{accent, tint};
use crate::{
    i18n::{t, tf},
    library::{self, Item},
    ui::px,
    Gallery,
};
use gpui::{prelude::*, *};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Progress {
    done: usize,
    total: usize,
    bytes: u64,
}

/// Local copies that are also on Drive.
fn removable(items: &[Item]) -> Vec<Item> {
    items
        .iter()
        .filter(|item| item.path.is_some() && item.drive_id.is_some())
        .cloned()
        .collect()
}

fn reading(label: impl Into<SharedString>, value: String, limit: Option<String>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .line_height(relative(1.))
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(0x666666))
                .child(label.into()),
        )
        .child(
            div()
                .h(px(12.))
                .flex()
                .gap_1()
                .text_size(px(12.))
                .whitespace_nowrap()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xe3e3e3))
                        .child(value),
                )
                .when_some(limit, |row, limit| {
                    row.child(div().text_color(rgb(0x3d3d3d)).child(format!("/ {limit}")))
                }),
        )
}

fn bar(width: Pixels, height: Pixels, fraction: f32, color: u32) -> Div {
    div()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(BORDER))
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0., 1.)))
                .rounded_full()
                .bg(rgb(color)),
        )
}

fn tile(label: SharedString, value: String) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .px_3()
        .py(px(10.))
        .rounded_lg()
        .bg(rgb(SURFACE))
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(0x3d3d3d))
                .child(text::upper(&label)),
        )
        .child(
            div()
                .mt_1()
                .h(px(27.))
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(0xe3e3e3))
                .child(value),
        )
}

fn section() -> Div {
    div().px_5().border_color(rgb(BORDER))
}

fn text_button(id: impl Into<ElementId>, label: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .text_size(px(11.))
        .text_color(rgb(0x666666))
        .hover(|style| style.bg(rgb(BORDER)).text_color(rgb(0xc8c8c8)))
        .child(label)
}

fn file_row(item: Item, index: usize, gallery: WeakEntity<Gallery>) -> Div {
    let line = |size: f32, height: f32| {
        one_line(div())
            .h(px(height))
            .text_size(px(size))
            .line_height(px(height))
    };
    let title = item.title.clone();
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .px_5()
        .py(px(10.))
        .border_b_1()
        .border_color(rgba(0x22222280))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    line(12., 18.)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xc8c8c8))
                        .child(item.name.clone()),
                )
                .when_some(title, |column, title| {
                    column.child(
                        line(10., 15.)
                            .mt(px(2.))
                            .text_color(rgb(0x3d3d3d))
                            .child(title),
                    )
                })
                .child(
                    line(10., 15.)
                        .text_color(rgb(0x3d3d3d))
                        .child(text::format_size(item.size)),
                ),
        )
        .child(
            text_button(("remove-copy", index), t("gallery.freeUp.remove")).on_click(
                move |_, _, cx| {
                    let item = item.clone();
                    let _ =
                        gallery.update(cx, |this, cx| this.remove_copies(vec![item], false, cx));
                },
            ),
        )
}

fn row_height(item: &Item) -> f32 {
    if item.title.is_some() {
        71.
    } else {
        54.
    }
}

impl Gallery {
    pub(super) fn storage_card(&self, cx: &mut Context<Self>) -> Div {
        let line = || div().flex().items_center().gap(px(10.));
        let free = div()
            .id("free-up")
            .debug_selector(|| "free-up".to_owned())
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .px(px(10.))
            .rounded_full()
            .bg(tint(accent().base, 0x26))
            .hover(|style| style.bg(tint(accent().base, 0x40)))
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(accent().bright))
            .child(icon("Trash", accent().bright, 11.))
            .child(div().whitespace_nowrap().child(t("gallery.storage.freeUp")))
            .on_click(cx.listener(|this, _, _, cx| this.open_free_up(cx)));
        let local = line()
            .child(icon("HardDrive", 0x8a8a92, 14.))
            .child(div().flex_1().min_w_0().child(reading(
                t("gallery.storage.local"),
                text::format_size(self.view.local_bytes),
                None,
            )))
            .child(free);
        let drive = self
            .view
            .drive_quota
            .filter(|&(limit, used)| self.view.drive_connected && (limit.is_some() || used > 0))
            .map(|(limit, used)| {
                line()
                    .debug_selector(|| "drive-storage".to_owned())
                    .child(icon("Cloud", 0x8a8a92, 14.))
                    .child(div().flex_1().min_w_0().child(reading(
                        t("gallery.storage.drive"),
                        text::format_size(used),
                        limit.map(text::format_size),
                    )))
                    .when_some(limit, |row, limit| {
                        let fraction = used as f32 / limit.max(1) as f32;
                        let color = if fraction > 0.9 {
                            0xfb2c36
                        } else if fraction > 0.7 {
                            accent().base
                        } else {
                            0x00bc7d
                        };
                        row.child(bar(px(44.), px(4.), fraction, color))
                    })
            });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p_3()
            .rounded(px(14.))
            .bg(rgba(0x00000040))
            .child(local)
            .children(drive)
    }

    fn open_free_up(&mut self, cx: &mut Context<Self>) {
        self.show_free_up = true;
        self.show_drive_panel = false;
        self.view.cache_bytes = library::cache_size();
        cx.notify();
    }

    /// One at a time, for progress.
    fn remove_copies(&mut self, items: Vec<Item>, all: bool, cx: &mut Context<Self>) {
        if self.view.free_up_progress.is_some() {
            return;
        }
        let total = items.len();
        let freeable: u64 = items.iter().map(|item| item.size).sum();
        if all {
            self.view.free_up_progress = Some(Progress {
                done: 0,
                total,
                bytes: 0,
            });
        }
        cx.spawn(async move |this, cx| {
            let mut failure = None;
            let mut bytes = 0;
            for (done, item) in items.into_iter().enumerate() {
                bytes += item.size;
                let removed = cx
                    .background_executor()
                    .spawn(async move { library::delete_local_copy(&item) })
                    .await;
                if let Err(error) = removed {
                    failure = Some(error);
                }
                let progress = Progress {
                    done: done + 1,
                    total,
                    bytes,
                };
                if all
                    && this
                        .update(cx, |this, cx| {
                            this.view.free_up_progress = Some(progress);
                            cx.notify();
                        })
                        .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.view.free_up_progress = None;
                this.view.reload();
                this.refresh();
                this.view.cache_bytes = library::cache_size();
                if all {
                    this.show_free_up = false;
                    this.toast(
                        tf(
                            "gallery.freeUp.allRemovedToast",
                            &[&total, &text::format_size(freeable)],
                        ),
                        false,
                        cx,
                    );
                } else if let Some(error) = failure {
                    this.toast(format!("{} {error:#}", t("gallery.toast.error")), true, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn free_up_panel(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let items = Arc::new(removable(&self.view.library.items));
        let freeable: u64 = items.iter().map(|item| item.size).sum();
        let close = |this: &mut Gallery, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            this.show_free_up = false;
            cx.notify();
        };
        let header = section()
            .flex()
            .items_center()
            .justify_between()
            .py_4()
            .border_b_1()
            .child(
                div()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0xf5f5f5))
                            .child(t("gallery.freeUp.title")),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(px(11.))
                            .text_color(rgb(0x666666))
                            .child(t("gallery.freeUp.subtitle")),
                    ),
            )
            .child(
                div()
                    .id("close-free-up")
                    .cursor_pointer()
                    .child(icon("X", 0x3d3d3d, 16.))
                    .on_click(cx.listener(close)),
            );

        let (limit, used) = self
            .view
            .drive_quota
            .filter(|_| self.view.drive_connected)
            .unwrap_or((None, 0));
        let drive = tile(t("gallery.freeUp.driveLabel"), text::format_size(used));
        let drive = match limit {
            Some(limit) => drive
                .child(div().mt(px(6.)).child(bar(
                    px(179.),
                    px(6.),
                    used as f32 / limit.max(1) as f32,
                    accent().base,
                )))
                .child(
                    div()
                        .mt(px(2.))
                        .text_size(px(10.))
                        .text_color(rgb(0x3d3d3d))
                        .child(tf(
                            "gallery.freeUp.driveTotal",
                            &[&text::format_size(limit)],
                        )),
                ),
            None => drive.child(
                div()
                    .mt(px(2.))
                    .text_size(px(11.))
                    .text_color(rgb(0x3d3d3d))
                    .child(t("gallery.freeUp.unlimited")),
            ),
        };
        let tiles = section()
            .flex()
            .gap_3()
            .py_4()
            .border_b_1()
            .child(
                tile(
                    t("gallery.freeUp.localUsage"),
                    text::format_size(self.view.local_bytes),
                )
                .when(freeable > 0, |tile| {
                    tile.child(
                        div()
                            .mt(px(2.))
                            .text_size(px(11.))
                            .text_color(rgb(0x00bc7d))
                            .child(tf(
                                "gallery.freeUp.canFree",
                                &[&text::format_size(freeable)],
                            )),
                    )
                }),
            )
            .child(drive);

        let cached = self.view.cache_bytes;
        let cache = section()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .py_3()
            .border_b_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xc8c8c8))
                            .child(format!(
                                "{} · {}",
                                t("gallery.freeUp.cacheLabel"),
                                text::format_size(cached)
                            )),
                    )
                    .child(
                        one_line(div())
                            .text_size(px(10.))
                            .text_color(rgb(0x3d3d3d))
                            .child(t("gallery.freeUp.cacheHint")),
                    ),
            )
            .child(
                text_button("clear-cache", t("gallery.freeUp.clearCache"))
                    .px(px(10.))
                    .text_color(rgb(MUTED))
                    .when(cached == 0, |button| button.opacity(0.4))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.view.cache_bytes == 0 {
                            return;
                        }
                        let freed = library::clear_cache();
                        this.view.cache_bytes = library::cache_size();
                        this.toast(
                            tf(
                                "gallery.freeUp.cacheClearedToast",
                                &[&text::format_size(freed)],
                            ),
                            false,
                            cx,
                        );
                    })),
            );

        let files = if items.is_empty() {
            section()
                .py_6()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(rgb(0x3d3d3d))
                .child(t("gallery.freeUp.noLocal"))
                .into_any_element()
        } else {
            // Only visible rows are built.
            let state = match &self.view.free_up_list {
                Some((state, count)) if *count == items.len() => state.clone(),
                previous => {
                    let state = ListState::new(items.len(), ListAlignment::Top, px(100.));
                    if let Some((previous, _)) = previous {
                        let mut top = previous.logical_scroll_top();
                        top.item_ix = top.item_ix.min(items.len() - 1);
                        state.scroll_to(top);
                    }
                    self.view.free_up_list = Some((state.clone(), items.len()));
                    state
                }
            };
            let height = items.iter().take(4).map(row_height).sum::<f32>().min(208.);
            let rows = items.clone();
            let gallery = cx.weak_entity();
            list(state, move |index, _, _| match rows.get(index) {
                Some(item) => file_row(item.clone(), index, gallery.clone()).into_any_element(),
                None => div().into_any_element(),
            })
            .w_full()
            .h(px(height))
            .into_any_element()
        };

        let footer = (!items.is_empty()).then(|| {
            let footer = section().py_3().border_t_1();
            match self.view.free_up_progress {
                Some(progress) => footer
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(MUTED))
                                    .child(tf(
                                        "gallery.freeUp.deleting",
                                        &[&progress.done, &progress.total],
                                    )),
                            )
                            .child(div().text_color(rgb(0x00bc7d)).child(tf(
                                "gallery.freeUp.freed",
                                &[&text::format_size(progress.bytes)],
                            ))),
                    )
                    .child(bar(
                        px(406.),
                        px(6.),
                        progress.done as f32 / progress.total.max(1) as f32,
                        accent().base,
                    )),
                None => {
                    let all = items.clone();
                    footer
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(11.)).text_color(rgb(0x3d3d3d)).child(tf(
                            "gallery.freeUp.fileCount",
                            &[&items.len(), &text::format_size(freeable)],
                        )))
                        .child(
                            div()
                                .id("remove-all")
                                .debug_selector(|| "remove-all".to_owned())
                                .px_3()
                                .py(px(6.))
                                .rounded_lg()
                                .cursor_pointer()
                                .bg(rgb(accent().base))
                                .hover(|style| style.bg(rgb(accent().bright)))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(BACKGROUND))
                                .child(t("gallery.freeUp.removeAll"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_copies(all.to_vec(), true, cx)
                                })),
                        )
                }
            }
        });

        div()
            .id("free-up-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_end()
            .justify_center()
            .pb(px(32.))
            .bg(rgba(0x00000099))
            .on_click(cx.listener(close))
            .child(
                div()
                    .id("free-up-panel")
                    .debug_selector(|| "free-up-panel".to_owned())
                    .occlude()
                    .w(px(448.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(rgba(0x2d2d2d99))
                    .bg(rgb(BACKGROUND))
                    .shadow_lg()
                    .child(header)
                    .child(tiles)
                    .child(cache)
                    .child(files)
                    .children(footer),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{removable, Item};

    #[test]
    fn only_copies_that_are_also_on_drive_can_be_removed() {
        let item = |name: &str, local: bool, remote: bool| Item {
            name: name.into(),
            path: local.then(|| name.into()),
            drive_id: remote.then(|| "id".into()),
            drive_link: None,
            title: None,
            app: None,
            date: None,
            size: 1,
            tags: Vec::new(),
            modified: None,
        };
        let items = [
            item("local", true, false),
            item("both", true, true),
            item("remote", false, true),
        ];
        let names: Vec<_> = removable(&items)
            .into_iter()
            .map(|item| item.name)
            .collect();
        assert_eq!(names, ["both"]);
    }
}
