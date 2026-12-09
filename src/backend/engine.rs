//! Syncing. Everything runs on one runtime; windows reload on [`changes`].

use crate::{
    config::{Settings, SyncMode},
    current_config,
    drive::{sanitize_filename, DriveClient, DriveFile},
    meta::{MetaStore, ScreenshotMeta},
    settings_path,
    timestamp::parse_timestamp_from_filename,
    transfers,
};
use anyhow::{Context as _, Result};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use unicode_normalization::UnicodeNormalization as _;

static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        // The work is network bound.
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("start the sync runtime")
});
static DRIVE: Mutex<Option<Arc<DriveClient>>> = Mutex::new(None);
/// The client retries on rate limits.
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(10);
/// Uploads in flight.
static BUSY: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
/// Guards `uploaded.json` and tracks recent records.
static RECORDS: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);
static METADATA: Mutex<()> = Mutex::new(());
static METADATA_SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static METADATA_PENDING: AtomicBool = AtomicBool::new(false);
static CHANGES: LazyLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
    LazyLock::new(|| async_channel::bounded(1));

pub fn runtime() -> &'static tokio::runtime::Runtime {
    &RUNTIME
}

/// Change signal; bursts collapse into one.
pub fn changes() -> async_channel::Receiver<()> {
    CHANGES.1.clone()
}

pub fn changed() {
    let _ = CHANGES.0.try_send(());
}

pub fn directory() -> Result<PathBuf> {
    settings_path()
        .and_then(|path| path.parent().map(Path::to_owned))
        .context("Settings directory unavailable")
}

/// Separate data folder for trial runs.
pub fn sandbox() -> Option<PathBuf> {
    cfg!(debug_assertions)
        .then(|| std::env::var_os("SHOTCOVE_SANDBOX_DIR").map(PathBuf::from))
        .flatten()
}

/// Set while `--store-screenshots` shows its demo content.
pub fn store_screenshots() -> bool {
    sandbox().is_some() && std::env::var_os("SHOTCOVE_STORE_SCREENSHOTS").is_some()
}

/// The shared Drive client. A sandbox never sees the stored account.
pub fn drive() -> Arc<DriveClient> {
    let mut slot = DRIVE.lock().unwrap();
    slot.get_or_insert_with(|| Arc::new(open_drive(directory().unwrap_or_default())))
        .clone()
}

fn open_drive(directory: PathBuf) -> DriveClient {
    // Only debug builds can ignore the stored account.
    #[cfg(debug_assertions)]
    if sandbox().is_some() {
        return DriveClient::new_isolated(directory);
    }
    DriveClient::new(directory)
}

/// Rereads the stored account after signing in or out.
pub fn reload_drive() {
    *DRIVE.lock().unwrap() = None;
}

fn connected() -> Result<(Settings, Arc<DriveClient>)> {
    let drive = drive();
    anyhow::ensure!(drive.is_connected(), "Google Drive not connected");
    Ok((current_config(), drive))
}

fn credentials(settings: &Settings) -> (&str, &str) {
    (
        settings.effective_google_client_id(),
        settings.effective_google_client_secret(),
    )
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "avif" | "bmp"
            )
        })
}

fn is_file_ready(path: &Path) -> bool {
    std::fs::OpenOptions::new().write(true).open(path).is_ok()
        || (std::fs::metadata(path).is_ok_and(|data| data.permissions().readonly())
            && std::fs::File::open(path).is_ok())
}

/// Drive may return decomposed names.
pub fn nfc(name: &str) -> String {
    name.nfc().collect()
}

fn file_name(path: &Path) -> Option<String> {
    path.file_name()?.to_str().map(str::to_owned)
}

// Upload records

fn records_path() -> Result<PathBuf> {
    Ok(directory()?.join("uploaded.json"))
}

