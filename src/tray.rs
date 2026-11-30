use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    WM_USER,
};

use crate::bt::{DeviceKind, WirelessDevice};
use crate::config::{is_autostart_enabled, AppConfig, DisplayMode, OverlayPosition};

pub const WM_TRAYICON: u32 = WM_USER + 1;

// Menu Command IDs
pub const IDM_TOGGLE_VISIBLE: usize = 1001;
pub const IDM_UNLOCK_DRAG: usize = 1002;
pub const IDM_SHOW_PERCENT: usize = 1003;
pub const IDM_SHOW_DISCONNECTED: usize = 1004;
pub const IDM_AUTOSTART: usize = 1005;
pub const IDM_REFRESH: usize = 1006;
pub const IDM_EXIT: usize = 1007;

pub const IDM_POS_TOPRIGHT: usize = 1101;
pub const IDM_POS_TOPLEFT: usize = 1102;
pub const IDM_POS_BOTTOMRIGHT: usize = 1103;
pub const IDM_POS_BOTTOMLEFT: usize = 1104;

pub const IDM_MODE_ALWAYS: usize = 1201;
pub const IDM_MODE_FULLSCREEN: usize = 1202;
pub const IDM_MODE_LOWBAT: usize = 1203;

// Device toggle command IDs: 2000..2100
pub const IDM_DEVICE_BASE: usize = 2000;

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Generates a 16x16 BluePill HICON in memory (no external .ico file needed)
unsafe fn create_bluepill_icon() -> HICON {
    let mut pixels = [0u32; 16 * 16];
    for y in 0..16 {
        for x in 0..16 {
            // Pill capsule from y=3..12, x=1..14
            if (3..=12).contains(&y) && (1..=14).contains(&x) {
                let is_corner = (y == 3 || y == 12) && (x == 1 || x == 2 || x == 13 || x == 14)
                    || (y == 4 || y == 11) && (x == 1 || x == 14);
                if !is_corner {
                    // Left half sky-blue, right half emerald-green pill
                    let color = if x < 8 {
                        0xFF38BDF8u32 // Sky Blue
                    } else {
                        0xFF34D399u32 // Emerald Green
                    };
                    pixels[y * 16 + x] = color;
                }
            }
        }
    }

    let hbm_color = CreateBitmap(16, 16, 1, 32, Some(pixels.as_ptr() as *const _));
    let mask_bits = [0u8; 32];
    let hbm_mask = CreateBitmap(16, 16, 1, 1, Some(mask_bits.as_ptr() as *const _));

    let icon_info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };

    let hicon = CreateIconIndirect(&icon_info).unwrap_or_default();
    let _ = DeleteObject(hbm_color);
    let _ = DeleteObject(hbm_mask);
    hicon
}

pub fn init_tray_icon(hwnd: HWND, devices: &[WirelessDevice]) {
    unsafe {
        let hicon = create_bluepill_icon();
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: hicon,
            ..Default::default()
        };
        fill_tooltip(&mut nid.szTip, devices);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        if !hicon.is_invalid() {
            let _ = DestroyIcon(hicon);
        }
    }
}

pub fn update_tray_tooltip(hwnd: HWND, devices: &[WirelessDevice]) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_TIP,
            ..Default::default()
        };
        fill_tooltip(&mut nid.szTip, devices);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn fill_tooltip(sz_tip: &mut [u16; 128], devices: &[WirelessDevice]) {
    let summary = if devices.is_empty() {
        "BluePill — Aucun appareil détecté".to_string()
    } else {
        let parts: Vec<String> = devices
            .iter()
            .take(3)
            .map(|d| {
                let st = if d.is_connected { "" } else { " (off)" };
                format!("{}: {}%{}", d.name, d.battery_percent, st)
            })
            .collect();
        format!("BluePill\n{}", parts.join("\n"))
    };

    let wide: Vec<u16> = summary.encode_utf16().collect();
    let max_len = (sz_tip.len() - 1).min(wide.len());
    sz_tip[..max_len].copy_from_slice(&wide[..max_len]);
    sz_tip[max_len] = 0;
}

fn kind_emoji(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Headset => "🎧",
        DeviceKind::Mouse => "🖱️",
        DeviceKind::Keyboard => "⌨️",
        DeviceKind::Gamepad => "🎮",
        DeviceKind::Phone => "📱",
        DeviceKind::Generic => "🔵",
    }
}

