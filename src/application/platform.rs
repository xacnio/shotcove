//! Autostart, elevation, single instance and the modal settings window.

use crate::engine;
use std::{
    io::{Read as _, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    time::Duration,
};

/// Autostart entry name of earlier releases, so upgrades keep it.
const AUTOSTART_NAME: &str = "Shotcove";
/// Command line flag of a start with the session.
pub const AUTOSTART_ARGUMENT: &str = "--autostart";
/// Command line flag of the elevated copy, which must wait for the one it replaces to leave.
#[cfg(windows)]
const REPLACE_ARGUMENT: &str = "--replace";

/// Shared with earlier releases, so only one of them runs.
pub const INSTANCE_NAME: &str = "Local\\ShotcoveSingleInstanceMutex";
pub const INSTANCE_PORT: u16 = 51823;

/// The sandbox never touches the session, registry or shortcuts.
fn isolated() -> bool {
    cfg!(test) || engine::sandbox().is_some()
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

// Single instance

pub enum Instance {
    /// The running instance; the listener receives later launches.
    First(Option<async_channel::Receiver<Option<PathBuf>>>),
    /// Another instance has been notified.
    Second,
}

/// Claims the instance, or hands `argument` to the one that holds it.
pub fn single_instance(argument: Option<&Path>) -> Instance {
    if isolated() {
        return Instance::First(None);
    }
    claim(INSTANCE_NAME, INSTANCE_PORT, argument)
}

#[cfg(windows)]
fn claim(name: &str, port: u16, argument: Option<&Path>) -> Instance {
    let replaces = std::env::args_os().any(|argument| argument == REPLACE_ARGUMENT);
    let patience = Duration::from_secs(if replaces { 30 } else { 0 });
    claim_within(patience, name, port, argument)
}

/// Gives the instance that holds the claim `patience` to leave.
#[cfg(windows)]
fn claim_within(patience: Duration, name: &str, port: u16, argument: Option<&Path>) -> Instance {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS},
            System::Threading::CreateMutexW,
        },
    };
    let name = wide(name);
    let deadline = std::time::Instant::now() + patience;
    loop {
        // Released by Windows when the process ends.
        let Ok(mutex) = (unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }) else {
            return Instance::First(None);
        };
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            return Instance::First(listen(port));
        }
        // An open handle would keep the name taken after the other instance left.
        let _ = unsafe { CloseHandle(mutex) };
        if std::time::Instant::now() >= deadline {
            signal(port, argument);
            return Instance::Second;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Set for the copy that replaces this one, which must wait for it to leave.
pub const RELAUNCH: &str = "SHOTCOVE_RELAUNCH";

/// Holding the port is the claim.
#[cfg(target_os = "linux")]
fn claim(_name: &str, port: u16, argument: Option<&Path>) -> Instance {
    let attempts = if std::env::var_os(RELAUNCH).is_some() {
        std::env::remove_var(RELAUNCH);
        50
    } else {
        1
    };
    for attempt in 1..=attempts {
        if let Some(launches) = listen(port) {
            return Instance::First(Some(launches));
        }
        if attempt < attempts {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    signal(port, argument);
    Instance::Second
}

/// macOS keeps one copy of an app by itself.
#[cfg(target_os = "macos")]
fn claim(_name: &str, _port: u16, _argument: Option<&Path>) -> Instance {
    Instance::First(None)
}

/// The first instance may hold the mutex before it listens.
#[cfg_attr(not(windows), allow(dead_code))]
fn signal(port: u16, argument: Option<&Path>) {
    let address: SocketAddr = (Ipv4Addr::LOCALHOST, port).into();
    for _ in 0..5 {
        if let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(200)) {
            if let Some(path) = argument {
                let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
                let _ = stream.write_all(path.to_string_lossy().as_bytes());
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// One connection per launch, optionally with a file to open.
#[cfg_attr(not(windows), allow(dead_code))]
fn listen(port: u16) -> Option<async_channel::Receiver<Option<PathBuf>>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok()?;
    let (sender, receiver) = async_channel::unbounded();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut text = String::new();
            let _ = stream.take(4096).read_to_string(&mut text);
            let file = Some(PathBuf::from(text.trim())).filter(|path| path.is_file());
            if sender.send_blocking(file).is_err() {
                break;
            }
        }
    });
    Some(receiver)
}

// Start with the session

/// Whether the executable runs from Cargo's output folder.
pub fn is_build_output() -> bool {
    std::env::current_exe().is_ok_and(|path| in_build_output(&path))
}

fn in_build_output(executable: &std::path::Path) -> bool {
    let folders: Vec<_> = executable
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    folders
        .windows(2)
        .any(|pair| pair[0] == "target" && (pair[1] == "release" || pair[1] == "debug"))
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    if isolated() {
        log::info!("autostart {enabled} not applied in a trial run");
        return Ok(());
    }
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    write_autostart(enabled, &executable)
}

#[cfg(windows)]
fn write_autostart(enabled: bool, executable: &Path) -> Result<(), String> {
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::Registry::{
                RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_BINARY,
                REG_SZ, RRF_RT_ANY,
            },
        },
    };
    let run = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run");
    let approved = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
    let name = wide(AUTOSTART_NAME);
    let name = PCWSTR(name.as_ptr());
    if !enabled {
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, run, name) };
        if status.is_ok() || status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        return Err(format!("Cannot remove the startup entry: {status:?}"));
    }
    let command = wide(&format!(
        "\"{}\" {AUTOSTART_ARGUMENT}",
        executable.display()
    ));
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            run,
            name,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            (command.len() * 2) as u32,
        )
    };
    if status.is_err() {
        return Err(format!("Cannot add the startup entry: {status:?}"));
    }
    // Clears the "disabled" state kept by Task Manager.
    let known = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            approved,
            name,
            RRF_RT_ANY,
            None,
            None,
            None,
        )
    };
    if known.is_ok() {
        let allowed: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let _ = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                approved,
                name,
                REG_BINARY.0,
                Some(allowed.as_ptr().cast()),
                allowed.len() as u32,
            )
        };
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn write_autostart(enabled: bool, executable: &Path) -> Result<(), String> {
    let directory = dirs::home_dir()
        .ok_or("No home folder")?
        .join("Library/LaunchAgents");
    let file = directory.join(format!("{AUTOSTART_NAME}.plist"));
    if !enabled {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    std::fs::write(file, launch_agent(executable)).map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
fn launch_agent(executable: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n<key>Label</key>\n<string>{AUTOSTART_NAME}</string>\n\
         <key>ProgramArguments</key>\n<array><string>{}</string>\
         <string>{AUTOSTART_ARGUMENT}</string></array>\n\
         <key>RunAtLoad</key>\n<true/>\n</dict>\n</plist>",
        executable.display()
    )
}

#[cfg(not(any(windows, target_os = "macos")))]
fn write_autostart(enabled: bool, executable: &Path) -> Result<(), String> {
    let directory = dirs::home_dir()
        .ok_or("No home folder")?
        .join(".config/autostart");
    let file = directory.join(format!("{AUTOSTART_NAME}.desktop"));
    if !enabled {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let program = std::env::var("APPIMAGE").unwrap_or_else(|_| executable.display().to_string());
    std::fs::write(
        file,
        format!(
            "[Desktop Entry]\nType=Application\nVersion=1.0\nName={AUTOSTART_NAME}\n\
             Comment={AUTOSTART_NAME}startup script\nExec={program} {AUTOSTART_ARGUMENT}\n\
             StartupNotify=false\nTerminal=false"
        ),
    )
    .map_err(|error| error.to_string())
}

// Administrator mode (Windows)

pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::{CloseHandle, HANDLE},
            Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut length = 0u32;
            let known = GetTokenInformation(
                token,
                TokenElevation,
                Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut length,
            )
            .is_ok();
            let _ = CloseHandle(token);
            known && elevation.TokenIsElevated != 0
        }
    }
    #[cfg(not(windows))]
    false
}

