# AGENTS.md — BluePill Project Guide

## Overview
**BluePill** (`bluepill.exe`) is a zero-bloat Windows HUD overlay written in pure Rust (`windows` crate v0.58) that displays real-time battery levels for Bluetooth and 2.4 GHz wireless peripherals.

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

## Module Structure
- `src/bt/pnp.rs`: Reads `DEVPKEY_Bluetooth_Battery` (`{104EA319-6EE2-4701-BD47-8DDBF425BBE5}, 2`), `DEVPKEY_Device_IsConnected`, `DEVPKEY_Device_ContainerId`, and `DEVPKEY_DeviceContainer_Category`.
- `src/bt/hidpp.rs`: Direct Logitech HID++ 2.0 protocol over USB 2.4GHz Lightspeed/Unifying receivers (`0x1F20` ADC Measurement for PRO X Wireless Headset, `0x1004` Unified Battery, `0x1000` Battery Status, `0x1001` Battery Voltage).
- `src/bt/ble.rs`: WinRT BLE GATT Battery Service (`0x180F` / Characteristic `0x2A19`) fallback.
- `src/ui/renderer.rs`: Pure-Rust sub-pixel SDF (Signed Distance Field) vector graphics rasterizer producing a 32-bit premultiplied ARGB buffer for `UpdateLayeredWindow`.
- `src/tray.rs`: In-memory 16x16 HICON generator and Win32 popup menu with per-device enable/disable checkboxes.
- `src/config.rs`: Zero-dependency `config.toml` parser/serializer and Windows `HKCU\...\Run` autostart helper.
