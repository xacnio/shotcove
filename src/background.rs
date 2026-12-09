//! Background padding for captures that skip the editor.

use crate::{capture, config::BgTemplate};
use image::RgbaImage;

/// Parses "#rrggbb"; black if malformed.
fn parse_hex_color(s: &str) -> (f32, f32, f32) {
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return (0.0, 0.0, 0.0);
    }
    let part = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0) as f32;
    (part(0), part(2), part(4))
}

/// Gradient position (0..1), with CSS `linear-gradient` angles.
fn gradient_t(x: f32, y: f32, w: f32, h: f32, angle_deg: f32) -> f32 {
    let rad = (angle_deg - 90.0).to_radians();
    let (dx, dy) = (rad.cos(), rad.sin());
    let cx = x - w / 2.0;
    let cy = y - h / 2.0;
    let proj = cx * dx + cy * dy;
    let max_proj = (w.abs() * dx.abs() + h.abs() * dy.abs()) / 2.0;
    if max_proj <= 0.0 {
        0.5
    } else {
        ((proj / max_proj) + 1.0) / 2.0
    }
}

fn round_corners_alpha(image: &mut RgbaImage, radius: u32) {
    if radius == 0 {
        return;
    }
    let (w, h) = (image.width() as i32, image.height() as i32);
    let r = (radius as i32).min(w / 2).min(h / 2);
    for py in 0..h {
        for px in 0..w {
            if capture::is_outside_rounded_corner(px, py, w, h, r) {
                image.get_pixel_mut(px as u32, py as u32).0[3] = 0;
            }
        }
    }
}

/// Adds background and padding; transparent pixels show the background.
pub fn apply_background_padding(mut image: RgbaImage, tpl: &BgTemplate) -> RgbaImage {
    round_corners_alpha(&mut image, tpl.border_radius);

    let (w, h) = (image.width(), image.height());
    let padding = tpl.padding.max(1);
    let new_w = w + 2 * padding;
    let new_h = h + 2 * padding;
    let (r1, g1, b1) = parse_hex_color(&tpl.color1);
    let (r2, g2, b2) = parse_hex_color(&tpl.color2);
    let solid = tpl.bg_type == "solid";

    let mut bg = RgbaImage::new(new_w, new_h);
    for (x, y, pixel) in bg.enumerate_pixels_mut() {
        let (r, g, b) = if solid {
            (r1, g1, b1)
        } else {
            let t = gradient_t(x as f32, y as f32, new_w as f32, new_h as f32, tpl.angle);
            (r1 + (r2 - r1) * t, g1 + (g2 - g1) * t, b1 + (b2 - b1) * t)
        };
        *pixel = image::Rgba([r as u8, g as u8, b as u8, 255]);
    }

    // Layered rounded rects approximate a blurred shadow cheaply.
    if tpl.shadow {
        let steps = 10;
        for i in 0..steps {
            let spread = (steps - i) as i32 * 2;
            let alpha = (10 + i * 6).min(120) as u32;
            let (x0, y0) = (padding as i32 - spread, padding as i32 - spread);
            let (x1, y1) = ((padding + w) as i32 + spread, (padding + h) as i32 + spread);
            for y in y0.max(0)..y1.min(new_h as i32) {
                for x in x0.max(0)..x1.min(new_w as i32) {
                    let dst = bg.get_pixel_mut(x as u32, y as u32);
                    let inv = 255 - alpha;
                    dst.0[0] = ((dst.0[0] as u32 * inv) / 255) as u8;
                    dst.0[1] = ((dst.0[1] as u32 * inv) / 255) as u8;
                    dst.0[2] = ((dst.0[2] as u32 * inv) / 255) as u8;
                }
            }
        }
    }

    // Skip transparent pixels so the background shows.
    for (x, y, src) in image.enumerate_pixels() {
        let a = src[3] as u32;
        if a == 0 {
            continue;
        }
        let bx = x + padding;
        let by = y + padding;
        if a == 255 {
            bg.put_pixel(bx, by, *src);
        } else {
            let dst = *bg.get_pixel(bx, by);
            let inv = 255 - a;
            bg.put_pixel(
                bx,
                by,
                image::Rgba([
                    ((src[0] as u32 * a + dst[0] as u32 * inv) / 255) as u8,
                    ((src[1] as u32 * a + dst[1] as u32 * inv) / 255) as u8,
                    ((src[2] as u32 * a + dst[2] as u32 * inv) / 255) as u8,
                    255,
                ]),
            );
        }
    }
    bg
}
