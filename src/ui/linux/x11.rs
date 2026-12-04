//! Native X11 overlay backend using pure-Rust `x11rb` (`shape` + `randr`).
//!
//! Works on Xorg desktops (Linux Mint / Cinnamon, XFCE, i3, Openbox, MATE, KDE X11) and as an
//! XWayland fallback on compositors without `wlr-layer-shell`.
//! Uses a 32-bit TrueColor ARGB visual + `override_redirect` + `XShape` click-through + `poll()`.

use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as RandrExt;
use x11rb::protocol::shape::{self, ConnectionExt as ShapeExt};
use x11rb::protocol::xproto::{
    AtomEnum, ClipOrdering, ColormapAlloc, ConfigureWindowAux, ConnectionExt, CreateGCAux,
    CreateWindowAux, EventMask, ImageFormat, PropMode, Rectangle, StackMode, VisualClass, Window,
    WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperExt;

use super::LinuxAppState;
use crate::config::OverlayPosition;
use crate::ui::renderer::{self, linux_menu, Canvas};

#[derive(Clone, Copy)]
struct MonitorRect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f32,
}

fn query_monitors(conn: &RustConnection, root: Window, screen_w: u16, screen_h: u16) -> Vec<MonitorRect> {
    let mut out = Vec::new();
    if let Ok(cookie) = conn.randr_get_screen_resources_current(root) {
        if let Ok(res) = cookie.reply() {
            for &crtc in &res.crtcs {
                if let Ok(cc) = conn.randr_get_crtc_info(crtc, res.config_timestamp) {
                    if let Ok(info) = cc.reply() {
                        if info.width > 0 && info.height > 0 {
                            let w = info.width as i32;
                            let h = info.height as i32;
                            let scale = (w.min(h) as f32 / 1080.0).clamp(0.85, 3.0);
                            out.push(MonitorRect {
                                x: info.x as i32,
                                y: info.y as i32,
                                w,
                                h,
                                scale,
                            });
                        }
                    }
                }
            }
        }
    }
    if out.is_empty() {
        let w = screen_w as i32;
        let h = screen_h as i32;
        out.push(MonitorRect {
            x: 0,
            y: 0,
            w,
            h,
            scale: (w.min(h) as f32 / 1080.0).clamp(0.85, 3.0),
        });
    }
    out
}

fn find_argb_visual(screen: &x11rb::protocol::xproto::Screen) -> Option<(u8, u32)> {
    for depth in &screen.allowed_depths {
        if depth.depth == 32 {
            for vis in &depth.visuals {
                if vis.class == VisualClass::TRUE_COLOR {
                    return Some((32, vis.visual_id));
                }
            }
        }
    }
    None
}

fn create_argb_window(
    conn: &RustConnection,
    root: Window,
    depth: u8,
    visual: u32,
    colormap: u32,
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    events: EventMask,
) -> Result<(Window, u32), String> {
    let win = conn.generate_id().map_err(|e| e.to_string())?;
    let aux = CreateWindowAux::new()
        .background_pixel(0)
        .border_pixel(0)
        .colormap(colormap)
        .override_redirect(1)
        .event_mask(events);

    conn.create_window(
        depth,
        win,
        root,
        x,
        y,
        w.max(1),
        h.max(1),
        0,
        WindowClass::INPUT_OUTPUT,
        visual,
        &aux,
    )
    .map_err(|e| e.to_string())?;

    let _ = conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        b"bluepill\0BluePill\0",
    );

    // Hint window managers: dock/overlay, always on top, visible on all workspaces, skip taskbar
    if let (Ok(wt), Ok(dock), Ok(st), Ok(above), Ok(sticky), Ok(skip_tb), Ok(skip_pg)) = (
        conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE"),
        conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE_DOCK"),
        conn.intern_atom(false, b"_NET_WM_STATE"),
        conn.intern_atom(false, b"_NET_WM_STATE_ABOVE"),
        conn.intern_atom(false, b"_NET_WM_STATE_STICKY"),
        conn.intern_atom(false, b"_NET_WM_STATE_SKIP_TASKBAR"),
        conn.intern_atom(false, b"_NET_WM_STATE_SKIP_PAGER"),
    ) {
        if let (Ok(wt), Ok(dock), Ok(st), Ok(above), Ok(sticky), Ok(skip_tb), Ok(skip_pg)) = (
            wt.reply(),
            dock.reply(),
            st.reply(),
            above.reply(),
            sticky.reply(),
            skip_tb.reply(),
            skip_pg.reply(),
        ) {
            let _ = conn.change_property32(
                PropMode::REPLACE,
                win,
                wt.atom,
                AtomEnum::ATOM,
                &[dock.atom],
            );
            let _ = conn.change_property32(
                PropMode::REPLACE,
                win,
                st.atom,
                AtomEnum::ATOM,
                &[above.atom, sticky.atom, skip_tb.atom, skip_pg.atom],
            );
        }
    }

    let gc = conn.generate_id().map_err(|e| e.to_string())?;
    conn.create_gc(gc, win, &CreateGCAux::new())
        .map_err(|e| e.to_string())?;

    Ok((win, gc))
}

