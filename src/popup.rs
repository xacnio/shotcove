//! Window opened by a tray icon click.

use crate::ui::accent;
use crate::{
    i18n::{t, tf},
    transfers::{self, Transfer},
    ui::px,
    Gallery,
};
use base64::Engine as _;
use gpui::{prelude::*, *};
use gpui_component::tooltip::Tooltip;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use crate::gallery_ui::{glass, icon};

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 460.;
const MUTED: u32 = 0x8b8b98;

/// Prevents the closing click from reopening it.
static CLOSED: Mutex<Option<Instant>> = Mutex::new(None);

struct Recent {
    path: PathBuf,
    modified: Option<SystemTime>,
    synced: bool,
}

struct Account {
    name: String,
    photo: Option<Arc<Image>>,
}

pub struct Popup {
    gallery: WeakEntity<Gallery>,
    gallery_window: AnyWindowHandle,
    account: Option<Account>,
    recent: Vec<Recent>,
    menu: Option<(Point<Pixels>, PathBuf)>,
    was_active: bool,
    _activation: Subscription,
}

fn account() -> Option<Account> {
    let drive = crate::engine::drive();
    if !drive.is_connected() {
        return None;
    }
    let photo = drive.account_photo().and_then(|url| {
        let (header, data) = url.split_once(";base64,")?;
        let format = match header.strip_prefix("data:")? {
            "image/png" => ImageFormat::Png,
            "image/webp" => ImageFormat::Webp,
            "image/gif" => ImageFormat::Gif,
            _ => ImageFormat::Jpeg,
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .ok()?;
        Some(Arc::new(Image::from_bytes(format, bytes)))
    });
    Some(Account {
        name: drive
            .account_name()
            .or_else(|| drive.account_email())
            .unwrap_or_else(|| "Google Drive".into()),
        photo,
    })
}

/// Returns whether it was open.
fn close(popup: WindowHandle<Popup>, cx: &mut App) -> bool {
    popup
        .update(cx, |_, window, _| {
            *CLOSED.lock().unwrap() = Some(Instant::now());
            window.remove_window();
        })
        .is_ok()
}

impl Gallery {
    pub fn dismiss_popup(&mut self, cx: &mut Context<Self>) {
        if let Some(popup) = self.popup.take() {
            close(popup, cx);
        }
        *CLOSED.lock().unwrap() = Some(Instant::now());
    }

    pub fn toggle_popup(
        &mut self,
        icon: crate::ui::Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popup.take().is_some_and(|popup| close(popup, cx)) {
            return;
        }
        let just_closed = CLOSED
            .lock()
            .unwrap()
            .is_some_and(|closed| closed.elapsed() < Duration::from_millis(300));
        if just_closed {
            return;
        }
        self.refresh();
        let recent = self.recent_screenshots(6);
        let gallery = cx.weak_entity();
        let gallery_window = window.window_handle();
        let (left, top, width, height) = crate::ui::tray_placement(icon, WIDTH, HEIGHT);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(gpui::px(0.), gpui::px(0.)),
                    size(px(WIDTH), px(HEIGHT)),
                ))),
                // `ui::cover` removes the frame.
                titlebar: Some(TitlebarOptions::default()),
                kind: WindowKind::PopUp,
                app_id: crate::ui::app_id(),
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            |window, cx| {
                crate::ui::cover(window, left, top, width, height, cx);
                crate::ui::round_corners(window);
                crate::ui::frost(window);
                cx.new(|cx| {
                    Popup::new(
                        gallery,
                        gallery_window,
                        recent
                            .into_iter()
                            .map(|(path, modified, synced)| Recent {
                                path,
                                modified,
                                synced,
                            })
                            .collect(),
                        window,
                        cx,
                    )
                })
            },
        );
        match opened {
            Ok(popup) => self.popup = Some(popup),
            Err(error) => {
                let message = crate::application::local(
                    "Cannot open the tray window",
                    "Tepsi penceresi açılamadı",
                );
                self.error = Some(format!("{message}: {error}"));
            }
        }
    }
}

