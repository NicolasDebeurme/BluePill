use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Devices::HumanInterfaceDevice::{HidD_GetFeature, HidD_SetFeature, HIDP_CAPS};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};

use super::hidio::{enumerate_hid_interfaces, interface_number, HidDevice};
use super::{DeviceKind, WirelessDevice};

const SUPPORTED_VIDS: &[u16] = &[0x1038, 0x1B1C, 0x03F0, 0x0951, 0x1532, 0x054C];

type BrandReading = (u8, bool, bool, DeviceKind, &'static str);

/// Scans multi-brand 2.4 GHz USB dongles and wired/BT HID controllers:
/// - SteelSeries Wireless Headsets (Arctis 1/7/7+/7P/7X/9/Pro/Nova 5/Nova 7)
/// - SteelSeries Wireless Mice (Aerox 3/5/9 Wireless, Prime Wireless) — 2.4 GHz dongle & USB-C cable
/// - Corsair Wireless Headsets (Void / Void Pro / Void Elite / HS70 / HS70 Pro)
/// - HyperX Wireless Headsets (Cloud Alpha Wireless / Cloud II Wireless / Cloud Flight)
/// - Razer Wireless Mice & Keyboards (Viper / DeathAdder / Basilisk / Orochi / Naga / BlackWidow)
/// - Sony PlayStation Controllers (DualSense / DualSense Edge / DualShock 4)
pub fn scan_brand_hid_devices() -> Vec<WirelessDevice> {
    scan(false).0
}

/// Same as [`scan_brand_hid_devices`] plus a protocol trace for `--diag`.
pub fn scan_brand_hid_verbose() -> (Vec<WirelessDevice>, Vec<String>) {
    scan(true)
}

fn scan(verbose: bool) -> (Vec<WirelessDevice>, Vec<String>) {
    let mut devices: HashMap<String, WirelessDevice> = HashMap::new();
    let mut log = Vec::new();

    for iface in enumerate_hid_interfaces(Some(SUPPORTED_VIDS)) {
        let (vid, pid) = (iface.vid, iface.pid);
        if verbose {
            log.push(format!(
                "HID {:04X}:{:04X} mi={:?} UP=0x{:04X} U=0x{:04X} out={} in={} feat={} \"{}\"",
                vid,
                pid,
                interface_number(&iface.low_path),
                iface.caps.UsagePage,
                iface.caps.Usage,
                iface.caps.OutputReportByteLength,
                iface.caps.InputReportByteLength,
                iface.caps.FeatureReportByteLength,
                iface.product
            ));
        }

        let key = format!("hid:{:04x}:{:04x}", vid, pid);
        if devices.contains_key(&key) {
            continue;
        }

        let path = iface.path.as_str();
        let caps = &iface.caps;
        let queried: Option<BrandReading> = match vid {
            0x1038 => query_steelseries(path, pid, caps).or_else(|| {
                query_steelseries_mouse(path, &iface.low_path, pid, caps, verbose, &mut log)
            }),
            0x1B1C => query_corsair(path, pid, caps),
            0x03F0 | 0x0951 => query_hyperx(path, vid, pid, caps),
            0x1532 => query_razer(path, caps),
            0x054C => query_sony_controller(path, pid, caps),
            _ => None,
        };

        if let Some((pct, charging, connected, default_kind, source)) = queried {
            let name = if iface.product.is_empty() {
                fallback_brand_name(vid, pid)
            } else {
                iface.product.clone()
            };
            let detected_kind = DeviceKind::from_name_and_category(&name, "");
            let kind = if detected_kind == DeviceKind::Generic {
                default_kind
            } else {
                detected_kind
            };

            devices.insert(
                key.clone(),
                WirelessDevice {
                    id: key,
                    name,
                    kind,
                    battery_percent: pct.min(100),
                    is_charging: charging,
                    is_connected: connected,
                    details: None,
                    source,
                },
            );
        }
    }

    (devices.into_values().collect(), log)
}

fn fallback_brand_name(vid: u16, pid: u16) -> String {
    match vid {
        0x1038 => match steelseries_mouse_model(pid) {
            Some((name, _)) => name.to_string(),
            None => format!("SteelSeries Wireless ({:04X})", pid),
        },
        0x1B1C => format!("Corsair Wireless Headset ({:04X})", pid),
        0x03F0 | 0x0951 => format!("HyperX Wireless Headset ({:04X})", pid),
        0x1532 => format!("Razer Wireless ({:04X})", pid),
        0x054C => match pid {
            0x0CE6 => "DualSense Controller".to_string(),
            0x0DF2 => "DualSense Edge Controller".to_string(),
            0x05C4 | 0x09CC | 0x0BA0 => "DualShock 4 Controller".to_string(),
            _ => format!("Sony Wireless ({:04X})", pid),
        },
        _ => format!("Wireless Device ({:04X}:{:04X})", vid, pid),
    }
}

unsafe fn open_hid(path: &str, access: u32) -> Option<HANDLE> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = CreateFileW(
        PCWSTR(wide.as_ptr()),
        access,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        None,
        OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL,
        HANDLE::default(),
    )
    .ok()?;
    if handle.is_invalid() {
        None
    } else {
        Some(handle)
    }
}

