pub mod airspy;
pub mod airspyhf;
pub mod bladerf;
pub mod funcube;
pub mod hackrf;
pub mod limesdr;
pub mod plutosdr;
pub mod rtlsdr;
pub mod rx888;
pub mod sdrplay;
pub mod sdrplay_fw;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbDeviceInfo {
    pub id: u32,
    pub vendor_id: u16,
    pub product_id: u16,
    pub product_name: String,
    #[serde(default)]
    pub manufacturer_name: String,
    #[serde(default)]
    pub serial_number: String,
}

impl UsbDeviceInfo {
    pub fn display_label(&self) -> String {
        let base_name = crate::hardware::autodetect::friendly_usb_base_name(self);

        if self.serial_number.is_empty() {
            format!(
                "{} ({:04x}:{:04x})",
                base_name, self.vendor_id, self.product_id
            )
        } else {
            format!(
                "{} [{}] ({:04x}:{:04x})",
                base_name, self.serial_number, self.vendor_id, self.product_id
            )
        }
    }
}

/// Builds a combined WebUSB `filters` JSON array covering every supported USB SDR family
/// (including FUNcube composite USB HID+Audio receivers) so users can click `Auto` or
/// `Pair USB SDR` once to pair and auto-detect any connected USB receiver.
pub fn all_filters_json() -> String {
    let mut merged = Vec::<serde_json::Value>::new();
    for raw in [
        rtlsdr::FILTERS_JSON,
        rx888::FILTERS_JSON,
        sdrplay::FILTERS_JSON,
        airspy::FILTERS_JSON,
        airspyhf::FILTERS_JSON,
        hackrf::FILTERS_JSON,
        plutosdr::FILTERS_JSON,
        bladerf::FILTERS_JSON,
        limesdr::FILTERS_JSON,
        funcube::FILTERS_JSON,
    ] {
        if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(raw) {
            for item in arr {
                if !merged.contains(&item) {
                    merged.push(item);
                }
            }
        }
    }
    serde_json::to_string(&merged).unwrap_or_else(|_| "[]".to_string())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimedUsbInterface {
    pub interface_number: u8,
    pub bulk_in_ep: u8,
    pub bulk_out_ep: u8,
    #[serde(default)]
    pub isoc_in_ep: u8,
    #[serde(default)]
    pub isoc_packet_size: u32,
}

#[cfg(target_arch = "wasm32")]
pub mod io {
    use super::{ClaimedUsbInterface, UsbDeviceInfo};
    use crate::hardware::js_bridge::{self, format_js_err};

    pub async fn request_device(filters_json: &str) -> Result<UsbDeviceInfo, String> {
        let val = js_bridge::js_webusb_request_device(filters_json)
            .await
            .map_err(format_js_err)?;
        let json = val.as_string().ok_or("Invalid WebUSB device JSON")?;
        serde_json::from_str(&json).map_err(|e| e.to_string())
    }

    /// Initiates `navigator.usb.requestDevice` synchronously inside the caller's user-gesture
    /// stack frame (zero prior `await`), returning the `js_sys::Promise` to await inside `spawn_local`.
    pub fn request_device_sync_promise(filters_json: &str) -> js_sys::Promise {
        js_bridge::js_webusb_request_device_promise(filters_json)
    }

    pub async fn await_device_promise(promise: js_sys::Promise) -> Result<UsbDeviceInfo, String> {
        let val = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(format_js_err)?;
        let json = val.as_string().ok_or("Invalid WebUSB device JSON")?;
        serde_json::from_str(&json).map_err(|e| e.to_string())
    }

    pub async fn list_paired() -> Result<Vec<UsbDeviceInfo>, String> {
        let val = js_bridge::js_webusb_list_paired()
            .await
            .map_err(format_js_err)?;
        let json = val.as_string().unwrap_or_else(|| "[]".to_string());
        serde_json::from_str(&json).map_err(|e| e.to_string())
    }

    pub async fn open_and_claim(
        dev_id: u32,
        config_value: u8,
        preferred_interface: u8,
        alt_setting: i32,
    ) -> Result<ClaimedUsbInterface, String> {
        let val = js_bridge::js_webusb_open_and_claim(
            dev_id,
            config_value,
            preferred_interface,
            alt_setting,
        )
        .await
        .map_err(format_js_err)?;
        let json = val.as_string().ok_or("Invalid claim response")?;
        serde_json::from_str(&json).map_err(|e| e.to_string())
    }

    pub async fn vendor_in(
        dev_id: u32,
        request: u8,
        value: u16,
        index: u16,
        length: u16,
    ) -> Result<Vec<u8>, String> {
        let val = js_bridge::js_webusb_control_in(
            dev_id, "vendor", "device", request, value, index, length,
        )
        .await
        .map_err(format_js_err)?;
        Ok(js_sys::Uint8Array::new(&val).to_vec())
    }

    pub async fn vendor_iface_out(
        dev_id: u32,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
    ) -> Result<(), String> {
        js_bridge::js_webusb_control_out(dev_id, "vendor", "interface", request, value, index, data)
            .await
            .map_err(format_js_err)
    }

    pub async fn vendor_ep_out(
        dev_id: u32,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
    ) -> Result<(), String> {
        js_bridge::js_webusb_control_out(dev_id, "vendor", "endpoint", request, value, index, data)
            .await
            .map_err(format_js_err)
    }

    pub async fn vendor_out(
        dev_id: u32,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
    ) -> Result<(), String> {
        js_bridge::js_webusb_control_out(dev_id, "vendor", "device", request, value, index, data)
            .await
            .map_err(format_js_err)
    }

    pub async fn bulk_in(dev_id: u32, ep: u8, length: u32) -> Result<Vec<u8>, String> {
        let val = js_bridge::js_webusb_bulk_in(dev_id, ep, length)
            .await
            .map_err(format_js_err)?;
        Ok(js_sys::Uint8Array::new(&val).to_vec())
    }

    pub async fn clear_halt_in(dev_id: u32, ep: u8) {
        let _ = js_bridge::js_webusb_clear_halt_in(dev_id, ep).await;
    }

    pub async fn bulk_out(dev_id: u32, ep: u8, data: &[u8]) -> Result<(), String> {
        js_bridge::js_webusb_bulk_out(dev_id, ep, data)
            .await
            .map_err(format_js_err)
    }

    pub async fn close(dev_id: u32) {
        let _ = js_bridge::js_webusb_close(dev_id).await;
    }

    pub async fn evict(dev_id: u32) {
        let _ = js_bridge::js_webusb_evict(dev_id).await;
    }

    pub async fn disconnect(dev_id: u32) {
        let _ = js_bridge::js_webusb_disconnect(dev_id).await;
    }
}
