//! Transfer panel and badge.

use super::{icon, one_line, text, tooltip, BORDER};
use crate::ui::accent;
use crate::{
    i18n::{t, tf},
    transfers::{self, Transfer},
    ui::px,
    Gallery,
};
use gpui::{prelude::*, *};

const ROW_LINE: u32 = 0x1b1b1b;

fn count(value: usize) -> String {
    if value > 99 {
        "99+".into()
    } else {
        value.to_string()
    }
}

fn ring(fraction: f32) -> Div {
    let color = if fraction >= 1. { 0x51a2ff } else { 0x2b7fff };
    div()
        .relative()
        .flex_shrink_0()
        .size(px(34.))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let center = bounds.center();
                    let stroke = px(3.);
                    let radius = (bounds.size.width - stroke) / 2.;
                    for (sweep, color) in [(1., BORDER), (fraction, color)] {
                        if sweep <= 0. {
                            continue;
                        }
                        let mut path = PathBuilder::stroke(stroke);
                        let steps = (sweep * 64.).ceil() as usize;
                        for step in 0..=steps {
                            let turn = step as f32 / steps as f32 * sweep;
                            let angle = turn * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                            let to = point(
                                center.x + radius * angle.cos(),
                                center.y + radius * angle.sin(),
                            );
                            if step == 0 {
                                path.move_to(to);
                            } else {
                                path.line_to(to);
                            }
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(color));
                        }
                    }
                },
            )
            .size_full(),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(8.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(0xc8c8c8))
                .child(format!("{}%", (fraction * 100.).round())),
        )
}

fn active_row(transfer: &Transfer) -> Div {
    let scan = transfer.file == transfers::SCAN;
    let mut detail = t(if scan {
        "gallery.transfer.scanning"
    } else if transfer.download {
        "gallery.transfer.downloading"
    } else {
        "gallery.transfer.uploading"
    })
    .to_string();
    if transfer.total > 0 {
        detail += &if scan {
            tf("gallery.transfer.filesOf", &[&transfer.total])
        } else {
            tf(
                "gallery.transfer.sizeOf",
                &[
                    &text::format_size(transfer.sent),
                    &text::format_size(transfer.total),
                ],
            )
        };
    }
    if transfer.bps > 0 && !scan {
        detail += &format!(" · {}", transfers::speed(transfer.bps));
    }
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(ROW_LINE))
        .child(ring(if scan { 0. } else { transfer.fraction() }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    one_line(div())
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xc8c8c8))
                        .child(transfer.file.clone()),
                )
                .child(
                    one_line(div())
                        .mt(px(2.))
                        .text_size(px(10.))
                        .text_color(rgb(0x666666))
                        .child(detail),
                ),
        )
}

fn queued_row(transfer: &Transfer, paused: bool) -> Div {
    div()
        .h(px(28.))
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .child(
            div()
                .flex_shrink_0()
                .size(px(4.))
                .rounded_full()
                .bg(rgb(if paused { 0x3d3d3d } else { 0x666666 })),
        )
        .child(
            one_line(div())
                .flex_1()
                .min_w_0()
                .text_size(px(11.))
                .text_color(rgb(0x999999))
                .child(transfer.file.clone()),
        )
}

fn history_row(transfer: &Transfer) -> Div {
    let failed = transfer.error.is_some();
    div()
        .h(px(34.))
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.))
        .px_3()
        .border_b_1()
        .border_color(rgb(ROW_LINE))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.))
                .text_color(rgb(if failed { 0xfb2c36 } else { 0x009966 }))
                .child(if failed { "✗" } else { "✓" }),
        )
        .child(
            one_line(div())
                .flex_1()
                .min_w_0()
                .text_size(px(11.5))
                .text_color(rgb(0x999999))
                .child(transfer.file.clone()),
        )
        .when_some(transfer.error.clone(), |row, error| {
            row.child(
                one_line(div().flex_shrink_0())
                    .w(px(100.))
                    .text_size(px(10.))
                    .text_color(rgba(0xfb2c3699))
                    .child(error),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(10.))
                .text_color(rgb(0x666666))
                .child(text::time(transfer.time.naive_local())),
        )
}

fn message(text: SharedString) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .py(px(40.))
        .text_size(px(11.))
        .text_color(rgb(0x666666))
        .child(text)
}