impl Popup {
    fn new(
        gallery: WeakEntity<Gallery>,
        gallery_window: AnyWindowHandle,
        recent: Vec<Recent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.was_active = true;
                return;
            }
            if !this.was_active {
                return;
            }
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let _ = this.update_in(cx, |_, window, _| {
                    if !window.is_window_active() {
                        *CLOSED.lock().unwrap() = Some(Instant::now());
                        window.remove_window();
                    }
                });
            })
            .detach();
        });
        cx.spawn(async move |this, cx| {
            let mut seen = transfers::version();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let version = transfers::version();
                let alive = this.update(cx, |_, cx| {
                    if version != seen {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
                seen = version;
            }
        })
        .detach();
        Self {
            gallery,
            gallery_window,
            account: account(),
            recent,
            menu: None,
            was_active: false,
            _activation: activation,
        }
    }

    fn gallery(
        &self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Gallery, &mut Window, &mut Context<Gallery>),
    ) {
        let gallery = self.gallery.clone();
        let _ = self.gallery_window.update(cx, |_, window, cx| {
            let _ = gallery.update(cx, |gallery, cx| action(gallery, window, cx));
        });
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let avatar = div()
            .flex_shrink_0()
            .size(px(34.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center();
        let identity = div().flex_1().min_w_0().text_size(px(12.));
        let row = glass::panel()
            .flex_shrink_0()
            .rounded(px(16.))
            .flex()
            .items_center()
            .gap_2()
            .p(px(8.));
        let row = match &self.account {
            Some(account) => row
                .child(match &account.photo {
                    Some(photo) => avatar.overflow_hidden().child(
                        img(photo.clone())
                            .size(px(34.))
                            .rounded_full()
                            .object_fit(ObjectFit::Cover),
                    ),
                    None => avatar
                        .bg(linear_gradient(
                            135.,
                            linear_color_stop(rgb(0x8e51ff), 0.),
                            linear_color_stop(rgb(0x155dfc), 1.),
                        ))
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(white())
                        .child(
                            account
                                .name
                                .chars()
                                .take(1)
                                .collect::<String>()
                                .to_uppercase(),
                        ),
                })
                .child(
                    identity
                        .child(
                            div()
                                .w_full()
                                .overflow_hidden()
                                .text_ellipsis()
                                .line_clamp(1)
                                .font_weight(FontWeight::BOLD)
                                .child(account.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0x00d492))
                                .child(t("settings.drive.connected_plain")),
                        ),
                ),
            None => row
                .child(avatar.bg(rgba(0xffffff12)).child(icon("User", MUTED, 15.)))
                .child(
                    identity
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(MUTED))
                        .child(t("settings.nav.drive.disconnected")),
                ),
        };
        let button = |id: &'static str, glyph: &str, key: &str| {
            let hint = t(key);
            div()
                .id(id)
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .hover(|style| style.bg(rgba(0xffffff1a)))
                .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                .child(icon(glyph, 0xc4c4ce, 14.))
        };
        let paused = transfers::paused();
        let mut buttons = div().flex_shrink_0().flex().items_center().gap(px(2.));
        if self.account.is_some() {
            let (glyph, hint) = if paused {
                ("Play", "transfers.resumeSync")
            } else {
                ("Pause", "transfers.pauseSync")
            };
            buttons = buttons
                .child(
                    button("popup-sync", "Refresh", "transfers.syncNow").on_click(cx.listener(
                        |this, _, _, cx| this.gallery(cx, |gallery, _, cx| gallery.sync_drive(cx)),
                    )),
                )
                .child(
                    button("popup-pause", glyph, hint).on_click(cx.listener(|_, _, _, cx| {
                        let _ = transfers::toggle_pause();
                        cx.notify();
                    })),
                );
        }
        row.child(
            buttons
                .child(
                    button("popup-folder", "Folder", "transfers.screenshotsFolder").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.gallery(cx, |gallery, _, cx| cx.open_with_system(&gallery.folder))
                        }),
                    ),
                )
                .child(
                    button("popup-settings", "Gear", "common.settings").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.gallery(cx, |gallery, window, cx| {
                                gallery.show_settings(window, cx)
                            })
                        },
                    )),
                ),
        )
    }

    fn thumbnails(&self, cx: &mut Context<Self>) -> Div {
        let section = div().flex_shrink_0().child(
            heading(t("transfers.recentScreenshots"))
                .px(px(4.))
                .mb(px(6.)),
        );
        if self.recent.is_empty() {
            return section.child(
                div()
                    .py_4()
                    .flex()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(t("transfers.noScreenshots")),
            );
        }
        let rows = self.recent.chunks(3).enumerate().map(|(row, items)| {
            let cells = (0..3).map(|column| {
                let cell = div().flex_1().min_w_0().h(px(62.));
                let Some(item) = items.get(column) else {
                    return cell.into_any_element();
                };
                let (path, menu_path) = (item.path.clone(), item.path.clone());
                cell.id(("recent", row * 3 + column))
                    .relative()
                    .rounded(px(12.))
                    .cursor_pointer()
                    .bg(rgba(0xffffff0d))
                    // Inset, or the rim shows outside the corners.
                    .child(
                        div().absolute().inset(gpui::px(1.)).child(
                            img(crate::thumbnail::source(
                                item.path.clone(),
                                item.modified,
                                crate::thumbnail::Size::CARD,
                            ))
                            .size_full()
                            .rounded(px(11.))
                            .object_fit(ObjectFit::Cover),
                        ),
                    )
                    .child(
                        div()
                            .id(("recent-shade", row * 3 + column))
                            .absolute()
                            .inset_0()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(rgba(glass::EDGE))
                            .hover(|style| style.border_color(rgb(accent().top))),
                    )
                    .when(item.synced, |cell| {
                        cell.child(
                            div()
                                .absolute()
                                .right_1()
                                .bottom_1()
                                .size(px(16.))
                                .rounded_full()
                                .bg(rgb(0x00bc7d))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("Check", 0x06251a, 8.)),
                        )
                    })
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_with_system(&path)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.menu = Some((event.position, menu_path.clone()));
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            });
            div().flex().gap(px(6.)).children(cells)
        });
        section.child(div().flex().flex_col().gap(px(6.)).children(rows))
    }

    fn context_menu(
        &self,
        position: Point<Pixels>,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let viewport = window.viewport_size();
        let entry = |id: &'static str, glyph: &str, label: SharedString| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(0xffffff14)))
                .child(icon(glyph, 0x9a9aa6, 13.))
                .child(label)
        };
        let reveal = path.clone();
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("popup-menu-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left(position.x.min(viewport.width - px(180.)))
                    .top(position.y.min(viewport.height - px(80.)))
                    .min_w(px(160.))
                    .p(px(4.))
                    .occlude()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgba(glass::EDGE))
                    .bg(rgba(glass::SHEET))
                    .shadow_lg()
                    .text_xs()
                    .child(
                        entry("popup-open", "LayoutGrid", t("common.open")).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.menu = None;
                                cx.open_with_system(&path);
                            },
                        )),
                    )
                    .child(
                        entry("popup-reveal", "Folder", t("gallery.context.showInFolder"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.menu = None;
                                cx.reveal_path(&reveal);
                            })),
                    ),
            )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Uploading,
    Queued,
    Finished,
}

