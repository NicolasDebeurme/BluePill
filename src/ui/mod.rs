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
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongW,
    GetWindowRect, KillTimer, LoadCursorW, PostQuitMessage, RegisterClassW, SetTimer,
    SetWindowLongW, SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage,
    UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, HWND_TOPMOST, IDC_ARROW, MSG,
    SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WINDOW_EX_STYLE, WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_EXITSIZEMOVE,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_NCRBUTTONUP,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::bt::{scan_all_devices, WirelessDevice};
use crate::config::{is_autostart_enabled, set_autostart, AppConfig, DisplayMode, OverlayPosition};
use crate::tray::{
    enumerate_monitors, init_tray_icon, remove_tray_icon, show_tray_context_menu,
    update_tray_tooltip, MonitorDesc, IDM_AUTOSTART, IDM_DEVICE_BASE, IDM_EXIT,
    IDM_LOCK_CLICKTHROUGH, IDM_MODE_ALWAYS, IDM_MODE_FULLSCREEN, IDM_MODE_LOWBAT,
    IDM_MONITOR_BASE, IDM_POS_BOTTOMLEFT, IDM_POS_BOTTOMRIGHT, IDM_POS_TOPLEFT, IDM_POS_TOPRIGHT,
    IDM_REFRESH, IDM_SHOW_DISCONNECTED, IDM_SHOW_PERCENT, IDM_TOGGLE_VISIBLE, WM_TRAYICON,
};

const TIMER_BATTERY_POLL: usize = 1;
const TIMER_DEVICE_CHANGE_DEBOUNCE: usize = 2;
const TIMER_HOVER_WATCH: usize = 3;

const HTCLIENT: isize = 1;
const HTCAPTION: isize = 2;

struct AppState {
    hwnd: HWND,
    config: AppConfig,
    all_devices: Vec<WirelessDevice>,
    monitors: Vec<MonitorDesc>,
    is_hovered: bool,
    last_rendered_width: i32,
    last_rendered_height: i32,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

pub fn run_overlay_app() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name: Vec<u16> = "BluePillOverlayClass\0".encode_utf16().collect();
        let hcursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();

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
        let mut ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if config.lock_clickthrough {
            ex_style |= WS_EX_TRANSPARENT;
        }

        let title: Vec<u16> = "BluePill\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            100,
            40,
            140,
            44,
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
                is_hovered: false,
                last_rendered_width: 140,
                last_rendered_height: 44,
            });
        });

        refresh_and_redraw(false);

        // Event-driven battery check every 30 seconds (0% CPU when idle)
        let _ = SetTimer(hwnd, TIMER_BATTERY_POLL, 30_000, None);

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

fn find_monitor_index_for_point(monitors: &[MonitorDesc], x: i32, y: i32) -> Option<usize> {
    for m in monitors {
        if x >= m.full_rect.left
            && x < m.full_rect.right
            && y >= m.full_rect.top
            && y < m.full_rect.bottom
        {
            return Some(m.index);
        }
    }
    None
}

fn compute_window_position(state: &AppState, width: i32, height: i32) -> (i32, i32) {
    let work_area = get_active_monitor_work_area(state);
    let margin_x = 18;
    let margin_y = 16;

    match state.config.position {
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
    }
}

fn apply_clickthrough_style(hwnd: HWND, lock_clickthrough: bool) {
    unsafe {
        let cur = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        let new_style = if lock_clickthrough {
            cur | WS_EX_TRANSPARENT
        } else {
            cur & !WS_EX_TRANSPARENT
        };
        let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, new_style.0 as i32);
    }
}

fn refresh_and_redraw(rescan: bool) {
    STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else {
            return;
        };

        if rescan {
            let new_devices = scan_all_devices();
            update_tray_tooltip(state.hwnd, &new_devices);
            state.all_devices = new_devices;
            state.monitors = enumerate_monitors();
        }

        let visible_devices = get_filtered_devices(state);
        let should_hide = !state.config.visible
            || (state.config.display_mode == DisplayMode::HideFullscreen && is_fullscreen_busy())
            || (state.config.display_mode == DisplayMode::LowBatteryOnly
                && visible_devices.is_empty());

        unsafe {
            if should_hide {
                let _ = ShowWindow(state.hwnd, SW_HIDE);
                return;
            }

            let canvas = renderer::render_pill_overlay(
                &visible_devices,
                state.config.show_percentage,
                state.is_hovered,
                state.config.lock_clickthrough,
            );

            state.last_rendered_width = canvas.width;
            state.last_rendered_height = canvas.height;

            let (wx, wy) = compute_window_position(state, canvas.width, canvas.height);

            // Push 32-bit Premultiplied ARGB buffer to UpdateLayeredWindow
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

                    let pt_dst = POINT { x: wx, y: wy };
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
                        state.hwnd,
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

            let _ = ShowWindow(state.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                state.hwnd,
                HWND_TOPMOST,
                wx,
                wy,
                canvas.width,
                canvas.height,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
    });
}

