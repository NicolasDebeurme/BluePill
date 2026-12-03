#[cfg(windows)]
pub mod airpods;
#[cfg(windows)]
pub mod ble;
pub mod galaxy_buds;
pub mod hid_brands;
pub mod hidio;
pub mod hidpp;
#[cfg(target_os = "linux")]
pub mod linux_power;
#[cfg(windows)]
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
        // Check Mouse & Keyboard before Headset so brand keywords ("steelseries", "corsair",
        // "pro x") never misclassify mice/keyboards like "SteelSeries Aerox 3" or "PRO X SUPERLIGHT".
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
            || low_name.contains("prime wireless")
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
        if low_cat.contains("audio")
            || low_cat.contains("headphone")
            || low_cat.contains("headset")
            || low_name.contains("headset")
            || low_name.contains("headphone")
            || low_name.contains("casque")
            || low_name.contains("airpods")
            || low_name.contains("beats")
            || low_name.contains("buds")
            || low_name.contains("pro x")
            || low_name.contains("wh-")
            || low_name.contains("wf-")
            || low_name.contains("linkbuds")
            || low_name.contains("bose")
            || low_name.contains("quietcomfort")
            || low_name.contains("qc35")
            || low_name.contains("qc45")
            || low_name.contains("nc700")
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
            || low_name.contains("momentum")
            || low_name.contains("jabra")
            || low_name.contains("evolve")
            || low_name.contains("soundcore")
            || low_name.contains("anker")
            || low_name.contains("nothing ear")
            || low_name.contains("ear (")
            || low_name.contains("freebuds")
            || low_name.contains("marshall")
            || low_name.contains("shokz")
            || low_name.contains("skullcandy")
            || low_name.contains("earfun")
            || low_name.contains("technics")
            || low_name.contains("beoplay")
            || low_name.contains("audio-technica")
            || low_name.contains("oneplus")
            || low_name.contains("steelseries")
            || low_name.contains("corsair")
            || low_name.contains("pulse 3d")
            || low_name.contains("inzone")
        {
            return DeviceKind::Headset;
        }
        DeviceKind::Generic
    }
}

/// Individual earbud & charging case telemetry (AirPods, Beats, Samsung Galaxy Buds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EarbudBattery {
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
    pub left_charging: bool,
    pub right_charging: bool,
    pub case_charging: bool,
}

