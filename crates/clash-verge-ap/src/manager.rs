use crate::beacon::build_beacon_frame;
use crate::error::{ApError, ApResult};
use crate::hostapd::{
    MONITOR_INJECT_IFACE, active_slot_interfaces, effective_slots, gateway_ip, render_dnsmasq_conf,
    render_hostapd_conf, render_nftables_conf, should_inject_fake_beacons, subnet_network_cidr,
};
use crate::identity::{
    builtin_router_brands, derive_laa_bssid_for_index, derive_secondary_laa_bssid, generate_bssid_from_oui,
    generate_simulated_wifis, generate_ssid_from_pattern, is_laa_mac, lookup_oui_vendor, pick_hidden_subnet,
    pick_non_conflicting_subnet,
};
use crate::model::{
    AccessSettings, ApConfig, ApEnvironmentMode, ApRuntimeStatus, ApSlotConfig, ApStateSnapshot, CaptureSettings,
    ConnectedStation, DnsSettings, HardeningStatus, ScannedWifiFingerprint, SimulatedWifiEntry,
};
use crate::nic::{
    NM_UNMANAGED_CONF_PATH, check_ipv6_disabled, check_nm_unmanaged, detect_wireless_nics, iface_exists,
    pick_default_ap_nic, pick_default_uplink_nic, pick_scan_nic, render_nm_unmanaged_conf, resolve_interface,
};
use crate::scanner::scan_nearby_wifis;
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const RUNTIME_DIR: &str = "/run/clash-verge-ap";
const CONFIG_FILE_NAME: &str = "wireless_ap.json";
/// Installed by the host setup (polkit rule) so AP actions do not prompt every time.
const PRIVILEGED_HELPER: &str = "/usr/local/libexec/clash-verge-ap-helper";

pub struct ApManager {
    state: Mutex<ApManagerInner>,
}

struct ApManagerInner {
    config_path: PathBuf,
    config: ApConfig,
    scanned_wifis: Vec<ScannedWifiFingerprint>,
    running: bool,
    beacon_injector_running: bool,
    started_at: Option<String>,
    last_error: Option<String>,
}

static GLOBAL_AP_MANAGER: OnceLock<ApManager> = OnceLock::new();

