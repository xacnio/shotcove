use crate::library::{self, Item, LocalFile};
use crate::ui::accent;
use crate::ui::px;
use crate::{
    i18n::{t, tf},
    meta::MetaStore,
    settings_path,
    tag::TagStore,
    transfers, Gallery,
};
use gpui::{prelude::*, *};
use gpui_component::{
    button::Button,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    tooltip::Tooltip,
};
use include_dir::{include_dir, Dir};
use std::{
    borrow::Cow,
    cell::Cell,
    collections::{hash_map::DefaultHasher, HashMap},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};

pub struct Preview {
    name: String,
}

mod apps;
mod calendar;
mod content;
pub(crate) mod glass;
mod item_ui;
mod model;
mod storage;
mod tags;
mod text;
mod transfer_ui;
use item_ui::Action;
pub use item_ui::State as ItemState;

const BACKGROUND: u32 = 0x0f0f0f;
const SURFACE: u32 = 0x161616;
const BORDER: u32 = 0x222222;
const MUTED: u32 = 0x999999;
/// Warning amber.
const WARNING: u32 = 0xffb900;
pub(crate) const SIDEBAR: f32 = 248.;
static ICONS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/assets/icons");

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(path
            .strip_prefix("icons/")
            .and_then(|name| ICONS.get_file(name))
            .map(|file| Cow::Borrowed(file.contents())))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(if path == "icons" {
            ICONS
                .files()
                .map(|file| format!("icons/{}", file.path().display()).into())
                .collect()
        } else {
            Vec::new()
        })
    }
}

pub fn icon(name: &str, color: u32, width: f32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(width))
        .text_color(rgb(color))
        .flex_shrink_0()
}

#[derive(IntoElement)]
struct MaximizeGlyph;

impl RenderOnce for MaximizeGlyph {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let glyph = if window.is_maximized() {
            "WindowRestore"
        } else {
            "WindowMaximize"
        };
        icon(glyph, MUTED, WINDOW_GLYPH)
    }
}

pub const WINDOW_GLYPH: f32 = 18.;

pub fn titlebar(label: SharedString, main: bool, resizable: bool) -> TitleBar {
    TitleBar {
        label,
        main,
        resizable,
    }
}

/// Nothing where the system already draws a title bar.
#[derive(IntoElement)]
pub struct TitleBar {
    label: SharedString,
    main: bool,
    resizable: bool,
}

impl RenderOnce for TitleBar {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        if !crate::ui::custom_titlebar(window) {
            return div();
        }
        draw_titlebar(self.label, self.main, self.resizable)
    }
}

fn draw_titlebar(label: SharedString, main: bool, resizable: bool) -> Div {
    // macOS keeps its own buttons in the top left corner.
    let traffic_lights = cfg!(target_os = "macos");
    static LOGO: OnceLock<Arc<RenderImage>> = OnceLock::new();
    let logo = LOGO.get_or_init(|| {
        let pixels = image::load_from_memory(include_bytes!("../assets/logo.png"))
            .expect("decode bundled logo")
            .resize(36, 36, image::imageops::FilterType::Lanczos3);
        crate::editor::preview(&pixels.into_rgba8())
    });
    let control = |id, hover: u32| {
        div()
            .id(id)
            .h(px(30.))
            .w(px(40.))
            .ml(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .hover(move |style| style.bg(rgba(hover)))
    };
    div()
        .h(px(48.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .pr(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pl(if traffic_lights {
                    gpui::px(80.)
                } else {
                    px(14.)
                })
                .child(img(logo.clone()).size(px(16.)))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xececee))
                        .child(label),
                ),
        )
        .child(
            div()
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag)
                // A focusable view underneath would break window dragging.
                .occlude()
                .on_mouse_down(MouseButton::Left, move |event, window, _| {
                    // Windows handles double click maximize.
                    if event.click_count == 2 && resizable && !cfg!(windows) {
                        toggle_maximize(window);
                    } else {
                        window.start_window_move();
                    }
                }),
        )
        .when(resizable && !traffic_lights, |bar| {
            bar.child(
                control("minimize", 0xffffff1a)
                    .child(icon("WindowMinimize", MUTED, WINDOW_GLYPH))
                    .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                control("maximize", 0xffffff1a)
                    .child(MaximizeGlyph)
                    .on_click(|_, window, _| toggle_maximize(window)),
            )
        })
        .when(!traffic_lights, |bar| {
            bar.child(
                control("close", 0xc42b1cff)
                    .child(icon("WindowClose", MUTED, WINDOW_GLYPH))
                    .on_click(move |_, window, cx| {
                        // The main window stays in the tray.
                        if main && crate::desktop::has_tray() {
                            crate::ui::hide(window, cx);
                        } else {
                            window.remove_window();
                        }
                    }),
            )
        })
}

fn toggle_maximize(window: &mut Window) {
    #[cfg(windows)]
    if window.is_maximized() {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{ShowWindowAsync, SW_RESTORE},
        };
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(handle) = handle.as_raw() {
                unsafe {
                    let _ = ShowWindowAsync(HWND(handle.hwnd.get() as *mut _), SW_RESTORE);
                }
                return;
            }
        }
    }
    window.zoom_window();
}

