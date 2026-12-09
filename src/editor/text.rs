//! Text as outlines, so preview and export draw identically.

use rustybuzz::ttf_parser::{self, GlyphId, OutlineBuilder};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};
use tiny_skia::{Path, PathBuilder};

/// (stored id, label)
pub const SYSTEM_FONTS: [(&str, &str); 13] = [
    ("Arial, sans-serif", "Arial"),
    ("'Segoe UI', sans-serif", "Segoe UI"),
    ("Verdana, sans-serif", "Verdana"),
    ("Tahoma, sans-serif", "Tahoma"),
    ("'Trebuchet MS', sans-serif", "Trebuchet MS"),
    ("Calibri, sans-serif", "Calibri"),
    ("Impact, Haettenschweiler, sans-serif", "Impact"),
    ("Georgia, serif", "Georgia"),
    ("'Times New Roman', serif", "Times New Roman"),
    ("'Palatino Linotype', serif", "Palatino"),
    ("'Courier New', monospace", "Courier New"),
    ("Consolas, monospace", "Consolas"),
    ("'Comic Sans MS', cursive", "Comic Sans"),
];

/// Fallback for missing glyphs.
const FALLBACKS: [&str; 6] = [
    "Segoe UI",
    "Segoe UI Symbol",
    "Microsoft YaHei",
    "Malgun Gothic",
    "Helvetica",
    "DejaVu Sans",
];

type FaceData = (Arc<Vec<u8>>, u32);

struct Fonts {
    db: fontdb::Database,
    data: HashMap<fontdb::ID, FaceData>,
}

static FONTS: LazyLock<Mutex<Fonts>> = LazyLock::new(|| {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    // Bundled face as the last resort.
    db.load_font_data(include_bytes!("../../assets/fonts/Manrope.ttf").to_vec());
    Mutex::new(Fonts {
        db,
        data: HashMap::new(),
    })
});

fn fonts() -> std::sync::MutexGuard<'static, Fonts> {
    FONTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Loading the font list is slow.
pub fn warm_up() {
    LazyLock::force(&FONTS);
}

pub fn add_font(bytes: Vec<u8>) {
    fonts().db.load_font_data(bytes);
}

/// First family of a CSS font list.
pub fn family_name(id: &str) -> &str {
    id.split(',')
        .next()
        .unwrap_or(id)
        .trim()
        .trim_matches(['\'', '"'])
}

fn generic(name: &str) -> Option<&'static str> {
    Some(match name {
        "sans-serif" => "Arial",
        "serif" => "Times New Roman",
        "monospace" => "Consolas",
        "cursive" => "Comic Sans MS",
        _ => return None,
    })
}

#[derive(Clone)]
struct Face {
    data: FaceData,
    /// Imitate a missing weight or slant.
    fake_bold: bool,
    fake_italic: bool,
}

impl Fonts {
    fn face(&mut self, family: &str, bold: bool, italic: bool) -> Option<Face> {
        let id = self.db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight: if bold {
                fontdb::Weight::BOLD
            } else {
                fontdb::Weight::NORMAL
            },
            stretch: fontdb::Stretch::Normal,
            style: if italic {
                fontdb::Style::Italic
            } else {
                fontdb::Style::Normal
            },
        })?;
        let info = self.db.face(id)?;
        let fake_bold = bold && info.weight.0 < 600;
        let fake_italic = italic && info.style == fontdb::Style::Normal;
        let data = match self.data.get(&id) {
            Some(data) => data.clone(),
            None => {
                let data = self
                    .db
                    .with_face_data(id, |bytes, index| (Arc::new(bytes.to_vec()), index))?;
                self.data.insert(id, data.clone());
                data
            }
        };
        Some(Face {
            data,
            fake_bold,
            fake_italic,
        })
    }

    /// Candidate faces, in order.
    fn chain(&mut self, id: &str, bold: bool, italic: bool) -> Vec<Face> {
        let mut names: Vec<&str> = id
            .split(',')
            .map(|name| name.trim().trim_matches(['\'', '"']))
            .map(|name| generic(name).unwrap_or(name))
            .collect();
        names.push("Arial");
        names.extend(FALLBACKS);
        names.push("Manrope");
        let mut seen = Vec::new();
        names
            .into_iter()
            .filter(|name| {
                let new = !seen.contains(name);
                seen.push(name);
                new
            })
            .filter_map(|name| self.face(name, bold, italic))
            .collect()
    }
}

struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
    skew: f32,
}