fn blit_canvas(conn: &RustConnection, win: Window, gc: u32, depth: u8, canvas: &Canvas) {
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(canvas.pixels.as_ptr() as *const u8, canvas.pixels.len() * 4)
    };
    let _ = conn.put_image(
        ImageFormat::Z_PIXMAP,
        win,
        gc,
        canvas.width as u16,
        canvas.height as u16,
        0,
        0,
        0,
        depth,
        bytes,
    );
}

fn active_monitor(monitors: &[MonitorRect], idx: usize) -> MonitorRect {
    monitors[idx.min(monitors.len().saturating_sub(1))]
}

fn compute_pill_pos(state: &LinuxAppState, mon: MonitorRect, w: i32, h: i32) -> (i32, i32) {
    let margin = (14.0 * mon.scale).round() as i32;
    let (rx, ry) = match state.config.position {
        OverlayPosition::TopRight => (mon.x + mon.w - w - margin, mon.y + margin),
        OverlayPosition::TopLeft => (mon.x + margin, mon.y + margin),
        OverlayPosition::BottomRight => (mon.x + mon.w - w - margin, mon.y + mon.h - h - margin),
        OverlayPosition::BottomLeft => (mon.x + margin, mon.y + mon.h - h - margin),
        OverlayPosition::Custom => (state.config.custom_x, state.config.custom_y),
    };
    let x = rx.clamp(mon.x, (mon.x + mon.w - w).max(mon.x));
    let y = ry.clamp(mon.y, (mon.y + mon.h - h).max(mon.y));
    (x, y)
}

