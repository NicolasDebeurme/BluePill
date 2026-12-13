use super::renderer;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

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
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongW,
    GetWindowRect, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowLongW, SetWindowPos, ShowWindow,
    SystemParametersInfoW, TranslateMessage, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW,
    GWL_EXSTYLE, HWND_TOPMOST, IDC_HAND, IDC_SIZEALL, MSG, SPI_GETWORKAREA, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOW_EX_STYLE,
    WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED, WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE,
    WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::bt::{scan_all_devices, WirelessDevice};
use crate::config::{is_autostart_enabled, set_autostart, AppConfig, DisplayMode, OverlayPosition};
use crate::tray::{
    enumerate_monitors, get_current_cursor_point, init_tray_icon, remove_tray_icon,
    show_tray_context_menu_at, update_tray_icon_and_tooltip, MonitorDesc, IDM_AUTOSTART,
    IDM_CHECK_UPDATES, IDM_CLOSE_MENU, IDM_DEVICE_BASE, IDM_EXIT, IDM_LOCK_CLICKTHROUGH,
    IDM_MODE_ALWAYS, IDM_MODE_FULLSCREEN, IDM_MODE_LOWBAT, IDM_MONITOR_BASE, IDM_OPACITY_SLIDER,
    IDM_POS_BOTTOMLEFT, IDM_POS_BOTTOMRIGHT, IDM_POS_TOPLEFT, IDM_POS_TOPRIGHT, IDM_REFRESH,
    IDM_SHOW_DISCONNECTED, IDM_SHOW_PERCENT, IDM_TOGGLE_VISIBLE, WM_TRAYICON,
};

const TIMER_BATTERY_POLL: usize = 1;
const TIMER_DEVICE_CHANGE_DEBOUNCE: usize = 2;
const TIMER_HOVER_POLL: usize = 3;
const TIMER_CHARGE_ANIM: usize = 4;

const HOTKEY_TOGGLE_OVERLAY: i32 = 1;
const HTCLIENT: isize = 1;
const WM_APP_SCAN_DONE: u32 = WM_APP + 1;

