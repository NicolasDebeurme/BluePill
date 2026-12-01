use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString,
    HidP_GetCaps, HIDP_CAPS, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};

use super::{DeviceKind, WirelessDevice};

struct HidppSlotResult {
    dev_idx: u8,
    name_override: Option<String>,
    percent: u8,
    charging: bool,
    connected: bool,
}

/// Scans Logitech HID++ 2.0 wireless devices:
/// - Direct Lightspeed headsets (PRO X Wireless, G733, G535, G935) via dev_idx 0xFF
/// - Multi-device Unifying / Bolt / Lightspeed receivers (slots 0x01..=0x06) for mice & keyboards
pub fn scan_hidpp_devices() -> Vec<WirelessDevice> {
    let mut devices: HashMap<String, WirelessDevice> = HashMap::new();

    unsafe {
        let hid_guid = HidD_GetHidGuid();

        let Ok(hdevinfo) = SetupDiGetClassDevsW(
            Some(&hid_guid),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) else {
            return Vec::new();
        };

        if hdevinfo.is_invalid() {
            return Vec::new();
        }

        let mut index = 0u32;
        loop {
            let mut iface_data = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };

            if SetupDiEnumDeviceInterfaces(hdevinfo, None, &hid_guid, index, &mut iface_data)
                .is_err()
            {
                break;
            }
            index += 1;

            let Some(device_path) = get_interface_path(hdevinfo, &iface_data) else {
                continue;
            };

            let low_path = device_path.to_lowercase();
            // Focus on Logitech vendor ID (vid_046d) for HID++ 2.0 protocol
            if !low_path.contains("vid_046d") {
                continue;
            }

            let wide_path: Vec<u16> = device_path
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let Ok(handle) = CreateFileW(
                PCWSTR(wide_path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                HANDLE::default(),
            ) else {
                continue;
            };

            if handle.is_invalid() {
                continue;
            }

            // Check HID Capabilities to find vendor collection with 20-byte Long HID++ Report (0x11)
            let mut preparsed = PHIDP_PREPARSED_DATA::default();
            let mut is_hidpp_long = false;
            if HidD_GetPreparsedData(handle, &mut preparsed).as_bool() {
                let mut caps = HIDP_CAPS::default();
                if HidP_GetCaps(preparsed, &mut caps) == HIDP_STATUS_SUCCESS {
                    if caps.UsagePage >= 0xFF00 && caps.OutputReportByteLength == 20 {
                        is_hidpp_long = true;
                    }
                }
                let _ = HidD_FreePreparsedData(preparsed);
            }

            if !is_hidpp_long {
                let _ = CloseHandle(handle);
                continue;
            }

            // Read USB Receiver / Device Product Name
            let mut prod_buf = [0u16; 128];
            let usb_product_name = if HidD_GetProductString(
                handle,
                prod_buf.as_mut_ptr() as *mut _,
                (prod_buf.len() * 2) as u32,
            )
            .as_bool()
            {
                let len = prod_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(prod_buf.len());
                let s = String::from_utf16_lossy(&prod_buf[..len])
                    .trim()
                    .to_string();
                if s.is_empty() {
                    infer_logitech_name(&low_path)
                } else {
                    s
                }
            } else {
                infer_logitech_name(&low_path)
            };

            let _ = CloseHandle(handle);

            let pid_id = extract_vid_pid(&low_path).unwrap_or_else(|| usb_product_name.clone());

            // Query direct device (0xFF) first, and if not direct, query receiver slots 0x01..=0x06
            let slot_results = query_hidpp_slots_with_timeout(&device_path);
            for slot in slot_results {
                let final_name = slot
                    .name_override
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| usb_product_name.clone());
                let id = if slot.dev_idx == 0xFF {
                    format!("hidpp:{}", pid_id)
                } else {
                    format!("hidpp:{}:slot{}", pid_id, slot.dev_idx)
                };
                if devices.contains_key(&id) {
                    continue;
                }
                let kind = DeviceKind::from_name_and_category(&final_name, "");
                devices.insert(
                    id.clone(),
                    WirelessDevice {
                        id,
                        name: final_name,
                        kind,
                        battery_percent: slot.percent,
                        is_charging: slot.charging,
                        is_connected: slot.connected,
                        source: "Logitech HID++ 2.0",
                    },
                );
            }
        }

        let _ = SetupDiDestroyDeviceInfoList(hdevinfo);
    }

    devices.into_values().collect()
}

