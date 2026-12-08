//! Operations on screenshots.

use crate::{
    config::Settings,
    drive::{sanitize_filename, DriveClient, DriveFile},
    meta::ScreenshotMeta,
    pipeline::sidecar_path,
    settings_path,
    timestamp::parse_timestamp_from_filename,
    transfers,
};
use anyhow::{Context as _, Result};
use chrono::{DateTime, Local};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

/// A screenshot on this computer, on Drive, or both.
#[derive(Clone)]
pub struct Item {
    pub name: String,
    pub path: Option<PathBuf>,
    pub drive_id: Option<String>,
    pub drive_link: Option<String>,
    pub title: Option<String>,
    pub app: Option<String>,
    pub date: Option<DateTime<Local>>,
    /// Zero when unknown.
    pub size: u64,
    pub tags: Vec<String>,
    pub modified: Option<SystemTime>,
}

/// A file in the screenshot folder.
#[derive(Clone)]
pub struct LocalFile {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// The date in the file name (as UTC), else capture, modification or Drive time.
pub fn item_date(
    name: &str,
    captured: Option<i64>,
    modified: Option<SystemTime>,
    created: Option<&str>,
) -> Option<DateTime<Local>> {
    let at = |seconds| DateTime::from_timestamp(seconds, 0).map(|time| time.with_timezone(&Local));
    parse_timestamp_from_filename(name)
        .and_then(at)
        .or_else(|| captured.and_then(at))
        .or_else(|| modified.map(DateTime::<Local>::from))
        .or_else(|| {
            DateTime::parse_from_rfc3339(created?)
                .ok()
                .map(|time| time.with_timezone(&Local))
        })
}

/// Merges the local folder with the Drive listing.
pub fn merge(
    locals: &[LocalFile],
    drive: &[DriveFile],
    uploaded: &HashMap<String, String>,
    metadata: &HashMap<String, ScreenshotMeta>,
) -> Vec<Item> {
    struct Entry {
        item: Item,
        created: Option<String>,
    }
    let blank = |name: &str| Entry {
        item: Item {
            name: name.to_owned(),
            path: None,
            drive_id: None,
            drive_link: None,
            title: None,
            app: None,
            date: None,
            size: 0,
            tags: Vec::new(),
            modified: None,
        },
        created: None,
    };
    let mut items: BTreeMap<String, Entry> = BTreeMap::new();
    for file in locals {
        let Some(raw) = file.path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let name = crate::engine::nfc(raw);
        let mut entry = blank(&name);
        entry.item.drive_id = uploaded.get(&name).or_else(|| uploaded.get(raw)).cloned();
        entry.item.path = Some(file.path.clone());
        entry.item.size = file.size;
        entry.item.modified = file.modified;
        items.insert(name, entry);
    }
    for file in drive {
        let name = crate::engine::nfc(&file.name);
        if !crate::engine::is_image(Path::new(&name)) {
            continue;
        }
        let entry = items.entry(name.clone()).or_insert_with(|| blank(&name));
        entry.item.drive_id = Some(file.id.clone());
        entry.item.drive_link = file.web_view_link.clone();
        entry.created = file.created_time.clone();
        if entry.item.path.is_none() {
            entry.item.size = file
                .size
                .as_deref()
                .and_then(|size| size.parse().ok())
                .unwrap_or(0);
        }
    }

    // Same size (1 KB or more) and same time in the name.
    let mut drive_only: HashMap<(u64, i64), Vec<String>> = HashMap::new();
    for (name, entry) in &items {
        let item = &entry.item;
        if item.path.is_none() && item.drive_id.is_some() && item.size >= 1024 {
            if let Some(time) = parse_timestamp_from_filename(name) {
                drive_only
                    .entry((item.size, time))
                    .or_default()
                    .push(name.clone());
            }
        }
    }
    let pairs: Vec<(String, String)> = items
        .iter()
        .filter(|(_, entry)| entry.item.path.is_some() && entry.item.drive_id.is_none())
        .filter_map(|(name, entry)| {
            let key = (entry.item.size, parse_timestamp_from_filename(name)?);
            Some((name.clone(), drive_only.get_mut(&key)?.pop()?))
        })
        .collect();
    for (local, remote) in pairs {
        let Some(remote) = items.remove(&remote) else {
            continue;
        };
        if let Some(entry) = items.get_mut(&local) {
            entry.item.drive_id = remote.item.drive_id;
            entry.item.drive_link = remote.item.drive_link;
            entry.created = entry.created.take().or(remote.created);
        }
    }

    items
        .into_iter()
        .map(|(name, entry)| {
            let mut item = entry.item;
            let meta = metadata.get(&name);
            if let Some(meta) = meta {
                item.title = meta.title.clone().filter(|title| !title.is_empty());
                item.app = meta.app.clone().filter(|app| !app.is_empty());
                item.tags = meta.tags.clone();
            }
            item.date = item_date(
                &name,
                meta.and_then(|meta| meta.created),
                item.modified,
                entry.created.as_deref(),
            );
            item
        })
        .collect()
}

/// Everything that can be fetched again.
fn cache_dirs() -> Vec<PathBuf> {
    config_dir().map_or_else(
        |_| Vec::new(),
        |directory| {
            vec![
                directory.join("cache").join("thumbnails"),
                directory.join("icon_cache"),
            ]
        },
    )
}

pub fn folder_size(folder: &Path) -> u64 {
    std::fs::read_dir(folder).map_or(0, |entries| {
        entries
            .flatten()
            .filter_map(|entry| entry.metadata().ok())
            .map(|metadata| metadata.len())
            .sum()
    })
}

pub fn cache_size() -> u64 {
    cache_dirs().iter().map(|folder| folder_size(folder)).sum()
}

/// Empties the caches and returns how many bytes that freed.
pub fn clear_cache() -> u64 {
    let mut freed = 0;
    for folder in cache_dirs() {
        freed += folder_size(&folder);
        let _ = std::fs::remove_dir_all(&folder);
        let _ = std::fs::create_dir_all(&folder);
    }
    freed
}

pub fn run<T>(future: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(future)
}

fn config_dir() -> Result<PathBuf> {
    settings_path()
        .and_then(|path| path.parent().map(Path::to_owned))
        .context("Settings directory unavailable")
}

fn settings() -> Result<Settings> {
    match std::fs::read(config_dir()?.join("settings.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(error) => Err(error.into()),
    }
}

fn drive() -> Result<(Settings, Arc<DriveClient>)> {
    let client = crate::engine::drive();
    anyhow::ensure!(client.is_connected(), "Google Drive not connected");
    Ok((settings()?, client))
}

/// Downloads from Drive if there is no local file.
pub async fn ensure_local(item: &Item) -> Result<PathBuf> {
    if let Some(path) = &item.path {
        return Ok(path.clone());
    }
    let id = item
        .drive_id
        .as_deref()
        .context("Item has no local path and no Drive ID")?;
    let (settings, client) = drive()?;
    let folder = settings.resolved_screenshots_dir();
    let name = sanitize_filename(&item.name);
    let path = folder.join(&name);
    anyhow::ensure!(path.parent() == Some(folder.as_path()), "Invalid filename");
    if path.is_file() {
        return Ok(path);
    }
    let listed = transfers::queue(&name, true) && transfers::start(&name);
    let downloaded = crate::engine::download(&client, &settings, id, &name, &path).await;
    if listed {
        transfers::finish(
            &name,
            downloaded.as_ref().err().map(|error| format!("{error:#}")),
        );
    }
    downloaded?;
    // Keep Drive's JPEG, as AVIF may not decode.
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("avif"))
    {
        let _ = save_sidecar(id, &name, 1600).await;
    }
    // Preserve the capture time for sorting.
    let seconds = crate::engine::meta(&name)
        .and_then(|meta| meta.created)
        .or_else(|| parse_timestamp_from_filename(&name))
        .or_else(|| item.date.map(|date| date.timestamp()));
    if let Some(seconds) = seconds {
        if let Ok(file) = std::fs::File::options().write(true).open(&path) {
            let _ = file
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64));
        }
    }
    Ok(path)
}

