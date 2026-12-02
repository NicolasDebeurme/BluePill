//! Samsung Galaxy Buds battery (Left / Right / Case + charging flags) via Bluetooth RFCOMM/SPP.
//!
//! Supported models: Galaxy Buds (2019), Buds+, Buds Live, Buds Pro, Buds2, Buds2 Pro, Buds FE,
//! Buds3, Buds3 Pro, Buds4 / 4 Pro.
//!
//! On connect to the buds' SPP RFCOMM service, Galaxy Buds immediately push an
//! `EXTENDED_STATUS_UPDATED` (0x61) and/or `STATUS_UPDATED` (0x60) frame. We read the first
//! status frame within a short bounded timeout and immediately close the socket so zero idle
//! resources or background threads are kept alive.

use std::time::{Duration, Instant};

#[cfg(windows)]
use std::thread;

#[cfg(windows)]
use windows::core::GUID;
#[cfg(windows)]
use windows::Devices::Bluetooth::Rfcomm::RfcommDeviceService;
#[cfg(windows)]
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice};
#[cfg(windows)]
use windows::Devices::Enumeration::DeviceInformation;
#[cfg(windows)]
use windows::Foundation::{AsyncStatus, IAsyncAction};
#[cfg(windows)]
use windows::Networking::Sockets::StreamSocket;
#[cfg(windows)]
use windows::Storage::Streams::{DataReader, DataReaderLoadOperation, InputStreamOptions};

use super::{DeviceKind, EarbudBattery, WirelessDevice};

// Samsung Galaxy Buds RFCOMM SPP Service UUIDs (from GalaxyBudsClient)
#[cfg(windows)]
const UUID_SPP_NEW: GUID = GUID::from_u128(0x2E73A4AD_332D_41FC_90E2_16BEF06523F2);
#[cfg(windows)]
const UUID_SMEP_SPP: GUID = GUID::from_u128(0xF8620674_A1ED_41AB_A8B9_DE9AD655729D);
#[cfg(windows)]
const UUID_SPP_LEGACY: GUID = GUID::from_u128(0x00001102_0000_1000_8000_00805F9B34FD);
#[cfg(windows)]
const UUID_SPP_STANDARD: GUID = GUID::from_u128(0x00001101_0000_1000_8000_00805F9B34FB);

const SOM_STANDARD: u8 = 0xFD;
const EOM_STANDARD: u8 = 0xDD;
const SOM_SMEP: u8 = 0xFC;
const EOM_SMEP: u8 = 0xCC;
const SOM_LEGACY: u8 = 0xFE;
const EOM_LEGACY: u8 = 0xEE;

const MSG_STATUS_UPDATED: u8 = 0x60;
const MSG_EXTENDED_STATUS_UPDATED: u8 = 0x61;

const CONNECT_TIMEOUT: Duration = Duration::from_millis(1800);
const READ_TIMEOUT: Duration = Duration::from_millis(1600);

/// Scans connected Samsung Galaxy Buds via Bluetooth RFCOMM/SPP.
pub fn scan_galaxy_buds() -> Vec<WirelessDevice> {
    scan(false).0
}

/// Verbose version used by `--diag`.
pub fn scan_galaxy_buds_verbose() -> (Vec<WirelessDevice>, Vec<String>) {
    scan(true)
}

#[cfg(windows)]
fn scan(verbose: bool) -> (Vec<WirelessDevice>, Vec<String>) {
    let mut out = Vec::new();
    let mut log = Vec::new();
    let _ = scan_inner(&mut out, &mut log, verbose);
    (out, log)
}

#[cfg(target_os = "linux")]
fn scan(verbose: bool) -> (Vec<WirelessDevice>, Vec<String>) {
    let mut out = Vec::new();
    let mut log = Vec::new();
    scan_linux(&mut out, &mut log, verbose);
    (out, log)
}

