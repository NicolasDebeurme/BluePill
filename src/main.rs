#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

pub mod bt;
pub mod config;
#[cfg(windows)]
pub mod tray;
pub mod ui;
#[cfg(windows)]
pub mod updater;

use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--diag" || a == "-d") {
        run_diagnostics();
        return;
    }

    ui::run_overlay_app();
}

fn run_diagnostics() {
    // Windows release builds use the GUI subsystem; attach to the caller's console so
    // `bluepill.exe --diag` prints in PowerShell / CMD.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }

    println!("=========================================================");
    println!(" BluePill — Wireless & Bluetooth Battery Diagnostic Tool ");
    println!("=========================================================");
    let (devices, trace) = bt::scan_all_devices_diag();
    if devices.is_empty() {
        println!("No wireless/Bluetooth battery devices found.\n");
    } else {
        for (idx, dev) in devices.iter().enumerate() {
            let details_line = dev
                .details
                .map(|d| d.format_summary(false))
                .filter(|s| !s.is_empty())
                .map(|s| format!("\n    Details:   {}", s))
                .unwrap_or_default();
            println!(
                "[{}] {} ({})\n    ID:        {}\n    Battery:   {}%{}{}\n    Connected: {}\n    Source:    {}\n",
                idx + 1,
                dev.name,
                dev.kind.label(),
                dev.id,
                dev.battery_percent,
                if dev.is_charging { " (Charging)" } else { "" },
                details_line,
                dev.is_connected,
                dev.source
            );
        }
    }

    if !trace.is_empty() {
        println!("-------------------- Probe Details ----------------------");
        for line in trace {
            println!("{}", line);
        }
    }
}
