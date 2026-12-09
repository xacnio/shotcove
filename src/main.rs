#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::{prelude::*, *};
use std::{fs, path::PathBuf};
mod application;
mod backend;
mod background;
mod cloud;
mod crop;
mod desktop;
mod editor;
mod gallery_ui;
mod i18n;
mod overlay;
mod popup;
mod settings_ui;
mod shot;
mod thumbnail;
#[cfg(any(windows, target_os = "macos"))]
mod tray_menu;
mod ui;
mod window_state;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "macos")]
use backend::capture_macos;
use backend::{
    capture, config, direct_link, drive, engine, icon_cache, library, meta, pipeline, tag,
    timestamp, transfers,
};

#[derive(Clone, Copy)]
enum Capture {
    Current,
    All,
    Area(bool),
}

/// Monitor position, size and scale.
#[derive(Clone)]
pub struct MonitorInfo {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f32,
}

#[derive(Clone, Default)]
struct CaptureActions {
    list: Vec<config::ShortcutAction>,
    background: Option<config::BgTemplate>,
}

impl CaptureActions {
    fn new(actions: &[config::ShortcutAction], background: Option<config::BgTemplate>) -> Self {
        Self {
            list: actions.to_vec(),
            background,
        }
    }

    fn edit(&self) -> bool {
        self.list.contains(&config::ShortcutAction::OpenEditor)
    }
}

/// Caches app icons for the sidebar.
fn cache_icons(windows: Vec<(String, u32)>) {
    std::thread::spawn(move || {
        let Ok(directory) = engine::directory() else {
            return;
        };
        let cache = icon_cache::IconCache::new(&directory);
        for (app, window) in windows {
            cache.cache_from_hwnd(&app, window);
        }
    });
}

fn visible_apps(windows: &[capture::WinInfo]) -> Vec<(String, u32)> {
    windows
        .iter()
        .filter(|window| window.w > 100 && window.h > 100)
        .map(|window| (window.app.clone(), window.id))
        .collect()
}

struct Gallery {
    folder: PathBuf,
    images: Vec<PathBuf>,
    error: Option<String>,
    notice: Option<String>,
    capturing: bool,
    cloud_busy: bool,
    view: gallery_ui::View,
    shortcuts: Option<desktop::Shortcuts>,
    preview: Option<gallery_ui::Preview>,
    settings: Option<(Entity<settings_ui::SettingsView>, Subscription)>,
    items: gallery_ui::ItemState,
    show_free_up: bool,
    show_drive_panel: bool,
    transfer_history_tab: bool,
    popup: Option<WindowHandle<popup::Popup>>,
    #[cfg(any(windows, target_os = "macos"))]
    tray_menu: Option<WindowHandle<tray_menu::TrayMenu>>,
    watcher: Option<notify::RecommendedWatcher>,
}

impl Gallery {
    fn load() -> Self {
        Self::load_folder(screenshots_folder())
    }