fn infer_logitech_name(low_path: &str) -> String {
    if low_path.contains("pid_0aba") {
        "PRO X Wireless Gaming Headset".to_string()
    } else if low_path.contains("pid_0af7") || low_path.contains("pid_0b05") {
        "PRO X 2 Lightspeed Headset".to_string()
    } else if low_path.contains("pid_0ab5") || low_path.contains("pid_0afe") {
        "Logitech G733 Wireless Headset".to_string()
    } else {
        "Logitech Wireless Device".to_string()
    }
}

fn extract_vid_pid(low_path: &str) -> Option<String> {
    let vid_pos = low_path.find("vid_")?;
    let sub = &low_path[vid_pos..];
    let end = sub.find('#').or_else(|| {
        sub.find('&')
            .and_then(|first| sub[first + 1..].find('&').map(|second| first + 1 + second))
    })?;
    Some(sub[..end].to_string())
}

unsafe fn get_interface_path(
    hdevinfo: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    iface_data: &SP_DEVICE_INTERFACE_DATA,
) -> Option<String> {
    let mut req_size = 0u32;
    let _ = SetupDiGetDeviceInterfaceDetailW(
        hdevinfo,
        iface_data,
        None,
        0,
        Some(&mut req_size),
        None,
    );
    if req_size == 0 || req_size > 2048 {
        return None;
    }

    let mut buf = vec![0u8; req_size as usize];
    let detail_ptr = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
    (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

    let mut dev_info = SP_DEVINFO_DATA {
        cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };

    if SetupDiGetDeviceInterfaceDetailW(
        hdevinfo,
        iface_data,
        Some(detail_ptr),
        req_size,
        None,
        Some(&mut dev_info),
    )
    .is_err()
    {
        return None;
    }

    let path_ptr = std::ptr::addr_of!((*detail_ptr).DevicePath) as *const u16;
    let max_u16 = ((req_size as usize) - 4) / 2;
    let slice = std::slice::from_raw_parts(path_ptr, max_u16);
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    Some(String::from_utf16_lossy(&slice[..len]))
}

fn query_hidpp_slots_with_timeout(device_path: &str) -> Vec<HidppSlotResult> {
    // 1. Check direct device index 0xFF first (PRO X Wireless, G733, wired/direct mice)
    if let Some(direct) = query_single_slot_timeout(device_path, 0xFF, 220) {
        return vec![direct];
    }

    // 2. Otherwise probe Unifying / Bolt / Lightspeed receiver slots 0x01..=0x06
    let mut results = Vec::new();
    for slot in 1u8..=6u8 {
        if let Some(res) = query_single_slot_timeout(device_path, slot, 140) {
            results.push(res);
        }
    }
    results
}

fn query_single_slot_timeout(
    device_path: &str,
    dev_idx: u8,
    timeout_ms: u64,
) -> Option<HidppSlotResult> {
    let path_owned = device_path.to_string();
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let res = unsafe { query_single_slot_blocking(&path_owned, dev_idx) };
        let _ = tx.send(res);
    });

    rx.recv_timeout(Duration::from_millis(timeout_ms))
        .ok()
        .flatten()
}

