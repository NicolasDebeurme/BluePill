use std::collections::HashMap;
use windows::core::GUID;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES, DIGCF_PRESENT, HDEVINFO, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{
    DEVPROPKEY, DEVPROPTYPE, DEVPROP_TYPE_BOOLEAN, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_GUID,
    DEVPROP_TYPE_STRING, DEVPROP_TYPE_STRING_LIST,
};

use super::{DeviceKind, WirelessDevice};

// {104EA319-6EE2-4701-BD47-8DDBF425BBE5}, pid 2 (BYTE 0..=100)
const DEVPKEY_BLUETOOTH_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5),
    pid: 2,
};

// {A45C254E-DF1C-4EFD-8020-67D146A850E0}, pid 14 (STRING)
const DEVPKEY_DEVICE_FRIENDLYNAME: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
    pid: 14,
};

// {A45C254E-DF1C-4EFD-8020-67D146A850E0}, pid 2 (STRING)
const DEVPKEY_DEVICE_DEVICEDESC: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0),
    pid: 2,
};

// {83DA6326-97A6-4088-9453-A1923F573B29}, pid 15 (BOOLEAN)
const DEVPKEY_DEVICE_ISCONNECTED: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x83DA6326_97A6_4088_9453_A1923F573B29),
    pid: 15,
};

// {8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6C}, pid 2 (GUID)
const DEVPKEY_DEVICE_CONTAINERID: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C),
    pid: 2,
};

// {78C34FC8-104A-4ACA-9EA4-524D52996E57}, pid 70 (STRING_LIST)
const DEVPKEY_DEVICECONTAINER_CATEGORY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x78C34FC8_104A_4ACA_9EA4_524D52996E57),
    pid: 70,
};

pub fn scan_pnp_bluetooth_devices() -> Vec<WirelessDevice> {
    let mut results: HashMap<String, WirelessDevice> = HashMap::new();

    unsafe {
        let Ok(hdevinfo) = SetupDiGetClassDevsW(
            None,
            None,
            None,
            DIGCF_ALLCLASSES | DIGCF_PRESENT,
        ) else {
            return Vec::new();
        };

        if hdevinfo.is_invalid() {
            return Vec::new();
        }

        let mut index = 0u32;
        loop {
            let mut dev_info = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };

            if SetupDiEnumDeviceInfo(hdevinfo, index, &mut dev_info).is_err() {
                break;
            }
            index += 1;

            // Check if this PnP node exposes DEVPKEY_Bluetooth_Battery
            let Some(battery) = read_prop_byte(hdevinfo, &dev_info, &DEVPKEY_BLUETOOTH_BATTERY)
            else {
                continue;
            };

            if battery > 100 {
                continue;
            }

            let name = read_prop_string(hdevinfo, &dev_info, &DEVPKEY_DEVICE_FRIENDLYNAME)
                .or_else(|| read_prop_string(hdevinfo, &dev_info, &DEVPKEY_DEVICE_DEVICEDESC))
                .unwrap_or_else(|| "Bluetooth Device".to_string());

            let is_connected =
                read_prop_bool(hdevinfo, &dev_info, &DEVPKEY_DEVICE_ISCONNECTED).unwrap_or(true);

            let container_id = read_prop_guid(hdevinfo, &dev_info, &DEVPKEY_DEVICE_CONTAINERID)
                .map(|g| format!("bt:{:?}", g))
                .unwrap_or_else(|| format!("bt:{}", name.to_lowercase()));

            let category =
                read_prop_string_list(hdevinfo, &dev_info, &DEVPKEY_DEVICECONTAINER_CATEGORY)
                    .unwrap_or_default();

            let kind = DeviceKind::from_name_and_category(&name, &category);

            let entry = WirelessDevice {
                id: container_id.clone(),
                name,
                kind,
                battery_percent: battery,
                is_charging: false,
                is_connected,
                details: None,
                source: "PnP Bluetooth",
            };

            // If multiple nodes share the same ContainerId, keep the connected one or highest info
            if let Some(existing) = results.get(&container_id) {
                if !existing.is_connected && entry.is_connected {
                    results.insert(container_id, entry);
                }
            } else {
                results.insert(container_id, entry);
            }
        }

        let _ = SetupDiDestroyDeviceInfoList(hdevinfo);
    }

    results.into_values().collect()
}