/// Starts an elevated copy and ends this one; stays when the prompt is refused.
pub fn restart_as_admin() {
    if isolated() {
        return;
    }
    #[cfg(windows)]
    {
        use windows::{
            core::{w, PCWSTR},
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        };
        // A packaged exe cannot be elevated by path; its app entry can.
        let target = if is_packaged() {
            match package_family_name() {
                Some(family) => format!("shell:AppsFolder\\{family}!SHOTCOVE"),
                None => return,
            }
        } else {
            match std::env::current_exe() {
                Ok(executable) => executable.to_string_lossy().into_owned(),
                Err(_) => return,
            }
        };
        let executable = wide(&target);
        let arguments = wide(REPLACE_ARGUMENT);
        let started = unsafe {
            ShellExecuteW(
                None,
                w!("runas"),
                PCWSTR(executable.as_ptr()),
                PCWSTR(arguments.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // Values above 32 mean the new process was started.
        if started.0 as usize > 32 {
            std::process::exit(0);
        }
    }
}

#[cfg(windows)]
fn schtasks(arguments: &[&str]) -> bool {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks")
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|status| status.success())
}

/// Logon task with highest privileges; needs an elevated process.
pub fn create_admin_autostart() -> Result<(), String> {
    if isolated() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        let command = if is_packaged() {
            // The exe inside the package cannot be started by path; the app entry can,
            // and RunAs from this elevated task keeps it elevated.
            let family = package_family_name().ok_or("no package family name")?;
            format!(
                "powershell -NoProfile -WindowStyle Hidden -Command Start-Process \
                 'shell:AppsFolder\\{family}!SHOTCOVE' -ArgumentList '{AUTOSTART_ARGUMENT}' -Verb RunAs"
            )
        } else {
            let executable = std::env::current_exe().map_err(|error| error.to_string())?;
            format!("\"{}\" {AUTOSTART_ARGUMENT}", executable.display())
        };
        let arguments = [
            "/create", "/f", "/tn", "Shotcove", "/tr", &command, "/sc", "onlogon", "/rl", "highest",
        ];
        if !schtasks(&arguments) {
            return Err("schtasks /create failed".into());
        }
    }
    Ok(())
}

pub fn remove_admin_autostart() {
    if isolated() {
        return;
    }
    #[cfg(windows)]
    schtasks(&["/delete", "/f", "/tn", "Shotcove"]);
}

#[cfg(windows)]
fn package_family_name() -> Option<String> {
    extern "system" {
        fn GetCurrentPackageFamilyName(length: *mut u32, name: *mut u16) -> u32;
    }
    let mut length = 0u32;
    unsafe {
        GetCurrentPackageFamilyName(&mut length, std::ptr::null_mut());
        if length == 0 {
            return None;
        }
        let mut buffer = vec![0u16; length as usize];
        if GetCurrentPackageFamilyName(&mut length, buffer.as_mut_ptr()) != 0 {
            return None;
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }
}

/// Installed as MSIX, updated by the Microsoft Store.
pub fn is_packaged() -> bool {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> u32;
        }
        const APPMODEL_ERROR_NO_PACKAGE: u32 = 15700;
        let mut length = 0;
        unsafe {
            GetCurrentPackageFullName(&mut length, std::ptr::null_mut())
                != APPMODEL_ERROR_NO_PACKAGE
        }
    }
    #[cfg(not(windows))]
    false
}

