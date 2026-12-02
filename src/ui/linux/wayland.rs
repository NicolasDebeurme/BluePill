//! Native Wayland overlay backend using `zwlr_layer_shell_v1` (KDE Plasma 6, Hyprland, Sway,
//! Cosmic, Niri, Wayfire, River, Labwc, SteamOS/Bazzite desktop).
//!
//! Pure-Rust `wayland-client` + `memfd_create` SHM buffers + `libc::poll()` event loop (0% idle CPU).

use std::ffi::CString;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::ptr;
use std::time::{Duration, Instant};

use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

use super::LinuxAppState;
use crate::config::OverlayPosition;
use crate::ui::renderer::{self, linux_menu, Canvas};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

struct ShmBuffer {
    _fd: OwnedFd,
    pool: wl_shm_pool::WlShmPool,
    buffer: wl_buffer::WlBuffer,
}

impl ShmBuffer {
    fn from_canvas(
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<WaylandApp>,
        canvas: &Canvas,
    ) -> Result<Self, String> {
        let byte_len = canvas.pixels.len() * 4;
        let name = CString::new("bluepill-shm").map_err(|e| e.to_string())?;
        let raw_fd = unsafe { libc::syscall(libc::SYS_memfd_create, name.as_ptr(), 0u32) } as i32;
        if raw_fd < 0 {
            return Err("memfd_create failed".into());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), byte_len as libc::off_t) } != 0 {
            return Err("ftruncate failed".into());
        }

        let ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                byte_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err("mmap failed".into());
        }
        unsafe {
            ptr::copy_nonoverlapping(
                canvas.pixels.as_ptr() as *const u8,
                ptr as *mut u8,
                byte_len,
            );
            libc::munmap(ptr, byte_len);
        }

        let pool = shm.create_pool(fd.as_fd(), byte_len as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            canvas.width,
            canvas.height,
            canvas.width * 4,
            wl_shm::Format::Argb8888,
            qh,
            (),
        );
        Ok(Self {
            _fd: fd,
            pool,
            buffer,
        })
    }
}