static SCAN_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static SCAN_PENDING: AtomicBool = AtomicBool::new(false);
static SCAN_RESULT: Mutex<Option<(Vec<WirelessDevice>, Vec<MonitorDesc>)>> = Mutex::new(None);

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
    hwnd_tooltip: HWND,
    hwnd_slider: HWND,
    hwnd_flyout: HWND,
    config: AppConfig,
    all_devices: Vec<WirelessDevice>,
    monitors: Vec<MonitorDesc>,
    is_overlay_hovered: bool,
    is_btn_hovered: bool,
    hovered_device_idx: Option<usize>,
    hovered_slot_cy: i32,
    menu_open: bool,
    slider_open: bool,
    slider_dragging: bool,
    slider_x: i32,
    slider_y: i32,
    slider_scale: f32,
    flyout_open: bool,
    flyout_anchor: POINT,
    flyout_scale: f32,
    flyout_hovered: renderer::TrayFlyoutHit,
    flyout_closed_at: Option<Instant>,
    drag: DragSession,
    anim_phase: f32,
    charge_anim_active: bool,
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

        // Minimal class for the click-through floating device tooltip
        let tip_class: Vec<u16> = "BluePillTooltipClass\0".encode_utf16().collect();
        let tip_wc = WNDCLASSW {
            lpfnWndProc: Some(tooltip_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(tip_class.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&tip_wc);

        let config = AppConfig::load();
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

        let tip_title: Vec<u16> = "BluePillTip\0".encode_utf16().collect();
        let hwnd_tooltip = CreateWindowExW(
            ex_style,
            PCWSTR(tip_class.as_ptr()),
            PCWSTR(tip_title.as_ptr()),
            WS_POPUP,
            0,
            0,
            120,
            34,
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();

        // Interactive dark-glass floating opacity slider popup (hidden until requested from menu)
        let slider_class: Vec<u16> = "BluePillSliderClass\0".encode_utf16().collect();
        let slider_wc = WNDCLASSW {
            lpfnWndProc: Some(slider_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: hcursor,
            lpszClassName: PCWSTR(slider_class.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&slider_wc);

        let slider_title: Vec<u16> = "BluePillOpacity\0".encode_utf16().collect();
        let hwnd_slider = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(slider_class.as_ptr()),
            PCWSTR(slider_title.as_ptr()),
            WS_POPUP,
            0,
            0,
            renderer::SLIDER_CANVAS_W,
            renderer::SLIDER_CANVAS_H,
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();

        // Interactive dark-glass System Tray flyout anchored above the taskbar on left-click
        let flyout_class: Vec<u16> = "BluePillFlyoutClass\0".encode_utf16().collect();
        let flyout_wc = WNDCLASSW {
            lpfnWndProc: Some(flyout_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: hcursor,
            lpszClassName: PCWSTR(flyout_class.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&flyout_wc);

        let flyout_title: Vec<u16> = "BluePillFlyout\0".encode_utf16().collect();
        let hwnd_flyout = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(flyout_class.as_ptr()),
            PCWSTR(flyout_title.as_ptr()),
            WS_POPUP,
            0,
            0,
            renderer::FLYOUT_CANVAS_W,
            160,
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .unwrap_or_default();

        // Register global shortcut Ctrl+Alt+B to toggle visibility from anywhere (even in games)
        let _ = RegisterHotKey(
            hwnd,
            HOTKEY_TOGGLE_OVERLAY,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            b'B' as u32,
        );

        let monitors = enumerate_monitors();
        init_tray_icon(hwnd, &[]);

        STATE.with(|cell| {
            *cell.borrow_mut() = Some(AppState {
                hwnd,
                hwnd_tooltip,
                hwnd_slider,
                hwnd_flyout,
                config,
                all_devices: Vec::new(),
                monitors,
                is_overlay_hovered: false,
                is_btn_hovered: false,
                hovered_device_idx: None,
                hovered_slot_cy: 0,
                menu_open: false,
                slider_open: false,
                slider_dragging: false,
                slider_x: 0,
                slider_y: 0,
                slider_scale: 1.0,
                flyout_open: false,
                flyout_anchor: POINT::default(),
                flyout_scale: 1.0,
                flyout_hovered: renderer::TrayFlyoutHit::None,
                flyout_closed_at: None,
                drag: DragSession::default(),
                anim_phase: 0.0,
                charge_anim_active: false,
                win_x: 100,
                win_y: 40,
                win_w: 46,
                win_h: 140,
            });
        });

        // Kick off initial device scan on a worker thread so the UI loop starts immediately
        start_background_scan(hwnd);

        // Event-driven battery check every 30s + lightweight cursor hover check (60ms)
        let _ = SetTimer(hwnd, TIMER_BATTERY_POLL, 30_000, None);
        let _ = SetTimer(hwnd, TIMER_HOVER_POLL, 60, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn tooltip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Live opacity preview applied to the slider panel itself (with a faint floor so you can still
/// find and drag the slider back up if you slide all the way down to 0.00).
fn slider_preview_alpha(opacity: f32) -> u8 {
    ((opacity.clamp(0.0, 1.0) * 255.0).round() as u8).max(36)
}

fn open_opacity_slider(anchor: POINT) {
    let job = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;
        if state.hwnd_slider.is_invalid() {
            return None;
        }
        // Pick the monitor containing the click point so the popup always stays on screen & crisp
        let (work, scale) = state
            .monitors
            .iter()
            .find(|m| {
                anchor.x >= m.full_rect.left
                    && anchor.x < m.full_rect.right
                    && anchor.y >= m.full_rect.top
                    && anchor.y < m.full_rect.bottom
            })
            .map(|m| (m.work_rect, m.scale))
            .unwrap_or_else(|| (get_active_monitor_work_area(state), get_active_monitor_scale(state)));

        let phys_w = ((renderer::SLIDER_CANVAS_W as f32) * scale).round() as i32;
        let phys_h = ((renderer::SLIDER_CANVAS_H as f32) * scale).round() as i32;
        let pad = (8.0 * scale).round() as i32;

        let min_x = work.left + pad;
        let max_x = (work.right - phys_w - pad).max(min_x);
        let min_y = work.top + pad;
        let max_y = (work.bottom - phys_h - pad).max(min_y);

        let sx = (anchor.x - phys_w / 2).clamp(min_x, max_x);
        let sy = (anchor.y - phys_h - (10.0 * scale).round() as i32).clamp(min_y, max_y);

        state.slider_open = true;
        state.slider_dragging = false;
        state.slider_x = sx;
        state.slider_y = sy;
        state.slider_scale = scale;
        Some((state.hwnd_slider, state.config.opacity, sx, sy, scale))
    });

    if let Some((hwnd_slider, opacity, sx, sy, scale)) = job {
        let canvas = renderer::render_opacity_slider(opacity, false, scale);
        unsafe {
            push_canvas_to_layered_window(
                hwnd_slider,
                &canvas,
                sx,
                sy,
                slider_preview_alpha(opacity),
            );
            let _ = ShowWindow(hwnd_slider, SW_SHOW);
            let _ = SetForegroundWindow(hwnd_slider);
            let _ = SetFocus(hwnd_slider);
        }
    }
}

fn redraw_opacity_slider() {
    let job = STATE.with(|cell| {
        let Ok(borrow) = cell.try_borrow() else {
            return None;
        };
        let state = borrow.as_ref()?;
        if !state.slider_open || state.hwnd_slider.is_invalid() {
            return None;
        }
        Some((
            state.hwnd_slider,
            state.config.opacity,
            state.slider_dragging,
            state.slider_x,
            state.slider_y,
            state.slider_scale,
        ))
    });

    if let Some((hwnd_slider, opacity, dragging, sx, sy, scale)) = job {
        let canvas = renderer::render_opacity_slider(opacity, dragging, scale);
        unsafe {
            push_canvas_to_layered_window(
                hwnd_slider,
                &canvas,
                sx,
                sy,
                slider_preview_alpha(opacity),
            );
        }
    }
}

fn close_opacity_slider() {
    let hwnd_opt = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;
        if !state.slider_open {
            return None;
        }
        state.slider_open = false;
        state.slider_dragging = false;
        state.config.save();
        Some(state.hwnd_slider)
    });

    if let Some(hwnd_slider) = hwnd_opt {
        unsafe {
            let _ = ReleaseCapture();
            let _ = ShowWindow(hwnd_slider, SW_HIDE);
        }
    }
}

fn set_opacity_value(new_opacity: f32, save: bool) {
    let clamped = (new_opacity.clamp(0.0, 1.0) * 100.0).round() / 100.0;
    let changed = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(state) = borrow.as_mut() else {
            return false;
        };
        let diff = (state.config.opacity - clamped).abs() >= 0.004;
        state.config.opacity = clamped;
        if save {
            state.config.save();
        }
        diff
    });

    if changed {
        redraw_opacity_slider();
        refresh_and_redraw(false);
    }
}

unsafe extern "system" fn slider_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN => {
            let local_x = (lparam.0 & 0xFFFF) as i16 as i32;
            SetCapture(hwnd);
            let scale = STATE.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| {
                        let s = b.as_mut()?;
                        s.slider_dragging = true;
                        Some(s.slider_scale)
                    })
                    .unwrap_or(1.0)
            });
            set_opacity_value(renderer::slider_x_to_opacity(local_x, scale), false);
            redraw_opacity_slider();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let drag_scale = STATE.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| {
                        let s = b.as_ref()?;
                        if s.slider_dragging {
                            Some(s.slider_scale)
                        } else {
                            None
                        }
                    })
            });
            if let Some(scale) = drag_scale {
                let local_x = (lparam.0 & 0xFFFF) as i16 as i32;
                set_opacity_value(renderer::slider_x_to_opacity(local_x, scale), false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let was_dragging = STATE.with(|cell| {
                let Ok(mut borrow) = cell.try_borrow_mut() else {
                    return false;
                };
                let Some(state) = borrow.as_mut() else {
                    return false;
                };
                let prev = state.slider_dragging;
                state.slider_dragging = false;
                if prev {
                    state.config.save();
                }
                prev
            });
            if msg == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
            if was_dragging {
                redraw_opacity_slider();
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32;
            let step = if delta > 0.0 { 0.05 } else { -0.05 };
            let cur = STATE.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|s| s.config.opacity))
                    .unwrap_or(0.78)
            });
            set_opacity_value(cur + step, true);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 || vk == VK_RETURN.0 {
                close_opacity_slider();
            } else if vk == VK_LEFT.0 || vk == VK_DOWN.0 || vk == VK_RIGHT.0 || vk == VK_UP.0 {
                let delta = if vk == VK_RIGHT.0 || vk == VK_UP.0 {
                    0.02
                } else {
                    -0.02
                };
                let cur = STATE.with(|cell| {
                    cell.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().map(|s| s.config.opacity))
                        .unwrap_or(0.78)
                });
                set_opacity_value(cur + delta, true);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // Auto-dismiss when clicking anywhere outside the slider popup
            if (wparam.0 & 0xFFFF) == 0 {
                close_opacity_slider();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn get_flyout_devices(state: &AppState) -> Vec<WirelessDevice> {
    state
        .all_devices
        .iter()
        .filter(|d| {
            if !state.config.is_device_enabled(&d.id) {
                return false;
            }
            state.config.show_disconnected || d.is_connected
        })
        .cloned()
        .collect()
}

fn compute_flyout_position(
    anchor: POINT,
    work: RECT,
    phys_w: i32,
    phys_h: i32,
    scale: f32,
) -> (i32, i32) {
    let pad = (8.0 * scale).round() as i32;
    let min_x = work.left + pad;
    let max_x = (work.right - phys_w - pad).max(min_x);
    let min_y = work.top + pad;
    let max_y = (work.bottom - phys_h - pad).max(min_y);

    let fx = (anchor.x - phys_w / 2).clamp(min_x, max_x);
    let fy = if anchor.y >= work.bottom - (12.0 * scale).round() as i32 {
        // Bottom taskbar (standard Windows 11): dock cleanly just above work area bottom
        max_y
    } else if anchor.y <= work.top + (12.0 * scale).round() as i32 {
        min_y
    } else {
        (anchor.y - phys_h - pad).clamp(min_y, max_y)
    };
    (fx, fy)
}

fn open_tray_flyout(anchor: POINT) {
    close_opacity_slider();
    let job = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;
        if state.hwnd_flyout.is_invalid() {
            return None;
        }
        let (work, scale) = state
            .monitors
            .iter()
            .find(|m| {
                anchor.x >= m.full_rect.left
                    && anchor.x < m.full_rect.right
                    && anchor.y >= m.full_rect.top
                    && anchor.y < m.full_rect.bottom
            })
            .map(|m| (m.work_rect, m.scale))
            .unwrap_or_else(|| (get_active_monitor_work_area(state), get_active_monitor_scale(state)));

        let devs = get_flyout_devices(state);
        state.flyout_open = true;
        state.flyout_anchor = anchor;
        state.flyout_scale = scale;
        state.flyout_hovered = renderer::TrayFlyoutHit::None;
        Some((
            state.hwnd_flyout,
            devs,
            state.config.visible,
            work,
            anchor,
            scale,
        ))
    });

    if let Some((hwnd_flyout, devs, overlay_visible, work, anchor, scale)) = job {
        let canvas = renderer::render_tray_flyout(
            &devs,
            overlay_visible,
            renderer::TrayFlyoutHit::None,
            scale,
        );
        let (fx, fy) = compute_flyout_position(anchor, work, canvas.width, canvas.height, scale);
        unsafe {
            push_canvas_to_layered_window(hwnd_flyout, &canvas, fx, fy, 255);
            let _ = ShowWindow(hwnd_flyout, SW_SHOW);
            let _ = SetForegroundWindow(hwnd_flyout);
            let _ = SetFocus(hwnd_flyout);
        }
    }
}

