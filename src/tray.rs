use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, DeleteObject, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MONITORINFOF_PRIMARY, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, WM_USER,
};

use crate::bt::{DeviceKind, WirelessDevice};
use crate::config::{is_autostart_enabled, AppConfig, DisplayMode, OverlayPosition};

pub const WM_TRAYICON: u32 = WM_USER + 1;

// Menu Command IDs
pub const IDM_TOGGLE_VISIBLE: usize = 1001;
pub const IDM_LOCK_CLICKTHROUGH: usize = 1002;
pub const IDM_SHOW_PERCENT: usize = 1003;
pub const IDM_SHOW_DISCONNECTED: usize = 1004;
pub const IDM_AUTOSTART: usize = 1005;
pub const IDM_REFRESH: usize = 1006;
pub const IDM_EXIT: usize = 1007;
pub const IDM_CLOSE_MENU: usize = 1008;
pub const IDM_CHECK_UPDATES: usize = 1009;
pub const IDM_OPACITY_SLIDER: usize = 1010;

pub const IDM_POS_TOPRIGHT: usize = 1101;
pub const IDM_POS_TOPLEFT: usize = 1102;
pub const IDM_POS_BOTTOMRIGHT: usize = 1103;
pub const IDM_POS_BOTTOMLEFT: usize = 1104;

pub const IDM_MODE_ALWAYS: usize = 1201;
pub const IDM_MODE_FULLSCREEN: usize = 1202;
pub const IDM_MODE_LOWBAT: usize = 1203;

// Device toggle command IDs: 2000..2099
pub const IDM_DEVICE_BASE: usize = 2000;
// Monitor switch command IDs: 3000..3032
pub const IDM_MONITOR_BASE: usize = 3000;

#[derive(Debug, Clone)]
pub struct MonitorDesc {
    pub index: usize,
    pub is_primary: bool,
    pub work_rect: RECT,
    pub full_rect: RECT,
    /// Visual scale factor relative to a standard 1080p @ 96 DPI display
    pub scale: f32,
}

impl MonitorDesc {
    pub fn label(&self) -> String {
        let w = self.full_rect.right - self.full_rect.left;
        let h = self.full_rect.bottom - self.full_rect.top;
        if self.is_primary {
            format!("Écran {} (Principal) — {}x{}", self.index + 1, w, h)
        } else {
            format!("Écran {} — {}x{}", self.index + 1, w, h)
        }
    }
}

unsafe extern "system" fn monitor_enum_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorDesc>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmonitor, &mut mi).as_bool() {
        let is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0;
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let dpi_scale =
            if GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x >= 48
            {
                dpi_x as f32 / 96.0
            } else {
                1.0
            };
        let w = (mi.rcMonitor.right - mi.rcMonitor.left).abs() as f32;
        let h = (mi.rcMonitor.bottom - mi.rcMonitor.top).abs() as f32;
        let res_scale = w.min(h) / 1080.0;
        let scale = dpi_scale.max(res_scale).clamp(0.85, 3.0);

        list.push(MonitorDesc {
            index: 0,
            is_primary,
            work_rect: mi.rcWork,
            full_rect: mi.rcMonitor,
            scale,
        });
    }
    BOOL(1)
}

pub fn enumerate_monitors() -> Vec<MonitorDesc> {
    let mut list: Vec<MonitorDesc> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(monitor_enum_proc),
            LPARAM(&mut list as *mut _ as isize),
        );
    }
    // Sort so primary monitor is always index 0, then left-to-right
    list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.full_rect.left.cmp(&b.full_rect.left))
    });
    for (idx, m) in list.iter_mut().enumerate() {
        m.index = idx;
    }
    list
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Picks the connected device with the lowest battery level to represent on the System Tray icon.
fn pick_tray_headline_device(devices: &[WirelessDevice]) -> Option<&WirelessDevice> {
    devices
        .iter()
        .filter(|d| d.is_connected)
        .min_by_key(|d| d.battery_percent)
}

