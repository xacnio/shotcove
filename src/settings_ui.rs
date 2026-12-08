//! Settings, shown inside the gallery. Changes save immediately.

mod about;
mod drive;
mod links;
mod shortcuts;
pub mod widgets;

pub use links::LinkEditor;
pub use shortcuts::ShortcutEditor;

use crate::ui::accent;
use crate::{
    application::{self, platform},
    config, current_config,
    gallery_ui::{glass, icon, nav_row, titlebar, SIDEBAR},
    i18n::t,
    transfers,
    ui::px,
    Gallery,
};
use gpui::{prelude::*, *};
use gpui_component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use std::time::Duration;
use widgets::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    General,
    Shortcuts,
    Record,
    Drive,
    Link,
    About,
}

impl Page {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Shortcuts,
        Self::Record,
        Self::Drive,
        Self::Link,
        Self::About,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Shortcuts => "shortcuts",
            Self::Record => "record",
            Self::Drive => "drive",
            Self::Link => "link",
            Self::About => "about",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::General => "SettingsTune",
            Self::Shortcuts => "SettingsKeyboard",
            Self::Record => "Camera",
            Self::Drive => "SettingsDrive",
            Self::Link => "Link",
            Self::About => "SettingsInfo",
        }
    }

    fn title(self) -> SharedString {
        t(&format!("settings.nav.{}.label", self.key()))
    }
}

pub enum Event {
    Close,
    Onboard,
}

impl Gallery {
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            let view = cx.new(|cx| SettingsView::new(window, cx));
            let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| {
                this.close_settings(window, cx);
                if matches!(event, Event::Onboard) {
                    application::show_onboarding(cx);
                }
            });
            self.settings = Some((view, events));
        }
        self.preview = None;
        self.show_drive_panel = false;
        self.show_free_up = false;
        self.clear_item_layers();
        self.focus_items(window);
        cx.notify();
    }

    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        self.focus_items(window);
        cx.notify();
    }
}

