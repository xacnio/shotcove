use crate::{
    application,
    config::{ShortcutAction, ShortcutCapture, ShortcutSlot},
    current_config, Capture, CaptureActions, Gallery,
};
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
enum Command {
    Capture(Capture, CaptureActions),
    ChooseWindow(bool, CaptureActions),
    #[cfg(any(windows, target_os = "macos"))]
    /// Tray double click toggles the gallery.
    Toggle,
    /// Tray single click, with the icon position.
    #[cfg(any(windows, target_os = "macos"))]
    Popup(crate::ui::Anchor),
    /// Tray right click (Windows).
    #[cfg(windows)]
    ContextMenu(crate::ui::Anchor),
    /// A native tray menu entry (macOS and Linux).
    #[cfg(not(windows))]
    Menu(String),
}

fn command(slot: &ShortcutSlot) -> Command {
    let actions = CaptureActions::new(&slot.actions, slot.bg_template.clone());
    match slot.capture {
        ShortcutCapture::Area => Command::Capture(Capture::Area(slot.multi_monitor), actions),
        ShortcutCapture::Fullscreen => Command::Capture(
            if slot.multi_monitor {
                Capture::All
            } else {
                Capture::Current
            },
            actions,
        ),
        ShortcutCapture::FullscreenCurrent => Command::Capture(Capture::Current, actions),
        ShortcutCapture::Window => Command::ChooseWindow(slot.multi_monitor, actions),
    }
}

pub(crate) fn locale(language: &str) -> serde_json::Value {
    let all: serde_json::Value =
        serde_json::from_str(include_str!("../assets/locales/tray.json")).unwrap_or_default();
    all.get(language).unwrap_or(&all["en"]).clone()
}

pub(crate) fn text(locale: &serde_json::Value, key: &str) -> String {
    locale[key].as_str().unwrap_or(key).to_owned()
}

/// Short button label.
pub fn short_label(slot: &ShortcutSlot, language: &str) -> String {
    if !slot.label.trim().is_empty() {
        return slot.label.clone();
    }
    let link = slot.actions.iter().any(|action| {
        matches!(
            action,
            ShortcutAction::DirectLink | ShortcutAction::DriveLink
        )
    });
    let turkish = language == "tr";
    match slot.capture {
        _ if link && turkish => "Link al",
        _ if link => "Get link",
        ShortcutCapture::Area if turkish => "Alan seç",
        ShortcutCapture::Area => "Area",
        ShortcutCapture::Window if turkish => "Pencere",
        ShortcutCapture::Window => "Window",
        _ if turkish => "Tam ekran",
        _ => "Full screen",
    }
    .to_owned()
}

/// The shortcut's label, or "Type — Action + Action".
pub fn slot_label(slot: &ShortcutSlot, language: &str) -> String {
    if !slot.label.trim().is_empty() {
        return slot.label.clone();
    }
    let locale = locale(language);
    let capture = text(
        &locale,
        match slot.capture {
            ShortcutCapture::Area => "capture_area",
            ShortcutCapture::Window => "capture_window",
            ShortcutCapture::Fullscreen => "capture_fullscreen",
            ShortcutCapture::FullscreenCurrent => "capture_fullscreen_current",
        },
    );
    let actions: Vec<String> = slot
        .actions
        .iter()
        .map(|action| {
            let key = match action {
                ShortcutAction::OpenEditor => "action_open_editor",
                ShortcutAction::Save => "action_save",
                ShortcutAction::CopyImage => "action_copy_image",
                ShortcutAction::DirectLink => "action_direct_link",
                ShortcutAction::DriveLink => "action_drive_link",
            };
            text(&locale, key)
        })
        .collect();
    if actions.is_empty() {
        capture
    } else {
        format!("{capture} — {}", actions.join(" + "))
    }
}

impl Gallery {
    pub fn run_slot(&mut self, slot: &ShortcutSlot, window: &mut Window, cx: &mut Context<Self>) {
        run(self, command(slot), window, cx);
    }
}

