use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WirelessNicInfo {
    pub name: String,
    pub driver: String,
    pub phy: String,
    /// Stable hardware identity (`usb:vid:pid` or `pci:vid:pid`) used to
    /// survive interface renames (`wlx*` embeds whatever MAC udev saw).
    pub device_key: String,
    pub factory_mac: String,
    pub current_mac: String,
    pub is_usb: bool,
    pub is_builtin: bool,
    pub bus_type: String,
    pub is_supported_ap: bool,
    pub max_ap_bss: u8,
    pub is_uplink: bool,
    pub nm_managed: bool,
    pub oper_state: String,
    pub ipv4: String,
    pub connected_ssid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RouterBrandTemplate {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub oui_prefixes: Vec<String>,
    pub ssid_patterns: Vec<String>,
    pub default_subnet_prefix: String,
    pub default_country: String,
    pub wps_manufacturer: String,
    pub wps_model: String,
    pub vendor_ie_hex: String,
    pub regions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ApSlotConfig {
    pub id: String,
    pub label: String,
    pub ssid: String,
    pub password: String,
    pub bssid: String,
    pub subnet: String,
    pub hidden: bool,
    pub fixed: bool,
    pub enabled: bool,
    pub brand_id: String,
    pub proxy_group: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScannedWifiFingerprint {
    pub ssid: String,
    pub bssid: String,
    pub vendor: String,
    pub frequency_mhz: u32,
    pub channel: u16,
    pub band: String,
    pub channel_width: String,
    pub rssi_dbm: i32,
    pub signal_percent: u8,
    pub security: String,
    pub country_code: String,
    pub hidden: bool,
    pub wps_info: String,
    pub vendor_ie_summary: String,
    pub mode: String,
    pub last_seen: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SimulatedWifiEntry {
    pub id: String,
    pub ssid: String,
    pub bssid: String,
    pub vendor: String,
    pub channel: u16,
    pub band: String,
    pub rssi_dbm: i32,
    pub security: String,
    pub country_code: String,
    pub wps_model: String,
    pub vendor_ie_hex: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSettings {
    pub enabled: bool,
    pub block_quic: bool,
    #[serde(default)]
    pub block_dot: bool,
    #[serde(default)]
    pub block_doh: bool,
    /// Transparent HTTPS interception for AP clients: TCP 443/80 are
    /// redirected to a local MITM listener (the CVE-2026-114015 capture
    /// tool's transparent port) and UDP 443 is always rejected so QUIC
    /// cannot bypass it. Only affects traffic from the AP interfaces.
    #[serde(default)]
    pub transparent: bool,
    #[serde(default = "default_transparent_port")]
    pub transparent_port: u16,
}

const fn default_transparent_port() -> u16 {
    8464
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct DnsHostOverride {
    pub domain: String,
    pub ip: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct DnsSettings {
    pub upstreams: Vec<String>,
    pub hosts: Vec<DnsHostOverride>,
    pub log_queries: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct StaticLease {
    pub mac: String,
    pub ip: String,
    pub hostname: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct AccessSettings {
    pub blocked_macs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedStation {
    pub mac: String,
    pub ip: String,
    pub hostname: String,
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub os_hint: String,
    #[serde(default)]
    pub mdns_name: String,
    #[serde(default)]
    pub is_random_mac: bool,
    pub interface: String,
    #[serde(default)]
    pub bss_ssid: String,
    pub signal_dbm: Option<i32>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ApEnvironmentMode {
    Real,
    Simulated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ApConfig {
    pub ap_interface: String,
    pub scan_interface: String,
    pub uplink_interface: String,
    /// Stable hardware keys matching `WirelessNicInfo.device_key`, so the
    /// selected adapter is recognized even when its `wlx*` name changes.
    #[serde(default)]
    pub ap_device_key: String,
    #[serde(default)]
    pub uplink_device_key: String,
    pub country_code: String,
    pub band: String,
    pub channel: u16,
    pub tx_power_dbm: u8,
    pub ap_isolate: bool,
    pub block_ipv6: bool,
    pub align_mac_bssid: bool,
    pub env_mode: ApEnvironmentMode,
    pub broadcast_fake_beacons: bool,
    pub beacon_interval_ms: u16,
    pub dynamic_slot: ApSlotConfig,
    pub hidden_slot: ApSlotConfig,
    /// Generalized multi-BSS slot list (supports 1..N BSSIDs).
    /// When empty (legacy configs), hydrated from `[dynamic_slot, hidden_slot]`.
    #[serde(default)]
    pub slots: Vec<ApSlotConfig>,
    pub simulated_wifis: Vec<SimulatedWifiEntry>,
    pub capture: CaptureSettings,
    #[serde(default)]
    pub dns: DnsSettings,
    #[serde(default)]
    pub static_leases: Vec<StaticLease>,
    #[serde(default)]
    pub access: AccessSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HardeningStatus {
    pub ipv6_blocked: bool,
    pub mac_bssid_aligned: bool,
    pub nm_unmanaged: bool,
    pub multi_bss_laa_valid: bool,
    pub ap_adapter_missing: bool,
    pub factory_mac: String,
    pub active_primary_mac: String,
    pub active_hidden_bssid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ApRuntimeStatus {
    pub running: bool,
    pub beacon_injector_running: bool,
    pub active_ap_interface: String,
    pub active_ap_driver: String,
    pub active_uplink_interface: String,
    pub last_error: Option<String>,
    pub started_at: Option<String>,
    pub hardening: HardeningStatus,
    pub connected_stations: Vec<ConnectedStation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ApStateSnapshot {
    pub config: ApConfig,
    pub nics: Vec<WirelessNicInfo>,
    pub status: ApRuntimeStatus,
    pub scanned_wifis: Vec<ScannedWifiFingerprint>,
    pub brands: Vec<RouterBrandTemplate>,
}