#[cfg(target_os = "linux")]
fn scan_linux(out: &mut Vec<WirelessDevice>, log: &mut Vec<String>, verbose: bool) {
    use std::process::Command;

    // Discover connected Galaxy Buds via `bluetoothctl devices Connected`
    let Ok(output) = Command::new("bluetoothctl")
        .args(["devices", "Connected"])
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }

    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        // Format: `Device AA:BB:CC:DD:EE:FF Galaxy Buds2 Pro`
        let Some(rest) = line.trim().strip_prefix("Device ") else {
            continue;
        };
        let Some((mac_str, name_str)) = rest.split_once(' ') else {
            continue;
        };
        let name = name_str.trim().to_string();
        let low = name.to_lowercase();
        if !low.contains("galaxy buds") {
            continue;
        }
        let Some(bdaddr) = parse_mac_le(mac_str) else {
            continue;
        };

        // Try common Samsung RFCOMM channels (SDP channel is typically 1..=5, usually 1 or 2)
        let is_legacy = low.contains("galaxy buds (");
        if verbose {
            log.push(format!("\"{}\" ({}): probing Linux RFCOMM...", name, mac_str));
        }

        let mut details_opt = None;
        for ch in [1u8, 2, 3, 4, 5] {
            if let Some(d) = query_linux_rfcomm(bdaddr, ch, is_legacy, verbose, log) {
                details_opt = Some(d);
                break;
            }
        }

        let Some(details) = details_opt else {
            if verbose {
                log.push(format!("\"{}\": no RFCOMM status frame received.", name));
            }
            continue;
        };

        let buds: Vec<(u8, bool)> = [
            (details.left, details.left_charging),
            (details.right, details.right_charging),
        ]
        .into_iter()
        .filter_map(|(lvl, chg)| lvl.map(|l| (l, chg)))
        .collect();
        let pct = buds
            .iter()
            .map(|(l, _)| *l)
            .min()
            .or(details.case)
            .unwrap_or(0);
        let charging = buds.iter().any(|(_, c)| *c);

        out.push(WirelessDevice {
            id: format!("gbuds:{}", mac_str.replace(':', "")),
            name,
            kind: DeviceKind::Headset,
            battery_percent: pct,
            is_charging: charging,
            is_connected: true,
            details: Some(details),
            source: "Samsung Galaxy Buds RFCOMM",
        });
    }
}

#[cfg(target_os = "linux")]
fn parse_mac_le(mac: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = mac.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut out = [0u8; 6];
    // BlueZ sockaddr_rc stores BDADDR in little-endian byte order
    for (i, p) in parts.iter().enumerate() {
        out[5 - i] = u8::from_str_radix(p, 16).ok()?;
    }
    Some(out)
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct SockAddrRc {
    rc_family: libc::sa_family_t,
    rc_bdaddr: [u8; 6],
    rc_channel: u8,
}

#[cfg(target_os = "linux")]
fn query_linux_rfcomm(
    bdaddr: [u8; 6],
    channel: u8,
    is_legacy: bool,
    verbose: bool,
    log: &mut Vec<String>,
) -> Option<EarbudBattery> {
    const AF_BLUETOOTH: libc::c_int = 31;
    const BTPROTO_RFCOMM: libc::c_int = 3;

    let fd = unsafe {
        libc::socket(
            AF_BLUETOOTH,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK,
            BTPROTO_RFCOMM,
        )
    };
    if fd < 0 {
        return None;
    }

    let addr = SockAddrRc {
        rc_family: AF_BLUETOOTH as libc::sa_family_t,
        rc_bdaddr: bdaddr,
        rc_channel: channel,
    };

    let rc = unsafe {
        libc::connect(
            fd,
            &addr as *const SockAddrRc as *const libc::sockaddr,
            std::mem::size_of::<SockAddrRc>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLOUT,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, CONNECT_TIMEOUT.as_millis() as libc::c_int) };
        if ready <= 0 || (pfd.revents & libc::POLLOUT) == 0 {
            unsafe { libc::close(fd) };
            return None;
        }
        let mut so_err: libc::c_int = 0;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                &mut so_err as *mut _ as *mut _,
                &mut len,
            );
        }
        if so_err != 0 {
            unsafe { libc::close(fd) };
            return None;
        }
    }

    let deadline = Instant::now() + READ_TIMEOUT;
    let mut accum = Vec::with_capacity(256);
    let mut chunk = [0u8; 256];
    let mut best: Option<EarbudBattery> = None;

    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, rem.as_millis().max(1) as libc::c_int) };
        if ready <= 0 || (pfd.revents & libc::POLLIN) == 0 {
            break;
        }
        let n = unsafe { libc::read(fd, chunk.as_mut_ptr() as *mut _, chunk.len()) };
        if n <= 0 {
            break;
        }
        accum.extend_from_slice(&chunk[..n as usize]);

        for (msg_id, payload, legacy_frame) in extract_frames(&mut accum) {
            if verbose {
                log.push(format!(
                    "    ch {} rx msg 0x{:02X} ({} bytes)",
                    channel,
                    msg_id,
                    payload.len()
                ));
            }
            if let Some(parsed) = parse_status_payload(msg_id, &payload, is_legacy || legacy_frame)
            {
                best = Some(parsed);
                if msg_id == MSG_STATUS_UPDATED {
                    break;
                }
            }
        }
        if best.is_some() {
            break;
        }
    }

    unsafe { libc::close(fd) };
    best
}

