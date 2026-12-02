//! Linux native peripheral battery readers:
//! 1. `/sys/class/power_supply/*` — kernel-exposed peripheral batteries (Logitech HID++ kernel
//!    driver, Xbox/PlayStation controllers, BLE HID mice/keyboards, Wacom tablets, etc.).
//! 2. `upower -d` (optional fallback) — BlueZ `org.bluez.Battery1` headphones, earbuds, and BT
//!    peripherals that BlueZ publishes through UPower rather than sysfs `power_supply`.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use super::{DeviceKind, WirelessDevice};

/// Scans Linux peripheral batteries from sysfs `/sys/class/power_supply` and UPower.
pub fn scan_linux_batteries(verbose: bool) -> (Vec<WirelessDevice>, Vec<String>) {
    let mut map: HashMap<String, WirelessDevice> = HashMap::new();
    let mut log = Vec::new();

    scan_sysfs_power_supply(&mut map, verbose, &mut log);
    scan_upower(&mut map, verbose, &mut log);

    (map.into_values().collect(), log)
}

fn scan_sysfs_power_supply(
    map: &mut HashMap<String, WirelessDevice>,
    verbose: bool,
    log: &mut Vec<String>,
) {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return;
    };

    for entry in entries.flatten() {
        let dir = entry.path();
        let dir_name = entry.file_name().to_string_lossy().into_owned();

        let ps_type = read_trimmed(&dir.join("type")).unwrap_or_default();
        if ps_type.eq_ignore_ascii_case("Mains") || ps_type.eq_ignore_ascii_case("USB") {
            continue;
        }

        // Only keep peripheral devices (`scope == "Device"`), skipping internal laptop batteries
        let scope = read_trimmed(&dir.join("scope")).unwrap_or_default();
        let is_internal_name = dir_name.starts_with("BAT")
            || dir_name.starts_with("CMB")
            || dir_name.starts_with("AC")
            || dir_name.starts_with("ADP")
            || dir_name.starts_with("ucsi-");
        if scope.eq_ignore_ascii_case("System") || (scope.is_empty() && is_internal_name) {
            continue;
        }

        let Some(cap_str) = read_trimmed(&dir.join("capacity")) else {
            continue;
        };
        let Ok(pct) = cap_str.parse::<u8>() else {
            continue;
        };
        if pct > 100 {
            continue;
        }

        let status = read_trimmed(&dir.join("status")).unwrap_or_default();
        let is_charging = status.eq_ignore_ascii_case("Charging");
        let online = read_trimmed(&dir.join("online")).as_deref() != Some("0");
        let present = read_trimmed(&dir.join("present")).as_deref() != Some("0");
        let is_connected = online && present && !status.eq_ignore_ascii_case("Unknown");

        let name = read_trimmed(&dir.join("model_name"))
            .filter(|s| !s.is_empty())
            .or_else(|| read_parent_hid_name(&dir.join("device")))
            .unwrap_or_else(|| clean_sysfs_name(&dir_name));

        let kind = DeviceKind::from_name_and_category(&name, "");
        let id = format!("sysfs:{}", dir_name);

        if verbose {
            log.push(format!(
                "sysfs {}: \"{}\" {}% status={} scope={}",
                dir_name, name, pct, status, scope
            ));
        }

        map.insert(
            id.clone(),
            WirelessDevice {
                id,
                name,
                kind,
                battery_percent: pct,
                is_charging,
                is_connected,
                details: None,
                source: "Linux power_supply",
            },
        );
    }
}

fn read_parent_hid_name(dev_path: &Path) -> Option<String> {
    let uevent = fs::read_to_string(dev_path.join("uevent")).ok()?;
    for line in uevent.lines() {
        if let Some(val) = line.strip_prefix("HID_NAME=") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    read_trimmed(&dev_path.join("name")).filter(|s| !s.is_empty())
}

fn clean_sysfs_name(raw: &str) -> String {
    raw.trim_start_matches("hidpp_battery_")
        .trim_start_matches("sony_controller_battery_")
        .trim_start_matches("ps-controller-battery-")
        .replace(['_', '-'], " ")
        .trim()
        .to_string()
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

/// Parses `upower -d` to capture BlueZ Bluetooth headsets/earbuds/mice/keyboards exposed via UPower.
fn scan_upower(
    map: &mut HashMap<String, WirelessDevice>,
    verbose: bool,
    log: &mut Vec<String>,
) {
    let Ok(output) = Command::new("upower").arg("-d").output() else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let text = String::from_utf8_lossy(&output.stdout);

    for block in text.split("\nDevice: ") {
        let Some(first_line) = block.lines().next() else {
            continue;
        };
        let dev_path = first_line.trim().trim_start_matches("Device: ");
        // Skip AC adapters, laptop batteries, DisplayDevice
        if dev_path.contains("line_power")
            || dev_path.contains("DisplayDevice")
            || dev_path.contains("battery_BAT")
            || dev_path.contains("battery_CMB")
        {
            continue;
        }

        let mut model = String::new();
        let mut kind_hint = String::new();
        let mut pct_opt: Option<u8> = None;
        let mut charging = false;
        let mut is_power_supply = false;

        for line in block.lines().skip(1) {
            let t = line.trim();
            if let Some(v) = t.strip_prefix("model:") {
                model = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("percentage:") {
                let num = v.trim().trim_end_matches('%').trim();
                if let Ok(f) = num.parse::<f32>() {
                    if (0.0..=100.0).contains(&f) {
                        pct_opt = Some(f.round() as u8);
                    }
                }
            } else if let Some(v) = t.strip_prefix("state:") {
                charging = v.trim().eq_ignore_ascii_case("charging");
            } else if let Some(v) = t.strip_prefix("power supply:") {
                is_power_supply = v.trim().eq_ignore_ascii_case("yes");
            } else if matches!(
                t,
                "headset" | "headphones" | "mouse" | "keyboard" | "gaming-input" | "phone"
            ) {
                kind_hint = t.to_string();
            }
        }

        // Skip system power supplies (internal laptop batteries)
        if is_power_supply {
            continue;
        }
        let Some(pct) = pct_opt else {
            continue;
        };
        if model.is_empty() {
            continue;
        }

        if verbose {
            log.push(format!(
                "UPower {}: \"{}\" ({}) {}% chg={}",
                dev_path, model, kind_hint, pct, charging
            ));
        }

        // Don't duplicate a device already discovered in sysfs
        if map
            .values()
            .any(|e| e.name.eq_ignore_ascii_case(&model))
        {
            continue;
        }

        let kind = DeviceKind::from_name_and_category(&model, &kind_hint);
        let id = format!("upower:{}", dev_path);
        map.insert(
            id.clone(),
            WirelessDevice {
                id,
                name: model,
                kind,
                battery_percent: pct,
                is_charging: charging,
                is_connected: true,
                details: None,
                source: "Linux UPower / BlueZ",
            },
        );
    }
}