fn run(gallery: &mut Gallery, command: Command, window: &mut Window, cx: &mut Context<Gallery>) {
    match command {
        Command::Capture(mode, actions) => gallery.capture(mode, actions, window, cx),
        Command::ChooseWindow(multi, actions) => {
            gallery.choose_window(multi, actions, window, cx);
        }
        #[cfg(any(windows, target_os = "macos"))]
        Command::Toggle => {
            gallery.dismiss_popup(cx);
            if crate::ui::can_dismiss(window) {
                crate::ui::hide(window, cx);
            } else {
                show(window, cx);
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        Command::Popup(icon) => {
            gallery.dismiss_tray_menu(cx);
            gallery.toggle_popup(icon, window, cx);
        }
        #[cfg(windows)]
        Command::ContextMenu(icon) => gallery.open_tray_menu(icon, window, cx),
        #[cfg(not(windows))]
        Command::Menu(id) => menu_selected(gallery, &id, window, cx),
    }
}

pub(crate) fn menu_selected(
    gallery: &mut Gallery,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Gallery>,
) {
    match id {
        "gallery" => {
            gallery.close_settings(window, cx);
            show(window, cx);
        }
        "folder" => cx.open_with_system(&gallery.folder),
        "sync_now" => {
            gallery.refresh();
            gallery.sync_drive(cx);
        }
        "hotkeys_toggle" => {
            let enabled = current_config().hotkeys_enabled;
            gallery.error =
                application::change_settings(cx, |settings| settings.hotkeys_enabled = !enabled)
                    .err();
            cx.notify();
        }
        "settings" => gallery.show_settings(window, cx),
        "quit" => cx.quit(),
        slot => {
            let slot = current_config()
                .shortcuts
                .into_iter()
                .find(|candidate| format!("slot:{}", candidate.id) == slot);
            if let Some(slot) = slot {
                gallery.run_slot(&slot, window, cx);
            }
        }
    }
}

impl Gallery {
    /// Shows the window, then the settings.
    pub fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        show(window, cx);
        self.open_settings(window, cx);
    }

    /// Updates hotkeys and the tray menu.
    pub fn reload_shortcuts(&mut self) {
        self.notice = self.shortcuts.as_mut().and_then(Shortcuts::reload);
        refresh_menu();
    }
}

pub fn has_tray() -> bool {
    TRAY.with(|tray| tray.borrow().is_some())
}

/// Brings the gallery to the screen, with whatever it has to show.
fn show(window: &mut Window, cx: &mut Context<Gallery>) {
    crate::ui::reveal(window, cx);
    application::gallery_shown(cx);
}

/// Requests from later launches.
pub fn follow_launches(
    launches: async_channel::Receiver<Option<std::path::PathBuf>>,
    window: &mut Window,
    cx: &mut Context<Gallery>,
) {
    cx.spawn_in(window, async move |gallery, cx| {
        while let Ok(file) = launches.recv().await {
            let handled = gallery.update_in(cx, |gallery, window, cx| match file {
                Some(file) => gallery.open_editor(&file, cx),
                None => show(window, cx),
            });
            if handled.is_err() {
                break;
            }
        }
    })
    .detach();
}

pub fn init(gallery: &mut Gallery, window: &mut Window, cx: &mut Context<Gallery>) {
    let (sender, receiver) = async_channel::unbounded();
    match Shortcuts::new(sender.clone()) {
        Ok(mut shortcuts) => {
            gallery.notice = shortcuts.reload();
            gallery.shortcuts = Some(shortcuts);
        }
        Err(error) => gallery.notice = Some(format!("{}: {error}", shortcuts_unavailable())),
    }
    match make_tray(sender) {
        Ok(tray) => {
            TRAY.with(|slot| *slot.borrow_mut() = Some(tray));
            window.on_window_should_close(cx, |window, cx| {
                crate::ui::hide(window, cx);
                false
            });
        }
        Err(error) => {
            let message =
                application::local("Cannot create tray icon", "Tepsi simgesi oluşturulamadı");
            gallery.error = Some(format!("{message}: {error}"));
        }
    }
    cx.spawn_in(window, async move |gallery, cx| {
        while let Ok(command) = receiver.recv().await {
            if gallery
                .update_in(cx, |gallery, window, cx| run(gallery, command, window, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    // Transfers run on other threads.
    let signals = crate::transfers::signals();
    cx.spawn(async move |gallery, cx| {
        while signals.recv().await.is_ok() {
            if gallery.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
            // Progress arrives far faster than it is worth drawing.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
        }
    })
    .detach();
}

pub struct Shortcuts {
    manager: GlobalHotKeyManager,
    registered: Vec<HotKey>,
    commands: Arc<Mutex<HashMap<u32, Command>>>,
}

impl Shortcuts {
    fn new(sender: async_channel::Sender<Command>) -> global_hotkey::Result<Self> {
        let manager = GlobalHotKeyManager::new()?;
        let commands = Arc::new(Mutex::new(HashMap::<u32, Command>::new()));
        let events = commands.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                if let Ok(commands) = events.lock() {
                    if let Some(command) = commands.get(&event.id) {
                        let _ = sender.try_send(command.clone());
                    }
                }
            }
        }));
        Ok(Self {
            manager,
            registered: Vec::new(),
            commands,
        })
    }

    pub fn reload(&mut self) -> Option<String> {
        let _ = self.manager.unregister_all(&self.registered);
        self.registered.clear();
        // The pictures must not depend on which keys other programs hold.
        if crate::engine::store_screenshots() {
            return None;
        }
        let settings = current_config();
        let mut shortcuts = Vec::new();
        if settings.hotkeys_enabled {
            for slot in &settings.shortcuts {
                if !slot.combo.is_empty() {
                    shortcuts.push((slot.combo.as_str(), command(slot)));
                }
            }
        }
        if settings.hotkeys_enabled && settings.printscreen_enabled {
            shortcuts.push((
                "PrintScreen",
                Command::Capture(
                    if settings.printscreen_multi_monitor {
                        Capture::All
                    } else {
                        Capture::Current
                    },
                    CaptureActions::new(
                        &settings.printscreen_actions,
                        settings.printscreen_bg_template.clone(),
                    ),
                ),
            ));
        }
        let mut failures = Vec::new();
        let mut commands = HashMap::new();
        for (combo, command) in shortcuts {
            match combo.parse::<HotKey>() {
                Ok(key) if self.manager.register(key).is_ok() => {
                    self.registered.push(key);
                    commands.insert(key.id(), command);
                }
                _ => failures.push(combo.to_owned()),
            }
        }
        if let Ok(mut events) = self.commands.lock() {
            *events = commands;
        }
        (!failures.is_empty())
            .then(|| format!("{}: {}", shortcuts_unavailable(), failures.join(", ")))
    }
}

fn shortcuts_unavailable() -> SharedString {
    application::local("Shortcuts unavailable", "Kısayollar kullanılamıyor")
}

#[cfg(any(windows, target_os = "macos"))]
type Tray = tray_icon::TrayIcon;
#[cfg(not(any(windows, target_os = "macos")))]
type Tray = ksni::blocking::Handle<linux::Item>;

thread_local! {
    /// The icon lives on the UI thread.
    static TRAY: std::cell::RefCell<Option<Tray>> = Default::default();
}

#[cfg(target_os = "macos")]
fn tray_menu() -> tray_icon::menu::Result<tray_icon::menu::Menu> {
    use tray_icon::menu::{
        accelerator::Accelerator, CheckMenuItem, Menu, MenuItem, PredefinedMenuItem,
    };
    let settings = current_config();
    let locale = locale(&settings.language);
    let item = |id: &str, key: &str| MenuItem::with_id(id, text(&locale, key), true, None);
    let menu = Menu::new();
    let mut slots = 0;
    for slot in settings.shortcuts.iter().filter(|slot| slot.show_in_menu) {
        menu.append(&MenuItem::with_id(
            format!("slot:{}", slot.id),
            slot_label(slot, &settings.language),
            true,
            slot.combo.parse::<Accelerator>().ok(),
        ))?;
        slots += 1;
    }
    if slots > 0 {
        menu.append(&PredefinedMenuItem::separator())?;
    }
    menu.append(&item("folder", "open_folder"))?;
    menu.append(&item("sync_now", "sync_now"))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&CheckMenuItem::with_id(
        "hotkeys_toggle",
        text(&locale, "shortcuts_enabled"),
        true,
        settings.hotkeys_enabled,
        None,
    ))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&item("gallery", "open_gallery"))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&item("settings", "settings"))?;
    menu.append(&item("quit", "quit"))?;
    Ok(menu)
}