// ============================================================================
// 0. STEELSERIES WIRELESS MICE (VID 0x1038 — Aerox 3/5/9 Wireless, Prime Wireless, Rival 3 Wireless)
//    Protocol from rivalcfg: interface 3, vendor collection.
//    - Aerox / Prime: output report [0x92] (cable) or [0xD2] (2.4 GHz dongle, = 0x92 | 0x40).
//      Reply: [0x00, cmd_echo, battery] where battery bit 7 = charging and
//      level = ((battery & 0x7F) - 1) * 5 %. A level byte of 0 means the mouse is off / asleep.
//    - Rival 3 Wireless: output report [0xAA, 0x01]. Reply: [0x00, pct, _, charging].
// ============================================================================
#[derive(Clone, Copy)]
enum SteelSeriesMouseProto {
    Aerox { wireless: bool },
    Rival3,
}

fn steelseries_mouse_model(pid: u16) -> Option<(&'static str, SteelSeriesMouseProto)> {
    use SteelSeriesMouseProto::{Aerox, Rival3};
    Some(match pid {
        0x1838 => ("SteelSeries Aerox 3 Wireless", Aerox { wireless: true }),
        0x1878 => ("SteelSeries Aerox 3 Wireless CS2", Aerox { wireless: true }),
        0x183A => ("SteelSeries Aerox 3 Wireless", Aerox { wireless: false }),
        0x187A => ("SteelSeries Aerox 3 Wireless CS2", Aerox { wireless: false }),
        0x1852 | 0x185C | 0x1860 => ("SteelSeries Aerox 5 Wireless", Aerox { wireless: true }),
        0x1854 | 0x185E | 0x1862 => ("SteelSeries Aerox 5 Wireless", Aerox { wireless: false }),
        0x1858 | 0x1874 => ("SteelSeries Aerox 9 Wireless", Aerox { wireless: true }),
        0x185A | 0x1876 => ("SteelSeries Aerox 9 Wireless", Aerox { wireless: false }),
        0x1840 | 0x1848 => ("SteelSeries Prime Wireless", Aerox { wireless: true }),
        0x1842 | 0x184A => ("SteelSeries Prime Wireless", Aerox { wireless: false }),
        0x1830 => ("SteelSeries Rival 3 Wireless", Rival3),
        0x1872 => ("SteelSeries Rival 3 Wireless Gen 2", Rival3),
        _ => return None,
    })
}

