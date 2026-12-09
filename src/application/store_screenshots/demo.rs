//! The demo library, tags and account the screenshots show.

use crate::{
    application::{dialogs::legal_version, updates},
    config, engine,
    icon_cache::IconCache,
    library::FAVORITE,
    meta::{MetaStore, ScreenshotMeta},
    tag::{Tag, TagStore},
};
use anyhow::Result;
use chrono::{Duration, Utc};
use image::{Rgba, RgbaImage};
use serde_json::json;
use std::path::Path;

/// Writes the demo content into a fresh sandbox and points this process at it.
pub fn prepare(language: &str) -> Result<()> {
    let root = std::env::temp_dir()
        .join("shotcove-store-screenshots")
        .join(language);
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("config");
    let pictures = root.join("library");
    std::fs::create_dir_all(data.join("cache"))?;
    std::fs::create_dir_all(&pictures)?;
    std::env::set_var("SHOTCOVE_SANDBOX_DIR", &data);
    std::env::set_var("SHOTCOVE_STORE_SCREENSHOTS", language);

    let settings = config::Settings {
        language: language.into(),
        screenshots_dir: pictures.to_string_lossy().into_owned(),
        onboarded: true,
        auto_update: false,
        accepted_legal_version: legal_version(),
        last_seen_version: updates::VERSION.into(),
        ..Default::default()
    };
    std::fs::write(
        data.join("settings.json"),
        serde_json::to_vec_pretty(&settings)?,
    )?;

    let turkish = language == "tr";
    tags(&data, turkish);
    library(&data, &pictures, turkish)?;
    engine::drive().set_demo_account(
        "shotcove@xacnio.dev",
        if turkish {
            "Demo Kullanıcı"
        } else {
            "Demo User"
        },
    );
    Ok(())
}

fn tags(data: &Path, turkish: bool) {
    let tags = [
        ("work", "Work", "İş", "#f59e0b"),
        ("design", "Design", "Tasarım", "#8b5cf6"),
        ("bug", "Bug", "Hata", "#ef4444"),
    ]
    .map(|(id, english, local, color)| Tag {
        id: id.into(),
        name: if turkish { local } else { english }.into(),
        color: color.into(),
    });
    TagStore::load(data.to_owned()).save(tags.to_vec());
}

#[derive(Clone, Copy)]
enum Scene {
    Website,
    Code,
    Files,
    Document,
    Dashboard,
    Terminal,
}

/// English title, Turkish title, application, tag, hours ago, picture, accent.
type Item = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    i64,
    Scene,
    u32,
);

#[rustfmt::skip]
const ITEMS: [Item; 12] = [
    ("Landing page hero", "Açılış sayfası görseli", "chrome", Some("design"), 2, Scene::Website, 0x6366f1),
    ("Code review", "Kod incelemesi", "Code", Some("work"), 3, Scene::Code, 0x22c55e),
    ("Sales dashboard", "Satış panosu", "chrome", Some("work"), 5, Scene::Dashboard, 0xf59e0b),
    ("Downloads folder", "İndirilenler klasörü", "explorer", None, 7, Scene::Files, 0x38bdf8),
    ("Meeting notes", "Toplantı notları", "notepad", Some("work"), 26, Scene::Document, 0x64748b),
    ("Deploy log", "Dağıtım günlüğü", "powershell", Some("bug"), 28, Scene::Terminal, 0x0ea5e9),
    ("Pricing page", "Fiyatlandırma sayfası", "chrome", Some("design"), 30, Scene::Website, 0xec4899),
    ("Crash report", "Çökme raporu", "Code", Some("bug"), 33, Scene::Code, 0xef4444),
    ("Weekly report", "Haftalık rapor", "chrome", None, 74, Scene::Dashboard, 0x14b8a6),
    ("Project files", "Proje dosyaları", "explorer", None, 76, Scene::Files, 0xa78bfa),
    ("Release notes", "Sürüm notları", "notepad", None, 79, Scene::Document, 0xf97316),
    ("Build output", "Derleme çıktısı", "powershell", Some("work"), 81, Scene::Terminal, 0x84cc16),
];

