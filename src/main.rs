#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

pub mod bt;
pub mod config;
#[cfg(windows)]
pub mod tray;
pub mod ui;
pub mod updater;

use std::env;
use std::fmt::Write as _;

use bt::WirelessDevice;
use config::AppConfig;

fn attach_parent_console() {
    // Windows release builds use the GUI subsystem; attach to the caller's console so
    // `bluepill.exe --diag` / `--json` prints in PowerShell / CMD.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() {
    updater::cleanup_old_update_artifact();
    let args: Vec<String> = env::args().collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        attach_parent_console();
        print_help();
        return;
    }

    if args.iter().any(|a| a == "--diag" || a == "-d") {
        run_diagnostics();
        return;
    }

    if args.iter().any(|a| a == "--json") {
        attach_parent_console();
        let cfg = AppConfig::load();
        let devices = bt::scan_all_devices();
        println!("{}", format_json_snapshot(&devices, &cfg));
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--set") {
        let mut cfg = AppConfig::load();
        let mut changed = false;
        for pair in &args[pos + 1..] {
            if pair.starts_with('-') {
                break;
            }
            if let Some((k, v)) = pair.split_once('=') {
                changed |= cfg.apply_kv(k.trim(), v.trim());
            }
        }
        if changed {
            cfg.save();
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--toggle-device") {
        if let Some(dev_id) = args.get(pos + 1) {
            let mut cfg = AppConfig::load();
            match args.get(pos + 2).map(|s| s.as_str()) {
                Some("on") | Some("true") => {
                    cfg.disabled_devices.remove(dev_id);
                    cfg.save();
                }
                Some("off") | Some("false") => {
                    cfg.disabled_devices.insert(dev_id.clone());
                    cfg.save();
                }
                _ => cfg.toggle_device(dev_id),
            }
        }
        return;
    }

    if args.iter().any(|a| a == "--update") {
        attach_parent_console();
        #[cfg(target_os = "linux")]
        {
            let notify = args.iter().any(|a| a == "--notify");
            match updater::run_linux_update(notify) {
                Ok(msg) => println!("{}", msg),
                Err(err) => {
                    eprintln!("BluePill: échec de la mise à jour ({})", err);
                    if notify {
                        ui::linux_gnome::notify_desktop("BluePill — Erreur de mise à jour", &err);
                    }
                    std::process::exit(1);
                }
            }
        }
        #[cfg(windows)]
        {
            let relaunch = args.iter().any(|a| a == "--relaunch");
            match updater::run_windows_update(relaunch, false) {
                Ok(msg) => println!("{}", msg),
                Err(err) => {
                    eprintln!("BluePill: échec de la mise à jour ({})", err);
                    std::process::exit(1);
                }
            }
        }
        return;
    }

    #[cfg(target_os = "linux")]
    {
        if args.iter().any(|a| a == "--install-gnome") {
            let install_udev = !args.iter().any(|a| a == "--no-udev");
            run_install_gnome(install_udev);
            return;
        }
        if args.iter().any(|a| a == "--uninstall-gnome") {
            match ui::linux_gnome::uninstall_gnome_extension() {
                Ok(()) => println!("BluePill: extension GNOME désinstallée."),
                Err(err) => {
                    eprintln!("BluePill: échec de la désinstallation GNOME ({})", err);
                    std::process::exit(1);
                }
            }
            return;
        }
    }

    ui::run_overlay_app();
}

fn print_help() {
    println!(
        "BluePill — Wireless & Bluetooth Battery HUD\n\
         \n\
         Options:\n\
           --diag, -d            Diagnostic détaillé des périphériques détectés\n\
           --json                Sortie JSON des batteries et de la config\n\
           --update              Vérifie et installe la dernière version depuis GitHub\n\
           --install-gnome       (Linux) Installe l'extension native GNOME + règles udev\n\
           --uninstall-gnome     (Linux) Désinstalle l'extension native GNOME\n\
           --x11                 (Linux) Force le backend X11 / XWayland\n\
           --help, -h            Affiche cette aide"
    );
}