impl ApManager {
    pub fn global(config_dir: &Path) -> &'static Self {
        GLOBAL_AP_MANAGER.get_or_init(|| Self::new(config_dir.join(CONFIG_FILE_NAME)))
    }

    fn new(config_path: PathBuf) -> Self {
        let config = load_config(&config_path).unwrap_or_else(default_config);
        Self {
            state: Mutex::new(ApManagerInner {
                config_path,
                config,
                scanned_wifis: Vec::new(),
                running: is_hostapd_running(),
                beacon_injector_running: is_beacon_injector_running(),
                started_at: None,
                last_error: None,
            }),
        }
    }

    /// Auto-fill empty interfaces, then reconcile the configured names with
    /// live hardware. `wlx*` interface names embed whatever MAC udev saw, so
    /// they go stale whenever the MAC is reassigned (by us or by other tools);
    /// the device keys (usb/pci vid:pid) survive that. Changes are persisted.
    fn heal_interfaces(&self) {
        let nics = detect_wireless_nics();
        let mut inner = self.state.lock();
        if inner.config.ap_interface.is_empty()
            && let Some(ap) = pick_default_ap_nic(&nics)
        {
            inner.config.ap_interface.clone_from(&ap.name);
        }
        if inner.config.uplink_interface.is_empty()
            && let Some(up) = pick_default_uplink_nic(&nics)
        {
            inner.config.uplink_interface.clone_from(&up.name);
        }
        if inner.config.scan_interface.is_empty() {
            inner.config.scan_interface = inner.config.uplink_interface.clone();
        }
        let mut changed = false;
        {
            let cfg = &mut inner.config;
            let old_uplink = cfg.uplink_interface.clone();
            let ap = &mut cfg.ap_interface;
            let ap_key = &mut cfg.ap_device_key;
            changed |= resolve_interface(&nics, ap, ap_key, true);
            let uplink = &mut cfg.uplink_interface;
            let uplink_key = &mut cfg.uplink_device_key;
            changed |= resolve_interface(&nics, uplink, uplink_key, false);
            // Keep scan_interface glued to the uplink when it was following it.
            if cfg.scan_interface == old_uplink && cfg.uplink_interface != old_uplink {
                cfg.scan_interface.clone_from(&cfg.uplink_interface);
                changed = true;
            }
            if cfg.scan_interface.is_empty() {
                cfg.scan_interface.clone_from(&cfg.uplink_interface);
                changed = true;
            }
        }
        if changed {
            let path = inner.config_path.clone();
            let cfg = inner.config.clone();
            drop(inner);
            let _ = persist_config(&path, &cfg);
        }
    }

    pub fn snapshot(&self) -> ApStateSnapshot {
        self.heal_interfaces();
        let nics = detect_wireless_nics();
        let mut inner = self.state.lock();

        inner.running = is_hostapd_running();
        inner.beacon_injector_running = is_beacon_injector_running();

        let status = build_runtime_status(&inner, &nics);
        ApStateSnapshot {
            config: inner.config.clone(),
            nics,
            status,
            scanned_wifis: inner.scanned_wifis.clone(),
            brands: builtin_router_brands(),
        }
    }

    pub fn save_config(&self, mut next: ApConfig) -> ApResult<ApStateSnapshot> {
        normalize_slots(&mut next);
        // Pin the selected adapters to their hardware keys so later interface
        // renames (`wlx*` renames with MAC) cannot lose them.
        let nics = detect_wireless_nics();
        if let Some(nic) = nics.iter().find(|n| n.name == next.ap_interface)
            && !nic.device_key.is_empty()
        {
            next.ap_device_key.clone_from(&nic.device_key);
        }
        if let Some(nic) = nics.iter().find(|n| n.name == next.uplink_interface)
            && !nic.device_key.is_empty()
        {
            next.uplink_device_key.clone_from(&nic.device_key);
        }
        validate_config(&next)?;
        let path = {
            let mut inner = self.state.lock();
            inner.config = next;
            inner.config_path.clone()
        };
        let config_clone = self.state.lock().config.clone();
        persist_config(&path, &config_clone)?;
        self.reapply_if_running()?;
        Ok(self.snapshot())
    }

    pub fn rotate_identity(
        &self,
        brand_id: Option<String>,
        country_code: Option<String>,
        slot_id: Option<String>,
    ) -> ApResult<ApStateSnapshot> {
        let brands = builtin_router_brands();
        let salt = now_nanos();
        let brand = brand_id
            .as_deref()
            .and_then(|id| brands.iter().find(|b| b.id == id))
            .unwrap_or_else(|| &brands[(salt as usize) % brands.len()]);

        let oui = &brand.oui_prefixes[(salt as usize) % brand.oui_prefixes.len()];
        let pattern = &brand.ssid_patterns[(salt as usize / 7) % brand.ssid_patterns.len()];
        let new_bssid = generate_bssid_from_oui(oui, salt);
        let new_ssid = generate_ssid_from_pattern(pattern, salt ^ 0x55aa);
        let new_subnet = pick_non_conflicting_subnet(&brand.default_subnet_prefix, salt);
        let cc = country_code.unwrap_or_else(|| brand.default_country.clone());

        let (path, cfg_clone) = {
            let mut inner = self.state.lock();
            normalize_slots(&mut inner.config);
            let target_idx = slot_id
                .as_deref()
                .and_then(|id| inner.config.slots.iter().position(|s| s.id == id))
                .unwrap_or(0);

            if target_idx == 0 {
                inner.config.country_code.clone_from(&cc);
                if let Some(primary) = inner.config.slots.get_mut(0) {
                    primary.brand_id.clone_from(&brand.id);
                    primary.ssid = new_ssid;
                    primary.bssid.clone_from(&new_bssid);
                    primary.subnet.clone_from(&new_subnet);
                }
                // Re-derive secondary LAA BSSIDs from the new primary BSSID so
                // mt7612u-class hardware keeps radiating all secondary BSSs.
                rederive_secondary_bssids(&mut inner.config.slots, &new_bssid);
                let band = inner.config.band.clone();
                let ch = inner.config.channel;
                inner.config.simulated_wifis = generate_simulated_wifis(10, &cc, ch, &band, salt);
            } else if let Some(slot) = inner.config.slots.get_mut(target_idx) {
                slot.brand_id.clone_from(&brand.id);
                slot.ssid = new_ssid;
                slot.subnet = pick_non_conflicting_subnet(&brand.default_subnet_prefix, salt ^ (target_idx as u64));
                if !is_laa_mac(&slot.bssid) {
                    slot.bssid = new_bssid;
                }
            }
            normalize_slots(&mut inner.config);
            (inner.config_path.clone(), inner.config.clone())
        };
        persist_config(&path, &cfg_clone)?;
        self.reapply_if_running()?;
        Ok(self.snapshot())
    }

    /// Return `(network_cidr, proxy_target)` pairs for all enabled AP slots that
    /// pin a specific Clash proxy group/chain/node (ignoring `FOLLOW_RULES` / empty).
    pub fn proxy_routing_rules(&self) -> Vec<(String, String)> {
        let cfg = self.state.lock().config.clone();
        let mut rules = Vec::new();
        for slot in effective_slots(&cfg) {
            if !slot.enabled {
                continue;
            }
            let target = slot.proxy_group.trim();
            if target.is_empty() || target.eq_ignore_ascii_case("FOLLOW_RULES") {
                continue;
            }
            if let Some(cidr) = subnet_network_cidr(&slot.subnet) {
                rules.push((cidr, target.to_owned()));
            }
        }
        rules
    }

    pub fn scan_nearby(&self) -> ApResult<ApStateSnapshot> {
        self.heal_interfaces();
        let nics = detect_wireless_nics();
        let (preferred, ap_iface) = {
            let inner = self.state.lock();
            let pref = if inner.config.scan_interface.is_empty() {
                inner.config.uplink_interface.clone()
            } else {
                inner.config.scan_interface.clone()
            };
            (pref, inner.config.ap_interface.clone())
        };
        let scan_iface = pick_scan_nic(&nics, &preferred, &ap_iface).map_or(preferred, |nic| nic.name.clone());
        if scan_iface.is_empty() {
            return Err(ApError::Scan(
                "No managed wireless adapter available for scanning".into(),
            ));
        }
        let list = scan_nearby_wifis(&scan_iface)?;
        let maybe_persist = {
            let mut inner = self.state.lock();
            inner.scanned_wifis = list;
            if inner.config.scan_interface != scan_iface {
                inner.config.scan_interface = scan_iface;
                Some((inner.config_path.clone(), inner.config.clone()))
            } else {
                None
            }
        };
        if let Some((path, cfg)) = maybe_persist {
            let _ = persist_config(&path, &cfg);
        }
        Ok(self.snapshot())
    }

    pub fn set_env_mode(&self, mode: ApEnvironmentMode, regenerate: bool) -> ApResult<ApStateSnapshot> {
        let salt = now_nanos();
        let (path, cfg_clone) = {
            let mut inner = self.state.lock();
            inner.config.env_mode = mode;
            if regenerate || inner.config.simulated_wifis.is_empty() {
                let cc = inner.config.country_code.clone();
                let ch = inner.config.channel;
                let band = inner.config.band.clone();
                inner.config.simulated_wifis = generate_simulated_wifis(10, &cc, ch, &band, salt);
            }
            (inner.config_path.clone(), inner.config.clone())
        };
        persist_config(&path, &cfg_clone)?;
        self.reapply_if_running()?;
        Ok(self.snapshot())
    }

    pub fn clone_scanned_fingerprint(&self, bssid: &str, slot_id: Option<String>) -> ApResult<ApStateSnapshot> {
        let target = {
            let inner = self.state.lock();
            inner
                .scanned_wifis
                .iter()
                .find(|w| w.bssid.eq_ignore_ascii_case(bssid))
                .cloned()
        }
        .ok_or_else(|| ApError::ScannedWifiNotFound(bssid.to_owned()))?;

        let salt = now_nanos();
        let oui = if target.bssid.len() >= 8 {
            &target.bssid[..8]
        } else {
            "8c:53:c3"
        };
        let cloned_bssid = generate_bssid_from_oui(oui, salt);

        let (path, cfg_clone) = {
            let mut inner = self.state.lock();
            normalize_slots(&mut inner.config);
            let target_idx = slot_id
                .as_deref()
                .and_then(|id| inner.config.slots.iter().position(|s| s.id == id))
                .unwrap_or(0);

            if let Some(slot) = inner.config.slots.get_mut(target_idx) {
                if !target.hidden && !target.ssid.starts_with('<') {
                    slot.ssid.clone_from(&target.ssid);
                }
                if target_idx == 0 {
                    slot.bssid.clone_from(&cloned_bssid);
                }
            }
            if target_idx == 0 {
                rederive_secondary_bssids(&mut inner.config.slots, &cloned_bssid);
                apply_scanned_radio_params(&mut inner.config, &target, salt);
            }
            normalize_slots(&mut inner.config);
            (inner.config_path.clone(), inner.config.clone())
        };
        persist_config(&path, &cfg_clone)?;
        self.reapply_if_running()?;
        Ok(self.snapshot())
    }

    pub fn update_simulated_wifis(&self, entries: Vec<SimulatedWifiEntry>) -> ApResult<ApStateSnapshot> {
        let (path, cfg_clone) = {
            let mut inner = self.state.lock();
            inner.config.simulated_wifis = entries;
            (inner.config_path.clone(), inner.config.clone())
        };
        persist_config(&path, &cfg_clone)?;
        self.reapply_if_running()?;
        Ok(self.snapshot())
    }

    fn reapply_if_running(&self) -> ApResult<()> {
        if self.state.lock().running || is_hostapd_running() {
            self.start_ap()?;
        }
        Ok(())
    }

    pub fn start_ap(&self) -> ApResult<ApStateSnapshot> {
        self.heal_interfaces();
        let cfg = self.state.lock().config.clone();
        if cfg.ap_interface.is_empty() || !iface_exists(&cfg.ap_interface) {
            return Err(ApError::NoAdapter);
        }

        let staging_dir = std::env::temp_dir().join("clash-verge-ap-stage");
        fs::create_dir_all(&staging_dir)?;

        let hostapd_conf = render_hostapd_conf(&cfg, current_gid());
        let dnsmasq_conf = render_dnsmasq_conf(&cfg);
        let nft_conf = render_nftables_conf(&cfg);
        let nm_conf = render_nm_unmanaged_conf();

        fs::write(staging_dir.join("hostapd.conf"), hostapd_conf)?;
        fs::write(staging_dir.join("dnsmasq.conf"), dnsmasq_conf)?;
        fs::write(staging_dir.join("nftables.conf"), nft_conf)?;
        fs::write(staging_dir.join("nm-unmanaged.conf"), nm_conf)?;

        if should_inject_fake_beacons(&cfg) {
            let interval_tu = beacon_interval_tu(&cfg);
            let frames: Vec<String> = cfg
                .simulated_wifis
                .iter()
                .filter(|w| w.enabled)
                .enumerate()
                .map(|(i, w)| {
                    let raw = build_beacon_frame(w, cfg.channel, interval_tu, i as u16, (i as u64) * 102_400);
                    raw.iter().map(|b| format!("{b:02x}")).collect::<String>()
                })
                .collect();
            fs::write(staging_dir.join("beacons.json"), serde_json::to_string(&frames)?)?;
        } else {
            let _ = fs::remove_file(staging_dir.join("beacons.json"));
        }

        let script = render_start_script(&cfg, &staging_dir);
        let script_path = staging_dir.join("start_ap.sh");
        fs::write(&script_path, script)?;

        let status = run_privileged_script(&script_path).and_then(|()| {
            if is_hostapd_running() {
                Ok(())
            } else {
                Err(ApError::HostapdExited)
            }
        });
        {
            let mut inner = self.state.lock();
            match &status {
                Ok(()) => {
                    inner.running = true;
                    inner.started_at = Some(Utc::now().to_rfc3339());
                    inner.last_error = None;
                }
                Err(err) => {
                    inner.running = is_hostapd_running();
                    inner.last_error = Some(err.to_string());
                }
            }
        }
        status?;
        Ok(self.snapshot())
    }

    pub fn stop_ap(&self) -> ApResult<ApStateSnapshot> {
        self.heal_interfaces();
        let cfg = self.state.lock().config.clone();
        let factory_mac = detect_wireless_nics()
            .into_iter()
            .find(|n| n.name == cfg.ap_interface)
            .map_or_else(String::new, |n| n.factory_mac);
        let staging_dir = std::env::temp_dir().join("clash-verge-ap-stage");
        fs::create_dir_all(&staging_dir)?;
        let script_path = staging_dir.join("stop_ap.sh");
        fs::write(&script_path, render_stop_script(&cfg, &factory_mac))?;

        let status = run_privileged_script(&script_path);
        {
            let mut inner = self.state.lock();
            match &status {
                Ok(()) => {
                    inner.running = false;
                    inner.beacon_injector_running = false;
                    inner.started_at = None;
                    inner.last_error = None;
                }
                Err(err) => {
                    inner.running = is_hostapd_running();
                    inner.last_error = Some(err.to_string());
                }
            }
        }
        status?;
        Ok(self.snapshot())
    }
}