fn query_steelseries_mouse(
    path: &str,
    low_path: &str,
    pid: u16,
    caps: &HIDP_CAPS,
    verbose: bool,
    log: &mut Vec<String>,
) -> Option<BrandReading> {
    let (_, proto) = steelseries_mouse_model(pid)?;
    // Vendor control collection on USB interface 3 that accepts output reports
    if interface_number(low_path) != Some(3)
        || caps.UsagePage < 0xFF00
        || caps.OutputReportByteLength < 3
        || caps.InputReportByteLength < 3
    {
        return None;
    }

    let out_len = caps.OutputReportByteLength as usize;
    let in_len = caps.InputReportByteLength as usize;
    let Some(dev) = HidDevice::open_rw(path) else {
        if verbose {
            log.push(format!(
                "SteelSeries {:04X}: cannot open {} for read/write",
                pid, low_path
            ));
        }
        return None;
    };

    match proto {
        SteelSeriesMouseProto::Aerox { wireless } => {
            let cmd: u8 = if wireless { 0xD2 } else { 0x92 };
            let mut out = vec![0u8; out_len];
            out[0] = 0x00; // no report ID
            out[1] = cmd;
            if !dev.write(&out, 400) {
                if verbose {
                    log.push(format!(
                        "SteelSeries {:04X}: write [{:02X}] failed on {}",
                        pid, cmd, low_path
                    ));
                }
                return None;
            }

            // The dongle can interleave heartbeat/RGB packets (e.g. 0x61); wait for our reply
            let deadline = Instant::now() + Duration::from_millis(500);
            let mut buf = vec![0u8; in_len];
            for _ in 0..16 {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let Some(n) = dev.read(&mut buf, remaining.as_millis().max(1) as u32) else {
                    break;
                };
                if verbose {
                    let hex: Vec<String> =
                        buf[..n.min(8)].iter().map(|b| format!("{:02X}", b)).collect();
                    log.push(format!("SteelSeries {:04X}: rx {}", pid, hex.join(" ")));
                }
                if n < 3 {
                    continue;
                }
                let echo = buf[1];
                let matches_cmd = echo == cmd
                    || echo == (cmd & !0x40)
                    || echo == (cmd & 0x7F)
                    || echo == 0x12;
                if !matches_cmd {
                    continue;
                }
                let raw = buf[2];
                let charging = raw & 0x80 != 0;
                let level = raw & 0x7F;
                if level == 0 {
                    // Dongle present but the mouse is switched off / sleeping
                    return Some((0, false, false, DeviceKind::Mouse, "SteelSeries HID"));
                }
                if level > 25 {
                    continue;
                }
                let pct = ((level as u16 - 1) * 5).min(100) as u8;
                return Some((pct, charging, true, DeviceKind::Mouse, "SteelSeries HID"));
            }

            if verbose {
                log.push(format!(
                    "SteelSeries {:04X}: no battery reply on {}",
                    pid, low_path
                ));
            }
            None
        }
        SteelSeriesMouseProto::Rival3 => {
            if in_len < 4 {
                return None;
            }
            let mut out = vec![0u8; out_len];
            out[0] = 0x00;
            out[1] = 0xAA;
            out[2] = 0x01;
            if !dev.write(&out, 400) {
                return None;
            }
            let mut buf = vec![0u8; in_len];
            let n = dev.read(&mut buf, 500)?;
            if verbose {
                let hex: Vec<String> =
                    buf[..n.min(8)].iter().map(|b| format!("{:02X}", b)).collect();
                log.push(format!("SteelSeries {:04X}: rx {}", pid, hex.join(" ")));
            }
            if n < 4 {
                return None;
            }
            let pct = buf[1];
            let charging = buf[3] != 0;
            if pct == 0 {
                Some((0, false, false, DeviceKind::Mouse, "SteelSeries HID"))
            } else if pct <= 100 {
                Some((pct, charging, true, DeviceKind::Mouse, "SteelSeries HID"))
            } else {
                None
            }
        }
    }
}

fn run_with_timeout<T: Send + 'static, F: FnOnce() -> Option<T> + Send + 'static>(
    timeout_ms: u64,
    f: F,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_millis(timeout_ms))
        .ok()
        .flatten()
}

unsafe fn hid_write_read(
    handle: HANDLE,
    req: &[u8],
    out_len: usize,
    in_len: usize,
) -> Option<Vec<u8>> {
    let mut out_buf = vec![0u8; out_len.max(req.len())];
    out_buf[..req.len()].copy_from_slice(req);
    let mut written = 0u32;
    if WriteFile(handle, Some(&out_buf), Some(&mut written), None).is_err() {
        return None;
    }

    let mut in_buf = vec![0u8; in_len.max(8)];
    let mut read = 0u32;
    if ReadFile(handle, Some(&mut in_buf), Some(&mut read), None).is_err() || read == 0 {
        return None;
    }
    in_buf.truncate(read as usize);
    Some(in_buf)
}