fn transfer_row(transfer: &Transfer, status: Status) -> Div {
    let failed = transfer.error.is_some();
    let dot = match status {
        Status::Uploading => accent().top,
        Status::Queued => 0x5c5c66,
        Status::Finished if failed => 0xff6467,
        Status::Finished => 0x00d492,
    };
    let running = status == Status::Uploading && transfer.total > 0;
    let mut detail = format!("{}%", (transfer.fraction() * 100.).round());
    if transfer.bps > 0 {
        detail += &format!(" · {}", transfers::speed(transfer.bps));
    }
    div()
        .px(px(12.))
        .py(px(6.))
        .border_t_1()
        .border_color(rgba(0xffffff12))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(dot)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .line_clamp(1)
                        .text_size(px(11.))
                        .text_color(rgb(0xdcdce4))
                        .child(transfer.file.clone()),
                )
                .when(running, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(rgb(MUTED))
                            .child(detail),
                    )
                })
                .when(status == Status::Finished, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(rgb(if failed { 0xff6467 } else { 0x00bc7d }))
                            .child(if failed { "✗" } else { "✓" }),
                    )
                }),
        )
        .when(running, |row| {
            row.child(
                div()
                    .mt_1()
                    .ml(px(14.))
                    .h(px(3.))
                    .rounded_full()
                    .bg(rgba(0xffffff17))
                    .child(
                        div()
                            .h_full()
                            .w(relative(transfer.fraction()))
                            .rounded_full()
                            .bg(glass::amber()),
                    ),
            )
        })
        .when_some(transfer.error.clone(), |row, error| {
            row.child(
                div()
                    .mt(px(2.))
                    .ml(px(14.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .line_clamp(1)
                    .text_size(px(10.))
                    .text_color(rgb(0xff6467))
                    .child(error),
            )
        })
}

fn heading(text: SharedString) -> Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(MUTED))
        .child(text)
}