impl EarbudBattery {
    /// Compact French summary for tray menu / tooltips / diagnostics, e.g. `G:80% D:90% B:60%`.
    pub fn format_summary(&self, with_bolt: bool) -> String {
        let mut parts = Vec::with_capacity(3);
        let bolt = if with_bolt { "⚡" } else { "" };
        if let Some(l) = self.left {
            parts.push(format!("G:{}%{}", l, if self.left_charging { bolt } else { "" }));
        }
        if let Some(r) = self.right {
            parts.push(format!("D:{}%{}", r, if self.right_charging { bolt } else { "" }));
        }
        if let Some(c) = self.case {
            parts.push(format!("B:{}%{}", c, if self.case_charging { bolt } else { "" }));
        }
        parts.join(" ")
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
    pub details: Option<EarbudBattery>,
    pub source: &'static str,
}

/// Scans all supported wireless & Bluetooth battery sources:
/// 1. Windows PnP (`DEVPKEY_Bluetooth_Battery`)
/// 2. Logitech HID++ 2.0 / 2.4GHz Wireless Dongles (direct headsets + multi-slot receivers)
/// 3. Multi-Brand Wireless HID (SteelSeries headsets & Aerox/Prime/Rival mice, Corsair, HyperX, Razer, Sony)
/// 4. Apple AirPods / Beats via passive BLE Proximity Pairing advertisements
/// 5. WinRT BLE GATT Battery Service (`0x180F`) fallback
pub fn scan_all_devices() -> Vec<WirelessDevice> {
    scan_inner(false).0
}

/// Verbose diagnostic scan used by `--diag`, returning both devices and low-level probe logs.
pub fn scan_all_devices_diag() -> (Vec<WirelessDevice>, Vec<String>) {
    scan_inner(true)
}

fn scan_inner(verbose: bool) -> (Vec<WirelessDevice>, Vec<String>) {
    let mut map: HashMap<String, WirelessDevice> = HashMap::new();
    let mut log: Vec<String> = Vec::new();

    // 1. OS-native Bluetooth & kernel peripheral battery sources
    #[cfg(windows)]
    {
        for dev in pnp::scan_pnp_bluetooth_devices() {
            map.insert(dev.id.clone(), dev);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let (linux_devs, linux_log) = linux_power::scan_linux_batteries(verbose);
        if verbose {
            log.push("-- Linux power_supply / UPower --".into());
            if linux_log.is_empty() {
                log.push("No sysfs/UPower peripheral batteries found.".into());
            } else {
                log.extend(linux_log);
            }
        }
        for dev in linux_devs {
            map.insert(dev.id.clone(), dev);
        }
    }

    // 2. Logitech HID++ 2.0 & 2.4GHz Wireless USB Dongles (Direct + Multi-slot Unifying/Bolt)
    if verbose {
        log.push("-- Logitech USB HID interfaces --".into());
        for iface in hidio::enumerate_hid_interfaces(Some(&[0x046D])) {
            log.push(format!(
                "HID {:04X}:{:04X} mi={:?} UP=0x{:04X} U=0x{:04X} out={} in={} feat={} \"{}\"",
                iface.vid,
                iface.pid,
                iface.interface_num,
                iface.usage_page,
                iface.usage,
                iface.out_len,
                iface.in_len,
                iface.feat_len,
                iface.product
            ));
        }
        let (devs, hidpp_log) = hidpp::scan_hidpp_verbose();
        log.push("-- Logitech HID++ 2.0 probe --".into());
        log.extend(hidpp_log);
        for dev in devs {
            upsert_rich_device(&mut map, dev);
        }
    } else {
        for dev in hidpp::scan_hidpp_devices() {
            upsert_rich_device(&mut map, dev);
        }
    }

    // 3. Multi-Brand Wireless HID (SteelSeries, Corsair, HyperX, Razer, Sony DualSense/DualShock 4)
    let brand_devs = if verbose {
        let (devs, brand_log) = hid_brands::scan_brand_hid_verbose();
        log.push("-- Multi-brand HID probe --".into());
        log.extend(brand_log);
        devs
    } else {
        hid_brands::scan_brand_hid_devices()
    };
    for dev in brand_devs {
        let already_found_by_name = map
            .values()
            .any(|existing| existing.name.eq_ignore_ascii_case(&dev.name));
        if !already_found_by_name {
            map.insert(dev.id.clone(), dev);
        }
    }

    // 4. Apple AirPods / Beats via BLE Proximity Pairing advertisements (Windows WinRT watcher)
    #[cfg(windows)]
    {
        let airpods_wait = if verbose { 3500 } else { 1500 };
        let airpods_devs = airpods::scan_airpods(airpods_wait);
        if verbose {
            log.push("-- AirPods / Beats BLE probe --".into());
            match airpods::latest_reading() {
                Some(r) => log.push(format!(
                    "Model: {} (0x{:04X}) | L={:?}% (chg={}) R={:?}% (chg={}) Case={:?}% (chg={})",
                    airpods::model_name(r.model),
                    r.model,
                    r.left,
                    r.left_charging,
                    r.right,
                    r.right_charging,
                    r.case,
                    r.case_charging
                )),
                None => log.push("No connected AirPods/Beats advertisement received.".into()),
            }
        }
        for dev in airpods_devs {
            upsert_rich_device(&mut map, dev);
        }
    }

    // 5. Samsung Galaxy Buds (RFCOMM SPP — exact Left / Right / Case breakdown)
    let gbuds_devs = if verbose {
        let (devs, gbuds_log) = galaxy_buds::scan_galaxy_buds_verbose();
        log.push("-- Samsung Galaxy Buds RFCOMM probe --".into());
        if gbuds_log.is_empty() {
            log.push("No connected Samsung Galaxy Buds found.".into());
        } else {
            log.extend(gbuds_log);
        }
        devs
    } else {
        galaxy_buds::scan_galaxy_buds()
    };
    for dev in gbuds_devs {
        upsert_rich_device(&mut map, dev);
    }

    // 6. WinRT BLE GATT Battery Service fallback for BLE devices missing PnP battery
    #[cfg(windows)]
    {
        for dev in ble::scan_ble_gatt_devices() {
            let already_found_by_name = map
                .values()
                .any(|existing| existing.name.eq_ignore_ascii_case(&dev.name));
            if !already_found_by_name {
                map.entry(dev.id.clone()).or_insert(dev);
            }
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
    (list, log)
}

/// Inserts a device with detailed telemetry (e.g. L/R/Case); if Windows PnP already listed the
/// same device by name without details, upgrades that entry in place to keep its stable ID.
fn upsert_rich_device(map: &mut HashMap<String, WirelessDevice>, dev: WirelessDevice) {
    if let Some(existing) = map
        .values_mut()
        .find(|e| e.name.eq_ignore_ascii_case(&dev.name))
    {
        if existing.details.is_none() || dev.details.is_some() {
            existing.battery_percent = dev.battery_percent;
            existing.is_charging = dev.is_charging;
            existing.is_connected = dev.is_connected;
            existing.details = dev.details;
            existing.source = dev.source;
        }
    } else {
        map.insert(dev.id.clone(), dev);
    }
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

#[cfg(test)]
mod tests {
    use super::DeviceKind;

    #[test]
    fn classifies_mice_and_headsets_accurately() {
        assert_eq!(
            DeviceKind::from_name_and_category("SteelSeries Aerox 3 Wireless", ""),
            DeviceKind::Mouse
        );
        assert_eq!(
            DeviceKind::from_name_and_category("PRO X SUPERLIGHT", ""),
            DeviceKind::Mouse
        );
        assert_eq!(
            DeviceKind::from_name_and_category("PRO X Wireless Gaming Headset", ""),
            DeviceKind::Headset
        );
        assert_eq!(
            DeviceKind::from_name_and_category("PRO X 2 LIGHTSPEED", ""),
            DeviceKind::Headset
        );
        assert_eq!(
            DeviceKind::from_name_and_category("AirPods Pro", ""),
            DeviceKind::Headset
        );
    }
}