fn default_hidden_ssid() -> String {
    generate_ssid_from_pattern("Guest-{HEX4}", 0x5a5a)
}

fn default_config() -> ApConfig {
    let nics = detect_wireless_nics();
    let ap_iface = pick_default_ap_nic(&nics).map_or_else(String::new, |n| n.name.clone());
    let uplink_iface = pick_default_uplink_nic(&nics).map_or_else(String::new, |n| n.name.clone());

    let primary_bssid = generate_bssid_from_oui("8c:53:c3", 0x101);
    let hidden_bssid = derive_secondary_laa_bssid(&primary_bssid);
    let primary_subnet = pick_non_conflicting_subnet("192.168.31", 0x202);
    let hidden_subnet = pick_hidden_subnet(&primary_subnet);
    let primary_ssid = generate_ssid_from_pattern("WiFi-{HEX4}", 0x303);
    let hidden_ssid = default_hidden_ssid();

    let dynamic_slot = ApSlotConfig {
        id: "slot-1".into(),
        label: "BSS #1".into(),
        ssid: primary_ssid,
        password: "xiaofeng77717".into(),
        bssid: primary_bssid,
        subnet: primary_subnet,
        hidden: false,
        fixed: false,
        enabled: true,
        brand_id: "xiaomi".into(),
        proxy_group: "FOLLOW_RULES".into(),
    };
    let hidden_slot = ApSlotConfig {
        id: "slot-2".into(),
        label: "BSS #2".into(),
        ssid: hidden_ssid,
        password: "xiaofeng77717".into(),
        bssid: hidden_bssid,
        subnet: hidden_subnet,
        hidden: true,
        fixed: true,
        enabled: true,
        brand_id: "xiaomi".into(),
        proxy_group: "DIRECT".into(),
    };
    let slots = vec![dynamic_slot.clone(), hidden_slot.clone()];

    ApConfig {
        ap_interface: ap_iface,
        scan_interface: uplink_iface.clone(),
        uplink_interface: uplink_iface,
        ap_device_key: String::new(),
        uplink_device_key: String::new(),
        country_code: "CN".into(),
        band: "5GHz".into(),
        channel: 149,
        tx_power_dbm: 17,
        ap_isolate: true,
        block_ipv6: true,
        align_mac_bssid: true,
        env_mode: ApEnvironmentMode::Real,
        broadcast_fake_beacons: true,
        beacon_interval_ms: 150,
        dynamic_slot,
        hidden_slot,
        slots,
        simulated_wifis: generate_simulated_wifis(10, "CN", 149, "5GHz", 0xface_b00c),
        capture: CaptureSettings {
            enabled: false,
            block_quic: true,
            block_dot: true,
            block_doh: true,
            transparent: false,
            transparent_port: 8464,
        },
        dns: DnsSettings::default(),
        static_leases: Vec::new(),
        access: AccessSettings::default(),
    }
}

