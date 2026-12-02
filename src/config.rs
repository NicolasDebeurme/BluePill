use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayPosition {
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Always,
    HideFullscreen,
    LowBatteryOnly,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub visible: bool,
    pub position: OverlayPosition,
    pub monitor_index: usize,
    pub custom_x: i32,
    pub custom_y: i32,
    pub display_mode: DisplayMode,
    pub show_percentage: bool,
    pub show_disconnected: bool,
    pub lock_clickthrough: bool,
    pub opacity: f32,
    pub disabled_devices: HashSet<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            visible: true,
            position: OverlayPosition::TopRight,
            monitor_index: 0,
            custom_x: 100,
            custom_y: 40,
            display_mode: DisplayMode::Always,
            // Default: compact icon + circular battery ring only (no percentage text)
            show_percentage: false,
            show_disconnected: true,
            lock_clickthrough: false,
            opacity: 0.78,
            disabled_devices: HashSet::new(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        if let Ok(mut exe_path) = env::current_exe() {
            exe_path.pop();
            exe_path.push("config.toml");
            return exe_path;
        }
        PathBuf::from("config.toml")
    }

    pub fn load() -> Self {
        let mut cfg = Self::default();
        let path = Self::config_path();
        let Ok(content) = fs::read_to_string(&path) else {
            cfg.save();
            return cfg;
        };

        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim().trim_matches('"');

            match key {
                "visible" => cfg.visible = val == "true",
                "position" => {
                    cfg.position = match val {
                        "TopLeft" => OverlayPosition::TopLeft,
                        "BottomRight" => OverlayPosition::BottomRight,
                        "BottomLeft" => OverlayPosition::BottomLeft,
                        "Custom" => OverlayPosition::Custom,
                        _ => OverlayPosition::TopRight,
                    }
                }
                "monitor_index" => {
                    if let Ok(idx) = val.parse::<usize>() {
                        cfg.monitor_index = idx;
                    }
                }
                "custom_x" => {
                    if let Ok(x) = val.parse::<i32>() {
                        cfg.custom_x = x;
                    }
                }
                "custom_y" => {
                    if let Ok(y) = val.parse::<i32>() {
                        cfg.custom_y = y;
                    }
                }
                "display_mode" => {
                    cfg.display_mode = match val {
                        "HideFullscreen" => DisplayMode::HideFullscreen,
                        "LowBatteryOnly" => DisplayMode::LowBatteryOnly,
                        _ => DisplayMode::Always,
                    }
                }
                "show_percentage" => cfg.show_percentage = val == "true",
                "show_disconnected" => cfg.show_disconnected = val != "false",
                "lock_clickthrough" => cfg.lock_clickthrough = val == "true",
                "opacity" => {
                    if let Ok(op) = val.parse::<f32>() {
                        if op.is_finite() {
                            cfg.opacity = op.clamp(0.0, 1.0);
                        }
                    }
                }
                "disabled_devices" => {
                    cfg.disabled_devices.clear();
                    for item in val.split('|') {
                        let trimmed = item.trim();
                        if !trimmed.is_empty() {
                            cfg.disabled_devices.insert(trimmed.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn save(&self) {
        let pos_str = match self.position {
            OverlayPosition::TopRight => "TopRight",
            OverlayPosition::TopLeft => "TopLeft",
            OverlayPosition::BottomRight => "BottomRight",
            OverlayPosition::BottomLeft => "BottomLeft",
            OverlayPosition::Custom => "Custom",
        };
        let mode_str = match self.display_mode {
            DisplayMode::Always => "Always",
            DisplayMode::HideFullscreen => "HideFullscreen",
            DisplayMode::LowBatteryOnly => "LowBatteryOnly",
        };
        let mut disabled_vec: Vec<&str> = self.disabled_devices.iter().map(|s| s.as_str()).collect();
        disabled_vec.sort_unstable();
        let disabled_joined = disabled_vec.join("|");

        let content = format!(
            "# BluePill Configuration\n\
             visible = {}\n\
             position = \"{}\"\n\
             monitor_index = {}\n\
             custom_x = {}\n\
             custom_y = {}\n\
             display_mode = \"{}\"\n\
             show_percentage = {}\n\
             show_disconnected = {}\n\
             lock_clickthrough = {}\n\
             opacity = {:.2}\n\
             disabled_devices = \"{}\"\n",
            self.visible,
            pos_str,
            self.monitor_index,
            self.custom_x,
            self.custom_y,
            mode_str,
            self.show_percentage,
            self.show_disconnected,
            self.lock_clickthrough,
            self.opacity.clamp(0.0, 1.0),
            disabled_joined
        );

        let _ = fs::write(Self::config_path(), content);
    }

    pub fn is_device_enabled(&self, device_id: &str) -> bool {
        !self.disabled_devices.contains(device_id)
    }

    pub fn toggle_device(&mut self, device_id: &str) {
        if self.disabled_devices.contains(device_id) {
            self.disabled_devices.remove(device_id);
        } else {
            self.disabled_devices.insert(device_id.to_string());
        }
        self.save();
    }
}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0";
const APP_VALUE_NAME: &str = "BluePill\0";

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let subkey = to_wide(RUN_SUBKEY);
        let val_name = to_wide(APP_VALUE_NAME);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut data_len: u32 = 0;
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            None,
            None,
            Some(&mut data_len),
        )
        .is_ok()
            && data_len > 0;
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_autostart(enable: bool) {
    unsafe {
        let subkey = to_wide(RUN_SUBKEY);
        let val_name = to_wide(APP_VALUE_NAME);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return;
        }

        if enable {
            if let Ok(exe) = env::current_exe() {
                let cmd = format!("\"{}\"\0", exe.display());
                let wide = to_wide(&cmd);
                let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let _ = RegSetValueExW(
                    hkey,
                    PCWSTR(val_name.as_ptr()),
                    0,
                    REG_SZ,
                    Some(bytes),
                );
            }
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
        }
        let _ = RegCloseKey(hkey);
    }
}
