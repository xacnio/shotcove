use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// Shortcuts

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutCapture {
    #[default]
    Area,
    Window,
    Fullscreen,
    FullscreenCurrent, // only the monitor under the cursor
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutAction {
    OpenEditor,
    Save,
    CopyImage,
    DirectLink,
    DriveLink,
}

fn default_true() -> bool {
    true
}
fn default_printscreen_actions() -> Vec<ShortcutAction> {
    vec![ShortcutAction::OpenEditor]
}

/// Background of directly saved captures when padding is on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BgTemplate {
    #[serde(default = "default_bg_type")]
    pub bg_type: String, // "solid" | "gradient"
    #[serde(default = "default_color1")]
    pub color1: String,
    #[serde(default = "default_color2")]
    pub color2: String,
    #[serde(default = "default_angle")]
    pub angle: f32,
    #[serde(default = "default_padding")]
    pub padding: u32,
    #[serde(default)]
    pub border_radius: u32,
    #[serde(default = "default_true")]
    pub shadow: bool,
}

fn default_bg_type() -> String {
    "gradient".into()
}
fn default_color1() -> String {
    "#14141e".into()
}
fn default_color2() -> String {
    "#282840".into()
}
fn default_angle() -> f32 {
    135.0
}
fn default_padding() -> u32 {
    60
}