/// Keeps the Start Menu shortcut and its "run as administrator" flag current.
pub fn update_start_menu_shortcut(run_as_admin: bool) {
    if isolated() || is_packaged() {
        return;
    }
    #[cfg(all(windows, not(debug_assertions)))]
    if let Err(error) = write_start_menu_shortcut(run_as_admin) {
        log::warn!("failed to update the Start Menu shortcut: {error}");
    }
    let _ = run_as_admin;
}

#[cfg(all(windows, not(debug_assertions)))]
fn write_start_menu_shortcut(run_as_admin: bool) -> Result<(), Box<dyn std::error::Error>> {
    use windows::{
        core::{Interface as _, PCWSTR, PROPVARIANT},
        Win32::{
            Storage::EnhancedStorage::PKEY_AppUserModel_ID,
            System::Com::{
                CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
                COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{IShellLinkW, PropertiesSystem::IPropertyStore, ShellLink},
        },
    };
    let executable = std::env::current_exe()?;
    let shortcut = PathBuf::from(std::env::var("APPDATA")?)
        .join(r"Microsoft\Windows\Start Menu\Programs\Shotcove.lnk");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let path = wide(&executable.to_string_lossy());
        link.SetPath(PCWSTR(path.as_ptr()))?;
        if let Some(parent) = executable.parent() {
            let parent = wide(&parent.to_string_lossy());
            link.SetWorkingDirectory(PCWSTR(parent.as_ptr()))?;
        }
        let properties: IPropertyStore = link.cast()?;
        properties.SetValue(
            &PKEY_AppUserModel_ID,
            &PROPVARIANT::from("dev.xacnio.shotcove"),
        )?;
        properties.Commit()?;
        let file: IPersistFile = link.cast()?;
        let target = wide(&shortcut.to_string_lossy());
        file.Save(PCWSTR(target.as_ptr()), true)?;
    }
    // SLDF_RUNAS_USER in the LinkFlags field at offset 0x14.
    let mut data = std::fs::read(&shortcut)?;
    if data.len() >= 0x18 {
        let flags = u32::from_le_bytes([data[0x14], data[0x15], data[0x16], data[0x17]]);
        let wanted = if run_as_admin {
            flags | 0x2000
        } else {
            flags & !0x2000
        };
        if wanted != flags {
            data[0x14..0x18].copy_from_slice(&wanted.to_le_bytes());
            std::fs::write(&shortcut, &data)?;
        }
    }
    Ok(())
}

