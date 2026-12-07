#[cfg(windows)]
use std::ffi::c_void;
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
#[cfg(target_os = "linux")]
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
#[cfg(windows)]
use std::thread;

#[cfg(windows)]
use windows::core::PCWSTR;
#[cfg(windows)]
use windows::Win32::Foundation::HWND;
#[cfg(windows)]
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_FLAG_SECURE,
};
#[cfg(windows)]
use windows::Win32::UI::Shell::ShellExecuteW;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    SW_SHOWNORMAL,
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(target_os = "linux")]
const LATEST_API_URL: &str = "https://api.github.com/repos/NicolasDebeurme/BluePill/releases/latest";
#[cfg(windows)]
const RELEASES_PAGE_URL: &str = "https://github.com/NicolasDebeurme/BluePill/releases/latest";
#[cfg(target_os = "linux")]
const LINUX_BINARY_URL: &str =
    "https://github.com/NicolasDebeurme/BluePill/releases/latest/download/bluepill-linux-x64";

/// Removes a leftover `.old` binary created by a previous Windows self-update.
pub fn cleanup_old_update_artifact() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let old = old_exe_path(&exe);
        let _ = fs::remove_file(old);
    }
}

#[cfg(windows)]
fn old_exe_path(exe: &PathBuf) -> PathBuf {
    let mut s = exe.as_os_str().to_os_string();
    s.push(".old");
    PathBuf::from(s)
}