#[cfg(target_os = "linux")]
fn run_install_gnome(install_udev: bool) {
    match ui::linux_gnome::install_gnome_extension(install_udev) {
        Ok(outcome) => {
            println!("=========================================================");
            println!(" BluePill — Installation GNOME terminée");
            println!("=========================================================");
            println!(" Binaire     : {}", outcome.binary_path.display());
            println!(" Extension   : {}", outcome.extension_dir.display());
            println!(
                " Règles udev : {}",
                if outcome.udev_installed {
                    "installées (/etc/udev/rules.d/99-bluepill.rules)"
                } else {
                    "ignorées (optionnel : requis uniquement pour les dongles USB 2.4 GHz)"
                }
            );
            if outcome.needs_relogin {
                println!(
                    "\n Action requise (1 seule fois sous GNOME Wayland) :\n \
                     Déconnecte-toi et reconnecte-toi à ta session GNOME pour\n \
                     que la barre supérieure et la pilule flottante apparaissent."
                );
                ui::linux_gnome::notify_desktop(
                    "BluePill — Extension GNOME installée",
                    "Déconnecte-toi et reconnecte-toi une fois pour activer BluePill dans GNOME.",
                );
            } else if outcome.enabled_immediately {
                println!("\n Extension activée immédiatement !");
            }
        }
        Err(err) => {
            eprintln!("BluePill: échec de l'installation GNOME ({})", err);
            std::process::exit(1);
        }
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn format_json_snapshot(devices: &[WirelessDevice], cfg: &AppConfig) -> String {
    let mut out = String::with_capacity(512);
    let _ = write!(
        out,
        "{{\"config\":{{\"visible\":{},\"position\":{},\"custom_x\":{},\"custom_y\":{},\
         \"show_percentage\":{},\"show_disconnected\":{},\"lock_clickthrough\":{},\
         \"opacity\":{:.2},\"gnome_top_bar\":{},\"gnome_floating_pill\":{}}},\"devices\":[",
        cfg.visible,
        json_escape(cfg.position_str()),
        cfg.custom_x,
        cfg.custom_y,
        cfg.show_percentage,
        cfg.show_disconnected,
        cfg.lock_clickthrough,
        cfg.opacity.clamp(0.0, 1.0),
        cfg.gnome_top_bar,
        cfg.gnome_floating_pill,
    );

    for (i, d) in devices.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let details_json = if let Some(det) = d.details {
            let opt_num = |v: Option<u8>| match v {
                Some(n) => n.to_string(),
                None => "null".to_string(),
            };
            format!(
                "{{\"left\":{},\"right\":{},\"case\":{},\"left_charging\":{},\"right_charging\":{},\"case_charging\":{}}}",
                opt_num(det.left),
                opt_num(det.right),
                opt_num(det.case),
                det.left_charging,
                det.right_charging,
                det.case_charging,
            )
        } else {
            "null".to_string()
        };

        let _ = write!(
            out,
            "{{\"id\":{},\"name\":{},\"kind\":{},\"battery_percent\":{},\"is_charging\":{},\
             \"is_connected\":{},\"enabled\":{},\"source\":{},\"details\":{}}}",
            json_escape(&d.id),
            json_escape(&d.name),
            json_escape(d.kind.label()),
            d.battery_percent,
            d.is_charging,
            d.is_connected,
            cfg.is_device_enabled(&d.id),
            json_escape(d.source),
            details_json,
        );
    }

    out.push_str("]}");
    out
}

fn run_diagnostics() {
    attach_parent_console();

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

#[cfg(test)]
mod tests {
    use super::*;
    use bt::{DeviceKind, EarbudBattery};

    #[test]
    fn json_snapshot_escapes_and_serializes_devices() {
        let mut cfg = AppConfig::default();
        cfg.disabled_devices.insert("id\"1".to_string());
        let devs = vec![WirelessDevice {
            id: "id\"1".to_string(),
            name: "Galaxy Buds\nPro".to_string(),
            kind: DeviceKind::Headset,
            battery_percent: 82,
            is_charging: true,
            is_connected: true,
            details: Some(EarbudBattery {
                left: Some(80),
                right: Some(85),
                case: None,
                left_charging: false,
                right_charging: true,
                case_charging: false,
            }),
            source: "RFCOMM",
        }];
        let json = format_json_snapshot(&devs, &cfg);
        assert!(json.contains("\"gnome_top_bar\":true"));
        assert!(json.contains("\"gnome_floating_pill\":true"));
        assert!(json.contains("\"id\":\"id\\\"1\""));
        assert!(json.contains("\"name\":\"Galaxy Buds\\nPro\""));
        assert!(json.contains("\"enabled\":false"));
        assert!(json.contains("\"left\":80,\"right\":85,\"case\":null"));
    }
}