fn read_records() -> HashMap<String, String> {
    records_path()
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_records(records: &HashMap<String, String>) -> Result<()> {
    let path = records_path()?;
    let directory = path.parent().context("Settings directory unavailable")?;
    std::fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(temporary.as_file_mut(), records)?;
    temporary.persist(path)?;
    Ok(())
}

fn edit_records(edit: impl FnOnce(&mut HashMap<String, String>, &mut HashMap<String, Instant>)) {
    let mut recent = RECORDS.lock().unwrap();
    let mut records = read_records();
    edit(&mut records, &mut recent);
    if let Err(error) = write_records(&records) {
        log::warn!("cannot write uploaded.json: {error}");
    }
}

pub fn recorded(name: &str) -> Option<String> {
    let _guard = RECORDS.lock().unwrap();
    read_records().remove(name)
}

pub fn record(name: &str, id: String) {
    edit_records(|records, recent| {
        records.insert(name.to_owned(), id);
        recent.insert(name.to_owned(), Instant::now());
    });
}

pub fn forget(name: &str) {
    edit_records(|records, _| {
        records.remove(name);
    });
}

/// Reconciles `uploaded.json` with a Drive listing.
fn reconcile(files: &[DriveFile]) {
    let names: HashMap<String, &str> = files
        .iter()
        .map(|file| (nfc(&file.name), file.id.as_str()))
        .filter(|(name, _)| is_image(Path::new(name)))
        .collect();
    let mut pruned = 0;
    edit_records(|records, recent| {
        // Probably a partial listing.
        let safe = names.is_empty() || names.len() >= records.len() - records.len() / 4;
        for (name, id) in &names {
            records
                .entry(name.clone())
                .or_insert_with(|| (*id).to_owned());
        }
        if safe {
            let before = records.len();
            records.retain(|name, _| {
                names.contains_key(name)
                    || recent
                        .get(name)
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(90))
            });
            pruned = before - records.len();
        }
    });
    if pruned > 0 {
        log::info!("{pruned} records were not on Drive any more");
        scan();
    }
}

// Drive listing

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedFile {
    id: String,
    name: String,
    created_time: Option<String>,
    web_view_link: Option<String>,
    size: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedList {
    cached_at: i64,
    files: Vec<CachedFile>,
}

fn cache_path() -> Result<PathBuf> {
    Ok(directory()?.join("cache").join("drive_list.json"))
}

/// Last successful listing.
pub fn cached_list() -> Vec<DriveFile> {
    let cached: Option<CachedList> = cache_path()
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    cached.map_or_else(Vec::new, |list| {
        list.files
            .into_iter()
            .filter(|file| is_image(Path::new(&file.name)))
            .map(|file| DriveFile {
                id: file.id,
                name: nfc(&file.name),
                created_time: file.created_time,
                web_view_link: file.web_view_link,
                size: file.size,
                mime_type: None,
            })
            .collect()
    })
}

fn write_cache(files: &[DriveFile]) -> Result<()> {
    let path = cache_path()?;
    std::fs::create_dir_all(path.parent().context("no cache folder")?)?;
    let cache = CachedList {
        cached_at: chrono::Utc::now().timestamp(),
        files: files
            .iter()
            .map(|file| CachedFile {
                id: file.id.clone(),
                name: file.name.clone(),
                created_time: file.created_time.clone(),
                web_view_link: file.web_view_link.clone(),
                size: file.size.clone(),
            })
            .collect(),
    };
    std::fs::write(path, serde_json::to_vec(&cache)?)?;
    Ok(())
}

/// Files and pages fetched so far.
pub static LISTED: Mutex<Option<(usize, usize)>> = Mutex::new(None);

/// Drive images and storage quota.
pub async fn list_drive() -> Result<(Vec<DriveFile>, Option<(Option<u64>, u64)>)> {
    let (settings, drive) = connected()?;
    let (id, secret) = credentials(&settings);
    *LISTED.lock().unwrap() = None;
    let (files, from_cache) = drive
        .list_files(id, secret, &settings.drive_folder_name, |files, page| {
            *LISTED.lock().unwrap() = Some((files, page))
        })
        .await?;
    if !from_cache {
        let _ = write_cache(&files);
        reconcile(&files);
    }
    let files = files
        .into_iter()
        .map(|mut file| {
            file.name = nfc(&file.name);
            file
        })
        .filter(|file| is_image(Path::new(&file.name)))
        .collect();
    Ok((files, drive.storage_quota(id, secret).await.ok()))
}

// Metadata

pub fn metadata() -> Result<(MutexGuard<'static, ()>, MetaStore)> {
    let guard = METADATA
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Ok((guard, MetaStore::load(directory()?)))
}

pub fn set_meta(name: &str, meta: ScreenshotMeta) {
    if let Ok((_guard, store)) = metadata() {
        store.set(name.to_owned(), meta);
    }
}

pub fn meta(name: &str) -> Option<ScreenshotMeta> {
    metadata().ok().and_then(|(_guard, store)| store.get(name))
}

/// Fills in missing capture dates.
fn backfill_dates(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let Ok((_guard, store)) = metadata() else {
        return;
    };
    let known = store.get_all();
    let updates: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_image(path))
        .filter_map(|path| {
            let name = file_name(&path)?;
            let mut meta = known.get(&name).cloned().unwrap_or_default();
            if meta.created.is_some() {
                return None;
            }
            meta.created = parse_timestamp_from_filename(&name).or_else(|| modified(&path));
            meta.created?;
            Some((name, meta))
        })
        .collect();
    if !updates.is_empty() {
        store.set_batch(updates);
        changed();
    }
}