#[cfg(windows)]
fn scan_inner(
    out: &mut Vec<WirelessDevice>,
    log: &mut Vec<String>,
    verbose: bool,
) -> windows::core::Result<()> {
    let aqs = BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
        BluetoothConnectionStatus::Connected,
    )?;
    let infos = DeviceInformation::FindAllAsyncAqsFilter(&aqs)?.get()?;

    for i in 0..infos.Size()? {
        let Ok(info) = infos.GetAt(i) else {
            continue;
        };
        let Ok(name_h) = info.Name() else {
            continue;
        };
        let name = name_h.to_string_lossy();
        let low = name.to_lowercase();
        if !low.contains("buds") {
            continue;
        }
        let Ok(dev_id) = info.Id() else {
            continue;
        };
        let Ok(bt_dev) = BluetoothDevice::FromIdAsync(&dev_id)?.get() else {
            continue;
        };
        let Ok(rfcomm_res) = bt_dev.GetRfcommServicesAsync()?.get() else {
            continue;
        };
        let Ok(services) = rfcomm_res.Services() else {
            continue;
        };

        // Pick Samsung's SPP service (only allow generic 0x1101 SPP if the device explicitly says "galaxy buds")
        let allow_standard_spp = low.contains("galaxy buds");
        let Some((service, is_legacy)) = pick_samsung_service(&services, allow_standard_spp) else {
            if verbose {
                log.push(format!("\"{}\": no Samsung SPP RFCOMM service found.", name));
            }
            continue;
        };

        if verbose {
            log.push(format!(
                "\"{}\" (legacy={}): querying RFCOMM status...",
                name, is_legacy
            ));
        }

        let Some(details) = query_buds_rfcomm(&service, is_legacy, verbose, log) else {
            if verbose {
                log.push(format!(
                    "\"{}\": RFCOMM open/read timed out or busy (another app connected?).",
                    name
                ));
            }
            continue;
        };

        // Pill shows the lowest active earbud so you know when the first bud will run out
        let buds: Vec<(u8, bool)> = [
            (details.left, details.left_charging),
            (details.right, details.right_charging),
        ]
        .into_iter()
        .filter_map(|(lvl, chg)| lvl.map(|l| (l, chg)))
        .collect();
        let pct = buds
            .iter()
            .map(|(l, _)| *l)
            .min()
            .or(details.case)
            .unwrap_or(0);
        let charging = buds.iter().any(|(_, c)| *c);

        if verbose {
            log.push(format!(
                "\"{}\": L={:?}% (chg={}) R={:?}% (chg={}) Case={:?}% (chg={})",
                name,
                details.left,
                details.left_charging,
                details.right,
                details.right_charging,
                details.case,
                details.case_charging
            ));
        }

        let id = bt_dev
            .BluetoothAddress()
            .map(|addr| format!("gbuds:{:012X}", addr))
            .unwrap_or_else(|_| format!("gbuds:{}", low));

        out.push(WirelessDevice {
            id,
            name,
            kind: DeviceKind::Headset,
            battery_percent: pct,
            is_charging: charging,
            is_connected: true,
            details: Some(details),
            source: "Samsung Galaxy Buds RFCOMM",
        });
    }

    Ok(())
}

