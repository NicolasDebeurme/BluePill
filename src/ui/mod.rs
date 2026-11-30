pub mod renderer;

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongW,
    GetWindowRect, KillTimer, LoadCursorW, PostQuitMessage, RegisterClassW, SetCursor, SetTimer,
    SetWindowLongW, SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage,
    UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, HWND_TOPMOST, IDC_HAND, IDC_SIZEALL,
    MSG, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WINDOW_EX_STYLE, WM_CAPTURECHANGED, WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::bt::{scan_all_devices, WirelessDevice};
use crate::config::{is_autostart_enabled, set_autostart, AppConfig, DisplayMode, OverlayPosition};
use crate::tray::{
    enumerate_monitors, get_current_cursor_point, init_tray_icon, remove_tray_icon,
    show_tray_context_menu_at, update_tray_tooltip, MonitorDesc, IDM_AUTOSTART, IDM_CLOSE_MENU,
    IDM_DEVICE_BASE, IDM_EXIT, IDM_LOCK_CLICKTHROUGH, IDM_MODE_ALWAYS, IDM_MODE_FULLSCREEN,
    IDM_MODE_LOWBAT, IDM_MONITOR_BASE, IDM_POS_BOTTOMLEFT, IDM_POS_BOTTOMRIGHT, IDM_POS_TOPLEFT,
    IDM_POS_TOPRIGHT, IDM_REFRESH, IDM_SHOW_DISCONNECTED, IDM_SHOW_PERCENT, IDM_TOGGLE_VISIBLE,
    WM_TRAYICON,
};

const TIMER_BATTERY_POLL: usize = 1;
const TIMER_DEVICE_CHANGE_DEBOUNCE: usize = 2;
const TIMER_HOVER_POLL: usize = 3;

const HTCLIENT: isize = 1;

#[derive(Clone, Copy, Default)]
struct DragSession {
    active_press: bool,
    has_dragged: bool,
    start_cursor_x: i32,
    start_cursor_y: i32,
    start_win_x: i32,
    start_win_y: i32,
}

struct AppState {
    hwnd: HWND,
    config: AppConfig,
    all_devices: Vec<WirelessDevice>,
    monitors: Vec<MonitorDesc>,
    is_overlay_hovered: bool,
    is_btn_hovered: bool,
    menu_open: bool,
    drag: DragSession,
    win_x: i32,
    win_y: i32,
    win_w: i32,
    win_h: i32,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub fn run_overlay_app() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name: Vec<u16> = "BluePillOverlayClass\0".encode_utf16().collect();
        let hcursor = LoadCursorW(None, IDC_HAND).unwrap_or_default();

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: hcursor,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let config = AppConfig::load();
        // Start 100% click-through by default! WS_EX_TRANSPARENT is only disabled when cursor hovers the small Settings/Grab button
        let ex_style =
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;

        let title: Vec<u16> = "BluePill\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            100,
            40,
            46,
            140,
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .expect("Failed to create BluePill overlay window");

        let devices = scan_all_devices();
        let monitors = enumerate_monitors();
        init_tray_icon(hwnd, &devices);

        STATE.with(|cell| {
            *cell.borrow_mut() = Some(AppState {
                hwnd,
                config,
                all_devices: devices,
                monitors,
                is_overlay_hovered: false,
                is_btn_hovered: false,
                menu_open: false,
                drag: DragSession::default(),
                win_x: 100,
                win_y: 40,
                win_w: 46,
                win_h: 140,
            });
        });

        refresh_and_redraw(false);