pub fn run() -> Result<(), String> {
    let (conn, screen_num) = RustConnection::connect(None).map_err(|e| e.to_string())?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    let (depth, visual) =
        find_argb_visual(screen).ok_or_else(|| "no 32-bit ARGB TrueColor visual".to_string())?;

    let colormap = conn.generate_id().map_err(|e| e.to_string())?;
    conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)
        .map_err(|e| e.to_string())?;

    let mut monitors = query_monitors(&conn, root, screen.width_in_pixels, screen.height_in_pixels);
    let mut state = LinuxAppState::new();
    state.scale = active_monitor(&monitors, state.config.monitor_index).scale;

    let pill_events = EventMask::EXPOSURE
        | EventMask::ENTER_WINDOW
        | EventMask::LEAVE_WINDOW
        | EventMask::POINTER_MOTION
        | EventMask::BUTTON_PRESS
        | EventMask::BUTTON_RELEASE;
    let (win_pill, gc_pill) = create_argb_window(
        &conn,
        root,
        depth,
        visual,
        colormap,
        0,
        0,
        44,
        60,
        pill_events,
    )?;

    let (win_tip, gc_tip) = create_argb_window(
        &conn,
        root,
        depth,
        visual,
        colormap,
        0,
        0,
        120,
        34,
        EventMask::EXPOSURE,
    )?;
    // Tooltip is always 100% click-through via XShape empty input mask
    let _ = conn.shape_rectangles(
        shape::SO::SET,
        shape::SK::INPUT,
        ClipOrdering::UNSORTED,
        win_tip,
        0,
        0,
        &[],
    );

    let menu_events = EventMask::EXPOSURE
        | EventMask::BUTTON_PRESS
        | EventMask::BUTTON_RELEASE
        | EventMask::POINTER_MOTION
        | EventMask::LEAVE_WINDOW;
    let (win_menu, gc_menu) = create_argb_window(
        &conn,
        root,
        depth,
        visual,
        colormap,
        0,
        0,
        linux_menu::MENU_W as u16,
        linux_menu::MENU_H as u16,
        menu_events,
    )?;

    let mut pill_x = 0i32;
    let mut pill_y = 0i32;
    let mut pill_w = 44i32;
    let mut pill_h = 60i32;
    let mut drag_start_root = (0i32, 0i32);
    let mut drag_start_win = (0i32, 0i32);
    let mut has_dragged = false;
    let mut pill_mapped = false;
    let mut tip_mapped = false;
    let mut menu_mapped = false;

    let mut dirty_pill = true;
    let mut dirty_tip = false;
    let mut dirty_menu = false;
    let mut last_anim_tick = Instant::now();

    while !state.should_quit {
        if state.tick_scans() {
            monitors = query_monitors(&conn, root, screen.width_in_pixels, screen.height_in_pixels);
            dirty_pill = true;
            if state.hovered_device_idx.is_some() {
                dirty_tip = true;
            }
        }

        if state.any_visible_charging()
            && last_anim_tick.elapsed() >= Duration::from_millis(110)
        {
            last_anim_tick = Instant::now();
            state.anim_phase = (state.anim_phase + 0.045) % 1.0;
            dirty_pill = true;
        }

        if dirty_pill {
            dirty_pill = false;
            let mon = active_monitor(&monitors, state.config.monitor_index);
            state.scale = mon.scale;
            let vis = state.visible_devices();
            let mut canvas = renderer::render_pill_overlay(
                &vis,
                state.config.show_percentage,
                state.is_overlay_hovered,
                state.is_btn_hovered,
                state.is_dragging,
                state.anim_phase,
                state.scale,
            );
            canvas.apply_opacity(state.config.opacity);
            pill_w = canvas.width;
            pill_h = canvas.height;
            let (px, py) = compute_pill_pos(&state, mon, pill_w, pill_h);
            pill_x = px;
            pill_y = py;

            let _ = conn.configure_window(
                win_pill,
                &ConfigureWindowAux::new()
                    .x(pill_x)
                    .y(pill_y)
                    .width(pill_w as u32)
                    .height(pill_h as u32)
                    .stack_mode(StackMode::ABOVE),
            );
            if state.config.lock_clickthrough {
                let _ = conn.shape_rectangles(
                    shape::SO::SET,
                    shape::SK::INPUT,
                    ClipOrdering::UNSORTED,
                    win_pill,
                    0,
                    0,
                    &[],
                );
            } else {
                let rect = Rectangle {
                    x: 0,
                    y: 0,
                    width: pill_w as u16,
                    height: pill_h as u16,
                };
                let _ = conn.shape_rectangles(
                    shape::SO::SET,
                    shape::SK::INPUT,
                    ClipOrdering::UNSORTED,
                    win_pill,
                    0,
                    0,
                    &[rect],
                );
            }
            if !pill_mapped {
                let _ = conn.map_window(win_pill);
                pill_mapped = true;
            }
            blit_canvas(&conn, win_pill, gc_pill, depth, &canvas);
        }

        if dirty_tip {
            dirty_tip = false;
            let dev_opt = if state.menu_open || state.is_dragging {
                None
            } else {
                state
                    .hovered_device_idx
                    .and_then(|i| state.visible_devices().get(i).cloned())
            };
            if let Some(dev) = dev_opt {
                let mon = active_monitor(&monitors, state.config.monitor_index);
                let canvas = renderer::render_device_tooltip(&dev, state.scale);
                let gap = (6.0 * state.scale).round() as i32;
                let place_left = (pill_x + pill_w / 2) > (mon.x + mon.w / 2);
                let tx = if place_left {
                    pill_x - canvas.width - gap
                } else {
                    pill_x + pill_w + gap
                };
                let ty = (pill_y + state.hovered_slot_cy - canvas.height / 2)
                    .clamp(mon.y, (mon.y + mon.h - canvas.height).max(mon.y));
                let _ = conn.configure_window(
                    win_tip,
                    &ConfigureWindowAux::new()
                        .x(tx)
                        .y(ty)
                        .width(canvas.width as u32)
                        .height(canvas.height as u32),
                );
                if !tip_mapped {
                    let _ = conn.map_window(win_tip);
                    tip_mapped = true;
                }
                blit_canvas(&conn, win_tip, gc_tip, depth, &canvas);
            } else if tip_mapped {
                let _ = conn.unmap_window(win_tip);
                tip_mapped = false;
            }
        }

        if dirty_menu {
            dirty_menu = false;
            if state.menu_open {
                let mon = active_monitor(&monitors, state.config.monitor_index);
                let canvas = linux_menu::render_settings_panel(
                    &state.config,
                    state.slider_dragging,
                    state.scale,
                );
                let gap = (8.0 * state.scale).round() as i32;
                let place_left = (pill_x + pill_w / 2) > (mon.x + mon.w / 2);
                let mx = if place_left {
                    pill_x - canvas.width - gap
                } else {
                    pill_x + pill_w + gap
                }
                .clamp(mon.x + 4, (mon.x + mon.w - canvas.width - 4).max(mon.x + 4));
                let my = pill_y.clamp(mon.y + 4, (mon.y + mon.h - canvas.height - 4).max(mon.y + 4));
                let _ = conn.configure_window(
                    win_menu,
                    &ConfigureWindowAux::new()
                        .x(mx)
                        .y(my)
                        .width(canvas.width as u32)
                        .height(canvas.height as u32),
                );
                if !menu_mapped {
                    let _ = conn.map_window(win_menu);
                    menu_mapped = true;
                }
                blit_canvas(&conn, win_menu, gc_menu, depth, &canvas);
            } else if menu_mapped {
                let _ = conn.unmap_window(win_menu);
                menu_mapped = false;
            }
        }

        let _ = conn.flush();

        // Drain all queued X11 events, then sleep in kernel poll() (0% CPU at idle)
        let mut had_event = false;
        while let Ok(Some(ev)) = conn.poll_for_event() {
            had_event = true;
            match ev {
                Event::Expose(e) => {
                    if e.window == win_pill {
                        dirty_pill = true;
                    } else if e.window == win_tip && tip_mapped {
                        dirty_tip = true;
                    } else if e.window == win_menu && menu_mapped {
                        dirty_menu = true;
                    }
                }
                Event::EnterNotify(e) if e.event == win_pill => {
                    state.is_overlay_hovered = true;
                    dirty_pill = true;
                }
                Event::LeaveNotify(e) => {
                    if e.event == win_pill && !state.is_dragging {
                        state.is_overlay_hovered = false;
                        state.is_btn_hovered = false;
                        state.hovered_device_idx = None;
                        dirty_pill = true;
                        dirty_tip = true;
                    } else if e.event == win_menu && state.slider_dragging {
                        state.slider_dragging = false;
                        state.config.save();
                        dirty_menu = true;
                    }
                }
                Event::MotionNotify(e) => {
                    if e.event == win_pill {
                        if state.is_dragging {
                            let dx = e.root_x as i32 - drag_start_root.0;
                            let dy = e.root_y as i32 - drag_start_root.1;
                            if !has_dragged && (dx.abs() + dy.abs() > 4) {
                                has_dragged = true;
                            }
                            if has_dragged {
                                let nx = drag_start_win.0 + dx;
                                let ny = drag_start_win.1 + dy;
                                state.config.position = OverlayPosition::Custom;
                                state.config.custom_x = nx;
                                state.config.custom_y = ny;
                                // Detect which monitor the pill center is on so scale updates live
                                let cx = nx + pill_w / 2;
                                let cy = ny + pill_h / 2;
                                if let Some((idx, m)) = monitors.iter().enumerate().find(|(_, m)| {
                                    cx >= m.x && cx < m.x + m.w && cy >= m.y && cy < m.y + m.h
                                }) {
                                    state.config.monitor_index = idx;
                                    state.scale = m.scale;
                                }
                                dirty_pill = true;
                            }
                        } else {
                            let lx = e.event_x as i32;
                            let ly = e.event_y as i32;
                            let vis_count = state.visible_devices().len();
                            let hit = renderer::hit_test_device_slot(
                                lx,
                                ly,
                                vis_count,
                                state.config.show_percentage,
                                state.scale,
                            );
                            let new_idx = hit.map(|(i, _)| i);
                            let new_cy = hit.map(|(_, cy)| cy).unwrap_or(0);
                            if state.hovered_device_idx != new_idx
                                || state.hovered_slot_cy != new_cy
                            {
                                state.hovered_device_idx = new_idx;
                                state.hovered_slot_cy = new_cy;
                                dirty_tip = true;
                            }
                            let (bx0, by0, bx1, by1) =
                                renderer::get_settings_button_local_rect(pill_w, pill_h, state.scale);
                            let in_btn = lx >= bx0 && lx <= bx1 && ly >= by0 && ly <= by1;
                            if state.is_btn_hovered != in_btn {
                                state.is_btn_hovered = in_btn;
                                dirty_pill = true;
                            }
                        }
                    } else if e.event == win_menu && state.slider_dragging {
                        let op = linux_menu::slider_x_to_opacity(e.event_x as i32, state.scale);
                        if state.apply_menu_hit(linux_menu::MenuHit::Slider(op), false) {
                            dirty_pill = true;
                            dirty_menu = true;
                        }
                    }
                }
                Event::ButtonPress(e) => {
                    if e.event == win_pill {
                        if e.detail == 3 {
                            // Right-click opens/closes settings panel
                            state.menu_open = !state.menu_open;
                            state.hovered_device_idx = None;
                            dirty_tip = true;
                            dirty_menu = true;
                        } else if e.detail == 1 {
                            state.is_dragging = true;
                            has_dragged = false;
                            drag_start_root = (e.root_x as i32, e.root_y as i32);
                            drag_start_win = (pill_x, pill_y);
                            state.hovered_device_idx = None;
                            dirty_tip = true;
                            dirty_pill = true;
                        }
                    } else if e.event == win_menu {
                        if e.detail == 1 {
                            let hit = linux_menu::hit_test(
                                e.event_x as i32,
                                e.event_y as i32,
                                state.scale,
                            );
                            if matches!(hit, linux_menu::MenuHit::Slider(_)) {
                                state.slider_dragging = true;
                            }
                            if state.apply_menu_hit(hit, false) {
                                dirty_pill = true;
                                dirty_menu = true;
                            }
                        } else if e.detail == 3 {
                            state.menu_open = false;
                            dirty_menu = true;
                        } else if e.detail == 4 || e.detail == 5 {
                            // Mouse wheel up/down on settings menu adjusts opacity
                            let delta = if e.detail == 4 { 0.05 } else { -0.05 };
                            let op = (state.config.opacity + delta).clamp(0.0, 1.0);
                            if state.apply_menu_hit(linux_menu::MenuHit::Slider(op), true) {
                                dirty_pill = true;
                                dirty_menu = true;
                            }
                        }
                    }
                }
                Event::ButtonRelease(e) => {
                    if e.event == win_pill && e.detail == 1 && state.is_dragging {
                        state.is_dragging = false;
                        if has_dragged {
                            state.config.save();
                        } else {
                            state.menu_open = !state.menu_open;
                            dirty_menu = true;
                        }
                        dirty_pill = true;
                    } else if e.event == win_menu && e.detail == 1 && state.slider_dragging {
                        state.slider_dragging = false;
                        state.config.save();
                        dirty_menu = true;
                    }
                }
                _ => {}
            }
        }

        if !had_event && !dirty_pill && !dirty_tip && !dirty_menu {
            let mut pfd = libc::pollfd {
                fd: conn.stream().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let timeout = state.next_poll_timeout_ms();
            unsafe {
                libc::poll(&mut pfd, 1, timeout);
            }
        }
    }

    Ok(())
}