fn modified(path: &Path) -> Option<i64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = time.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_secs() as i64)
}

// Upload queue

fn pending_path() -> Result<PathBuf> {
    Ok(directory()?.join("pending_uploads.json"))
}

/// Persists pending uploads across restarts.
pub fn save_pending() {
    let names: Vec<String> = transfers::state()
        .queued
        .iter()
        .filter(|transfer| !transfer.download)
        .map(|transfer| transfer.file.clone())
        .collect();
    if let (Ok(path), Ok(json)) = (pending_path(), serde_json::to_vec(&names)) {
        let _ = std::fs::write(path, json);
    }
}

fn automatic(settings: &Settings) -> bool {
    settings.sync_enabled && settings.sync_mode != SyncMode::Manual
}

/// Queues new files, oldest first, when auto sync is on.
pub fn enqueue(paths: Vec<PathBuf>) {
    RUNTIME.spawn_blocking(move || {
        let settings = current_config();
        if !automatic(&settings) || !drive().is_connected() {
            return;
        }
        backfill_dates(&settings.resolved_screenshots_dir());
        let mut candidates: Vec<(i64, PathBuf)> = paths
            .into_iter()
            .filter(|path| path.is_file() && is_image(path) && is_file_ready(path))
            .filter_map(|path| {
                let name = file_name(&path)?;
                if recorded(&sanitize_filename(&name)).is_some() || recorded(&name).is_some() {
                    return None;
                }
                let time = meta(&name)
                    .and_then(|meta| meta.created)
                    .or_else(|| modified(&path))
                    .unwrap_or_default();
                Some((time, path))
            })
            .collect();
        candidates.sort_by_key(|(time, _)| *time);
        for (_, path) in candidates {
            submit(path, false);
        }
    });
}

/// Uploads picked files regardless of sync settings.
pub fn upload(paths: Vec<PathBuf>) {
    for path in paths {
        submit(path, true);
    }
}

fn submit(path: PathBuf, chosen: bool) {
    let Some(name) = file_name(&path).map(|name| sanitize_filename(&name)) else {
        return;
    };
    if !transfers::queue(&name, false) {
        return;
    }
    save_pending();
    RUNTIME.spawn(async move {
        let _slot = loop {
            while transfers::paused() && transfers::is_queued(&name) {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            let Ok(slot) = SLOTS.acquire().await else {
                return;
            };
            // May have been paused while waiting.
            if !transfers::paused() {
                break slot;
            }
        };
        // Cleared from the queue.
        if !transfers::is_queued(&name) {
            return;
        }
        let settings = current_config();
        if (!chosen && !settings.sync_enabled) || !drive().is_connected() || !path.exists() {
            transfers::remove(&name);
            save_pending();
            return;
        }
        for attempt in 1..=3 {
            match upload_and_record(&path).await {
                Ok(true) => {
                    sync_metadata_soon();
                    break;
                }
                Ok(false) => {
                    transfers::remove(&name);
                    break;
                }
                Err(error) => {
                    log::warn!("upload error ({}): {error:#}", path.display());
                    if attempt < 3 {
                        tokio::time::sleep(Duration::from_secs(5 * attempt)).await;
                    }
                }
            }
        }
        save_pending();
    });
}

/// Releases the busy mark however the upload ends.
struct Busy(String);

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.lock().unwrap().remove(&self.0);
    }
}

