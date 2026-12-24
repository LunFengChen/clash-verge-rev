use crate::identity::builtin_router_brands;
use crate::model::{ApConfig, ApEnvironmentMode};
use std::fmt::Write as _;

pub const HIDDEN_BSS_IFACE: &str = "cvap0";
pub const MONITOR_INJECT_IFACE: &str = "monap0";

/// Effective BSS slot list: uses `cfg.slots` when present, falling back to
/// the legacy `[dynamic_slot, hidden_slot]` pair.
pub fn effective_slots(cfg: &ApConfig) -> Vec<crate::model::ApSlotConfig> {
    if !cfg.slots.is_empty() {
        cfg.slots.clone()
    } else {
        vec![cfg.dynamic_slot.clone(), cfg.hidden_slot.clone()]
    }
}

/// Active (enabled) slots paired with their kernel interface names:
/// index 0 -> `cfg.ap_interface`, index 1.. -> `cvap0`, `cvap1`, ...
pub fn active_slot_interfaces(cfg: &ApConfig) -> Vec<(String, crate::model::ApSlotConfig)> {
    let all = effective_slots(cfg);
    let mut active: Vec<crate::model::ApSlotConfig> = all.into_iter().filter(|s| s.enabled).collect();
    if active.is_empty() {
        active.push(cfg.dynamic_slot.clone());
    }
    active
        .into_iter()
        .enumerate()
        .map(|(idx, slot)| {
            let iface = if idx == 0 {
                cfg.ap_interface.clone()
            } else {
                format!("cvap{}", idx - 1)
            };
            (iface, slot)
        })
        .collect()
}

/// Domain-based DoH endpoints. Hardcoded-IP DoH cannot be filtered here.
const DOH_DOMAINS: &[&str] = &[
    "dns.google",
    "dns.google.com",
    "cloudflare-dns.com",
    "mozilla.cloudflare-dns.com",
    "dns.quad9.net",
    "doh.opendns.com",
    "dns.adguard.com",
    "dns.adguard-dns.com",
    "doh.pub",
    "dns.alidns.com",
    "doh.360.cn",
    "dns.nextdns.io",
];

pub fn gateway_ip(subnet: &str) -> String {
    subnet.split('/').next().unwrap_or("192.168.1.1").to_owned()
}

/// Normalize a gateway CIDR such as `192.168.31.1/24` into its network CIDR
/// (`192.168.31.0/24`) for Mihomo `SRC-IP-CIDR` matching.
pub fn subnet_network_cidr(subnet: &str) -> Option<String> {
    let (ip_str, prefix_str) = subnet.split_once('/').unwrap_or((subnet, "24"));
    let ip: std::net::Ipv4Addr = ip_str.trim().parse().ok()?;
    let prefix: u32 = prefix_str.trim().parse().ok()?;
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 { 0u32 } else { !0u32 << (32 - prefix) };
    let network = std::net::Ipv4Addr::from(u32::from(ip) & mask);
    Some(format!("{network}/{prefix}"))
}

pub fn dhcp_range(subnet: &str) -> (String, String) {
    let gw = gateway_ip(subnet);
    let prefix = gw.rsplit_once('.').map_or("192.168.1", |(p, _)| p);
    (format!("{prefix}.50"), format!("{prefix}.200"))
}

