//! Interface scale and Win32 calls GPUI lacks.

use gpui::{Pixels, Window};
use std::sync::OnceLock;

/// Follows the Windows "text size" setting.
pub fn scale() -> f32 {
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(system_text_scale)
}

/// Layout pixels. Use `gpui::px` for image and screen coordinates.
pub fn px(value: f32) -> Pixels {
    gpui::px(value * scale())
}

fn system_text_scale() -> f32 {
    if crate::engine::store_screenshots() {
        return 1.;
    }
    #[cfg(all(windows, not(test)))]
    {
        use windows::{
            core::w,
            Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
        };
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"SOFTWARE\Microsoft\Accessibility"),
                w!("TextScaleFactor"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut value as *mut u32).cast()),
                Some(&mut size),
            )
        };
        if status.is_ok() {
            return (value as f32 / 100.).clamp(1., 2.25);
        }
    }
    1.
}

#[cfg(windows)]
fn hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => {
            Some(windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut _))
        }
        _ => None,
    }
}

#[cfg(all(debug_assertions, windows))]
pub fn window_id(window: &Window) -> Option<u32> {
    hwnd(window).map(|hwnd| hwnd.0 as usize as u32)
}

/// Hides the window and its taskbar entry.
/// Hands memory back to the system once the app has settled in the tray. Pages that
/// are still needed fault back in when the window returns.
pub fn trim_memory() {
    #[cfg(windows)]
    std::thread::spawn(|| {
        use windows::Win32::System::{
            Memory::SetProcessWorkingSetSizeEx, Threading::GetCurrentProcess,
        };
        std::thread::sleep(std::time::Duration::from_secs(5));
        // SAFETY: the pseudo handle is this process; (-1, -1) only empties its working set.
        unsafe {
            let _ = SetProcessWorkingSetSizeEx(
                GetCurrentProcess(),
                usize::MAX,
                usize::MAX,
                Default::default(),
            );
        }
    });
}

/// Whether the app draws the title bar itself. GNOME on Wayland and XWayland leaves
/// that to the app.
pub fn custom_titlebar(window: &Window) -> bool {
    cfg!(any(windows, target_os = "macos"))
        || matches!(window.window_decorations(), gpui::Decorations::Client { .. })
}

pub fn decorations() -> Option<gpui::WindowDecorations> {
    cfg!(target_os = "linux").then_some(gpui::WindowDecorations::Client)
}

/// Lets the desktop match windows to the app's name and icon.
pub fn app_id() -> Option<String> {
    #[cfg(target_os = "linux")]
    return Some(crate::x11::APP_ID.to_owned());
    #[cfg(not(target_os = "linux"))]
    None
}

/// Centres the macOS window buttons in the app's title bar.
pub fn traffic_lights() -> Option<gpui::Point<gpui::Pixels>> {
    cfg!(target_os = "macos")
        .then(|| gpui::point(gpui::px(16.), (px(48.) - gpui::px(14.)) / 2.))
}

pub fn hide(window: &mut Window, cx: &mut gpui::App) {
    // Nothing needs the decoded pictures while the window is away.
    crate::thumbnail::release(window, cx);
    trim_memory();
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
        if let Some(hwnd) = hwnd(window) {
            // SAFETY: the HWND belongs to the current window on the UI thread.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            return;
        }
    }
    #[cfg(target_os = "macos")]
    {
        cx.hide();
        return;
    }
    #[cfg(target_os = "linux")]
    if crate::desktop::has_tray() && crate::x11::withdraw(window) {
        return;
    }
    let _ = cx;
    window.minimize_window();
}

/// Shown, not minimized and not blocked by a modal.
pub fn can_dismiss(window: &Window) -> bool {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window) {
        use windows::Win32::UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::{IsIconic, IsWindowVisible},
        };
        // SAFETY: the HWND belongs to the current window on the UI thread.
        return unsafe {
            IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
                && IsWindowEnabled(hwnd).as_bool()
        };
    }
    window.is_window_active()
}

pub fn reveal(window: &mut Window, cx: &mut gpui::App) {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window) {
        use windows::Win32::UI::WindowsAndMessaging::{
            IsIconic, ShowWindowAsync, SW_RESTORE, SW_SHOW,
        };
        // A synchronous show would drop the frame while GPUI is borrowed.
        unsafe {
            let command = if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindowAsync(hwnd, command);
        }
    }
    #[cfg(target_os = "linux")]
    crate::x11::restore(window);
    cx.activate(true);
    window.activate_window();
}

/// Windows from global shortcuts must claim the foreground.
pub fn raise(window: &mut Window, cx: &mut gpui::App) {
    cx.activate(true);
    window.activate_window();
    window.defer(cx, |window, _| {
        #[cfg(windows)]
        if let Some(hwnd) = hwnd(window) {
            take_foreground(hwnd);
        }
        #[cfg(not(windows))]
        window.activate_window();
    });
}