impl Outline<'_> {
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.x + (x + y * self.skew) * self.scale,
            self.y - y * self.scale,
        )
    }
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.map(x1, y1), self.map(x, y));
        self.path.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.map(x1, y1), self.map(x2, y2), self.map(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// A laid out line, from the em box top left.
pub struct Line {
    pub ascent: f32,
    pub width: f32,
    /// (byte offset, x) of every position the caret can take.
    pub carets: Vec<(usize, f32)>,
    glyphs: Vec<(usize, GlyphId, f32, f32)>,
    faces: Vec<Face>,
    size: f32,
}

impl Line {
    pub fn caret(&self, byte: usize) -> f32 {
        self.carets
            .iter()
            .rev()
            .find(|(at, _)| *at <= byte)
            .map_or(0., |(_, x)| *x)
    }

    pub fn byte_at(&self, x: f32) -> usize {
        self.carets
            .iter()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map_or(0, |(at, _)| *at)
    }

    /// Glyphs at (x, y) and the fake bold stroke width.
    pub fn path(&self, x: f32, y: f32) -> (Option<Path>, Option<f32>) {
        let mut builder = PathBuilder::new();
        let mut embolden = None;
        for &(face, glyph, glyph_x, glyph_y) in &self.glyphs {
            let face = &self.faces[face];
            let Ok(parsed) = ttf_parser::Face::parse(&face.data.0, face.data.1) else {
                continue;
            };
            if face.fake_bold {
                embolden = Some(self.size / 24.);
            }
            parsed.outline_glyph(
                glyph,
                &mut Outline {
                    path: &mut builder,
                    x: x + glyph_x,
                    y: y + self.ascent - glyph_y,
                    scale: self.size / f32::from(parsed.units_per_em()),
                    skew: if face.fake_italic { 0.2 } else { 0. },
                },
            );
        }
        (builder.finish(), embolden)
    }
}

fn covers(face: &Face, ch: char) -> bool {
    ttf_parser::Face::parse(&face.data.0, face.data.1)
        .is_ok_and(|parsed| parsed.glyph_index(ch).is_some())
}

pub fn layout(text: &str, font: &str, bold: bool, italic: bool, size: f32) -> Line {
    let faces = fonts().chain(font, bold, italic);
    let mut line = Line {
        ascent: size * 0.8,
        width: 0.,
        carets: vec![(0, 0.)],
        glyphs: Vec::new(),
        faces,
        size,
    };
    if let Some(parsed) = line
        .faces
        .first()
        .and_then(|face| ttf_parser::Face::parse(&face.data.0, face.data.1).ok())
    {
        // y is the em box top.
        let ascender = f32::from(parsed.typographic_ascender().unwrap_or(parsed.ascender()));
        let descender = f32::from(parsed.typographic_descender().unwrap_or(parsed.descender()));
        if ascender - descender > 0. {
            line.ascent = size * ascender / (ascender - descender);
        }
    }
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    for (at, ch) in text.char_indices() {
        let face = line.faces.iter().position(|f| covers(f, ch)).unwrap_or(0);
        match runs.last_mut() {
            Some(run) if run.2 == face => run.1 = at + ch.len_utf8(),
            _ => runs.push((at, at + ch.len_utf8(), face)),
        }
    }
    let mut pen = 0.;
    for (start, end, index) in runs {
        let Some(face) = line.faces.get(index) else {
            continue;
        };
        let Some(shaper) = rustybuzz::Face::from_slice(&face.data.0, face.data.1) else {
            continue;
        };
        let scale = size / shaper.units_per_em() as f32;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(&text[start..end]);
        let shaped = rustybuzz::shape(&shaper, &[], buffer);
        for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let byte = start + info.cluster as usize;
            if line.carets.last().is_some_and(|(at, _)| *at < byte) {
                line.carets.push((byte, pen));
            }
            line.glyphs.push((
                index,
                GlyphId(info.glyph_id as u16),
                pen + position.x_offset as f32 * scale,
                position.y_offset as f32 * scale,
            ));
            pen += position.x_advance as f32 * scale;
        }
    }
    line.width = pen;
    // Characters joined into one glyph still get their own caret positions.
    let mut carets = Vec::with_capacity(text.len() + 1);
    let known = std::mem::take(&mut line.carets);
    for (index, &(from, x)) in known.iter().enumerate() {
        let (to, next) = known.get(index + 1).copied().unwrap_or((text.len(), pen));
        let inside: Vec<usize> = text[from..to]
            .char_indices()
            .map(|(i, _)| from + i)
            .collect();
        for (step, &byte) in inside.iter().enumerate() {
            carets.push((byte, x + (next - x) * step as f32 / inside.len() as f32));
        }
    }
    carets.push((text.len(), pen));
    line.carets = carets;
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carets_follow_the_characters_including_turkish_ones() {
        let text = "Ağır iş";
        let line = layout(text, "Arial, sans-serif", false, false, 40.);
        assert_eq!(line.carets.len(), text.chars().count() + 1);
        assert!(line.carets.windows(2).all(|w| w[0].1 < w[1].1));
        assert_eq!(line.caret(text.len()), line.width);
        assert_eq!(line.byte_at(-10.), 0);
        assert_eq!(line.byte_at(1e6), text.len());
        assert!(line.path(0., 0.).0.is_some());
        assert_eq!(family_name("'Segoe UI', sans-serif"), "Segoe UI");
    }
}