pub fn render_hostapd_conf(cfg: &ApConfig, ctrl_group: u32) -> String {
    let hw_mode = if cfg.band == "2.4GHz" { "g" } else { "a" };
    let beacon_int = (u32::from(cfg.beacon_interval_ms) * 1000 / 1024).clamp(1, u32::from(u16::MAX)) as u16;
    let brands = builtin_router_brands();
    let vendor_ie_for = |brand_id: &str| -> String {
        brands
            .iter()
            .find(|b| b.id == brand_id)
            .map_or_else(String::new, |b| b.vendor_ie_hex.clone())
    };
    let active_slots = active_slot_interfaces(cfg);
    let isolate = u8::from(cfg.ap_isolate);

    let mut out = String::new();
    let _ = writeln!(out, "driver=nl80211");
    let _ = writeln!(out, "hw_mode={hw_mode}");
    let _ = writeln!(out, "channel={}", cfg.channel);
    let _ = writeln!(out, "beacon_int={beacon_int}");
    let _ = writeln!(out, "country_code={}", cfg.country_code);
    let _ = writeln!(out, "ieee80211d=1");
    let _ = writeln!(out, "ieee80211n=1");
    if hw_mode == "a" {
        let _ = writeln!(out, "ieee80211ac=1");
        let _ = writeln!(out, "vht_oper_chwidth=0");
    }
    let _ = writeln!(out, "wmm_enabled=1");
    let _ = writeln!(out, "auth_algs=1");
    let _ = writeln!(out, "wpa=2");
    let _ = writeln!(out, "wpa_key_mgmt=WPA-PSK");
    let _ = writeln!(out, "wpa_pairwise=CCMP");
    let _ = writeln!(out, "rsn_pairwise=CCMP");
    let _ = writeln!(out, "max_num_sta=16");
    let _ = writeln!(out, "ctrl_interface=/run/clash-verge-ap/hostapd");
    let _ = writeln!(out, "ctrl_interface_group={ctrl_group}");

    for (idx, (iface, slot)) in active_slots.iter().enumerate() {
        let _ = writeln!(out);
        if idx == 0 {
            let _ = writeln!(out, "interface={iface}");
        } else {
            let _ = writeln!(out, "bss={iface}");
            let _ = writeln!(out, "ctrl_interface=/run/clash-verge-ap/hostapd");
            let _ = writeln!(out, "ctrl_interface_group={ctrl_group}");
            // Security settings are per-BSS in hostapd.
            let _ = writeln!(out, "wpa=2");
            let _ = writeln!(out, "wpa_key_mgmt=WPA-PSK");
            let _ = writeln!(out, "wpa_pairwise=CCMP");
            let _ = writeln!(out, "rsn_pairwise=CCMP");
        }
        let _ = writeln!(out, "ssid={}", slot.ssid);
        let _ = writeln!(out, "bssid={}", slot.bssid);
        let _ = writeln!(out, "wpa_passphrase={}", slot.password);
        if slot.hidden {
            let _ = writeln!(out, "ignore_broadcast_ssid=1");
        }
        let _ = writeln!(out, "ap_isolate={isolate}");
        let vendor_ie = vendor_ie_for(&slot.brand_id);
        if !vendor_ie.is_empty() {
            let _ = writeln!(out, "vendor_elements={vendor_ie}");
        }
    }

    out
}

pub fn render_dnsmasq_conf(cfg: &ApConfig) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "bind-interfaces");
    let _ = writeln!(out, "no-resolv");
    let _ = writeln!(out, "no-poll");
    let _ = writeln!(out, "dhcp-authoritative");
    let _ = writeln!(out, "dhcp-leasefile=/run/clash-verge-ap/dnsmasq.leases");
    let _ = writeln!(out, "dhcp-script=/run/clash-verge-ap/dhcp-meta.sh");
    if cfg.dns.log_queries {
        let _ = writeln!(out, "log-queries");
        let _ = writeln!(out, "log-facility=/run/clash-verge-ap/dnsmasq.log");
    }
    if cfg.capture.enabled && cfg.capture.block_doh {
        for domain in DOH_DOMAINS {
            let _ = writeln!(out, "address=/{domain}/0.0.0.0");
        }
    }
    // Explicitly never serve IPv6 RA / DHCPv6 to prevent EUI-64 MAC leaks.
    let upstreams = if cfg.dns.upstreams.is_empty() {
        host_nameservers()
    } else {
        cfg.dns.upstreams.clone()
    };
    for server in upstreams {
        let _ = writeln!(out, "server={server}");
    }
    for host in &cfg.dns.hosts {
        let _ = writeln!(out, "address=/{}/{ip}", host.domain, ip = host.ip);
    }

    for (iface, slot) in active_slot_interfaces(cfg) {
        let (start, end) = dhcp_range(&slot.subnet);
        let gw = gateway_ip(&slot.subnet);
        let _ = writeln!(out, "interface={iface}");
        let _ = writeln!(out, "dhcp-range=interface:{iface},{start},{end},255.255.255.0,12h");
        let _ = writeln!(out, "dhcp-option=interface:{iface},3,{gw}");
        let _ = writeln!(out, "dhcp-option=interface:{iface},6,{gw}");
    }

    for lease in &cfg.static_leases {
        if lease.hostname.is_empty() {
            let _ = writeln!(out, "dhcp-host={},{}", lease.mac, lease.ip);
        } else {
            let _ = writeln!(out, "dhcp-host={},{},{}", lease.mac, lease.ip, lease.hostname);
        }
    }

    out
}

