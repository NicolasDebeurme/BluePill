#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod bt;
pub mod config;
pub mod tray;
pub mod ui;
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
    println!("=========================================================");
    println!(" BluePill — Wireless & Bluetooth Battery Diagnostic Tool ");
    println!("=========================================================");
    let devices = bt::scan_all_devices();
    if devices.is_empty() {
        println!("No wireless/Bluetooth battery devices found.");
        return;
    }

    for (idx, dev) in devices.iter().enumerate() {
        println!(
            "[{}] {} ({})\n    ID:        {}\n    Battery:   {}%{}\n    Connected: {}\n    Source:    {}\n",
            idx + 1,
            dev.name,
            dev.kind.label(),
            dev.id,
            dev.battery_percent,
            if dev.is_charging { " (Charging)" } else { "" },
            dev.is_connected,
            dev.source
        );
    }
}