impl Drop for ShmBuffer {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

struct LayerWin {
    surface: wl_surface::WlSurface,
    layer: zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
    buf: Option<ShmBuffer>,
    configured: bool,
    width: i32,
    height: i32,
}

impl LayerWin {
    fn destroy(self) {
        self.layer.destroy();
        self.surface.destroy();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusSurface {
    None,
    Pill,
    Menu,
}

struct WaylandApp {
    state: LinuxAppState,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    output_w: i32,
    output_h: i32,
    output_scale: i32,

    pill: Option<LayerWin>,
    tooltip: Option<LayerWin>,
    menu: Option<LayerWin>,

    focus: FocusSurface,
    pointer_x: i32,
    pointer_y: i32,
    dirty_pill: bool,
    dirty_tooltip: bool,
    dirty_menu: bool,
    last_anim_tick: Instant,
}

impl WaylandApp {
    fn recompute_scale(&mut self) {
        let dpi_scale = (self.output_scale.max(1)) as f32;
        let res_scale = if self.output_w > 0 && self.output_h > 0 {
            self.output_w.min(self.output_h) as f32 / 1080.0
        } else {
            1.0
        };
        let new_scale = dpi_scale.max(res_scale).clamp(0.85, 3.0);
        if (self.state.scale - new_scale).abs() > 0.01 {
            self.state.scale = new_scale;
            self.dirty_pill = true;
            self.dirty_tooltip = true;
            self.dirty_menu = true;
        }
    }

    fn anchor_for_position(&self) -> zwlr_layer_surface_v1::Anchor {
        use zwlr_layer_surface_v1::Anchor;
        match self.state.config.position {
            OverlayPosition::TopLeft => Anchor::Top | Anchor::Left,
            OverlayPosition::BottomRight => Anchor::Bottom | Anchor::Right,
            OverlayPosition::BottomLeft => Anchor::Bottom | Anchor::Left,
            OverlayPosition::TopRight | OverlayPosition::Custom => Anchor::Top | Anchor::Right,
        }
    }

    fn create_pill(&mut self, qh: &QueueHandle<Self>) -> Result<(), String> {
        let comp = self.compositor.as_ref().ok_or("no wl_compositor")?;
        let shell = self.layer_shell.as_ref().ok_or("no zwlr_layer_shell_v1")?;

        let surface = comp.create_surface(qh, ());
        let layer = shell.get_layer_surface(
            &surface,
            None,
            zwlr_layer_shell_v1::Layer::Overlay,
            "bluepill".into(),
            qh,
            0usize,
        );
        layer.set_anchor(self.anchor_for_position());
        let margin = (14.0 * self.state.scale).round() as i32;
        layer.set_margin(margin, margin, margin, margin);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        layer.set_size(44, 60);
        surface.commit();

        self.pill = Some(LayerWin {
            surface,
            layer,
            buf: None,
            configured: false,
            width: 44,
            height: 60,
        });
        Ok(())
    }

    fn redraw_pill(&mut self, qh: &QueueHandle<Self>) {
        let Some(shm) = self.shm.clone() else {
            return;
        };
        let Some(comp) = self.compositor.clone() else {
            return;
        };
        let anchor = self.anchor_for_position();
        let scale = self.state.scale;
        let visible = self.state.visible_devices();
        let mut canvas = renderer::render_pill_overlay(
            &visible,
            self.state.config.show_percentage,
            self.state.is_overlay_hovered,
            self.state.is_btn_hovered,
            self.state.is_dragging,
            self.state.anim_phase,
            scale,
        );
        canvas.apply_opacity(self.state.config.opacity);

        let Some(pill) = self.pill.as_mut() else {
            return;
        };
        pill.layer.set_anchor(anchor);
        let margin = (14.0 * scale).round() as i32;
        pill.layer.set_margin(margin, margin, margin, margin);

        if pill.width != canvas.width || pill.height != canvas.height {
            pill.width = canvas.width;
            pill.height = canvas.height;
            pill.layer.set_size(canvas.width as u32, canvas.height as u32);
        }

        // Click-through lock: empty input region lets all clicks pass to apps/games underneath
        let region: wl_region::WlRegion = comp.create_region(qh, ());
        if !self.state.config.lock_clickthrough {
            region.add(0, 0, canvas.width, canvas.height);
        }
        pill.surface.set_input_region(Some(&region));
        region.destroy();

        if pill.configured {
            if let Ok(shm_buf) = ShmBuffer::from_canvas(&shm, qh, &canvas) {
                pill.surface.attach(Some(&shm_buf.buffer), 0, 0);
                pill.surface.damage_buffer(0, 0, canvas.width, canvas.height);
                pill.surface.commit();
                pill.buf = Some(shm_buf);
            }
        } else {
            pill.surface.commit();
        }
    }

    fn sync_tooltip(&mut self, qh: &QueueHandle<Self>) {
        let show_dev = if self.state.menu_open {
            None
        } else {
            self.state
                .hovered_device_idx
                .and_then(|idx| self.state.visible_devices().get(idx).cloned())
        };

        let Some(dev) = show_dev else {
            if let Some(t) = self.tooltip.take() {
                t.destroy();
            }
            return;
        };

        let Some(shm) = self.shm.clone() else {
            return;
        };
        let Some(comp) = self.compositor.clone() else {
            return;
        };
        let Some(shell) = self.layer_shell.clone() else {
            return;
        };

        let scale = self.state.scale;
        let canvas = renderer::render_device_tooltip(&dev, scale);
        let anchor = self.anchor_for_position();
        let pill_w = self.pill.as_ref().map(|p| p.width).unwrap_or(44);
        let pill_h = self.pill.as_ref().map(|p| p.height).unwrap_or(60);
        let base_margin = (14.0 * scale).round() as i32;
        let side_margin = base_margin + pill_w + (6.0 * scale).round() as i32;
        let top_or_bot = match self.state.config.position {
            OverlayPosition::BottomLeft | OverlayPosition::BottomRight => {
                (base_margin + pill_h - self.state.hovered_slot_cy - canvas.height / 2).max(4)
            }
            _ => (base_margin + self.state.hovered_slot_cy - canvas.height / 2).max(4),
        };

        if self.tooltip.is_none() {
            let surface = comp.create_surface(qh, ());
            let layer = shell.get_layer_surface(
                &surface,
                None,
                zwlr_layer_shell_v1::Layer::Overlay,
                "bluepill-tip".into(),
                qh,
                1usize,
            );
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
            // Always click-through
            let empty = comp.create_region(qh, ());
            surface.set_input_region(Some(&empty));
            empty.destroy();

            self.tooltip = Some(LayerWin {
                surface,
                layer,
                buf: None,
                configured: false,
                width: canvas.width,
                height: canvas.height,
            });
        }

        if let Some(tip) = self.tooltip.as_mut() {
            tip.layer.set_anchor(anchor);
            tip.layer
                .set_margin(top_or_bot, side_margin, top_or_bot, side_margin);
            tip.layer.set_size(canvas.width as u32, canvas.height as u32);
            tip.width = canvas.width;
            tip.height = canvas.height;
            if tip.configured {
                if let Ok(shm_buf) = ShmBuffer::from_canvas(&shm, qh, &canvas) {
                    tip.surface.attach(Some(&shm_buf.buffer), 0, 0);
                    tip.surface.damage_buffer(0, 0, canvas.width, canvas.height);
                    tip.surface.commit();
                    tip.buf = Some(shm_buf);
                }
            } else {
                tip.surface.commit();
            }
        }
    }

    fn sync_menu(&mut self, qh: &QueueHandle<Self>) {
        if !self.state.menu_open {
            if let Some(m) = self.menu.take() {
                m.destroy();
            }
            return;
        }
        let Some(shm) = self.shm.clone() else {
            return;
        };
        let Some(comp) = self.compositor.clone() else {
            return;
        };
        let Some(shell) = self.layer_shell.clone() else {
            return;
        };

        let scale = self.state.scale;
        let canvas =
            linux_menu::render_settings_panel(&self.state.config, self.state.slider_dragging, scale);
        let anchor = self.anchor_for_position();
        let pill_w = self.pill.as_ref().map(|p| p.width).unwrap_or(44);
        let base_margin = (14.0 * scale).round() as i32;
        let side_margin = base_margin + pill_w + (8.0 * scale).round() as i32;

        if self.menu.is_none() {
            let surface = comp.create_surface(qh, ());
            let layer = shell.get_layer_surface(
                &surface,
                None,
                zwlr_layer_shell_v1::Layer::Overlay,
                "bluepill-menu".into(),
                qh,
                2usize,
            );
            layer.set_exclusive_zone(-1);
            layer.set_keyboard_interactivity(
                zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand,
            );
            self.menu = Some(LayerWin {
                surface,
                layer,
                buf: None,
                configured: false,
                width: canvas.width,
                height: canvas.height,
            });
        }

        if let Some(menu) = self.menu.as_mut() {
            menu.layer.set_anchor(anchor);
            menu.layer
                .set_margin(base_margin, side_margin, base_margin, side_margin);
            menu.layer.set_size(canvas.width as u32, canvas.height as u32);
            menu.width = canvas.width;
            menu.height = canvas.height;
            if menu.configured {
                if let Ok(shm_buf) = ShmBuffer::from_canvas(&shm, qh, &canvas) {
                    menu.surface.attach(Some(&shm_buf.buffer), 0, 0);
                    menu.surface.damage_buffer(0, 0, canvas.width, canvas.height);
                    menu.surface.commit();
                    menu.buf = Some(shm_buf);
                }
            } else {
                menu.surface.commit();
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor =
                        Some(registry.bind::<wl_compositor::WlCompositor, _, _>(name, version.min(4), qh, ()));
                }
                "wl_shm" => {
                    state.shm = Some(registry.bind::<wl_shm::WlShm, _, _>(name, 1, qh, ()));
                }
                "zwlr_layer_shell_v1" => {
                    state.layer_shell = Some(
                        registry.bind::<zwlr_layer_shell_v1::ZwlrLayerShellV1, _, _>(
                            name,
                            version.min(4),
                            qh,
                            (),
                        ),
                    );
                }
                "wl_seat" => {
                    state.seat =
                        Some(registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(5), qh, ()));
                }
                "wl_output" => {
                    let _ =
                        registry.bind::<wl_output::WlOutput, _, _>(name, version.min(2), qh, ());
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_compositor::WlCompositor,
        _: wl_compositor::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_shm::WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_shm_pool::WlShmPool,
        _: wl_shm_pool::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_surface::WlSurface,
        _: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_region::WlRegion, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &wl_region::WlRegion,
        _: wl_region::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwlr_layer_shell_v1::ZwlrLayerShellV1, ()> for WaylandApp {
    fn event(
        _: &mut Self,
        _: &zwlr_layer_shell_v1::ZwlrLayerShellV1,
        _: zwlr_layer_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Mode {
                flags: WEnum::Value(f),
                width,
                height,
                ..
            } if f.contains(wl_output::Mode::Current) => {
                // Keep the highest-res connected output scale as baseline if none set yet
                if state.output_w == 0 || width.min(height) > state.output_w.min(state.output_h) {
                    state.output_w = width;
                    state.output_h = height;
                    state.recompute_scale();
                }
            }
            wl_output::Event::Scale { factor } => {
                if factor > state.output_scale {
                    state.output_scale = factor;
                    state.recompute_scale();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WaylandApp {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandApp {
    fn event(
        app: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                app.pointer_x = surface_x.round() as i32;
                app.pointer_y = surface_y.round() as i32;
                if app.pill.as_ref().map(|p| p.surface == surface).unwrap_or(false) {
                    app.focus = FocusSurface::Pill;
                    app.state.is_overlay_hovered = true;
                    app.dirty_pill = true;
                    update_pill_hover(app);
                } else if app.menu.as_ref().map(|m| m.surface == surface).unwrap_or(false) {
                    app.focus = FocusSurface::Menu;
                }
            }
            wl_pointer::Event::Leave { surface, .. } => {
                if app.pill.as_ref().map(|p| p.surface == surface).unwrap_or(false) {
                    app.focus = FocusSurface::None;
                    app.state.is_overlay_hovered = false;
                    app.state.is_btn_hovered = false;
                    app.state.hovered_device_idx = None;
                    app.dirty_pill = true;
                    app.dirty_tooltip = true;
                } else if app.menu.as_ref().map(|m| m.surface == surface).unwrap_or(false) {
                    app.focus = FocusSurface::None;
                    if app.state.slider_dragging {
                        app.state.slider_dragging = false;
                        app.state.config.save();
                        app.dirty_menu = true;
                    }
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                app.pointer_x = surface_x.round() as i32;
                app.pointer_y = surface_y.round() as i32;
                match app.focus {
                    FocusSurface::Pill => update_pill_hover(app),
                    FocusSurface::Menu if app.state.slider_dragging => {
                        let op = linux_menu::slider_x_to_opacity(app.pointer_x, app.state.scale);
                        if app.state.apply_menu_hit(linux_menu::MenuHit::Slider(op), false) {
                            app.dirty_pill = true;
                            app.dirty_menu = true;
                        }
                    }
                    _ => {}
                }
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(btn_state),
                ..
            } => {
                let pressed = btn_state == wl_pointer::ButtonState::Pressed;
                match app.focus {
                    FocusSurface::Pill if pressed && (button == BTN_RIGHT || (button == BTN_LEFT && app.state.is_btn_hovered)) => {
                        app.state.menu_open = !app.state.menu_open;
                        app.state.hovered_device_idx = None;
                        app.dirty_tooltip = true;
                        app.dirty_menu = true;
                    }
                    FocusSurface::Menu if button == BTN_LEFT => {
                        if pressed {
                            let hit = linux_menu::hit_test(app.pointer_x, app.pointer_y, app.state.scale);
                            if matches!(hit, linux_menu::MenuHit::Slider(_)) {
                                app.state.slider_dragging = true;
                            }
                            if app.state.apply_menu_hit(hit, false) {
                                app.dirty_pill = true;
                                app.dirty_menu = true;
                            }
                        } else if app.state.slider_dragging {
                            app.state.slider_dragging = false;
                            app.state.config.save();
                            app.dirty_menu = true;
                        }
                    }
                    FocusSurface::Menu if pressed && button == BTN_RIGHT => {
                        app.state.menu_open = false;
                        app.dirty_menu = true;
                    }
                    _ => {}
                }
            }
            wl_pointer::Event::Axis { value, .. } if app.focus == FocusSurface::Menu => {
                let delta = if value < 0.0 { 0.05 } else { -0.05 };
                let op = (app.state.config.opacity + delta).clamp(0.0, 1.0);
                if app.state.apply_menu_hit(linux_menu::MenuHit::Slider(op), true) {
                    app.dirty_pill = true;
                    app.dirty_menu = true;
                }
            }
            _ => {}
        }
    }
}

fn update_pill_hover(app: &mut WaylandApp) {
    let Some(pill) = &app.pill else {
        return;
    };
    let scale = app.state.scale;
    let vis_count = app.state.visible_devices().len();
    let hit = renderer::hit_test_device_slot(
        app.pointer_x,
        app.pointer_y,
        vis_count,
        app.state.config.show_percentage,
        scale,
    );
    let new_idx = hit.map(|(i, _)| i);
    let new_cy = hit.map(|(_, cy)| cy).unwrap_or(0);
    if app.state.hovered_device_idx != new_idx || app.state.hovered_slot_cy != new_cy {
        app.state.hovered_device_idx = new_idx;
        app.state.hovered_slot_cy = new_cy;
        app.dirty_tooltip = true;
    }

    let (bx0, by0, bx1, by1) =
        renderer::get_settings_button_local_rect(pill.width, pill.height, scale);
    let in_btn = app.pointer_x >= bx0
        && app.pointer_x <= bx1
        && app.pointer_y >= by0
        && app.pointer_y <= by1;
    if app.state.is_btn_hovered != in_btn {
        app.state.is_btn_hovered = in_btn;
        app.dirty_pill = true;
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, usize> for WaylandApp {
    fn event(
        app: &mut Self,
        layer: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        tag: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                match *tag {
                    0 => {
                        if let Some(p) = app.pill.as_mut() {
                            p.configured = true;
                        }
                        app.dirty_pill = true;
                    }
                    1 => {
                        if let Some(t) = app.tooltip.as_mut() {
                            t.configured = true;
                        }
                        app.dirty_tooltip = true;
                    }
                    2 => {
                        if let Some(m) = app.menu.as_mut() {
                            m.configured = true;
                        }
                        app.dirty_menu = true;
                    }
                    _ => {}
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                if *tag == 0 {
                    app.state.should_quit = true;
                } else if *tag == 2 {
                    app.state.menu_open = false;
                    app.menu = None;
                }
            }
            _ => {}
        }
    }
}

pub fn run() -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("connect: {}", e))?;
    let mut queue = conn.new_event_queue::<WaylandApp>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());

    let mut app = WaylandApp {
        state: LinuxAppState::new(),
        compositor: None,
        shm: None,
        layer_shell: None,
        seat: None,
        pointer: None,
        output_w: 0,
        output_h: 0,
        output_scale: 1,
        pill: None,
        tooltip: None,
        menu: None,
        focus: FocusSurface::None,
        pointer_x: 0,
        pointer_y: 0,
        dirty_pill: true,
        dirty_tooltip: false,
        dirty_menu: false,
        last_anim_tick: Instant::now(),
    };

    // Two roundtrips so globals + wl_output modes/scales arrive before creating the surface
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;

    if app.layer_shell.is_none() {
        return Err("compositor does not advertise zwlr_layer_shell_v1".into());
    }

    app.create_pill(&qh)?;
    queue.roundtrip(&mut app).map_err(|e| e.to_string())?;

    while !app.state.should_quit {
        if app.state.tick_scans() {
            app.dirty_pill = true;
            if app.state.hovered_device_idx.is_some() {
                app.dirty_tooltip = true;
            }
        }

        if app.state.any_visible_charging()
            && app.last_anim_tick.elapsed() >= Duration::from_millis(110)
        {
            app.last_anim_tick = Instant::now();
            app.state.anim_phase = (app.state.anim_phase + 0.045) % 1.0;
            app.dirty_pill = true;
        }

        if app.dirty_pill {
            app.dirty_pill = false;
            app.redraw_pill(&qh);
        }
        if app.dirty_tooltip {
            app.dirty_tooltip = false;
            app.sync_tooltip(&qh);
        }
        if app.dirty_menu {
            app.dirty_menu = false;
            app.sync_menu(&qh);
        }

        let _ = conn.flush();
        let timeout_ms = app.state.next_poll_timeout_ms();

        // Sleep in kernel poll() until Wayland events arrive or the next timer deadline (0% CPU)
        if let Some(guard) = conn.prepare_read() {
            let mut pfd = libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if ready > 0 && (pfd.revents & libc::POLLIN) != 0 {
                let _ = guard.read();
            } else {
                drop(guard);
            }
        }
        if queue.dispatch_pending(&mut app).is_err() {
            break;
        }
    }

    Ok(())
}