fn build_runtime_status(inner: &ApManagerInner, nics: &[crate::model::WirelessNicInfo]) -> ApRuntimeStatus {
    let ap_nic = nics.iter().find(|n| n.name == inner.config.ap_interface);
    let factory_mac = ap_nic.map_or_else(String::new, |n| n.factory_mac.clone());
    let current_mac = ap_nic.map_or_else(String::new, |n| n.current_mac.clone());
    let driver = ap_nic.map_or_else(String::new, |n| n.driver.clone());

    let mac_bssid_aligned =
        !current_mac.is_empty() && current_mac.eq_ignore_ascii_case(&inner.config.dynamic_slot.bssid);
    let ipv6_blocked = check_ipv6_disabled(&inner.config.ap_interface);
    let nm_unmanaged = check_nm_unmanaged(&inner.config.ap_interface);
    let multi_bss_laa_valid = is_laa_mac(&inner.config.hidden_slot.bssid);
    let ap_adapter_missing = !iface_exists(&inner.config.ap_interface);

    ApRuntimeStatus {
        running: inner.running,
        beacon_injector_running: inner.beacon_injector_running,
        active_ap_interface: inner.config.ap_interface.clone(),
        active_ap_driver: driver,
        active_uplink_interface: inner.config.uplink_interface.clone(),
        last_error: inner.last_error.clone(),
        started_at: inner.started_at.clone(),
        hardening: HardeningStatus {
            ipv6_blocked,
            mac_bssid_aligned,
            nm_unmanaged,
            multi_bss_laa_valid,
            ap_adapter_missing,
            factory_mac,
            active_primary_mac: current_mac,
            active_hidden_bssid: inner.config.hidden_slot.bssid.clone(),
        },
        connected_stations: if inner.running {
            collect_connected_stations(&inner.config)
        } else {
            Vec::new()
        },
    }
}

fn beacon_interval_tu(cfg: &ApConfig) -> u16 {
    let tu = u32::from(cfg.beacon_interval_ms) * 1000 / 1024;
    tu.clamp(1, u32::from(u16::MAX)) as u16
}

