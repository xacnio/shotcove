//! Persists window size and position.

use gpui::{point, px, size, App, Bounds, DisplayId, Pixels, Window, WindowBounds};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Saved {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    maximized: bool,
}

fn path() -> Option<PathBuf> {
    Some(crate::engine::directory().ok()?.join("gpui-windows.json"))
}

fn read() -> BTreeMap<String, Saved> {
    path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Enough of the title bar must be visible to drag.
fn reachable(bounds: Bounds<Pixels>, displays: &[Bounds<Pixels>]) -> bool {
    let handle = point(
        bounds.origin.x + bounds.size.width / 2.,
        bounds.origin.y + px(12.),
    );
    displays.iter().any(|display| display.contains(&handle))
}

/// Saved bounds and display; without it GPUI uses the first monitor.
pub fn restore(label: &str, cx: &App) -> Option<(WindowBounds, DisplayId)> {
    let saved = *read().get(label)?;
    if saved.width < 200. || saved.height < 200. {
        return None;
    }
    let bounds = Bounds::new(
        point(px(saved.x), px(saved.y)),
        size(px(saved.width), px(saved.height)),
    );
    let displays = cx.displays();
    let areas: Vec<_> = displays.iter().map(|display| display.bounds()).collect();
    if !reachable(bounds, &areas) {
        return None;
    }
    let screen = displays
        .iter()
        .find(|display| display.bounds().contains(&bounds.center()))?;
    let bounds = if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    Some((bounds, screen.id()))
}

pub fn remember(label: &str, window: &Window) {
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) => (bounds, true),
        WindowBounds::Fullscreen(_) => return,
    };
    // Minimized windows report off-screen positions.
    if f32::from(bounds.origin.x) < -20000. {
        return;
    }
    let mut all = read();
    all.insert(
        label.to_owned(),
        Saved {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            maximized,
        },
    );
    if let (Some(path), Ok(json)) = (path(), serde_json::to_vec(&all)) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::reachable;
    use gpui::{point, px, size, Bounds};

    #[test]
    fn a_window_on_a_missing_monitor_is_not_restored() {
        let screen = [Bounds::new(
            point(px(0.), px(0.)),
            size(px(1920.), px(1080.)),
        )];
        let at = |x| Bounds::new(point(px(x), px(100.)), size(px(800.), px(600.)));
        assert!(reachable(at(200.), &screen));
        assert!(!reachable(at(2500.), &screen));
    }
}
