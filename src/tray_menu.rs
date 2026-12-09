//! Custom tray context menu.

use crate::{
    config::Settings, current_config, desktop, gallery_ui::glass, gallery_ui::icon, ui::px, Gallery,
};
use gpui::{prelude::*, *};
use std::time::Duration;

const WIDTH: f32 = 208.;
const PAD: f32 = 4.;
const ROW: f32 = 26.;
const DIVIDER: f32 = 7.;

/// Ids are handled by `desktop`.
enum Entry {
    Item {
        id: String,
        glyph: &'static str,
        label: String,
        hint: String,
    },
    Switch {
        label: String,
        on: bool,
    },
    Divider,
}

fn entries(settings: &Settings) -> Vec<Entry> {
    use crate::{application::local, config::ShortcutCapture};
    let language = settings.language.as_str();
    let locale = desktop::locale(language);
    let item = |id: &str, glyph, label: String| Entry::Item {
        id: id.to_owned(),
        glyph,
        label,
        hint: String::new(),
    };
    let shown = || settings.shortcuts.iter().filter(|slot| slot.show_in_menu);
    let mut entries: Vec<Entry> = shown()
        .map(|slot| {
            // One word unless ambiguous.
            let short = desktop::short_label(slot, language);
            let twins = shown()
                .filter(|other| desktop::short_label(other, language) == short)
                .count();
            Entry::Item {
                id: format!("slot:{}", slot.id),
                glyph: match slot.capture {
                    ShortcutCapture::Area => "Crop",
                    ShortcutCapture::Window => "Window",
                    ShortcutCapture::Fullscreen | ShortcutCapture::FullscreenCurrent => "Monitor",
                },
                label: if twins > 1 {
                    desktop::slot_label(slot, language)
                } else {
                    short
                },
                hint: slot.combo.clone(),
            }
        })
        .collect();
    if !entries.is_empty() {
        entries.push(Entry::Divider);
    }
    entries.extend([
        item("gallery", "LayoutGrid", local("Gallery", "Galeri").into()),
        item("folder", "Folder", local("Folder", "Klasör").into()),
        item("sync_now", "Refresh", local("Sync", "Senkronize et").into()),
        item("settings", "Gear", desktop::text(&locale, "settings")),
        Entry::Divider,
        Entry::Switch {
            label: local("Shortcuts", "Kısayollar").into(),
            on: settings.hotkeys_enabled,
        },
        item("quit", "X", desktop::text(&locale, "quit")),
    ]);
    entries
}

fn height(entries: &[Entry]) -> f32 {
    let rows: f32 = entries
        .iter()
        .map(|entry| match entry {
            Entry::Divider => DIVIDER,
            _ => ROW,
        })
        .sum();
    rows + 2. * PAD + 2.
}

pub struct TrayMenu {
    gallery: WeakEntity<Gallery>,
    gallery_window: AnyWindowHandle,
    focus: FocusHandle,
    was_active: bool,
    _activation: Subscription,
}

impl Gallery {
    pub fn open_tray_menu(
        &mut self,
        icon: crate::ui::Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_popup(cx);
        self.dismiss_tray_menu(cx);
        let gallery = cx.weak_entity();
        let gallery_window = window.window_handle();
        let wanted = height(&entries(&current_config()));
        let (left, top, width, height) = crate::ui::tray_placement(icon, WIDTH, wanted);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(gpui::px(0.), gpui::px(0.)),
                    size(px(WIDTH), px(wanted)),
                ))),
                // `ui::cover` removes the frame.
                titlebar: Some(TitlebarOptions::default()),
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            |window, cx| {
                crate::ui::cover(window, left, top, width, height, cx);
                crate::ui::round_corners(window);
                cx.new(|cx| TrayMenu::new(gallery, gallery_window, window, cx))
            },
        );
        match opened {
            Ok(menu) => self.tray_menu = Some(menu),
            Err(error) => {
                let message = crate::application::local(
                    "Cannot open the tray menu",
                    "Tepsi menüsü açılamadı",
                );
                self.error = Some(format!("{message}: {error}"));
            }
        }
    }

    pub fn dismiss_tray_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = self.tray_menu.take() {
            // Fails if already closed.
            let _ = menu.update(cx, |_, window, _| window.remove_window());
        }
    }
}

impl TrayMenu {
    fn new(
        gallery: WeakEntity<Gallery>,
        gallery_window: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Losing focus closes the menu.
        let activation = cx.observe_window_activation(window, |this, window, _| {
            if window.is_window_active() {
                this.was_active = true;
            } else if this.was_active {
                window.remove_window();
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window);
        Self {
            gallery,
            gallery_window,
            focus,
            was_active: false,
            _activation: activation,
        }
    }

    fn choose(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let (gallery, gallery_window) = (self.gallery.clone(), self.gallery_window);
        window.remove_window();
        cx.spawn(async move |_, cx| {
            // Must be off screen before capturing.
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = gallery_window.update(cx, |_, window, cx| {
                let _ = gallery.update(cx, |gallery, cx| {
                    desktop::menu_selected(gallery, &id, window, cx)
                });
            });
        })
        .detach();
    }

    /// Keeps the menu open to show the result.
    fn toggle_shortcuts(&self, cx: &mut Context<Self>) {
        let gallery = self.gallery.clone();
        let _ = self.gallery_window.update(cx, |_, window, cx| {
            let _ = gallery.update(cx, |gallery, cx| {
                desktop::menu_selected(gallery, "hotkeys_toggle", window, cx)
            });
        });
        cx.notify();
    }
}

fn row(id: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(ROW))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(0xffffff14)))
}

fn label(text: String) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .line_clamp(1)
        .child(text)
}

impl Render for TrayMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = current_config();
        let rows = entries(&settings)
            .into_iter()
            .map(|entry| match entry {
                Entry::Divider => div()
                    .flex_shrink_0()
                    .h(px(1.))
                    .my(px(3.))
                    .mx(px(6.))
                    .bg(rgba(glass::EDGE))
                    .into_any_element(),
                Entry::Item {
                    id,
                    glyph,
                    label: text,
                    hint,
                } => {
                    let (color, tint) = if id == "quit" {
                        (0xff6467, 0xff6467)
                    } else {
                        (0xededf2, 0x9a9aa6)
                    };
                    row(id.clone().into())
                        .text_color(rgb(color))
                        .child(icon(glyph, tint, 12.))
                        .child(label(text))
                        .when(!hint.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(9.))
                                    .text_color(rgb(0x7c7c88))
                                    .child(hint),
                            )
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose(id.clone(), window, cx)
                        }))
                        .into_any_element()
                }
                Entry::Switch { label: text, on } => row("hotkeys_toggle".into())
                    .text_color(rgb(0xededf2))
                    .child(icon("SettingsKeyboard", 0x9a9aa6, 12.))
                    .child(label(text))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(24.))
                            .h(px(14.))
                            .p(px(2.))
                            .rounded_full()
                            .flex()
                            .when(on, |track| track.justify_end().bg(glass::amber()))
                            .when(!on, |track| track.bg(rgba(0xffffff24)))
                            .child(div().size(px(10.)).rounded_full().bg(white())),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_shortcuts(cx)))
                    .into_any_element(),
            })
            .collect::<Vec<_>>();
        div()
            .track_focus(&self.focus)
            .on_key_down(|event, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .size_full()
            .flex()
            .flex_col()
            .p(px(PAD))
            .overflow_hidden()
            .rounded(gpui::px(8.))
            .border_1()
            .border_color(rgba(glass::EDGE))
            .bg(rgb(0x1c1c25))
            .font_family("Manrope")
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .children(rows)
    }
}