fn transfer_list() -> (Div, Stateful<Div>) {
    let paused = transfers::paused();
    let state = transfers::state();
    let title = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .px(px(12.))
        .py(px(8.))
        .text_size(px(10.))
        .child(heading(t("transfers.title")))
        .child(
            div()
                .flex()
                .gap_2()
                .when(paused, |counts| {
                    counts.child(div().text_color(rgb(0xffb900)).child(t("transfers.paused")))
                })
                .when(!state.queued.is_empty(), |counts| {
                    counts.child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(tf("transfers.waiting", &[&state.queued.len()])),
                    )
                })
                .when(state.done > 0, |counts| {
                    counts.child(
                        div()
                            .text_color(rgb(0x00bc7d))
                            .child(format!("✓ {}", state.done)),
                    )
                })
                .when(state.errors > 0, |counts| {
                    counts.child(
                        div()
                            .text_color(rgb(0xff6467))
                            .child(format!("✗ {}", state.errors)),
                    )
                }),
        );
    let rows: Vec<Div> = state
        .active
        .iter()
        .map(|transfer| transfer_row(transfer, Status::Uploading))
        .chain(
            state
                .queued
                .iter()
                .take(100)
                .map(|transfer| transfer_row(transfer, Status::Queued)),
        )
        .chain(
            state
                .history
                .iter()
                .take(5)
                .map(|transfer| transfer_row(transfer, Status::Finished)),
        )
        .collect();
    let list = div()
        .id("popup-transfers")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();
    let list = if rows.is_empty() {
        list.flex()
            .items_center()
            .justify_center()
            .text_size(px(11.))
            .text_color(rgb(0x6a6a76))
            .child(t("transfers.empty"))
    } else {
        list.children(rows)
    };
    (title, list)
}

impl Render for Popup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, list) = transfer_list();
        let menu = self
            .menu
            .clone()
            .map(|(position, path)| self.context_menu(position, path, window, cx));
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(10.))
            .overflow_hidden()
            .rounded(gpui::px(8.))
            .border_1()
            .border_color(rgba(glass::EDGE))
            .bg(glass::backdrop())
            .font_family("Manrope")
            .line_height(relative(1.5))
            .text_size(px(13.))
            .text_color(rgb(0xf5f5f5))
            .child(self.header(cx))
            .child(self.thumbnails(cx))
            .child(
                glass::panel()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(16.))
                    .child(title)
                    .child(list),
            )
            .children(menu)
    }
}
