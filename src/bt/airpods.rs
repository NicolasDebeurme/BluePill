//! AirPods / Beats battery via Apple "Proximity Pairing" BLE advertisements.
//!
//! Windows does not expose AirPods battery levels (no `DEVPKEY_Bluetooth_Battery`, no GATT battery
//! service). The buds, however, keep broadcasting Apple manufacturer data (company 0x004C, message
//! type 0x07) containing left/right/case levels in 10 % steps, which is what iOS uses for its popup.
//!
//! To respect the 0 % idle CPU budget, the BLE watcher only runs while a paired AirPods/Beats device
//! is actually connected, uses passive scanning and an OS-side byte-pattern filter so that only
//! proximity-pairing frames ever reach our callback.

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use windows::Devices::Bluetooth::Advertisement::{
    BluetoothLEAdvertisementBytePattern, BluetoothLEAdvertisementReceivedEventArgs,
    BluetoothLEAdvertisementWatcher, BluetoothLEAdvertisementWatcherStatus,
    BluetoothLEScanningMode,
};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter};

use super::{DeviceKind, EarbudBattery, WirelessDevice};

const APPLE_COMPANY_ID: u16 = 0x004C;
const PROXIMITY_PAIRING: u8 = 0x07;
const PROXIMITY_PAIRING_LEN: u8 = 0x19;
/// Ignore far-away AirPods (somebody else's in the same room/office)
const MIN_RSSI_DBM: i16 = -85;
/// A reading older than this is considered stale
const READING_TTL: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug)]
pub struct PodsReading {
    pub model: u16,
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
    pub left_charging: bool,
    pub right_charging: bool,
    pub case_charging: bool,
    rssi: i16,
    at: Instant,
}

static WATCHER: Mutex<Option<BluetoothLEAdvertisementWatcher>> = Mutex::new(None);
static LATEST: Mutex<Option<PodsReading>> = Mutex::new(None);

/// Returns battery entries for connected AirPods / Beats. `first_wait_ms` is how long to wait for a
/// first advertisement right after the watcher was started (call from a background thread only).
pub fn scan_airpods(first_wait_ms: u64) -> Vec<WirelessDevice> {
    let connected = connected_apple_audio_devices();
    if connected.is_empty() {
        stop_watcher();
        if let Ok(mut latest) = LATEST.lock() {
            *latest = None;
        }
        return Vec::new();
    }

    let started_now = ensure_watcher();
    let mut reading = fresh_reading();
    if reading.is_none() && started_now && first_wait_ms > 0 {
        let deadline = Instant::now() + Duration::from_millis(first_wait_ms);
        while reading.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
            reading = fresh_reading();
        }
    }
    let Some(r) = reading else {
        return Vec::new();
    };

    // Buds level = weakest available bud (what actually runs out first)
    let buds: Vec<(u8, bool)> = [(r.left, r.left_charging), (r.right, r.right_charging)]
        .into_iter()
        .filter_map(|(lvl, chg)| lvl.map(|l| (l, chg)))
        .collect();
    let Some(&(pct, _)) = buds.iter().min_by_key(|(l, _)| *l) else {
        return Vec::new();
    };
    let charging = buds.iter().any(|(_, c)| *c);

    // Most people have a single pair connected; attach the reading to the first one
    let name = connected[0].clone();
    vec![WirelessDevice {
        id: format!("airpods:{}", name.to_lowercase()),
        name,
        kind: DeviceKind::Headset,
        battery_percent: pct,
        is_charging: charging,
        is_connected: true,
        details: Some(EarbudBattery {
            left: r.left,
            right: r.right,
            case: r.case,
            left_charging: r.left_charging,
            right_charging: r.right_charging,
            case_charging: r.case_charging,
        }),
        source: "Apple BLE Advertisement",
    }]
}

/// Last decoded advertisement (for `--diag`).
pub fn latest_reading() -> Option<PodsReading> {
    fresh_reading()
}