/// Returns `false` if Drive already has the file.
pub async fn upload_and_record(path: &Path) -> Result<bool> {
    let original = file_name(path).context("Invalid screenshot filename")?;
    let name = sanitize_filename(&original);
    if !BUSY.lock().unwrap().insert(name.clone()) {
        return Ok(false);
    }
    let _busy = Busy(name.clone());
    let (settings, drive) = connected()?;
    let (id, secret) = credentials(&settings);
    let folder = &settings.drive_folder_name;

    if let Some(existing) = recorded(&name).or_else(|| recorded(&original)) {
        if drive
            .file_exists(id, secret, &existing)
            .await
            .context("could not verify Drive file")?
        {
            record(&name, existing);
            return Ok(false);
        }
        forget(&name);
        forget(&original);
    } else if let Ok(Some(existing)) = drive.find_file_by_name(id, secret, folder, &name).await {
        record(&name, existing);
        changed();
        return Ok(false);
    }

    transfers::queue(&name, false);
    transfers::start(&name);
    let progress = name.clone();
    let mut result = drive
        .upload_file_with_progress(id, secret, folder, path, &name, move |sent, total, _| {
            transfers::progress(&progress, sent, total)
        })
        .await;
    // Retrying after a lost response would duplicate the file.
    if result.is_err() {
        if let Ok(Some(existing)) = drive.find_file_by_name(id, secret, folder, &name).await {
            result = Ok(existing);
        }
    }
    match result {
        Ok(uploaded) => {
            record(&name, uploaded);
            transfers::finish(&name, None);
            changed();
            Ok(true)
        }
        Err(error) => {
            transfers::finish(&name, Some(error.to_string()));
            Err(error)
        }
    }
}

// Whole folder

/// Queues missing uploads, and downloads the rest in full mode.
pub fn scan() {
    let settings = current_config();
    let Ok(entries) = std::fs::read_dir(settings.resolved_screenshots_dir()) else {
        return;
    };
    enqueue(entries.flatten().map(|entry| entry.path()).collect());
    if settings.sync_enabled && settings.sync_mode == SyncMode::Full {
        RUNTIME.spawn(async {
            if let Err(error) = download_missing().await {
                log::warn!("full sync download: {error:#}");
            }
        });
    }
}

async fn download_missing() -> Result<()> {
    let (settings, drive) = connected()?;
    let (id, secret) = credentials(&settings);
    let (files, _) = drive
        .list_files(id, secret, &settings.drive_folder_name, |_, _| {})
        .await?;
    let folder = settings.resolved_screenshots_dir();
    std::fs::create_dir_all(&folder)?;
    let missing: Vec<_> = files
        .into_iter()
        .filter_map(|file| {
            let name = sanitize_filename(&nfc(&file.name));
            let path = folder.join(&name);
            (path.parent() == Some(folder.as_path())
                && is_image(&path)
                && !path.exists()
                && transfers::queue(&name, true))
            .then_some((name, path, file.id))
        })
        .collect();
    for (name, path, file) in missing {
        if !transfers::start(&name) {
            continue;
        }
        let result = download(&drive, &settings, &file, &name, &path).await;
        transfers::finish(&name, result.err().map(|error| format!("{error:#}")));
        changed();
    }
    Ok(())
}