fn redraw_tray_flyout() {
    let job = STATE.with(|cell| {
        let Ok(borrow) = cell.try_borrow() else {
            return None;
        };
        let state = borrow.as_ref()?;
        if !state.flyout_open || state.hwnd_flyout.is_invalid() {
            return None;
        }
        let anchor = state.flyout_anchor;
        let work = state
            .monitors
            .iter()
            .find(|m| {
                anchor.x >= m.full_rect.left
                    && anchor.x < m.full_rect.right
                    && anchor.y >= m.full_rect.top
                    && anchor.y < m.full_rect.bottom
            })
            .map(|m| m.work_rect)
            .unwrap_or_else(|| get_active_monitor_work_area(state));
        Some((
            state.hwnd_flyout,
            get_flyout_devices(state),
            state.config.visible,
            state.flyout_hovered,
            work,
            anchor,
            state.flyout_scale,
        ))
    });

    if let Some((hwnd_flyout, devs, overlay_visible, hovered, work, anchor, scale)) = job {
        let canvas = renderer::render_tray_flyout(&devs, overlay_visible, hovered, scale);
        let (fx, fy) = compute_flyout_position(anchor, work, canvas.width, canvas.height, scale);
        unsafe {
            push_canvas_to_layered_window(hwnd_flyout, &canvas, fx, fy, 255);
        }
    }
}

