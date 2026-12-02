//! Minimal overlapped (timeout-bounded) HID I/O helpers.
//!
//! Plain blocking `ReadFile` on a HID handle never returns if the device stays silent
//! (headset switched off, mouse asleep, empty receiver slot...). Every read/write here
//! is bounded by a timeout and cancelled cleanly, so probe threads always terminate.

use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString,
    HidP_GetCaps, HIDP_CAPS, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// Basic description of one HID top-level collection (one Windows HID interface path).
pub struct HidInterface {
    pub path: String,
    pub low_path: String,
    pub vid: u16,
    pub pid: u16,
    pub caps: HIDP_CAPS,
    pub product: String,
}

/// Enumerates every present HID interface, optionally restricted to a set of vendor IDs.
/// Metadata is read with a zero-access handle, which works even for system mice/keyboards.
pub fn enumerate_hid_interfaces(vid_filter: Option<&[u16]>) -> Vec<HidInterface> {
    let mut out = Vec::new();
    unsafe {
        let hid_guid = HidD_GetHidGuid();
        let Ok(hdevinfo) = SetupDiGetClassDevsW(
            Some(&hid_guid),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) else {
            return out;
        };
        if hdevinfo.is_invalid() {
            return out;
        }

        let mut index = 0u32;
        loop {
            let mut iface_data = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(hdevinfo, None, &hid_guid, index, &mut iface_data)
                .is_err()
            {
                break;
            }
            index += 1;

            let Some(path) = get_interface_path(hdevinfo, &iface_data) else {
                continue;
            };
            let low_path = path.to_lowercase();
            let Some((vid, pid)) = parse_vid_pid(&low_path) else {
                continue;
            };
            if let Some(filter) = vid_filter {
                if !filter.contains(&vid) {
                    continue;
                }
            }
            let Some((caps, product)) = inspect_interface(&path) else {
                continue;
            };
            out.push(HidInterface {
                path,
                low_path,
                vid,
                pid,
                caps,
                product,
            });
        }

        let _ = SetupDiDestroyDeviceInfoList(hdevinfo);
    }
    out
}

pub fn parse_vid_pid(low_path: &str) -> Option<(u16, u16)> {
    let v_idx = low_path.find("vid_")?;
    let p_idx = low_path.find("pid_")?;
    let vid = u16::from_str_radix(low_path.get(v_idx + 4..v_idx + 8)?, 16).ok()?;
    let pid = u16::from_str_radix(low_path.get(p_idx + 4..p_idx + 8)?, 16).ok()?;
    Some((vid, pid))
}

/// USB interface number parsed from `&mi_XX` in the device path (None for BT / single-interface).
pub fn interface_number(low_path: &str) -> Option<u8> {
    let idx = low_path.find("&mi_")?;
    u8::from_str_radix(low_path.get(idx + 4..idx + 6)?, 16).ok()
}