/// Windows builds its menu on each click.
#[cfg(windows)]
pub fn refresh_menu() {}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn refresh_menu() {
    if let Some(tray) = TRAY.with(|tray| tray.borrow().clone()) {
        // The menu is read on the tray's thread, which must not stall this one.
        std::thread::spawn(move || {
            tray.update(|_| {});
        });
    }
}

/// Linux tray over the StatusNotifierItem D-Bus protocol.
#[cfg(not(any(windows, target_os = "macos")))]
mod linux {
    use super::{locale, slot_label, text, Command};
    use crate::current_config;
    use ksni::{
        menu::{CheckmarkItem, StandardItem},
        MenuItem,
    };

    pub struct Item {
        pub commands: async_channel::Sender<Command>,
        pub icon: ksni::Icon,
    }

    impl Item {
        fn choose(&self, id: &str) {
            let _ = self.commands.try_send(Command::Menu(id.to_owned()));
        }
    }

    fn entry(id: String, label: String) -> MenuItem<Item> {
        StandardItem {
            label,
            activate: Box::new(move |item: &mut Item| item.choose(&id)),
            ..Default::default()
        }
        .into()
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            crate::x11::APP_ID.into()
        }

        fn title(&self) -> String {
            "Shotcove".into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![self.icon.clone()]
        }

