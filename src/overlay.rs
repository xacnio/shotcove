//! Selection overlay, one window per monitor in monitor pixels.

use crate::ui::{accent, tint};
use crate::{capture::WinInfo, shot::Screen, ui::px, MonitorInfo};
use gpui::{prelude::*, *};
use image::RgbaImage;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

pub enum Pick {
    Area(RgbaImage),
    /// Live selection: capture after the overlays close.
    LiveArea {
        monitor: MonitorInfo,
        rect: [u32; 4],
    },
    Window {
        window: WinInfo,
        monitor: MonitorInfo,
    },
}

type Done = Box<dyn FnOnce(Option<Pick>, &mut App)>;

struct Session {
    windows: RefCell<Vec<AnyWindowHandle>>,
    done: RefCell<Option<Done>>,
    live: Cell<bool>,
}

impl Session {
    fn finish(self: &Rc<Self>, pick: Option<Pick>, cx: &mut App) {
        let Some(done) = self.done.borrow_mut().take() else {
            return;
        };
        let windows = self.windows.take();
        cx.defer(move |cx| {
            for window in windows {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
            done(pick, cx);
        });
    }

    fn go_live(&self, cx: &mut App) {
        self.live.set(true);
        let windows = self.windows.borrow().clone();
        cx.defer(move |cx| {
            for window in windows {
                let _ = window.update(cx, |_, window, _| window.refresh());
            }
        });
    }
}

/// `windows` switches to window picking.
pub fn open(
    screens: Vec<Screen>,
    windows: Option<Vec<WinInfo>>,
    cx: &mut App,
    done: impl FnOnce(Option<Pick>, &mut App) + 'static,
) -> gpui::Result<()> {
    let session = Rc::new(Session {
        windows: RefCell::default(),
        done: RefCell::new(Some(Box::new(done))),
        live: Cell::new(false),
    });
    let windows = windows.map(Rc::new);
    for screen in screens {
        let opened = open_screen(screen, windows.clone(), session.clone(), cx);
        match opened {
            Ok(window) => session.windows.borrow_mut().push(window),
            Err(error) => {
                // The caller reports the error.
                session.done.borrow_mut().take();
                for window in session.windows.take() {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
                return Err(error);
            }
        }
    }
    Ok(())
}

fn open_screen(
    screen: Screen,
    windows: Option<Rc<Vec<WinInfo>>>,
    session: Rc<Session>,
    cx: &mut App,
) -> gpui::Result<AnyWindowHandle> {
    let info = screen.info.clone();
    let scale = info.scale.max(0.1);
    let bounds = Bounds::new(
        point(
            gpui::px(info.x as f32 / scale),
            gpui::px(info.y as f32 / scale),
        ),
        size(
            gpui::px(info.w as f32 / scale),
            gpui::px(info.h as f32 / scale),
        ),
    );
    let options = WindowOptions {
        window_bounds: Some(if cfg!(windows) {
            WindowBounds::Windowed(bounds)
        } else {
            WindowBounds::Fullscreen(bounds)
        }),
        // GPUI insets frameless windows; `ui::cover` removes the frame.
        titlebar: Some(TitlebarOptions::default()),
        kind: WindowKind::PopUp,
        app_id: crate::ui::app_id(),
        is_resizable: false,
        is_movable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let handle = cx.open_window(options, |window, cx| {
        crate::ui::cover(window, info.x, info.y, info.w, info.h, cx);
        cx.new(|cx| {
            cx.on_release(|this: &mut Overlay, cx| cx.drop_image(this.preview.clone(), None))
                .detach();
            let focus = cx.focus_handle();
            window.focus(&focus);
            Overlay {
                preview: crate::editor::preview(&screen.image),
                image: screen.image,
                monitor: screen.info,
                windows,
                session,
                focus,
                cursor: None,
                drag: None,
            }
        })
    })?;
    Ok(handle.into())
}

struct Overlay {
    preview: Arc<RenderImage>,
    image: RgbaImage,
    monitor: MonitorInfo,
    windows: Option<Rc<Vec<WinInfo>>>,
    session: Rc<Session>,
    focus: FocusHandle,
    cursor: Option<Point<Pixels>>,
    drag: Option<Point<Pixels>>,
}

fn selection(a: Point<Pixels>, b: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(a.x.min(b.x), a.y.min(b.y)),
        size((a.x - b.x).abs(), (a.y - b.y).abs()),
    )
}

impl Overlay {
    /// Monitor pixels per window pixel.
    fn ratio(&self, window: &Window) -> f32 {
        self.monitor.w as f32 / f32::from(window.viewport_size().width).max(1.)
    }

    fn window_at(&self, cursor: Point<Pixels>, ratio: f32) -> Option<(&WinInfo, Bounds<Pixels>)> {
        self.windows.as_ref()?.iter().find_map(|target| {
            let rect = Bounds::new(
                point(
                    gpui::px((target.x - self.monitor.x) as f32 / ratio),
                    gpui::px((target.y - self.monitor.y) as f32 / ratio),
                ),
                size(
                    gpui::px(target.w as f32 / ratio),
                    gpui::px(target.h as f32 / ratio),
                ),
            );
            rect.contains(&cursor).then_some((target, rect))
        })
    }

    /// Monitor pixels.
    fn pixels(&self, rect: Bounds<Pixels>, ratio: f32) -> [u32; 4] {
        let x = (f32::from(rect.left()).max(0.) * ratio).round() as u32;
        let y = (f32::from(rect.top()).max(0.) * ratio).round() as u32;
        let w = (f32::from(rect.size.width) * ratio).round() as u32;
        let h = (f32::from(rect.size.height) * ratio).round() as u32;
        let x = x.min(self.monitor.w.saturating_sub(1));
        let y = y.min(self.monitor.h.saturating_sub(1));
        [x, y, w.min(self.monitor.w - x), h.min(self.monitor.h - y)]
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.windows.is_some() {
            if let Some((target, _)) = self.window_at(event.position, self.ratio(window)) {
                let pick = Pick::Window {
                    window: target.clone(),
                    monitor: self.monitor.clone(),
                };
                self.session.finish(Some(pick), cx);
            }
            return;
        }
        self.drag = Some(event.position);
        self.cursor = Some(event.position);
        cx.notify();
    }

    fn release(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(start) = self.drag.take() else {
            return;
        };
        let rect = selection(start, event.position);
        if rect.size.width < gpui::px(4.) || rect.size.height < gpui::px(4.) {
            cx.notify();
            return;
        }
        let rect = self.pixels(rect, self.ratio(window));
        let pick = if self.session.live.get() {
            Pick::LiveArea {
                monitor: self.monitor.clone(),
                rect,
            }
        } else {
            let [x, y, w, h] = rect;
            Pick::Area(image::imageops::crop_imm(&self.image, x, y, w, h).to_image())
        };
        self.session.finish(Some(pick), cx);
    }
}

fn badge(text: String) -> Div {
    div()
        .absolute()
        .whitespace_nowrap()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(6.))
        .bg(rgba(0x1c1917eb))
        .text_size(px(12.))
        .text_color(rgb(0xf5f5f4))
        .child(text)
}

fn outline(window: &mut Window, rect: Bounds<Pixels>, width: f32, color: Rgba) {
    window.paint_quad(quad(
        rect,
        gpui::px(0.),
        rgba(0x00000000),
        gpui::px(width),
        color,
        BorderStyle::Solid,
    ));
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let live = self.session.live.get();
        let picking = self.windows.is_some();
        let ratio = self.ratio(window);
        let hovered = self
            .cursor
            .and_then(|cursor| self.window_at(cursor, ratio))
            .map(|(target, rect)| (target.title.chars().take(70).collect::<String>(), rect));
        let dragged = self
            .drag
            .zip(self.cursor)
            .map(|(start, end)| selection(start, end));
        let highlight = hovered.as_ref().map(|(_, rect)| *rect);
        let hint = match (picking, live) {
            (true, false) => {
                "Screen frozen — select window · Middle mouse for live · Esc to cancel"
            }
            (true, true) => "Live screen — select window · Esc to cancel",
            (false, false) => "Screen frozen — select area · Middle mouse for live · Esc to cancel",
            (false, true) => "Live screen — select area · Esc to cancel",
        };
        div()
            .id("overlay")
            .size_full()
            .relative()
            .font_family("Segoe UI")
            // A faint fill keeps receiving mouse input.
            .bg(rgba(0x00000002))
            .when(!picking, |el| el.cursor_crosshair())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.session.finish(None, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| this.session.finish(None, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| this.session.go_live(cx)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.cursor = Some(event.position);
                cx.notify();
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.drag.is_none() {
                    this.cursor = None;
                    cx.notify();
                }
            }))
            .when(!live, |el| {
                el.child(img(self.preview.clone()).absolute().size_full())
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        if picking {
                            if let Some(rect) = highlight {
                                window.paint_quad(fill(rect, rgba(0xffffff80)));
                                outline(window, rect, 2., tint(accent().base, 0xbf));
                            }
                            return;
                        }
                        if !live {
                            let shade = rgba(0x00000073);
                            match dragged {
                                Some(rect) => {
                                    for area in around(bounds, rect) {
                                        window.paint_quad(fill(area, shade));
                                    }
                                }
                                None => window.paint_quad(fill(bounds, shade)),
                            }
                        }
                        if let Some(rect) = dragged {
                            outline(window, rect, 1.5, rgb(accent().base));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .when_some(dragged.zip(self.cursor), |el, (rect, cursor)| {
                let [_, _, w, h] = self.pixels(rect, ratio);
                el.child(
                    badge(format!("{w} × {h}"))
                        .left(cursor.x + px(14.))
                        .top(cursor.y + px(14.)),
                )
            })
            .when_some(hovered, |el, (title, rect)| {
                el.child(
                    badge(title)
                        .left(rect.left())
                        .top((rect.top() - px(26.)).max(gpui::px(0.))),
                )
            })
            .when(dragged.is_none() && highlight.is_none(), |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(24.))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px(px(18.))
                                .py(px(8.))
                                .rounded_full()
                                .bg(rgba(0x1c1917e0))
                                .text_size(px(13.))
                                .text_color(rgb(0xf5f5f4))
                                .child(hint),
                        ),
                )
            })
    }
}

/// The parts of `bounds` outside `hole`.
fn around(bounds: Bounds<Pixels>, hole: Bounds<Pixels>) -> [Bounds<Pixels>; 4] {
    [
        Bounds::new(
            bounds.origin,
            size(bounds.size.width, hole.top() - bounds.top()),
        ),
        Bounds::new(
            point(bounds.left(), hole.bottom()),
            size(bounds.size.width, bounds.bottom() - hole.bottom()),
        ),
        Bounds::new(
            point(bounds.left(), hole.top()),
            size(hole.left() - bounds.left(), hole.size.height),
        ),
        Bounds::new(
            point(hole.right(), hole.top()),
            size(bounds.right() - hole.right(), hole.size.height),
        ),
    ]
}