impl Default for BgTemplate {
    fn default() -> Self {
        Self {
            bg_type: default_bg_type(),
            color1: default_color1(),
            color2: default_color2(),
            angle: default_angle(),
            padding: default_padding(),
            border_radius: 0,
            shadow: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutSlot {
    pub id: String,
    pub combo: String,
    pub capture: ShortcutCapture,
    /// Actions in order; see ShortcutAction.
    pub actions: Vec<ShortcutAction>,
    pub show_in_menu: bool,
    pub label: String,
    /// Overlays on all monitors, or only the one under the cursor.
    #[serde(default = "default_true")]
    pub multi_monitor: bool,
    /// `None` uses the default background.
    #[serde(default)]
    pub bg_template: Option<BgTemplate>,
    /// Sidebar icon; `None` picks one by capture type.
    #[serde(default)]
    pub icon: Option<String>,
}

pub fn default_shortcuts() -> Vec<ShortcutSlot> {
    let combo = |n: u8| format!("Ctrl+Shift+{n}");
    vec![
        ShortcutSlot {
            id: "area_editor".into(),
            combo: combo(1),
            capture: ShortcutCapture::Area,
            actions: vec![ShortcutAction::OpenEditor],
            show_in_menu: true,
            label: String::new(),
            multi_monitor: true,
            bg_template: None,
            icon: None,
        },
        ShortcutSlot {
            id: "area_link".into(),
            combo: combo(2),
            capture: ShortcutCapture::Area,
            actions: vec![ShortcutAction::Save, ShortcutAction::DirectLink],
            show_in_menu: true,
            label: String::new(),
            multi_monitor: true,
            bg_template: None,
            // Own icon, to differ from area_editor.
            icon: Some("link".into()),
        },
        ShortcutSlot {
            id: "fullscreen_editor".into(),
            combo: combo(3),
            capture: ShortcutCapture::Fullscreen,
            actions: vec![ShortcutAction::OpenEditor],
            show_in_menu: true,
            label: String::new(),
            multi_monitor: true,
            bg_template: None,
            icon: None,
        },
        ShortcutSlot {
            id: "window_editor".into(),
            combo: combo(4),
            capture: ShortcutCapture::Window,
            actions: vec![ShortcutAction::OpenEditor],
            show_in_menu: true,
            label: String::new(),
            multi_monitor: true,
            bg_template: None,
            icon: None,
        },
    ]
}

// Image format

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpg,
    Webp,
    Avif,
    Bmp,
}

impl ImageFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Avif => "avif",
            ImageFormat::Bmp => "bmp",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    Full,
    #[default]
    LocalFirst,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum CustomMethod {
    Get,
    Post,
    Put,
    Patch,
}

impl Default for CustomMethod {
    fn default() -> Self {
        Self::Post
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CustomBodyType {
    /// File as a multipart part
    Multipart,
    /// Base64 file in a URL-encoded field
    FormData,
    /// Base64 file in a JSON field
    Json,
    /// Raw binary body
    Binary,
}

impl Default for CustomBodyType {
    fn default() -> Self {
        Self::Multipart
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CustomResponseType {
    /// The body is the URL
    PlainText,
    /// JSON path such as "data.url" or "files[0].url"
    JsonPath,
    /// Response header such as "Location"
    Header,
    /// First capture group of a regex on the body
    Regex,
}

impl Default for CustomResponseType {
    fn default() -> Self {
        Self::JsonPath
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomProvider {
    /// Provider id, e.g. "custom_0"
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub method: CustomMethod,
    pub url: String,
    /// "Key: Value" lines
    pub headers: String,
    pub body_type: CustomBodyType,
    /// Field name of the file
    pub file_field: String,
    /// "key=value" lines
    pub extra_fields: String,
    pub response_type: CustomResponseType,
    /// JSON path, header name or regex, depending on response_type.
    pub response_value: String,
    /// Extensions without dot; empty accepts all. Others are converted to the first.
    #[serde(default)]
    pub accepted_formats: Vec<String>,
}

impl Default for CustomProvider {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            method: CustomMethod::Post,
            url: String::new(),
            headers: String::new(),
            body_type: CustomBodyType::Multipart,
            file_field: "file".into(),
            extra_fields: String::new(),
            response_type: CustomResponseType::JsonPath,
            response_value: String::new(),
            accepted_formats: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkeys_enabled: bool,
    pub shortcuts: Vec<ShortcutSlot>,
    pub format: ImageFormat,
    /// Defaults to Pictures\Shotcove when empty.
    pub screenshots_dir: String,
    pub autostart: bool,
    pub sync_enabled: bool,
    /// Drive folder name
    pub drive_folder_name: String,
    pub google_client_id: String,
    pub google_client_secret: String,
    /// Enabled providers are tried in order
    pub direct_link_providers: Vec<ProviderConfig>,
    pub imgbb_api_key: String,
    pub freeimage_api_key: String,
    pub catbox_userhash: String,
    #[serde(default)]
    pub custom_providers: Vec<CustomProvider>,
    /// Order of built-in and custom provider ids.
    #[serde(default)]
    pub provider_order: Vec<String>,
    pub jpeg_quality: u8,
    /// Persisted pause state of the sync queue
    pub sync_paused: bool,
    /// Open the gallery on startup
    pub start_with_gallery: bool,
    pub sync_mode: SyncMode,
    pub language: String,
    pub run_as_admin: bool,
    pub printscreen_enabled: bool,
    /// PrintScreen is a fixed key, configured apart from `shortcuts`.
    #[serde(default = "default_printscreen_actions")]
    pub printscreen_actions: Vec<ShortcutAction>,
    #[serde(default = "default_true")]
    pub printscreen_multi_monitor: bool,
    #[serde(default)]
    pub printscreen_bg_template: Option<BgTemplate>,
    /// Onboarding finished
    #[serde(default)]
    pub onboarded: bool,
    /// Check for updates on startup
    #[serde(default = "default_true")]
    pub auto_update: bool,
    /// Accepted Terms/Privacy version; a mismatch prompts again.
    #[serde(default)]
    pub accepted_legal_version: String,
    /// Last version whose "What's New" was shown.
    #[serde(default)]
    pub last_seen_version: String,
    /// Update version already announced.
    #[serde(default)]
    pub last_notified_update_version: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkeys_enabled: true,
            shortcuts: default_shortcuts(),
            format: ImageFormat::Png,
            screenshots_dir: String::new(),
            autostart: false,
            sync_enabled: true,
            drive_folder_name: "Shotcove".into(),
            google_client_id: String::new(),
            google_client_secret: String::new(),
            direct_link_providers: vec![
                ProviderConfig {
                    id: "prntscr".into(),
                    enabled: true,
                },
                ProviderConfig {
                    id: "imgbb".into(),
                    enabled: false,
                },
                ProviderConfig {
                    id: "freeimage".into(),
                    enabled: false,
                },
                ProviderConfig {
                    id: "catbox".into(),
                    enabled: false,
                },
            ],
            imgbb_api_key: String::new(),
            freeimage_api_key: String::new(),
            catbox_userhash: String::new(),
            custom_providers: vec![],
            provider_order: vec![],
            jpeg_quality: 95,
            sync_paused: false,
            start_with_gallery: true,
            sync_mode: SyncMode::LocalFirst,
            language: "en".into(),
            run_as_admin: false,
            printscreen_enabled: true,
            printscreen_actions: default_printscreen_actions(),
            printscreen_multi_monitor: true,
            printscreen_bg_template: None,
            onboarded: false,
            auto_update: true,
            accepted_legal_version: String::new(),
            last_seen_version: String::new(),
            last_notified_update_version: String::new(),
        }
    }
}

// XOR-obfuscated by build.rs, so `strings` does not reveal them.
mod embedded_creds {
    include!(concat!(env!("OUT_DIR"), "/credentials.rs"));
}

fn xor_decrypt(enc: &[u8], key: &[u8]) -> String {
    enc.iter()
        .zip(key.iter().cycle())
        .map(|(b, k)| (b ^ k) as char)
        .collect()
}

/// Whether OAuth credentials were embedded at build time.
pub fn has_builtin_credentials() -> bool {
    !default_client_id().is_empty()
}

fn default_client_id() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| xor_decrypt(embedded_creds::_ENC_CLIENT_ID, embedded_creds::_CRED_KEY))
}

fn default_client_secret() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        xor_decrypt(
            embedded_creds::_ENC_CLIENT_SECRET,
            embedded_creds::_CRED_KEY,
        )
    })
}

impl Settings {
    pub fn effective_google_client_id(&self) -> &str {
        let id = self.google_client_id.trim();
        if id.is_empty() {
            default_client_id()
        } else {
            id
        }
    }