fn render_start_script(cfg: &ApConfig, stage: &Path) -> String {
    use std::fmt::Write as _;

    let stage_str = stage.display();
    let active_slots = active_slot_interfaces(cfg);
    let iface = &cfg.ap_interface;
    let primary_slot = active_slots.first().map_or(&cfg.dynamic_slot, |(_, s)| s);
    let gw_a = gateway_ip(&primary_slot.subnet);
    let primary_bssid = &primary_slot.bssid;
    let inject = should_inject_fake_beacons(cfg);
    let interval_ms = cfg.beacon_interval_ms.max(100);
    let channel = cfg.channel;
    let tx_power_mbm = u32::from(cfg.tx_power_dbm.clamp(3, 30)) * 100;
    let ipv6_val = if cfg.block_ipv6 { "1" } else { "0" };
    let align_mac_cmd = if cfg.align_mac_bssid {
        format!("ip link set dev \"{iface}\" address \"{primary_bssid}\" || true")
    } else {
        String::new()
    };

    let mut secondary_setup = String::new();
    for (sec_iface, sec_slot) in active_slots.iter().skip(1) {
        let gw = gateway_ip(&sec_slot.subnet);
        let _ = writeln!(
            secondary_setup,
            r#"for _ in $(seq 1 10); do
  if [ -d "/sys/class/net/{sec_iface}" ]; then
    nmcli dev set "{sec_iface}" managed no 2>/dev/null || true
    sysctl -w "net.ipv6.conf.{sec_iface}.disable_ipv6={ipv6_val}" >/dev/null 2>&1 || true
    ip link set dev "{sec_iface}" up || true
    ip addr replace "{gw}/24" dev "{sec_iface}" || true
    break
  fi
  sleep 0.5
done"#
        );
    }

    let docker_ifaces = active_slots
        .iter()
        .map(|(ifname, _)| format!("\"{ifname}\""))
        .collect::<Vec<_>>()
        .join(" ");

    format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
for bin in hostapd dnsmasq nft; do
  command -v "$bin" >/dev/null 2>&1 || {{ echo "missing required command: $bin" >&2; exit 1; }}
done
mkdir -p {RUNTIME_DIR}
cp "{stage_str}/hostapd.conf" "{RUNTIME_DIR}/hostapd.conf"
cp "{stage_str}/dnsmasq.conf" "{RUNTIME_DIR}/dnsmasq.conf"
cp "{stage_str}/nftables.conf" "{RUNTIME_DIR}/nftables.conf"
cp "{stage_str}/nm-unmanaged.conf" "{NM_UNMANAGED_CONF_PATH}" || true

# Stop any previous clash-verge-ap processes
if [ -f "{RUNTIME_DIR}/beacon.pid" ]; then kill "$(cat {RUNTIME_DIR}/beacon.pid)" 2>/dev/null || true; fi
if [ -f "{RUNTIME_DIR}/dnsmasq.pid" ]; then kill "$(cat {RUNTIME_DIR}/dnsmasq.pid)" 2>/dev/null || true; fi
if [ -f "{RUNTIME_DIR}/hostapd.pid" ]; then kill "$(cat {RUNTIME_DIR}/hostapd.pid)" 2>/dev/null || true; fi
# The dedicated AP adapter is exclusive: stop hostapd instances started by other tools.
pkill -f "hostapd .*{iface}" 2>/dev/null || true
sleep 1
if command -v iw >/dev/null 2>&1; then
  for d in /sys/class/net/cvap*; do
    [ -e "$d" ] && iw dev "$(basename "$d")" del 2>/dev/null || true
  done
  iw dev "{MONITOR_INJECT_IFACE}" del 2>/dev/null || true
fi

nmcli dev set "{iface}" managed no 2>/dev/null || true
nmcli general reload conf 2>/dev/null || true
rfkill unblock wifi 2>/dev/null || true

# Configure IPv6 and align MAC with BSSID before starting hostapd
sysctl -w "net.ipv6.conf.{iface}.disable_ipv6={ipv6_val}" >/dev/null 2>&1 || true
ip link set dev "{iface}" down || true
{align_mac_cmd}
ip link set dev "{iface}" up
ip addr flush dev "{iface}" scope global || true
ip addr replace "{gw_a}/24" dev "{iface}"

# Start hostapd in background. mt76 occasionally rejects the first attempt right
# after a previous instance exits, so retry with a short settle delay.
started=0
for _attempt in 1 2 3; do
  if hostapd -B -P "{RUNTIME_DIR}/hostapd.pid" "{RUNTIME_DIR}/hostapd.conf"; then
    started=1
    break
  fi
  sleep 1
done
if [ "$started" != "1" ]; then
  echo "hostapd failed to start" >&2
  exit 1
fi

# Apply configured TX power (in mBm)
if command -v iw >/dev/null 2>&1; then
  iw dev "{iface}" set txpower fixed {tx_power_mbm} 2>/dev/null || true
fi

# Wait for all secondary BSS interfaces and configure them
{secondary_setup}
sysctl -w "net.ipv6.conf.{iface}.disable_ipv6={ipv6_val}" >/dev/null 2>&1 || true

# Enable IPv4 forwarding and load nftables rules
sysctl -w net.ipv4.ip_forward=1 >/dev/null 2>&1 || true
nft delete table inet clash_verge_ap 2>/dev/null || true
nft -f "{RUNTIME_DIR}/nftables.conf"

# Docker sets the FORWARD policy to drop; allow AP clients through it.
if command -v iptables >/dev/null 2>&1 && iptables -nL DOCKER-USER >/dev/null 2>&1; then
  for src in {docker_ifaces}; do
    iptables -C DOCKER-USER -i "$src" ! -o "$src" -j ACCEPT 2>/dev/null || iptables -I DOCKER-USER -i "$src" ! -o "$src" -j ACCEPT
    iptables -C DOCKER-USER -o "$src" ! -i "$src" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || iptables -I DOCKER-USER -o "$src" ! -i "$src" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
  done
fi

# Install lightweight DHCP metadata hook (captures Option 60 vendor-class & Option 55 fingerprint)
cat > "{RUNTIME_DIR}/dhcp-meta.sh" <<'DHCP_HOOK'
#!/usr/bin/env bash
action="${{1:-}}"
mac="$(printf '%s' "${{2:-}}" | tr '[:upper:]' '[:lower:]')"
ip="${{3:-}}"
host="${{4:-}}"
[ -z "$mac" ] && exit 0
[ "$action" != "add" ] && [ "$action" != "old" ] && exit 0
meta="{RUNTIME_DIR}/dhcp-meta.tsv"
tmp="{RUNTIME_DIR}/dhcp-meta.tsv.tmp.$$"
vc="$(printf '%s' "${{DNSMASQ_VENDOR_CLASS:-}}" | tr '\t\r\n' '   ')"
opts="$(printf '%s' "${{DNSMASQ_REQUESTED_OPTIONS:-}}" | tr '\t\r\n' '   ')"
shost="$(printf '%s' "${{DNSMASQ_SUPPLIED_HOSTNAME:-$host}}" | tr '\t\r\n' '   ')"
{{ grep -v "^${{mac}}	" "$meta" 2>/dev/null || true; printf '%s\t%s\t%s\t%s\t%s\n' "$mac" "$ip" "$vc" "$opts" "$shost"; }} > "$tmp" && mv -f "$tmp" "$meta" && chmod 644 "$meta"
DHCP_HOOK
chmod 755 "{RUNTIME_DIR}/dhcp-meta.sh"

# Start dnsmasq (DHCP + local DNS for associated clients)
dnsmasq -x "{RUNTIME_DIR}/dnsmasq.pid" -C "{RUNTIME_DIR}/dnsmasq.conf"

# Optional same-channel fake neighbor beacon broadcaster
if [ "{inject}" = "true" ] && [ -f "{stage_str}/beacons.json" ] && command -v iw >/dev/null 2>&1; then
  iw dev "{iface}" interface add "{MONITOR_INJECT_IFACE}" type monitor 2>/dev/null || true
  nmcli dev set "{MONITOR_INJECT_IFACE}" managed no 2>/dev/null || true
  ip link set dev "{MONITOR_INJECT_IFACE}" up 2>/dev/null || true
  iw dev "{MONITOR_INJECT_IFACE}" set channel {channel} 2>/dev/null || true
  cp "{stage_str}/beacons.json" "{RUNTIME_DIR}/beacons.json"
  nohup python3 -c '
import json, socket, struct, time
frames = [bytes.fromhex(h) for h in json.load(open("{RUNTIME_DIR}/beacons.json"))]
s = socket.socket(socket.AF_PACKET, socket.SOCK_RAW)
s.bind(("{MONITOR_INJECT_IFACE}", 0))
interval = {interval_ms} / 1000.0
start = time.monotonic()
seq = 0
while True:
    tsf = int((time.monotonic() - start) * 1000000)
    for f in frames:
        # Refresh sequence control and timestamp so beacons do not look frozen.
        f = f[:35] + struct.pack("<H", (seq & 0x0fff) << 4) + struct.pack("<Q", tsf) + f[45:]
        try: s.send(f)
        except OSError: pass
    seq += 1
    time.sleep(interval)
' >/dev/null 2>&1 &
  echo $! > "{RUNTIME_DIR}/beacon.pid"
fi
"#
    )
}

fn render_stop_script(cfg: &ApConfig, factory_mac: &str) -> String {
    let iface = &cfg.ap_interface;
    let docker_ifaces = active_slot_interfaces(cfg)
        .into_iter()
        .map(|(ifname, _)| format!("\"{ifname}\""))
        .collect::<Vec<_>>()
        .join(" ");
    let restore = if factory_mac.is_empty() {
        String::new()
    } else {
        format!("ip link set dev \"{iface}\" address \"{factory_mac}\" 2>/dev/null || true")
    };
    format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
for f in beacon.pid dnsmasq.pid hostapd.pid; do
  if [ -f "{RUNTIME_DIR}/$f" ]; then
    kill "$(cat "{RUNTIME_DIR}/$f")" 2>/dev/null || true
    rm -f "{RUNTIME_DIR}/$f"
  fi
done
nft delete table inet clash_verge_ap 2>/dev/null || true
if command -v iptables >/dev/null 2>&1; then
  for src in {docker_ifaces}; do
    iptables -D DOCKER-USER -i "$src" ! -o "$src" -j ACCEPT 2>/dev/null || true
    iptables -D DOCKER-USER -o "$src" ! -i "$src" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || true
  done
fi
if command -v iw >/dev/null 2>&1; then
  for d in /sys/class/net/cvap*; do
    [ -e "$d" ] && iw dev "$(basename "$d")" del 2>/dev/null || true
  done
  iw dev "{MONITOR_INJECT_IFACE}" del 2>/dev/null || true
fi
sleep 0.5
ip link set dev "{iface}" down 2>/dev/null || true
ip addr flush dev "{iface}" 2>/dev/null || true
{restore}
"#
    )
}

