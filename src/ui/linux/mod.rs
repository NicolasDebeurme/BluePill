//! Linux overlay entry point:
//! 1. Tries native Wayland `wlr-layer-shell` first when `WAYLAND_DISPLAY` is set
//!    (KDE Plasma 6, Hyprland, Sway, Cosmic, Niri, Wayfire, River, SteamOS/Bazzite desktop).
//! 2. Automatically falls back to X11 (`x11rb`) on Xorg or Wayland compositors without
//!    `zwlr_layer_shell_v1` (e.g. GNOME via XWayland).

pub mod gnome;
mod wayland;
mod x11;

use std::env;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::bt::{scan_all_devices, WirelessDevice};
use crate::config::{AppConfig, DisplayMode, OverlayPosition};
use crate::ui::renderer::linux_menu::MenuHit;

pub const POLL_INTERVAL: Duration = Duration::from_secs(30);
pub const CHARGE_ANIM_STEP_MS: i32 = 110;

pub struct LinuxAppState {
    pub config: AppConfig,
    pub all_devices: Vec<WirelessDevice>,
    pub scale: f32,
    pub is_overlay_hovered: bool,
    pub is_btn_hovered: bool,
    pub is_dragging: bool,
    pub hovered_device_idx: Option<usize>,
    pub hovered_slot_cy: i32,
    pub menu_open: bool,
    pub slider_dragging: bool,
    pub anim_phase: f32,
    pub should_quit: bool,
    scan_rx: Option<Receiver<Vec<WirelessDevice>>>,
    pub last_scan: Instant,
}

impl LinuxAppState {
    pub fn new() -> Self {
        let mut st = Self {
            config: AppConfig::load(),
            all_devices: Vec::new(),
            scale: 1.0,
            is_overlay_hovered: false,
            is_btn_hovered: false,
            is_dragging: false,
            hovered_device_idx: None,
            hovered_slot_cy: 0,
            menu_open: false,
            slider_dragging: false,
            anim_phase: 0.0,
            should_quit: false,
            scan_rx: None,
            last_scan: Instant::now() - POLL_INTERVAL,
        };
        st.trigger_scan();
        st
    }

    pub fn trigger_scan(&mut self) {
        if self.scan_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        self.last_scan = Instant::now();
        thread::spawn(move || {
            let devs = scan_all_devices();
            let _ = tx.send(devs);
        });
    }

    /// Polls background scan completion and triggers periodic 30s scans.
    /// Returns `true` if device list changed and a redraw is needed.
    pub fn tick_scans(&mut self) -> bool {
        let mut updated = false;
        if let Some(rx) = &self.scan_rx {
            if let Ok(devs) = rx.try_recv() {
                self.all_devices = devs;
                self.scan_rx = None;
                updated = true;
            }
        }
        if self.scan_rx.is_none() && self.last_scan.elapsed() >= POLL_INTERVAL {
            self.trigger_scan();
        }
        updated
    }

    pub fn visible_devices(&self) -> Vec<WirelessDevice> {
        self.all_devices
            .iter()
            .filter(|d| {
                if !self.config.is_device_enabled(&d.id) {
                    return false;
                }
                if !self.config.show_disconnected && !d.is_connected {
                    return false;
                }
                if self.config.display_mode == DisplayMode::LowBatteryOnly
                    && d.battery_percent >= 25
                {
                    return false;
                }
                true
            })
            .cloned()
            .collect()
    }

    pub fn any_visible_charging(&self) -> bool {
        self.config.visible && self.visible_devices().iter().any(|d| d.is_charging)
    }

    /// Next poll timeout in milliseconds (0% CPU idle: wakes only for scans or charging shimmer).
    pub fn next_poll_timeout_ms(&self) -> i32 {
        if self.scan_rx.is_some() {
            return 80;
        }
        if self.any_visible_charging() {
            return CHARGE_ANIM_STEP_MS;
        }
        let rem = POLL_INTERVAL.saturating_sub(self.last_scan.elapsed());
        rem.as_millis().clamp(100, 30_000) as i32
    }

    pub fn apply_menu_hit(&mut self, hit: MenuHit, save_slider: bool) -> bool {
        match hit {
            MenuHit::Slider(op) => {
                let changed = (self.config.opacity - op).abs() >= 0.004;
                self.config.opacity = op;
                if save_slider {
                    self.config.save();
                }
                changed
            }
            MenuHit::CyclePosition => {
                self.config.position = match self.config.position {
                    OverlayPosition::TopRight => OverlayPosition::TopLeft,
                    OverlayPosition::TopLeft => OverlayPosition::BottomLeft,
                    OverlayPosition::BottomLeft => OverlayPosition::BottomRight,
                    OverlayPosition::BottomRight | OverlayPosition::Custom => {
                        OverlayPosition::TopRight
                    }
                };
                self.config.save();
                true
            }
            MenuHit::TogglePercent => {
                self.config.show_percentage = !self.config.show_percentage;
                self.config.save();
                true
            }
            MenuHit::ToggleDisconnected => {
                self.config.show_disconnected = !self.config.show_disconnected;
                self.config.save();
                true
            }
            MenuHit::Refresh => {
                self.trigger_scan();
                false
            }
            MenuHit::Update => {
                thread::spawn(|| match crate::updater::run_linux_update(true) {
                    Ok(msg) => println!("{}", msg),
                    Err(err) => {
                        eprintln!("BluePill: échec de la mise à jour ({})", err);
                        gnome::notify_desktop("BluePill — Erreur de mise à jour", &err);
                    }
                });
                false
            }
            MenuHit::Quit => {
                self.should_quit = true;
                false
            }
            MenuHit::None => false,
        }
    }
}

pub fn run_overlay_app() {
    let force_x11 = env::args().any(|a| a == "--x11");
    let has_wayland = env::var_os("WAYLAND_DISPLAY").is_some();

    if !force_x11 && has_wayland {
        match wayland::run() {
            Ok(()) => return,
            Err(err) => {
                if gnome::is_gnome_desktop() {
                    gnome::auto_setup_on_gnome_launch();
                    if gnome::is_extension_enabled() {
                        println!(
                            "BluePill: extension GNOME native active (lancez avec --x11 pour forcer la fenêtre XWayland)."
                        );
                        return;
                    }
                    eprintln!(
                        "BluePill: en attente de reconnexion GNOME pour l'extension native ({}), bascule temporaire sur XWayland...",
                        err
                    );
                } else {
                    eprintln!(
                        "BluePill: Wayland layer-shell unavailable ({}), falling back to X11...",
                        err
                    );
                }
            }
        }
    }

    if let Err(err) = x11::run() {
        eprintln!("BluePill: failed to start X11 overlay: {}", err);
    }
}