    pub fn effective_google_client_secret(&self) -> &str {
        let s = self.google_client_secret.trim();
        if s.is_empty() {
            default_client_secret()
        } else {
            s
        }
    }

    pub fn resolved_screenshots_dir(&self) -> PathBuf {
        if !self.screenshots_dir.trim().is_empty() {
            return PathBuf::from(self.screenshots_dir.trim());
        }
        let pictures = dirs_pictures().unwrap_or_else(|| PathBuf::from("."));
        pictures.join("Shotcove")
    }
}

fn dirs_pictures() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Pictures"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Pictures"))
    }
}

/// Migrates the short-lived Cmd defaults back to Ctrl; custom combos are kept.
#[cfg(target_os = "macos")]
fn migrate_legacy_ctrl_shortcuts(settings: &mut Settings) {
    for slot in &mut settings.shortcuts {
        if let Some(n) = slot.combo.strip_prefix("Cmd+Shift+") {
            if n.len() == 1 && n.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                slot.combo = format!("Ctrl+Shift+{n}");
            }
        }
    }
}
#[cfg(not(target_os = "macos"))]
fn migrate_legacy_ctrl_shortcuts(_settings: &mut Settings) {}

/// Gives `area_link` its icon in older configs.
fn migrate_area_link_icon(settings: &mut Settings) {
    if let Some(slot) = settings.shortcuts.iter_mut().find(|s| s.id == "area_link") {
        if slot.icon.is_none() {
            slot.icon = Some("link".into());
        }
    }
}

/// Reads `settings.json` and applies migrations.
pub fn load(config_dir: &std::path::Path) -> Settings {
    let mut settings: Settings = std::fs::read_to_string(config_dir.join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    migrate_legacy_ctrl_shortcuts(&mut settings);
    migrate_area_link_icon(&mut settings);
    settings
}