    fn load_folder(folder: PathBuf) -> Self {
        let (mut images, error) = match fs::read_dir(&folder) {
            Ok(entries) => (
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.is_file()
                            && path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                                matches!(
                                    e.to_ascii_lowercase().as_str(),
                                    "png" | "jpg" | "jpeg" | "webp" | "bmp" | "avif"
                                )
                            })
                    })
                    .collect::<Vec<_>>(),
                None,
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        };
        images.sort_by_key(|path| {
            std::cmp::Reverse(fs::metadata(path).and_then(|m| m.modified()).ok())
        });
        Self {
            folder,
            images,
            error,
            notice: None,
            capturing: false,
            cloud_busy: false,
            view: gallery_ui::View::default(),
            shortcuts: None,
            preview: None,
            settings: None,
            items: Default::default(),
            show_free_up: false,
            show_drive_panel: false,
            transfer_history_tab: false,
            popup: None,
            #[cfg(any(windows, target_os = "macos"))]
            tray_menu: None,
            watcher: None,
        }
    }

    fn open_editor(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match thumbnail::decode(path) {
            Ok(image) => {
                let mut shot = shot::Shot::from(image.to_rgba8());
                shot.meta.capture = pipeline::CaptureMeta::of(path);
                let name = path.file_name().and_then(|name| name.to_str());
                if let Err(error) = editor::open_window(shot, name.map(str::to_owned), cx) {
                    self.error = Some(format!("Cannot open editor: {error}"));
                    cx.notify();
                }
            }
            Err(error) => {
                self.error = Some(format!("Cannot open image: {error}"));
                cx.notify();
            }
        }
    }

    fn open_shot(&mut self, shot: shot::Shot, cx: &mut Context<Self>) {
        if let Err(error) = editor::open_window(shot, None, cx) {
            self.error = Some(format!("Cannot open editor: {error}"));
            cx.notify();
        }
    }

    fn refresh(&mut self) {
        let fresh = Self::load();
        self.images = fresh.images;
        self.folder = fresh.folder;
        self.error = fresh.error;
        self.view.reload();
    }

    fn choose_window(
        &mut self,
        multi_monitor: bool,
        actions: CaptureActions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.capturing {
            return;
        }
        self.capturing = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    // Read before our windows take focus.
                    let meta = pipeline::CaptureMeta::foreground();
                    let targets = capture::list_windows();
                    cache_icons(visible_apps(&targets));
                    shot::screens(multi_monitor).map(|screens| (screens, targets, meta))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((screens, targets, meta)) => {
                        this.select(screens, Some(targets), actions, meta, window, cx)
                    }
                    Err(error) => {
                        this.capturing = false;
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn capture(
        &mut self,
        mode: Capture,
        actions: CaptureActions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.capturing {
            return;
        }
        self.capturing = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        enum Captured {
            Screens(Vec<shot::Screen>),
            Shot(shot::Shot),
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let meta = pipeline::CaptureMeta::foreground();
                    cache_icons(visible_apps(&capture::list_windows()));
                    let captured = match mode {
                        Capture::Area(multi) => shot::screens(multi).map(Captured::Screens),
                        Capture::All => shot::fullscreen(true).map(Captured::Shot),
                        Capture::Current => shot::fullscreen(false).map(Captured::Shot),
                    };
                    captured.map(|captured| (captured, meta))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((Captured::Screens(screens), meta)) => {
                        this.select(screens, None, actions, meta, window, cx)
                    }
                    Ok((Captured::Shot(mut shot), meta)) => {
                        this.capturing = false;
                        shot.meta.capture = meta;
                        this.finish_capture(shot, actions, cx);
                    }
                    Err(error) => {
                        this.capturing = false;
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// No new capture until the overlays close.
    fn select(
        &mut self,
        screens: Vec<shot::Screen>,
        targets: Option<Vec<capture::WinInfo>>,
        actions: CaptureActions,
        meta: pipeline::CaptureMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gallery = cx.weak_entity();
        let handle = window.window_handle();
        let opened = overlay::open(screens, targets, cx, move |pick, cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = gallery.update(cx, |gallery, cx| match pick {
                    Some(pick) => gallery.picked(pick, actions.clone(), meta.clone(), window, cx),
                    None => gallery.capturing = false,
                });
            });
        });
        if let Err(error) = opened {
            self.capturing = false;
            self.error = Some(format!("Cannot open the selection overlay: {error}"));
        }
    }

    fn picked(
        &mut self,
        pick: overlay::Pick,
        actions: CaptureActions,
        meta: pipeline::CaptureMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let overlay::Pick::Area(image) = pick {
            self.capturing = false;
            let mut shot = shot::Shot::from(image);
            shot.meta.capture = meta;
            self.finish_capture(shot, actions, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            // Wait for the overlays to disappear.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut meta = meta;
                    let shot = match pick {
                        overlay::Pick::Area(image) => Ok(shot::Shot::from(image)),
                        overlay::Pick::LiveArea {
                            monitor,
                            rect: [x, y, w, h],
                        } => shot::monitor_image(&monitor).map(|image| {
                            image::imageops::crop_imm(&image, x, y, w, h)
                                .to_image()
                                .into()
                        }),
                        overlay::Pick::Window { window, monitor } => {
                            // Use the picked window's name.
                            meta.title = Some(window.title.clone()).filter(|t| !t.is_empty());
                            meta.app = Some(window.app.clone()).filter(|a| !a.is_empty());
                            capture::capture_window_raw(&window, monitor.x, monitor.y)
                                .map(|image| shot::Shot {
                                    image,
                                    meta: shot::Meta {
                                        is_window: true,
                                        ..Default::default()
                                    },
                                })
                                .map_err(|error| format!("Cannot capture window: {error}"))
                        }
                    };
                    shot.map(|mut shot| {
                        shot.meta.capture = meta;
                        shot
                    })
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.capturing = false;
                match result {
                    Ok(shot) => this.finish_capture(shot, actions, cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_capture(
        &mut self,
        mut shot: shot::Shot,
        actions: CaptureActions,
        cx: &mut Context<Self>,
    ) {
        if actions.edit() {
            shot.meta.background = actions.background;
            self.open_shot(shot, cx);
            return;
        }
        let image = match &actions.background {
            Some(template) => background::apply_background_padding(shot.image, template),
            None => shot.image,
        };
        let meta = shot.meta.capture;
        cx.background_executor()
            .spawn(async move { pipeline::run_actions(image, &actions.list, meta) })
            .detach();
        cx.notify();
    }
}

/// Primary display without the taskbar.
fn work_area(cx: &App) -> (f32, f32) {
    cx.primary_display().map_or((1280., 800.), |display| {
        let size = display.bounds().size;
        (f32::from(size.width), f32::from(size.height) - 48.)
    })
}

fn screenshots_folder() -> PathBuf {
    let custom = read_settings().and_then(|value| {
        value
            .get("screenshots_dir")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });
    custom.unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Pictures")
            .join("Shotcove")
    })
}

fn settings_path() -> Option<PathBuf> {
    if let Some(sandbox) = engine::sandbox() {
        return Some(sandbox.join("settings.json"));
    }
    #[cfg(target_os = "macos")]
    let directory = dirs::data_dir()?;
    #[cfg(not(target_os = "macos"))]
    let directory = dirs::config_dir()?;
    Some(directory.join("dev.xacnio.shotcove").join("settings.json"))
}

fn current_config() -> config::Settings {
    read_settings()
        .and_then(|settings| serde_json::from_value(settings).ok())
        .unwrap_or_default()
}

fn read_settings() -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(settings_path()?).ok()?).ok()
}

fn write_setting(key: &str, value: serde_json::Value) -> Result<(), String> {
    let path = settings_path().ok_or("Cannot locate settings directory")?;
    let mut settings: serde_json::Map<String, serde_json::Value> = match fs::read(&path) {
        Ok(data) => {
            serde_json::from_slice(&data).map_err(|e| format!("Invalid settings file: {e}"))?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(error.to_string()),
    };
    settings.insert(key.into(), value);
    let parent = path.parent().ok_or("Cannot locate settings directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(temporary.as_file_mut(), &settings).map_err(|e| e.to_string())?;
    temporary.persist(&path).map_err(|e| e.to_string())?;
    Ok(())
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = if let Some((settings, _)) = &self.settings {
            div().size_full().child(settings.clone())
        } else if self.preview.is_some() {
            let query = self.view.query(cx);
            self.collect_items(&query);
            self.render_preview(cx)
        } else {
            self.render_gallery(window, cx)
        };
        view.relative()
            .when_some(self.items.focus.clone(), |view, focus| {
                view.track_focus(&focus)
            })
            .on_key_down(cx.listener(Self::item_key))
            .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
            .children(self.item_overlays(cx))
            .children(application::overlay(cx))
    }
}

fn main() {
    #[cfg(all(debug_assertions, windows))]
    if application::store_screenshots::launch() {
        return;
    }
    application::updates::remember_executable();
    // Flags are not file paths.
    let initial_image = std::env::args_os()
        .skip(1)
        .find(|argument| !argument.to_string_lossy().starts_with("--"))
        .map(PathBuf::from);
    let autostarted =
        std::env::args_os().any(|argument| argument == application::platform::AUTOSTART_ARGUMENT);
    // Hand over to a running instance, except in the sandbox.
    let launches = if engine::sandbox().is_some() {
        None
    } else {
        match application::platform::single_instance(initial_image.as_deref()) {
            application::platform::Instance::First(launches) => launches,
            application::platform::Instance::Second => return,
        }
    };
    application::migrate_settings();
    // Wayland cannot hide or place windows, which the tray and the capture screens
    // need, so run through XWayland.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
        std::env::remove_var("WAYLAND_DISPLAY");
    }
    Application::new()
        .with_assets(gallery_ui::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            i18n::set_language(&current_config().language);
            gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
            {
                let theme = gpui_component::Theme::global_mut(cx);
                theme.font_family = "Manrope".into();
                // Used as the rem size.
                theme.font_size = ui::px(16.);
                // Windows paint their own background.
                theme.colors.popover = rgb(0x20202a).into();
                theme.colors.background = rgba(0x00000000).into();
                theme.colors.foreground = rgb(0xe3e3e3).into();
                theme.colors.border = rgb(0x222222).into();
                theme.colors.input = rgb(0x222222).into();
                theme.colors.muted_foreground = rgb(0x999999).into();
            }
            let saved_accent = read_settings()
                .and_then(|settings| Some(settings.get("accent")?.as_str()?.to_owned()));
            ui::set_accent(saved_accent.as_deref().unwrap_or_default(), cx);
            // Linux's text stack ignores the weights of a variable font.
            #[cfg(target_os = "linux")]
            let fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
                include_bytes!("../assets/fonts/Manrope-Regular.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Manrope-Medium.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Manrope-SemiBold.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Manrope-Bold.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Manrope-ExtraBold.ttf").as_slice().into(),
            ];
            #[cfg(not(target_os = "linux"))]
            let fonts = vec![std::borrow::Cow::Borrowed(
                include_bytes!("../assets/fonts/Manrope.ttf").as_slice(),
            )];
            if let Err(error) = cx.text_system().add_fonts(fonts) {
                eprintln!("Cannot load Manrope: {error}");
            }
            let (area_width, area_height) = work_area(cx);
            let (min_width, min_height) = (area_width.min(1150.), area_height.min(720.));
            let bounds = Bounds::centered(
                None,
                size(
                    px((area_width * 0.72).clamp(min_width, area_width.min(1200.))),
                    px((area_height * 0.84).clamp(min_height, area_height.min(900.))),
                ),
                cx,
            );
            // Stay in the tray only on autostart.
            let hidden = initial_image.is_none() && autostarted;
            #[cfg(target_os = "linux")]
            if engine::sandbox().is_none() {
                x11::register_desktop_entry();
            }
            let mut visible = !hidden;
            let saved = window_state::restore("main", cx);
            cx.open_window(
                WindowOptions {
                    display_id: saved.map(|(_, screen)| screen),
                    show: !hidden,
                    focus: !hidden,
                    window_bounds: Some(
                        saved.map_or(WindowBounds::Windowed(bounds), |(bounds, _)| bounds),
                    ),
                    window_min_size: Some(size(px(min_width), px(min_height))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Shotcove".into()),
                        appears_transparent: cfg!(any(windows, target_os = "macos")),
                        traffic_light_position: ui::traffic_lights(),
                    }),
                    window_decorations: ui::decorations(),
                    app_id: ui::app_id(),
                    ..Default::default()
                },
                |window, cx| {
                    let gallery = cx.new(|cx| {
                        let mut gallery = Gallery::load();
                        desktop::init(&mut gallery, window, cx);
                        gallery.view = gallery_ui::View::new(window, cx);
                        let focus = cx.focus_handle();
                        window.focus(&focus);
                        gallery.items.focus = Some(focus);
                        cloud::watch_folder(&mut gallery, cx);
                        cloud::follow_engine(cx);
                        ui::frost(window);
                        cx.observe_window_bounds(window, |_, window, _| {
                            window_state::remember("main", window)
                        })
                        .detach();
                        if !engine::store_screenshots() {
                            engine::start();
                        }
                        gallery.view.drive_files = engine::cached_list();
                        gallery.list_drive(cx);
                        if let Some(launches) = launches {
                            desktop::follow_launches(launches, window, cx);
                        }
                        gallery
                    });
                    application::init(gallery.downgrade(), window, cx);
                    // Without a tray a hidden window is unreachable.
                    if hidden && !desktop::has_tray() {
                        visible = true;
                        ui::reveal(window, cx);
                    }
                    if let Some(path) = initial_image {
                        let gallery = gallery.downgrade();
                        cx.defer(move |cx| {
                            let _ =
                                gallery.update(cx, |gallery, cx| gallery.open_editor(&path, cx));
                        });
                    }
                    cx.new(|cx| gpui_component::Root::new(gallery, window, cx))
                },
            )
            .expect("open Shotcove window");
            if visible {
                cx.activate(true);
            }
            application::startup(visible, cx);
            if !visible {
                ui::trim_memory();
            }
            #[cfg(all(debug_assertions, windows))]
            if engine::store_screenshots() {
                application::store_screenshots::run(cx);
            }
        });
}
