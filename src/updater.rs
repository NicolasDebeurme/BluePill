use std::ffi::c_void;
use std::thread;

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    WINHTTP_FLAG_SECURE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    SW_SHOWNORMAL,
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_PAGE_URL: &str = "https://github.com/NicolasDebeurme/BluePill/releases/latest";

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Checks GitHub Releases API in a background thread (zero UI freeze, zero external crates).
pub fn check_for_updates_async() {
    thread::spawn(|| {
        match fetch_latest_release_tag() {
            Ok(latest_tag) => {
                let clean_latest = latest_tag.trim_start_matches(['v', 'V']);
                if is_newer_version(clean_latest, CURRENT_VERSION) {
                    let msg = format!(
                        "Une nouvelle version de BluePill ({}) est disponible !\n\n\
                         Version installée : v{}\n\
                         Dernière version : {}\n\n\
                         Voulez-vous ouvrir la page de téléchargement GitHub ?",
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
                    if res == IDYES {
                        open_url(RELEASES_PAGE_URL);
                    }
                } else {
                    let msg = format!(
                        "BluePill est déjà à jour ! (v{})\n\nDernière release GitHub : {}",
                        CURRENT_VERSION, latest_tag
                    );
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
            }
            Err(err) => {
                let msg = format!(
                    "Impossible de vérifier les mises à jour sur GitHub.\n\nDétail : {}",
                    err
                );
                let title = "BluePill — Vérification des mises à jour";
                unsafe {
                    let _ = MessageBoxW(
                        HWND::default(),
                        PCWSTR(to_wide(&msg).as_ptr()),
                        PCWSTR(to_wide(title).as_ptr()),
                        MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
                    );
                }
            }
        }
    });
}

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

fn parse_semver(v: &str) -> (u32, u32, u32) {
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

fn is_newer_version(latest: &str, current: &str) -> bool {
    parse_semver(latest) > parse_semver(current)
}

fn fetch_latest_release_tag() -> Result<String, String> {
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

        let host = to_wide("api.github.com");
        let h_connect = WinHttpConnect(h_session, PCWSTR(host.as_ptr()), 443, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return Err("WinHttpConnect failed".to_string());
        }

        let verb = to_wide("GET");
        let path = to_wide("/repos/NicolasDebeurme/BluePill/releases/latest");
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

        let headers = to_wide("Accept: application/vnd.github+json\r\n");
        let send_ok = WinHttpSendRequest(
            h_request,
            Some(&headers[..headers.len() - 1]),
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
                let to_read = (avail as usize).min(8192);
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
                if body.len() > 65536 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);

        let text = String::from_utf8_lossy(&body);
        extract_json_string_field(&text, "tag_name")
            .ok_or_else(|| "Aucune release trouvée sur GitHub pour le moment.".to_string())
    }
}

fn extract_json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let idx = json.find(&needle)?;
    let after_key = &json[idx + needle.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    let rest = after_colon.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}
