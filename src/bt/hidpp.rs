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
    HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString, HidP_GetCaps, HIDP_CAPS,
    HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};

use super::{DeviceKind, WirelessDevice};

/// Scans Logitech HID++ 2.0 wireless devices (e.g. PRO X Wireless Gaming Headset, G Pro Superlight, etc.)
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

            if SetupDiEnumDeviceInterfaces(
                hdevinfo,
                None,
                &hid_guid,
                index,
                &mut iface_data,
            )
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

            let wide_path: Vec<u16> = device_path.encode_utf16().chain(std::iter::once(0)).collect();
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
                    // Logitech HID++ vendor usage pages: 0xFF00, 0xFF43, 0xFFA0 with 20-byte output report
                    if caps.UsagePage >= 0xFF00 && caps.OutputReportByteLength == 20 {
                        is_hidpp_long = true;
                    }
                }
            }

            if !is_hidpp_long {
                let _ = CloseHandle(handle);
                continue;
            }

            // Read Product Name
            let mut prod_buf = [0u16; 128];
            let product_name = if HidD_GetProductString(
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
                let s = String::from_utf16_lossy(&prod_buf[..len]).trim().to_string();
                if s.is_empty() {
                    infer_logitech_name(&low_path)
                } else {
                    s
                }
            } else {
                infer_logitech_name(&low_path)
            };

            let _ = CloseHandle(handle);

            // Extract stable PID identifier
            let pid_id = extract_vid_pid(&low_path).unwrap_or_else(|| product_name.clone());
            if devices.contains_key(&pid_id) {
                continue;
            }

            // Query HID++ 2.0 battery with a strict non-blocking timeout (180ms)
            if let Some((percent, charging, connected)) = query_hidpp_battery_with_timeout(&device_path) {
                let kind = DeviceKind::from_name_and_category(&product_name, "");
                devices.insert(
                    pid_id.clone(),
                    WirelessDevice {
                        id: format!("hidpp:{}", pid_id),
                        name: product_name,
                        kind,
                        battery_percent: percent,
                        is_charging: charging,
                        is_connected: connected,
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
    } else if low_path.contains("pid_0afe") || low_path.contains("pid_0b05") {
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
    let end = sub.find('#').or_else(|| sub.find('&').and_then(|first| {
        sub[first + 1..].find('&').map(|second| first + 1 + second)
    }))?;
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

fn query_hidpp_battery_with_timeout(device_path: &str) -> Option<(u8, bool, bool)> {
    let path_owned = device_path.to_string();
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let res = unsafe { query_hidpp_battery_blocking(&path_owned) };
        let _ = tx.send(res);
    });

    rx.recv_timeout(Duration::from_millis(220)).ok().flatten()
}

unsafe fn query_hidpp_battery_blocking(device_path: &str) -> Option<(u8, bool, bool)> {
    let wide_path: Vec<u16> = device_path.encode_utf16().chain(std::iter::once(0)).collect();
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

    // Try device index 0xFF (direct headset/receiver device) first, then 0x01 (paired wireless device on Unifying/Bolt/Lightspeed receiver)
    let mut result = None;
    for &dev_idx in &[0xFFu8, 0x01u8] {
        // 1. Feature 0x1F20: ADC Measurement (Used by Logitech PRO X Wireless 0x0ABA, G733, G935)
        if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1F20) {
            if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x00, &[0, 0, 0]) {
                let mv = ((resp[4] as u16) << 8) | (resp[5] as u16);
                let flags = resp[6];
                if mv > 2500 {
                    let pct = lipo_mv_to_percent(mv);
                    let charging = (flags & 0x02) != 0 || flags == 0x03;
                    result = Some((pct, charging, true));
                    break;
                } else {
                    // Headset dongle is plugged in, headset is currently powered off / sleeping
                    result = Some((0, false, false));
                    break;
                }
            }
        }

        // 2. Feature 0x1004: Unified Battery
        if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1004) {
            if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x01, &[0, 0, 0]) {
                let soc = resp[4];
                let status = resp[6];
                if soc <= 100 && soc > 0 {
                    let charging = (1..=3).contains(&status);
                    result = Some((soc, charging, true));
                    break;
                }
            }
        }

        // 3. Feature 0x1000: Battery Unified Level Status
        if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1000) {
            if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x00, &[0, 0, 0]) {
                let level = resp[4];
                let status = resp[6];
                if level <= 100 && level > 0 {
                    let charging = (1..=4).contains(&status);
                    result = Some((level, charging, true));
                    break;
                }
            }
        }

        // 4. Feature 0x1001: Battery Voltage
        if let Some(feat_idx) = hidpp_get_feature_index(handle, dev_idx, 0x1001) {
            if let Some(resp) = hidpp_request(handle, dev_idx, feat_idx, 0x00, &[0, 0, 0]) {
                let mv = ((resp[4] as u16) << 8) | (resp[5] as u16);
                let flags = resp[6];
                if mv > 2500 {
                    let pct = lipo_mv_to_percent(mv);
                    let charging = (flags & 0x80) != 0;
                    result = Some((pct, charging, true));
                    break;
                }
            }
        }
    }

    let _ = CloseHandle(handle);
    result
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

    // Read up to 4 incoming reports in case notifications arrive first
    for _ in 0..4 {
        let mut in_buf = [0u8; 20];
        let mut read = 0u32;
        if ReadFile(handle, Some(&mut in_buf), Some(&mut read), None).is_err() || read < 7 {
            return None;
        }
        // Check for HID++ 2.0 error response (0x8F) or HID++ 1.0 error (0xFF) regardless of echoed dev_idx
        if in_buf[0] == 0x11 && (in_buf[2] == 0x8F || in_buf[2] == 0xFF) {
            return None;
        }
        if in_buf[0] == 0x11 && in_buf[1] == dev_idx && in_buf[2] == feat_idx {
            return Some(in_buf);
        }
    }
    None
}

/// Piecewise linear Li-Po discharge curve for Logitech wireless headsets (3500mV = 0%, 4140mV = 100%)
fn lipo_mv_to_percent(mv: u16) -> u8 {
    const TABLE: &[(u16, u8)] = &[
        (4140, 100),
        (4060, 90),
        (3980, 80),
        (3910, 70),
        (3850, 60),
        (3800, 50),
        (3750, 40),
        (3700, 30),
        (3650, 20),
        (3580, 10),
        (3500, 0),
    ];

    if mv >= TABLE[0].0 {
        return 100;
    }
    if mv <= TABLE[TABLE.len() - 1].0 {
        return 1;
    }

    for window in TABLE.windows(2) {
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
