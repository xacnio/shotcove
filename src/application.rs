//! Saving settings and applying their effects, startup, and the gallery dialogs.

mod dialogs;
mod onboarding;
mod overlays;
pub mod platform;
#[cfg(all(debug_assertions, windows))]
pub mod store_screenshots;
pub mod updates;

pub use dialogs::{download_progress, DocModal, Document, WhatsNew};

use crate::{cloud, config, current_config, engine, i18n, settings_path, Gallery};
use gpui::*;
use overlays::Overlays;
use serde_json::Value;
use std::{collections::HashMap, path::Path, time::Duration};

/// A string without a translation.
pub fn local(english: &'static str, turkish: &'static str) -> SharedString {
    if i18n::language() == "tr" {
        turkish.into()
    } else {
        english.into()
    }
}

// Settings

/// What a settings change affects.
#[derive(Default, PartialEq, Debug)]
struct Changes {
    language: bool,
    shortcuts: bool,
    autostart: bool,
    admin: bool,
    folder: bool,
    drive_folder: bool,
}

impl Changes {
    fn between(old: &config::Settings, new: &config::Settings) -> Self {
        let (before, after) = (
            serde_json::to_value(old).unwrap_or_default(),
            serde_json::to_value(new).unwrap_or_default(),
        );
        let differs = |key: &str| before[key] != after[key];
        Self {
            language: differs("language"),
            shortcuts: [
                "hotkeys_enabled",
                "shortcuts",
                "printscreen_enabled",
                "printscreen_actions",
                "printscreen_multi_monitor",
                "printscreen_bg_template",
            ]
            .iter()
            .any(|key| differs(key)),
            autostart: differs("autostart"),
            admin: differs("run_as_admin"),
            folder: old.resolved_screenshots_dir() != new.resolved_screenshots_dir(),
            drive_folder: differs("drive_folder_name"),
        }
    }
}

/// Applies `change` to the settings file, keeping keys this build does not know.
fn write_changes(
    path: &Path,
    change: impl FnOnce(&mut config::Settings),
) -> Result<(config::Settings, config::Settings), String> {
    let mut stored: serde_json::Map<String, Value> = match std::fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|error| format!("Invalid settings file: {error}"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(error.to_string()),
    };
    // An unreadable file must not be overwritten with defaults.
    let old: config::Settings = if stored.is_empty() {
        Default::default()
    } else {
        serde_json::from_value(Value::Object(stored.clone()))
            .map_err(|error| format!("Invalid settings file: {error}"))?
    };
    let mut new = old.clone();
    change(&mut new);
    if let Value::Object(fields) = serde_json::to_value(&new).map_err(|error| error.to_string())? {
        stored.extend(fields);
    }
    let parent = path.parent().ok_or("Cannot locate settings directory")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    serde_json::to_writer_pretty(temporary.as_file_mut(), &stored)
        .map_err(|error| error.to_string())?;
    temporary.persist(path).map_err(|error| error.to_string())?;
    Ok((old, new))
}

/// Saves a change and applies it.
pub fn change_settings(
    cx: &mut App,
    change: impl FnOnce(&mut config::Settings),
) -> Result<(), String> {
    let path = settings_path().ok_or("Cannot locate settings directory")?;
    let (old, new) = write_changes(&path, change)
        .map_err(|error| format!("{}{error}", i18n::t("settings.saveError")))?;
    let changes = Changes::between(&old, &new);
    // The caller may be inside a gallery update.
    cx.defer(move |cx| apply(changes, new, cx));
    Ok(())
}

/// The latest waiting change of each text field.
#[derive(Default)]
struct Delayed(HashMap<String, u64>);

impl Global for Delayed {}

/// Debounced, so a half-typed value is not used.
pub fn change_settings_later(
    cx: &mut App,
    key: impl Into<String>,
    change: impl FnOnce(&mut config::Settings) + 'static,
) {
    let key: String = key.into();
    let turn = {
        let delayed = cx.default_global::<Delayed>();
        let turn = delayed.0.entry(key.clone()).or_default();
        *turn += 1;
        *turn
    };
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        let _ = cx.update(|cx| {
            if cx.default_global::<Delayed>().0.get(&key) == Some(&turn) {
                if let Err(error) = change_settings(cx, change) {
                    log::warn!("{error}");
                }
            }
        });
    })
    .detach();
}