/// `truncate` alone shows no ellipsis in GPUI.
fn one_line(text: Div) -> Div {
    text.w_full()
        .overflow_hidden()
        .text_ellipsis()
        .line_clamp(1)
}

fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

fn turning(glyph: &str, id: &'static str, color: u32, size: f32) -> impl IntoElement {
    icon(glyph, color, size).with_animation(
        id,
        Animation::new(Duration::from_secs(1)).repeat(),
        |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
    )
}

fn spinner(id: &'static str, size: f32) -> Div {
    div()
        .relative()
        .size(px(size))
        .child(icon("Ring", BORDER, size))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(turning("Arc", id, accent().base, size)),
        )
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    Xxl,
    Xl,
    Large,
    #[default]
    Medium,
    Small,
    List,
}

impl Mode {
    /// Icon and translation key per mode.
    const ALL: [(Mode, &'static str, &'static str); 6] = [
        (Mode::Xxl, "GridXXL", "2xl"),
        (Mode::Xl, "GridXL", "xl"),
        (Mode::Large, "GridLarge", "large"),
        (Mode::Medium, "LayoutGrid", "medium"),
        (Mode::Small, "GridSmall", "small"),
        (Mode::List, "Rows", "list"),
    ];

    /// Minimum card width.
    fn minimum_width(self) -> f32 {
        match self {
            Mode::Xxl => 520.,
            Mode::Xl => 400.,
            Mode::Large => 300.,
            Mode::Medium => 230.,
            Mode::Small => 150.,
            Mode::List => f32::MAX,
        }
    }

    /// Card image resolution.
    fn picture(self) -> crate::thumbnail::Size {
        use crate::thumbnail::Size;
        match self {
            Mode::Xxl => Size(1600, 900),
            Mode::Xl => Size(960, 600),
            Mode::Large => Size(640, 400),
            _ => Size::CARD,
        }
    }
}

#[derive(Default)]
struct Library {
    items: Vec<Item>,
    /// Applications by screenshot count.
    apps: Vec<(String, usize)>,
}

#[derive(Default)]
pub struct View {
    search: Option<Entity<InputState>>,
    _subscription: Option<Subscription>,
    app_search: Option<Entity<InputState>>,
    _app_subscription: Option<Subscription>,
    app_picker: Option<Point<Pixels>>,
    metadata: HashMap<String, crate::meta::ScreenshotMeta>,
    tags: Vec<crate::tag::Tag>,
    uploaded: HashMap<String, String>,
    pub drive_connected: bool,
    drive_email: Option<String>,
    pub drive_files: Vec<crate::drive::DriveFile>,
    pub drive_quota: Option<(Option<u64>, u64)>,
    pub drive_loaded: bool,
    /// Deletions pending for Drive.
    offline_operations: usize,
    sizes: HashMap<std::path::PathBuf, (u64, Option<SystemTime>)>,
    /// Reload counter for cached lists.
    revision: u64,
    filters: model::Filters,
    mode: Mode,
    library: Arc<Library>,
    library_key: u64,
    model: Arc<model::Model>,
    model_key: u64,
    items: Arc<Vec<Item>>,
    icons: Arc<HashMap<String, Arc<Image>>>,
    local_bytes: u64,
    cache_bytes: u64,
    // Virtualized rows.
    scroller: Option<content::Scroller>,
    layout: Rc<content::Layout>,
    drag: Option<content::Drag>,
    scrub_label: Option<SharedString>,
    main_bounds: Rc<Cell<Bounds<Pixels>>>,
    track_bounds: Rc<Cell<Bounds<Pixels>>>,
    date_button: Rc<Cell<Bounds<Pixels>>>,
    calendar: Option<calendar::Calendar>,
    tag_editor: Option<tags::Editor>,
    free_up_progress: Option<storage::Progress>,
    free_up_list: Option<(ListState, usize)>,
    /// Language of the title and search box.
    language: Option<&'static str>,
}

impl View {
    pub fn query(&self, cx: &App) -> String {
        self.search
            .as_ref()
            .map(|search| search.read(cx).value().to_lowercase())
            .unwrap_or_default()
    }