unsafe fn read_prop_byte(
    hdevinfo: HDEVINFO,
    dev_info: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<u8> {
    let mut prop_type = DEVPROPTYPE::default();
    let mut buf = [0u8; 4];
    let mut req_size = 0u32;
    if SetupDiGetDevicePropertyW(
        hdevinfo,
        dev_info,
        key,
        &mut prop_type,
        Some(&mut buf),
        Some(&mut req_size),
        0,
    )
    .is_ok()
        && prop_type == DEVPROP_TYPE_BYTE
    {
        Some(buf[0])
    } else {
        None
    }
}

unsafe fn read_prop_bool(
    hdevinfo: HDEVINFO,
    dev_info: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<bool> {
    let mut prop_type = DEVPROPTYPE::default();
    let mut buf = [0u8; 4];
    let mut req_size = 0u32;
    if SetupDiGetDevicePropertyW(
        hdevinfo,
        dev_info,
        key,
        &mut prop_type,
        Some(&mut buf),
        Some(&mut req_size),
        0,
    )
    .is_ok()
        && prop_type == DEVPROP_TYPE_BOOLEAN
    {
        Some(buf[0] != 0)
    } else {
        None
    }
}

unsafe fn read_prop_guid(
    hdevinfo: HDEVINFO,
    dev_info: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<GUID> {
    let mut prop_type = DEVPROPTYPE::default();
    let mut buf = [0u8; 16];
    let mut req_size = 0u32;
    if SetupDiGetDevicePropertyW(
        hdevinfo,
        dev_info,
        key,
        &mut prop_type,
        Some(&mut buf),
        Some(&mut req_size),
        0,
    )
    .is_ok()
        && prop_type == DEVPROP_TYPE_GUID
    {
        let guid: GUID = std::ptr::read_unaligned(buf.as_ptr() as *const GUID);
        Some(guid)
    } else {
        None
    }
}

unsafe fn read_prop_string(
    hdevinfo: HDEVINFO,
    dev_info: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<String> {
    let mut prop_type = DEVPROPTYPE::default();
    let mut buf = [0u8; 512];
    let mut req_size = 0u32;
    if SetupDiGetDevicePropertyW(
        hdevinfo,
        dev_info,
        key,
        &mut prop_type,
        Some(&mut buf),
        Some(&mut req_size),
        0,
    )
    .is_ok()
        && prop_type == DEVPROP_TYPE_STRING
        && req_size >= 2
    {
        let u16_slice =
            std::slice::from_raw_parts(buf.as_ptr() as *const u16, (req_size as usize) / 2);
        let len = u16_slice.iter().position(|&c| c == 0).unwrap_or(u16_slice.len());
        let s = String::from_utf16_lossy(&u16_slice[..len]).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

unsafe fn read_prop_string_list(
    hdevinfo: HDEVINFO,
    dev_info: &SP_DEVINFO_DATA,
    key: &DEVPROPKEY,
) -> Option<String> {
    let mut prop_type = DEVPROPTYPE::default();
    let mut buf = [0u8; 512];
    let mut req_size = 0u32;
    if SetupDiGetDevicePropertyW(
        hdevinfo,
        dev_info,
        key,
        &mut prop_type,
        Some(&mut buf),
        Some(&mut req_size),
        0,
    )
    .is_ok()
        && (prop_type == DEVPROP_TYPE_STRING_LIST || prop_type == DEVPROP_TYPE_STRING)
        && req_size >= 2
    {
        let u16_slice =
            std::slice::from_raw_parts(buf.as_ptr() as *const u16, (req_size as usize) / 2);
        let mapped: Vec<u16> = u16_slice
            .iter()
            .map(|&c| if c == 0 { b',' as u16 } else { c })
            .collect();
        let s = String::from_utf16_lossy(&mapped)
            .trim_matches(',')
            .to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}
