//! The screenshot editor. Annotations stay objects until saving; `session` holds them and
//! `raster` draws screen and export.

use crate::{
    gallery_ui::{glass, titlebar},
    i18n::t,
    shot::{self, Shot},
    tag::{Tag, TagStore},
    ui::px as scaled,
};
use gpui::{prelude::*, *};
use gpui_component::input::{InputEvent, InputState};
use image::RgbaImage;
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

mod actions;
mod canvas;
mod chrome;
mod input;
pub mod model;
mod popups;
pub mod prefs;
mod raster;
pub mod session;
mod text;
pub mod widgets;

use model::Tool;
use session::Session;

/// The open popup.
#[derive(Clone, Copy, PartialEq)]
pub enum Menu {
    Fonts,
    Gradient,
    Copy,
    Save,
    Tags,
    Context(Point<Pixels>),
}

pub struct Editor {
    pub(crate) session: Session,
    pub(crate) view: canvas::View,
    pub(crate) meta: shot::Meta,
    gfx: canvas::Gfx,
    drag: Option<canvas::UiDrag>,
    cursor: CursorStyle,
    focus: FocusHandle,
    menu: Option<Menu>,
    picker: Option<popups::Picker>,
    pad_locked: bool,
    /// File name when editing a saved screenshot.
    filename: Option<String>,
    /// The shortcut whose background is being designed.
    template: Option<String>,
    tags: Vec<Tag>,
    drive_connected: bool,
    direct_ready: bool,
    grad_presets: Vec<prefs::Preset>,
    custom_fonts: Vec<prefs::CustomFont>,
    toast: Option<(u64, SharedString)>,
    toast_id: u64,
    busy: bool,
    /// Painted bounds, for popups and outside clicks.
    anchors: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    swatches: RefCell<HashMap<popups::SwatchKey, Arc<RenderImage>>>,
    font_search: Entity<InputState>,
    search: String,
    font_rows: Vec<popups::FontRow>,
    font_list: ListState,
    hex_input: Entity<InputState>,
}

pub(crate) fn preview(image: &RgbaImage) -> Arc<RenderImage> {
    let mut bgra = image.clone();
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(bgra)]))
}

fn direct_link_ready(settings: &crate::config::Settings) -> bool {
    settings.direct_link_providers.iter().any(|provider| {
        provider.enabled
            && match provider.id.as_str() {
                "imgbb" => !settings.imgbb_api_key.trim().is_empty(),
                "freeimage" => !settings.freeimage_api_key.trim().is_empty(),
                _ => true,
            }
    })
}

/// Cascades editor windows.
fn placement(index: usize, (width, height): (f32, f32)) -> (Bounds<f32>, Size<f32>) {
    let minimum = size(width.min(1000.), height.min(620.));
    let wanted = size(
        width.min(1280.).max(minimum.width),
        height.min(800.).max(minimum.height),
    );
    let step = (index % 8) as f32 * 32.;
    let origin = point(
        (80. + step).min(width - wanted.width).max(0.),
        (60. + step).min(height - wanted.height).max(0.),
    );
    (Bounds::new(origin, wanted), minimum)
}

fn open(
    shot: Shot,
    filename: Option<String>,
    template: Option<String>,
    cx: &mut App,
) -> Result<(), String> {
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    let others = OPEN.load(Ordering::Relaxed);
    let (place, minimum) = placement(others, crate::work_area(cx));
    let screen = cx
        .primary_display()
        .map(|display| display.bounds().origin)
        .unwrap_or_default();
    let bounds = Bounds::new(
        screen + point(px(place.origin.x), px(place.origin.y)),
        size(px(place.size.width), px(place.size.height)),
    );
    // Reuses the last window size and state.
    let saved = crate::window_state::restore("editor", cx);
    let screen = saved.map(|(_, screen)| screen);
    let bounds = match saved {
        None => WindowBounds::Windowed(bounds),
        Some((WindowBounds::Windowed(mut last), _)) => {
            let step = px((others % 8) as f32 * 32.);
            last.origin += point(step, step);
            WindowBounds::Windowed(last)
        }
        Some((last, _)) => last,
    };
    cx.open_window(
        WindowOptions {
            window_bounds: Some(bounds),
            display_id: screen,
            window_min_size: Some(size(px(minimum.width), px(minimum.height))),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("Shotcove — {}", t("editor.title")).into()),
                appears_transparent: cfg!(any(windows, target_os = "macos")),
                traffic_light_position: crate::ui::traffic_lights(),
            }),
            window_decorations: crate::ui::decorations(),
            app_id: crate::ui::app_id(),
            ..Default::default()
        },
        |window, cx| {
            let editor = cx.new(|cx| Editor::new(shot, filename, template, window, cx));
            crate::ui::raise(window, cx);
            crate::ui::frost(window);
            OPEN.fetch_add(1, Ordering::Relaxed);
            cx.observe_release(&editor, |_, _| {
                OPEN.fetch_sub(1, Ordering::Relaxed);
            })
            .detach();
            editor.update(cx, |_, cx| {
                cx.observe_window_bounds(window, |_, window, _| {
                    crate::window_state::remember("editor", window)
                })
                .detach();
            });
            cx.new(|cx| gpui_component::Root::new(editor, window, cx))
        },
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