fn apply(changes: Changes, settings: config::Settings, cx: &mut App) {
    if changes.language {
        i18n::set_language(&settings.language);
    }
    if changes.autostart || changes.admin {
        apply_startup(&settings, changes.admin);
    }
    if changes.drive_folder {
        forget_drive_folder();
    }
    with_gallery(cx, |gallery, _, cx| {
        if changes.shortcuts {
            gallery.reload_shortcuts();
        } else if changes.language {
            crate::desktop::refresh_menu();
        }
        if changes.folder {
            gallery.refresh();
            cloud::watch_folder(gallery, cx);
        }
        gallery.view.reload();
        if changes.drive_folder {
            gallery.view.drive_files.clear();
            gallery.view.drive_loaded = false;
            gallery.list_drive(cx);
        }
        cx.notify();
    });
    if changes.folder || changes.drive_folder {
        engine::scan();
    }
    if changes.drive_folder {
        engine::runtime().spawn(async {
            let _ = engine::sync_metadata_and_icons().await;
        });
    }
    cx.refresh_windows();
}

/// The registry entry, or the elevated logon task in administrator mode.
fn apply_startup(settings: &config::Settings, admin_changed: bool) {
    if admin_changed {
        platform::update_start_menu_shortcut(settings.run_as_admin);
    }
    if settings.run_as_admin {
        if let Err(error) = platform::set_autostart(false) {
            log::warn!("{error}");
        }
        if settings.autostart && platform::is_elevated() {
            if let Err(error) = platform::create_admin_autostart() {
                log::warn!("failed to create the admin autostart task: {error}");
            }
        } else if !settings.autostart {
            platform::remove_admin_autostart();
        }
    } else {
        platform::remove_admin_autostart();
        if let Err(error) = platform::set_autostart(settings.autostart) {
            log::warn!("failed to set autostart: {error}");
        }
    }
}

/// State of the previous Drive folder is stale.
fn forget_drive_folder() {
    let drive = engine::drive();
    drive.clear_folder_id();
    drive.clear_cache();
    if let Ok(directory) = engine::directory() {
        let _ = std::fs::remove_file(directory.join("uploaded.json"));
        let _ = std::fs::remove_file(directory.join("cache").join("drive_list.json"));
    }
}

/// Stores the background template of a shortcut or of PrintScreen.
pub fn save_bg_template(
    cx: &mut App,
    slot_id: &str,
    template: config::BgTemplate,
) -> Result<(), String> {
    change_settings(cx, |settings| {
        if slot_id == "printscreen" {
            settings.printscreen_bg_template = Some(template);
        } else if let Some(slot) = settings
            .shortcuts
            .iter_mut()
            .find(|slot| slot.id == slot_id)
        {
            slot.bg_template = Some(template);
        }
    })
}

/// Opens the editor to design a custom background.
pub fn edit_bg_template(slot_id: &str, cx: &mut App) {
    crate::editor::open_editor_for_template(slot_id, cx);
}

/// Persists the one-time fixups of `config::load`.
pub fn migrate_settings() {
    let Some(path) = settings_path() else {
        return;
    };
    migrate_file(&path);
}

fn migrate_file(path: &Path) {
    let Some(stored) = std::fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<config::Settings>(&data).ok())
    else {
        return;
    };
    let Some(directory) = path.parent() else {
        return;
    };
    let migrated = config::load(directory);
    if serde_json::to_value(&stored).ok() != serde_json::to_value(&migrated).ok() {
        if let Err(error) = write_changes(path, |settings| *settings = migrated) {
            log::warn!("cannot migrate the settings: {error}");
        }
    }
}

// Gallery

struct Handle {
    gallery: WeakEntity<Gallery>,
    window: AnyWindowHandle,
    overlays: Entity<Overlays>,
}

impl Global for Handle {}

/// Registers the main window.
pub fn init(gallery: WeakEntity<Gallery>, window: &mut Window, cx: &mut App) {
    let overlays = cx.new(|_| Overlays::default());
    cx.set_global(Handle {
        gallery,
        window: window.window_handle(),
        overlays,
    });
}

/// Runs `action` on the gallery. Not usable from inside a gallery update.
pub fn with_gallery(
    cx: &mut App,
    action: impl FnOnce(&mut Gallery, &mut Window, &mut Context<Gallery>),
) {
    let Some((gallery, window)) = cx
        .try_global::<Handle>()
        .map(|handle| (handle.gallery.clone(), handle.window))
    else {
        return;
    };
    let _ = window.update(cx, |_, window, cx| {
        let _ = gallery.update(cx, |gallery, cx| action(gallery, window, cx));
    });
}