#[cfg(windows)]
fn new_exe_path(exe: &PathBuf) -> PathBuf {
    let mut s = exe.as_os_str().to_os_string();
    s.push(".new");
    PathBuf::from(s)
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Checks GitHub Releases API in a background thread and performs self-update if confirmed.
#[cfg(windows)]
pub fn check_for_updates_async() {
    thread::spawn(|| {
        if let Err(err) = run_windows_update(true, true) {
            let msg = format!(
                "Impossible de terminer la mise à jour automatique.\n\nDétail : {}\n\n\
                 Voulez-vous ouvrir la page de téléchargement GitHub ?",
                err
            );
            let title = "BluePill — Mise à jour";
            let res = unsafe {
                MessageBoxW(
                    HWND::default(),
                    PCWSTR(to_wide(&msg).as_ptr()),
                    PCWSTR(to_wide(title).as_ptr()),
                    MB_YESNO | MB_ICONERROR | MB_SETFOREGROUND,
                )
            };
            if res == IDYES {
                open_url(RELEASES_PAGE_URL);
            }
        }
    });
}

#[cfg(windows)]
pub fn run_windows_update(relaunch: bool, interactive_confirm: bool) -> Result<String, String> {
    let latest_tag = fetch_latest_release_tag()?;
    let clean_latest = latest_tag.trim_start_matches(['v', 'V']);
    if !is_newer_version(clean_latest, CURRENT_VERSION) {
        let msg = format!(
            "BluePill est déjà à jour ! (v{})\n\nDernière release GitHub : {}",
            CURRENT_VERSION, latest_tag
        );
        if interactive_confirm {
            let title = "BluePill — À jour";
            unsafe {
                let _ = MessageBoxW(
                    HWND::default(),
                    PCWSTR(to_wide(&msg).as_ptr()),
                    PCWSTR(to_wide(title).as_ptr()),
                    MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
                );
            }
        }
        return Ok(format!("BluePill est déjà à jour (v{}).", CURRENT_VERSION));
    }

    if interactive_confirm {
        let msg = format!(
            "Une nouvelle version de BluePill ({}) est disponible !\n\n\
             Version installée : v{}\n\
             Dernière version : {}\n\n\
             Voulez-vous télécharger et installer la mise à jour automatiquement ?",
            latest_tag, CURRENT_VERSION, latest_tag
        );
        let title = "BluePill — Mise à jour disponible";
        let res = unsafe {
            MessageBoxW(
                HWND::default(),
                PCWSTR(to_wide(&msg).as_ptr()),
                PCWSTR(to_wide(title).as_ptr()),
                MB_YESNO | MB_ICONINFORMATION | MB_SETFOREGROUND,
            )
        };
        if res != IDYES {
            return Ok("Mise à jour annulée par l'utilisateur.".to_string());
        }
    }

    let exe_bytes = winhttp_get(
        "github.com",
        "/NicolasDebeurme/BluePill/releases/latest/download/bluepill.exe",
        None,
        8 * 1024 * 1024,
    )?;
    if !is_valid_pe_exe(&exe_bytes) {
        return Err("le fichier téléchargé n'est pas un exécutable Windows valide".to_string());
    }

    let current_exe = std::env::current_exe().map_err(|e| format!("current_exe: {}", e))?;
    let tmp_new = new_exe_path(&current_exe);
    let tmp_old = old_exe_path(&current_exe);

    fs::write(&tmp_new, &exe_bytes).map_err(|e| format!("écriture {}: {}", tmp_new.display(), e))?;
    let _ = fs::remove_file(&tmp_old);

    if let Err(e) = fs::rename(&current_exe, &tmp_old) {
        let _ = fs::remove_file(&tmp_new);
        return Err(format!("renommage de l'exécutable : {}", e));
    }
    if let Err(e) = fs::rename(&tmp_new, &current_exe) {
        let _ = fs::rename(&tmp_old, &current_exe);
        let _ = fs::remove_file(&tmp_new);
        return Err(format!("installation du nouvel exécutable : {}", e));
    }

    if relaunch {
        if Command::new(&current_exe).spawn().is_ok() {
            std::process::exit(0);
        }
    }

    Ok(format!(
        "BluePill mis à jour : v{} → {} ({})",
        CURRENT_VERSION,
        latest_tag,
        current_exe.display()
    ))
}

#[cfg(windows)]
fn open_url(url: &str) {
    unsafe {
        let op = to_wide("open");
        let target = to_wide(url);
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(op.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn parse_semver(v: &str) -> (u32, u32, u32) {
    let clean = v.trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.');
    let major = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|s| s.split('-').next()?.parse::<u32>().ok())
        .unwrap_or(0);
    (major, minor, patch)
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    parse_semver(latest) > parse_semver(current)
}

pub fn is_valid_pe_exe(bytes: &[u8]) -> bool {
    if bytes.len() <= 100_000 || !bytes.starts_with(b"MZ") {
        return false;
    }
    let Some(off_bytes) = bytes.get(0x3C..0x40) else {
        return false;
    };
    let pe_off = u32::from_le_bytes([off_bytes[0], off_bytes[1], off_bytes[2], off_bytes[3]]) as usize;
    bytes.get(pe_off..pe_off + 4) == Some(b"PE\0\0")
}

#[cfg(windows)]
fn fetch_latest_release_tag() -> Result<String, String> {
    let body = winhttp_get(
        "api.github.com",
        "/repos/NicolasDebeurme/BluePill/releases/latest",
        Some("Accept: application/vnd.github+json\r\n"),
        65536,
    )?;
    let text = String::from_utf8_lossy(&body);
    extract_json_string_field(&text, "tag_name")
        .ok_or_else(|| "Aucune release trouvée sur GitHub pour le moment.".to_string())
}

#[cfg(windows)]
fn winhttp_get(
    host_str: &str,
    path_str: &str,
    extra_header: Option<&str>,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    unsafe {
        let ua = to_wide(&format!("BluePill/{}", CURRENT_VERSION));
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err("WinHttpOpen failed".to_string());
        }

        let host = to_wide(host_str);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return Err("WinHttpConnect failed".to_string());
        }

        let verb = to_wide("GET");
        let path = to_wide(path_str);
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return Err("WinHttpOpenRequest failed".to_string());
        }

        let headers_w = extra_header.map(to_wide);
        let send_ok = WinHttpSendRequest(
            h_request,
            headers_w.as_deref().map(|w| &w[..w.len() - 1]),
            None,
            0,
            0,
            0,
        )
        .is_ok();

        let mut body = Vec::new();
        if send_ok && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok() {
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = (avail as usize).min(16384);
                let mut chunk = vec![0u8; to_read];
                let mut read: u32 = 0;
                if WinHttpReadData(
                    h_request,
                    chunk.as_mut_ptr() as *mut c_void,
                    to_read as u32,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
                if body.len() >= max_bytes {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        if body.is_empty() {
            return Err("réponse vide ou erreur réseau".to_string());
        }
        Ok(body)
    }
}

#[cfg(target_os = "linux")]
fn http_get_text(url: &str) -> Result<String, String> {
    let ua = format!("BluePill/{}", CURRENT_VERSION);
    if let Ok(out) = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "15",
            "-A",
            &ua,
            "-H",
            "Accept: application/vnd.github+json",
            url,
        ])
        .output()
    {
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
    }

    if let Ok(out) = Command::new("wget")
        .args([
            "-qO-",
            "--timeout=15",
            "--header=Accept: application/vnd.github+json",
            url,
        ])
        .output()
    {
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
    }

    Err("curl / wget indisponible ou erreur réseau".to_string())
}

#[cfg(target_os = "linux")]
fn http_download_file(url: &str, dest: &Path) -> Result<(), String> {
    let ua = format!("BluePill/{}", CURRENT_VERSION);
    let dest_str = dest.to_string_lossy();
    if let Ok(status) = Command::new("curl")
        .args(["-fsSL", "--max-time", "60", "-A", &ua, "-o", &dest_str, url])
        .status()
    {
        if status.success() {
            return Ok(());
        }
    }

    if let Ok(status) = Command::new("wget")
        .args(["-q", "--timeout=60", "-O", &dest_str, url])
        .status()
    {
        if status.success() {
            return Ok(());
        }
    }

    Err("échec du téléchargement via curl / wget".to_string())
}

#[cfg(target_os = "linux")]
fn resolve_linux_update_target() -> Result<PathBuf, String> {
    if crate::ui::linux_gnome::is_extension_installed() {
        if let Ok(home) = std::env::var("HOME") {
            let trimmed = home.trim();
            if !trimmed.is_empty() {
                let bin_dir = PathBuf::from(trimmed).join(".local").join("bin");
                fs::create_dir_all(&bin_dir)
                    .map_err(|e| format!("create ~/.local/bin: {}", e))?;
                return Ok(bin_dir.join("bluepill"));
            }
        }
    }
    std::env::current_exe().map_err(|e| format!("current_exe: {}", e))
}

#[cfg(target_os = "linux")]
pub fn run_linux_update(quiet_notify: bool) -> Result<String, String> {
    let body = http_get_text(LATEST_API_URL)?;
    let latest_tag = extract_json_string_field(&body, "tag_name")
        .ok_or_else(|| "Aucune release trouvée sur GitHub.".to_string())?;
    let clean_latest = latest_tag.trim_start_matches(['v', 'V']);

    if !is_newer_version(clean_latest, CURRENT_VERSION) {
        let msg = format!("BluePill est déjà à jour (v{}).", CURRENT_VERSION);
        if quiet_notify {
            crate::ui::linux_gnome::notify_desktop("BluePill — À jour", &msg);
        }
        return Ok(msg);
    }

    let target = resolve_linux_update_target()?;
    let parent = target.parent().ok_or("dossier cible invalide")?;
    let tmp_path = parent.join(".bluepill.update.tmp");

    let dl_res = http_download_file(LINUX_BINARY_URL, &tmp_path);
    if let Err(err) = dl_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    // Verify ELF header and reasonable binary size before replacing the active binary
    let header_ok = fs::read(&tmp_path)
        .map(|bytes| bytes.len() > 100_000 && bytes.starts_with(b"\x7fELF"))
        .unwrap_or(false);
    if !header_ok {
        let _ = fs::remove_file(&tmp_path);
        return Err("le fichier téléchargé n'est pas un binaire Linux valide".to_string());
    }

    if let Ok(mut perms) = fs::metadata(&tmp_path).map(|m| m.permissions()) {
        perms.set_mode(0o755);
        let _ = fs::set_permissions(&tmp_path, perms);
    }

    fs::rename(&tmp_path, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("remplacement de {} : {}", target.display(), e)
    })?;

    if crate::ui::linux_gnome::is_extension_installed() {
        let _ = Command::new(&target)
            .args(["--install-gnome", "--no-udev"])
            .status();
    }

    let msg = format!(
        "BluePill mis à jour : v{} → {} ({})",
        CURRENT_VERSION,
        latest_tag,
        target.display()
    );
    if quiet_notify {
        crate::ui::linux_gnome::notify_desktop("BluePill mis à jour", &msg);
    }
    Ok(msg)
}

pub fn extract_json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let idx = json.find(&needle)?;
    let after_key = &json[idx + needle.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    let rest = after_colon.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_works() {
        assert!(is_newer_version("v0.5.3", "0.5.2"));
        assert!(is_newer_version("0.6.0", "0.5.9"));
        assert!(!is_newer_version("0.5.2", "0.5.2"));
        assert!(!is_newer_version("0.4.9", "0.5.2"));
    }

    #[test]
    fn extracts_tag_name_from_github_json() {
        let sample = r#"{"url":"https://api.github.com","tag_name": "v0.5.3","draft":false}"#;
        assert_eq!(
            extract_json_string_field(sample, "tag_name").as_deref(),
            Some("v0.5.3")
        );
    }

    #[test]
    fn pe_validation_checks_mz_and_pe_header() {
        let mut fake = vec![0u8; 120_000];
        assert!(!is_valid_pe_exe(&fake));
        fake[0] = b'M';
        fake[1] = b'Z';
        fake[0x3C] = 0x80;
        fake[0x80..0x84].copy_from_slice(b"PE\0\0");
        assert!(is_valid_pe_exe(&fake));
    }
}