fn run_privileged_script(script_path: &Path) -> ApResult<()> {
    use std::io::Write as _;
    use std::process::Stdio;

    let script = fs::read(script_path)?;
    let is_root = is_effective_root();
    let mut command = if is_root {
        let mut cmd = Command::new("bash");
        cmd.arg("-s");
        cmd
    } else if Path::new(PRIVILEGED_HELPER).exists() {
        let mut cmd = Command::new("pkexec");
        cmd.arg(PRIVILEGED_HELPER);
        cmd
    } else {
        let mut cmd = Command::new("pkexec");
        cmd.args(["bash", "-s"]);
        cmd
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&script)?;
    }
    let output = child.wait_with_output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(ApError::Privileged(format!("{} {}", stderr.trim(), stdout.trim())));
    }
    Ok(())
}

fn is_effective_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
}

/// The app user's primary group; hostapd grants it control-socket access so the
/// UI can read associated stations without another privileged call.
fn current_gid() -> u32 {
    Command::new("id")
        .arg("-g")
        .output()
        .ok()
        .and_then(|out| String::from_utf8_lossy(&out.stdout).trim().parse().ok())
        .unwrap_or(0)
}

fn is_hostapd_running() -> bool {
    pid_file_alive(&Path::new(RUNTIME_DIR).join("hostapd.pid"))
}

fn is_beacon_injector_running() -> bool {
    pid_file_alive(&Path::new(RUNTIME_DIR).join("beacon.pid"))
}

fn pid_file_alive(path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let pid = raw.trim();
    !pid.is_empty() && Path::new("/proc").join(pid).exists()
}

fn rederive_secondary_bssids(slots: &mut [ApSlotConfig], primary_bssid: &str) {
    for (idx, slot) in slots.iter_mut().enumerate().skip(1) {
        let derived = derive_laa_bssid_for_index(primary_bssid, idx);
        if !derived.is_empty() {
            slot.bssid = derived;
        }
    }
}

fn apply_scanned_radio_params(config: &mut ApConfig, target: &ScannedWifiFingerprint, salt: u64) {
    if target.band == "2.4GHz" || target.band == "5GHz" {
        config.band.clone_from(&target.band);
        if target.channel > 0 {
            config.channel = target.channel;
        }
    }
    if !target.country_code.is_empty() {
        config.country_code.clone_from(&target.country_code);
    }
    config.simulated_wifis = generate_simulated_wifis(10, &config.country_code, config.channel, &config.band, salt);
}

fn normalize_slots(config: &mut ApConfig) {
    if config.slots.is_empty() {
        config.slots = vec![config.dynamic_slot.clone(), config.hidden_slot.clone()];
    }
    let primary_bssid = config.slots.first().map_or_else(String::new, |s| s.bssid.clone());
    for (idx, slot) in config.slots.iter_mut().enumerate() {
        if slot.id.is_empty() {
            slot.id = format!("slot-{}", idx + 1);
        }
        if slot.label.is_empty() {
            slot.label = format!("BSS #{}", idx + 1);
        }
        if idx > 0 && slot.bssid.is_empty() && !primary_bssid.is_empty() {
            slot.bssid = derive_laa_bssid_for_index(&primary_bssid, idx);
        }
    }
    if let Some(first) = config.slots.first() {
        config.dynamic_slot = first.clone();
    }
    if let Some(second) = config.slots.get(1) {
        config.hidden_slot = second.clone();
    }
}

fn load_config(path: &Path) -> Option<ApConfig> {
    let data = fs::read_to_string(path).ok()?;
    let mut config: ApConfig = serde_json::from_str(&data).ok()?;
    let was_empty = config.slots.is_empty();
    normalize_slots(&mut config);
    if was_empty && let Ok(data) = serde_json::to_string_pretty(&config) {
        let _ = fs::write(path, data);
    }
    Some(config)
}

fn persist_config(path: &Path, cfg: &ApConfig) -> ApResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_string_pretty(cfg)?;
    fs::write(path, data)?;
    Ok(())
}

const MAX_DNS_UPSTREAMS: usize = 8;
const MAX_DNS_HOSTS: usize = 64;
const MAX_STATIC_LEASES: usize = 64;
const MAX_BLOCKED_MACS: usize = 64;

/// Values are rendered into root-run dnsmasq/nftables config, so accept only
/// the shapes those grammars allow.
fn validate_config(cfg: &ApConfig) -> ApResult<()> {
    if cfg.dns.upstreams.len() > MAX_DNS_UPSTREAMS {
        return Err(ApError::InvalidConfig(format!(
            "at most {MAX_DNS_UPSTREAMS} DNS upstreams are allowed"
        )));
    }
    for upstream in &cfg.dns.upstreams {
        if upstream.parse::<IpAddr>().is_err() {
            return Err(ApError::InvalidConfig(format!(
                "DNS upstream `{upstream}` is not an IP address"
            )));
        }
    }
    if cfg.dns.hosts.len() > MAX_DNS_HOSTS {
        return Err(ApError::InvalidConfig(format!(
            "at most {MAX_DNS_HOSTS} DNS host overrides are allowed"
        )));
    }
    for host in &cfg.dns.hosts {
        if !is_domain(&host.domain) {
            return Err(ApError::InvalidConfig(format!(
                "`{}` is not a valid domain name",
                host.domain
            )));
        }
        if host.ip.parse::<IpAddr>().is_err() {
            return Err(ApError::InvalidConfig(format!(
                "DNS override for `{}` needs an IP address",
                host.domain
            )));
        }
    }
    if cfg.static_leases.len() > MAX_STATIC_LEASES {
        return Err(ApError::InvalidConfig(format!(
            "at most {MAX_STATIC_LEASES} static leases are allowed"
        )));
    }
    for lease in &cfg.static_leases {
        if !is_mac(&lease.mac) {
            return Err(ApError::InvalidConfig(format!(
                "static lease `{}` is not a valid MAC address",
                lease.mac
            )));
        }
        if lease.ip.parse::<Ipv4Addr>().is_err() {
            return Err(ApError::InvalidConfig(format!(
                "static lease for `{}` needs an IPv4 address",
                lease.mac
            )));
        }
        if !lease.hostname.is_empty() && !is_hostname(&lease.hostname) {
            return Err(ApError::InvalidConfig(format!(
                "`{}` is not a valid hostname",
                lease.hostname
            )));
        }
    }
    if cfg.access.blocked_macs.len() > MAX_BLOCKED_MACS {
        return Err(ApError::InvalidConfig(format!(
            "at most {MAX_BLOCKED_MACS} blocked clients are allowed"
        )));
    }
    for mac in &cfg.access.blocked_macs {
        if !is_mac(mac) {
            return Err(ApError::InvalidConfig(format!("`{mac}` is not a valid MAC address")));
        }
    }
    if cfg.capture.transparent && cfg.capture.transparent_port == 0 {
        return Err(ApError::InvalidConfig(
            "transparent capture needs a non-zero transparent_port".into(),
        ));
    }
    Ok(())
}