/// Covers a monitor, in physical pixels.
pub fn cover(window: &mut Window, x: i32, y: i32, w: u32, h: u32, cx: &mut gpui::App) {
    window.defer(cx, move |window, _| {
        #[cfg(windows)]
        if let Some(hwnd) = hwnd(window) {
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowLongPtrW, SetWindowPos, GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED,
                SWP_SHOWWINDOW, WS_POPUP, WS_VISIBLE,
            };
            // Without a frame the client area is exactly the window rectangle.
            unsafe {
                SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
            }
            // Twice, as a DPI change resizes the first time.
            for _ in 0..2 {
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        w as i32,
                        h as i32,
                        SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                    );
                }
            }
            take_foreground(hwnd);
            return;
        }
        let _ = (x, y, w, h);
        window.activate_window();
    });
}

#[cfg(windows)]
fn take_foreground(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::{
        System::Threading::{AttachThreadInput, GetCurrentThreadId},
        UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
        },
    };
    unsafe {
        let current = GetCurrentThreadId();
        let foreground = GetWindowThreadProcessId(GetForegroundWindow(), None);
        // Attaching input queues bypasses the focus lock.
        let attached = foreground != 0
            && foreground != current
            && AttachThreadInput(current, foreground, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(current, foreground, false);
        }
    }
}

static GLASS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the system frosts what is behind the main window.
pub fn glass() -> bool {
    GLASS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Without transparency effects the backdrop is flat grey.
#[cfg(windows)]
fn transparency_enabled() -> bool {
    use windows::{
        core::w,
        Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
    };
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: buffer and size describe the same DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value != 0
}

/// Windows 11 only.
pub fn frost(window: &Window) {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window)
        // Pictures of the window cannot include the backdrop.
        .filter(|_| transparency_enabled() && !crate::engine::store_screenshots())
    {
        use windows::Win32::{
            Graphics::Dwm::{
                DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_TRANSIENTWINDOW,
                DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
            },
            UI::Controls::MARGINS,
        };
        let dark = 1i32;
        let backdrop = DWMSBT_TRANSIENTWINDOW;
        let everywhere = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: the values outlive the calls; the window is on this thread.
        let frosted = unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast(),
                std::mem::size_of_val(&dark) as u32,
            );
            DwmExtendFrameIntoClientArea(hwnd, &everywhere).is_ok()
                && DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    std::ptr::from_ref(&backdrop).cast(),
                    std::mem::size_of_val(&backdrop) as u32,
                )
                .is_ok()
        };
        GLASS.store(frosted, std::sync::atomic::Ordering::Relaxed);
    }
    let _ = window;
}

pub fn round_corners(window: &Window) {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window) {
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        };
        let corners = DWMWCP_ROUND;
        // SAFETY: the value outlives the call; the window is on this thread.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corners).cast(),
                std::mem::size_of_val(&corners) as u32,
            );
        }
    }
    let _ = window;
}

/// Physical screen pixels.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Centres the window by the icon, away from the taskbar. `work` is `screen` minus the taskbar.
fn beside(icon: Anchor, screen: Anchor, work: Anchor, width: i32, height: i32) -> (i32, i32) {
    const GAP: i32 = 8;
    // Taskbar size per edge: left, top, right, bottom.
    let taken = [
        work.left - screen.left,
        work.top - screen.top,
        screen.right - work.right,
        screen.bottom - work.bottom,
    ];
    let (x, y) = ((icon.left + icon.right) / 2, (icon.top + icon.bottom) / 2);
    let edge = match (0..4).max_by_key(|&edge| taken[edge]) {
        Some(edge) if taken[edge] > 0 => edge,
        // Auto-hidden taskbar takes no space.
        _ => {
            let away = [
                x - screen.left,
                y - screen.top,
                screen.right - x,
                screen.bottom - y,
            ];
            (0..4).min_by_key(|&edge| away[edge]).unwrap_or(3)
        }
    };
    let (left, top) = match edge {
        0 => (icon.right + GAP, y - height / 2),
        1 => (x - width / 2, icon.bottom + GAP),
        2 => (icon.left - GAP - width, y - height / 2),
        _ => (x - width / 2, icon.top - GAP - height),
    };
    (
        left.min(work.right - width - GAP).max(work.left + GAP),
        top.min(work.bottom - height - GAP).max(work.top + GAP),
    )
}

/// Position and size in physical pixels; arguments are layout pixels.
#[cfg(windows)]
pub fn tray_placement(icon: Anchor, width: f32, height: f32) -> (i32, i32, u32, u32) {
    use windows::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    };
    let centre = POINT {
        x: (icon.left + icon.right) / 2,
        y: (icon.top + icon.bottom) / 2,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut other) = (96u32, 96u32);
    // SAFETY: the monitor handle is valid for both queries.
    let known = unsafe {
        let monitor = MonitorFromPoint(centre, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
        GetMonitorInfoW(monitor, &mut info).as_bool()
    };
    let scale = dpi as f32 / 96. * scale();
    let (width, height) = ((width * scale) as i32, (height * scale).ceil() as i32);
    let anchor = |rect: RECT| Anchor {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    };
    let (left, top) = if known {
        beside(
            icon,
            anchor(info.rcMonitor),
            anchor(info.rcWork),
            width,
            height,
        )
    } else {
        (centre.x - width / 2, icon.top - height)
    };
    (left, top, width as u32, height as u32)
}