#[cfg(windows)]
fn pick_samsung_service(
    services: &windows::Foundation::Collections::IVectorView<RfcommDeviceService>,
    allow_standard_spp: bool,
) -> Option<(RfcommDeviceService, bool)> {
    let mut fallback: Option<(RfcommDeviceService, bool)> = None;
    let count = services.Size().unwrap_or(0);
    for idx in 0..count {
        let Ok(svc) = services.GetAt(idx) else {
            continue;
        };
        let Ok(uuid) = svc.ServiceId().and_then(|s| s.Uuid()) else {
            continue;
        };
        if uuid == UUID_SPP_NEW {
            return Some((svc, false));
        } else if uuid == UUID_SMEP_SPP && fallback.is_none() {
            fallback = Some((svc, false));
        } else if uuid == UUID_SPP_LEGACY && fallback.is_none() {
            fallback = Some((svc, true));
        } else if allow_standard_spp && uuid == UUID_SPP_STANDARD && fallback.is_none() {
            fallback = Some((svc, false));
        }
    }
    fallback
}

#[cfg(windows)]
fn query_buds_rfcomm(
    service: &RfcommDeviceService,
    is_legacy: bool,
    verbose: bool,
    log: &mut Vec<String>,
) -> Option<EarbudBattery> {
    let host = service.ConnectionHostName().ok()?;
    let svc_name = service.ConnectionServiceName().ok()?;
    let socket = StreamSocket::new().ok()?;

    let connect_op = socket.ConnectAsync(&host, &svc_name).ok()?;
    if !wait_action(&connect_op, CONNECT_TIMEOUT) {
        let _ = socket.Close();
        return None;
    }

    let input = socket.InputStream().ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let _ = reader.SetInputStreamOptions(InputStreamOptions::Partial);

    let deadline = Instant::now() + READ_TIMEOUT;
    let mut accum: Vec<u8> = Vec::with_capacity(256);
    let mut best: Option<EarbudBattery> = None;

    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let Ok(load_op) = reader.LoadAsync(256) else {
            break;
        };
        let Some(loaded) = wait_load(&load_op, remaining) else {
            break;
        };
        if loaded == 0 {
            break;
        }
        let mut chunk = vec![0u8; loaded as usize];
        if reader.ReadBytes(&mut chunk).is_err() {
            break;
        }
        accum.extend_from_slice(&chunk);

        for (msg_id, payload, legacy_frame) in extract_frames(&mut accum) {
            if verbose {
                log.push(format!(
                    "    rx msg 0x{:02X} ({} bytes, legacy={})",
                    msg_id,
                    payload.len(),
                    legacy_frame
                ));
            }
            if let Some(parsed) = parse_status_payload(msg_id, &payload, is_legacy || legacy_frame)
            {
                best = Some(parsed);
                // STATUS_UPDATED (0x60) includes charging flags on Buds2+; stop immediately once we have it
                if msg_id == MSG_STATUS_UPDATED {
                    break;
                }
            }
        }

        if best.is_some() {
            break;
        }
    }

    let _ = reader.DetachStream();
    let _ = socket.Close();
    best
}

#[cfg(windows)]
fn wait_action(op: &IAsyncAction, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match op.Status() {
            Ok(AsyncStatus::Completed) => return op.GetResults().is_ok(),
            Ok(AsyncStatus::Started) => {
                if Instant::now() >= deadline {
                    let _ = op.Cancel();
                    return false;
                }
                thread::sleep(Duration::from_millis(20));
            }
            _ => return false,
        }
    }
}