// ============================================================================
// 1. STEELSERIES WIRELESS HEADSETS (VID 0x1038)
// ============================================================================
fn query_steelseries(
    path: &str,
    pid: u16,
    caps: &HIDP_CAPS,
) -> Option<(u8, bool, bool, DeviceKind, &'static str)> {
    // Legacy Arctis 7 / 7 2019 / Pro / Arctis 1 / 7P / 7X (UsagePage 0xFF43, Usage 0x0202)
    let is_legacy_arctis = matches!(
        pid,
        0x1260 | 0x12AD | 0x1252 | 0x1280 | 0x12B3 | 0x12B6 | 0x12D5 | 0x12D7
    );
    // Arctis 7+ family (UsagePage 0xFFC0)
    let is_arctis_7_plus = matches!(pid, 0x220E | 0x2212 | 0x2216 | 0x2236);
    // Arctis Nova 7 discrete (0..=4) vs Gen 2 direct percentage (0..=100)
    let is_nova_7_discrete = matches!(pid, 0x2202 | 0x2206 | 0x220A | 0x223A | 0x227A | 0x22A4);
    let is_nova_7_gen2 = matches!(
        pid,
        0x22A1 | 0x227E | 0x2258 | 0x229E | 0x22AD | 0x22A9 | 0x22A5 | 0x22A7
    );
    // Arctis Nova 5 / 5X
    let is_nova_5 = matches!(pid, 0x2232 | 0x2253);

    if is_legacy_arctis && caps.UsagePage == 0xFF43 {
        let p = path.to_string();
        let out_len = caps.OutputReportByteLength as usize;
        let in_len = caps.InputReportByteLength as usize;
        let (pct, connected) = run_with_timeout(180, move || unsafe {
            let h = open_hid(&p, (GENERIC_READ | GENERIC_WRITE).0)?;
            let resp = hid_write_read(h, &[0x06, 0x18], out_len.max(31), in_len.max(8));
            let _ = CloseHandle(h);
            let data = resp?;
            if data.len() >= 3 {
                let level = data[2].min(100);
                Some((level, level > 0))
            } else {
                None
            }
        })?;
        return Some((pct, false, connected, DeviceKind::Headset, "SteelSeries HID"));
    }

    if (is_arctis_7_plus || is_nova_7_discrete || is_nova_7_gen2 || is_nova_5)
        && caps.UsagePage == 0xFFC0
    {
        let p = path.to_string();
        let out_len = caps.OutputReportByteLength as usize;
        let in_len = caps.InputReportByteLength as usize;
        let (pct, charging, connected) = run_with_timeout(180, move || unsafe {
            let h = open_hid(&p, (GENERIC_READ | GENERIC_WRITE).0)?;
            let resp = hid_write_read(h, &[0x00, 0xB0], out_len.max(64), in_len.max(64));
            let _ = CloseHandle(h);
            let data = resp?;
            if data.len() < 4 {
                return None;
            }
            if is_arctis_7_plus {
                if data[1] == 0x01 {
                    return Some((0, false, false));
                }
                let charging = data[3] == 0x01;
                let pct = ((data[2].min(4) as u16) * 25) as u8;
                return Some((pct, charging, true));
            }
            if data[3] == 0x00 {
                return Some((0, false, false));
            }
            let charging = data[3] == 0x01 || (!is_nova_5 && data[3] == 0x02);
            let pct = if is_nova_7_discrete {
                ((data[2].min(4) as u16) * 25) as u8
            } else {
                data[2].min(100)
            };
            Some((pct, charging, true))
        })?;
        return Some((
            pct,
            charging,
            connected,
            DeviceKind::Headset,
            "SteelSeries HID",
        ));
    }

    None
}

// ============================================================================
// 2. CORSAIR WIRELESS HEADSETS (VID 0x1B1C — Void / Void Pro / Void Elite / HS70)
// ============================================================================
fn query_corsair(
    path: &str,
    pid: u16,
    caps: &HIDP_CAPS,
) -> Option<(u8, bool, bool, DeviceKind, &'static str)> {
    const CORSAIR_VOID_PIDS: &[u16] = &[
        0x1B1C, 0x1B27, 0x0A14, 0x0A16, 0x0A17, 0x0A1D, 0x0A1A, 0x1B2A, 0x1B23, 0x1B29, 0x0A55,
        0x0A51, 0x0A52, 0x0A38, 0x0A4F, 0x0A2B, 0x0A75, 0x0A56,
    ];
    if !CORSAIR_VOID_PIDS.contains(&pid) || caps.UsagePage != 0xFFC5 {
        return None;
    }

    let p = path.to_string();
    let out_len = caps.OutputReportByteLength as usize;
    let in_len = caps.InputReportByteLength as usize;

    let (pct, charging, connected) = run_with_timeout(180, move || unsafe {
        let h = open_hid(&p, (GENERIC_READ | GENERIC_WRITE).0)?;
        let resp = hid_write_read(h, &[0xC9, 0x64], out_len.max(2), in_len.max(5));
        let _ = CloseHandle(h);
        let data = resp?;
        if data.len() < 5 {
            return None;
        }
        let status = data[4];
        if status == 0 {
            return Some((0, false, false));
        }
        let charging = status == 4 || status == 5;
        let pct = (data[2] & 0x7F).min(100);
        Some((pct, charging, true))
    })?;

    Some((pct, charging, connected, DeviceKind::Headset, "Corsair HID"))
}