fn open_popup_menu(hwnd: HWND) {
    let cmd = STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        if let Some(state) = borrow.as_mut() {
            state.monitors = enumerate_monitors();
            show_tray_context_menu(hwnd, &state.config, &state.all_devices, &state.monitors)
        } else {
            0
        }
    });
    handle_tray_command(cmd);
}

fn handle_tray_command(cmd: usize) {
    if cmd == 0 {
        return;
    }

    let mut need_rescan = false;
    let mut should_quit = false;

    STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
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
                    state.is_hovered = false;
                }
                apply_clickthrough_style(state.hwnd, state.config.lock_clickthrough);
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
                    // If the user previously dragged the pill to a custom position, snap it to TopRight of the new screen so it's immediately visible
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
            if let Some(state) = cell.borrow().as_ref() {
                remove_tray_icon(state.hwnd);
            }
        });
        unsafe {
            PostQuitMessage(0);
        }
        return;
    }

    refresh_and_redraw(need_rescan);
}

fn set_hovered_state(hwnd: HWND, hovered: bool) {
    let changed = STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        if let Some(state) = borrow.as_mut() {
            if state.is_hovered != hovered {
                state.is_hovered = hovered;
                return true;
            }
        }
        false
    });

    if changed {
        unsafe {
            if hovered {
                let _ = SetTimer(hwnd, TIMER_HOVER_WATCH, 100, None);
            } else {
                let _ = KillTimer(hwnd, TIMER_HOVER_WATCH);
            }
        }
        refresh_and_redraw(false);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            if wparam.0 == TIMER_BATTERY_POLL || wparam.0 == TIMER_DEVICE_CHANGE_DEBOUNCE {
                if wparam.0 == TIMER_DEVICE_CHANGE_DEBOUNCE {
                    let _ = KillTimer(hwnd, TIMER_DEVICE_CHANGE_DEBOUNCE);
                }
                refresh_and_redraw(true);
            } else if wparam.0 == TIMER_HOVER_WATCH {
                let mut pt = POINT::default();
                let mut rect = RECT::default();
                if GetCursorPos(&mut pt).is_ok() && GetWindowRect(hwnd, &mut rect).is_ok() {
                    let inside = pt.x >= rect.left
                        && pt.x <= rect.right
                        && pt.y >= rect.top
                        && pt.y <= rect.bottom;
                    if !inside {
                        set_hovered_state(hwnd, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_DEVICECHANGE | WM_DISPLAYCHANGE => {
            let _ = SetTimer(hwnd, TIMER_DEVICE_CHANGE_DEBOUNCE, 1200, None);
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_NCMOUSEMOVE => {
            set_hovered_state(hwnd, true);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            // If not locked in clickthrough mode:
            // - Right 28px of the pill (`⋮` button) returns HTCLIENT so left-clicking opens the quick menu
            // - Rest of the pill returns HTCAPTION so dragging moves the pill freely across any monitor
            let (locked, is_menu_btn) = STATE.with(|cell| {
                if let Some(state) = cell.borrow().as_ref() {
                    let mut rect = RECT::default();
                    let screen_x = (lparam.0 & 0xFFFF) as i16 as i32;
                    let on_btn = if GetWindowRect(hwnd, &mut rect).is_ok() {
                        let local_x = screen_x - rect.left;
                        local_x >= (rect.right - rect.left - 28)
                    } else {
                        false
                    };
                    (state.config.lock_clickthrough, on_btn)
                } else {
                    (false, false)
                }
            });

            if locked {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            } else if is_menu_btn {
                LRESULT(HTCLIENT)
            } else {
                LRESULT(HTCAPTION)
            }
        }
        WM_LBUTTONUP => {
            // Left-click on the `⋮` quick-menu button on the right side of the pill
            open_popup_menu(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONUP | WM_NCRBUTTONUP | WM_NCLBUTTONUP => {
            if msg == WM_RBUTTONUP || msg == WM_NCRBUTTONUP {
                // Right-click anywhere on the pill opens the quick menu
                open_popup_menu(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_EXITSIZEMOVE => {
            // Save new custom X/Y and detect which monitor the overlay was dragged onto
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                STATE.with(|cell| {
                    if let Some(state) = cell.borrow_mut().as_mut() {
                        state.monitors = enumerate_monitors();
                        let center_x = (rect.left + rect.right) / 2;
                        let center_y = (rect.top + rect.bottom) / 2;
                        if let Some(mon_idx) =
                            find_monitor_index_for_point(&state.monitors, center_x, center_y)
                        {
                            state.config.monitor_index = mon_idx;
                        }
                        state.config.position = OverlayPosition::Custom;
                        state.config.custom_x = rect.left;
                        state.config.custom_y = rect.top;
                        state.config.save();
                    }
                });
            }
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