/// Fetches Drive's JPEG of an AVIF file and keeps it as its thumbnail.
pub async fn save_sidecar(id: &str, name: &str, size: u32) -> Result<Vec<u8>> {
    let (settings, client) = drive()?;
    let bytes = client
        .thumbnail(
            settings.effective_google_client_id(),
            settings.effective_google_client_secret(),
            id,
            size,
        )
        .await?;
    let path = sidecar_path(name)?;
    std::fs::create_dir_all(path.parent().context("no thumbnail folder")?)?;
    std::fs::write(path, &bytes)?;
    Ok(bytes)
}

pub async fn drive_link(id: &str) -> Result<String> {
    let (settings, client) = drive()?;
    client
        .share_link(
            settings.effective_google_client_id(),
            settings.effective_google_client_secret(),
            id,
        )
        .await
}

pub fn direct_link_ready() -> bool {
    settings().is_ok_and(|settings| crate::direct_link::any_provider_enabled(&settings))
}

pub async fn direct_link(item: &Item) -> Result<String> {
    let settings = settings()?;
    anyhow::ensure!(
        crate::direct_link::any_provider_enabled(&settings),
        "No direct link provider is enabled (Settings → Direct Link)"
    );
    let path = ensure_local(item).await?;
    let (name, bytes) = upload_payload(&path)?;
    crate::direct_link::upload_to_provider(&settings, &name, &bytes).await
}