pub fn show_tray_context_menu(
    hwnd: HWND,
    config: &AppConfig,
    all_devices: &[WirelessDevice],
) -> usize {
    unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return 0;
        };

        // 1. Header / Visibility & Drag lock
        let vis_flags = if config.visible {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            vis_flags,
            IDM_TOGGLE_VISIBLE,
            PCWSTR(to_wide("Afficher l'overlay BluePill").as_ptr()),
        );

        let drag_flags = if config.unlock_drag {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            drag_flags,
            IDM_UNLOCK_DRAG,
            PCWSTR(to_wide("Déverrouiller position (Glisser à la souris)").as_ptr()),
        );

        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        // 2. Direct Per-Device Toggle Section (Activate/Deactivate any device including phones!)
        let header_lbl = to_wide("── Périphériques (Cliquer pour afficher/masquer) ──");
        let _ = AppendMenuW(
            hmenu,
            MF_STRING | MF_GRAYED,
            0,
            PCWSTR(header_lbl.as_ptr()),
        );

        if all_devices.is_empty() {
            let empty_lbl = to_wide("Aucun périphérique détecté");
            let _ = AppendMenuW(
                hmenu,
                MF_STRING | MF_GRAYED,
                0,
                PCWSTR(empty_lbl.as_ptr()),
            );
        } else {
            for (idx, dev) in all_devices.iter().enumerate().take(32) {
                let enabled = config.is_device_enabled(&dev.id);
                let flag = if enabled {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING | MF_UNCHECKED
                };
                let status_tag = if dev.is_connected {
                    "Connecté"
                } else {
                    "Hors-ligne"
                };
                let item_label = format!(
                    "{} {} — {}% ({})",
                    kind_emoji(dev.kind),
                    dev.name,
                    dev.battery_percent,
                    status_tag
                );
                let wide = to_wide(&item_label);
                let _ = AppendMenuW(
                    hmenu,
                    flag,
                    IDM_DEVICE_BASE + idx,
                    PCWSTR(wide.as_ptr()),
                );
            }
        }

        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        // 3. Position Submenu
        if let Ok(pos_menu) = CreatePopupMenu() {
            let positions = [
                (OverlayPosition::TopRight, IDM_POS_TOPRIGHT, "Haut - Droite"),
                (OverlayPosition::TopLeft, IDM_POS_TOPLEFT, "Haut - Gauche"),
                (
                    OverlayPosition::BottomRight,
                    IDM_POS_BOTTOMRIGHT,
                    "Bas - Droite",
                ),
                (
                    OverlayPosition::BottomLeft,
                    IDM_POS_BOTTOMLEFT,
                    "Bas - Gauche",
                ),
            ];
            for (pos, id, label) in positions {
                let f = if config.position == pos {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING | MF_UNCHECKED
                };
                let _ = AppendMenuW(pos_menu, f, id, PCWSTR(to_wide(label).as_ptr()));
            }
            let _ = AppendMenuW(
                hmenu,
                MF_POPUP,
                pos_menu.0 as usize,
                PCWSTR(to_wide("Position à l'écran").as_ptr()),
            );
        }

        // 4. Display Mode Submenu
        if let Ok(mode_menu) = CreatePopupMenu() {
            let modes = [
                (DisplayMode::Always, IDM_MODE_ALWAYS, "Toujours visible"),
                (
                    DisplayMode::HideFullscreen,
                    IDM_MODE_FULLSCREEN,
                    "Masquer en jeu / plein écran",
                ),
                (
                    DisplayMode::LowBatteryOnly,
                    IDM_MODE_LOWBAT,
                    "Uniquement si batterie faible (< 25%)",
                ),
            ];
            for (m, id, label) in modes {
                let f = if config.display_mode == m {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING | MF_UNCHECKED
                };
                let _ = AppendMenuW(mode_menu, f, id, PCWSTR(to_wide(label).as_ptr()));
            }
            let _ = AppendMenuW(
                hmenu,
                MF_POPUP,
                mode_menu.0 as usize,
                PCWSTR(to_wide("Mode d'affichage").as_ptr()),
            );
        }

        // 5. Options: Show %, Show disconnected, Autostart
        let pct_flags = if config.show_percentage {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            pct_flags,
            IDM_SHOW_PERCENT,
            PCWSTR(to_wide("Afficher le pourcentage (%)").as_ptr()),
        );

        let disc_flags = if config.show_disconnected {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            disc_flags,
            IDM_SHOW_DISCONNECTED,
            PCWSTR(to_wide("Afficher aussi les appareils hors-ligne").as_ptr()),
        );

        let auto_flags = if is_autostart_enabled() {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            auto_flags,
            IDM_AUTOSTART,
            PCWSTR(to_wide("Lancer au démarrage de Windows").as_ptr()),
        );

        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            IDM_REFRESH,
            PCWSTR(to_wide("Rafraîchir les batteries maintenant").as_ptr()),
        );
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            IDM_EXIT,
            PCWSTR(to_wide("Quitter BluePill").as_ptr()),
        );

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);

        let cmd = TrackPopupMenu(
            hmenu,
            TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );

        let _ = DestroyMenu(hmenu);
        cmd.0 as usize
    }
}