/// Generates a crisp 32x32 HiDPI HICON in memory reflecting the lowest-battery connected device
/// (or the fallback BluePill capsule when nothing is connected).
unsafe fn create_dynamic_tray_icon(devices: &[WirelessDevice]) -> HICON {
    const ICON_SIZE: i32 = 32;
    let headline = pick_tray_headline_device(devices);
    let pixels = crate::ui::renderer::render_tray_icon(headline, ICON_SIZE);

    let hbm_color = CreateBitmap(
        ICON_SIZE,
        ICON_SIZE,
        1,
        32,
        Some(pixels.as_ptr() as *const _),
    );
    // 1-bit AND mask: 32 rows * 4 bytes/row = 128 zero bytes (alpha channel drives transparency)
    let mask_bits = [0u8; 128];
    let hbm_mask = CreateBitmap(
        ICON_SIZE,
        ICON_SIZE,
        1,
        1,
        Some(mask_bits.as_ptr() as *const _),
    );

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
        let hicon = create_dynamic_tray_icon(devices);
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

pub fn update_tray_icon_and_tooltip(hwnd: HWND, devices: &[WirelessDevice]) {
    unsafe {
        let hicon = create_dynamic_tray_icon(devices);
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP,
            hIcon: hicon,
            ..Default::default()
        };
        fill_tooltip(&mut nid.szTip, devices);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        if !hicon.is_invalid() {
            let _ = DestroyIcon(hicon);
        }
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
                if let Some(det) = d.details {
                    let s = det.format_summary(false);
                    if !s.is_empty() {
                        return format!("{}: {}", d.name, s);
                    }
                }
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

pub fn show_tray_context_menu_at(
    hwnd: HWND,
    config: &AppConfig,
    all_devices: &[WirelessDevice],
    monitors: &[MonitorDesc],
    anchor_pt: POINT,
) -> usize {
    unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return 0;
        };

        // 1. Direct Per-Device Toggle Section at the very top for instant access!
        let header_lbl = to_wide("── Périphériques (Cliquer pour activer/désactiver) ──");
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
                let status_tag = if dev.is_charging {
                    "⚡ En charge"
                } else if dev.is_connected {
                    "Connecté"
                } else {
                    "Hors-ligne"
                };
                let item_label = if let Some(det) = dev.details {
                    let summary = det.format_summary(true);
                    if !summary.is_empty() {
                        format!(
                            "{} {} — {}% ({})",
                            kind_emoji(dev.kind),
                            dev.name,
                            dev.battery_percent,
                            summary
                        )
                    } else {
                        format!(
                            "{} {} — {}% ({})",
                            kind_emoji(dev.kind),
                            dev.name,
                            dev.battery_percent,
                            status_tag
                        )
                    }
                } else {
                    format!(
                        "{} {} — {}% ({})",
                        kind_emoji(dev.kind),
                        dev.name,
                        dev.battery_percent,
                        status_tag
                    )
                };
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

        // 2. Multi-Monitor Switcher Submenu
        if let Ok(mon_menu) = CreatePopupMenu() {
            let active_mon = config.monitor_index.min(monitors.len().saturating_sub(1));
            for m in monitors {
                let f = if m.index == active_mon {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING | MF_UNCHECKED
                };
                let lbl = m.label();
                let _ = AppendMenuW(
                    mon_menu,
                    f,
                    IDM_MONITOR_BASE + m.index,
                    PCWSTR(to_wide(&lbl).as_ptr()),
                );
            }
            let mon_title = format!(
                "🖥️ Changer d'écran ({} détecté{})",
                monitors.len(),
                if monitors.len() > 1 { "s" } else { "" }
            );
            let _ = AppendMenuW(
                hmenu,
                MF_POPUP,
                mon_menu.0 as usize,
                PCWSTR(to_wide(&mon_title).as_ptr()),
            );
        }

        // 3. Screen Corner Position Submenu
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
            if config.position == OverlayPosition::Custom {
                let _ = AppendMenuW(pos_menu, MF_SEPARATOR, 0, PCWSTR::null());
                let free_lbl = format!(
                    "Position libre actuelle (X={}, Y={})",
                    config.custom_x, config.custom_y
                );
                let _ = AppendMenuW(
                    pos_menu,
                    MF_STRING | MF_CHECKED | MF_GRAYED,
                    0,
                    PCWSTR(to_wide(&free_lbl).as_ptr()),
                );
            }
            let _ = AppendMenuW(
                hmenu,
                MF_POPUP,
                pos_menu.0 as usize,
                PCWSTR(to_wide("📐 Position / Coin de l'écran").as_ptr()),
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
                PCWSTR(to_wide("👁️ Mode d'affichage").as_ptr()),
            );
        }

        let opacity_lbl = format!(
            "🎚️ Opacité de l'overlay ({:.2})…",
            config.opacity.clamp(0.0, 1.0)
        );
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            IDM_OPACITY_SLIDER,
            PCWSTR(to_wide(&opacity_lbl).as_ptr()),
        );

        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        // 5. Options
        let pct_flags = if config.show_percentage {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            pct_flags,
            IDM_SHOW_PERCENT,
            PCWSTR(to_wide("Afficher le texte de la batterie (%)").as_ptr()),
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

        let vis_flags = if config.visible {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            vis_flags,
            IDM_TOGGLE_VISIBLE,
            PCWSTR(to_wide("Afficher l'overlay BluePill (Ctrl+Alt+B)").as_ptr()),
        );

        let lock_flags = if config.lock_clickthrough {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING | MF_UNCHECKED
        };
        let _ = AppendMenuW(
            hmenu,
            lock_flags,
            IDM_LOCK_CLICKTHROUGH,
            PCWSTR(to_wide("Verrouiller (Masquer la poignée au survol)").as_ptr()),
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
            PCWSTR(to_wide("🔄 Rafraîchir les batteries").as_ptr()),
        );
        let update_lbl = format!(
            "🌐 Vérifier les mises à jour (v{})",
            crate::updater::CURRENT_VERSION
        );
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            IDM_CHECK_UPDATES,
            PCWSTR(to_wide(&update_lbl).as_ptr()),
        );
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            IDM_CLOSE_MENU,
            PCWSTR(to_wide("✓ Fermer les paramètres").as_ptr()),
        );
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            IDM_EXIT,
            PCWSTR(to_wide("❌ Quitter BluePill").as_ptr()),
        );

        let _ = SetForegroundWindow(hwnd);

        let cmd = TrackPopupMenu(
            hmenu,
            TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
            anchor_pt.x,
            anchor_pt.y,
            0,
            hwnd,
            None,
        );

        let _ = DestroyMenu(hmenu);
        cmd.0 as usize
    }
}

pub fn get_current_cursor_point() -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    pt
}