fn close_tray_flyout() {
    let hwnd_opt = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;
        if !state.flyout_open {
            return None;
        }
        state.flyout_open = false;
        state.flyout_hovered = renderer::TrayFlyoutHit::None;
        state.flyout_closed_at = Some(Instant::now());
        Some(state.hwnd_flyout)
    });

    if let Some(hwnd_flyout) = hwnd_opt {
        unsafe {
            let _ = ShowWindow(hwnd_flyout, SW_HIDE);
        }
    }
}

unsafe extern "system" fn flyout_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let local_x = (lparam.0 & 0xFFFF) as i16 as i32;
            let local_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let changed = STATE.with(|cell| {
                let Ok(mut borrow) = cell.try_borrow_mut() else {
                    return false;
                };
                let Some(state) = borrow.as_mut() else {
                    return false;
                };
                let devs = get_flyout_devices(state);
                let hit = renderer::flyout_hit_test(local_x, local_y, &devs, state.flyout_scale);
                if hit != state.flyout_hovered {
                    state.flyout_hovered = hit;
                    true
                } else {
                    false
                }
            });
            if changed {
                redraw_tray_flyout();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let local_x = (lparam.0 & 0xFFFF) as i16 as i32;
            let local_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let action = STATE.with(|cell| {
                let Ok(borrow) = cell.try_borrow() else {
                    return None;
                };
                let state = borrow.as_ref()?;
                let devs = get_flyout_devices(state);
                let hit = renderer::flyout_hit_test(local_x, local_y, &devs, state.flyout_scale);
                Some((state.hwnd, hit))
            });

            if let Some((main_hwnd, hit)) = action {
                match hit {
                    renderer::TrayFlyoutHit::Refresh => {
                        start_background_scan(main_hwnd);
                    }
                    renderer::TrayFlyoutHit::Settings => {
                        close_tray_flyout();
                        open_popup_menu(main_hwnd);
                    }
                    renderer::TrayFlyoutHit::ToggleOverlay => {
                        handle_tray_command(IDM_TOGGLE_VISIBLE);
                        redraw_tray_flyout();
                    }
                    renderer::TrayFlyoutHit::None => {}
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let main_hwnd = STATE.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|b| b.as_ref().map(|s| s.hwnd))
            });
            close_tray_flyout();
            if let Some(mh) = main_hwnd {
                open_popup_menu(mh);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                close_tray_flyout();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == 0 {
                close_tray_flyout();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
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

fn get_active_monitor_scale(state: &AppState) -> f32 {
    if !state.monitors.is_empty() {
        let idx = state.config.monitor_index.min(state.monitors.len() - 1);
        return state.monitors[idx].scale;
    }
    1.0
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
    let scale = get_active_monitor_scale(state);
    let margin_x = (14.0 * scale).round() as i32;
    let margin_y = (14.0 * scale).round() as i32;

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

unsafe fn push_canvas_to_layered_window(
    hwnd: HWND,
    canvas: &renderer::Canvas,
    wx: i32,
    wy: i32,
    alpha: u8,
) {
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
    if let Ok(hbitmap) = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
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
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            let _ = UpdateLayeredWindow(
                hwnd,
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

    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        wx,
        wy,
        canvas.width,
        canvas.height,
        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
    );
}

struct RenderJob {
    hwnd: HWND,
    hwnd_tooltip: HWND,
    should_hide: bool,
    visible_devices: Vec<WirelessDevice>,
    show_percentage: bool,
    is_overlay_hovered: bool,
    is_btn_hovered: bool,
    is_dragging: bool,
    anim_phase: f32,
    opacity: f32,
    scale: f32,
    wx: i32,
    wy: i32,
}

fn sync_charging_animation_timer(hwnd: HWND, want_active: bool) {
    let changed = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;
        if state.charge_anim_active != want_active {
            state.charge_anim_active = want_active;
            Some(want_active)
        } else {
            None
        }
    });

    if let Some(start) = changed {
        unsafe {
            if start {
                let _ = SetTimer(hwnd, TIMER_CHARGE_ANIM, 110, None);
            } else {
                let _ = KillTimer(hwnd, TIMER_CHARGE_ANIM);
            }
        }
    }
}

fn start_background_scan(hwnd: HWND) {
    if SCAN_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        // Remember that another scan was requested (e.g. USB hot-plug during periodic poll)
        SCAN_PENDING.store(true, Ordering::SeqCst);
        return;
    }

    let hwnd_raw = hwnd.0 as isize;
    thread::spawn(move || {
        let devs = scan_all_devices();
        let mons = enumerate_monitors();
        if let Ok(mut slot) = SCAN_RESULT.lock() {
            *slot = Some((devs, mons));
        }
        SCAN_IN_FLIGHT.store(false, Ordering::SeqCst);
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut core::ffi::c_void),
                WM_APP_SCAN_DONE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn sync_tray_icon_from_state(state: &AppState) {
    let enabled: Vec<WirelessDevice> = state
        .all_devices
        .iter()
        .filter(|d| state.config.is_device_enabled(&d.id))
        .cloned()
        .collect();
    update_tray_icon_and_tooltip(state.hwnd, &enabled);
}

fn apply_background_scan(hwnd: HWND) {
    let incoming = SCAN_RESULT.lock().ok().and_then(|mut s| s.take());
    if let Some((devs, mons)) = incoming {
        STATE.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(state) = borrow.as_mut() {
                    state.all_devices = devs;
                    state.monitors = mons;
                    sync_tray_icon_from_state(state);
                }
            }
        });
        refresh_and_redraw(false);
        redraw_tray_flyout();
    }

    if SCAN_PENDING.swap(false, Ordering::SeqCst) {
        start_background_scan(hwnd);
    }
}

