//! Store and website screenshots: `cargo run -- --store-screenshots`.
//!
//! One sandboxed process per language renders demo content only, saving 1366x768 pictures under
//! `store-screenshots/{language}/`. The English ones also replace the website's pictures.

mod demo;

use super::with_gallery;
use crate::{capture, config::BgTemplate, editor, shot::Shot, ui};
use anyhow::{Context as _, Result};
use gpui::*;
use image::{imageops, RgbaImage};
use std::{path::Path, process::Command, time::Duration};

const FLAG: &str = "--store-screenshots";
const WIDTH: u32 = 1366;
const HEIGHT: u32 = 768;

/// Handles the flag. Returns `true` when this process only started one per language.
pub fn launch() -> bool {
    let Some(argument) = std::env::args().find(|argument| argument.starts_with(FLAG)) else {
        return false;
    };
    if let Some((_, language)) = argument.split_once('=') {
        demo::prepare(language).expect("prepare the demo content");
        return false;
    }
    let program = std::env::current_exe().expect("own path");
    for language in ["en", "tr"] {
        match Command::new(&program)
            .arg(format!("{FLAG}={language}"))
            .status()
        {
            Ok(status) if status.success() => {}
            result => eprintln!("screenshots for {language} failed: {result:?}"),
        }
    }
    true
}

/// Renders every scene, then quits.
pub fn run(cx: &mut App) {
    cx.spawn(async move |cx| {
        if let Err(error) = scenes(cx).await {
            eprintln!("store screenshots: {error:#}");
        }
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

async fn pause(cx: &AsyncApp, milliseconds: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(milliseconds))
        .await;
}

async fn scenes(cx: &mut AsyncApp) -> Result<()> {
    let language = std::env::var("SHOTCOVE_STORE_SCREENSHOTS")?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = root.join("store-screenshots").join(&language);
    let website = (language == "en").then(|| root.join("website/public/screenshots"));
    std::fs::create_dir_all(&output)?;
    let save = |picture: &RgbaImage, name: &str, web: Option<&str>| -> Result<()> {
        picture.save(output.join(name))?;
        if let (Some(folder), Some(web)) = (&website, web) {
            picture.save(folder.join(web))?;
        }
        Ok(())
    };

    pause(cx, 500).await;
    let main = cx
        .update(|cx| cx.windows().first().copied())?
        .context("no main window")?;
    resize(cx, main)?;
    cx.update(|cx| {
        with_gallery(cx, |gallery, _, cx| {
            gallery.view.drive_quota = Some((Some(15 << 30), 289 << 20));
            gallery.view.drive_loaded = true;
            cx.notify();
        })
    })?;
    pause(cx, 3000).await;
    let gallery = grab(cx, main)?;
    save(&gallery, "01-gallery.png", Some("gallery.webp"))?;

    let mut shot = Shot::from(gallery);
    shot.meta.background = Some(BgTemplate {
        color1: "#3b82f6".into(),
        color2: "#06b6d4".into(),
        ..Default::default()
    });
    cx.update(|cx| editor::open_window(shot, None, cx))?
        .map_err(anyhow::Error::msg)?;
    pause(cx, 500).await;
    let editor = cx
        .update(|cx| {
            cx.windows()
                .into_iter()
                .find(|window| window.window_id() != main.window_id())
        })?
        .context("no editor window")?;
    resize(cx, editor)?;
    pause(cx, 2500).await;
    save(&grab(cx, editor)?, "02-editor.png", Some("editor.webp"))?;
    editor.update(cx, |_, window, _| window.remove_window())?;

    for (page, name, web) in [
        ("shortcuts", "03-settings-shortcuts.png", "shortcuts.webp"),
        ("drive", "04-settings-drive.png", ""),
        ("link", "05-settings-links.png", "direct-link.webp"),
    ] {
        cx.update(|cx| {
            with_gallery(cx, |gallery, window, cx| {
                gallery.open_settings(window, cx);
                if let Some((settings, _)) = &gallery.settings {
                    settings.update(cx, |settings, cx| settings.show_page(page, cx));
                }
            })
        })?;
        pause(cx, 1500).await;
        let web = Some(web).filter(|web| !web.is_empty());
        save(&grab(cx, main)?, name, web)?;
    }
    Ok(())
}

fn resize(cx: &mut AsyncApp, handle: AnyWindowHandle) -> Result<()> {
    handle.update(cx, |_, window, _| {
        window.resize(size(px(WIDTH as f32), px(HEIGHT as f32)))
    })
}

/// The window's own pixels, whatever covers it.
fn grab(cx: &mut AsyncApp, handle: AnyWindowHandle) -> Result<RgbaImage> {
    let id = handle
        .update(cx, |_, window, _| ui::window_id(window))?
        .context("no window handle")?;
    let target = capture::WinInfo {
        id,
        title: String::new(),
        app: String::new(),
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };
    let picture = capture::capture_window_raw(&target, 0, 0)?;
    if picture.dimensions() == (WIDTH, HEIGHT) {
        return Ok(picture);
    }
    Ok(imageops::resize(
        &picture,
        WIDTH,
        HEIGHT,
        imageops::FilterType::Lanczos3,
    ))
}