fn library(data: &Path, pictures: &Path, turkish: bool) -> Result<()> {
    let metadata = MetaStore::load(data.to_owned());
    let icons = IconCache::new(data);
    let mut uploaded = serde_json::Map::new();
    let mut remote = Vec::new();
    for (index, (english, local, app, tag, hours, scene, accent)) in ITEMS.into_iter().enumerate() {
        let taken = Utc::now() - Duration::hours(hours) - Duration::minutes(index as i64 * 7);
        let name = format!("{}.png", taken.format("%Y-%m-%d_%H-%M-%S-%3f"));
        let path = pictures.join(&name);
        draw(scene, accent).save(&path)?;

        let mut tags: Vec<String> = tag.into_iter().map(str::to_owned).collect();
        if matches!(index, 0 | 2) {
            tags.push(FAVORITE.into());
        }
        metadata.set(
            name.clone(),
            ScreenshotMeta {
                title: Some(if turkish { local } else { english }.into()),
                app: Some(app.into()),
                created: Some(taken.timestamp()),
                tags,
            },
        );
        if let Some(program) = program(app) {
            icons.cache_from_exe_path(app, &program);
        }
        // One stays local, so both states are visible.
        if index != 1 {
            let id = format!("demo-{index}");
            remote.push(json!({
                "id": id,
                "name": name,
                "created_time": taken.to_rfc3339(),
                "web_view_link": null,
                "size": std::fs::metadata(&path)?.len().to_string(),
            }));
            uploaded.insert(name, id.into());
        }
    }
    std::fs::write(data.join("uploaded.json"), serde_json::to_vec(&uploaded)?)?;
    std::fs::write(
        data.join("cache/drive_list.json"),
        serde_json::to_vec(&json!({ "cached_at": Utc::now().timestamp(), "files": remote }))?,
    )?;
    Ok(())
}

