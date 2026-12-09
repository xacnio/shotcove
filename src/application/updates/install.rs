//! Downloads, verifies and installs a release, using the signatures earlier releases already use.
//! Microsoft Store copies are left to the Store.

use crate::application::platform;
use anyhow::{anyhow, bail, Context as _, Result};
use base64::Engine as _;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::Duration,
};

/// Holds the public key updates are signed with.
const CONFIG: &str = include_str!("../../../packaging/bundle.json");

// The bundler overwrites this with the package type it is building.
#[used]
#[no_mangle]
static mut __TAURI_BUNDLE_TYPE: &str = "__TAURI_BUNDLE_TYPE_VAR_UNK";

static EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq)]
enum Installer {
    Nsis,
    Msi,
    App,
    AppImage,
    Deb,
    Rpm,
}

impl Installer {
    /// Suffix of the manifest's platform keys.
    fn key(self) -> &'static str {
        match self {
            Self::Nsis => "nsis",
            Self::Msi => "msi",
            Self::App => "app",
            Self::AppImage => "appimage",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Package {
    installer: Installer,
    url: String,
    signature: String,
}

pub enum After {
    /// The installer replaces the app and starts it again.
    Quit,
    Restart,
}

/// Call before anything can replace the running file.
pub fn remember_executable() {
    if let Ok(path) = std::env::current_exe() {
        let _ = EXECUTABLE.set(path);
    }
}

/// How this copy was installed; `None` for the Store and for loose executables.
fn installer() -> Option<Installer> {
    if platform::is_packaged() {
        return None;
    }
    // Volatile, because the value changes after compilation.
    let marker = unsafe { std::ptr::read_volatile(std::ptr::addr_of!(__TAURI_BUNDLE_TYPE)) };
    match marker.strip_prefix("__TAURI_BUNDLE_TYPE_VAR_") {
        Some("NSS") => Some(Installer::Nsis),
        Some("MSI") => Some(Installer::Msi),
        Some("APP") => Some(Installer::AppImage),
        Some("DEB") => Some(Installer::Deb),
        Some("RPM") => Some(Installer::Rpm),
        _ if cfg!(target_os = "macos") && bundle().is_some() => Some(Installer::App),
        _ => None,
    }
}

fn bundle() -> Option<PathBuf> {
    EXECUTABLE
        .get()?
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .map(Path::to_path_buf)
}

/// The manifest's download for this copy, if it can replace itself.
pub fn package(manifest: &Value) -> Option<Package> {
    select(manifest, installer()?)
}

fn select(manifest: &Value, installer: Installer) -> Option<Package> {
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    let arch = std::env::consts::ARCH;
    // Only the exact package type: an MSI must not be replaced by an NSIS setup.
    let entry = manifest["platforms"].get(format!("{os}-{arch}-{}", installer.key()))?;
    Some(Package {
        installer,
        url: entry["url"].as_str()?.to_owned(),
        signature: entry["signature"].as_str()?.to_owned(),
    })
}

fn decoded(text: &str) -> Result<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim())?;
    Ok(String::from_utf8(bytes)?)
}

fn verify(data: &[u8], signature: &str) -> Result<()> {
    let config: Value = serde_json::from_str(CONFIG)?;
    let key = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .context("no updater public key")?;
    let key = minisign_verify::PublicKey::decode(&decoded(key)?)?;
    let signature = minisign_verify::Signature::decode(&decoded(signature)?)?;
    key.verify(data, &signature, true)
        .map_err(|error| anyhow!("update signature rejected: {error}"))
}

/// Downloads and checks the signature, reporting whole percentages.
pub async fn download(package: &Package, progress: async_channel::Sender<u8>) -> Result<Vec<u8>> {
    let mut response = reqwest::Client::builder()
        .user_agent("shotcove-app")
        .connect_timeout(Duration::from_secs(15))
        .build()?
        .get(&package.url)
        .send()
        .await?
        .error_for_status()?;
    let total = response.content_length().unwrap_or(0);
    let mut data = Vec::with_capacity(total as usize);
    let mut reported = 0;
    // A stalled connection fails instead of hanging.
    while let Some(chunk) =
        tokio::time::timeout(Duration::from_secs(60), response.chunk()).await??
    {
        data.extend_from_slice(&chunk);
        if total > 0 {
            let percent = (data.len() as u64 * 100 / total).min(100) as u8;
            if percent != reported {
                reported = percent;
                let _ = progress.try_send(percent);
            }
        }
    }
    verify(&data, &package.signature)?;
    Ok(data)
}

fn staged(extension: &str, data: &[u8]) -> Result<PathBuf> {
    let directory = tempfile::Builder::new()
        .prefix("shotcove-update-")
        .tempdir()?
        .keep();
    let path = directory.join(format!("shotcove-update.{extension}"));
    std::fs::write(&path, data)?;
    Ok(path)
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        bail!("installer failed: {status}");
    }
    Ok(())
}

