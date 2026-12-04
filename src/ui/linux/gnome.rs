//! GNOME Shell native integration & one-click zero-bloat installer.
//!
//! Embeds the GNOME 45+ ESM extension (`metadata.json`, `extension.js`, `stylesheet.css`)
//! and udev rules directly inside the binary so end users only ever download one file.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const EXTENSION_UUID: &str = "bluepill@bluepill.app";

const METADATA_JSON: &str = include_str!(
    "../../../packaging/linux/gnome-extension/bluepill@bluepill.app/metadata.json"
);
const EXTENSION_JS: &str = include_str!(
    "../../../packaging/linux/gnome-extension/bluepill@bluepill.app/extension.js"
);
const STYLESHEET_CSS: &str = include_str!(
    "../../../packaging/linux/gnome-extension/bluepill@bluepill.app/stylesheet.css"
);
const UDEV_RULES: &str = include_str!("../../../packaging/linux/99-bluepill.rules");

pub struct GnomeInstallOutcome {
    pub binary_path: PathBuf,
    pub extension_dir: PathBuf,
    pub enabled_immediately: bool,
    pub needs_relogin: bool,
    pub udev_installed: bool,
}

pub fn is_gnome_desktop() -> bool {
    for var in ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "DESKTOP_SESSION"] {
        if let Ok(val) = env::var(var) {
            if val.to_ascii_lowercase().contains("gnome") {
                return true;
            }
        }
    }
    false
}

fn home_dir() -> Option<PathBuf> {
    env::var("HOME")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn extension_dir() -> Result<PathBuf, String> {
    if let Ok(xdg_data) = env::var("XDG_DATA_HOME") {
        if !xdg_data.trim().is_empty() {
            return Ok(PathBuf::from(xdg_data)
                .join("gnome-shell")
                .join("extensions")
                .join(EXTENSION_UUID));
        }
    }
    let home = home_dir().ok_or("HOME environment variable is not set")?;
    Ok(home
        .join(".local")
        .join("share")
        .join("gnome-shell")
        .join("extensions")
        .join(EXTENSION_UUID))
}

fn config_dir() -> Result<PathBuf, String> {
    if let Ok(xdg_cfg) = env::var("XDG_CONFIG_HOME") {
        if !xdg_cfg.trim().is_empty() {
            return Ok(PathBuf::from(xdg_cfg).join("bluepill"));
        }
    }
    let home = home_dir().ok_or("HOME environment variable is not set")?;
    Ok(home.join(".config").join("bluepill"))
}

pub fn is_extension_installed() -> bool {
    extension_dir()
        .map(|d| d.join("extension.js").exists() && d.join("metadata.json").exists())
        .unwrap_or(false)
}

pub fn is_extension_enabled() -> bool {
    let Ok(out) = Command::new("gnome-extensions")
        .args(["info", EXTENSION_UUID])
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .any(|l| l.trim_start().starts_with("Enabled:") && l.contains("Yes"))
        || text.lines().any(|l| l.trim_start().starts_with("State:") && l.contains("ACTIVE"))
}

fn install_local_binary() -> Result<PathBuf, String> {
    let home = home_dir().ok_or("HOME environment variable is not set")?;
    let bin_dir = home.join(".local").join("bin");
    fs::create_dir_all(&bin_dir).map_err(|e| format!("create ~/.local/bin: {}", e))?;
    let dest = bin_dir.join("bluepill");

    let current_exe = env::current_exe().map_err(|e| format!("current_exe: {}", e))?;
    let same_file = fs::canonicalize(&current_exe).ok() == fs::canonicalize(&dest).ok();
    if !same_file {
        fs::copy(&current_exe, &dest).map_err(|e| format!("copy binary to ~/.local/bin: {}", e))?;
        let mut perms = fs::metadata(&dest)
            .map_err(|e| format!("stat binary: {}", e))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&dest, perms).map_err(|e| format!("chmod +x: {}", e))?;
    }

    let cfg = config_dir()?;
    fs::create_dir_all(&cfg).map_err(|e| format!("create config dir: {}", e))?;
    let _ = fs::write(cfg.join("bin_path"), dest.to_string_lossy().as_bytes());

    Ok(dest)
}

fn write_if_changed(path: &Path, content: &str) -> Result<bool, String> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == content {
            return Ok(false);
        }
    }
    fs::write(path, content).map_err(|e| format!("write {}: {}", path.display(), e))?;
    Ok(true)
}