pub fn model_name(model: u16) -> &'static str {
    match model {
        0x0220 => "AirPods (1st gen)",
        0x0F20 => "AirPods (2nd gen)",
        0x1320 => "AirPods (3rd gen)",
        0x1920 | 0x1B20 => "AirPods 4",
        0x0E20 => "AirPods Pro",
        0x1420 | 0x2420 => "AirPods Pro 2",
        0x0A20 | 0x1F20 => "AirPods Max",
        0x0320 => "Powerbeats3",
        0x0B20 => "Powerbeats Pro",
        0x0520 => "BeatsX",
        0x0620 => "Beats Solo3",
        0x0920 => "Beats Studio3",
        0x1020 => "Beats Flex",
        0x1120 => "Beats Studio Buds",
        0x1220 => "Beats Fit Pro",
        _ => "AirPods / Beats",
    }
}

fn fresh_reading() -> Option<PodsReading> {
    let latest = LATEST.lock().ok()?;
    latest.filter(|r| r.at.elapsed() < READING_TTL)
}

fn is_apple_audio_name(name: &str) -> bool {
    let low = name.to_lowercase();
    low.contains("airpods") || low.contains("beats")
}

/// Names of currently connected classic-Bluetooth AirPods / Beats devices.
fn connected_apple_audio_devices() -> Vec<String> {
    let inner = || -> windows::core::Result<Vec<String>> {
        let aqs = BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
            BluetoothConnectionStatus::Connected,
        )?;
        let infos = DeviceInformation::FindAllAsyncAqsFilter(&aqs)?.get()?;
        let mut names = Vec::new();
        for i in 0..infos.Size()? {
            let Ok(info) = infos.GetAt(i) else {
                continue;
            };
            let Ok(name) = info.Name() else {
                continue;
            };
            let name = name.to_string_lossy();
            if is_apple_audio_name(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    };
    inner().unwrap_or_default()
}

/// Starts the BLE watcher if needed. Returns true if it was (re)started by this call.
fn ensure_watcher() -> bool {
    let Ok(mut guard) = WATCHER.lock() else {
        return false;
    };
    if let Some(w) = guard.as_ref() {
        let healthy = matches!(
            w.Status(),
            Ok(BluetoothLEAdvertisementWatcherStatus::Started)
                | Ok(BluetoothLEAdvertisementWatcherStatus::Created)
        );
        if healthy {
            return false;
        }
        // Aborted (radio turned off, adapter reset...) -> recreate
        let _ = w.Stop();
        *guard = None;
    }
    match create_watcher() {
        Ok(w) => {
            *guard = Some(w);
            true
        }
        Err(_) => false,
    }
}

fn stop_watcher() {
    if let Ok(mut guard) = WATCHER.lock() {
        if let Some(w) = guard.take() {
            let _ = w.Stop();
        }
    }
}

fn create_watcher() -> windows::core::Result<BluetoothLEAdvertisementWatcher> {
    let watcher = BluetoothLEAdvertisementWatcher::new()?;
    watcher.SetScanningMode(BluetoothLEScanningMode::Passive)?;

    // OS-side filter: AD type 0xFF (manufacturer data) starting with 4C 00 07 19
    let pattern = BluetoothLEAdvertisementBytePattern::new()?;
    pattern.SetDataType(0xFF)?;
    pattern.SetOffset(0)?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(&[
        (APPLE_COMPANY_ID & 0xFF) as u8,
        (APPLE_COMPANY_ID >> 8) as u8,
        PROXIMITY_PAIRING,
        PROXIMITY_PAIRING_LEN,
    ])?;
    pattern.SetData(&writer.DetachBuffer()?)?;
    watcher.AdvertisementFilter()?.BytePatterns()?.Append(&pattern)?;

    watcher.Received(&TypedEventHandler::<
        BluetoothLEAdvertisementWatcher,
        BluetoothLEAdvertisementReceivedEventArgs,
    >::new(|_, args| {
        if let Some(args) = args.as_ref() {
            let _ = on_advertisement(args);
        }
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

fn on_advertisement(args: &BluetoothLEAdvertisementReceivedEventArgs) -> windows::core::Result<()> {
    let rssi = args.RawSignalStrengthInDBm()?;
    if rssi < MIN_RSSI_DBM {
        return Ok(());
    }
    let list = args.Advertisement()?.ManufacturerData()?;
    for i in 0..list.Size()? {
        let md = list.GetAt(i)?;
        if md.CompanyId()? != APPLE_COMPANY_ID {
            continue;
        }
        let reader = DataReader::FromBuffer(&md.Data()?)?;
        let len = reader.UnconsumedBufferLength()? as usize;
        if len < 9 {
            continue;
        }
        let mut data = vec![0u8; len];
        reader.ReadBytes(&mut data)?;
        if let Some(reading) = parse_proximity_pairing(&data, rssi) {
            store_reading(reading);
        }
    }
    Ok(())
}

/// Layout (company ID stripped): [0]=0x07 [1]=0x19 [2]=prefix [3..5]=model [5]=status
/// [6]=pod levels (nibbles) [7]=charge flags (hi nibble) | case level (lo nibble) ...
fn parse_proximity_pairing(data: &[u8], rssi: i16) -> Option<PodsReading> {
    if data.len() < 9 || data[0] != PROXIMITY_PAIRING || data[1] != PROXIMITY_PAIRING_LEN {
        return None;
    }
    let model = ((data[3] as u16) << 8) | data[4] as u16;
    // Bit 5 of the status byte tells which bud is the "primary" one; it swaps the level nibbles
    let flipped = data[5] & 0x20 == 0;
    let hi = data[6] >> 4;
    let lo = data[6] & 0x0F;
    let (left_raw, right_raw) = if flipped { (hi, lo) } else { (lo, hi) };
    let chg = data[7] >> 4;
    let case_raw = data[7] & 0x0F;

    let level = |v: u8| if v <= 10 { Some(v * 10) } else { None };
    let reading = PodsReading {
        model,
        left: level(left_raw),
        right: level(right_raw),
        case: level(case_raw),
        left_charging: chg & if flipped { 0b10 } else { 0b01 } != 0,
        right_charging: chg & if flipped { 0b01 } else { 0b10 } != 0,
        case_charging: chg & 0b100 != 0,
        rssi,
        at: Instant::now(),
    };
    if reading.left.is_none() && reading.right.is_none() && reading.case.is_none() {
        return None;
    }
    Some(reading)
}

fn store_reading(new: PodsReading) {
    let Ok(mut latest) = LATEST.lock() else {
        return;
    };
    // Prefer the closest pair: replace if no reading yet, if the current one is getting old,
    // or if the new frame is about as strong (AirPods rotate their address, so RSSI is our key).
    let replace = match latest.as_ref() {
        None => true,
        Some(cur) => cur.at.elapsed() > Duration::from_secs(20) || new.rssi >= cur.rssi - 8,
    };
    if replace {
        *latest = Some(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_airpods_pro_frame() {
        // 07 19 01 0E 20 | status 0x2B (bit5 set -> not flipped) | pods 0x98 | chg/case 0x56
        let data = [
            0x07, 0x19, 0x01, 0x0E, 0x20, 0x2B, 0x98, 0x56, 0x31, 0x00, 0x05, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let r = parse_proximity_pairing(&data, -50).unwrap();
        assert_eq!(model_name(r.model), "AirPods Pro");
        assert_eq!(r.left, Some(80));
        assert_eq!(r.right, Some(90));
        assert_eq!(r.case, Some(60));
        assert!(r.left_charging);
        assert!(!r.right_charging);
        assert!(r.case_charging);
    }

    #[test]
    fn rejects_unknown_levels_and_other_frames() {
        let data = [0x07, 0x19, 0x01, 0x0E, 0x20, 0x2B, 0xFF, 0x0F, 0x31];
        assert!(parse_proximity_pairing(&data, -50).is_none());
        let other = [0x10, 0x05, 0x01, 0x0E, 0x20, 0x2B, 0x98, 0x56, 0x31];
        assert!(parse_proximity_pairing(&other, -50).is_none());
    }
}