        fn activate(&mut self, _: i32, _: i32) {
            self.choose("gallery");
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let settings = current_config();
            let locale = locale(&settings.language);
            let item = |id: &str, key: &str| entry(id.to_owned(), text(&locale, key));
            let mut menu: Vec<MenuItem<Self>> = settings
                .shortcuts
                .iter()
                .filter(|slot| slot.show_in_menu)
                .map(|slot| {
                    entry(
                        format!("slot:{}", slot.id),
                        slot_label(slot, &settings.language),
                    )
                })
                .collect();
            if !menu.is_empty() {
                menu.push(MenuItem::Separator);
            }
            menu.push(item("folder", "open_folder"));
            menu.push(item("sync_now", "sync_now"));
            menu.push(MenuItem::Separator);
            menu.push(
                CheckmarkItem {
                    label: text(&locale, "shortcuts_enabled"),
                    checked: settings.hotkeys_enabled,
                    activate: Box::new(|item: &mut Self| item.choose("hotkeys_toggle")),
                    ..Default::default()
                }
                .into(),
            );
            menu.push(MenuItem::Separator);
            menu.push(item("gallery", "open_gallery"));
            menu.push(MenuItem::Separator);
            menu.push(item("settings", "settings"));
            menu.push(item("quit", "quit"));
            menu
        }
    }
}

/// Fails when the desktop has no tray to show the icon in.
#[cfg(not(any(windows, target_os = "macos")))]
fn make_tray(commands: async_channel::Sender<Command>) -> Result<Tray, String> {
    use ksni::blocking::TrayMethods;
    let pixels = image::load_from_memory(include_bytes!("../assets/app/32x32.png"))
        .map_err(|error| error.to_string())?
        .into_rgba8();
    let (width, height) = pixels.dimensions();
    let icon = ksni::Icon {
        width: width as i32,
        height: height as i32,
        // ARGB32 in network byte order.
        data: pixels
            .pixels()
            .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
            .collect(),
    };
    linux::Item { commands, icon }
        .spawn()
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
pub fn refresh_menu() {
    TRAY.with(|tray| {
        if let (Some(tray), Ok(menu)) = (tray.borrow().as_ref(), tray_menu()) {
            tray.set_menu(Some(Box::new(menu)));
        }
    });
}

#[cfg(any(windows, target_os = "macos"))]
fn anchor(rect: tray_icon::Rect) -> crate::ui::Anchor {
    let (left, top) = (rect.position.x as i32, rect.position.y as i32);
    crate::ui::Anchor {
        left,
        top,
        right: left + rect.size.width as i32,
        bottom: top + rect.size.height as i32,
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn make_tray(sender: async_channel::Sender<Command>) -> Result<tray_icon::TrayIcon, String> {
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let pixels = image::load_from_memory(include_bytes!("../assets/app/32x32.png"))
        .map_err(|error| error.to_string())?
        .into_rgba8();
    let (width, height) = pixels.dimensions();
    let icon =
        Icon::from_rgba(pixels.into_raw(), width, height).map_err(|error| error.to_string())?;
    let clicks = sender.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let command = match event {
            TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } => Command::Toggle,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } => Command::Popup(anchor(rect)),
            #[cfg(windows)]
            TrayIconEvent::Click {
                button: MouseButton::Right,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } => Command::ContextMenu(anchor(rect)),
            _ => return,
        };
        let _ = clicks.try_send(command);
    }));
    let builder = TrayIconBuilder::new()
        .with_menu_on_left_click(false)
        .with_tooltip("Shotcove")
        .with_icon(icon);
    #[cfg(target_os = "macos")]
    let builder = builder.with_menu(Box::new(tray_menu().map_err(|error| error.to_string())?));
    let tray = builder.build().map_err(|error| error.to_string())?;
    #[cfg(target_os = "macos")]
    tray_icon::menu::MenuEvent::set_event_handler(Some(
        move |event: tray_icon::menu::MenuEvent| {
            let _ = sender.try_send(Command::Menu(event.id().as_ref().to_owned()));
        },
    ));
    Ok(tray)
}
