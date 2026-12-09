use crate::{application, drive::DriveClient, engine, i18n::t, Gallery};
use base64::Engine as _;
use gpui::*;
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Reloads the gallery on file changes and queues uploads.
pub fn watch_folder(gallery: &mut Gallery, cx: &mut Context<Gallery>) {
    gallery.watcher = None;
    let folder = gallery.folder.clone();
    let _ = std::fs::create_dir_all(&folder);
    let (changes, events) = async_channel::unbounded::<Event>();
    let Ok(mut watcher) = notify::recommended_watcher(move |result: notify::Result<Event>| {
        if let Ok(event) = result {
            let _ = changes.try_send(event);
        }
    }) else {
        return;
    };
    if watcher.watch(&folder, RecursiveMode::NonRecursive).is_err() {
        return;
    }
    gallery.watcher = Some(watcher);
    cx.spawn(async move |this, cx| {
        while let Ok(event) = events.recv().await {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let batch = std::iter::once(event).chain(std::iter::from_fn(|| events.try_recv().ok()));
            let mut paths = HashSet::new();
            let mut changed = false;
            for event in batch {
                if matches!(event.kind, EventKind::Access(_) | EventKind::Other) {
                    continue;
                }
                for path in event.paths {
                    if engine::is_image(&path) {
                        changed = true;
                        if path.is_file() {
                            paths.insert(path);
                        }
                    }
                }
            }
            if !changed {
                continue;
            }
            if !paths.is_empty() {
                // Let the writer finish.
                let timer = cx.background_executor().timer(Duration::from_secs(5));
                cx.background_executor()
                    .spawn(async move {
                        timer.await;
                        engine::enqueue(paths.into_iter().collect());
                    })
                    .detach();
            }
            if this
                .update(cx, |view, cx| {
                    view.refresh();
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

pub fn follow_engine(cx: &mut Context<Gallery>) {
    let changes = engine::changes();
    cx.spawn(async move |this, cx| {
        while changes.recv().await.is_ok() {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            if this
                .update(cx, |view, cx| {
                    let error = view.error.take();
                    view.refresh();
                    view.error = view.error.take().or(error);
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

impl Gallery {
    pub fn list_drive(&mut self, cx: &mut Context<Self>) {
        if !self.view.drive_connected || self.cloud_busy || engine::store_screenshots() {
            return;
        }
        self.cloud_busy = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { engine::runtime().block_on(engine::list_drive()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.cloud_busy = false;
                match result {
                    Ok((files, quota)) => {
                        this.view.drive_files = files;
                        this.view.drive_quota = quota;
                        this.view.drive_loaded = true;
                    }
                    Err(error) => {
                        // Offline: use the cached listing.
                        this.view.drive_files = engine::cached_list();
                        this.view.drive_loaded = true;
                        this.toast(
                            format!("{} {error:#}", t("gallery.toast.listFailed")),
                            true,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Sync Now
    pub fn sync_drive(&mut self, cx: &mut Context<Self>) {
        engine::scan();
        engine::runtime().spawn(async {
            if let Err(error) = engine::sync_metadata_and_icons().await {
                log::warn!("metadata and icon sync: {error:#}");
            }
        });
        self.list_drive(cx);
        cx.notify();
    }
}

// Account

/// Account details shown in the UI.
#[derive(Clone, Default)]
pub struct Account {
    pub connected: bool,
    pub email: Option<String>,
    pub name: Option<String>,
    pub photo: Option<Arc<Image>>,
}

pub fn account() -> Account {
    let drive = engine::drive();
    Account {
        connected: drive.is_connected(),
        email: drive.account_email(),
        name: drive.account_name(),
        photo: drive.account_photo().and_then(|url| photo(&url)),
    }
}

/// A `data:` URL.
fn photo(url: &str) -> Option<Arc<Image>> {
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
}

/// Pending sign-in, kept for cancelling.
static SIGN_IN: Mutex<Option<Arc<DriveClient>>> = Mutex::new(None);

pub fn signing_in() -> bool {
    SIGN_IN.lock().unwrap().is_some()
}

pub fn cancel_sign_in() {
    if let Some(client) = SIGN_IN.lock().unwrap().as_ref() {
        client.cancel_authorize();
    }
}

/// Browser sign-in, then sync. The error is empty if cancelled.
pub fn sign_in(login_hint: Option<String>, cx: &mut App) -> Task<Result<(), String>> {
    // The token store is machine-wide.
    if engine::sandbox().is_some() {
        return Task::ready(Err("Sign-in is disabled in a trial run".into()));
    }
    let client = {
        let mut slot = SIGN_IN.lock().unwrap();
        if slot.is_some() {
            return Task::ready(Err(String::new()));
        }
        let directory = match engine::directory() {
            Ok(directory) => directory,
            Err(error) => return Task::ready(Err(error.to_string())),
        };
        let client = Arc::new(DriveClient::new(directory));
        *slot = Some(client.clone());
        client
    };
    let (open_url, urls) = async_channel::bounded::<String>(1);
    cx.spawn(async move |cx| {
        if let Ok(url) = urls.recv().await {
            let _ = cx.update(|cx| cx.open_url(&url));
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let settings = crate::current_config();
                engine::runtime().block_on(client.authorize(
                    settings.effective_google_client_id(),
                    settings.effective_google_client_secret(),
                    login_hint.as_deref(),
                    move |url| {
                        let _ = open_url.try_send(url);
                    },
                ))
            })
            .await;
        *SIGN_IN.lock().unwrap() = None;
        match result {
            Ok(_) => {
                let _ = cx.update(|cx| {
                    engine::connected_now();
                    account_changed(cx);
                });
                Ok(())
            }
            Err(error) => {
                let message = format!("{error:#}");
                Err(if message.contains("cancelled") {
                    String::new()
                } else {
                    message
                })
            }
        }
    })
}

pub fn disconnect(cx: &mut App) {
    // The token store is machine-wide.
    if engine::sandbox().is_some() {
        return;
    }
    engine::drive().disconnect();
    engine::reload_drive();
    account_changed(cx);
}

/// Refreshes after signing in or out.
fn account_changed(cx: &mut App) {
    application::with_gallery(cx, |gallery, _, cx| {
        gallery.view.reload();
        gallery.view.drive_files = engine::cached_list();
        gallery.view.drive_loaded = false;
        gallery.view.drive_quota = None;
        gallery.list_drive(cx);
        cx.notify();
    });
    cx.refresh_windows();
}

// Folders

#[derive(Clone)]
pub struct Folder {
    pub name: String,
    pub empty: bool,
    pub is_shotcove: bool,
}

/// Whether the name matches our screenshot naming.
fn is_shotcove_filename(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    let bytes = stem.as_bytes();
    bytes.len() >= 19
        && bytes[..19]
            .iter()
            .enumerate()
            .all(|(index, &byte)| match index {
                4 | 7 | 13 | 16 => byte == b'-',
                10 => byte == b'_',
                _ => byte.is_ascii_digit(),
            })
}

/// Blocking. Folders at the Drive root.
pub fn folders() -> Result<Vec<Folder>, String> {
    let drive = engine::drive();
    if !drive.is_connected() {
        return Err("Drive not connected".into());
    }
    let settings = crate::current_config();
    let (id, secret) = (
        settings.effective_google_client_id(),
        settings.effective_google_client_secret(),
    );
    engine::runtime().block_on(async {
        let found = drive
            .list_root_folders(id, secret)
            .await
            .map_err(|error| format!("{error:#}"))?;
        let mut folders = Vec::new();
        for (folder, name) in found {
            let files = drive
                .list_folder_file_names(id, secret, &folder, 20)
                .await
                .unwrap_or_default();
            folders.push(Folder {
                name,
                empty: files.is_empty(),
                is_shotcove: files.iter().any(|file| is_shotcove_filename(file)),
            });
        }
        Ok(folders)
    })
}

#[cfg(test)]
mod tests {
    use super::is_shotcove_filename;

    #[test]
    fn screenshot_names_mark_a_backup_folder() {
        assert!(is_shotcove_filename("2026-06-11_16-36-58.png"));
        assert!(is_shotcove_filename("2026-06-11_16-36-58_2.jpg"));
        assert!(!is_shotcove_filename("holiday.png"));
        assert!(!is_shotcove_filename("2026-06-11 16-36-58.png"));
    }
}