        // Event-driven battery check every 30 seconds + lightweight cursor hover check (60ms)
        let _ = SetTimer(hwnd, TIMER_BATTERY_POLL, 30_000, None);
        let _ = SetTimer(hwnd, TIMER_HOVER_POLL, 60, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn is_fullscreen_busy() -> bool {
    unsafe {
        if let Ok(state) = SHQueryUserNotificationState() {
            state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_BUSY
        } else {
            false
        }
    }
}

fn get_filtered_devices(state: &AppState) -> Vec<WirelessDevice> {
    state
        .all_devices
        .iter()
        .filter(|d| {
            if !state.config.is_device_enabled(&d.id) {
                return false;
            }
            if !state.config.show_disconnected && !d.is_connected {
                return false;
            }
            if state.config.display_mode == DisplayMode::LowBatteryOnly && d.battery_percent >= 25 {
                return false;
            }
            true
        })
        .cloned()
        .collect()
}

fn get_active_monitor_work_area(state: &AppState) -> RECT {
    if !state.monitors.is_empty() {
        let idx = state.config.monitor_index.min(state.monitors.len() - 1);
        return state.monitors[idx].work_rect;
    }

    unsafe {
        let mut work_area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work_area as *mut _ as *mut _),
            Default::default(),
        );
        work_area
    }
}

fn point_in_any_monitor(monitors: &[MonitorDesc], px: i32, py: i32) -> bool {
    monitors.iter().any(|m| {
        px >= m.work_rect.left
            && px <= m.work_rect.right
            && py >= m.work_rect.top
            && py <= m.work_rect.bottom
    })
}

/// Finds the monitor that contains (px, py) or is closest to (px, py)
fn find_closest_monitor_index(monitors: &[MonitorDesc], px: i32, py: i32) -> usize {
    if monitors.is_empty() {
        return 0;
    }
    let mut best_idx = 0;
    let mut best_dist: i64 = i64::MAX;

    for m in monitors {
        let r = m.work_rect;
        let dx = if px < r.left {
            (r.left - px) as i64
        } else if px > r.right {
            (px - r.right) as i64
        } else {
            0
        };
        let dy = if py < r.top {
            (r.top - py) as i64
        } else if py > r.bottom {
            (py - r.bottom) as i64
        } else {
            0
        };
        let dist = dx * dx + dy * dy;
        if dist < best_dist {
            best_dist = dist;
            best_idx = m.index;
        }
    }
    best_idx
}

/// Prevents the overlay from going half off-screen where there is no adjacent monitor,
/// while still allowing smooth dragging across adjacent multi-monitor edges!
fn clamp_to_monitors(
    mut x: i32,
    mut y: i32,
    w: i32,
    h: i32,
    monitors: &[MonitorDesc],
) -> (i32, i32, usize) {
    if monitors.is_empty() {
        return (x.max(0), y.max(0), 0);
    }

    let cx = x + w / 2;
    let cy = y + h / 2;
    let mon_idx = find_closest_monitor_index(monitors, cx, cy);
    let r = monitors[mon_idx].work_rect;

    // Only clamp an edge if that edge's midpoint is NOT inside another connected monitor
    if x < r.left && !point_in_any_monitor(monitors, x, cy) {
        x = r.left;
    }
    if x + w > r.right && !point_in_any_monitor(monitors, x + w, cy) {
        x = r.right - w;
    }
    if y < r.top && !point_in_any_monitor(monitors, cx, y) {
        y = r.top;
    }
    if y + h > r.bottom && !point_in_any_monitor(monitors, cx, y + h) {
        y = r.bottom - h;
    }

    let final_mon = find_closest_monitor_index(monitors, x + w / 2, y + h / 2);
    (x, y, final_mon)
}

fn compute_window_position(state: &AppState, width: i32, height: i32) -> (i32, i32) {
    let work_area = get_active_monitor_work_area(state);
    let margin_x = 14;
    let margin_y = 14;

    let (raw_x, raw_y) = match state.config.position {
        OverlayPosition::TopRight => (work_area.right - width - margin_x, work_area.top + margin_y),
        OverlayPosition::TopLeft => (work_area.left + margin_x, work_area.top + margin_y),
        OverlayPosition::BottomRight => (
            work_area.right - width - margin_x,
            work_area.bottom - height - margin_y,
        ),
        OverlayPosition::BottomLeft => (
            work_area.left + margin_x,
            work_area.bottom - height - margin_y,
        ),
        OverlayPosition::Custom => (state.config.custom_x, state.config.custom_y),
    };

    let (cx, cy, _) = clamp_to_monitors(raw_x, raw_y, width, height, &state.monitors);
    (cx, cy)
}