/// Ensures `EXTENSION_UUID` is present in `org.gnome.shell enabled-extensions` so it
/// activates automatically after the next GNOME login if it wasn't loaded yet.
fn ensure_gsettings_enabled() {
    let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.shell", "enabled-extensions"])
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if raw.contains(EXTENSION_UUID) {
        return;
    }

    let updated = if raw == "@as []" || raw == "[]" || raw.is_empty() {
        format!("['{}']", EXTENSION_UUID)
    } else if let Some(prefix) = raw.strip_suffix(']') {
        let sep = if prefix.trim_end().ends_with('[') { "" } else { ", " };
        format!("{}{}'{}']", prefix, sep, EXTENSION_UUID)
    } else {
        return;
    };

    let _ = Command::new("gsettings")
        .args(["set", "org.gnome.shell", "enabled-extensions", &updated])
        .status();
}

fn try_install_udev_rules() -> bool {
    let target = Path::new("/etc/udev/rules.d/99-bluepill.rules");
    if target.exists() {
        if let Ok(existing) = fs::read_to_string(target) {
            if existing == UDEV_RULES {
                return true;
            }
        }
    }

    let Ok(cfg) = config_dir() else {
        return false;
    };
    let _ = fs::create_dir_all(&cfg);
    let tmp_rules = cfg.join("99-bluepill.rules");
    if fs::write(&tmp_rules, UDEV_RULES).is_err() {
        return false;
    }

    let script = format!(
        "cp '{}' /etc/udev/rules.d/99-bluepill.rules && udevadm control --reload-rules && udevadm trigger",
        tmp_rules.to_string_lossy().replace('\'', "'\\''")
    );
    let ok = Command::new("pkexec")
        .args(["sh", "-c", &script])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let _ = fs::remove_file(&tmp_rules);
    ok
}

pub fn notify_desktop(summary: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "BluePill", summary, body])
        .status();
}

pub fn install_gnome_extension(install_udev: bool) -> Result<GnomeInstallOutcome, String> {
    let binary_path = install_local_binary()?;
    let ext_dir = extension_dir()?;
    let was_present = ext_dir.join("metadata.json").exists();
    fs::create_dir_all(&ext_dir).map_err(|e| format!("create extension dir: {}", e))?;

    let mut changed = false;
    changed |= write_if_changed(&ext_dir.join("metadata.json"), METADATA_JSON)?;
    changed |= write_if_changed(&ext_dir.join("extension.js"), EXTENSION_JS)?;
    changed |= write_if_changed(&ext_dir.join("stylesheet.css"), STYLESHEET_CSS)?;

    ensure_gsettings_enabled();
    let enabled_immediately = Command::new("gnome-extensions")
        .args(["enable", EXTENSION_UUID])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let is_wayland = env::var_os("WAYLAND_DISPLAY").is_some();
    // On GNOME Wayland, newly created extension folders are only scanned at session login.
    let needs_relogin = is_wayland && (!enabled_immediately || !was_present || changed);

    let udev_installed = if install_udev {
        try_install_udev_rules()
    } else {
        Path::new("/etc/udev/rules.d/99-bluepill.rules").exists()
    };

    Ok(GnomeInstallOutcome {
        binary_path,
        extension_dir: ext_dir,
        enabled_immediately,
        needs_relogin,
        udev_installed,
    })
}

pub fn uninstall_gnome_extension() -> Result<(), String> {
    let _ = Command::new("gnome-extensions")
        .args(["disable", EXTENSION_UUID])
        .status();
    let ext_dir = extension_dir()?;
    if ext_dir.exists() {
        fs::remove_dir_all(&ext_dir).map_err(|e| format!("remove {}: {}", ext_dir.display(), e))?;
    }
    Ok(())
}

/// Auto-installs or updates the native GNOME extension when BluePill is launched on a GNOME
/// Wayland session without `zwlr_layer_shell_v1`.
pub fn auto_setup_on_gnome_launch() {
    let already_installed = is_extension_installed();
    let already_enabled = is_extension_enabled();

    match install_gnome_extension(false) {
        Ok(outcome) => {
            if !already_installed {
                println!(
                    "BluePill: extension GNOME installée dans {}",
                    outcome.extension_dir.display()
                );
                println!(
                    "BluePill: binaire installé dans {}",
                    outcome.binary_path.display()
                );
                if outcome.needs_relogin {
                    println!(
                        "BluePill: déconnecte-toi et reconnecte-toi une fois à ta session GNOME pour activer l'indicateur natif."
                    );
                    notify_desktop(
                        "BluePill — Extension GNOME installée",
                        "Déconnecte-toi et reconnecte-toi une fois pour activer l'indicateur et la pilule native GNOME.",
                    );
                }
            } else if already_enabled {
                println!("BluePill: extension GNOME déjà active ({}).", EXTENSION_UUID);
            }
        }
        Err(err) => {
            eprintln!("BluePill: auto-installation GNOME impossible ({})", err);
        }
    }
}