/// AVIF is sent as its JPEG copy when available.
pub fn upload_payload(path: &Path) -> Result<(String, Vec<u8>)> {
    let name = path
        .file_name()
        .context("Invalid filename")?
        .to_string_lossy()
        .into_owned();
    let avif = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("avif"));
    let sidecar = avif
        .then(|| std::fs::read(sidecar_path(&name).ok()?).ok())
        .flatten();
    Ok(match sidecar {
        Some(bytes) => {
            let name = Path::new(&name).with_extension("jpg");
            (name.to_string_lossy().into_owned(), bytes)
        }
        None => (name, std::fs::read(path)?),
    })
}

/// `trash` panics on threads with a different COM mode, so use a new one.
fn recycle(path: &Path) -> Result<()> {
    let path = path.to_owned();
    std::thread::spawn(move || trash::delete(path))
        .join()
        .map_err(|_| anyhow::anyhow!("Could not move the file to the Recycle Bin"))??;
    Ok(())
}

/// Moves to the Recycle Bin; the Drive copy stays.
pub fn delete_local_copy(item: &Item) -> Result<()> {
    if let Some(path) = item.path.as_ref().filter(|path| path.exists()) {
        recycle(path)?;
        let _ = std::fs::remove_file(sidecar_path(&item.name)?);
    }
    Ok(())
}

/// Deletes locally and on Drive, queueing the latter when offline.
pub async fn delete(item: &Item) -> Result<()> {
    delete_local_copy(item)?;
    let directory = config_dir()?;
    let mut drive_error = None;
    if let Some(id) = &item.drive_id {
        match drive() {
            Ok((settings, client)) => {
                let deleted = client
                    .delete_file(
                        settings.effective_google_client_id(),
                        settings.effective_google_client_secret(),
                        id,
                    )
                    .await;
                match deleted {
                    Ok(()) => forget_in_drive_cache(&directory, &item.name),
                    Err(error) => drive_error = Some(error),
                }
            }
            Err(_) => {
                queue_drive_delete(&directory, id, &item.name)?;
                forget_in_drive_cache(&directory, &item.name);
            }
        }
    }
    crate::engine::forget(&item.name);
    if let Ok((_guard, store)) = crate::engine::metadata() {
        store.remove(&item.name);
    }
    match drive_error {
        Some(error) => Err(error.context("Deleted locally, but could not delete from Drive")),
        None => Ok(()),
    }
}

/// A stale cached entry would bring the item back.
fn forget_in_drive_cache(directory: &Path, name: &str) {
    let path = directory.join("cache").join("drive_list.json");
    let Some(mut cache) = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return;
    };
    if let Some(files) = cache
        .get_mut("files")
        .and_then(|files| files.as_array_mut())
    {
        files.retain(|file| file.get("name").and_then(|n| n.as_str()) != Some(name));
        if let Ok(bytes) = serde_json::to_vec(&cache) {
            let _ = std::fs::write(path, bytes);
        }
    }
}

fn queue_drive_delete(directory: &Path, id: &str, name: &str) -> Result<()> {
    let path = directory.join("offline_ops.json");
    let mut operations: Vec<serde_json::Value> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if !operations
        .iter()
        .any(|operation| operation["drive_id"] == id)
    {
        operations.push(serde_json::json!({ "op": "delete", "drive_id": id, "name": name }));
        std::fs::write(path, serde_json::to_vec(&operations)?)?;
    }
    Ok(())
}

/// Favourites are stored as a hidden tag, synced with `metadata.json`.
pub const FAVORITE: &str = "favorite";

impl Item {
    pub fn is_favorite(&self) -> bool {
        self.tags.iter().any(|tag| tag == FAVORITE)
    }
}

pub fn set_favorite(name: &str, favorite: bool) {
    let mut tags = crate::engine::meta(name).unwrap_or_default().tags;
    tags.retain(|tag| tag != FAVORITE);
    if favorite {
        tags.push(FAVORITE.to_owned());
    }
    set_tags(name, tags);
}

pub fn set_tags(name: &str, tags: Vec<String>) {
    let mut meta = crate::engine::meta(name).unwrap_or_default();
    meta.tags = tags;
    crate::engine::set_meta(name, meta);
}

