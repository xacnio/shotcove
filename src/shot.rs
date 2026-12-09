//! Capture results.

use crate::{capture, MonitorInfo};
use base64::Engine;
use image::RgbaImage;

#[derive(Clone)]
pub struct WindowCrop {
    /// Position inside the captured image.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub label: String,
    pub icon: Option<std::sync::Arc<gpui::Image>>,
}

#[derive(Default)]
pub struct Meta {
    /// Picked windows open with the background tool.
    pub is_window: bool,
    /// [x, y, w, h] per monitor.
    pub monitor_rects: Vec<[u32; 4]>,
    pub monitor_names: Vec<String>,
    /// Topmost first.
    pub windows: Vec<WindowCrop>,
    pub capture: crate::pipeline::CaptureMeta,
    /// Shortcut background.
    pub background: Option<crate::config::BgTemplate>,
}

pub struct Shot {
    pub image: RgbaImage,
    pub meta: Meta,
}

impl From<RgbaImage> for Shot {
    fn from(image: RgbaImage) -> Self {
        Self {
            image,
            meta: Meta::default(),
        }
    }
}

pub struct Screen {
    pub info: MonitorInfo,
    pub image: RgbaImage,
}

pub fn fullscreen(multi_monitor: bool) -> Result<Shot, String> {
    let captured = if multi_monitor {
        capture::capture_all_monitors()
    } else {
        capture::capture_current_monitor()
    }
    .map_err(|error| format!("Screen capture failed: {error}"))?;
    let (width, height) = (
        captured.image.width() as i32,
        captured.image.height() as i32,
    );
    let all = capture::list_windows();
    let rects: Vec<[i32; 4]> = all.iter().map(|w| [w.x, w.y, w.w, w.h]).collect();
    let icons = crate::engine::directory()
        .ok()
        .map(|directory| crate::icon_cache::IconCache::new(&directory));
    let windows = all
        .into_iter()
        .enumerate()
        .filter(|(_, window)| window.w > 100 && window.h > 100)
        .filter_map(|(index, window)| {
            let x = window.x - captured.origin_x;
            let y = window.y - captured.origin_y;
            if x + window.w <= 0 || x >= width || y + window.h <= 0 || y >= height {
                return None;
            }
            if is_covered(rects[index], &rects[..index]) {
                return None;
            }
            let icon = icons.as_ref().and_then(|icons| {
                icons.cache_from_hwnd(&window.app, window.id);
                let png = base64::engine::general_purpose::STANDARD
                    .decode(icons.get_base64(&window.app)?)
                    .ok()?;
                Some(std::sync::Arc::new(gpui::Image::from_bytes(
                    gpui::ImageFormat::Png,
                    png,
                )))
            });
            Some(WindowCrop {
                icon,
                x,
                y,
                w: window.w,
                h: window.h,
                label: if window.title.is_empty() {
                    window.app
                } else {
                    window.title
                },
            })
        })
        .collect();
    Ok(Shot {
        meta: Meta {
            is_window: false,
            monitor_rects: if multi_monitor {
                captured.monitor_rects
            } else {
                Vec::new()
            },
            monitor_names: if multi_monitor {
                captured.monitor_names
            } else {
                Vec::new()
            },
            windows,
            ..Default::default()
        },
        image: captured.image,
    })
}

pub fn screens(multi_monitor: bool) -> Result<Vec<Screen>, String> {
    let mut monitors = capture::list_monitors();
    if !multi_monitor {
        let (x, y) = capture::cursor_position();
        let under_cursor = monitors
            .iter()
            .position(|m| x >= m.x && x < m.x + m.w as i32 && y >= m.y && y < m.y + m.h as i32);
        if let Some(index) = under_cursor {
            monitors = vec![monitors.swap_remove(index)];
        } else {
            monitors.truncate(1);
        }
    }
    if monitors.is_empty() {
        return Err("No monitors found".into());
    }
    monitors
        .into_iter()
        .map(|info| {
            let image = monitor_image(&info)?;
            Ok(Screen { info, image })
        })
        .collect()
}

pub fn monitor_image(info: &MonitorInfo) -> Result<RgbaImage, String> {
    capture::capture_monitor_at(info.x + info.w as i32 / 2, info.y + info.h as i32 / 2)
        .map(|shot| shot.image)
        .map_err(|error| format!("Screen capture failed: {error}"))
}

/// Parts of `a` outside `b`, as [x, y, w, h].
pub fn subtract_rect(a: [i32; 4], b: [i32; 4]) -> Vec<[i32; 4]> {
    let [ax, ay, aw, ah] = a;
    let [bx, by, bw, bh] = b;
    let (ax2, ay2, bx2, by2) = (ax + aw, ay + ah, bx + bw, by + bh);
    if bx >= ax2 || bx2 <= ax || by >= ay2 || by2 <= ay {
        return vec![a];
    }
    let mut out = Vec::with_capacity(4);
    if by > ay {
        out.push([ax, ay, aw, by - ay]);
    }
    if by2 < ay2 {
        out.push([ax, by2, aw, ay2 - by2]);
    }
    let (top, bottom) = (by.max(ay), by2.min(ay2));
    if bx > ax {
        out.push([ax, top, bx - ax, bottom - top]);
    }
    if bx2 < ax2 {
        out.push([bx2, top, ax2 - bx2, bottom - top]);
    }
    out
}

pub fn uncovered(target: [i32; 4], covers: &[[i32; 4]]) -> Vec<[i32; 4]> {
    covers.iter().fold(vec![target], |left, &cover| {
        left.into_iter()
            .flat_map(|rect| subtract_rect(rect, cover))
            .collect()
    })
}

fn is_covered(target: [i32; 4], covers: &[[i32; 4]]) -> bool {
    uncovered(target, covers).is_empty()
}

#[cfg(test)]
mod tests {
    use super::uncovered;

    #[test]
    fn covered_windows_leave_nothing_to_pick() {
        assert!(uncovered([10, 10, 100, 100], &[[0, 0, 60, 200], [60, 0, 60, 200]]).is_empty());
        assert_eq!(uncovered([0, 0, 10, 10], &[[0, 0, 10, 4]]), [[0, 4, 10, 6]]);
    }
}