/// Blocking.
pub fn install(package: &Package, data: &[u8]) -> Result<After> {
    match package.installer {
        Installer::Nsis => {
            Command::new(staged("exe", data)?)
                .args(["/P", "/UPDATE", "/R"])
                .spawn()?;
            Ok(After::Quit)
        }
        Installer::Msi => {
            Command::new("msiexec.exe")
                .arg("/i")
                .arg(staged("msi", data)?)
                .args(["/passive", "/promptrestart", "AUTOLAUNCHAPP=True"])
                .spawn()?;
            Ok(After::Quit)
        }
        Installer::Deb => {
            run(Command::new("pkexec")
                .args(["dpkg", "-i"])
                .arg(staged("deb", data)?))?;
            Ok(After::Restart)
        }
        Installer::Rpm => {
            run(Command::new("pkexec")
                .args(["rpm", "-U"])
                .arg(staged("rpm", data)?))?;
            Ok(After::Restart)
        }
        Installer::AppImage => {
            install_appimage(data)?;
            Ok(After::Restart)
        }
        Installer::App => {
            install_app(data)?;
            Ok(After::Restart)
        }
    }
}

#[cfg(unix)]
fn install_appimage(data: &[u8]) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let target = PathBuf::from(std::env::var_os("APPIMAGE").context("APPIMAGE is not set")?);
    let mut next = target.clone().into_os_string();
    next.push(".new");
    let next = PathBuf::from(next);
    std::fs::write(&next, data)?;
    std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(next, target)?;
    Ok(())
}

#[cfg(not(unix))]
fn install_appimage(_: &[u8]) -> Result<()> {
    bail!("AppImage updates need Linux")
}

/// Swaps the macOS app bundle for the one in the archive.
fn install_app(data: &[u8]) -> Result<()> {
    let target = bundle().context("not running from an app bundle")?;
    let archive = staged("app.tar.gz", data)?;
    let directory = archive.parent().context("no staging folder")?;
    run(Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(directory))?;
    let next = std::fs::read_dir(directory)?
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .context("no app bundle in the update")?;
    let backup = directory.join("previous");
    match std::fs::rename(&target, &backup) {
        Ok(()) => {
            if let Err(error) = run(Command::new("mv").arg(&next).arg(&target)) {
                std::fs::rename(&backup, &target)?;
                return Err(error);
            }
        }
        // Applications may need an administrator.
        Err(_) => {
            let quote =
                |path: &Path| format!("'{}'", path.display().to_string().replace('\'', "'\\''"));
            let shell = format!("rm -rf {0} && mv -f {1} {0}", quote(&target), quote(&next));
            let script = format!(
                "do shell script \"{}\" with administrator privileges",
                shell.replace('\\', "\\\\").replace('"', "\\\"")
            );
            run(Command::new("osascript").arg("-e").arg(script))?;
        }
    }
    let _ = Command::new("touch").arg(&target).status();
    Ok(())
}

pub fn relaunch() -> Result<()> {
    let mut command = match bundle() {
        Some(app) if cfg!(target_os = "macos") => {
            let mut command = Command::new("open");
            command.arg("-n").arg(app);
            command
        }
        _ => Command::new(
            std::env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .or_else(|| EXECUTABLE.get().cloned())
                .context("unknown executable")?,
        ),
    };
    command.env(crate::application::platform::RELAUNCH, "1");
    command.spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_wrong_signature() {
        let config: Value = serde_json::from_str(CONFIG).unwrap();
        assert!(config["plugins"]["updater"]["pubkey"].is_string());
        assert!(verify(b"data", "bm90IGEgc2lnbmF0dXJl").is_err());
    }

    #[test]
    fn picks_only_its_own_package_type() {
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else {
            std::env::consts::OS
        };
        let key = format!("{os}-{}-nsis", std::env::consts::ARCH);
        let manifest = serde_json::json!({
            "platforms": { key: { "url": "https://example.invalid/setup", "signature": "s" } }
        });
        assert!(select(&manifest, Installer::Nsis).is_some());
        assert!(select(&manifest, Installer::Msi).is_none());
        // A test binary was not installed from a package.
        assert!(package(&manifest).is_none());
    }

    /// Needs the network: checks the published installer against the embedded key.
    #[test]
    #[ignore]
    fn accepts_the_published_release() {
        crate::engine::runtime().block_on(async {
            let manifest: Value = reqwest::get(super::super::MANIFEST)
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            let entry = &manifest["platforms"]["windows-x86_64-nsis"];
            let package = Package {
                installer: Installer::Nsis,
                url: entry["url"].as_str().unwrap().to_owned(),
                signature: entry["signature"].as_str().unwrap().to_owned(),
            };
            let (progress, percents) = async_channel::unbounded();
            let data = download(&package, progress).await.unwrap();
            assert!(data.starts_with(b"MZ"));
            let mut last = 0;
            while let Ok(percent) = percents.try_recv() {
                last = percent;
            }
            assert_eq!(last, 100);
        });
    }
}