/// Temporary file, so partial downloads stay hidden.
pub async fn download(
    drive: &DriveClient,
    settings: &Settings,
    file: &str,
    name: &str,
    path: &Path,
) -> Result<()> {
    let (id, secret) = credentials(settings);
    let bytes = drive.download_file(id, secret, file).await?;
    transfers::progress(name, bytes.len() as u64, bytes.len() as u64);
    let folder = path.parent().context("Invalid filename")?;
    std::fs::create_dir_all(folder)?;
    // Recorded first, so the watcher does not re-upload it.
    record(name, file.to_owned());
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    std::io::Write::write_all(&mut temporary, &bytes)?;
    match temporary.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Deletions requested while offline.
async fn drain_offline_ops() -> Result<()> {
    let path = directory()?.join("offline_ops.json");
    let operations: Vec<serde_json::Value> = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if operations.is_empty() {
        return Ok(());
    }
    let (settings, drive) = connected()?;
    let (id, secret) = credentials(&settings);
    let total = operations.len();
    let mut remaining = Vec::new();
    for operation in operations {
        if operation["op"] != "delete" {
            continue;
        }
        let Some(file) = operation["drive_id"].as_str() else {
            continue;
        };
        if let Err(error) = drive.delete_file(id, secret, file).await {
            log::warn!("offline delete failed: {error:#}");
            remaining.push(operation);
        }
    }
    std::fs::write(path, serde_json::to_vec(&remaining)?)?;
    if remaining.len() < total {
        changed();
    }
    Ok(())
}

// Metadata and app icons

/// Debounced across uploads.
fn sync_metadata_soon() {
    if METADATA_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    RUNTIME.spawn(async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        METADATA_PENDING.store(false, Ordering::SeqCst);
        if let Err(error) = sync_metadata_and_icons().await {
            log::warn!("metadata and icon sync: {error:#}");
        }
    });
}

fn hash(data: &[u8]) -> u64 {
    data.iter().fold(14695981039346656037, |hash, &byte| {
        (hash ^ byte as u64).wrapping_mul(1099511628211)
    })
}

fn merge(local: &mut HashMap<String, ScreenshotMeta>, remote: HashMap<String, ScreenshotMeta>) {
    for (name, mut theirs) in remote {
        // The date in the file name wins.
        let named = parse_timestamp_from_filename(&name);
        let Some(ours) = local.get_mut(&name) else {
            theirs.created = named.or(theirs.created);
            local.insert(name, theirs);
            continue;
        };
        if named.is_none() && ours.created.unwrap_or(0) < theirs.created.unwrap_or(0) {
            *ours = theirs;
            continue;
        }
        ours.created = named.or(ours.created);
        ours.title = ours.title.take().or(theirs.title);
        ours.app = ours.app.take().or(theirs.app);
    }
}

pub async fn sync_metadata_and_icons() -> Result<()> {
    let _guard = METADATA_SYNC.lock().await;
    let settings = current_config();
    let drive = drive();
    if !drive.is_connected() || !settings.sync_enabled {
        return Ok(());
    }
    let (id, secret) = credentials(&settings);
    let main = drive
        .ensure_folder(id, secret, &settings.drive_folder_name)
        .await?;
    let data = drive.ensure_subfolder(id, secret, &main, "data").await?;
    let remote_id = drive
        .find_item_in_folder(id, secret, &data, "metadata.json")
        .await
        .unwrap_or(None);

    // Drop entries of files that no longer exist.
    let mut active: HashSet<String> = std::fs::read_dir(settings.resolved_screenshots_dir())
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file() && is_image(path))
                .filter_map(|path| file_name(&path))
                .collect()
        })
        .unwrap_or_default();
    for file in drive.list_files_in_folder(id, secret, &main).await? {
        if is_image(Path::new(&file.name)) {
            active.insert(file.name);
        }
    }
    let remote = match &remote_id {
        Some(file) => drive
            .download_file(id, secret, file)
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()),
        None => None,
    };
    let (bytes, changed_locally) = {
        let (_lock, store) = metadata()?;
        let mut local = store.get_all();
        let before = serde_json::to_vec(&sorted(&local))?;
        if let Some(remote) = remote {
            merge(&mut local, remote);
        }
        local.retain(|name, _| active.contains(name));
        let after = serde_json::to_vec(&sorted(&local))?;
        let differs = before != after;
        if differs {
            store.overwrite(local.clone());
        }
        // Stable key order keeps the hash stable.
        (serde_json::to_vec_pretty(&sorted(&local))?, differs)
    };

    let hash_path = directory()?.join("metadata_sync_hash.txt");
    let new_hash = hash(&bytes);
    let sent_hash = std::fs::read_to_string(&hash_path)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok());
    if remote_id.is_none() || sent_hash != Some(new_hash) {
        let sent = match &remote_id {
            Some(file) => drive
                .update_bytes(id, secret, file, bytes)
                .await
                .map(|_| ()),
            None => drive
                .upload_bytes(
                    id,
                    secret,
                    &data,
                    "metadata.json",
                    "application/json",
                    bytes,
                )
                .await
                .map(|_| ()),
        };
        match sent {
            Ok(()) => std::fs::write(hash_path, new_hash.to_string())?,
            Err(error) => report("metadata.json", &error),
        }
    }

    sync_icons(&drive, &settings, &data).await?;
    if changed_locally {
        changed();
    }
    Ok(())
}

