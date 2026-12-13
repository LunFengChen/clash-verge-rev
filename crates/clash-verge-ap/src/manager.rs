use crate::beacon::build_beacon_frame;
use crate::error::{ApError, ApResult};
use crate::hostapd::{
    HIDDEN_BSS_IFACE, MONITOR_INJECT_IFACE, gateway_ip, render_dnsmasq_conf, render_hostapd_conf, render_nftables_conf,
    should_inject_fake_beacons,
};
use crate::identity::{
    builtin_router_brands, derive_secondary_laa_bssid, generate_bssid_from_oui, generate_simulated_wifis,
    generate_ssid_from_pattern, is_laa_mac, pick_hidden_subnet, pick_non_conflicting_subnet,
};
use crate::model::{
    AccessSettings, ApConfig, ApEnvironmentMode, ApRuntimeStatus, ApSlotConfig, ApStateSnapshot, CaptureSettings,
    ConnectedStation, DnsSettings, HardeningStatus, ScannedWifiFingerprint, SimulatedWifiEntry,
};
use crate::nic::{
    NM_UNMANAGED_CONF_PATH, check_ipv6_disabled, check_nm_unmanaged, detect_wireless_nics, pick_default_ap_nic,
    pick_default_uplink_nic, render_nm_unmanaged_conf,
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

    pub fn snapshot(&self) -> ApStateSnapshot {
        let nics = detect_wireless_nics();
        let mut inner = self.state.lock();

        // Auto-fill interfaces if empty or missing.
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
        let secondary = derive_secondary_laa_bssid(&next.dynamic_slot.bssid);
        if !secondary.is_empty() {
            next.hidden_slot.bssid = secondary;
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

    pub fn rotate_identity(&self, brand_id: Option<String>, country_code: Option<String>) -> ApResult<ApStateSnapshot> {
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
        let new_hidden_subnet = pick_hidden_subnet(&new_subnet);
        let cc = country_code.unwrap_or_else(|| brand.default_country.clone());

        let (path, cfg_clone) = {
            let mut inner = self.state.lock();
            inner.config.country_code.clone_from(&cc);
            inner.config.dynamic_slot.brand_id.clone_from(&brand.id);
            inner.config.dynamic_slot.ssid = new_ssid;
            inner.config.hidden_slot.bssid = derive_secondary_laa_bssid(&new_bssid);
            inner.config.dynamic_slot.bssid = new_bssid;
            inner.config.dynamic_slot.subnet.clone_from(&new_subnet);
            inner.config.hidden_slot.subnet = new_hidden_subnet;
            let band = inner.config.band.clone();
            let ch = inner.config.channel;
            inner.config.simulated_wifis = generate_simulated_wifis(10, &cc, ch, &band, salt);
            (inner.config_path.clone(), inner.config.clone())
        };
        persist_config(&path, &cfg_clone)?;
        self.reapply_if_running()?;
        Ok(self.snapshot())
    }

    pub fn scan_nearby(&self) -> ApResult<ApStateSnapshot> {
        let scan_iface = {
            let inner = self.state.lock();
            if inner.config.scan_interface.is_empty() {
                inner.config.uplink_interface.clone()
            } else {
                inner.config.scan_interface.clone()
            }
        };
        let list = scan_nearby_wifis(&scan_iface)?;
        {
            let mut inner = self.state.lock();
            inner.scanned_wifis = list;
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

    pub fn clone_scanned_fingerprint(&self, bssid: &str) -> ApResult<ApStateSnapshot> {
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
            if !target.hidden && !target.ssid.starts_with('<') {
                inner.config.dynamic_slot.ssid = target.ssid;
            }
            inner.config.hidden_slot.bssid = derive_secondary_laa_bssid(&cloned_bssid);
            inner.config.dynamic_slot.bssid = cloned_bssid;
            if target.band == "2.4GHz" || target.band == "5GHz" {
                inner.config.band = target.band;
                if target.channel > 0 {
                    inner.config.channel = target.channel;
                }
            }
            if !target.country_code.is_empty() {
                inner.config.country_code = target.country_code;
            }
            let cc = inner.config.country_code.clone();
            let ch = inner.config.channel;
            let band = inner.config.band.clone();
            inner.config.simulated_wifis = generate_simulated_wifis(10, &cc, ch, &band, salt);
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
            self.start_ap(0)?;
        }
        Ok(())
    }

    pub fn start_ap(&self, mihomo_tproxy_port: u16) -> ApResult<ApStateSnapshot> {
        let cfg = self.state.lock().config.clone();
        if cfg.ap_interface.is_empty() {
            return Err(ApError::NoAdapter);
        }

        let staging_dir = std::env::temp_dir().join("clash-verge-ap-stage");
        fs::create_dir_all(&staging_dir)?;

        let hostapd_conf = render_hostapd_conf(&cfg, current_gid());
        let dnsmasq_conf = render_dnsmasq_conf(&cfg);
        let nft_conf = render_nftables_conf(&cfg, mihomo_tproxy_port);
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

    ApConfig {
        ap_interface: ap_iface,
        scan_interface: uplink_iface.clone(),
        uplink_interface: uplink_iface,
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
        dynamic_slot: ApSlotConfig {
            id: "dynamic".into(),
            label: "Dynamic Environment AP".into(),
            ssid: primary_ssid,
            password: "xiaofeng77717".into(),
            bssid: primary_bssid,
            subnet: primary_subnet,
            hidden: false,
            fixed: false,
            enabled: true,
            brand_id: "xiaomi".into(),
            proxy_group: "GLOBAL".into(),
        },
        hidden_slot: ApSlotConfig {
            id: "hidden".into(),
            label: "Fixed Hidden Control AP".into(),
            ssid: hidden_ssid,
            password: "xiaofeng77717".into(),
            bssid: hidden_bssid,
            subnet: hidden_subnet,
            hidden: true,
            fixed: true,
            enabled: true,
            brand_id: "xiaomi".into(),
            proxy_group: "DIRECT".into(),
        },
        simulated_wifis: generate_simulated_wifis(10, "CN", 149, "5GHz", 0xface_b00c),
        capture: CaptureSettings {
            enabled: false,
            mitm_enabled: false,
            mitm_port: 8080,
            block_quic: true,
            block_dot: true,
            block_doh: true,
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
    let stage_str = stage.display();
    let iface = &cfg.ap_interface;
    let gw_a = gateway_ip(&cfg.dynamic_slot.subnet);
    let gw_b = gateway_ip(&cfg.hidden_slot.subnet);
    let primary_bssid = &cfg.dynamic_slot.bssid;
    let inject = should_inject_fake_beacons(cfg);
    let interval_ms = cfg.beacon_interval_ms.max(100);
    let channel = cfg.channel;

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
  iw dev "{HIDDEN_BSS_IFACE}" del 2>/dev/null || true
  iw dev "{MONITOR_INJECT_IFACE}" del 2>/dev/null || true
fi

nmcli dev set "{iface}" managed no 2>/dev/null || true
nmcli general reload conf 2>/dev/null || true
rfkill unblock wifi 2>/dev/null || true

# Disable IPv6 and align MAC with BSSID before starting hostapd
sysctl -w "net.ipv6.conf.{iface}.disable_ipv6=1" >/dev/null 2>&1 || true
ip link set dev "{iface}" down || true
ip link set dev "{iface}" address "{primary_bssid}" || true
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

# Wait for secondary hidden BSS and harden IPv6 on both interfaces
for _ in $(seq 1 10); do
  if [ -d "/sys/class/net/{HIDDEN_BSS_IFACE}" ]; then
    nmcli dev set "{HIDDEN_BSS_IFACE}" managed no 2>/dev/null || true
    sysctl -w "net.ipv6.conf.{HIDDEN_BSS_IFACE}.disable_ipv6=1" >/dev/null 2>&1 || true
    ip link set dev "{HIDDEN_BSS_IFACE}" up || true
    ip addr replace "{gw_b}/24" dev "{HIDDEN_BSS_IFACE}" || true
    break
  fi
  sleep 0.5
done
sysctl -w "net.ipv6.conf.{iface}.disable_ipv6=1" >/dev/null 2>&1 || true

# Enable IPv4 forwarding and load nftables rules
sysctl -w net.ipv4.ip_forward=1 >/dev/null 2>&1 || true
nft delete table inet clash_verge_ap 2>/dev/null || true
nft -f "{RUNTIME_DIR}/nftables.conf"

# Docker sets the FORWARD policy to drop; allow AP clients through it.
if command -v iptables >/dev/null 2>&1 && iptables -nL DOCKER-USER >/dev/null 2>&1; then
  for src in "{iface}" "{HIDDEN_BSS_IFACE}"; do
    iptables -C DOCKER-USER -i "$src" ! -o "$src" -j ACCEPT 2>/dev/null || iptables -I DOCKER-USER -i "$src" ! -o "$src" -j ACCEPT
    iptables -C DOCKER-USER -o "$src" ! -i "$src" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || iptables -I DOCKER-USER -o "$src" ! -i "$src" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
  done
fi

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
  for src in "{iface}" "{HIDDEN_BSS_IFACE}"; do
    iptables -D DOCKER-USER -i "$src" ! -o "$src" -j ACCEPT 2>/dev/null || true
    iptables -D DOCKER-USER -o "$src" ! -i "$src" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT 2>/dev/null || true
  done
fi
if command -v iw >/dev/null 2>&1; then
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

fn load_config(path: &Path) -> Option<ApConfig> {
    let data = fs::read_to_string(path).ok()?;
    let mut config: ApConfig = serde_json::from_str(&data).ok()?;
    let mut changed = false;
    // The mt7612u only radiates a secondary BSSID derived from the primary
    // address; rewrite stale independent addresses saved by older builds.
    let secondary = derive_secondary_laa_bssid(&config.dynamic_slot.bssid);
    if !secondary.is_empty() && !config.hidden_slot.bssid.eq_ignore_ascii_case(&secondary) {
        config.hidden_slot.bssid = secondary;
        changed = true;
    }
    if changed && let Ok(data) = serde_json::to_string_pretty(&config) {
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

/// Reads associated stations from hostapd (control socket is group-accessible)
/// and enriches them with DHCP leases and the ARP table.
fn collect_connected_stations(cfg: &ApConfig) -> Vec<ConnectedStation> {
    let ctrl_dir = format!("{RUNTIME_DIR}/hostapd");
    let mut stations = Vec::new();
    for iface in [cfg.ap_interface.as_str(), HIDDEN_BSS_IFACE] {
        if iface.is_empty() {
            continue;
        }
        if let Some(dump) = run_hostapd_cli(&ctrl_dir, iface) {
            parse_station_dump(&dump, iface, &mut stations);
        }
    }
    if stations.is_empty() {
        return stations;
    }

    let leases = read_dhcp_leases();
    let arp = read_arp_table();
    for station in &mut stations {
        if let Some((ip, hostname)) = leases.get(&station.mac) {
            station.ip.clone_from(ip);
            station.hostname.clone_from(hostname);
        } else if let Some(ip) = arp.get(&station.mac) {
            station.ip.clone_from(ip);
        }
    }
    stations.sort_by_key(|station| std::cmp::Reverse(station.signal_dbm.unwrap_or(-100)));
    stations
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
                interface: iface.to_owned(),
                signal_dbm,
                rx_bytes,
                tx_bytes,
                mitm_enabled: false,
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
