//! Editor preferences kept between windows.

use super::model::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub color: Hex,
    pub size_idx: usize,
    pub stroke_size: f32,
    pub font_kind: String,
    pub font_bold: bool,
    pub font_italic: bool,
    pub font_underline: bool,
    pub text_font_size: f32,
    pub text_bg: TextBg,
    pub text_h_align: HAlign,
    pub text_v_align: VAlign,
    pub arrow_kind: ArrowKind,
    pub shape_kind: Shape,
    pub blur_kind: BlurKind,
    pub bg: Background,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            color: Hex(0xef4444),
            size_idx: 1,
            stroke_size: 2.,
            font_kind: DEFAULT_FONT.into(),
            font_bold: false,
            font_italic: false,
            font_underline: false,
            text_font_size: 28.,
            text_bg: TextBg::None,
            text_h_align: HAlign::Left,
            text_v_align: VAlign::Center,
            arrow_kind: ArrowKind::Classic,
            shape_kind: Shape::Rect,
            blur_kind: BlurKind::Rect,
            bg: Background::default(),
        }
    }
}

impl Prefs {
    pub fn px(&self) -> f32 {
        SIZES[self.size_idx.min(SIZES.len() - 1)]
    }

    pub fn brush_radius(&self) -> f32 {
        (self.px() * 9.).max(14.)
    }

    pub fn blur_block(&self) -> f32 {
        (self.px() * 4.).max(8.)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub color1: Hex,
    pub color2: Hex,
    #[serde(default)]
    pub color3: Option<Hex>,
    #[serde(default = "default_angle")]
    pub angle: f32,
}

fn default_angle() -> f32 {
    135.
}

impl Preset {
    pub fn same_colors(&self, other: &Preset) -> bool {
        (self.color1, self.color2, self.color3) == (other.color1, other.color2, other.color3)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomFont {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    pub prefs: Prefs,
    pub grad_presets: Vec<Preset>,
    pub custom_fonts: Vec<CustomFont>,
}

fn path() -> Option<std::path::PathBuf> {
    // Tests do not touch user preferences.
    if cfg!(test) {
        return None;
    }
    Some(crate::engine::directory().ok()?.join("editor.json"))
}

pub fn load() -> Saved {
    let mut saved: Saved = path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    // Not persisted.
    saved.prefs.bg.enabled = false;
    saved
}

pub fn store(saved: &Saved) {
    let Some(path) = path() else { return };
    let Some(parent) = path.parent() else { return };
    let write = || -> anyhow::Result<()> {
        std::fs::create_dir_all(parent)?;
        std::fs::write(&path, serde_json::to_vec_pretty(saved)?)?;
        Ok(())
    };
    if let Err(error) = write() {
        log::warn!("cannot remember the editor settings: {error}");
    }
}

const fn two(color1: u32, color2: u32) -> Preset {
    Preset {
        color1: Hex(color1),
        color2: Hex(color2),
        color3: None,
        angle: 135.,
    }
}

const fn three(color1: u32, color3: u32, color2: u32) -> Preset {
    Preset {
        color1: Hex(color1),
        color2: Hex(color2),
        color3: Some(Hex(color3)),
        angle: 135.,
    }
}

/// Colourful, dark, light, pastel and three-colour gradients, in that order.
pub const BG_PRESETS: [Preset; 40] = [
    two(0x6366f1, 0xa855f7),
    two(0xf97316, 0xef4444),
    two(0x06b6d4, 0x3b82f6),
    two(0x10b981, 0x14b8a6),
    two(0xf59e0b, 0xf97316),
    two(0xec4899, 0xf43f5e),
    two(0x8b5cf6, 0x06b6d4),
    two(0x22d3ee, 0x818cf8),
    two(0xa3e635, 0x06b6d4),
    two(0xfb7185, 0xc084fc),
    two(0xf472b6, 0xfb923c),
    two(0x34d399, 0x6366f1),
    two(0x1e293b, 0x0f172a),
    two(0x111827, 0x030712),
    two(0x1e1b4b, 0x0f0a2e),
    two(0x042f2e, 0x022c22),
    two(0x312e81, 0x1e1b4b),
    two(0x3b0764, 0x1a0533),
    two(0x450a0a, 0x1c0000),
    two(0x1c1917, 0x0c0a09),
    two(0xffffff, 0xf1f5f9),
    two(0xf8fafc, 0xe2e8f0),
    two(0xe2e8f0, 0x94a3b8),
    two(0xffffff, 0xdbeafe),
    two(0xffffff, 0xede9fe),
    two(0xffffff, 0xd1fae5),
    two(0xfff7ed, 0xfed7aa),
    two(0xfce7f3, 0xede9fe),
    two(0xdbeafe, 0xe0e7ff),
    two(0xd1fae5, 0xcffafe),
    two(0xfef9c3, 0xfde68a),
    two(0xfda4af, 0xc4b5fd),
    three(0xf97316, 0xec4899, 0x8b5cf6),
    three(0x0891b2, 0x0284c7, 0x6366f1),
    three(0xdc2626, 0xea580c, 0xfacc15),
    three(0x4ade80, 0x06b6d4, 0x8b5cf6),
    three(0xfbbf24, 0xf472b6, 0xc084fc),
    three(0xffffff, 0xe0e7ff, 0xc7d2fe),
    three(0xf0fdf4, 0xd1fae5, 0xa7f3d0),
    three(0x0f172a, 0x1e1b4b, 0x312e81),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_keep_stored_names_and_forget_the_background_switch() {
        let mut saved = Saved::default();
        saved.prefs.bg.enabled = true;
        saved.prefs.bg.padding_top = 12;
        let json = serde_json::to_value(&saved).unwrap();
        assert_eq!(json["prefs"]["sizeIdx"], 1);
        assert_eq!(json["prefs"]["bg"]["paddingTop"], 12);
        assert_eq!(json["prefs"]["bg"]["color1"], "#6366f1");
        assert_eq!(json["prefs"]["bg"]["type"], "gradient");
        assert!(json["prefs"]["bg"].get("enabled").is_none());
        // Accept partial files.
        let partial: Saved = serde_json::from_str(r##"{"prefs":{"color":"#000000"}}"##).unwrap();
        assert_eq!(partial.prefs.color, Hex(0));
        assert_eq!(partial.prefs.stroke_size, 2.);
    }
}