/// `filename` is set for saved screenshots.
pub fn open_window(shot: Shot, filename: Option<String>, cx: &mut App) -> Result<(), String> {
    open(shot, filename, None, cx)
}

/// Opens the current monitor to design the background of a shortcut or "printscreen".
pub fn open_editor_for_template(slot_id: &str, cx: &mut App) {
    let slot = slot_id.to_owned();
    let capture = cx
        .background_executor()
        .spawn(async { crate::capture::capture_current_monitor() });
    cx.spawn(async move |cx| {
        let captured = capture.await;
        let _ = cx.update(|cx| {
            let result = captured
                .map_err(|error| format!("Screen capture failed: {error}"))
                .and_then(|captured| {
                    let settings = crate::current_config();
                    let existing = if slot == "printscreen" {
                        settings.printscreen_bg_template
                    } else {
                        settings
                            .shortcuts
                            .into_iter()
                            .find(|shortcut| shortcut.id == slot)
                            .and_then(|shortcut| shortcut.bg_template)
                    };
                    let mut shot = Shot::from(captured.image);
                    shot.meta.background = existing;
                    open(shot, None, Some(slot), cx)
                });
            if let Err(error) = result {
                crate::pipeline::notify_error(&error);
            }
        });
    })
    .detach();
}

impl Editor {
    pub fn new(
        shot: Shot,
        filename: Option<String>,
        template: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Shot { image, meta } = shot;
        let saved = prefs::load();
        let mut session = Session::new(
            image,
            saved.prefs,
            meta.is_window,
            meta.monitor_rects.clone(),
        );
        if template.is_some() || meta.background.is_some() {
            session.set_tool(Tool::Background);
            session.update_bg(|bg| {
                if let Some(background) = &meta.background {
                    bg.apply(background);
                }
                bg.enabled = true;
            });
        }

        let focus = cx.focus_handle();
        window.focus(&focus);
        let font_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search fonts…"));
        cx.subscribe(&font_search, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let search = input.read(cx).value().to_string();
                if this.search != search {
                    this.search = search;
                    this.refresh_fonts();
                    cx.notify();
                }
            }
        })
        .detach();
        let hex_input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&hex_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.hex_typed(cx);
            }
        })
        .detach();
        cx.on_release(|this: &mut Self, cx| {
            let swatches = this.swatches.take().into_values();
            for image in this.gfx.all_textures().into_iter().chain(swatches) {
                cx.drop_image(image, None);
            }
            this.remember();
        })
        .detach();

        // Loading system fonts is slow; start early.
        if !cfg!(test) {
            cx.background_executor()
                .spawn(async { text::warm_up() })
                .detach();
        }
        actions::restore_fonts(&saved.custom_fonts, cx);

        // Tests do not read user tags or accounts.
        let (tags, drive_connected) = if cfg!(test) {
            (Vec::new(), false)
        } else {
            (
                crate::engine::directory()
                    .map(|directory| TagStore::load(directory).get_all())
                    .unwrap_or_default(),
                crate::engine::drive().is_connected(),
            )
        };
        Self {
            session,
            view: Default::default(),
            meta,
            gfx: Default::default(),
            drag: None,
            cursor: CursorStyle::Arrow,
            focus,
            menu: None,
            picker: None,
            pad_locked: false,
            filename,
            template,
            tags,
            drive_connected,
            direct_ready: !cfg!(test) && direct_link_ready(&crate::current_config()),
            grad_presets: saved.grad_presets,
            custom_fonts: saved.custom_fonts,
            toast: None,
            toast_id: 0,
            busy: false,
            anchors: Default::default(),
            swatches: Default::default(),
            font_search,
            search: String::new(),
            font_rows: Vec::new(),
            font_list: ListState::new(0, ListAlignment::Top, px(400.)),
            hex_input,
        }
    }

    /// Persists tool settings.
    fn remember(&self) {
        let mut saved = prefs::load();
        saved.prefs = self.session.prefs.clone();
        prefs::store(&saved);
    }

    fn toggle_menu(&mut self, menu: Menu) {
        self.menu = (self.menu != Some(menu)).then_some(menu);
        self.picker = None;
    }

    /// Outside press closes the popup.
    fn press_outside(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(picker) = &self.picker {
            if self.anchor_bounds("picker").contains(&at) {
                return;
            }
            // The opener toggles itself.
            if !self.anchor_bounds(picker.target.anchor()).contains(&at) {
                self.picker = None;
                cx.notify();
            }
        }
        let Some(menu) = self.menu else { return };
        let trigger = match menu {
            Menu::Fonts => Some("fonts"),
            Menu::Gradient => Some("gradient"),
            Menu::Copy => Some("copy"),
            Menu::Save => Some("save"),
            Menu::Tags => Some("tags"),
            Menu::Context(_) => None,
        };
        if !self.anchor_bounds("menu").contains(&at)
            && !trigger.is_some_and(|name| self.anchor_bounds(name).contains(&at))
        {
            self.menu = None;
            self.picker = None;
            cx.notify();
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        // Popup text fields keep their keys.
        if !self.focus.is_focused(window) {
            if key == "escape" && (self.menu.is_some() || self.picker.is_some()) {
                self.menu = None;
                self.picker = None;
                window.focus(&self.focus);
                cx.notify();
            }
            return;
        }
        if self.session.entry.is_some() {
            self.text_key(event, cx);
            return;
        }
        if (modifiers.control || modifiers.platform) && !modifiers.alt {
            match key {
                "z" if modifiers.shift => self.session.redo(),
                "z" => self.session.undo(),
                "y" => self.session.redo(),
                "c" => self.copy(cx),
                "s" => self.finish(crate::pipeline::Target::Folder, None, window, cx),
                _ => return,
            }
            cx.notify();
            return;
        }
        let tool = match key {
            "v" => Some(Tool::Select),
            "a" => Some(Tool::Arrow),
            "t" => Some(Tool::Text),
            "s" => Some(Tool::Shape),
            "p" => Some(Tool::Marker),
            "b" => Some(Tool::Blur),
            "c" => Some(Tool::Crop),
            "g" => Some(Tool::Background),
            _ => None,
        };
        if let Some(tool) = tool.filter(|_| !modifiers.alt) {
            self.session.set_tool(tool);
            // Keeps the shortcut letter out of the new text.
            cx.stop_propagation();
            cx.notify();
            return;
        }
        match key {
            "delete" | "backspace" if self.session.selection().is_some() => {
                self.session.delete_selected()
            }
            "escape" if self.session.crop.picking_window => {
                self.session.crop.picking_window = false
            }
            "escape" if self.session.crop.rect.is_some() => self.session.cancel_crop(),
            "escape" if self.session.selected.is_some() => self.session.deselect(),
            "escape" => window.remove_window(),
            "enter" if self.session.crop.rect.is_some() => self.session.apply_crop(),
            _ => return,
        }
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.scale_factor = window.scale_factor();
        if self.session.fit_requested && self.view.bounds.get().size.width > px(0.) {
            self.fit();
            self.session.fit_requested = false;
        }
        self.sync_textures();
        self.gfx.drop_stale(window);
        if self.swatches.borrow().len() > 200 {
            for image in self.swatches.take().into_values() {
                let _ = window.drop_image(image);
            }
        }
        if self.session.prefs_dirty && self.drag.is_none() {
            self.remember();
            self.session.prefs_dirty = false;
        }
        let popups = self.popups(window, cx);
        let tools = self.header(cx);
        let options = self.options(cx);
        let viewport = self.viewport(cx);
        let footer = self.footer(window, cx);
        let picking = self.session.crop.picking_window && self.has_window_presets();
        let window_picker = picking.then(|| self.window_picker(cx));
        // Bars float over the stage.
        let stage = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .mx(scaled(12.))
            .mb(scaled(12.))
            .rounded(scaled(20.))
            .overflow_hidden()
            .bg(rgb(0x0b0b0e))
            .child(viewport)
            .child(
                div()
                    .absolute()
                    .top(scaled(10.))
                    .left_0()
                    .w_full()
                    .px(scaled(10.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(scaled(8.))
                    .child(tools)
                    .children(options),
            )
            .child(footer)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(scaled(20.))
                    .border_1()
                    .border_color(rgba(0xffffff14)),
            );
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family("Manrope")
            .line_height(relative(1.5))
            .bg(glass::backdrop())
            .text_color(rgb(0xe3e3e3))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.press_outside(event.position, cx)
            }))
            .child(titlebar(
                format!("Shotcove · {}", t("editor.title")).into(),
                false,
                true,
            ))
            .when(!crate::ui::custom_titlebar(window), |el| {
                el.pt(scaled(12.))
            })
            .child(stage)
            .children(popups)
            .children(window_picker)
    }
}