fn is_mac(value: &str) -> bool {
    let parts: Vec<&str> = value.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && u8::from_str_radix(part, 16).is_ok())
}

fn is_hostname(value: &str) -> bool {
    value.len() <= 63
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn is_domain(value: &str) -> bool {
    if value.is_empty() || value.len() > 253 || value.ends_with('.') {
        return false;
    }
    value.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    })
}

fn now_nanos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
}

/// Reads associated stations from nl80211 (`iw dev <iface> station dump`,
/// which works without root and covers secondary BSS interfaces like `cvap0`),
/// falling back to `hostapd_cli` when `iw` is unavailable, and enriches them
/// with DHCP leases and the ARP table.
fn collect_connected_stations(cfg: &ApConfig) -> Vec<ConnectedStation> {
    let ctrl_dir = format!("{RUNTIME_DIR}/hostapd");
    let mut stations = Vec::new();
    for (iface, slot) in active_slot_interfaces(cfg) {
        if iface.is_empty() {
            continue;
        }
        let start_len = stations.len();
        if let Some(dump) = run_iw_station_dump(&iface) {
            parse_iw_station_dump(&dump, &iface, &mut stations);
        } else if let Some(dump) = run_hostapd_cli(&ctrl_dir, &iface) {
            parse_station_dump(&dump, &iface, &mut stations);
        }
        for sta in &mut stations[start_len..] {
            sta.bss_ssid.clone_from(&slot.ssid);
        }
    }
    if stations.is_empty() {
        return stations;
    }

    let leases = read_dhcp_leases();
    let dhcp_meta = read_dhcp_meta();
    let arp = read_arp_table();
    let static_names: HashMap<String, String> = cfg
        .static_leases
        .iter()
        .filter(|l| !l.hostname.is_empty())
        .map(|l| (l.mac.to_ascii_lowercase(), l.hostname.clone()))
        .collect();
    let mdns_by_ip = collect_mdns_device_names();

    for station in &mut stations {
        if let Some((ip, hostname)) = leases.get(&station.mac) {
            station.ip.clone_from(ip);
            station.hostname.clone_from(hostname);
        } else if let Some(ip) = arp.get(&station.mac) {
            station.ip.clone_from(ip);
        }
        if let Some(meta) = dhcp_meta.get(&station.mac) {
            if station.hostname.is_empty() && !meta.hostname.is_empty() {
                station.hostname.clone_from(&meta.hostname);
            }
            station.os_hint = infer_os_from_dhcp(&meta.vendor_class, &meta.req_opts);
        }
        // User-defined custom device alias in static leases always wins for display.
        if let Some(custom) = static_names.get(&station.mac) {
            station.hostname.clone_from(custom);
        }
        if !station.ip.is_empty() {
            if let Some(mdns) = mdns_by_ip.get(&station.ip) {
                station.mdns_name.clone_from(mdns);
            } else if let Some(resolved) = resolve_mdns_ip(&station.ip) {
                station.mdns_name = resolved;
            }
        }
        station.is_random_mac = is_laa_mac(&station.mac);
        station.vendor = lookup_oui_vendor(&station.mac);
    }
    stations.sort_by_key(|station| std::cmp::Reverse(station.signal_dbm.unwrap_or(-100)));
    stations
}

struct DhcpClientMeta {
    vendor_class: String,
    req_opts: String,
    hostname: String,
}

fn read_dhcp_meta() -> HashMap<String, DhcpClientMeta> {
    let mut map = HashMap::new();
    let Ok(contents) = fs::read_to_string(format!("{RUNTIME_DIR}/dhcp-meta.tsv")) else {
        return map;
    };
    for line in contents.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let mac = cols[0].trim().to_ascii_lowercase();
        if mac.is_empty() {
            continue;
        }
        map.insert(
            mac,
            DhcpClientMeta {
                vendor_class: cols[2].trim().to_owned(),
                req_opts: cols[3].trim().to_owned(),
                hostname: cols[4].trim().to_owned(),
            },
        );
    }
    map
}

fn infer_os_from_dhcp(vendor_class: &str, req_opts: &str) -> String {
    let vc = vendor_class.trim();
    let vc_lower = vc.to_ascii_lowercase();
    if let Some(ver) = vc_lower.strip_prefix("android-dhcp-") {
        let clean = ver.trim();
        if !clean.is_empty() {
            return format!("Android {clean}");
        }
        return "Android".into();
    }
    if vc_lower.contains("android") {
        return "Android".into();
    }
    if vc_lower.starts_with("msft") {
        return "Windows".into();
    }
    if vc_lower.starts_with("dhcpcd") || vc_lower.starts_with("udhcp") {
        return "Linux".into();
    }
    if !req_opts.is_empty() {
        let opts: Vec<&str> = req_opts.split(',').map(str::trim).collect();
        // Apple iOS / macOS DHCP Option 55 signature typically requests 1,121,3,6,15,114/108,119,252
        if opts.contains(&"114") && opts.contains(&"119") && opts.contains(&"252") {
            return "Apple iOS / macOS".into();
        }
        if opts.contains(&"43") && opts.contains(&"51") && opts.contains(&"58") && opts.contains(&"59") {
            return "Android".into();
        }
        if opts.contains(&"249") && opts.contains(&"44") {
            return "Windows".into();
        }
    }
    String::new()
}

fn collect_mdns_device_names() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(output) = Command::new("timeout")
        .args(["1", "avahi-browse", "-r", "-p", "-t", "_device-info._tcp"])
        .output()
    else {
        return map;
    };
    if !output.status.success() {
        return map;
    }
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if !line.starts_with("=;") {
            continue;
        }
        let cols: Vec<&str> = line.split(';').collect();
        if cols.len() < 10 {
            continue;
        }
        let ip = cols[7].trim();
        let host = cols[6].trim().trim_end_matches(".local");
        let txt = cols[9].trim();
        let model = txt.split('"').find_map(|tok| tok.strip_prefix("model=")).unwrap_or("");
        let label = match (host.is_empty(), model.is_empty()) {
            (false, false) => format!("{host} ({model})"),
            (false, true) => host.to_owned(),
            (true, false) => model.to_owned(),
            (true, true) => String::new(),
        };
        if !ip.is_empty() && !label.is_empty() {
            map.insert(ip.to_owned(), label);
        }
    }
    map
}

