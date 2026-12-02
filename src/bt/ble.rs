use windows::core::GUID;
use windows::Devices::Bluetooth::BluetoothConnectionStatus;
use windows::Devices::Bluetooth::BluetoothLEDevice;
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCommunicationStatus, GattDeviceService, GattSessionStatus,
};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Storage::Streams::DataReader;

use super::{DeviceKind, WirelessDevice};

const UUID_BATTERY_SERVICE: GUID = GUID::from_u128(0x0000180F_0000_1000_8000_00805F9B34FB);
const UUID_BATTERY_LEVEL_CHAR: GUID = GUID::from_u128(0x00002A19_0000_1000_8000_00805F9B34FB);

/// Fallback scanner for BLE devices exposing GATT Battery Service (0x180F)
/// that might not populate DEVPKEY_Bluetooth_Battery directly.
pub fn scan_ble_gatt_devices() -> Vec<WirelessDevice> {
    let mut out = Vec::new();
    let _ = scan_ble_inner(&mut out);
    out
}

fn scan_ble_inner(out: &mut Vec<WirelessDevice>) -> windows::core::Result<()> {
    let selector = GattDeviceService::GetDeviceSelectorFromUuid(UUID_BATTERY_SERVICE)?;
    let info_collection = DeviceInformation::FindAllAsyncAqsFilter(&selector)?.get()?;

    let count = info_collection.Size().unwrap_or(0);
    for i in 0..count {
        let Ok(info) = info_collection.GetAt(i) else {
            continue;
        };
        let Ok(service_id) = info.Id() else {
            continue;
        };
        let Ok(service) = GattDeviceService::FromIdAsync(&service_id)?.get() else {
            continue;
        };

        let ble_dev = service
            .DeviceId()
            .ok()
            .and_then(|did| BluetoothLEDevice::FromIdAsync(&did).ok())
            .and_then(|op| op.get().ok());

        let is_connected = service
            .Session()
            .and_then(|s| s.SessionStatus())
            .map(|st| st == GattSessionStatus::Active)
            .unwrap_or(false)
            || ble_dev
                .as_ref()
                .and_then(|d| d.ConnectionStatus().ok())
                .map(|st| st == BluetoothConnectionStatus::Connected)
                .unwrap_or(false);

        if !is_connected {
            continue;
        }

        let Ok(chars_res) = service
            .GetCharacteristicsForUuidAsync(UUID_BATTERY_LEVEL_CHAR)?
            .get()
        else {
            continue;
        };

        if chars_res.Status().unwrap_or(GattCommunicationStatus::Unreachable)
            != GattCommunicationStatus::Success
        {
            continue;
        }

        let Ok(chars) = chars_res.Characteristics() else {
            continue;
        };
        if chars.Size().unwrap_or(0) == 0 {
            continue;
        }
        let Ok(batt_char) = chars.GetAt(0) else {
            continue;
        };

        let Ok(read_res) = batt_char.ReadValueAsync()?.get() else {
            continue;
        };
        if read_res.Status().unwrap_or(GattCommunicationStatus::Unreachable)
            != GattCommunicationStatus::Success
        {
            continue;
        }

        let Ok(buf) = read_res.Value() else {
            continue;
        };
        let Ok(reader) = DataReader::FromBuffer(&buf) else {
            continue;
        };
        let Ok(level) = reader.ReadByte() else {
            continue;
        };

        if level > 100 {
            continue;
        }

        let name = ble_dev
            .as_ref()
            .and_then(|d| d.Name().ok())
            .map(|s| s.to_string_lossy())
            .unwrap_or_else(|| {
                info.Name()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_else(|_| "BLE Device".to_string())
            });

        let id = ble_dev
            .as_ref()
            .and_then(|d| d.BluetoothAddress().ok())
            .map(|addr| format!("ble:{:012X}", addr))
            .unwrap_or_else(|| format!("ble:{}", name.to_lowercase()));

        let kind = DeviceKind::from_name_and_category(&name, "");
        out.push(WirelessDevice {
            id,
            name,
            kind,
            battery_percent: level,
            is_charging: false,
            is_connected: true,
            details: None,
            source: "WinRT BLE GATT",
        });
    }
    Ok(())
}