#[cfg(windows)]
fn wait_load(op: &DataReaderLoadOperation, timeout: Duration) -> Option<u32> {
    let deadline = Instant::now() + timeout;
    loop {
        match op.Status() {
            Ok(AsyncStatus::Completed) => return op.GetResults().ok(),
            Ok(AsyncStatus::Started) => {
                if Instant::now() >= deadline {
                    let _ = op.Cancel();
                    return None;
                }
                thread::sleep(Duration::from_millis(20));
            }
            _ => return None,
        }
    }
}

/// Extracts complete, CRC-validated Samsung SPP frames from `buf`.
/// Returns `(msg_id, payload, is_legacy_frame)`.
fn extract_frames(buf: &mut Vec<u8>) -> Vec<(u8, Vec<u8>, bool)> {
    let mut frames = Vec::new();
    let mut pos = 0usize;

    while pos < buf.len() {
        let som = buf[pos];
        let (expected_eom, legacy) = match som {
            SOM_STANDARD => (EOM_STANDARD, false),
            SOM_SMEP => (EOM_SMEP, false),
            SOM_LEGACY => (EOM_LEGACY, true),
            _ => {
                pos += 1;
                continue;
            }
        };

        if buf.len() - pos < 6 {
            break; // wait for more bytes
        }

        let size: usize = if legacy {
            buf[pos + 2] as usize
        } else {
            (u16::from_le_bytes([buf[pos + 1], buf[pos + 2]]) & 0x03FF) as usize
        };

        if size < 3 || size > 512 {
            pos += 1;
            continue;
        }

        let total = 3 + size + 1;
        if buf.len() - pos < total {
            break; // incomplete frame, keep tail for next read
        }

        if buf[pos + total - 1] != expected_eom {
            pos += 1;
            continue;
        }

        let payload_len = size - 3;
        let msg_id = buf[pos + 3];
        let payload = &buf[pos + 4..pos + 4 + payload_len];
        let crc1 = buf[pos + 4 + payload_len];
        let crc2 = buf[pos + 5 + payload_len];

        // Verify CRC16-CCITT (GalaxyBudsClient swaps crc1/crc2 at the end of [msg_id, payload...])
        let mut crc_input = Vec::with_capacity(size);
        crc_input.push(msg_id);
        crc_input.extend_from_slice(payload);
        crc_input.push(crc2);
        crc_input.push(crc1);

        if crc16_ccitt(&crc_input) == 0 {
            frames.push((msg_id, payload.to_vec(), legacy));
            pos += total;
        } else {
            pos += 1;
        }
    }

    if pos > 0 {
        buf.drain(..pos);
    }
    frames
}

/// Parses `STATUS_UPDATED` (0x60) and `EXTENDED_STATUS_UPDATED` (0x61) payloads.
fn parse_status_payload(msg_id: u8, payload: &[u8], legacy: bool) -> Option<EarbudBattery> {
    match msg_id {
        MSG_STATUS_UPDATED => {
            if payload.len() < 6 {
                return None;
            }
            let raw_l = payload[1];
            let raw_r = payload[2];
            let coupled = payload[3] != 0;
            let case_raw = if !legacy && payload.len() >= 7 {
                payload[6]
            } else {
                0xFF
            };
            let (l_chg, r_chg, c_chg) = if !legacy && payload.len() >= 8 {
                let st = payload[7];
                ((st & 0x10) != 0, (st & 0x04) != 0, (st & 0x01) != 0)
            } else {
                (false, false, false)
            };
            build_earbud_battery(raw_l, raw_r, coupled, case_raw, l_chg, r_chg, c_chg)
        }
        MSG_EXTENDED_STATUS_UPDATED => {
            if payload.len() < 6 {
                return None;
            }
            let raw_l = payload[2];
            let raw_r = payload[3];
            let coupled = payload[4] != 0;
            let case_raw = if !legacy && payload.len() >= 8 {
                payload[7]
            } else {
                0xFF
            };
            // PlacementStates::Charging == 4 or InOpenCase/InClosedCase depending on model;
            // we keep charging flags false here unless confirmed by STATUS_UPDATED.
            build_earbud_battery(raw_l, raw_r, coupled, case_raw, false, false, false)
        }
        _ => None,
    }
}