pub fn render_nftables_conf(cfg: &ApConfig) -> String {
    let ifaces: Vec<String> = active_slot_interfaces(cfg)
        .into_iter()
        .map(|(iface, _)| format!("\"{iface}\""))
        .collect();
    let if_set = ifaces.join(", ");
    let mut oif_exclude = ifaces;
    oif_exclude.push("\"Meta\"".into());
    oif_exclude.push("\"Mihomo\"".into());
    let oif_set = oif_exclude.join(", ");

    let mut out = String::new();
    let _ = writeln!(out, "table inet clash_verge_ap {{");
    let _ = writeln!(out, "  chain input {{");
    let _ = writeln!(out, "    type filter hook input priority 0; policy accept;");
    if cfg.block_ipv6 {
        let _ = writeln!(out, "    iifname {{ {if_set} }} meta nfproto ipv6 drop");
    }
    let _ = writeln!(out, "  }}");

    // Transparent MITM: push client TCP 443/80 into a local interceptor and
    // drop QUIC/HTTP3 so it cannot bypass. Requires a listener on
    // `transparent_port` (e.g. cve-2026-114015-capture -transparent) or the
    // redirected traffic gets connection-refused.
    if cfg.capture.enabled && cfg.capture.transparent {
        let port = cfg.capture.transparent_port;
        let _ = writeln!(out, "  chain prerouting {{");
        let _ = writeln!(out, "    type nat hook prerouting priority dstnat; policy accept;");
        let _ = writeln!(
            out,
            "    iifname {{ {if_set} }} tcp dport {{ 80, 443 }} redirect to :{port}"
        );
        let _ = writeln!(out, "  }}");
    }

    let _ = writeln!(out, "  chain forward {{");
    let _ = writeln!(out, "    type filter hook forward priority 0; policy accept;");
    for mac in &cfg.access.blocked_macs {
        let _ = writeln!(out, "    iifname {{ {if_set} }} ether saddr {mac} drop");
    }
    if cfg.block_ipv6 {
        let _ = writeln!(out, "    iifname {{ {if_set} }} meta nfproto ipv6 drop");
    }
    if cfg.capture.enabled && (cfg.capture.block_quic || cfg.capture.transparent) {
        let _ = writeln!(out, "    iifname {{ {if_set} }} udp dport 443 reject");
    }
    if cfg.capture.enabled && cfg.capture.block_dot {
        let _ = writeln!(out, "    iifname {{ {if_set} }} tcp dport 853 reject");
    }
    let _ = writeln!(out, "  }}");

    let _ = writeln!(out, "  chain postrouting {{");
    let _ = writeln!(out, "    type nat hook postrouting priority 100; policy accept;");
    // Preserve client source IPs when forwarding into Clash/Mihomo TUN devices
    // so per-SSID `SRC-IP-CIDR` proxy routing rules can match each AP subnet.
    let _ = writeln!(out, "    iifname {{ {if_set} }} oifname != {{ {oif_set} }} masquerade");
    let _ = writeln!(out, "  }}");
    let _ = writeln!(out, "}}");

    out
}

pub fn should_inject_fake_beacons(cfg: &ApConfig) -> bool {
    cfg.env_mode == ApEnvironmentMode::Simulated
        && cfg.broadcast_fake_beacons
        && cfg.simulated_wifis.iter().any(|w| w.enabled)
}

fn host_nameservers() -> Vec<String> {
    let mut servers = Vec::new();
    if let Ok(contents) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in contents.lines() {
            let mut parts = line.split_whitespace();
            if parts.next() != Some("nameserver") {
                continue;
            }
            if let Some(addr) = parts.next()
                && !servers.iter().any(|s| s == addr)
            {
                servers.push(addr.to_owned());
            }
        }
    }
    if servers.is_empty() {
        servers.push("223.5.5.5".into());
    }
    servers
}