unsafe fn get_interface_path(
    hdevinfo: HDEVINFO,
    iface_data: &SP_DEVICE_INTERFACE_DATA,
) -> Option<String> {
    let mut req_size = 0u32;
    let _ = SetupDiGetDeviceInterfaceDetailW(
        hdevinfo,
        iface_data,
        None,
        0,
        Some(&mut req_size),
        None,
    );
    if req_size == 0 || req_size > 4096 {
        return None;
    }

    // u32-aligned buffer for SP_DEVICE_INTERFACE_DETAIL_DATA_W
    let mut buf = vec![0u32; (req_size as usize).div_ceil(4)];
    let detail_ptr = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
    (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

    let mut dev_info = SP_DEVINFO_DATA {
        cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    if SetupDiGetDeviceInterfaceDetailW(
        hdevinfo,
        iface_data,
        Some(detail_ptr),
        req_size,
        None,
        Some(&mut dev_info),
    )
    .is_err()
    {
        return None;
    }

    let path_ptr = std::ptr::addr_of!((*detail_ptr).DevicePath) as *const u16;
    let max_u16 = ((req_size as usize) - 4) / 2;
    let slice = std::slice::from_raw_parts(path_ptr, max_u16);
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    Some(String::from_utf16_lossy(&slice[..len]))
}

unsafe fn open_raw(path: &str, access: u32, overlapped: bool) -> Option<HANDLE> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let flags = if overlapped {
        FILE_FLAG_OVERLAPPED
    } else {
        Default::default()
    };
    let handle = CreateFileW(
        PCWSTR(wide.as_ptr()),
        access,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        None,
        OPEN_EXISTING,
        flags,
        HANDLE::default(),
    )
    .ok()?;
    if handle.is_invalid() {
        None
    } else {
        Some(handle)
    }
}

unsafe fn inspect_interface(path: &str) -> Option<(HIDP_CAPS, String)> {
    let handle = open_raw(path, 0, false).or_else(|| open_raw(path, GENERIC_READ.0, false))?;
    let mut preparsed = PHIDP_PREPARSED_DATA::default();
    let mut caps = HIDP_CAPS::default();
    let got_caps = if HidD_GetPreparsedData(handle, &mut preparsed).as_bool() {
        let ok = HidP_GetCaps(preparsed, &mut caps) == HIDP_STATUS_SUCCESS;
        let _ = HidD_FreePreparsedData(preparsed);
        ok
    } else {
        false
    };

    let mut prod_buf = [0u16; 128];
    let name = if HidD_GetProductString(
        handle,
        prod_buf.as_mut_ptr() as *mut _,
        (prod_buf.len() * 2) as u32,
    )
    .as_bool()
    {
        let len = prod_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(prod_buf.len());
        String::from_utf16_lossy(&prod_buf[..len]).trim().to_string()
    } else {
        String::new()
    };

    let _ = CloseHandle(handle);
    if got_caps {
        Some((caps, name))
    } else {
        None
    }
}

/// Read/write HID handle opened with `FILE_FLAG_OVERLAPPED` so every transfer has a deadline.
pub struct HidDevice {
    handle: HANDLE,
    event: HANDLE,
}

// Raw kernel handles are safe to move between threads.
unsafe impl Send for HidDevice {}

impl HidDevice {
    pub fn open_rw(path: &str) -> Option<Self> {
        unsafe {
            let handle = open_raw(path, (GENERIC_READ | GENERIC_WRITE).0, true)?;
            let Ok(event) = CreateEventW(None, true, false, PCWSTR::null()) else {
                let _ = CloseHandle(handle);
                return None;
            };
            Some(Self { handle, event })
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.handle
    }

    /// Writes one output report. Returns false on error or timeout.
    pub fn write(&self, data: &[u8], timeout_ms: u32) -> bool {
        unsafe {
            let mut ov = OVERLAPPED {
                hEvent: self.event,
                ..Default::default()
            };
            let _ = ResetEvent(self.event);
            if let Err(e) = WriteFile(self.handle, Some(data), None, Some(&mut ov)) {
                if e.code() != ERROR_IO_PENDING.to_hresult() {
                    return false;
                }
            }
            self.finish(&ov, timeout_ms).is_some()
        }
    }

    /// Reads one input report into `buf`. Returns the byte count, or None on error/timeout.
    pub fn read(&self, buf: &mut [u8], timeout_ms: u32) -> Option<usize> {
        unsafe {
            let mut ov = OVERLAPPED {
                hEvent: self.event,
                ..Default::default()
            };
            let _ = ResetEvent(self.event);
            if let Err(e) = ReadFile(self.handle, Some(buf), None, Some(&mut ov)) {
                if e.code() != ERROR_IO_PENDING.to_hresult() {
                    return None;
                }
            }
            self.finish(&ov, timeout_ms).map(|n| n as usize)
        }
    }

    unsafe fn finish(&self, ov: &OVERLAPPED, timeout_ms: u32) -> Option<u32> {
        let mut transferred = 0u32;
        if WaitForSingleObject(self.event, timeout_ms) != WAIT_OBJECT_0 {
            // Cancel and wait for the cancellation to complete before `ov` goes out of scope
            let _ = CancelIoEx(self.handle, Some(ov));
            let _ = GetOverlappedResult(self.handle, ov, &mut transferred, true);
            return None;
        }
        GetOverlappedResult(self.handle, ov, &mut transferred, false).ok()?;
        Some(transferred)
    }
}

impl Drop for HidDevice {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
            let _ = CloseHandle(self.event);
        }
    }
}