fn set_window_transparent_flag(hwnd: HWND, transparent: bool) {
    unsafe {
        let cur = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        let is_currently_transparent = (cur & WS_EX_TRANSPARENT) != WINDOW_EX_STYLE(0);
        if is_currently_transparent != transparent {
            let new_style = if transparent {
                cur | WS_EX_TRANSPARENT
            } else {
                cur & !WS_EX_TRANSPARENT
            };
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, new_style.0 as i32);
        }
    }
}

/// Snapshot of state required to render the window without holding RefCell borrow across Win32 calls
struct RenderJob {
    hwnd: HWND,
    should_hide: bool,
    visible_devices: Vec<WirelessDevice>,
    show_percentage: bool,
    is_overlay_hovered: bool,
    is_btn_hovered: bool,
    is_dragging: bool,
    wx: i32,
    wy: i32,
}

fn refresh_and_redraw(rescan: bool) {
    let new_scan = if rescan {
        Some((scan_all_devices(), enumerate_monitors()))
    } else {
        None
    };

    let job_opt: Option<RenderJob> = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;

        if let Some((devs, mons)) = new_scan {
            state.all_devices = devs;
            state.monitors = mons;
        }

        let visible_devices = get_filtered_devices(state);
        let should_hide = !state.config.visible
            || (state.config.display_mode == DisplayMode::HideFullscreen && is_fullscreen_busy())
            || (state.config.display_mode == DisplayMode::LowBatteryOnly
                && visible_devices.is_empty());

        Some(RenderJob {
            hwnd: state.hwnd,
            should_hide,
            visible_devices,
            show_percentage: state.config.show_percentage,
            is_overlay_hovered: state.is_overlay_hovered,
            is_btn_hovered: state.is_btn_hovered,
            is_dragging: state.drag.active_press,
            wx: 0,
            wy: 0,
        })
    });

    let Some(mut job) = job_opt else {
        return;
    };

    if rescan {
        STATE.with(|cell| {
            if let Ok(borrow) = cell.try_borrow() {
                if let Some(state) = borrow.as_ref() {
                    update_tray_tooltip(state.hwnd, &state.all_devices);
                }
            }
        });
    }

    unsafe {
        if job.should_hide {
            let _ = ShowWindow(job.hwnd, SW_HIDE);
            return;
        }

        let canvas = renderer::render_pill_overlay(
            &job.visible_devices,
            job.show_percentage,
            job.is_overlay_hovered,
            job.is_btn_hovered,
            job.is_dragging,
        );

        // Compute clamped position and update cached dimensions in state
        STATE.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(state) = borrow.as_mut() {
                    state.win_w = canvas.width;
                    state.win_h = canvas.height;
                    let (wx, wy) = compute_window_position(state, canvas.width, canvas.height);
                    state.win_x = wx;
                    state.win_y = wy;
                    job.wx = wx;
                    job.wy = wy;
                }
            }
        });

        let hdc_screen = windows::Win32::Graphics::Gdi::GetDC(HWND::default());
        let hdc_mem = CreateCompatibleDC(hdc_screen);

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: canvas.width,
                biHeight: -canvas.height, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        if let Ok(hbitmap) = CreateDIBSection(
            hdc_mem,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        ) {
            if !bits_ptr.is_null() {
                std::ptr::copy_nonoverlapping(
                    canvas.pixels.as_ptr(),
                    bits_ptr as *mut u32,
                    canvas.pixels.len(),
                );
                let old_bmp = SelectObject(hdc_mem, hbitmap);

                let pt_dst = POINT {
                    x: job.wx,
                    y: job.wy,
                };
                let size = SIZE {
                    cx: canvas.width,
                    cy: canvas.height,
                };
                let pt_src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };

                let _ = UpdateLayeredWindow(
                    job.hwnd,
                    hdc_screen,
                    Some(&pt_dst),
                    Some(&size),
                    hdc_mem,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );

                SelectObject(hdc_mem, old_bmp);
            }
            let _ = DeleteObject(hbitmap);
        }

        let _ = DeleteDC(hdc_mem);
        windows::Win32::Graphics::Gdi::ReleaseDC(HWND::default(), hdc_screen);

        let _ = ShowWindow(job.hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            job.hwnd,
            HWND_TOPMOST,
            job.wx,
            job.wy,
            canvas.width,
            canvas.height,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        );
    }
}