    pub fn new(window: &mut Window, cx: &mut Context<Gallery>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("gallery.search")));
        let subscription = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let app_search = cx.new(|cx| InputState::new(window, cx));
        let app_subscription = cx.subscribe_in(
            &app_search,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.choose_first_app(window, cx),
                _ => {}
            },
        );
        let mut view = Self {
            search: Some(search),
            _subscription: Some(subscription),
            app_search: Some(app_search),
            _app_subscription: Some(app_subscription),
            ..Self::default()
        };
        view.reload();
        fetch_quota(cx);
        view
    }

    pub fn reload(&mut self) {
        if let Some(path) = settings_path() {
            if let Some(directory) = path.parent() {
                self.metadata = MetaStore::load(directory.to_owned()).get_all();
                self.tags = TagStore::load(directory.to_owned()).get_all();
                let drive = crate::engine::drive();
                self.drive_connected = drive.is_connected();
                self.drive_email = drive.account_email();
                self.uploaded = std::fs::read(directory.join("uploaded.json"))
                    .ok()
                    .and_then(|data| serde_json::from_slice(&data).ok())
                    .unwrap_or_default();
                self.offline_operations = std::fs::read(directory.join("offline_ops.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Vec<serde_json::Value>>(&bytes).ok())
                    .map_or(0, |operations| operations.len());
            }
        }
        self.sizes.clear();
        self.revision += 1;
    }
}

fn fetch_quota(cx: &mut Context<Gallery>) {
    cx.spawn(async move |this, cx| {
        let quota = cx
            .background_executor()
            .spawn(async move {
                let drive = crate::engine::drive();
                if !drive.is_connected() || crate::engine::store_screenshots() {
                    return None;
                }
                let settings = crate::current_config();
                crate::engine::runtime()
                    .block_on(drive.storage_quota(
                        settings.effective_google_client_id(),
                        settings.effective_google_client_secret(),
                    ))
                    .ok()
            })
            .await;
        if let Some(quota) = quota {
            let _ = this.update(cx, |this, cx| {
                this.view.drive_quota = Some(quota);
                cx.notify();
            });
        }
    })
    .detach();
}

fn app_icons(known: &HashMap<String, Arc<Image>>, apps: &[String]) -> HashMap<String, Arc<Image>> {
    use base64::Engine as _;
    let mut icons = known.clone();
    let missing: Vec<_> = apps
        .iter()
        .filter(|app| !icons.contains_key(*app))
        .collect();
    if missing.is_empty() {
        return icons;
    }
    let Some(directory) = settings_path().and_then(|path| Some(path.parent()?.to_owned())) else {
        return icons;
    };
    let cache = crate::icon_cache::IconCache::new(&directory);
    for app in missing {
        if let Some(bytes) = cache
            .get_base64(app)
            .and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).ok())
        {
            let image = Image::from_bytes(ImageFormat::Png, bytes);
            icons.insert(app.clone(), Arc::new(image));
        }
    }
    icons
}

fn label(text: SharedString) -> Div {
    div()
        .px_3()
        .py_1()
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgba(0xffffff66))
        .child(text)
}

/// Tags show a colour dot.
pub(crate) fn nav_row(
    id: impl Into<ElementId>,
    glyph: Option<AnyElement>,
    title: impl Into<SharedString>,
    active: bool,
    dot: Option<Rgba>,
) -> Stateful<Div> {
    let dot = dot.map(|color| {
        div()
            .mx(px(3.))
            .size(px(9.))
            .flex_shrink_0()
            .rounded_full()
            .bg(color)
            .into_any_element()
    });
    div()
        .id(id)
        .h(px(34.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(11.))
        .px_3()
        .rounded(px(11.))
        .cursor_pointer()
        .text_size(px(13.5))
        .font_weight(FontWeight::SEMIBOLD)
        .map(|row| {
            if active {
                row.bg(glass::amber_wash()).text_color(rgb(accent().soft))
            } else {
                row.text_color(rgba(0xffffffb8))
                    .hover(|style| style.bg(rgba(0xffffff12)).text_color(rgb(0xffffff)))
            }
        })
        .children(glyph.or(dot))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(one_line(div()).child(title.into())),
        )
}

fn nav(
    id: impl Into<ElementId>,
    glyph: Option<&str>,
    title: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let color = if active { accent().bright } else { MUTED };
    let glyph = glyph.map(|glyph| icon(glyph, color, 14.).into_any_element());
    nav_row(id, glyph, title, active, None)
}

/// Quiet, so amber means "filtered".
fn nav_all(id: &'static str, title: SharedString, active: bool) -> Stateful<Div> {
    nav(id, None, title, false).when(active, |row| {
        row.bg(rgba(0xffffff14)).text_color(rgb(0xffffff))
    })
}

fn rows() -> Div {
    div().flex().flex_col().gap(px(3.))
}

fn section() -> Div {
    div().h(px(8.))
}

impl Gallery {
    /// Rebuilds cached lists only when needed.
    pub(crate) fn collect_items(&mut self, query: &str) {
        let mut key = DefaultHasher::new();
        (&self.images, self.view.revision, self.view.drive_connected).hash(&mut key);
        for file in &self.view.drive_files {
            (&file.id, &file.name, &file.size).hash(&mut key);
        }
        let key = key.finish();
        if key != self.view.library_key {
            let locals: Vec<LocalFile> = self
                .images
                .iter()
                .map(|path| {
                    let (size, modified) =
                        *self.view.sizes.entry(path.clone()).or_insert_with(|| {
                            std::fs::metadata(path)
                                .map(|metadata| (metadata.len(), metadata.modified().ok()))
                                .unwrap_or_default()
                        });
                    LocalFile {
                        path: path.clone(),
                        size,
                        modified,
                    }
                })
                .collect();
            let drive: &[_] = if self.view.drive_connected {
                &self.view.drive_files
            } else {
                &[]
            };
            let mut items =
                library::merge(&locals, drive, &self.view.uploaded, &self.view.metadata);
            items.sort_by(|a, b| {
                b.date
                    .cmp(&a.date)
                    .then_with(|| model::compare_names(&a.name, &b.name))
            });
            let apps = apps::rank(&items);
            let names: Vec<String> = apps
                .iter()
                .filter(|(app, _)| !app.is_empty())
                .map(|(app, _)| app.clone())
                .collect();
            self.view.icons = Arc::new(app_icons(&self.view.icons, &names));
            self.view.local_bytes = library::folder_size(&self.folder);
            self.view.library = Arc::new(Library { items, apps });
            self.view.library_key = key;
        }
        self.view.filters.query = query.to_owned();
        let now = chrono::Local::now();
        let mut key = DefaultHasher::new();
        (self.view.library_key, &self.view.filters).hash(&mut key);
        (now.date_naive(), crate::i18n::language()).hash(&mut key);
        let key = key.finish();
        if key != self.view.model_key {
            let model = model::build(
                &self.view.library.items,
                &self.view.tags,
                &self.view.filters,
                now,
            );
            self.view.items = model.items.clone();
            self.view.model = Arc::new(model);
            self.view.model_key = key;
        }
    }

