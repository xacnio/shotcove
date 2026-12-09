//! What GPUI lacks on Linux: hiding a window to the tray, bringing it back and
//! telling the desktop the app's name and icon.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::{
    connection::Connection,
    protocol::xproto::{
        ClientMessageEvent, ConnectionExt, EventMask, UnmapNotifyEvent, Window,
        UNMAP_NOTIFY_EVENT,
    },
    rust_connection::RustConnection,
};

/// Class of every window; the installed desktop entry expects it.
pub const APP_ID: &str = "shotcove";

fn connect(window: &gpui::Window) -> Option<(RustConnection, Window, Window)> {
    let id = match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return None,
    };
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    Some((connection, root, id))
}

const TO_WINDOW_MANAGER: fn() -> EventMask =
    || EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;

/// Takes the window off the screen and the dock. False when it could not be done.
pub fn withdraw(window: &gpui::Window) -> bool {
    let withdrawn = || {
        let (connection, root, id) = connect(window)?;
        connection.unmap_window(id).ok()?.check().ok()?;
        // ICCCM: tell the window manager the window was withdrawn.
        let event = UnmapNotifyEvent {
            response_type: UNMAP_NOTIFY_EVENT,
            sequence: 0,
            event: root,
            window: id,
            from_configure: false,
        };
        connection
            .send_event(false, root, TO_WINDOW_MANAGER(), event)
            .ok()?
            // Waits for the server, which would otherwise drop the request with the
            // connection.
            .check()
            .ok()?;
        Some(())
    };
    withdrawn().is_some()
}

/// Maps the window again and asks the window manager to focus it.
pub fn restore(window: &gpui::Window) {
    let restored = || {
        let (connection, root, id) = connect(window)?;
        connection.map_window(id).ok()?.check().ok()?;
        let active = connection
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .ok()?
            .reply()
            .ok()?
            .atom;
        // Source 2 (pager): the request comes from a direct user action.
        let event = ClientMessageEvent::new(32, id, active, [2, 0, 0, 0, 0]);
        connection
            .send_event(false, root, TO_WINDOW_MANAGER(), event)
            .ok()?
            .check()
            .ok()?;
        Some(())
    };
    let _ = restored();
}

/// The dock takes the name and icon from a desktop entry; a copy that was not
/// installed system-wide (AppImage, bare binary) writes its own.
pub fn register_desktop_entry() {
    if std::path::Path::new("/usr/share/applications/Shotcove.desktop").exists() {
        return;
    }
    let program = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let (Some(data), Some(program)) = (dirs::data_dir(), program) else {
        return;
    };
    let icon = data.join("icons/hicolor/128x128/apps/shotcove.png");
    let entry = data.join("applications/shotcove.desktop");
    let program = program
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Shotcove\n\
         Comment=Screenshot tool with Google Drive sync\nExec=\"{program}\"\nIcon={}\n\
         Terminal=false\nCategories=Utility;Graphics;\nStartupWMClass={APP_ID}\n",
        icon.display()
    );
    let write = |path: &std::path::Path, bytes: &[u8]| {
        if std::fs::read(path).is_ok_and(|old| old == bytes) {
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, bytes);
    };
    write(&icon, include_bytes!("../assets/app/128x128.png"));
    write(&entry, content.as_bytes());
}
