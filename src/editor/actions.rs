//! Saving, copying, uploading, templates, tags, presets and fonts.

use super::{
    model::{Background, Op},
    popups::google_font_id,
    prefs::{self, CustomFont, Preset},
    raster, text, Editor,
};
use crate::{
    config::ImageFormat,
    engine,
    i18n::t,
    pipeline::{self, CaptureMeta, Target},
};
use anyhow::{Context as _, Result};
use gpui::{Context, Window};
use image::RgbaImage;
use std::{
    borrow::Cow,
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Data needed to flatten the picture off the UI thread.
struct Snapshot {
    base: Arc<RgbaImage>,
    bg: Background,
    ops: Vec<Op>,
    monitors: Vec<[u32; 4]>,
}

impl Snapshot {
    fn flatten(&self) -> RgbaImage {
        raster::Scene {
            base: &self.base,
            bg: self.bg,
            ops: &self.ops,
            monitors: &self.monitors,
        }
        .flatten()
    }
}

/// Saves in `format` and copies the file.
fn copy_file(image: &RgbaImage, meta: CaptureMeta, format: ImageFormat) -> Result<String> {
    let path = pipeline::store(image, meta, Some(format))?;
    engine::enqueue(vec![path.clone()]);
    arboard::Clipboard::new()?
        .set()
        .file_list(&[path.as_path()])?;
    Ok(path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// Registered or downloading font families.
static FONTS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn claim_font(name: &str) -> bool {
    FONTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(name.to_owned())
}

fn release_font(name: &str) {
    if let Some(fonts) = FONTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        fonts.remove(name);
    }
}

fn font_folder() -> Result<PathBuf> {
    Ok(engine::directory()?.join("cache").join("fonts"))
}

fn cached_faces(folder: &Path, name: &str) -> Vec<Vec<u8>> {
    (0..4)
        .filter_map(|i| std::fs::read(folder.join(format!("{name}-{i}.ttf"))).ok())
        .collect()
}

fn stylesheet_url(name: &str) -> String {
    format!(
        "https://fonts.googleapis.com/css2?family={}:ital,wght@0,400;0,700;1,400;1,700&display=swap",
        name.replace(' ', "+")
    )
}

fn face_urls(stylesheet: &str) -> Vec<&str> {
    stylesheet
        .split("url(")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .map(|url| url.trim_matches(['\'', '"']))
        .filter(|url| url.starts_with("https://fonts.gstatic.com/"))
        .collect()
}

/// From cache or Google Fonts.
fn google_faces(name: &str) -> Result<Vec<Vec<u8>>> {
    let folder = font_folder()?;
    let cached = cached_faces(&folder, name);
    if !cached.is_empty() {
        return Ok(cached);
    }
    // No network in tests or sandbox.
    anyhow::ensure!(
        !cfg!(test) && engine::sandbox().is_none(),
        "downloads are off"
    );
    let faces = engine::runtime().block_on(async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()?;
        // Without a browser user agent the service returns TrueType.
        let stylesheet = client
            .get(stylesheet_url(name))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let mut faces = Vec::new();
        for url in face_urls(&stylesheet).into_iter().take(4) {
            let bytes = client
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await?;
            faces.push(bytes.to_vec());
        }
        anyhow::Ok(faces)
    })?;
    anyhow::ensure!(!faces.is_empty(), "no font files");
    std::fs::create_dir_all(&folder).context("font cache")?;
    for (index, face) in faces.iter().enumerate() {
        std::fs::write(folder.join(format!("{name}-{index}.ttf")), face)?;
    }
    Ok(faces)
}

fn register(faces: Vec<Vec<u8>>, cx: &mut gpui::App) {
    for face in &faces {
        text::add_font(face.clone());
    }
    if let Err(error) = cx
        .text_system()
        .add_fonts(faces.into_iter().map(Cow::Owned).collect())
    {
        log::warn!("cannot register a font: {error}");
    }
}

/// Registers the downloaded fonts added in an earlier session.
pub fn restore_fonts(fonts: &[CustomFont], cx: &mut gpui::App) {
    if fonts.is_empty() {
        return;
    }
    let Ok(folder) = font_folder() else { return };
    for font in fonts {
        if claim_font(&font.label) {
            let faces = cached_faces(&folder, &font.label);
            if faces.is_empty() {
                release_font(&font.label);
            } else {
                register(faces, cx);
            }
        }
    }
}

impl Editor {
    pub(crate) fn show_toast(
        &mut self,
        message: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.toast_id += 1;
        let id = self.toast_id;
        self.toast = Some((id, message.into()));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2500))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|(shown, _)| *shown == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn error_toast(&mut self, error: impl std::fmt::Display, cx: &mut Context<Self>) {
        self.show_toast(format!("{} {error}", t("editor.toast.error")), cx);
    }

    fn snapshot(&mut self) -> Snapshot {
        self.session.commit_text();
        let scene = self.session.scene();
        Snapshot {
            bg: scene.bg,
            monitors: scene.monitors.to_vec(),
            ops: scene.ops.to_vec(),
            base: self.session.base.clone(),
        }
    }

    /// Closes at once; saving continues in the background.
    pub(crate) fn finish(
        &mut self,
        target: Target,
        format: Option<ImageFormat>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.template.is_some() {
            return;
        }
        self.busy = true;
        let snapshot = self.snapshot();
        let meta = self.meta.capture.clone();
        cx.background_executor()
            .spawn(
                async move { pipeline::save_and_finish(&snapshot.flatten(), target, meta, format) },
            )
            .detach();
        window.remove_window();
    }

    fn clipboard_job(
        &mut self,
        job: impl FnOnce() -> Result<()> + Send + 'static,
        done: Option<gpui::SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        let job = cx.background_executor().spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        if let Some(message) = done {
                            this.show_toast(message, cx);
                        }
                    }
                    Err(error) => this.error_toast(format!("{error:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn copy(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.template.is_some() {
            return;
        }
        let snapshot = self.snapshot();
        self.clipboard_job(
            move || pipeline::copy_image(&snapshot.flatten()),
            Some(t("editor.toast.copied")),
            cx,
        );
    }

    /// "Copy as"
    pub(crate) fn copy_as(&mut self, format: ImageFormat, cx: &mut Context<Self>) {
        if self.busy || self.template.is_some() {
            return;
        }
        let snapshot = self.snapshot();
        let meta = CaptureMeta {
            tags: Vec::new(),
            ..self.meta.capture.clone()
        };
        self.clipboard_job(
            move || {
                let name = copy_file(&snapshot.flatten(), meta, format)?;
                pipeline::notify(&format!("File copied to clipboard ✓ ({name})"));
                Ok(())
            },
            None,
            cx,
        );
    }

    pub(crate) fn copy_and_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.template.is_some() {
            return;
        }
        self.busy = true;
        let snapshot = self.snapshot();
        let meta = self.meta.capture.clone();
        cx.background_executor()
            .spawn(async move {
                let image = snapshot.flatten();
                match pipeline::copy_image(&image) {
                    Ok(()) => pipeline::save_and_finish(&image, Target::Folder, meta, None),
                    Err(error) => pipeline::notify_error(&format!("Could not copy: {error:#}")),
                }
            })
            .detach();
        window.remove_window();
    }

    pub(crate) fn save_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = self.template.clone() else {
            return;
        };
        let template = self.session.prefs.bg.template();
        match crate::application::save_bg_template(cx, &slot, template) {
            Ok(()) => window.remove_window(),
            Err(error) => self.error_toast(error, cx),
        }
    }

    pub(crate) fn toggle_tag(&mut self, id: &str) {
        let tags = &mut self.meta.capture.tags;
        match tags.iter().position(|tag| tag == id) {
            Some(index) => {
                tags.remove(index);
            }
            None => tags.push(id.to_owned()),
        }
        // New captures are tagged on save.
        if let Some(filename) = &self.filename {
            if !cfg!(test) {
                crate::library::set_tags(filename, tags.clone());
            }
        }
    }

    /// Re-read, to keep other windows' presets.
    fn change_presets(&mut self, change: impl FnOnce(&mut Vec<Preset>)) {
        let mut saved = prefs::load();
        if cfg!(test) {
            saved.grad_presets = self.grad_presets.clone();
        }
        change(&mut saved.grad_presets);
        prefs::store(&saved);
        self.grad_presets = saved.grad_presets;
    }

    pub(crate) fn add_preset(&mut self) {
        let bg = &self.session.prefs.bg;
        let current = Preset {
            color1: bg.color1,
            color2: bg.color2,
            color3: bg.color3,
            angle: bg.angle,
        };
        self.change_presets(|presets| {
            presets.retain(|preset| !preset.same_colors(&current));
            presets.insert(0, current);
        });
    }

    pub(crate) fn remove_preset(&mut self, index: usize) {
        let Some(removed) = self.grad_presets.get(index).copied() else {
            return;
        };
        self.change_presets(|presets| presets.retain(|preset| !preset.same_colors(&removed)));
    }

    fn change_fonts(&mut self, change: impl FnOnce(&mut Vec<CustomFont>)) {
        let mut saved = prefs::load();
        if cfg!(test) {
            saved.custom_fonts = self.custom_fonts.clone();
        }
        change(&mut saved.custom_fonts);
        prefs::store(&saved);
        self.custom_fonts = saved.custom_fonts;
        self.refresh_fonts();
    }

    pub(crate) fn add_google_font(&mut self, name: gpui::SharedString, cx: &mut Context<Self>) {
        let wanted = name.to_string();
        let task = cx
            .background_executor()
            .spawn(async move { google_faces(&wanted) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(faces) => {
                        if claim_font(&name) {
                            register(faces, cx);
                        }
                        let id = google_font_id(&name);
                        let font = CustomFont {
                            id: id.clone(),
                            label: name.to_string(),
                        };
                        this.change_fonts(|fonts| {
                            if !fonts.iter().any(|f| f.id == font.id) {
                                fonts.push(font);
                            }
                        });
                        this.session.set_font_kind(id);
                    }
                    Err(error) => {
                        log::warn!("cannot load the font {name}: {error:#}");
                        this.show_toast(t("editor.toast.fontLoadError"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lazily loads fonts visible in the picker.
    pub(crate) fn preview_font(&mut self, name: &str, cx: &mut Context<Self>) {
        if cfg!(test) || engine::sandbox().is_some() || !claim_font(name) {
            return;
        }
        let name = name.to_owned();
        let wanted = name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { google_faces(&wanted) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |_, cx| {
                match result {
                    Ok(faces) => register(faces, cx),
                    Err(_) => release_font(&name),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remove_font(&mut self, id: &str) {
        self.change_fonts(|fonts| fonts.retain(|font| font.id != id));
        if self.session.prefs.font_kind == id {
            self.session.set_font_kind(text::SYSTEM_FONTS[0].0.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_stylesheets_are_requested_and_read_like_a_browser_link() {
        assert_eq!(
            stylesheet_url("Open Sans"),
            "https://fonts.googleapis.com/css2?family=Open+Sans:ital,wght@0,400;0,700;1,400;1,700&display=swap"
        );
        let css = "src: url(https://fonts.gstatic.com/s/a.ttf) format('truetype');\n\
                   src: url('https://fonts.gstatic.com/s/b.ttf'); x: url(https://other/c.ttf)";
        assert_eq!(
            face_urls(css),
            [
                "https://fonts.gstatic.com/s/a.ttf",
                "https://fonts.gstatic.com/s/b.ttf"
            ]
        );
    }
}