/// Checks mouse cursor position every 60ms:
/// - If cursor is inside the overlay bounding box -> reveals the small Settings/Grab button
/// - If cursor is specifically over the small Settings/Grab button -> disables WS_EX_TRANSPARENT so only that button can be clicked or dragged
/// - Everywhere else (including over the battery icons!) -> keeps WS_EX_TRANSPARENT enabled so clicks pass right through!
fn poll_hover_state() {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt).is_err() } {
        return;
    }

    let mut need_redraw = false;
    let mut toggle_transparent: Option<(HWND, bool)> = None;

    STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(state) = borrow.as_mut() else {
            return;
        };

        if state.menu_open || state.drag.active_press || !state.config.visible {
            return;
        }

        if state.config.lock_clickthrough {
            if state.is_overlay_hovered || state.is_btn_hovered {
                state.is_overlay_hovered = false;
                state.is_btn_hovered = false;
                need_redraw = true;
            }
            toggle_transparent = Some((state.hwnd, true));
            return;
        }

        let in_overlay = pt.x >= state.win_x
            && pt.x < state.win_x + state.win_w
            && pt.y >= state.win_y
            && pt.y < state.win_y + state.win_h;

        let (bx0, by0, bx1, by1) =
            renderer::get_settings_button_local_rect(state.win_w, state.win_h);
        let local_x = pt.x - state.win_x;
        let local_y = pt.y - state.win_y;
        let in_btn = in_overlay
            && local_x >= bx0
            && local_x <= bx1
            && local_y >= by0
            && local_y <= by1;

        if state.is_overlay_hovered != in_overlay || state.is_btn_hovered != in_btn {
            state.is_overlay_hovered = in_overlay;
            state.is_btn_hovered = in_btn;
            need_redraw = true;
        }

        // Click-through (transparent = true) everywhere EXCEPT when cursor is directly on the small Settings/Grab button!
        toggle_transparent = Some((state.hwnd, !in_btn));
    });

    if let Some((hwnd, transparent)) = toggle_transparent {
        set_window_transparent_flag(hwnd, transparent);
    }

    if need_redraw {
        refresh_and_redraw(false);
    }
}

/// Safely opens the context menu and keeps it open when toggling settings until the user clicks outside, presses Esc, or clicks "Fermer".
fn open_popup_menu(hwnd: HWND) {
    let can_open = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(state) = borrow.as_mut() else {
            return false;
        };
        if state.menu_open {
            return false;
        }
        state.menu_open = true;
        state.monitors = enumerate_monitors();
        true
    });

    if !can_open {
        return;
    }

    let anchor_pt = get_current_cursor_point();

    // Persistent settings loop: stays open at `anchor_pt` as long as user toggles settings!
    loop {
        let snapshot = STATE.with(|cell| {
            let Ok(borrow) = cell.try_borrow() else {
                return None;
            };
            let state = borrow.as_ref()?;
            Some((
                state.config.clone(),
                state.all_devices.clone(),
                state.monitors.clone(),
            ))
        });

        let Some((cfg_snapshot, devs_snapshot, mons_snapshot)) = snapshot else {
            break;
        };

        let cmd = show_tray_context_menu_at(
            hwnd,
            &cfg_snapshot,
            &devs_snapshot,
            &mons_snapshot,
            anchor_pt,
        );

        // Close if user clicked outside (0), pressed Esc, or clicked "Fermer les paramètres"
        if cmd == 0 || cmd == IDM_CLOSE_MENU {
            break;
        }

        handle_tray_command(cmd);

        if cmd == IDM_EXIT {
            break;
        }
    }

    STATE.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            if let Some(state) = borrow.as_mut() {
                state.menu_open = false;
            }
        }
    });

    poll_hover_state();
}