// ============================================================================
// 3. HYPERX WIRELESS HEADSETS (VID 0x03F0 HP / 0x0951 Kingston)
// ============================================================================
fn query_hyperx(
    path: &str,
    vid: u16,
    pid: u16,
    caps: &HIDP_CAPS,
) -> Option<(u8, bool, bool, DeviceKind, &'static str)> {
    // HyperX Cloud Alpha Wireless (0x03F0:0x098D)
    if vid == 0x03F0 && pid == 0x098D && caps.UsagePage >= 0xFF00 {
        let p = path.to_string();
        let out_len = caps.OutputReportByteLength as usize;
        let in_len = caps.InputReportByteLength as usize;
        let (pct, charging, connected) = run_with_timeout(240, move || unsafe {
            let h = open_hid(&p, (GENERIC_READ | GENERIC_WRITE).0)?;
            let conn = hid_write_read(h, &[0x21, 0xBB, 0x03], out_len.max(31), in_len.max(31));
            if let Some(c) = conn {
                if c.len() > 3 && c[3] == 0x01 {
                    let _ = CloseHandle(h);
                    return Some((0, false, false));
                }
            }
            let chg = hid_write_read(h, &[0x21, 0xBB, 0x0C], out_len.max(31), in_len.max(31));
            let is_charging = chg.map(|c| c.len() > 3 && c[3] == 0x01).unwrap_or(false);
            let bat = hid_write_read(h, &[0x21, 0xBB, 0x0B], out_len.max(31), in_len.max(31));
            let _ = CloseHandle(h);
            let pct = bat
                .and_then(|b| b.get(3).copied())
                .unwrap_or(if is_charging { 100 } else { 0 })
                .min(100);
            Some((pct, is_charging, true))
        })?;
        return Some((pct, charging, connected, DeviceKind::Headset, "HyperX HID"));
    }

    // HyperX Cloud Flight Wireless (0x0951:0x16C4 / 0x1723)
    if vid == 0x0951 && matches!(pid, 0x16C4 | 0x1723) && caps.UsagePage >= 0xFF00 {
        let p = path.to_string();
        let out_len = caps.OutputReportByteLength as usize;
        let in_len = caps.InputReportByteLength as usize;
        let (pct, charging, connected) = run_with_timeout(200, move || unsafe {
            let h = open_hid(&p, (GENERIC_READ | GENERIC_WRITE).0)?;
            let resp = hid_write_read(h, &[0x21, 0xFF, 0x05], out_len.max(20), in_len.max(20));
            let _ = CloseHandle(h);
            let data = resp?;
            if data.len() < 5 {
                return None;
            }
            let mv = ((data[3] as u16) << 8) | (data[4] as u16);
            if mv == 0 {
                return Some((0, false, false));
            }
            let charging = mv >= 0x100B; // 4107 mV threshold from HeadsetControl
            let pct = if mv >= 3975 {
                100
            } else if mv <= 3500 {
                5
            } else {
                (((mv - 3500) as u32 * 95) / 475 + 5).min(100) as u8
            };
            Some((pct, charging, true))
        })?;
        return Some((pct, charging, connected, DeviceKind::Headset, "HyperX HID"));
    }

    None
}

