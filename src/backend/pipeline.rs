//! Saving and sharing a finished capture.

use crate::{
    capture,
    config::{ImageFormat, ShortcutAction},
    current_config, direct_link, engine,
    meta::ScreenshotMeta,
};
use anyhow::{Context as _, Result};
use image::RgbaImage;
use std::path::{Path, PathBuf};

/// Foreground window at capture time.
#[derive(Clone, Default)]
pub struct CaptureMeta {
    pub title: Option<String>,
    pub app: Option<String>,
    pub tags: Vec<String>,
}

impl CaptureMeta {
    pub fn foreground() -> Self {
        let (title, app) = capture::foreground_info();
        Self {
            title,
            app,
            tags: Vec::new(),
        }
    }

    /// Existing metadata, for re-editing.
    pub fn of(path: &Path) -> Self {
        let meta = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(engine::meta)
            .unwrap_or_default();
        Self {
            title: meta.title,
            app: meta.app,
            tags: meta.tags,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    Folder,
    DirectLink,
    DriveLink,
}

pub fn notify(body: &str) {
    notify_titled("Shotcove", body);
}

pub fn notify_error(body: &str) {
    notify_titled("Shotcove — Error", body);
}

fn notify_titled(title: &str, body: &str) {
    if cfg!(test) || engine::sandbox().is_some() {
        log::info!("{title}: {body}");
        return;
    }
    let mut notification = notify_rust::Notification::new();
    notification.summary(title).body(body);
    #[cfg(windows)]
    notification.app_id("dev.xacnio.shotcove");
    let _ = notification.show();
}

pub fn copy_image(image: &RgbaImage) -> Result<()> {
    arboard::Clipboard::new()?.set_image(arboard::ImageData {
        width: image.width() as usize,
        height: image.height() as usize,
        bytes: image.as_raw().into(),
    })?;
    Ok(())
}

fn copy_text(text: String) -> Result<()> {
    arboard::Clipboard::new()?.set_text(text)?;
    Ok(())
}

/// JPEG copy of AVIF files, which not every system decodes.
pub fn sidecar_path(name: &str) -> Result<PathBuf> {
    Ok(engine::directory()?
        .join("cache")
        .join("local_thumbs")
        .join(name)
        .with_extension("thumb"))
}

fn write_sidecar(name: &str, image: &RgbaImage) -> Result<()> {
    let path = sidecar_path(name)?;
    std::fs::create_dir_all(path.parent().context("no thumbnail folder")?)?;
    let rgb = image::DynamicImage::ImageRgba8(image.clone()).into_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 60).encode_image(&rgb)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Writes the image and records its metadata.
pub fn store(image: &RgbaImage, meta: CaptureMeta, format: Option<ImageFormat>) -> Result<PathBuf> {
    let settings = current_config();
    let folder = settings.resolved_screenshots_dir();
    let format = format.unwrap_or_else(|| settings.format.clone());
    let path = capture::make_save_path(&folder, &format)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("Invalid filename")?
        .to_owned();
    engine::set_meta(
        &name,
        ScreenshotMeta {
            title: meta.title,
            app: meta.app,
            created: Some(chrono::Utc::now().timestamp()),
            tags: meta.tags,
        },
    );
    if matches!(format, ImageFormat::Avif) {
        let _ = write_sidecar(&name, image);
    }
    capture::write_image(image, &path, &format, settings.jpeg_quality)?;
    engine::changed();
    Ok(path)
}

/// Saves, then uploads or links, with notifications. Blocking.
pub fn save_and_finish(
    image: &RgbaImage,
    target: Target,
    meta: CaptureMeta,
    format: Option<ImageFormat>,
) {
    let path = match store(image, meta, format) {
        Ok(path) => path,
        Err(error) => return notify_error(&format!("Could not save: {error:#}")),
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let settings = current_config();
    match target {
        Target::Folder => {
            engine::enqueue(vec![path]);
            notify(&format!("Screenshot saved: {name}"));
        }
        Target::DirectLink => {
            if !direct_link::any_provider_enabled(&settings) {
                return notify(&format!(
                    "{name} saved. Enable Direct Link provider in Settings to get a link."
                ));
            }
            match engine::runtime().block_on(direct(&path)) {
                Ok(()) => notify("Direct link copied to clipboard ✓"),
                Err(error) => notify_error(&format!("Upload failed: {error:#}")),
            }
        }
        Target::DriveLink => {
            if !engine::drive().is_connected() {
                return notify(&format!(
                    "{name} saved. Connect Google Drive in Settings to get a Drive link."
                ));
            }
            match engine::runtime().block_on(drive_link(&path)) {
                Ok(()) => notify("Drive link copied to clipboard ✓"),
                Err(error) => notify_error(&format!("Failed to upload to Drive: {error:#}")),
            }
        }
    }
}

async fn direct(path: &Path) -> Result<()> {
    let (name, bytes) = crate::library::upload_payload(path)?;
    let url = direct_link::upload_to_provider(&current_config(), &name, &bytes).await?;
    copy_text(url)
}

async fn drive_link(path: &Path) -> Result<()> {
    engine::upload_and_record(path).await?;
    let name = path.file_name().context("Invalid filename")?;
    let name = crate::drive::sanitize_filename(&name.to_string_lossy());
    let id = engine::recorded(&name).context("Drive file ID not found")?;
    copy_text(crate::library::drive_link(&id).await?)
}

/// Runs shortcut actions without the editor. Blocking.
pub fn run_actions(image: RgbaImage, actions: &[ShortcutAction], meta: CaptureMeta) {
    let copy = actions.contains(&ShortcutAction::CopyImage);
    let target = if actions.contains(&ShortcutAction::DirectLink) {
        Target::DirectLink
    } else if actions.contains(&ShortcutAction::DriveLink) {
        Target::DriveLink
    } else {
        Target::Folder
    };
    let disk = actions.contains(&ShortcutAction::Save) || target != Target::Folder;
    if disk || !copy {
        save_and_finish(&image, target, meta, None);
    }
    if copy {
        match copy_image(&image) {
            Ok(()) if !disk => notify("Screenshot copied to clipboard"),
            Ok(()) => {}
            Err(error) => notify_error(&format!("Could not copy: {error:#}")),
        }
    }
}
