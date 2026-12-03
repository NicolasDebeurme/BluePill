//! Cross-platform timeout-bounded HID enumeration & I/O helpers.
//!
//! - **Windows**: SetupDi + `HidD_*` + `FILE_FLAG_OVERLAPPED` (`WaitForSingleObject` + `CancelIoEx`).
//! - **Linux**: `/sys/class/hidraw` + pure-Rust HID report descriptor parser + `/dev/hidraw*` with `poll()`.
//!
//! Both backends present identical report byte layouts (`buf[0]` is always the Report ID, `0x00`
//! when the device uses unnumbered reports) so every protocol in `hidpp.rs` and `hid_brands.rs`
//! runs identically on Windows and Linux without code duplication.

/// OS-agnostic description of one HID top-level interface/collection.
pub struct HidInterface {
    pub path: String,
    pub low_path: String,
    pub vid: u16,
    pub pid: u16,
    pub interface_num: Option<u8>,
    pub usage_page: u16,
    pub usage: u16,
    pub out_len: usize,
    pub in_len: usize,
    pub feat_len: usize,
    pub has_report_ids: bool,
    pub product: String,
}

#[cfg(windows)]
mod platform {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
    };
    use windows::Win32::Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetProductString, HidD_SetFeature, HidP_GetCaps, HIDP_CAPS, HIDP_STATUS_SUCCESS,
        PHIDP_PREPARSED_DATA,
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

    use super::HidInterface;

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
                    interface_num: parse_mi(&low_path),
                    usage_page: caps.UsagePage,
                    usage: caps.Usage,
                    out_len: caps.OutputReportByteLength as usize,
                    in_len: caps.InputReportByteLength as usize,
                    feat_len: caps.FeatureReportByteLength as usize,
                    has_report_ids: true, // Windows always includes report ID byte 0
                    path,
                    low_path,
                    vid,
                    pid,
                    product,
                });
            }

            let _ = SetupDiDestroyDeviceInfoList(hdevinfo);
        }
        out
    }

    fn parse_vid_pid(low_path: &str) -> Option<(u16, u16)> {
        let v_idx = low_path.find("vid_")?;
        let p_idx = low_path.find("pid_")?;
        let vid = u16::from_str_radix(low_path.get(v_idx + 4..v_idx + 8)?, 16).ok()?;
        let pid = u16::from_str_radix(low_path.get(p_idx + 4..p_idx + 8)?, 16).ok()?;
        Some((vid, pid))
    }

    fn parse_mi(low_path: &str) -> Option<u8> {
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

    pub struct HidDevice {
        handle: HANDLE,
        event: HANDLE,
    }

    unsafe impl Send for HidDevice {}

    impl HidDevice {
        pub fn open_rw(path: &str, _has_report_ids: bool) -> Option<Self> {
            Self::open_with_access(path, (GENERIC_READ | GENERIC_WRITE).0)
        }

        pub fn open_ro(path: &str, _has_report_ids: bool) -> Option<Self> {
            Self::open_with_access(path, GENERIC_READ.0)
        }

        fn open_with_access(path: &str, access: u32) -> Option<Self> {
            unsafe {
                let handle = open_raw(path, access, true)?;
                let Ok(event) = CreateEventW(None, true, false, PCWSTR::null()) else {
                    let _ = CloseHandle(handle);
                    return None;
                };
                Some(Self { handle, event })
            }
        }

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

        pub fn set_feature(&self, data: &[u8]) -> bool {
            unsafe {
                HidD_SetFeature(self.handle, data.as_ptr() as *const _, data.len() as u32).as_bool()
            }
        }

        pub fn get_feature(&self, buf: &mut [u8]) -> bool {
            unsafe {
                HidD_GetFeature(self.handle, buf.as_mut_ptr() as *mut _, buf.len() as u32).as_bool()
            }
        }

        unsafe fn finish(&self, ov: &OVERLAPPED, timeout_ms: u32) -> Option<u32> {
            let mut transferred = 0u32;
            if WaitForSingleObject(self.event, timeout_ms) != WAIT_OBJECT_0 {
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
}

#[cfg(target_os = "linux")]
mod platform {
    use std::ffi::CString;
    use std::fs;
    use std::path::Path;

    use super::{parse_hid_report_descriptor, HidInterface};

    pub fn enumerate_hid_interfaces(vid_filter: Option<&[u16]>) -> Vec<HidInterface> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir("/sys/class/hidraw") else {
            return out;
        };

        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("hidraw") {
                continue;
            }
            let dev_dir = entry.path().join("device");
            let Ok(uevent) = fs::read_to_string(dev_dir.join("uevent")) else {
                continue;
            };
            let Some((vid, pid, product)) = parse_hid_uevent(&uevent) else {
                continue;
            };
            if let Some(filter) = vid_filter {
                if !filter.contains(&vid) {
                    continue;
                }
            }

            let iface_num = read_usb_interface_number(&dev_dir);
            let rdesc = fs::read(dev_dir.join("report_descriptor")).unwrap_or_default();
            let parsed = parse_hid_report_descriptor(&rdesc);
            let path = format!("/dev/{}", name);
            let low_path = format!("vid_{:04x}&pid_{:04x}#{}", vid, pid, name);

            out.push(HidInterface {
                path,
                low_path,
                vid,
                pid,
                interface_num: iface_num,
                usage_page: parsed.usage_page,
                usage: parsed.usage,
                out_len: parsed.out_len,
                in_len: parsed.in_len,
                feat_len: parsed.feat_len,
                has_report_ids: parsed.has_report_ids,
                product,
            });
        }
        out
    }

    fn parse_hid_uevent(content: &str) -> Option<(u16, u16, String)> {
        let mut vid_pid: Option<(u16, u16)> = None;
        let mut name = String::new();
        for line in content.lines() {
            if let Some(val) = line.strip_prefix("HID_ID=") {
                // Format: BBBB:VVVVVVVV:PPPPPPPP
                let mut parts = val.split(':');
                let _bus = parts.next()?;
                let v = u32::from_str_radix(parts.next()?, 16).ok()? as u16;
                let p = u32::from_str_radix(parts.next()?, 16).ok()? as u16;
                vid_pid = Some((v, p));
            } else if let Some(val) = line.strip_prefix("HID_NAME=") {
                name = val.trim().to_string();
            }
        }
        vid_pid.map(|(v, p)| (v, p, name))
    }

    fn read_usb_interface_number(dev_dir: &Path) -> Option<u8> {
        let canonical = fs::canonicalize(dev_dir).ok()?;
        let parent = canonical.parent()?;
        let raw = fs::read_to_string(parent.join("bInterfaceNumber")).ok()?;
        u8::from_str_radix(raw.trim(), 16).ok()
    }

    fn ioc_hid_feature(nr: u8, len: usize) -> libc::c_ulong {
        // Linux asm-generic _IOWR('H', nr, len)
        ((3u64 << 30) | ((len as u64 & 0x3FFF) << 16) | ((b'H' as u64) << 8) | (nr as u64))
            as libc::c_ulong
    }

    pub struct HidDevice {
        fd: libc::c_int,
        has_report_ids: bool,
    }

    impl HidDevice {
        pub fn open_rw(path: &str, has_report_ids: bool) -> Option<Self> {
            Self::open_flags(path, libc::O_RDWR | libc::O_NONBLOCK, has_report_ids)
        }

        pub fn open_ro(path: &str, has_report_ids: bool) -> Option<Self> {
            Self::open_flags(path, libc::O_RDONLY | libc::O_NONBLOCK, has_report_ids)
        }

        fn open_flags(path: &str, flags: libc::c_int, has_report_ids: bool) -> Option<Self> {
            let cpath = CString::new(path).ok()?;
            let fd = unsafe { libc::open(cpath.as_ptr(), flags) };
            if fd < 0 {
                None
            } else {
                Some(Self { fd, has_report_ids })
            }
        }

        pub fn write(&self, data: &[u8], timeout_ms: u32) -> bool {
            let mut pfd = libc::pollfd {
                fd: self.fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms as libc::c_int) };
            if ready <= 0 {
                return false;
            }
            let n = unsafe { libc::write(self.fd, data.as_ptr() as *const _, data.len()) };
            n > 0
        }

        pub fn read(&self, buf: &mut [u8], timeout_ms: u32) -> Option<usize> {
            if buf.is_empty() {
                return None;
            }
            let mut pfd = libc::pollfd {
                fd: self.fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms as libc::c_int) };
            if ready <= 0 || (pfd.revents & libc::POLLIN) == 0 {
                return None;
            }

            if self.has_report_ids {
                let n = unsafe { libc::read(self.fd, buf.as_mut_ptr() as *mut _, buf.len()) };
                if n > 0 {
                    Some(n as usize)
                } else {
                    None
                }
            } else {
                // Match Windows ReadFile layout: prepend Report ID 0x00 when unnumbered
                if buf.len() < 2 {
                    return None;
                }
                buf[0] = 0x00;
                let n = unsafe {
                    libc::read(
                        self.fd,
                        buf[1..].as_mut_ptr() as *mut _,
                        buf.len() - 1,
                    )
                };
                if n > 0 {
                    Some(n as usize + 1)
                } else {
                    None
                }
            }
        }

        pub fn set_feature(&self, data: &[u8]) -> bool {
            let req = ioc_hid_feature(0x06, data.len());
            unsafe { libc::ioctl(self.fd, req as _, data.as_ptr()) >= 0 }
        }

        pub fn get_feature(&self, buf: &mut [u8]) -> bool {
            let req = ioc_hid_feature(0x07, buf.len());
            unsafe { libc::ioctl(self.fd, req as _, buf.as_mut_ptr()) >= 0 }
        }
    }

    impl Drop for HidDevice {
        fn drop(&mut self) {
            unsafe {
                libc::close(self.fd);
            }
        }
    }
}