/// Dialogs to lay over the gallery, if any.
pub fn overlay(cx: &App) -> Option<AnyView> {
    let overlays = &cx.try_global::<Handle>()?.overlays;
    overlays.read(cx).visible().then(|| overlays.clone().into())
}

fn overlays(cx: &mut App, action: impl FnOnce(&mut Overlays, &mut Context<Overlays>)) {
    if let Some(overlays) = cx
        .try_global::<Handle>()
        .map(|handle| handle.overlays.clone())
    {
        overlays.update(cx, action);
        cx.refresh_windows();
    }
}

/// Shows pending dialogs once the gallery is visible.
pub fn gallery_shown(cx: &mut App) {
    cx.defer(|cx| overlays(cx, |overlays, cx| overlays.opened(cx)));
}

pub fn show_onboarding(cx: &mut App) {
    cx.defer(|cx| {
        with_gallery(cx, |_, window, cx| crate::ui::reveal(window, cx));
        overlays(cx, |overlays, cx| overlays.onboard(cx));
    });
}

// Startup

/// Platform setup: names, startup entries and the update check.
pub fn startup(gallery_visible: bool, cx: &mut App) {
    platform::register_application_id();
    let settings = current_config();
    // The Store shortcut cannot carry a "run as administrator" flag, so ask here.
    if !cfg!(debug_assertions)
        && platform::is_packaged()
        && settings.run_as_admin
        && !platform::is_elevated()
    {
        platform::restart_as_admin();
    }
    // A development build must not take over the installed startup entry.
    if !cfg!(debug_assertions) && !platform::is_build_output() {
        platform::update_start_menu_shortcut(settings.run_as_admin);
        if settings.run_as_admin && platform::is_elevated() {
            let _ = platform::set_autostart(false);
            if settings.autostart {
                if let Err(error) = platform::create_admin_autostart() {
                    log::warn!("failed to create the admin autostart task: {error}");
                }
            }
        } else if settings.autostart && !settings.run_as_admin {
            let _ = platform::set_autostart(true);
        }
    }
    if settings.auto_update && !platform::is_packaged() {
        cx.spawn(async move |cx| {
            let found = cx
                .background_executor()
                .spawn(async { updates::check() })
                .await;
            if let Ok(Some(update)) = found {
                let _ = cx.update(|cx| overlays(cx, |overlays, cx| overlays.update_found(cx)));
                // No window to report in.
                if !gallery_visible {
                    crate::pipeline::notify(&format!(
                        "{}: v{}. {}",
                        local("Update available", "Güncelleme mevcut"),
                        update.version,
                        local(
                            "Open Shotcove from the tray to install.",
                            "Yüklemek için Shotcove'u sistem tepsisinden açın."
                        ),
                    ));
                }
            }
        })
        .detach();
    }
    if gallery_visible {
        gallery_shown(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` also exports a `test` macro.
    use core::prelude::v1::test;

    #[test]
    fn saving_keeps_unknown_keys_and_reports_what_changed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, r#"{"future_option": 7, "language": "en"}"#).unwrap();
        let (old, new) = write_changes(&path, |settings| {
            settings.language = "tr".into();
            settings.autostart = true;
        })
        .unwrap();
        assert_eq!(
            Changes::between(&old, &new),
            Changes {
                language: true,
                autostart: true,
                ..Default::default()
            }
        );
        let stored: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["future_option"], 7);
        assert_eq!(stored["language"], "tr");
        let (old, new) = write_changes(&path, |settings| {
            settings.shortcuts[0].label = "Mine".into();
            settings.drive_folder_name = "Other".into();
        })
        .unwrap();
        let changes = Changes::between(&old, &new);
        assert!(changes.shortcuts && changes.drive_folder && !changes.folder);
    }

    #[test]
    fn a_broken_settings_file_is_not_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(&path, "{ broken").unwrap();
        assert!(write_changes(&path, |_| {}).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
    }

    #[test]
    fn migrations_are_written_back() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let mut settings = config::Settings::default();
        settings.shortcuts[1].icon = None;
        std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
        migrate_file(&path);
        let stored: config::Settings =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored.shortcuts[1].icon.as_deref(), Some("link"));
    }
}