    /// Re-applies strings set only once.
    fn follow_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = crate::i18n::language();
        if self.view.language == Some(language) {
            return;
        }
        self.view.language = Some(language);
        if let Some(search) = &self.view.search {
            search.update(cx, |input, cx| {
                input.set_placeholder(t("gallery.search"), window, cx)
            });
        }
        window.set_window_title(&format!("Shotcove — {}", t("gallery.title")));
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let filters = &self.view.filters;
        let library = &self.view.library;
        let counts = [
            library.items.len(),
            library.items.iter().filter(|i| i.path.is_some()).count(),
            library
                .items
                .iter()
                .filter(|i| i.drive_id.is_some())
                .count(),
            library.items.iter().filter(|i| i.is_favorite()).count(),
        ];

        let source = rows().px_2().flex_shrink_0().children(
            [
                ("LayoutGrid", t("gallery.sidebar.all")),
                ("Monitor", t("gallery.sidebar.local")),
                ("Cloud", t("gallery.sidebar.drive")),
                ("Star", crate::application::local("Favourites", "Favoriler")),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (glyph, title))| {
                nav(
                    ("source", index),
                    Some(glyph),
                    title,
                    filters.source as usize == index,
                )
                .debug_selector(move || format!("source-{index}"))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgba(0xffffff55))
                        .child(counts[index].to_string()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view.filters.source = index as u8;
                    if index != 1 && !this.view.drive_loaded {
                        this.list_drive(cx);
                    }
                    cx.notify();
                }))
            }),
        );

        let choose = |tag: Option<String>| {
            cx.listener(move |this: &mut Gallery, _: &ClickEvent, _, cx| {
                this.view.filters.tag = tag.clone();
                cx.notify();
            })
        };
        let all_tags = nav_all("all-tags", t("gallery.tags.allTags"), filters.tag.is_none())
            .on_click(choose(None));
        let untagged = nav(
            "untagged",
            None,
            t("gallery.tags.untagged"),
            filters.tag.as_deref() == Some(""),
        )
        .on_click(choose(Some(String::new())));
        let named: Vec<_> = self
            .view
            .tags
            .iter()
            .enumerate()
            .map(|(index, tag)| {
                nav_row(
                    ("tag", index),
                    None,
                    tag.name.clone(),
                    filters.tag.as_ref() == Some(&tag.id),
                    Some(item_ui::tag_color(&tag.color)),
                )
                .debug_selector(move || format!("tag-{index}"))
                .on_click(choose(Some(tag.id.clone())))
            })
            .collect();
        let manage = cx.listener(|this: &mut Gallery, _: &ClickEvent, window, cx| {
            this.open_tag_editor(window, cx)
        });
        let create = self.view.tags.is_empty().then(|| {
            div()
                .id("first-tag")
                .mt_1()
                .py(px(6.))
                .flex()
                .justify_center()
                .rounded_lg()
                .border_1()
                .border_dashed()
                .border_color(rgb(0x2d2d2d))
                .cursor_pointer()
                .text_size(px(11.))
                .text_color(rgb(0x3d3d3d))
                .hover(|style| style.border_color(rgb(0x3d3d3d)).text_color(rgb(0x666666)))
                .child(format!("+ {}", t("gallery.tags.createTag")))
                .on_click(cx.listener(|this, _, window, cx| this.open_tag_editor(window, cx)))
        });
        let tags = div().flex_shrink_0().child(section()).child(
            rows()
                .px_2()
                .pb_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pb_1()
                        .child(label(t("gallery.tags.title")).pb_0())
                        .child(
                            div()
                                .id("manage-tags")
                                .debug_selector(|| "manage-tags".to_owned())
                                .mr_2()
                                .size(px(16.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(BORDER)))
                                .tooltip(tooltip(t("gallery.tags.manage")))
                                .child(icon("Gear", 0x3d3d3d, 11.))
                                .on_click(manage),
                        ),
                )
                .child(all_tags)
                .child(untagged)
                .children(named)
                .children(create),
        );

        let action = |id: &'static str, glyph: &str, hint: SharedString| {
            div()
                .id(id)
                .size(px(34.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(11.))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(0xffffff12)))
                .tooltip(tooltip(hint))
                .child(icon(glyph, 0xb4b4bc, 14.))
        };
        let settings = nav(
            "settings",
            Some("Gear"),
            t("gallery.sidebar.settings"),
            false,
        )
        .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)));
        let folder = action("folder", "Folder", t("gallery.sidebar.openFolder")).on_click(
            cx.listener(|this, _, _, cx| {
                if let Ok(url) = url::Url::from_directory_path(&this.folder) {
                    cx.open_url(url.as_str());
                }
            }),
        );
        let bottom = div()
            .flex_shrink_0()
            .p_2()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.storage_card(cx))
            .children(self.drive_status())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(div().flex_1().min_w_0().child(settings))
                    .child(folder)
                    .children(self.sync_buttons(cx)),
            );

        glass::panel()
            .w(px(SIDEBAR - 12.))
            .ml(px(12.))
            .mb(px(12.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .rounded(px(20.))
            .overflow_hidden()
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .pt_2()
                    .child(source)
                    .children(self.app_section(cx))
                    .child(tags),
            )
            .child(bottom)
    }

    fn top_row(&self, cx: &mut Context<Self>) -> Div {
        let filters = &self.view.filters;
        let count = tf("gallery.imageCount", &[&self.view.items.len()]);
        let search = self.view.search.as_ref().map(|search| {
            glass::pill()
                .flex_shrink()
                .flex_1()
                .min_w(px(160.))
                .px_4()
                .gap_2()
                .child(icon("Search", 0x8a8a92, 14.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(search).appearance(false).text_size(px(13.))),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.))
                        .text_color(rgba(0xffffff55))
                        .child(count),
                )
        });
        let modes =
            glass::pill()
                .px(px(5.))
                .gap(px(2.))
                .children(
                    Mode::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(index, (mode, glyph, name))| {
                            let active = self.view.mode == mode;
                            div()
                                .id(("view-mode", index))
                                .debug_selector(move || format!("view-{name}"))
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .cursor_pointer()
                                .when(active, |button| button.bg(rgba(0xffffff26)))
                                .tooltip(tooltip(t(&format!("gallery.viewModes.{name}"))))
                                .child(icon(glyph, if active { 0xffffff } else { 0x8a8a92 }, 14.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.view.mode = mode;
                                    cx.notify();
                                }))
                        }),
                );
        let options = |group: &str, keys: &[&str]| -> Vec<SharedString> {
            keys.iter()
                .map(|key| t(&format!("gallery.{group}.{key}")))
                .collect()
        };
        let date = filters.date;
        let custom = (date == model::DATE_CUSTOM || date == model::DATE_RANGE).then(|| {
            let range = date == model::DATE_RANGE;
            let text = if range {
                match (filters.start, filters.end) {
                    (None, None) => t("gallery.sidebar.dateCustomRange"),
                    (start, end) => {
                        let day = |day: Option<chrono::NaiveDate>| {
                            day.map_or_else(|| "...".to_owned(), text::day_short)
                        };
                        format!("{} - {}", day(start), day(end)).into()
                    }
                }
            } else {
                filters.start.map_or_else(
                    || t("gallery.sidebar.dateCustomDate"),
                    |day| text::day_short_year(day).into(),
                )
            };
            let bounds = self.view.date_button.clone();
            glass::pill()
                .id("date-picker")
                .debug_selector(|| "date-picker".to_owned())
                .relative()
                .gap(px(6.))
                .px_4()
                .cursor_pointer()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(0xdcdce0))
                .child(icon(
                    if range { "CalendarRange" } else { "Calendar" },
                    accent().base,
                    13.,
                ))
                .child(text)
                .child(
                    canvas(move |area, _, _| bounds.set(area), |_, _, _, _| ())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_calendar(cx)))
        });
        div()
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .pb_2()
            .children(search)
            .child(filter_button(
                "date",
                t("gallery.sidebar.date"),
                options("sidebar", &model::DATE_KEYS),
                date,
                |view, value| {
                    if view.filters.date != value {
                        view.calendar = None;
                    }
                    view.filters.date = value;
                },
                cx,
            ))
            .children(custom)
            .child(filter_button(
                "sort",
                t("gallery.sort"),
                options("sortOptions", &model::SORT_KEYS),
                filters.sort,
                |view, value| view.filters.sort = value,
                cx,
            ))
            .child(filter_button(
                "group",
                t("gallery.group"),
                options("groupOptions", &model::GROUP_KEYS),
                filters.group,
                |view, value| view.filters.group = value,
                cx,
            ))
            .child(modes)
            .child(self.transfer_button(cx))
    }

    pub fn render_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.follow_language(window, cx);
        let query = self.view.query(cx);
        self.collect_items(&query);
        let message = |text: String, color: u32| {
            div()
                .px_4()
                .mt_2()
                .text_sm()
                .text_color(rgb(color))
                .child(text)
        };
        let content = self.content(window, cx);
        let main = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(self.top_row(cx))
            .children(self.error.clone().map(|error| message(error, 0xff9393)))
            .children(self.notice.clone().map(|notice| message(notice, MUTED)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(content)
                    .children(self.dock(cx)),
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
            .child(titlebar("Shotcove".into(), true, true))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .child(self.sidebar(cx))
                    .child(main)
                    .when(self.show_drive_panel, |body| {
                        body.child(crate::ui::appear("transfers", 180, self.transfer_panel(cx)))
                    }),
            )
            .children(
                self.calendar_popover(cx)
                    .map(|calendar| crate::ui::appear("calendar", 280, calendar)),
            )
            .children(self.app_picker(cx))
            .children(self.marquee_box())
            .children(
                self.drag_tracker(cx)
                    .map(|tracker| div().absolute().child(tracker)),
            )
            .when(self.show_free_up, |root| {
                root.child(crate::ui::appear("free-up", 280, self.free_up_panel(cx)))
            })
            .children(
                self.tag_editor_modal(cx)
                    .map(|modal| crate::ui::appear("tag-editor", 280, modal)),
            )
    }

    fn toggle_drive_panel(&mut self, cx: &mut Context<Self>) {
        self.show_drive_panel = !self.show_drive_panel;
        if self.show_drive_panel {
            self.show_free_up = false;
        }
        cx.notify();
    }

    pub(crate) fn recent_screenshots(
        &self,
        count: usize,
    ) -> Vec<(std::path::PathBuf, Option<SystemTime>, bool)> {
        let mut recent: Vec<_> = self
            .images
            .iter()
            .map(|path| {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                let modified = match self.view.sizes.get(path) {
                    Some(&(_, modified)) => modified,
                    None => std::fs::metadata(path).and_then(|m| m.modified()).ok(),
                };
                let captured = self.view.metadata.get(name).and_then(|meta| meta.created);
                let date = library::item_date(name, captured, modified, None);
                let synced = self.view.uploaded.contains_key(name);
                (date, path, modified, synced)
            })
            .collect();
        recent.sort_by(|a, b| b.0.cmp(&a.0));
        recent
            .into_iter()
            .take(count)
            .map(|(_, path, modified, synced)| (path.clone(), modified, synced))
            .collect()
    }

    fn drive_status(&self) -> Option<Stateful<Div>> {
        let row = div()
            .id("drive-status")
            .mb_1()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .text_size(px(11.));
        if self.view.drive_connected {
            return Some(
                row.text_color(rgb(0x00bc7d))
                    .child(div().size(px(6.)).rounded_full().bg(rgb(0x00bc7d)))
                    .child(t("gallery.sidebar.driveConnected")),
            );
        }
        let email = self.view.drive_email.clone()?;
        let queued = self.view.offline_operations;
        let mark = |top: f32, height: f32| {
            div()
                .absolute()
                .left(px(2.5))
                .top(px(top))
                .w(px(1.))
                .h(px(height))
                .bg(rgb(WARNING))
        };
        Some(
            row.text_color(rgba(0xffb900cc))
                .tooltip(tooltip(email))
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .size(px(8.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(WARNING))
                        .child(mark(1., 2.5))
                        .child(mark(4.5, 1.)),
                )
                .child(if queued > 0 {
                    tf("gallery.sidebar.driveOfflinePending", &[&queued])
                } else {
                    t("gallery.sidebar.driveOffline")
                }),
        )
    }

    fn sync_buttons(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let paused = transfers::paused();
        let queued = transfers::state().waiting() > 0;
        let control = |id: &'static str, hint: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .size(px(34.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(11.))
                .cursor_pointer()
                .hover(|style| style.bg(rgba(0xffffff12)))
                .tooltip(tooltip(hint))
        };
        let glyph = if self.cloud_busy {
            turning("Refresh", "refreshing", 0xb4b4bc, 14.).into_any_element()
        } else {
            icon("Refresh", 0xb4b4bc, 14.).into_any_element()
        };
        let mut buttons = vec![control("refresh", t("gallery.sidebar.refresh"))
            .child(glyph)
            .when(self.cloud_busy, |button| button.opacity(0.4))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.cloud_busy {
                    return;
                }
                this.refresh();
                // Bypass the cache.
                crate::engine::drive().clear_cache();
                this.list_drive(cx);
                cx.notify();
            }))];
        if self.view.drive_connected {
            let (glyph, hint) = if paused {
                ("Play", "transfers.resumeSync")
            } else {
                ("Pause", "transfers.pauseSync")
            };
            buttons.push(
                control("pause-sync", t(hint))
                    .child(icon(glyph, 0xb4b4bc, 13.))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_pause(cx))),
            );
            if queued {
                buttons.push(
                    control("stop-sync", t("transfers.stopSync"))
                        .child(icon("Square", 0xb4b4bc, 13.))
                        .on_click(cx.listener(|_, _, _, cx| {
                            transfers::clear_queue();
                            cx.notify();
                        })),
                );
            }
        }
        buttons
    }
}