fn handle_tray_command(cmd: usize) {
    if cmd == 0 {
        return;
    }

    let mut need_rescan = false;
    let mut should_quit = false;

    STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(state) = borrow.as_mut() else {
            return;
        };

        match cmd {
            IDM_TOGGLE_VISIBLE => {
                state.config.visible = !state.config.visible;
                state.config.save();
            }
            IDM_LOCK_CLICKTHROUGH => {
                state.config.lock_clickthrough = !state.config.lock_clickthrough;
                if state.config.lock_clickthrough {
                    state.is_overlay_hovered = false;
                    state.is_btn_hovered = false;
                    set_window_transparent_flag(state.hwnd, true);
                }
                state.config.save();
            }
            IDM_POS_TOPRIGHT => {
                state.config.position = OverlayPosition::TopRight;
                state.config.save();
            }
            IDM_POS_TOPLEFT => {
                state.config.position = OverlayPosition::TopLeft;
                state.config.save();
            }
            IDM_POS_BOTTOMRIGHT => {
                state.config.position = OverlayPosition::BottomRight;
                state.config.save();
            }
            IDM_POS_BOTTOMLEFT => {
                state.config.position = OverlayPosition::BottomLeft;
                state.config.save();
            }
            IDM_MODE_ALWAYS => {
                state.config.display_mode = DisplayMode::Always;
                state.config.save();
            }
            IDM_MODE_FULLSCREEN => {
                state.config.display_mode = DisplayMode::HideFullscreen;
                state.config.save();
            }
            IDM_MODE_LOWBAT => {
                state.config.display_mode = DisplayMode::LowBatteryOnly;
                state.config.save();
            }
            IDM_SHOW_PERCENT => {
                state.config.show_percentage = !state.config.show_percentage;
                state.config.save();
            }
            IDM_SHOW_DISCONNECTED => {
                state.config.show_disconnected = !state.config.show_disconnected;
                state.config.save();
            }
            IDM_AUTOSTART => {
                let cur = is_autostart_enabled();
                set_autostart(!cur);
            }
            IDM_REFRESH => {
                need_rescan = true;
            }
            IDM_EXIT => {
                should_quit = true;
            }
            id if id >= IDM_DEVICE_BASE && id < IDM_DEVICE_BASE + 100 => {
                let idx = id - IDM_DEVICE_BASE;
                if let Some(dev) = state.all_devices.get(idx) {
                    let dev_id = dev.id.clone();
                    state.config.toggle_device(&dev_id);
                }
            }
            id if id >= IDM_MONITOR_BASE && id < IDM_MONITOR_BASE + 32 => {
                let new_mon = id - IDM_MONITOR_BASE;
                if new_mon < state.monitors.len() {
                    state.config.monitor_index = new_mon;
                    if state.config.position == OverlayPosition::Custom {
                        state.config.position = OverlayPosition::TopRight;
                    }
                    state.config.save();
                }
            }
            _ => {}
        }
    });

    if should_quit {
        STATE.with(|cell| {
            if let Ok(borrow) = cell.try_borrow() {
                if let Some(state) = borrow.as_ref() {
                    remove_tray_icon(state.hwnd);
                }
            }
        });
        unsafe {
            PostQuitMessage(0);
        }
        return;
    }

    refresh_and_redraw(need_rescan);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_HOVER_POLL {
                poll_hover_state();
            } else if wparam.0 == TIMER_BATTERY_POLL || wparam.0 == TIMER_DEVICE_CHANGE_DEBOUNCE {
                if wparam.0 == TIMER_DEVICE_CHANGE_DEBOUNCE {
                    let _ = KillTimer(hwnd, TIMER_DEVICE_CHANGE_DEBOUNCE);
                }
                refresh_and_redraw(true);
            }
            LRESULT(0)
        }
        WM_DEVICECHANGE | WM_DISPLAYCHANGE => {
            let _ = SetTimer(hwnd, TIMER_DEVICE_CHANGE_DEBOUNCE, 1200, None);
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTCLIENT),
        WM_LBUTTONDOWN => {
            // Left button pressed on the small Settings/Grab button:
            // Start tracking to distinguish a simple click (opens settings) from a drag (moves overlay)
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                STATE.with(|cell| {
                    if let Ok(mut borrow) = cell.try_borrow_mut() {
                        if let Some(state) = borrow.as_mut() {
                            let mut rect = RECT::default();
                            if GetWindowRect(hwnd, &mut rect).is_ok() {
                                state.win_x = rect.left;
                                state.win_y = rect.top;
                            }
                            state.drag = DragSession {
                                active_press: true,
                                has_dragged: false,
                                start_cursor_x: pt.x,
                                start_cursor_y: pt.y,
                                start_win_x: state.win_x,
                                start_win_y: state.win_y,
                            };
                        }
                    }
                });
                SetCapture(hwnd);
                if let Ok(hcur) = LoadCursorW(None, IDC_SIZEALL) {
                    let _ = SetCursor(hcur);
                }
                refresh_and_redraw(false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let mut move_target: Option<(i32, i32, i32, i32)> = None;
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                STATE.with(|cell| {
                    if let Ok(mut borrow) = cell.try_borrow_mut() {
                        if let Some(state) = borrow.as_mut() {
                            if state.drag.active_press {
                                let dx = pt.x - state.drag.start_cursor_x;
                                let dy = pt.y - state.drag.start_cursor_y;
                                if !state.drag.has_dragged && (dx.abs() + dy.abs() > 4) {
                                    state.drag.has_dragged = true;
                                }
                                if state.drag.has_dragged {
                                    let raw_x = state.drag.start_win_x + dx;
                                    let raw_y = state.drag.start_win_y + dy;
                                    let (cx, cy, mon_idx) = clamp_to_monitors(
                                        raw_x,
                                        raw_y,
                                        state.win_w,
                                        state.win_h,
                                        &state.monitors,
                                    );
                                    state.win_x = cx;
                                    state.win_y = cy;
                                    state.config.position = OverlayPosition::Custom;
                                    state.config.custom_x = cx;
                                    state.config.custom_y = cy;
                                    state.config.monitor_index = mon_idx;
                                    move_target = Some((cx, cy, state.win_w, state.win_h));
                                }
                            }
                        }
                    }
                });
            }

            if let Some((cx, cy, w, h)) = move_target {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    cx,
                    cy,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let mut open_settings = false;
            STATE.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(state) = borrow.as_mut() {
                        if state.drag.active_press {
                            let was_drag = state.drag.has_dragged;
                            state.drag.active_press = false;
                            state.drag.has_dragged = false;
                            if was_drag {
                                state.config.save();
                            } else {
                                open_settings = true;
                            }
                        }
                    }
                }
            });
            let _ = ReleaseCapture();

            if open_settings {
                open_popup_menu(hwnd);
            } else {
                refresh_and_redraw(false);
                poll_hover_state();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            STATE.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(state) = borrow.as_mut() {
                        state.drag.active_press = false;
                        state.drag.has_dragged = false;
                    }
                }
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            open_popup_menu(hwnd);
            LRESULT(0)
        }
        WM_TRAYICON => {
            let mouse_msg = (lparam.0 & 0xFFFF) as u32;
            if mouse_msg == WM_RBUTTONUP || mouse_msg == WM_LBUTTONUP {
                open_popup_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray_icon(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