pub struct SettingsView {
    page: Page,
    inputs: Inputs,
    shortcuts: Entity<ShortcutEditor>,
    links: Entity<LinkEditor>,
    drive: drive::DrivePage,
    about: about::AboutPage,
    format_open: bool,
    quality: Entity<SliderState>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let quality = cx.new(|_| {
            SliderState::new()
                .min(10.)
                .max(100.)
                .step(1.)
                .default_value(current_config().jpeg_quality as f32)
        });
        let links = cx.new(|_| LinkEditor::default());
        let subscriptions = vec![
            cx.subscribe(&quality, |this, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(SliderValue::Single(value)) = *event else {
                    return;
                };
                let quality = value.round() as u8;
                this.save_later(cx, "jpeg_quality", move |settings| {
                    settings.jpeg_quality = quality
                });
                cx.notify();
            }),
            // The link editor owns the test result dialog.
            cx.observe(&links, |_, _, cx| cx.notify()),
        ];
        // Uploads change the Drive page without input.
        cx.spawn_in(window, async move |this, cx| {
            let mut seen = transfers::version();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let current = transfers::version();
                let alive = this.update(cx, |this, cx| {
                    if current != seen && this.page == Page::Drive {
                        seen = current;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            page: Page::General,
            inputs: Default::default(),
            shortcuts: cx.new(|_| ShortcutEditor::default()),
            links,
            drive: Default::default(),
            about: Default::default(),
            format_open: false,
            quality,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    #[cfg(all(debug_assertions, windows))]
    pub fn show_page(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(page) = Page::ALL.into_iter().find(|page| page.key() == key) {
            self.show(page, cx);
        }
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.format_open = false;
        self.error = None;
        if page == Page::Drive {
            self.drive.entered();
        }
        if page == Page::Record {
            redraw_soon(cx);
        }
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut config::Settings)) {
        self.error = application::change_settings(cx, change)
            .err()
            .map(Into::into);
        cx.notify();
    }

    fn save_later(
        &mut self,
        cx: &mut Context<Self>,
        key: &str,
        change: impl FnOnce(&mut config::Settings) + 'static,
    ) {
        application::change_settings_later(cx, key, change);
    }

    fn nav(&self, cx: &mut Context<Self>) -> Div {
        let rows = Page::ALL.map(|page| {
            let active = self.page == page;
            let color = if active { accent().bright } else { STONE_400 };
            let glyph = icon(page.glyph(), color, 15.).into_any_element();
            nav_row(page.key(), Some(glyph), page.title(), active, None)
                .debug_selector(move || format!("settings-{}", page.key()))
                .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
        });
        let back = div()
            .id("settings-back")
            .debug_selector(|| "settings-back".to_owned())
            .flex_shrink_0()
            .h(px(38.))
            .mb(px(8.))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .rounded_full()
            .cursor_pointer()
            .bg(rgba(0xffffff12))
            .hover(|style| style.bg(rgba(0xffffff1f)))
            .text_size(px(13.))
            .font_weight(FontWeight::BOLD)
            .child(icon("ChevronLeft", STONE_200, 14.))
            .child(application::local("Back to gallery", "Galeriye dön"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close)));
        let wizard = div()
            .id("rerun-setup")
            .flex_shrink_0()
            .px_3()
            .py_2()
            .rounded(px(14.))
            .cursor_pointer()
            .bg(rgba(0xffffff0d))
            .hover(|style| style.bg(rgba(0xffffff1a)))
            .child(xs(STONE_200).child(format!("✦ {}", t("settings.rerunSetup"))))
            .child(xs(STONE_500).child(t("settings.rerunSetupHint")))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Onboard)));
        glass::panel()
            .w(px(SIDEBAR - 12.))
            .ml(px(12.))
            .mb(px(12.))
            .p_2()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .rounded(px(20.))
            .child(back)
            .children(rows)
            .child(div().flex_1())
            .child(wizard)
    }

    fn general(&mut self, settings: &config::Settings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let language = card(
            None,
            None,
            vec![row(t("settings.language.title"), None)
                .child(language_switch(&settings.language))
                .into_any_element()],
        );
        let appearance = card(
            None,
            None,
            vec![
                row(application::local("Accent colour", "Vurgu rengi"), None)
                    .child(accent_choice())
                    .into_any_element(),
            ],
        );
        let autostart = settings.autostart;
        let startup = card(
            Some(t("settings.startup.title")),
            None,
            vec![row(t("settings.record.startWithWindows"), None)
                .child(toggle("autostart", autostart).on_click(cx.listener(
                    move |this, _, _, cx| this.save(cx, |settings| settings.autostart = !autostart),
                )))
                .into_any_element()],
        );
        let mut cards = vec![
            language.into_any_element(),
            appearance.into_any_element(),
            startup.into_any_element(),
        ];
        if cfg!(windows) {
            cards.push(self.administrator(settings, cx).into_any_element());
        }
        cards
    }

    fn administrator(&mut self, settings: &config::Settings, cx: &mut Context<Self>) -> Div {
        let admin = settings.run_as_admin;
        let elevated = platform::is_elevated();
        let badge_color = if elevated { EMERALD_400 } else { STONE_400 };
        let mut entries = vec![row(
            t("settings.admin.runAsAdmin"),
            Some(t("settings.admin.runAsAdminHint")),
        )
        .child(
            controls()
                .child(
                    xs(badge_color)
                        .rounded_full()
                        .px_2()
                        .py(px(2.))
                        .bg(alpha(badge_color, 10))
                        .child(t(if elevated {
                            "settings.admin.running"
                        } else {
                            "settings.admin.standard"
                        })),
                )
                .child(toggle("run-as-admin", admin).on_click(cx.listener(
                    move |this, _, _, cx| this.save(cx, |settings| settings.run_as_admin = !admin),
                ))),
        )
        .into_any_element()];
        if admin && !elevated {
            entries.push(
                div()
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        xs(AMBER_400)
                            .flex_1()
                            .min_w_0()
                            .child(t("settings.admin.restartHint")),
                    )
                    .child(
                        button(
                            "restart-as-admin",
                            t("settings.admin.restartAsAdmin"),
                            Tone::Primary,
                            true,
                        )
                        .on_click(|_, _, _| platform::restart_as_admin()),
                    )
                    .into_any_element(),
            );
        }
        if admin && elevated && settings.autostart {
            entries.push(
                xs(AMBER_400)
                    .py_3()
                    .child(t("settings.admin.autostartNote"))
                    .into_any_element(),
            );
        }
        card(None, None, entries)
    }

    fn record(
        &mut self,
        settings: &config::Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use config::ImageFormat::*;
        let formats = [Png, Jpg, Webp, Avif, Bmp];
        let names: Vec<SharedString> = formats
            .iter()
            .map(|format| format.extension().to_ascii_uppercase().into())
            .collect();
        let selected = formats
            .iter()
            .position(|format| format.extension() == settings.format.extension())
            .unwrap_or_default();
        let mut entries = vec![row(
            t("settings.record.format"),
            Some(t("settings.record.formatHint")),
        )
        .child(div().w(px(120.)).flex_shrink_0().child(select(
            "format",
            &names,
            selected,
            self.format_open,
            window,
            cx,
            |this, open, _| this.format_open = open,
            move |this, index, _, cx| {
                let format = formats[index].clone();
                this.save(cx, |settings| settings.format = format);
                redraw_soon(cx);
            },
        )))
        .into_any_element()];
        if matches!(settings.format, Jpg) {
            let quality = self.quality.read(cx).value().end().round() as u8;
            entries.push(
                row(t("settings.record.jpgQuality"), None)
                    .child(
                        controls()
                            .child(
                                div().w(px(160.)).child(
                                    Slider::new(&self.quality)
                                        .bg(rgb(accent().base))
                                        .text_color(white()),
                                ),
                            )
                            .child(
                                sm(STONE_300)
                                    .w(px(40.))
                                    .flex()
                                    .justify_end()
                                    .child(format!("{quality}%")),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let folder = self.inputs.get(
            "screenshots-folder",
            &settings.screenshots_dir,
            t("settings.record.folderPlaceholder"),
            Kind::Line,
            window,
            cx,
            |this: &mut Self, value, cx| {
                this.save_later(cx, "screenshots_dir", move |settings| {
                    settings.screenshots_dir = value
                })
            },
        );
        self.inputs
            .show("screenshots-folder", &settings.screenshots_dir, window, cx);
        let directory = settings.resolved_screenshots_dir();
        let browse = button(
            "browse-folder",
            t("settings.record.browse"),
            Tone::Default,
            true,
        )
        .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx)));
        let open = button(
            "open-folder",
            t("settings.record.open"),
            Tone::Default,
            true,
        )
        .on_click(move |_, _, cx| {
            if std::fs::create_dir_all(&directory).is_ok() {
                cx.open_with_system(&directory);
            }
        });
        entries.push(
            div()
                .py_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(sm(STONE_200).child(t("settings.record.folder")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(field(&folder).flex_1().min_w_0())
                        .child(browse)
                        .child(open),
                )
                .into_any_element(),
        );
        vec![card(None, None, entries).into_any_element()]
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = selection.await else {
                return;
            };
            if let Some(folder) = paths.first() {
                let folder = folder.to_string_lossy().into_owned();
                let _ = this.update(cx, |this, cx| {
                    this.save(cx, |settings| settings.screenshots_dir = folder)
                });
            }
        })
        .detach();
    }
}