unsafe fn query_single_slot_blocking(device_path: &str, dev_idx: u8) -> Option<HidppSlotResult> {
    let wide_path: Vec<u16> = device_path
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = CreateFileW(
        PCWSTR(wide_path.as_ptr()),
        (GENERIC_READ | GENERIC_WRITE).0,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        None,
        OPEN_EXISTING,
        FILE_ATTRIBUTE_NORMAL,
        HANDLE::default(),
    )
    .ok()?;

    if handle.is_invalid() {
        return None;
    }

    let mut battery_info: Option<(u8, bool, bool)> = None;

    // 1. Feature 0x1F20: ADC Measurement (Logitech PRO X Wireless 0x0ABA, G733, G935)
    if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1F20) {
        if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x00, &[0, 0, 0]) {
            let mv = ((resp[4] as u16) << 8) | (resp[5] as u16);
            let flags = resp[6];
            if mv > 2500 {
                // Logitech 0x1F20 flags: 0x01 = discharging, 0x03 = charging, 0x07 = charge complete (full)
                let charge_complete = flags == 0x07;
                let charging = !charge_complete && ((flags & 0x02) != 0 || flags == 0x03);
                let pct = if charge_complete {
                    100
                } else if charging {
                    lipo_charging_mv_to_percent(mv)
                } else {
                    lipo_mv_to_percent(mv)
                };
                battery_info = Some((pct, charging, true));
            } else {
                battery_info = Some((0, false, false));
            }
        }
    }

    // 2. Feature 0x1004: Unified Battery (Modern Lightspeed/Bolt mice & keyboards: Superlight, MX Master 3S, etc.)
    if battery_info.is_none() {
        if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1004) {
            if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x01, &[0, 0, 0]) {
                let soc = resp[4];
                let status = resp[6];
                if soc <= 100 && soc > 0 {
                    let charging = (1..=3).contains(&status);
                    battery_info = Some((soc, charging, true));
                }
            }
        }
    }

    // 3. Feature 0x1000: Battery Unified Level Status
    if battery_info.is_none() {
        if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1000) {
            if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x00, &[0, 0, 0]) {
                let level = resp[4];
                let status = resp[6];
                if level <= 100 && level > 0 {
                    let charging = (1..=4).contains(&status);
                    battery_info = Some((level, charging, true));
                }
            }
        }
    }

    // 4. Feature 0x1001: Battery Voltage
    if battery_info.is_none() {
        if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1001) {
            if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x00, &[0, 0, 0]) {
                let mv = ((resp[4] as u16) << 8) | (resp[5] as u16);
                let flags = resp[6];
                if mv > 2500 {
                    let charging = (flags & 0x80) != 0;
                    let pct = if charging {
                        lipo_charging_mv_to_percent(mv)
                    } else {
                        lipo_mv_to_percent(mv)
                    };
                    battery_info = Some((pct, charging, true));
                }
            }
        }
    }

    // For multi-device receivers (slot 1..=6), try reading the specific paired device name via feature 0x0005
    let name_override = if battery_info.is_some() && dev_idx != 0xFF {
        hidpp_get_device_name(handle, dev_idx)
    } else {
        None
    };

    let _ = CloseHandle(handle);

    battery_info.map(|(percent, charging, connected)| HidppSlotResult {
        dev_idx,
        name_override,
        percent,
        charging,
        connected,
    })
}