fn build_earbud_battery(
    raw_l: u8,
    raw_r: u8,
    coupled: bool,
    case_raw: u8,
    left_charging: bool,
    right_charging: bool,
    case_charging: bool,
) -> Option<EarbudBattery> {
    let valid_bud = |v: u8| if v > 0 && v <= 100 { Some(v) } else { None };
    let mut left = valid_bud(raw_l);
    let mut right = valid_bud(raw_r);
    // If both are coupled and one actually reached 0% while connected, still keep valid 0..=100
    if coupled && left.is_none() && raw_l == 0 && right.is_some() {
        left = None;
    }
    if coupled && right.is_none() && raw_r == 0 && left.is_some() {
        right = None;
    }
    // Case reports 101 (0x65) or 0 when unavailable / lid closed
    let case = if case_raw > 0 && case_raw <= 100 {
        Some(case_raw)
    } else {
        None
    };

    if left.is_none() && right.is_none() && case.is_none() {
        return None;
    }

    Some(EarbudBattery {
        left,
        right,
        case,
        left_charging,
        right_charging,
        case_charging,
    })
}

/// CRC16-CCITT (poly 0x1021, init 0x0000) used by Samsung Galaxy Buds SPP framing.
fn crc16_ccitt(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_standard_frame(msg_id: u8, payload: &[u8]) -> Vec<u8> {
        let size = (1 + payload.len() + 2) as u16;
        let mut crc_src = Vec::with_capacity(1 + payload.len());
        crc_src.push(msg_id);
        crc_src.extend_from_slice(payload);
        let crc = crc16_ccitt(&crc_src);
        let crc_bytes = crc.to_le_bytes();

        let mut frame = Vec::with_capacity(4 + size as usize);
        frame.push(SOM_STANDARD);
        frame.extend_from_slice(&size.to_le_bytes());
        frame.push(msg_id);
        frame.extend_from_slice(payload);
        frame.extend_from_slice(&crc_bytes);
        frame.push(EOM_STANDARD);
        frame
    }

    #[test]
    fn crc_matches_galaxybudsclient_reference_vector() {
        // Real packet documented in GalaxyBudsClient/Utils/Crc16.cs (with crc bytes swapped at end)
        let sample = [
            0x61, 0x02, 0x00, 0x4B, 0x5F, 0x01, 0x00, 0x00, 0x00, 0x01, 0x05, 0x00, 0x02, 0x00,
            0x13, 0xF3, 0x0F,
        ];
        assert_eq!(crc16_ccitt(&sample), 0);
    }

    #[test]
    fn decodes_status_updated_with_case_and_charging() {
        // rev=1, L=85%, R=90%, coupled=1, main=0, placement=0x11, case=65%, chg=0x11 (L + Case)
        let payload = [0x01, 85, 90, 1, 0, 0x11, 65, 0x11];
        let mut raw = encode_standard_frame(MSG_STATUS_UPDATED, &payload);
        let frames = extract_frames(&mut raw);
        assert_eq!(frames.len(), 1);
        assert!(raw.is_empty());

        let bat = parse_status_payload(frames[0].0, &frames[0].1, frames[0].2).unwrap();
        assert_eq!(bat.left, Some(85));
        assert_eq!(bat.right, Some(90));
        assert_eq!(bat.case, Some(65));
        assert!(bat.left_charging);
        assert!(!bat.right_charging);
        assert!(bat.case_charging);
    }

    #[test]
    fn decodes_extended_status_with_unknown_case() {
        // rev=2, ear=0, L=75%, R=95%, coupled=1, main=0, placement=0x11, case=101 (unavailable)
        let payload = [0x02, 0x00, 75, 95, 1, 0, 0x11, 101];
        let mut raw = encode_standard_frame(MSG_EXTENDED_STATUS_UPDATED, &payload);
        let frames = extract_frames(&mut raw);
        assert_eq!(frames.len(), 1);

        let bat = parse_status_payload(frames[0].0, &frames[0].1, frames[0].2).unwrap();
        assert_eq!(bat.left, Some(75));
        assert_eq!(bat.right, Some(95));
        assert_eq!(bat.case, None);
    }
}