// ============================================================================
// 4. RAZER WIRELESS MICE & KEYBOARDS (VID 0x1532 — 90-byte Feature Report 0x07)
// ============================================================================
fn query_razer(
    path: &str,
    caps: &HIDP_CAPS,
) -> Option<(u8, bool, bool, DeviceKind, &'static str)> {
    // Razer vendor control collection uses 91-byte Feature Report (1 byte Report ID 0x00 + 90-byte payload)
    if caps.FeatureReportByteLength != 91 {
        return None;
    }

    let p = path.to_string();
    let (pct, charging, connected) = run_with_timeout(240, move || unsafe {
        let h = open_hid(&p, (GENERIC_READ | GENERIC_WRITE).0)?;

        // Helper to send a 90-byte Razer command via HID Feature Report (ID 0x00)
        let send_razer = |cmd_class: u8, cmd_id: u8| -> Option<[u8; 91]> {
            let mut buf = [0u8; 91];
            buf[0] = 0x00; // Report ID
            buf[1] = 0x00; // status
            buf[2] = 0x1F; // transaction_id
            buf[6] = 0x02; // data_size
            buf[7] = cmd_class;
            buf[8] = cmd_id;

            // XOR CRC over payload bytes [2..88] -> buf[3..89]
            let mut crc = 0u8;
            for b in &buf[3..89] {
                crc ^= *b;
            }
            buf[89] = crc;

            if !HidD_SetFeature(h, buf.as_ptr() as *const _, buf.len() as u32).as_bool() {
                return None;
            }
            thread::sleep(Duration::from_millis(25));

            let mut resp = [0u8; 91];
            resp[0] = 0x00;
            if !HidD_GetFeature(h, resp.as_mut_ptr() as *mut _, resp.len() as u32).as_bool() {
                return None;
            }
            // resp[1] == 0x02 means Success in Razer protocol (or 0x01 on some firmwares)
            if resp[1] == 0x02 || resp[1] == 0x01 {
                Some(resp)
            } else {
                None
            }
        };

        // 0x07 / 0x80: Get Battery Level (raw 0..=255 in arg[1] -> buf[10])
        let bat_resp = send_razer(0x07, 0x80)?;
        let raw_level = bat_resp[10];
        let pct = ((raw_level as u32 * 100 + 127) / 255).min(100) as u8;

        // 0x07 / 0x84: Get Charging Status (arg[1] -> buf[10] == 1)
        let charging = send_razer(0x07, 0x84)
            .map(|r| r[10] == 0x01)
            .unwrap_or(false);

        let _ = CloseHandle(h);
        Some((pct, charging, raw_level > 0 || charging))
    })?;

    Some((pct, charging, connected, DeviceKind::Mouse, "Razer HID"))
}

// ============================================================================
// 5. SONY PLAYSTATION CONTROLLERS (VID 0x054C — DualSense & DualShock 4)
// ============================================================================
fn query_sony_controller(
    path: &str,
    pid: u16,
    caps: &HIDP_CAPS,
) -> Option<(u8, bool, bool, DeviceKind, &'static str)> {
    let is_dualsense = matches!(pid, 0x0CE6 | 0x0DF2);
    let is_ds4 = matches!(pid, 0x05C4 | 0x09CC | 0x0BA0);

    // Gamepad collection is Generic Desktop (0x01) Gamepad (0x05)
    if !(is_dualsense || is_ds4) || caps.UsagePage != 0x01 || caps.Usage != 0x05 {
        return None;
    }

    let p = path.to_string();
    let in_len = caps.InputReportByteLength as usize;
    if in_len < 32 {
        return None;
    }

    let (pct, charging) = run_with_timeout(160, move || unsafe {
        let h = open_hid(&p, GENERIC_READ.0)?;
        let mut buf = vec![0u8; in_len];
        let mut read = 0u32;
        let ok = ReadFile(h, Some(&mut buf), Some(&mut read), None).is_ok();
        let _ = CloseHandle(h);
        if !ok || (read as usize) < 32 {
            return None;
        }

        let report_id = buf[0];
        if is_dualsense {
            // DualSense: Report 0x01 (USB) -> byte 53, Report 0x31 (BT) -> byte 54
            let offset = if report_id == 0x31 { 54 } else { 53 };
            if (read as usize) <= offset {
                return None;
            }
            let b = buf[offset];
            let level_nibble = b & 0x0F;
            let status_nibble = (b >> 4) & 0x0F;
            let charging = status_nibble == 0x01;
            let pct = if status_nibble == 0x02 {
                100
            } else {
                ((level_nibble.min(10) as u16) * 10).min(100) as u8
            };
            return Some((pct, charging));
        } else {
            // DualShock 4: Report 0x01 (USB) -> byte 30, Report 0x11 (BT) -> byte 32
            let offset = if report_id == 0x11 { 32 } else { 30 };
            if (read as usize) <= offset {
                return None;
            }
            let b = buf[offset];
            let level = b & 0x0F;
            let cable = ((b >> 4) & 0x01) != 0;
            let charging = cable && level < 10;
            let pct = if cable && level >= 10 {
                100
            } else {
                ((level.min(9) as u16) * 10 + 10).min(100) as u8
            };
            return Some((pct, charging));
        }
    })?;

    Some((pct, charging, true, DeviceKind::Gamepad, "PlayStation HID"))
}