/// The slider needs a second frame to place its thumb.
fn redraw_soon<V: 'static>(cx: &mut Context<V>) {
    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
        let _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

fn choose_language(code: &'static str, cx: &mut App) {
    if let Err(error) = application::change_settings(cx, |settings| settings.language = code.into())
    {
        log::warn!("{error}");
    }
}

fn language_switch(selected: &str) -> Div {
    let choices = [("tr", "Türkçe"), ("en", "English")].map(|(code, name)| {
        segment(code, selected == code)
            .child(name)
            .on_click(move |_, _, cx| choose_language(code, cx))
    });
    track().children(choices)
}

fn accent_choice() -> Div {
    let chosen = accent().key;
    let swatches = crate::ui::ACCENTS.iter().map(|choice| {
        let key = choice.key;
        div()
            .id(key)
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .border_2()
            .map(|ring| {
                if key == chosen {
                    ring.border_color(rgb(0xffffff))
                } else {
                    ring.border_color(rgba(0xffffff00))
                        .hover(|style| style.border_color(rgba(0xffffff66)))
                }
            })
            .child(div().size(px(18.)).rounded_full().bg(rgb(choice.bright)))
            .on_click(move |_, _, cx| {
                if let Err(error) = crate::write_setting("accent", key.into()) {
                    log::warn!("{error}");
                }
                crate::ui::set_accent(key, cx);
                cx.refresh_windows();
            })
    });
    div().flex_shrink_0().flex().gap(px(6.)).children(swatches)
}

pub fn language_choice(selected: &str) -> Div {
    let rows = [("en", "English"), ("tr", "Türkçe")].map(|(code, name)| {
        div()
            .id(code)
            .flex()
            .items_center()
            .gap_3()
            .py_3()
            .cursor_pointer()
            .child(radio(selected == code))
            .child(sm(STONE_200).child(name))
            .on_click(move |_, _, cx| choose_language(code, cx))
    });
    div().flex().flex_col().children(rows)
}

impl EventEmitter<Event> for SettingsView {}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = current_config();
        let page = self.page;
        let cards = match page {
            Page::General => self.general(&settings, cx),
            Page::Shortcuts => vec![self.shortcuts.clone().into_any_element()],
            Page::Record => self.record(&settings, window, cx),
            Page::Drive => self.drive_page(&settings, window, cx),
            Page::Link => vec![self.links.clone().into_any_element()],
            Page::About => self.about_page(&settings, cx),
        };
        let content = div()
            .id(("settings-page", page as usize))
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .child(
                div().w_full().flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(680.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .px_4()
                        .pb_6()
                        .child(
                            div()
                                .text_size(px(24.))
                                .font_weight(FontWeight::BOLD)
                                .child(page.title()),
                        )
                        .children(cards)
                        .children(self.error.clone().map(|error| xs(RED_400).child(error))),
                ),
            );
        let test = LinkEditor::test_dialog(&self.links, cx);
        let confirm = self.about_dialogs();
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family("Manrope")
            .line_height(relative(1.5))
            .bg(glass::backdrop())
            .text_color(rgb(STONE_100))
            .when(cfg!(any(windows, target_os = "macos")), |root| {
                root.child(titlebar("Shotcove".into(), true, true))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.nav(cx))
                    .child(content),
            )
            .children(test)
            .children(confirm)
    }
}