fn refresh_and_redraw(rescan: bool) {
    if rescan {
        let hwnd_opt = STATE.with(|cell| cell.try_borrow().ok().and_then(|b| b.as_ref().map(|s| s.hwnd)));
        if let Some(hwnd) = hwnd_opt {
            start_background_scan(hwnd);
        }
        return;
    }

    let job_opt: Option<RenderJob> = STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;

        let visible_devices = get_filtered_devices(state);
        let should_hide = !state.config.visible
            || (state.config.display_mode == DisplayMode::HideFullscreen && is_fullscreen_busy())
            || (state.config.display_mode == DisplayMode::LowBatteryOnly
                && visible_devices.is_empty());

        Some(RenderJob {
            hwnd: state.hwnd,
            hwnd_tooltip: state.hwnd_tooltip,
            should_hide,
            visible_devices,
            show_percentage: state.config.show_percentage,
            is_overlay_hovered: state.is_overlay_hovered,
            is_btn_hovered: state.is_btn_hovered,
            is_dragging: state.drag.active_press,
            anim_phase: state.anim_phase,
            opacity: state.config.opacity,
            scale: get_active_monitor_scale(state),
            wx: 0,
            wy: 0,
        })
    });

    let Some(mut job) = job_opt else {
        return;
    };

    // Only run the charging animation timer when at least one visible device is actively charging (0% CPU at idle)
    let any_charging = !job.should_hide && job.visible_devices.iter().any(|d| d.is_charging);
    sync_charging_animation_timer(job.hwnd, any_charging);

    unsafe {
        if job.should_hide {
            let _ = ShowWindow(job.hwnd, SW_HIDE);
            if !job.hwnd_tooltip.is_invalid() {
                let _ = ShowWindow(job.hwnd_tooltip, SW_HIDE);
            }
            return;
        }

        let canvas = renderer::render_pill_overlay(
            &job.visible_devices,
            job.show_percentage,
            job.is_overlay_hovered,
            job.is_btn_hovered,
            job.is_dragging,
            job.anim_phase,
            job.scale,
        );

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

        let alpha = (job.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        push_canvas_to_layered_window(job.hwnd, &canvas, job.wx, job.wy, alpha);
    }
}