unsafe fn hidpp_get_device_name(handle: HANDLE, dev_idx: u8) -> Option<String> {
    let feat_idx = hidpp_get_feature_index(handle, dev_idx, 0x0005)?;
    let len_resp = hidpp_request(handle, dev_idx, feat_idx, 0x00, &[0, 0, 0])?;
    let total_len = (len_resp[4] as usize).min(48);
    if total_len == 0 {
        return None;
    }

    let mut name_bytes = Vec::with_capacity(total_len);
    let mut offset = 0usize;
    while offset < total_len {
        let chunk = hidpp_request(handle, dev_idx, feat_idx, 0x01, &[offset as u8, 0, 0])?;
        let take = (total_len - offset).min(16);
        name_bytes.extend_from_slice(&chunk[4..4 + take]);
        offset += take;
    }

    let s = String::from_utf8_lossy(&name_bytes)
        .trim_matches('\0')
        .trim()
        .to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

unsafe fn hidpp_get_feature_index(handle: HANDLE, dev_idx: u8, feature_id: u16) -> Option<u8> {
    let hi = (feature_id >> 8) as u8;
    let lo = (feature_id & 0xFF) as u8;
    let resp = hidpp_request(handle, dev_idx, 0x00, 0x00, &[hi, lo, 0])?;
    let feat_idx = resp[4];
    if feat_idx != 0 {
        Some(feat_idx)
    } else {
        None
    }
}

unsafe fn hidpp_request(
    handle: HANDLE,
    dev_idx: u8,
    feat_idx: u8,
    func_id: u8,
    params: &[u8; 3],
) -> Option<[u8; 20]> {
    let sw_id = 0x0Au8;
    let mut out_buf = [0u8; 20];
    out_buf[0] = 0x11; // Long HID++ report
    out_buf[1] = dev_idx;
    out_buf[2] = feat_idx;
    out_buf[3] = (func_id << 4) | sw_id;
    out_buf[4] = params[0];
    out_buf[5] = params[1];
    out_buf[6] = params[2];

    let mut written = 0u32;
    if WriteFile(handle, Some(&out_buf), Some(&mut written), None).is_err() {
        return None;
    }

    for _ in 0..4 {
        let mut in_buf = [0u8; 20];
        let mut read = 0u32;
        if ReadFile(handle, Some(&mut in_buf), Some(&mut read), None).is_err() || read < 7 {
            return None;
        }
        if in_buf[0] == 0x11 && (in_buf[2] == 0x8F || in_buf[2] == 0xFF) {
            return None;
        }
        if in_buf[0] == 0x11 && in_buf[1] == dev_idx && in_buf[2] == feat_idx {
            return Some(in_buf);
        }
    }
    None
}

/// Piecewise linear Li-Po discharge curve calibrated for Logitech G PRO X / G533 / G733 wireless headsets
fn lipo_mv_to_percent(mv: u16) -> u8 {
    const TABLE: &[(u16, u8)] = &[
        (4150, 100),
        (4060, 90),
        (3980, 80),
        (3900, 70),
        (3860, 60),
        (3830, 50),
        (3805, 40),
        (3780, 30),
        (3740, 20),
        (3705, 10),
        (3670, 5),
        (3320, 0),
    ];
    interpolate_mv_table(mv, TABLE)
}

/// Compensated Li-Po charging voltage curve: USB charging current raises ADC terminal voltage
/// by ~250-310 mV during CC phase before tapering near 4200 mV in CV phase.
fn lipo_charging_mv_to_percent(mv: u16) -> u8 {
    const TABLE: &[(u16, u8)] = &[
        (4215, 100),
        (4205, 95),
        (4192, 90),
        (4175, 80),
        (4155, 70),
        (4132, 60),
        (4105, 50),
        (4075, 40),
        (4040, 30),
        (3990, 20),
        (3920, 10),
        (3800, 1),
    ];
    interpolate_mv_table(mv, TABLE)
}

fn interpolate_mv_table(mv: u16, table: &[(u16, u8)]) -> u8 {
    if mv >= table[0].0 {
        return table[0].1;
    }
    if mv <= table[table.len() - 1].0 {
        return table[table.len() - 1].1.max(1);
    }

    for window in table.windows(2) {
        let (hi_mv, hi_pct) = window[0];
        let (lo_mv, lo_pct) = window[1];
        if mv <= hi_mv && mv >= lo_mv {
            let span_mv = (hi_mv - lo_mv) as u32;
            let offset_mv = (mv - lo_mv) as u32;
            let span_pct = (hi_pct - lo_pct) as u32;
            return (lo_pct as u32 + (offset_mv * span_pct) / span_mv) as u8;
        }
    }
    50
}