/// Sets the app id used by the taskbar and notifications.
pub fn register_application_id() {
    if isolated() {
        return;
    }
    #[cfg(windows)]
    {
        use windows::{
            core::{w, PCWSTR},
            Win32::{
                System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ},
                UI::Shell::SetCurrentProcessExplicitAppUserModelID,
            },
        };
        let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(w!("dev.xacnio.shotcove")) };
        let Ok(directory) = engine::directory() else {
            return;
        };
        std::thread::spawn(move || {
            let icon = directory.join("notification-icon.ico");
            let _ = std::fs::create_dir_all(&directory);
            let _ = std::fs::write(&icon, include_bytes!("../../assets/app/icon.ico"));
            let key = w!(r"Software\Classes\AppUserModelId\dev.xacnio.shotcove");
            for (name, value) in [
                ("DisplayName", AUTOSTART_NAME.to_owned()),
                ("IconUri", icon.to_string_lossy().into_owned()),
            ] {
                let (name, value) = (wide(name), wide(&value));
                let _ = unsafe {
                    RegSetKeyValueW(
                        HKEY_CURRENT_USER,
                        key,
                        PCWSTR(name.as_ptr()),
                        REG_SZ.0,
                        Some(value.as_ptr().cast()),
                        (value.len() * 2) as u32,
                    )
                };
            }
        });
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn a_cargo_build_is_not_an_installation() {
        use std::path::Path;
        assert!(super::in_build_output(Path::new(
            "D:/x/gpui/target/release/app.exe"
        )));
        assert!(!super::in_build_output(Path::new(
            "C:/Program Files/Shotcove/app.exe"
        )));
    }

    use super::*;

    #[test]
    fn a_second_launch_signals_the_first_one_with_its_file() {
        let name = format!("Local\\ShotcoveTest{}", std::process::id());
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let Instance::First(Some(launches)) = claim(&name, port, None) else {
            panic!("the first claim wins");
        };
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(matches!(claim(&name, port, None), Instance::Second));
        assert!(matches!(
            claim(&name, port, Some(file.path())),
            Instance::Second
        ));
        assert_eq!(launches.recv_blocking().unwrap(), None);
        assert_eq!(
            launches.recv_blocking().unwrap().as_deref(),
            Some(file.path())
        );
    }

    #[test]
    fn a_replacing_launch_waits_for_the_first_one_to_leave() {
        use windows::{
            core::PCWSTR,
            Win32::{Foundation::CloseHandle, System::Threading::CreateMutexW},
        };
        let name = format!("Local\\ShotcoveReplaceTest{}", std::process::id());
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let held = wide(&name);
        let held = unsafe { CreateMutexW(None, false, PCWSTR(held.as_ptr())) }.unwrap();
        let brief = Duration::from_millis(300);
        assert!(matches!(
            claim_within(brief, &name, port, None),
            Instance::Second
        ));
        let replacement =
            std::thread::spawn(move || claim_within(Duration::from_secs(10), &name, port, None));
        std::thread::sleep(brief);
        assert!(!replacement.is_finished());
        unsafe { CloseHandle(held) }.unwrap();
        assert!(matches!(
            replacement.join().unwrap(),
            Instance::First(Some(_))
        ));
    }

    #[test]
    fn nothing_is_written_to_the_session_during_tests() {
        assert!(set_autostart(true).is_ok());
        assert!(matches!(single_instance(None), Instance::First(None)));
    }
}