fn update_tooltip_window() {
    let tip_job = STATE.with(|cell| {
        let Ok(borrow) = cell.try_borrow() else {
            return None;
        };
        let state = borrow.as_ref()?;
        if state.hwnd_tooltip.is_invalid() {
            return None;
        }

        if !state.config.visible || state.menu_open || state.drag.active_press {
            return Some((state.hwnd_tooltip, None));
        }

        let Some(idx) = state.hovered_device_idx else {
            return Some((state.hwnd_tooltip, None));
        };

        let visible = get_filtered_devices(state);
        let Some(dev) = visible.get(idx).cloned() else {
            return Some((state.hwnd_tooltip, None));
        };

        let work = get_active_monitor_work_area(state);
        let mon_mid_x = (work.left + work.right) / 2;
        let pill_center_x = state.win_x + state.win_w / 2;
        let place_left = pill_center_x > mon_mid_x;

        let scale = get_active_monitor_scale(state);

        Some((
            state.hwnd_tooltip,
            Some((
                dev,
                state.win_x,
                state.win_y,
                state.win_w,
                state.hovered_slot_cy,
                place_left,
                work,
                scale,
            )),
        ))
    });

    let Some((hwnd_tip, payload)) = tip_job else {
        return;
    };

    unsafe {
        let Some((dev, wx, wy, ww, slot_cy, place_left, work, scale)) = payload else {
            let _ = ShowWindow(hwnd_tip, SW_HIDE);
            return;
        };

        let tip_canvas = renderer::render_device_tooltip(&dev, scale);
        let gap = (4.0 * scale).round() as i32;
        let tx = if place_left {
            wx - tip_canvas.width - gap
        } else {
            wx + ww + gap
        };
        let min_ty = work.top;
        let max_ty = (work.bottom - tip_canvas.height).max(min_ty);
        let ty = (wy + slot_cy - tip_canvas.height / 2).clamp(min_ty, max_ty);
        push_canvas_to_layered_window(hwnd_tip, &tip_canvas, tx, ty, 255);
    }
}

