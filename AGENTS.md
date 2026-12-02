# AGENTS.md — BluePill Project Guide

## Overview
**BluePill** (`bluepill.exe` / `bluepill-linux-x64`) is a zero-bloat Windows & Linux HUD overlay written in pure Rust that displays real-time battery levels for Bluetooth and 2.4 GHz wireless peripherals.

## Strict Performance Constraints
- **RAM Footprint**: `< 5 MB` working set (actual: ~2 MB). Never introduce WebView, Electron, or heavy GUI frameworks.
- **CPU Footprint**: `0% CPU` at idle. No 60 FPS polling loop. Rendering only runs on `WM_DEVICECHANGE`, user tray interaction, or a 30-second background timer.
- **Binary Size**: `< 1.5 MB` standalone `.exe` compiled with `opt-level = "z"`, `lto = true`, `strip = true`, `panic = "abort"`.

## Build & Test Commands
- **Diagnostic CLI Mode**:
  ```powershell
  cargo run -- --diag
  ```
- **Release Build**:
  ```powershell
  cargo build --release
  ```

## Release Process
- **Changelog Required**: Every release MUST add a `## [X.Y.Z] - YYYY-MM-DD` section at the top of `CHANGELOG.md` summarizing user-facing changes (Added / Fixed / Changed). The GitHub Actions workflow (`.github/workflows/release.yml`) automatically extracts this section into the GitHub Release notes when pushing tag `vX.Y.Z`.
- **Release Checklist**: Update `version` in `Cargo.toml`, update `CHANGELOG.md`, run `cargo test` and `cargo build --release` (verify `< 1.5 MB`), commit, tag `vX.Y.Z`, and push commit + tag.

## Module Structure
- `src/bt/pnp.rs`: Reads `DEVPKEY_Bluetooth_Battery` (`{104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2`), `DEVPKEY_Device_IsConnected`, `DEVPKEY_Device_ContainerId`, and `DEVPKEY_DeviceContainer_Category`.
- `src/bt/hidio.rs`: Cross-platform timeout-bounded HID enumeration and I/O helpers (Windows `FILE_FLAG_OVERLAPPED` + `CancelIoEx`, Linux `/dev/hidraw*` + pure-Rust HID report descriptor parser + `poll()`).
- `src/bt/linux_power.rs`: Linux `/sys/class/power_supply/*` + `upower -d` (BlueZ) peripheral battery scanner.
- `src/bt/hidpp.rs`: Direct Logitech HID++ 2.0 protocol over USB 2.4GHz Lightspeed/Unifying/Bolt receivers (direct `0xFF` + parallel multi-slot `0x01..=0x06`, `0x1F20` ADC Measurement for PRO X Wireless Headset, `0x1004` Unified Battery, `0x1000` Battery Status, `0x1001` Battery Voltage, `0x0005` DeviceName/Type).
- `src/bt/hid_brands.rs`: Multi-brand 2.4GHz HID & controller battery readers (SteelSeries Arctis/Nova headsets + Aerox 3/5/9 / Prime / Rival 3 wireless mice, Corsair Void/HS70, HyperX Cloud Alpha/Flight, Razer 90-byte Feature Report `0x07`, Sony DualSense/DualShock 4).
- `src/bt/airpods.rs`: Passive WinRT BLE advertisement watcher for Apple AirPods & Beats (`0x004C` Proximity Pairing, Left/Right/Case).
- `src/bt/galaxy_buds.rs`: Cross-platform Bluetooth RFCOMM/SPP reader for Samsung Galaxy Buds (WinRT `StreamSocket` on Windows, `AF_BLUETOOTH` on Linux; CRC16-CCITT, Left/Right/Case + charging).
- `src/bt/ble.rs`: WinRT BLE GATT Battery Service (`0x180F` / Characteristic `0x2A19`) fallback.
- `src/ui/renderer.rs`: Pure-Rust DPI/resolution-scaled sub-pixel SDF vector graphics rasterizer (vertical pill / circular single-item shape, hover device tooltip with G/D/B breakdown, live opacity slider, Linux dark-glass settings panel, animated charging shimmer + lightning bolt).
- `src/ui/windows.rs` & `src/ui/linux/`: OS-native overlay frontends (Windows `UpdateLayeredWindow`; Linux Wayland `zwlr_layer_shell_v1` + automatic X11 `x11rb` fallback).
- `src/tray.rs`: In-memory 16x16 HICON generator, per-monitor DPI/resolution enumeration, and persistent Win32 popup menu with per-device checkboxes, opacity slider trigger, multi-monitor switcher, and update checker.
- `src/updater.rs`: Zero-dependency GitHub Releases update checker using native `WinHttp`.
- `src/config.rs`: Zero-dependency `config.toml` parser/serializer (including `opacity`) and autostart helper (Windows `HKCU\...\Run` / Linux `~/.config/autostart/bluepill.desktop`).
- `packaging/linux/99-bluepill.rules`: udev rules granting non-root `/dev/hidraw*` access on Linux.