impl Gallery {
    pub(super) fn transfer_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = self.show_drive_panel;
        let (active, waiting, errors, any) = {
            let state = transfers::state();
            (
                state.active.len(),
                state.waiting(),
                state.errors,
                state.waiting() + state.history.len() + state.done > 0,
            )
        };
        let paused = any && transfers::paused();
        let color = if paused {
            0x666666
        } else if active > 0 {
            0x2b7fff
        } else if waiting > 0 {
            accent().base
        } else if errors > 0 {
            0xfb2c36
        } else {
            0x009966
        };
        let label = if paused {
            "⏸".to_owned()
        } else if waiting > 0 {
            count(waiting)
        } else if errors > 0 {
            count(errors)
        } else {
            "✓".to_owned()
        };
        div()
            .id("sync-gallery")
            .debug_selector(|| "sync-gallery".to_owned())
            .relative()
            .size(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(rgba(0xffffff1c))
            .bg(rgba(if open { 0xffffff26 } else { 0xffffff12 }))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(0xffffff1f)))
            .tooltip(tooltip(t("gallery.transfer.title")))
            .child(icon(
                "CloudUpload",
                if open { 0xffffff } else { 0x8a8a92 },
                18.,
            ))
            .when(any, |button| {
                button.child(
                    div()
                        .absolute()
                        .top(px(-4.))
                        .right(px(-4.))
                        .h(px(16.))
                        .min_w(px(16.))
                        .px_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(color))
                        .text_size(px(9.))
                        .line_height(px(9.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(white())
                        .child(label),
                )
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_drive_panel(cx)))
    }

    pub(super) fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = transfers::toggle_pause() {
            self.error = Some(error);
        }
        cx.notify();
    }

    pub(super) fn transfer_panel(&self, cx: &mut Context<Self>) -> Div {
        let history_tab = self.transfer_history_tab;
        let paused = transfers::paused();
        let state = transfers::state();
        let (waiting, done, errors) = (state.waiting(), state.done, state.errors);
        let history = state.history.len();
        let any = waiting + history > 0;
        let tab = |id: &'static str, label: SharedString, selected: bool| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .px(px(10.))
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(selected, |tab| {
                    tab.bg(rgb(BORDER)).text_color(rgb(0xf5f5f5))
                })
                .when(!selected, |tab| tab.text_color(rgb(0x3d3d3d)))
                .child(label)
        };
        let header = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .pt_3()
            .pb_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        tab(
                            "transfer-queue",
                            tf("gallery.transfer.queue", &[&waiting]),
                            !history_tab,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.transfer_history_tab = false;
                            cx.notify();
                        })),
                    )
                    .child(
                        tab(
                            "transfer-completed",
                            tf("gallery.transfer.completed", &[&(done + errors)]),
                            history_tab,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.transfer_history_tab = true;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(24.))
                    .when(waiting > 0, |controls| {
                        controls.child(
                            div()
                                .id("transfer-pause")
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(BORDER)))
                                .tooltip(tooltip(t(if paused {
                                    "gallery.transfer.resume"
                                } else {
                                    "gallery.transfer.pause"
                                })))
                                .child(icon(
                                    if paused { "Play" } else { "Pause" },
                                    if paused { 0x00bc7d } else { 0x666666 },
                                    11.,
                                ))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_pause(cx))),
                        )
                    })
                    .when(history_tab && history > 0, |controls| {
                        controls.child(
                            div()
                                .id("transfer-clear")
                                .px(px(6.))
                                .rounded_sm()
                                .cursor_pointer()
                                .text_size(px(10.))
                                .text_color(rgb(0x666666))
                                .hover(|style| style.bg(rgb(BORDER)))
                                .child(t("gallery.transfer.clear"))
                                .on_click(cx.listener(|_, _, _, cx| {
                                    transfers::clear_history();
                                    cx.notify();
                                })),
                        )
                    }),
            );
        let content = if !any {
            message(t("gallery.transfer.queueEmpty"))
                .py(px(48.))
                .child(icon("CloudUpload", 0x666666, 28.))
                .flex_col_reverse()
                .into_any_element()
        } else if !history_tab {
            if waiting == 0 {
                message(t("gallery.transfer.noQueued")).into_any_element()
            } else {
                let separator = !state.active.is_empty() && !state.queued.is_empty();
                div()
                    .id("transfer-queue-list")
                    .max_h(px(400.))
                    .overflow_y_scroll()
                    .children(state.active.iter().map(active_row))
                    .when(separator, |list| {
                        list.child(div().mx_3().my(px(2.)).h_px().bg(rgb(ROW_LINE)))
                    })
                    .children(
                        state
                            .queued
                            .iter()
                            .take(200)
                            .map(|transfer| queued_row(transfer, paused)),
                    )
                    .into_any_element()
            }
        } else if history == 0 {
            message(t("gallery.transfer.noCompleted")).into_any_element()
        } else {
            uniform_list("transfer-history", history, |range, _, _| {
                transfers::state()
                    .history
                    .iter()
                    .skip(range.start)
                    .take(range.len())
                    .map(history_row)
                    .collect::<Vec<_>>()
            })
            .h(px((history as f32 * 34.).min(400.)))
            .into_any_element()
        };
        drop(state);
        let footer = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py(px(6.))
            .border_t_1()
            .border_color(rgb(ROW_LINE))
            .text_size(px(10.))
            .when(paused, |bar| {
                bar.child(
                    div()
                        .text_color(rgb(0x999999))
                        .child(t("gallery.transfer.paused")),
                )
            })
            .when(waiting > 0, |bar| {
                bar.child(
                    div()
                        .text_color(rgb(if paused { 0x666666 } else { accent().base }))
                        .child(tf("gallery.transfer.waiting", &[&waiting])),
                )
            })
            .when(done > 0, |bar| {
                bar.child(
                    div()
                        .text_color(rgb(0x00bc7d))
                        .child(tf("gallery.transfer.done", &[&done])),
                )
            })
            .when(errors > 0, |bar| {
                bar.child(
                    div()
                        .text_color(rgb(0xfb2c36))
                        .child(tf("gallery.transfer.error", &[&errors])),
                )
            });
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("transfer-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_drive_panel = false;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .debug_selector(|| "transfer-panel".to_owned())
                    .absolute()
                    .top(px(52.))
                    .right(px(12.))
                    .w(px(340.))
                    .max_h(px(480.))
                    .occlude()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(18.))
                    .border_1()
                    .border_color(rgba(super::glass::EDGE))
                    .bg(rgba(super::glass::SHEET))
                    .shadow_lg()
                    .child(header)
                    .child(content)
                    .when(any, |panel| panel.child(footer)),
            )
    }
}