/// Checks mouse cursor position every 60ms:
/// - Hovering the overlay reveals the small Grab+Settings handle AND shows a floating tooltip for the hovered device
/// - Click-through (WS_EX_TRANSPARENT) stays active everywhere EXCEPT directly over the small Grab+Settings handle!
fn poll_hover_state() {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt).is_err() } {
        return;
    }

    let mut need_redraw = false;
    let mut need_tooltip_update = false;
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

        let in_overlay = pt.x >= state.win_x
            && pt.x < state.win_x + state.win_w
            && pt.y >= state.win_y
            && pt.y < state.win_y + state.win_h;

        let local_x = pt.x - state.win_x;
        let local_y = pt.y - state.win_y;

        // Detect which device slot is hovered for the floating tooltip (works even in lock_clickthrough mode!)
        let scale = get_active_monitor_scale(state);
        let visible_count = get_filtered_devices(state).len();
        let new_hovered_dev = if in_overlay {
            renderer::hit_test_device_slot(
                local_x,
                local_y,
                visible_count,
                state.config.show_percentage,
                scale,
            )
        } else {
            None
        };
        let new_dev_idx = new_hovered_dev.map(|(i, _)| i);
        let new_slot_cy = new_hovered_dev.map(|(_, cy)| cy).unwrap_or(0);

        if state.hovered_device_idx != new_dev_idx || state.hovered_slot_cy != new_slot_cy {
            state.hovered_device_idx = new_dev_idx;
            state.hovered_slot_cy = new_slot_cy;
            need_tooltip_update = true;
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

        let (bx0, by0, bx1, by1) =
            renderer::get_settings_button_local_rect(state.win_w, state.win_h, scale);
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

        toggle_transparent = Some((state.hwnd, !in_btn));
    });

    if let Some((hwnd, transparent)) = toggle_transparent {
        set_window_transparent_flag(hwnd, transparent);
    }

    if need_redraw {
        refresh_and_redraw(false);
    }

    if need_tooltip_update {
        update_tooltip_window();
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
        state.hovered_device_idx = None;
        state.monitors = enumerate_monitors();
        true
    });

    if !can_open {
        return;
    }

    close_opacity_slider();
    close_tray_flyout();
    update_tooltip_window();
    let anchor_pt = get_current_cursor_point();

    let mut open_slider_after = false;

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

        if cmd == 0 || cmd == IDM_CLOSE_MENU {
            break;
        }

        if cmd == IDM_OPACITY_SLIDER {
            open_slider_after = true;
            break;
        }

        if cmd == IDM_CHECK_UPDATES {
            crate::updater::check_for_updates_async();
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

    if open_slider_after {
        open_opacity_slider(anchor_pt);
    }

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
                    sync_tray_icon_from_state(state);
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
        WM_APP_SCAN_DONE => {
            apply_background_scan(hwnd);
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_TOGGLE_OVERLAY {
                handle_tray_command(IDM_TOGGLE_VISIBLE);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_HOVER_POLL {
                poll_hover_state();
            } else if wparam.0 == TIMER_CHARGE_ANIM {
                STATE.with(|cell| {
                    if let Ok(mut borrow) = cell.try_borrow_mut() {
                        if let Some(state) = borrow.as_mut() {
                            state.anim_phase = (state.anim_phase + 0.045) % 1.0;
                        }
                    }
                });
                refresh_and_redraw(false);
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
                            state.hovered_device_idx = None;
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
                close_opacity_slider();
                update_tooltip_window();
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
            let mut scale_changed = false;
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
                                    let old_scale = get_active_monitor_scale(state);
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
                                    let new_scale = get_active_monitor_scale(state);
                                    if (new_scale - old_scale).abs() > 0.01 {
                                        scale_changed = true;
                                    } else {
                                        move_target = Some((cx, cy, state.win_w, state.win_h));
                                    }
                                }
                            }
                        }
                    }
                });
            }

            if scale_changed {
                refresh_and_redraw(false);
            } else if let Some((cx, cy, w, h)) = move_target {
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
            if mouse_msg == WM_RBUTTONUP {
                close_tray_flyout();
                open_popup_menu(hwnd);
            } else if mouse_msg == WM_LBUTTONUP {
                let (was_open, recently_closed) = STATE.with(|cell| {
                    cell.try_borrow()
                        .ok()
                        .and_then(|b| {
                            let s = b.as_ref()?;
                            let recent = s
                                .flyout_closed_at
                                .map(|t| t.elapsed() < Duration::from_millis(220))
                                .unwrap_or(false);
                            Some((s.flyout_open, recent))
                        })
                        .unwrap_or((false, false))
                });
                if was_open {
                    close_tray_flyout();
                } else if !recently_closed {
                    open_tray_flyout(get_current_cursor_point());
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_OVERLAY);
            remove_tray_icon(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