fn resolve_mdns_ip(ip: &str) -> Option<String> {
    let output = Command::new("timeout")
        .args(["0.4", "avahi-resolve-address", ip])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let host = stdout.split_whitespace().nth(1)?;
    let clean = host.trim_end_matches(".local").trim();
    (!clean.is_empty() && clean != ip).then(|| clean.to_owned())
}

fn run_iw_station_dump(iface: &str) -> Option<String> {
    let binary = if Path::new("/usr/sbin/iw").exists() {
        "/usr/sbin/iw"
    } else if Path::new("/sbin/iw").exists() {
        "/sbin/iw"
    } else {
        "iw"
    };
    let output = Command::new(binary)
        .args(["dev", iface, "station", "dump"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_iw_station_dump(dump: &str, iface: &str, out: &mut Vec<ConnectedStation>) {
    let mut current: Option<ConnectedStation> = None;
    for raw_line in dump.lines() {
        let line = raw_line.trim();
        if let Some(rest) = line.strip_prefix("Station ") {
            if let Some(sta) = current.take() {
                out.push(sta);
            }
            let mac = rest.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
            if looks_like_mac(&mac) {
                current = Some(ConnectedStation {
                    mac,
                    ip: String::new(),
                    hostname: String::new(),
                    vendor: String::new(),
                    os_hint: String::new(),
                    mdns_name: String::new(),
                    is_random_mac: false,
                    interface: iface.to_owned(),
                    bss_ssid: String::new(),
                    signal_dbm: None,
                    rx_bytes: 0,
                    tx_bytes: 0,
                });
            }
        } else if let Some(sta) = current.as_mut() {
            if let Some(val) = line.strip_prefix("rx bytes:") {
                sta.rx_bytes = val.trim().parse().unwrap_or(0);
            } else if let Some(val) = line.strip_prefix("tx bytes:") {
                sta.tx_bytes = val.trim().parse().unwrap_or(0);
            } else if let Some(val) = line.strip_prefix("signal:") {
                // e.g. "-47 [-50, -50] dBm" or "-47 dBm"
                if let Some(first) = val.split_whitespace().next() {
                    sta.signal_dbm = first.parse().ok();
                }
            }
        }
    }
    if let Some(sta) = current.take() {
        out.push(sta);
    }
}

fn run_hostapd_cli(ctrl_dir: &str, iface: &str) -> Option<String> {
    let binary = if Path::new("/usr/sbin/hostapd_cli").exists() {
        "/usr/sbin/hostapd_cli"
    } else {
        "hostapd_cli"
    };
    let output = Command::new(binary)
        .args(["-p", ctrl_dir, "-i", iface, "all_sta"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_station_dump(dump: &str, iface: &str, out: &mut Vec<ConnectedStation>) {
    for block in dump.trim().split("\n\n") {
        let mut mac = String::new();
        let mut signal_dbm = None;
        let mut rx_bytes = 0;
        let mut tx_bytes = 0;
        for line in block.lines().map(str::trim) {
            if mac.is_empty() && looks_like_mac(line) {
                mac = line.to_ascii_lowercase();
            } else if let Some(value) = line.strip_prefix("signal=") {
                signal_dbm = value.parse().ok();
            } else if let Some(value) = line.strip_prefix("rx_bytes=") {
                rx_bytes = value.parse().unwrap_or(0);
            } else if let Some(value) = line.strip_prefix("tx_bytes=") {
                tx_bytes = value.parse().unwrap_or(0);
            }
        }
        if !mac.is_empty() {
            out.push(ConnectedStation {
                mac,
                ip: String::new(),
                hostname: String::new(),
                vendor: String::new(),
                os_hint: String::new(),
                mdns_name: String::new(),
                is_random_mac: false,
                interface: iface.to_owned(),
                bss_ssid: String::new(),
                signal_dbm,
                rx_bytes,
                tx_bytes,
            });
        }
    }
}

fn looks_like_mac(value: &str) -> bool {
    value.len() == 17
        && value.bytes().enumerate().all(|(index, byte)| {
            if index % 3 == 2 {
                byte == b':'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn read_dhcp_leases() -> HashMap<String, (String, String)> {
    let mut leases = HashMap::new();
    let Ok(contents) = fs::read_to_string(format!("{RUNTIME_DIR}/dnsmasq.leases")) else {
        return leases;
    };
    for line in contents.lines() {
        let mut parts = line.split_whitespace();
        let _expiry = parts.next();
        let Some(mac) = parts.next() else { continue };
        let Some(ip) = parts.next() else { continue };
        let hostname = match parts.next().unwrap_or("") {
            "*" => "",
            value => value,
        };
        leases.insert(mac.to_ascii_lowercase(), (ip.to_owned(), hostname.to_owned()));
    }
    leases
}

fn read_arp_table() -> HashMap<String, String> {
    let mut table = HashMap::new();
    let Ok(contents) = fs::read_to_string("/proc/net/arp") else {
        return table;
    };
    for line in contents.lines().skip(1) {
        let mut parts = line.split_whitespace();
        let Some(ip) = parts.next() else { continue };
        let _hw_type = parts.next();
        let _flags = parts.next();
        let Some(mac) = parts.next() else { continue };
        if mac != "00:00:00:00:00:00" {
            table.insert(mac.to_ascii_lowercase(), ip.to_owned());
        }
    }
    table
}

#[cfg(test)]
mod transparent_tests {
    use crate::hostapd::render_nftables_conf;
    use crate::model::CaptureSettings;

    use super::default_config;

    fn capture(enabled: bool, transparent: bool) -> CaptureSettings {
        CaptureSettings {
            enabled,
            block_quic: false,
            block_dot: false,
            block_doh: false,
            transparent,
            transparent_port: 8464,
        }
    }

    #[test]
    fn transparent_capture_redirects_client_ports() {
        let mut cfg = default_config();
        cfg.capture = capture(true, true);
        let out = render_nftables_conf(&cfg);
        assert!(out.contains("chain prerouting"), "{out}");
        assert!(
            out.contains("tcp dport { 80, 443 } redirect to :8464"),
            "{out}"
        );
        // QUIC must always be rejected in transparent mode so it cannot
        // bypass the TCP redirect.
        assert!(out.contains("udp dport 443 reject"), "{out}");
    }

    #[test]
    fn transparent_capture_ignored_when_capture_disabled() {
        let mut cfg = default_config();
        cfg.capture = capture(false, true);
        let out = render_nftables_conf(&cfg);
        assert!(!out.contains("chain prerouting"), "{out}");
        assert!(!out.contains("udp dport 443 reject"), "{out}");
    }
}
