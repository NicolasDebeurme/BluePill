pub mod ble;
pub mod hid_brands;
pub mod hidpp;
pub mod pnp;

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Headset,
    Mouse,
    Keyboard,
    Gamepad,
    Phone,
    Generic,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Headset => "Headset",
            DeviceKind::Mouse => "Mouse",
            DeviceKind::Keyboard => "Keyboard",
            DeviceKind::Gamepad => "Gamepad",
            DeviceKind::Phone => "Phone",
            DeviceKind::Generic => "Device",
        }
    }

    pub fn from_name_and_category(name: &str, category: &str) -> Self {
        let low_name = name.to_lowercase();
        let low_cat = category.to_lowercase();

        if low_cat.contains("phone")
            || low_name.contains("iphone")
            || low_name.contains("galaxy")
            || low_name.contains("pixel")
            || low_name.contains("android")
        {
            return DeviceKind::Phone;
        }
        if low_cat.contains("gamepad")
            || low_cat.contains("gaming")
            || low_name.contains("controller")
            || low_name.contains("xbox")
            || low_name.contains("dualshock")
            || low_name.contains("dualsense")
            || low_name.contains("joy-con")
            || low_name.contains("manette")
        {
            return DeviceKind::Gamepad;
        }
        if low_cat.contains("audio")
            || low_cat.contains("headphone")
            || low_cat.contains("headset")
            || low_name.contains("headset")
            || low_name.contains("headphone")
            || low_name.contains("casque")
            || low_name.contains("airpods")
            || low_name.contains("buds")
            || low_name.contains("pro x")
            || low_name.contains("wh-1000")
            || low_name.contains("wf-1000")
            || low_name.contains("bose")
            || low_name.contains("arctis")
            || low_name.contains("nova")
            || low_name.contains("void")
            || low_name.contains("hs70")
            || low_name.contains("hs80")
            || low_name.contains("virtuoso")
            || low_name.contains("g733")
            || low_name.contains("g435")
            || low_name.contains("g535")
            || low_name.contains("g935")
            || low_name.contains("cloud")
            || low_name.contains("hyperx")
            || low_name.contains("kraken")
            || low_name.contains("blackshark")
            || low_name.contains("barracuda")
            || low_name.contains("jbl")
            || low_name.contains("sennheiser")
            || low_name.contains("steelseries")
            || low_name.contains("corsair")
            || low_name.contains("pulse 3d")
            || low_name.contains("inzone")
        {
            return DeviceKind::Headset;
        }
        if low_cat.contains("mouse")
            || low_name.contains("mouse")
            || low_name.contains("souris")
            || low_name.contains("mx master")
            || low_name.contains("mx anywhere")
            || low_name.contains("superlight")
            || low_name.contains("g502")
            || low_name.contains("g305")
            || low_name.contains("g703")
            || low_name.contains("deathadder")
            || low_name.contains("viper")
            || low_name.contains("basilisk")
            || low_name.contains("orochi")
            || low_name.contains("naga")
            || low_name.contains("aerox")
            || low_name.contains("rival")
        {
            return DeviceKind::Mouse;
        }
        if low_cat.contains("keyboard")
            || low_name.contains("keyboard")
            || low_name.contains("clavier")
            || low_name.contains("keychron")
            || low_name.contains("mx keys")
            || low_name.contains("g915")
            || low_name.contains("g715")
            || low_name.contains("blackwidow")
            || low_name.contains("huntsman")
            || low_name.contains("apex")
        {
            return DeviceKind::Keyboard;
        }
        DeviceKind::Generic
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WirelessDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub battery_percent: u8,
    pub is_charging: bool,
    pub is_connected: bool,
    pub source: &'static str,
}

/// Scans all supported wireless & Bluetooth battery sources:
/// 1. Windows PnP (`DEVPKEY_Bluetooth_Battery`)
/// 2. Logitech HID++ 2.0 / 2.4GHz Wireless Dongles (e.g., PRO X Wireless, G Pro Superlight)
/// 3. WinRT BLE GATT Battery Service (`0x180F`) fallback
pub fn scan_all_devices() -> Vec<WirelessDevice> {
    let mut map: HashMap<String, WirelessDevice> = HashMap::new();

    // 1. Windows PnP Bluetooth Battery property
    for dev in pnp::scan_pnp_bluetooth_devices() {
        map.insert(dev.id.clone(), dev);
    }

    // 2. Logitech HID++ 2.0 & 2.4GHz Wireless USB Dongles (Direct + Multi-slot Unifying/Bolt)
    for dev in hidpp::scan_hidpp_devices() {
        map.insert(dev.id.clone(), dev);
    }

    // 3. Multi-Brand Wireless HID (SteelSeries, Corsair, HyperX, Razer, Sony DualSense/DualShock 4)
    for dev in hid_brands::scan_brand_hid_devices() {
        let already_found_by_name = map
            .values()
            .any(|existing| existing.name.eq_ignore_ascii_case(&dev.name));
        if !already_found_by_name {
            map.insert(dev.id.clone(), dev);
        }
    }

    // 4. WinRT BLE GATT Battery Service fallback for BLE devices missing PnP battery
    for dev in ble::scan_ble_gatt_devices() {
        let already_found_by_name = map
            .values()
            .any(|existing| existing.name.eq_ignore_ascii_case(&dev.name));
        if !already_found_by_name {
            map.entry(dev.id.clone()).or_insert(dev);
        }
    }

    let mut list: Vec<WirelessDevice> = map.into_values().collect();
    // Sort: connected first, then headsets/mice/keyboards/gamepads, then phones, then alphabetically
    list.sort_by(|a, b| {
        b.is_connected
            .cmp(&a.is_connected)
            .then_with(|| kind_priority(a.kind).cmp(&kind_priority(b.kind)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    list
}

fn kind_priority(k: DeviceKind) -> u8 {
    match k {
        DeviceKind::Headset => 0,
        DeviceKind::Mouse => 1,
        DeviceKind::Keyboard => 2,
        DeviceKind::Gamepad => 3,
        DeviceKind::Generic => 4,
        DeviceKind::Phone => 5,
    }
}