fn sorted(
    map: &HashMap<String, ScreenshotMeta>,
) -> std::collections::BTreeMap<&String, &ScreenshotMeta> {
    map.iter().collect()
}

/// System files are listed only on failure.
fn report(name: &str, error: &anyhow::Error) {
    transfers::queue(name, false);
    transfers::start(name);
    transfers::finish(name, Some(error.to_string()));
}

async fn sync_icons(drive: &DriveClient, settings: &Settings, data: &str) -> Result<()> {
    let (id, secret) = credentials(settings);
    let folder = drive
        .ensure_subfolder(id, secret, data, "icon_cache")
        .await?;
    let remote = drive.list_files_in_folder(id, secret, &folder).await?;
    let names: HashSet<&str> = remote.iter().map(|file| file.name.as_str()).collect();
    let local = directory()?.join("icon_cache");
    std::fs::create_dir_all(&local)?;
    for entry in std::fs::read_dir(&local)?.flatten() {
        let path = entry.path();
        let Some(name) = file_name(&path) else {
            continue;
        };
        if name.ends_with(".png") && !names.contains(name.as_str()) {
            let bytes = std::fs::read(&path)?;
            if let Err(error) = drive
                .upload_bytes(id, secret, &folder, &name, "image/png", bytes)
                .await
            {
                report("App icons", &error);
            }
        }
    }
    let mut downloaded = false;
    for file in &remote {
        let path = local.join(sanitize_filename(&file.name));
        if file.name.ends_with(".png") && !path.exists() {
            if let Ok(bytes) = drive.download_file(id, secret, &file.id).await {
                std::fs::write(path, bytes)?;
                downloaded = true;
            }
        }
    }
    if downloaded {
        changed();
    }
    Ok(())
}

// Startup

/// Resumes the queue, scans the folder and syncs with Drive.
pub fn start() {
    RUNTIME.spawn(async {
        let settings = current_config();
        let drive = drive();
        if drive.is_connected() {
            let (id, secret) = credentials(&settings);
            drive.validate_on_startup(id, secret).await;
        }
        let folder = settings.resolved_screenshots_dir();
        let pending: Vec<PathBuf> = pending_path()
            .ok()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|name| folder.join(name))
            .filter(|path| path.exists())
            .collect();
        enqueue(pending);
        after_connect().await;
    });
}

async fn after_connect() {
    scan();
    if let Err(error) = drain_offline_ops().await {
        log::warn!("offline operations: {error:#}");
    }
    if let Err(error) = sync_metadata_and_icons().await {
        log::warn!("metadata and icon sync: {error:#}");
    }
    changed();
}

pub fn connected_now() {
    reload_drive();
    RUNTIME.spawn(after_connect());
}

#[cfg(test)]
mod tests {
    use super::merge;
    use crate::meta::ScreenshotMeta;
    use std::collections::HashMap;

    fn meta(title: Option<&str>, created: i64) -> ScreenshotMeta {
        ScreenshotMeta {
            title: title.map(str::to_owned),
            created: Some(created),
            ..Default::default()
        }
    }

    #[test]
    fn remote_metadata_fills_gaps_and_the_file_name_decides_the_date() {
        let named = "2026-06-11_16-36-58.png";
        let mut local = HashMap::from([
            (named.to_owned(), meta(None, 5)),
            ("photo.png".to_owned(), meta(Some("old"), 10)),
        ]);
        merge(
            &mut local,
            HashMap::from([
                (named.to_owned(), meta(Some("window"), 99)),
                ("photo.png".to_owned(), meta(Some("newer"), 20)),
                ("only-remote.png".to_owned(), meta(None, 7)),
            ]),
        );
        assert_eq!(local[named].title.as_deref(), Some("window"));
        assert_eq!(local[named].created, Some(1_781_195_818));
        assert_eq!(local["photo.png"].title.as_deref(), Some("newer"));
        assert_eq!(local["only-remote.png"].created, Some(7));
    }
}