#[cfg(test)]
mod tests {
    use super::{direct_link_ready, model::Kind, model::Tool, placement, Editor, Menu};
    use crate::shot::Shot;
    use gpui::{point, px, size, AppContext as _, Bounds, Entity, Modifiers, MouseButton};
    use gpui::{TestAppContext, VisualTestContext};
    use image::{Rgba, RgbaImage};

    fn open(cx: &mut TestAppContext) -> (Entity<Editor>, &mut VisualTestContext) {
        let image = RgbaImage::from_pixel(600, 400, Rgba([40, 90, 160, 255]));
        open_with(cx, Shot::from(image), None)
    }

    fn open_with<'a>(
        cx: &'a mut TestAppContext,
        shot: Shot,
        template: Option<String>,
    ) -> (Entity<Editor>, &'a mut VisualTestContext) {
        cx.update(gpui_component::init);
        let mut holder = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| Editor::new(shot, None, template, window, cx));
            holder = Some(editor.clone());
            gpui_component::Root::new(editor, window, cx)
        });
        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.run_until_parked();
        (holder.unwrap(), cx)
    }

    #[gpui::test]
    fn presets_of_a_multi_monitor_capture_crop_by_window(cx: &mut TestAppContext) {
        let mut shot = Shot::from(RgbaImage::new(600, 200));
        shot.meta.monitor_rects = vec![[0, 0, 300, 200], [300, 0, 300, 200]];
        shot.meta.windows = vec![crate::shot::WindowCrop {
            x: 100,
            y: 50,
            w: 200,
            h: 100,
            label: "Window".into(),
            icon: None,
        }];
        let (editor, cx) = open_with(cx, shot, None);
        cx.update(|_, cx| {
            editor.update(cx, |editor, cx| {
                assert!(editor.has_monitor_presets() && editor.has_window_presets());
                editor.session.crop.picking_window = true;
                cx.notify();
            })
        });
        cx.run_until_parked();
        let at = cx.read(|cx| {
            let editor = editor.read(cx);
            let k = editor.view.k(editor.session.zoom);
            editor.canvas_origin() + point(px(200. * k), px(100. * k))
        });
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        cx.read(|cx| {
            let session = &editor.read(cx).session;
            assert_eq!(session.base.dimensions(), (200, 100));
            assert!(!session.crop.picking_window);
        });
    }

    #[gpui::test]
    fn template_mode_applies_the_background_and_cannot_save(cx: &mut TestAppContext) {
        let mut shot = Shot::from(RgbaImage::new(300, 200));
        shot.meta.background = Some(crate::config::BgTemplate {
            bg_type: "solid".into(),
            color1: "#102030".into(),
            color2: "#405060".into(),
            angle: 90.,
            padding: 24,
            border_radius: 6,
            shadow: false,
        });
        let (editor, cx) = open_with(cx, shot, Some("printscreen".into()));
        // Ctrl+S would close the window if it saved.
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        cx.read(|cx| {
            let session = &editor.read(cx).session;
            assert_eq!(session.tool, Tool::Background);
            assert!(session.prefs.bg.enabled);
            assert_eq!(session.canvas_size(), (348, 248));
        });
    }

    fn ops(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> usize {
        cx.read(|cx| editor.read(cx).session.ops.len())
    }

    #[gpui::test]
    fn annotations_are_drawn_undone_selected_typed_and_deleted(cx: &mut TestAppContext) {
        let (editor, cx) = open(cx);
        let center = cx.read(|cx| editor.read(cx).view.bounds.get().center());
        let from = center - point(px(120.), px(60.));
        let to = center + point(px(60.), px(20.));

        cx.simulate_keystrokes("a");
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(ops(&editor, cx), 1);

        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(ops(&editor, cx), 0);
        cx.simulate_keystrokes("ctrl-y");
        assert_eq!(ops(&editor, cx), 1);

        // The select tool picks the arrow up by its line and deletes it.
        let middle = from + point(px(90.), px(40.));
        cx.simulate_keystrokes("v");
        cx.simulate_click(middle, Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| editor.read(cx).session.selection().is_some()));
        cx.simulate_keystrokes("delete");
        assert_eq!(ops(&editor, cx), 0);

        // Letters typed into a text are not tool shortcuts.
        cx.simulate_keystrokes("t");
        cx.simulate_click(from, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_input("cab");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.read(|cx| {
            let op = &editor.read(cx).session.ops[0];
            assert!(matches!(&op.kind, Kind::Text(text) if text.text == "cab"));
        });
    }

    #[gpui::test]
    fn the_crop_labels_stay_clear_of_the_bottom_bars(cx: &mut TestAppContext) {
        let (editor, cx) = open_with(cx, Shot::from(RgbaImage::new(1600, 1200)), None);
        cx.simulate_resize(size(px(1000.), px(620.)));
        cx.run_until_parked();
        cx.simulate_keystrokes("c");
        // The whole picture, then its lower right corner, above the actions.
        for rect in [[0., 0., 1600., 1200.], [900., 700., 700., 500.]] {
            cx.update(|_, cx| {
                editor.update(cx, |editor, cx| {
                    editor.session.set_crop(rect);
                    editor.fit();
                    cx.notify();
                })
            });
            for _ in 0..3 {
                cx.update(|_, cx| editor.update(cx, |_, cx| cx.notify()));
                cx.run_until_parked();
            }
            let mut labels = vec![cx.debug_bounds("crop-size").expect("size is shown")];
            labels.extend(cx.debug_bounds("crop-buttons"));
            cx.read(|cx| {
                let editor = editor.read(cx);
                for label in &labels {
                    for bar in ["footer", "zoom"] {
                        let bar_bounds = editor.anchor_bounds(bar);
                        assert!(
                            !label.intersects(&bar_bounds),
                            "{rect:?}: {label:?} under {bar} {bar_bounds:?}"
                        );
                    }
                    assert!(label.bottom() <= editor.view.bounds.get().bottom());
                }
                if let [size, buttons] = labels[..] {
                    assert!(!size.intersects(&buttons), "{size:?} over {buttons:?}");
                }
            });
        }
    }

    #[gpui::test]
    fn menus_open_render_and_close_on_an_outside_press(cx: &mut TestAppContext) {
        let (editor, cx) = open(cx);
        cx.simulate_keystrokes("g");
        cx.update(|_, cx| {
            editor.update(cx, |editor, cx| {
                editor.session.update_bg(|bg| bg.enabled = true);
                cx.notify();
            })
        });
        cx.run_until_parked();
        for menu in [Menu::Gradient, Menu::Copy, Menu::Save, Menu::Tags] {
            cx.update(|_, cx| {
                editor.update(cx, |editor, cx| {
                    editor.toggle_menu(menu);
                    cx.notify();
                })
            });
            cx.run_until_parked();
            cx.simulate_click(point(px(640.), px(500.)), Modifiers::default());
            cx.run_until_parked();
            assert!(cx.read(|cx| editor.read(cx).menu.is_none()));
        }
        cx.simulate_keystrokes("t");
        cx.update(|window, cx| editor.update(cx, |editor, cx| editor.toggle_fonts(window, cx)));
        cx.run_until_parked();
        // Typing in the search field filters and does not switch tools.
        cx.simulate_input("cons");
        cx.run_until_parked();
        cx.read(|cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.search, "cons");
            assert_eq!(editor.session.tool, Tool::Text);
        });
        cx.simulate_keystrokes("escape");
        assert!(cx.read(|cx| editor.read(cx).menu.is_none()));
    }

    #[test]
    fn windows_cascade_and_stay_on_the_screen() {
        let (first, minimum) = placement(0, (1920., 1032.));
        assert_eq!(first, Bounds::new(point(80., 60.), size(1280., 800.)));
        assert_eq!(minimum, size(1000., 620.));
        assert_eq!(placement(1, (1920., 1032.)).0.origin, point(112., 92.));
        assert_eq!(placement(8, (1920., 1032.)).0.origin, point(80., 60.));
        let (small, minimum) = placement(3, (900., 600.));
        assert_eq!(small, Bounds::new(point(0., 0.), size(900., 600.)));
        assert_eq!(minimum, size(900., 600.));
    }

    #[test]
    fn direct_link_needs_a_usable_provider() {
        let mut settings = crate::config::Settings::default();
        for provider in &mut settings.direct_link_providers {
            provider.enabled = provider.id == "imgbb";
        }
        assert!(!direct_link_ready(&settings));
        settings.imgbb_api_key = "key".into();
        assert!(direct_link_ready(&settings));
    }
}