fn shortcut_icon(slot: &crate::config::ShortcutSlot) -> &'static str {
    use crate::config::ShortcutCapture;
    match slot.icon.as_deref() {
        Some("crop") => "Crop",
        Some("window") => "Window",
        Some("maximize") => "Maximize",
        Some("camera") => "Camera",
        Some("monitor") => "Monitor",
        Some("folder") => "Folder",
        Some("link") => "Link",
        Some("cloud") => "Cloud",
        Some("pencil") => "Pencil",
        Some("tag") => "Tag",
        Some("gear") => "Gear",
        Some("refresh") => "Refresh",
        Some("upload") => "Upload",
        Some("external") => "ExternalLink",
        Some("search") => "Search",
        Some("copy") => "Copy",
        Some("check") => "Check",
        Some("calendar") => "Calendar",
        Some("harddrive") => "HardDrive",
        Some("layoutgrid") => "LayoutGrid",
        _ => match slot.capture {
            ShortcutCapture::Window => "Window",
            ShortcutCapture::Fullscreen => "Maximize",
            _ => "Crop",
        },
    }
}

fn filter_button(
    id: &'static str,
    caption: SharedString,
    choices: Vec<SharedString>,
    selected: usize,
    apply: fn(&mut View, usize),
    cx: &Context<Gallery>,
) -> Stateful<Div> {
    let gallery = cx.weak_entity();
    let current = choices.get(selected).cloned().unwrap_or_default();
    glass::pill()
        .id((id, 0usize))
        .tooltip(tooltip(caption))
        .child(
            Button::new(id)
                .compact()
                .h(px(38.))
                .px_3()
                .rounded_full()
                .bg(rgba(0x00000000))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xdcdce0))
                        .child(current)
                        .child(icon("ChevronDown", 0x8a8a92, 10.)),
                )
                .dropdown_menu(move |menu, _, _| {
                    choices
                        .iter()
                        .enumerate()
                        .fold(menu, |menu, (index, label)| {
                            let gallery = gallery.clone();
                            menu.item(
                                PopupMenuItem::new(label.clone())
                                    .checked(index == selected)
                                    .on_click(move |_, _, cx| {
                                        let _ = gallery.update(cx, |this, cx| {
                                            apply(&mut this.view, index);
                                            cx.notify();
                                        });
                                    }),
                            )
                        })
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{model, InputState};
    use crate::Gallery;
    use gpui::{
        px, size, AppContext as _, Entity, Modifiers, MouseButton, TestAppContext,
        VisualTestContext,
    };

    fn open<'a>(
        cx: &'a mut TestAppContext,
        folder: &std::path::Path,
        prepare: impl FnOnce(&mut Gallery),
    ) -> (Entity<Gallery>, &'a mut VisualTestContext) {
        let mut gallery = None;
        cx.update(gpui_component::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut gallery = Gallery::load_folder(folder.to_owned());
                gallery.view.search = Some(cx.new(|cx| InputState::new(window, cx)));
                prepare(&mut gallery);
                gallery
            });
            gallery = Some(view.clone());
            gpui_component::Root::new(view, window, cx)
        });
        (gallery.unwrap(), cx)
    }

    #[gpui::test]
    fn drive_indicators_open_the_panel_and_fit_at_minimum_width(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let (gallery, cx) = open(cx, folder.path(), |gallery| {
            // Exercise the loaded presentation without contacting a real account.
            gallery.view.drive_connected = true;
            gallery.view.drive_loaded = true;
            gallery.view.drive_quota =
                Some((Some(15 * 1024u64.pow(3)), 141523 * 1024u64.pow(2) / 10));
        });
        for width in [760., 960., 1136.] {
            cx.simulate_resize(size(px(width), px(650.)));
            cx.run_until_parked();
            let drive = cx
                .debug_bounds("drive-storage")
                .expect("Drive quota card is visible");
            let free = cx.debug_bounds("free-up").expect("Free Up remains visible");
            assert!(drive.right() < px(width));
            assert!(free.bottom() <= drive.top());
            assert!(free.size.width >= px(57.));
        }
        let button = cx.debug_bounds("sync-gallery").unwrap();
        cx.simulate_click(button.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| gallery.read(cx).show_drive_panel));
        let panel = cx.debug_bounds("transfer-panel").expect("panel is shown");
        assert!(panel.right() < px(1136.));
        assert!(cx.debug_bounds("pause-sync").is_some());

        let history = cx.debug_bounds("transfer-completed").unwrap();
        cx.simulate_click(history.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| gallery.read(cx).transfer_history_tab));

        cx.simulate_click(gpui::point(px(900.), px(500.)), Modifiers::default());
        cx.run_until_parked();
        assert!(!cx.read(|cx| gallery.read(cx).show_drive_panel));
    }

    #[gpui::test]
    fn holding_ctrl_leaves_only_the_pictures(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("2026-01-02_12-00-00.png"), [0u8; 8]).unwrap();
        let (gallery, cx) = open(cx, folder.path(), |_| {});
        cx.update(|window, cx| {
            gallery.update(cx, |this, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus);
                this.items.focus = Some(focus);
                cx.notify();
            })
        });
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.run_until_parked();
        // Debug bounds outlive their frame, so only first appearances count.
        assert!(cx.debug_bounds("bare-0").is_none());
        let card = cx.debug_bounds("card-0").unwrap();
        let checkbox = card.origin + gpui::point(px(20.), px(20.));

        cx.simulate_modifiers_change(Modifiers::secondary_key());
        cx.run_until_parked();
        assert!(cx.debug_bounds("bare-0").is_some());

        // Released, the checkbox is back under the pointer.
        cx.simulate_modifiers_change(Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(checkbox, None, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_click(checkbox, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| gallery.read(cx).items.selected.len()), 1);
    }

    #[gpui::test]
    fn the_preview_bars_fit_and_close(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        for day in 1..=3 {
            let name = format!("2026-01-0{day}_12-00-00.png");
            std::fs::write(folder.path().join(name), [0u8; 8]).unwrap();
        }
        let (gallery, cx) = open(cx, folder.path(), |_| {});
        cx.simulate_resize(size(px(1200.), px(700.)));
        cx.run_until_parked();
        let card = cx.debug_bounds("card-0").unwrap();
        cx.simulate_click(card.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| gallery.read(cx).preview.is_some()));
        let info = cx.debug_bounds("preview-info").expect("details are shown");
        let close = cx.debug_bounds("close-preview").unwrap();
        let actions = cx.debug_bounds("preview-actions").unwrap();
        assert!(info.right() <= close.left());
        assert!(close.right() < px(1200.));
        assert!(actions.bottom() < px(700.) && actions.top() > info.bottom());

        cx.simulate_click(info.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| gallery.read(cx).preview.is_some()));
        cx.simulate_click(close.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| gallery.read(cx).preview.is_none()));
    }

    #[gpui::test]
    fn settings_take_the_place_of_the_pictures_and_give_it_back(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let (gallery, cx) = open(cx, folder.path(), |_| {});
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.update(|window, cx| gallery.update(cx, |this, cx| this.open_settings(window, cx)));
        cx.run_until_parked();
        let general = cx.debug_bounds("settings-general").expect("the sections");
        assert!(general.right() < px(260.));
        // The pages that only read; Drive and About would reach the network.
        for page in ["settings-shortcuts", "settings-record", "settings-link"] {
            let row = cx.debug_bounds(page).unwrap();
            cx.simulate_click(row.center(), Modifiers::default());
            cx.run_until_parked();
        }
        let back = cx.debug_bounds("settings-back").unwrap();
        cx.simulate_click(back.center(), Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| gallery.read(cx).settings.is_none()));
    }

    #[gpui::test]
    fn view_modes_selection_and_the_panels_work(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        for day in 1..=40 {
            let name = format!("2026-0{}-{:02}_12-00-00.png", 1 + day % 6, 1 + day % 27);
            std::fs::write(folder.path().join(name), [0u8; 8]).unwrap();
        }
        let (gallery, cx) = open(cx, folder.path(), |_| {});
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is not shown"));
            cx.simulate_click(bounds.center(), Modifiers::default());
            cx.run_until_parked();
        };
        assert!(cx.debug_bounds("card-0").is_some());
        assert!(cx.debug_bounds("scrubber").is_some(), "several day groups");

        click(cx, "view-list");
        let line = cx.debug_bounds("card-0").unwrap();
        assert!(line.size.width > px(800.), "list lines span the content");

        let track = cx.debug_bounds("scrubber").unwrap();
        let bottom = gpui::point(track.center().x, track.bottom() - px(2.));
        cx.simulate_mouse_down(bottom, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let scrolled =
            |cx: &mut VisualTestContext| cx.read(|cx| gallery.read(cx).scroll_position());
        assert!(scrolled(cx) > 500., "scrolled towards the end");
        cx.simulate_mouse_up(bottom, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(cx.read(|cx| gallery.read(cx).view.drag.is_none()));

        cx.update(|_, cx| {
            gallery.update(cx, |this, cx| {
                this.view.filters.sort = 1;
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert_eq!(scrolled(cx), 0.);

        click(cx, "view-medium");
        let card = cx.debug_bounds("card-0").unwrap();
        let start = gpui::point(card.left() - px(8.), card.top() + px(4.));
        let end = gpui::point(card.left() + px(20.), card.top() + px(30.));
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| gallery.read(cx).items.selected.len()), 1);

        click(cx, "free-up");
        assert!(cx.debug_bounds("free-up-panel").is_some());
        assert!(
            cx.debug_bounds("remove-all").is_none(),
            "nothing is on Drive"
        );
        cx.update(|_, cx| {
            gallery.update(cx, |this, cx| {
                this.show_free_up = false;
                cx.notify();
            })
        });

        click(cx, "manage-tags");
        assert!(cx.debug_bounds("tag-editor").is_some());
        cx.update(|_, cx| {
            gallery.update(cx, |this, cx| {
                this.view.tag_editor = None;
                cx.notify();
            })
        });

        cx.update(|_, cx| {
            gallery.update(cx, |this, cx| {
                this.view.filters.date = model::DATE_RANGE;
                cx.notify();
            })
        });
        cx.run_until_parked();
        click(cx, "date-picker");
        assert!(cx.debug_bounds("calendar").is_some());
        click(cx, "calendar-day-2");
        let b = cx.debug_bounds("calendar-day-20").unwrap().center();
        cx.simulate_mouse_move(b, None, Modifiers::default());
        cx.run_until_parked();
        click(cx, "calendar-day-20");
        let filters = cx.read(|cx| gallery.read(cx).view.filters.clone());
        assert!(filters.start.is_some() && filters.end.is_some());
        assert!(
            cx.read(|cx| gallery.read(cx).view.calendar.is_none()),
            "closes after a range"
        );

        cx.update(|_, cx| {
            gallery.update(cx, |this, cx| {
                this.view.filters.query = String::new();
                this.view.filters.start = chrono::NaiveDate::from_ymd_opt(2001, 1, 1);
                this.view.filters.end = this.view.filters.start;
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("gallery-empty").is_some());
    }
}