/// Thumbnail cache path.
pub fn cached_thumbnail(id: &str, size: u32) -> Option<PathBuf> {
    let folder = config_dir().ok()?.join("cache").join("thumbnails");
    let path = folder.join(format!("{}_{size}.jpg", sanitize_filename(id)));
    if path.exists() {
        return Some(path);
    }
    let legacy = folder.join(format!("{}.jpg", sanitize_filename(id)));
    (size == 480 && legacy.exists()).then_some(legacy)
}

pub async fn drive_thumbnail(id: &str, size: u32) -> Result<Vec<u8>> {
    if let Some(path) = cached_thumbnail(id, size) {
        return Ok(std::fs::read(path)?);
    }
    let (settings, client) = drive()?;
    let (client_id, secret) = (
        settings.effective_google_client_id(),
        settings.effective_google_client_secret(),
    );
    // Drive thumbnails are too small for large previews.
    let bytes = if size > 1000 {
        client.download_file(client_id, secret, id).await?
    } else {
        client.thumbnail(client_id, secret, id, size).await?
    };
    let folder = config_dir()?.join("cache").join("thumbnails");
    std::fs::create_dir_all(&folder)?;
    std::fs::write(
        folder.join(format!("{}_{size}.jpg", sanitize_filename(id))),
        &bytes,
    )?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(name: &str, size: u64) -> LocalFile {
        LocalFile {
            path: PathBuf::from("shots").join(name),
            size,
            modified: None,
        }
    }

    fn remote(id: &str, name: &str, size: u64) -> DriveFile {
        DriveFile {
            id: id.into(),
            name: name.into(),
            created_time: None,
            web_view_link: None,
            size: Some(size.to_string()),
            mime_type: None,
        }
    }

    #[test]
    fn local_and_drive_files_merge() {
        let items = merge(
            &[
                local("2026-06-11_16-36-58-001.png", 4096),
                local("same.png", 10),
                local("tiny_20260611-163658.png", 100),
            ],
            &[
                // Another name, but the same size and time.
                remote("a", "2026-06-11_16-36-58-999.png", 4096),
                remote("b", "same.png", 99),
                // Too small to be matched by size and time.
                remote("c", "other_20260611-163658.png", 100),
                remote("d", "metadata.json", 5),
            ],
            &HashMap::new(),
            &HashMap::new(),
        );
        let by_name: HashMap<_, _> = items
            .iter()
            .map(|item| (item.name.as_str(), item))
            .collect();
        assert_eq!(items.len(), 4);
        let merged = by_name["2026-06-11_16-36-58-001.png"];
        assert_eq!(merged.drive_id.as_deref(), Some("a"));
        assert!(merged.path.is_some());
        assert_eq!(by_name["same.png"].drive_id.as_deref(), Some("b"));
        assert_eq!(by_name["same.png"].size, 10, "the local size wins");
        assert!(by_name["tiny_20260611-163658.png"].drive_id.is_none());
        assert!(by_name["other_20260611-163658.png"].path.is_none());
    }

    #[test]
    fn the_file_name_decides_the_date() {
        let date = item_date("2026-06-11_16-36-58.png", Some(5), None, None).unwrap();
        assert_eq!(date.timestamp(), 1_781_195_818);
        assert_eq!(
            item_date("a.png", Some(5), None, None).unwrap().timestamp(),
            5
        );
        assert!(item_date("a.png", None, None, None).is_none());
    }
}

#[cfg(all(test, windows))]
mod recycle_tests {
    /// Thread pool threads are already multithreaded COM.
    #[test]
    fn recycling_works_on_a_multithreaded_com_thread() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let name = format!("shotcove-recycle-test-{}.txt", std::process::id());
        let path = std::env::temp_dir().join(&name);
        std::fs::write(&path, b"test").unwrap();
        let target = path.clone();
        let result = std::thread::spawn(move || {
            // SAFETY: initialises this thread's own apartment.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
            super::recycle(&target)
        })
        .join();
        // Do not leave the test file in the user's Recycle Bin.
        std::thread::spawn(move || {
            let ours = trash::os_limited::list()
                .unwrap_or_default()
                .into_iter()
                .filter(|item| {
                    item.name
                        .to_string_lossy()
                        .starts_with(&name[..name.len() - 4])
                });
            let _ = trash::os_limited::purge_all(ours);
        })
        .join()
        .unwrap();
        result.expect("recycling must not panic").unwrap();
        assert!(!path.exists());
    }
}