#[cfg(not(windows))]
pub fn tray_placement(icon: Anchor, width: f32, height: f32) -> (i32, i32, u32, u32) {
    (
        (icon.left + icon.right) / 2 - width as i32 / 2,
        icon.bottom + 8,
        width as u32,
        height as u32,
    )
}

#[cfg(test)]
mod placement_tests {
    use super::{beside, Anchor};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Anchor {
        Anchor {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_window_opens_away_from_whichever_edge_holds_the_taskbar() {
        let screen = rect(0, 0, 1920, 1080);
        let place = |icon, work| beside(icon, screen, work, 200, 300);
        // Bottom taskbar
        let icon = rect(1700, 1048, 1724, 1072);
        assert_eq!(place(icon, rect(0, 0, 1920, 1040)), (1612, 732));
        // Top taskbar
        let icon = rect(1700, 8, 1724, 32);
        assert_eq!(place(icon, rect(0, 40, 1920, 1080)), (1612, 48));
        // Right taskbar
        let icon = rect(1884, 900, 1908, 924);
        assert_eq!(place(icon, rect(0, 0, 1872, 1080)), (1664, 762));
        // Left taskbar
        let icon = rect(12, 500, 36, 524);
        assert_eq!(place(icon, rect(48, 0, 1920, 1080)), (56, 362));
        // Hidden taskbar: nearest edge
        let icon = rect(1884, 500, 1908, 524);
        assert_eq!(place(icon, screen), (1676, 362));
    }
}

/// Accent colour
pub struct Accent {
    pub key: &'static str,
    pub soft: u32,
    pub top: u32,
    pub bright: u32,
    pub base: u32,
    pub ink: u32,
}

const fn accent_of(key: &'static str, shades: [u32; 5]) -> Accent {
    Accent {
        key,
        soft: shades[0],
        top: shades[1],
        bright: shades[2],
        base: shades[3],
        ink: shades[4],
    }
}

pub const ACCENTS: [Accent; 6] = [
    accent_of("amber", [0xffd77a, 0xffc94f, 0xffb900, 0xf59e0b, 0x221500]),
    accent_of("blue", [0xa9d3ff, 0x74b9ff, 0x4da3ff, 0x2f80ed, 0x03152b]),
    accent_of("violet", [0xd6c4ff, 0xb79bff, 0xa585ff, 0x8260ee, 0x120830]),
    accent_of("green", [0xa7f0c9, 0x5fe0a0, 0x34d388, 0x1fae6b, 0x03200f]),
    accent_of("rose", [0xffc2d4, 0xff8fb0, 0xff6f9a, 0xec4877, 0x2b0311]),
    accent_of(
        "graphite",
        [0xf0f0f5, 0xe6e6ee, 0xd4d4de, 0xb4b4c2, 0x15151b],
    ),
];

static ACCENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn accent() -> &'static Accent {
    &ACCENTS[ACCENT.load(std::sync::atomic::Ordering::Relaxed)]
}

pub fn set_accent(key: &str, cx: &mut gpui::App) {
    let at = ACCENTS.iter().position(|accent| accent.key == key);
    ACCENT.store(at.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
    let accent = accent();
    let theme = gpui_component::Theme::global_mut(cx);
    theme.colors.caret = gpui::rgb(accent.bright).into();
    theme.colors.ring = gpui::rgb(accent.bright).into();
    theme.colors.link = gpui::rgb(accent.bright).into();
    theme.colors.link_hover = gpui::rgb(accent.soft).into();
    theme.colors.link_active = gpui::rgb(accent.base).into();
}

/// Alpha out of 255.
pub fn tint(color: u32, alpha: u8) -> gpui::Rgba {
    gpui::rgba((color << 8) | u32::from(alpha))
}

/// Ease-out curve.
pub fn entrance(milliseconds: u64) -> gpui::Animation {
    gpui::Animation::new(std::time::Duration::from_millis(milliseconds))
        .with_easing(|t| 1. - (1. - t).powi(4))
}

pub fn appear(
    id: &'static str,
    milliseconds: u64,
    layer: impl gpui::IntoElement,
) -> impl gpui::IntoElement {
    use gpui::{AnimationExt, ParentElement, Styled};
    gpui::div()
        .absolute()
        .inset_0()
        .child(layer)
        .with_animation(id, entrance(milliseconds), |layer, t| layer.opacity(t))
}
