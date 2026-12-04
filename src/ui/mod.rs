pub mod renderer;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::run_overlay_app;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::gnome as linux_gnome;
#[cfg(target_os = "linux")]
pub use linux::run_overlay_app;