pub use platform::{enumerate_hid_interfaces, HidDevice};

/// Parsed summary of a raw USB HID report descriptor (used on Linux and tested cross-platform).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedReportDesc {
    pub usage_page: u16,
    pub usage: u16,
    pub in_len: usize,
    pub out_len: usize,
    pub feat_len: usize,
    pub has_report_ids: bool,
}

/// Minimal pure-Rust USB HID Report Descriptor parser.
/// Computes the top-level usage page/usage and max Input/Output/Feature report byte lengths
/// (including the 1-byte Report ID prefix, matching Windows `HIDP_CAPS`).
#[cfg_attr(windows, allow(dead_code))]
pub fn parse_hid_report_descriptor(desc: &[u8]) -> ParsedReportDesc {
    let mut out = ParsedReportDesc::default();
    let mut cur_usage_page: u16 = 0;
    let mut first_usage: Option<u16> = None;
    let mut depth: i32 = 0;
    let mut report_size: u32 = 0;
    let mut report_count: u32 = 0;
    let mut cur_report_id: u8 = 0;

    // Accumulate bit counts per (report_id) for Input, Output, Feature
    let mut in_bits: std::collections::HashMap<u8, u32> = std::collections::HashMap::new();
    let mut out_bits: std::collections::HashMap<u8, u32> = std::collections::HashMap::new();
    let mut feat_bits: std::collections::HashMap<u8, u32> = std::collections::HashMap::new();

    let mut i = 0usize;
    while i < desc.len() {
        let prefix = desc[i];
        i += 1;
        if prefix == 0xFE {
            // Long item: [0xFE, data_len, long_tag, data...]
            if i + 1 >= desc.len() {
                break;
            }
            let len = desc[i] as usize;
            i = (i + 2 + len).min(desc.len());
            continue;
        }
        let size_code = prefix & 0x03;
        let data_len = match size_code {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        if i + data_len > desc.len() {
            break;
        }
        let mut val: u32 = 0;
        for b in 0..data_len {
            val |= (desc[i + b] as u32) << (8 * b);
        }
        i += data_len;

        let item_type = (prefix >> 2) & 0x03;
        let tag = (prefix >> 4) & 0x0F;

        match (item_type, tag) {
            // Global items (type == 1)
            (1, 0x00) => {
                cur_usage_page = val as u16;
                // Prefer a vendor-defined usage page if this descriptor contains multiple TLCs
                if out.usage_page == 0 || (cur_usage_page >= 0xFF00 && out.usage_page < 0xFF00) {
                    out.usage_page = cur_usage_page;
                }
            }
            (1, 0x07) => report_size = val,
            (1, 0x08) => {
                cur_report_id = val as u8;
                out.has_report_ids = true;
            }
            (1, 0x09) => report_count = val,
            // Local items (type == 2)
            (2, 0x00) => {
                if depth == 0 && first_usage.is_none() {
                    first_usage = Some(val as u16);
                }
            }
            // Main items (type == 0)
            (0, 0x0A) => {
                // Collection
                if depth == 0 {
                    if let Some(u) = first_usage.take() {
                        if out.usage == 0 || cur_usage_page >= 0xFF00 {
                            out.usage = u;
                        }
                    }
                }
                depth += 1;
            }
            (0, 0x0C) => {
                // End Collection
                depth = (depth - 1).max(0);
            }
            (0, 0x08) => {
                *in_bits.entry(cur_report_id).or_insert(0) += report_size * report_count;
            }
            (0, 0x09) => {
                *out_bits.entry(cur_report_id).or_insert(0) += report_size * report_count;
            }
            (0, 0x0B) => {
                *feat_bits.entry(cur_report_id).or_insert(0) += report_size * report_count;
            }
            _ => {}
        }
    }

    let max_bytes = |map: &std::collections::HashMap<u8, u32>| -> usize {
        map.values()
            .copied()
            .max()
            .filter(|&bits| bits > 0)
            .map(|bits| bits.div_ceil(8) as usize + 1) // +1 for Report ID byte (matches Windows HIDP_CAPS)
            .unwrap_or(0)
    };

    out.in_len = max_bytes(&in_bits);
    out.out_len = max_bytes(&out_bits);
    out.feat_len = max_bytes(&feat_bits);
    out
}

#[cfg(test)]
mod tests {
    use super::parse_hid_report_descriptor;

    #[test]
    fn parses_logitech_hidpp_long_descriptor() {
        // Usage Page (0xFF43), Usage (0x0202), Collection (Application),
        // Report ID (0x11), Report Size (8), Report Count (19), Input, Output, End Collection
        let desc = [
            0x06, 0x43, 0xFF, 0x0A, 0x02, 0x02, 0xA1, 0x01, 0x85, 0x11, 0x75, 0x08, 0x95, 0x13,
            0x81, 0x00, 0x91, 0x00, 0xC0,
        ];
        let parsed = parse_hid_report_descriptor(&desc);
        assert_eq!(parsed.usage_page, 0xFF43);
        assert_eq!(parsed.usage, 0x0202);
        assert_eq!(parsed.in_len, 20);
        assert_eq!(parsed.out_len, 20);
        assert!(parsed.has_report_ids);
    }

    #[test]
    fn parses_unnumbered_steelseries_vendor_descriptor() {
        // Usage Page (0xFFC0), Usage (0x01), Collection (Application),
        // Report Size (8), Report Count (64), Input, Output, End Collection
        let desc = [
            0x06, 0xC0, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x75, 0x08, 0x95, 0x40, 0x81, 0x02, 0x91,
            0x02, 0xC0,
        ];
        let parsed = parse_hid_report_descriptor(&desc);
        assert_eq!(parsed.usage_page, 0xFFC0);
        assert_eq!(parsed.usage, 0x01);
        assert_eq!(parsed.in_len, 65);
        assert_eq!(parsed.out_len, 65);
        assert!(!parsed.has_report_ids);
    }

    #[test]
    fn parses_logitech_centurion_0x51_descriptor() {
        // Usage Page (0xFFA0), Usage (0x01), Collection (Application),
        // Report ID (0x51), Report Size (8), Report Count (63), Input, Output, End Collection
        let desc = [
            0x06, 0xA0, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x51, 0x75, 0x08, 0x95, 0x3F, 0x81,
            0x00, 0x91, 0x00, 0xC0,
        ];
        let parsed = parse_hid_report_descriptor(&desc);
        assert_eq!(parsed.usage_page, 0xFFA0);
        assert_eq!(parsed.usage, 0x0001);
        assert_eq!(parsed.in_len, 64);
        assert_eq!(parsed.out_len, 64);
        assert!(parsed.has_report_ids);
    }
}