/// An installed program whose icon stands for `app`.
fn program(app: &str) -> Option<String> {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let candidates = match app {
        "chrome" => vec![
            r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".into(),
        ],
        "Code" => vec![
            format!(r"{local}\Programs\Microsoft VS Code\Code.exe"),
            r"C:\Windows\System32\notepad.exe".into(),
        ],
        "explorer" => vec![r"C:\Windows\explorer.exe".into()],
        "powershell" => {
            vec![r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".into()]
        }
        _ => vec![r"C:\Windows\System32\notepad.exe".into()],
    };
    candidates
        .into_iter()
        .find(|path: &String| Path::new(path).exists())
}

fn color(rgb: u32) -> Rgba<u8> {
    let [_, r, g, b] = rgb.to_be_bytes();
    Rgba([r, g, b, 255])
}

/// A filled rectangle with rounded corners.
fn block(picture: &mut RgbaImage, [x, y, w, h]: [u32; 4], radius: u32, rgb: u32) {
    for row in 0..h {
        for column in 0..w {
            let dx = radius.saturating_sub(column.min(w - 1 - column));
            let dy = radius.saturating_sub(row.min(h - 1 - row));
            if dx * dx + dy * dy <= radius * radius {
                picture.put_pixel(x + column, y + row, color(rgb));
            }
        }
    }
}

/// A mock window: shapes only, so it needs no text or real content.
fn draw(scene: Scene, accent: u32) -> RgbaImage {
    let (page, panel, ink, faint) = match scene {
        Scene::Code | Scene::Terminal => (0x12141c, 0x1b1e29, 0x8b93a7, 0x353a4a),
        Scene::Dashboard => (0x171a24, 0x222634, 0xc9cfdd, 0x3a4053),
        _ => (0xf5f6fa, 0xffffff, 0x2b3040, 0xd5d9e4),
    };
    let mut picture = RgbaImage::from_pixel(1280, 800, color(page));
    let p = &mut picture;
    block(p, [0, 0, 1280, 56], 0, panel);
    for (index, dot) in [0xff5f57, 0xfebc2e, 0x28c840].into_iter().enumerate() {
        block(p, [24 + index as u32 * 28, 20, 16, 16], 8, dot);
    }
    block(p, [440, 18, 400, 20], 10, faint);
    match scene {
        Scene::Website => {
            block(p, [0, 56, 1280, 420], 0, accent);
            block(p, [320, 150, 640, 44], 12, 0xffffff);
            block(p, [390, 214, 500, 44], 12, 0xffffff);
            block(p, [440, 292, 400, 18], 9, 0xe8e9ff);
            block(p, [540, 350, 200, 56], 28, 0x14161f);
            for card in 0..3 {
                let x = 80 + card * 390;
                block(p, [x, 520, 340, 220], 18, panel);
                block(p, [x + 28, 548, 56, 56], 14, accent);
                block(p, [x + 28, 632, 220, 20], 10, ink);
                block(p, [x + 28, 670, 280, 12], 6, faint);
                block(p, [x + 28, 696, 240, 12], 6, faint);
            }
        }
        Scene::Code => {
            block(p, [0, 56, 260, 744], 0, panel);
            for line in 0..14 {
                block(p, [32, 96 + line * 44, 120 + line * 37 % 90, 14], 7, faint);
            }
            let tints = [accent, 0x7aa2f7, ink, 0xbb9af7, faint];
            for line in 0..19 {
                let y = 92 + line * 36;
                let mut x = 330 + [0, 36, 72, 72, 36][line as usize % 5];
                block(p, [292, y, 18, 14], 4, faint);
                for word in 0..1 + (line * 7 + 3) % 4 {
                    let width = 50 + (line * 31 + word * 53) % 150;
                    block(p, [x, y, width, 14], 7, tints[(line + word) as usize % 5]);
                    x += width + 16;
                }
            }
        }
        Scene::Terminal => {
            for line in 0..20 {
                let y = 90 + line * 34;
                block(p, [40, y, 14, 14], 3, accent);
                block(p, [72, y, 160 + line * 97 % 520, 14], 7, ink);
                if line % 4 == 0 {
                    block(p, [920, y, 120, 14], 7, accent);
                }
            }
        }
        Scene::Files => {
            block(p, [0, 56, 270, 744], 0, 0xeceef5);
            for line in 0..9 {
                block(p, [32, 100 + line * 52, 22, 22], 6, faint);
                block(p, [70, 104 + line * 52, 110 + line * 29 % 70, 14], 7, ink);
            }
            for index in 0..15 {
                let x = 320 + index % 5 * 188;
                let y = 100 + index / 5 * 220;
                block(p, [x, y, 130, 24], 8, accent);
                block(p, [x, y + 16, 150, 110], 12, accent);
                block(p, [x + 20, y + 146, 110, 14], 7, ink);
            }
        }
        Scene::Document => {
            block(p, [250, 90, 780, 710], 12, panel);
            block(p, [320, 150, 420, 36], 8, ink);
            block(p, [320, 208, 160, 8], 4, accent);
            for line in 0..15 {
                let width = if line % 5 == 4 {
                    340
                } else {
                    600 + line * 41 % 40
                };
                block(p, [320, 256 + line * 34, width, 14], 7, faint);
            }
        }
        Scene::Dashboard => {
            for card in 0..4 {
                let x = 40 + card * 306;
                block(p, [x, 90, 282, 130], 18, panel);
                block(p, [x + 24, 116, 110, 14], 7, faint);
                block(p, [x + 24, 152, 160, 38], 10, ink);
            }
            block(p, [40, 244, 840, 516], 18, panel);
            for bar in 0..12 {
                let height = 100 + (bar * 137 + accent % 97) % 300;
                block(p, [84 + bar * 66, 720 - height, 36, height], 8, accent);
            }
            block(p, [904, 244, 336, 516], 18, panel);
            for row in 0..8 {
                block(p, [932, 280 + row * 58, 34, 34], 17, accent);
                block(p, [982, 290 + row * 58, 200 - row * 17, 14], 7, faint);
            }
        }
    }
    picture
}
