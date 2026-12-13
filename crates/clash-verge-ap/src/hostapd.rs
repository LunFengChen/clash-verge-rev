use crate::identity::builtin_router_brands;
use crate::model::{ApConfig, ApEnvironmentMode};
use std::fmt::Write as _;

pub const HIDDEN_BSS_IFACE: &str = "cvap0";
pub const MONITOR_INJECT_IFACE: &str = "monap0";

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

pub fn dhcp_range(subnet: &str) -> (String, String) {
    let gw = gateway_ip(subnet);
    let prefix = gw.rsplit_once('.').map_or("192.168.1", |(p, _)| p);
    (format!("{prefix}.50"), format!("{prefix}.200"))
}

pub fn render_hostapd_conf(cfg: &ApConfig, ctrl_group: u32) -> String {
    let hw_mode = if cfg.band == "2.4GHz" { "g" } else { "a" };
    let beacon_int = (u32::from(cfg.beacon_interval_ms) * 1000 / 1024).clamp(1, u32::from(u16::MAX)) as u16;
    let brand_vendor_ie = builtin_router_brands()
        .into_iter()
        .find(|b| b.id == cfg.dynamic_slot.brand_id)
        .map_or_else(String::new, |b| b.vendor_ie_hex);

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

    // Primary interface ALWAYS holds the dynamic visible SSID:
    // mt76x2u has a known driver quirk when a hidden SSID is placed on the primary BSS.
    let isolate = u8::from(cfg.ap_isolate);
    let _ = writeln!(out);
    let _ = writeln!(out, "interface={}", cfg.ap_interface);
    let _ = writeln!(out, "ssid={}", cfg.dynamic_slot.ssid);
    let _ = writeln!(out, "bssid={}", cfg.dynamic_slot.bssid);
    let _ = writeln!(out, "wpa_passphrase={}", cfg.dynamic_slot.password);
    let _ = writeln!(out, "ap_isolate={isolate}");
    if !brand_vendor_ie.is_empty() {
        let _ = writeln!(out, "vendor_elements={brand_vendor_ie}");
    }

    // Secondary BSS holds the hidden management/control SSID configured in the panel.
    if cfg.hidden_slot.enabled {
        let _ = writeln!(out);
        let _ = writeln!(out, "bss={HIDDEN_BSS_IFACE}");
        let _ = writeln!(out, "ssid={}", cfg.hidden_slot.ssid);
        let _ = writeln!(out, "bssid={}", cfg.hidden_slot.bssid);
        // Security settings are per-BSS; the ones above the first `interface=`
        // apply to the primary BSS only. Without repeating them here the
        // secondary BSS is advertised as open despite having a passphrase.
        let _ = writeln!(out, "wpa=2");
        let _ = writeln!(out, "wpa_key_mgmt=WPA-PSK");
        let _ = writeln!(out, "wpa_pairwise=CCMP");
        let _ = writeln!(out, "rsn_pairwise=CCMP");
        let _ = writeln!(out, "wpa_passphrase={}", cfg.hidden_slot.password);
        if cfg.hidden_slot.hidden {
            let _ = writeln!(out, "ignore_broadcast_ssid=1");
        }
        let _ = writeln!(out, "ap_isolate={isolate}");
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

    let (start_a, end_a) = dhcp_range(&cfg.dynamic_slot.subnet);
    let gw_a = gateway_ip(&cfg.dynamic_slot.subnet);
    let _ = writeln!(out, "interface={}", cfg.ap_interface);
    let _ = writeln!(
        out,
        "dhcp-range=interface:{},{start_a},{end_a},255.255.255.0,12h",
        cfg.ap_interface
    );
    let _ = writeln!(out, "dhcp-option=interface:{},3,{gw_a}", cfg.ap_interface);
    let _ = writeln!(out, "dhcp-option=interface:{},6,{gw_a}", cfg.ap_interface);

    if cfg.hidden_slot.enabled {
        let (start_b, end_b) = dhcp_range(&cfg.hidden_slot.subnet);
        let gw_b = gateway_ip(&cfg.hidden_slot.subnet);
        let _ = writeln!(out, "interface={HIDDEN_BSS_IFACE}");
        let _ = writeln!(
            out,
            "dhcp-range=interface:{HIDDEN_BSS_IFACE},{start_b},{end_b},255.255.255.0,12h"
        );
        let _ = writeln!(out, "dhcp-option=interface:{HIDDEN_BSS_IFACE},3,{gw_b}");
        let _ = writeln!(out, "dhcp-option=interface:{HIDDEN_BSS_IFACE},6,{gw_b}");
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

pub fn render_nftables_conf(cfg: &ApConfig, mihomo_tproxy_port: u16) -> String {
    let ap_if = &cfg.ap_interface;

    let mut out = String::new();
    let _ = writeln!(out, "table inet clash_verge_ap {{");
    let _ = writeln!(out, "  chain input {{");
    let _ = writeln!(out, "    type filter hook input priority 0; policy accept;");
    if cfg.block_ipv6 {
        let _ = writeln!(
            out,
            "    iifname {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} meta nfproto ipv6 drop"
        );
    }
    let _ = writeln!(out, "  }}");

    let _ = writeln!(out, "  chain forward {{");
    let _ = writeln!(out, "    type filter hook forward priority 0; policy accept;");
    for mac in &cfg.access.blocked_macs {
        let _ = writeln!(
            out,
            "    iifname {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} ether saddr {mac} drop"
        );
    }
    if cfg.block_ipv6 {
        let _ = writeln!(
            out,
            "    iifname {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} meta nfproto ipv6 drop"
        );
    }
    if cfg.capture.enabled && cfg.capture.block_quic {
        let _ = writeln!(
            out,
            "    iifname {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} udp dport 443 reject"
        );
    }
    if cfg.capture.enabled && cfg.capture.block_dot {
        let _ = writeln!(
            out,
            "    iifname {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} tcp dport 853 reject"
        );
    }
    let _ = writeln!(out, "  }}");

    let _ = writeln!(out, "  chain prerouting {{");
    let _ = writeln!(out, "    type nat hook prerouting priority -100; policy accept;");
    if cfg.capture.enabled && cfg.capture.mitm_enabled {
        let port = cfg.capture.mitm_port;
        let _ = writeln!(
            out,
            "    iifname {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} tcp dport {{ 80, 443 }} redirect to :{port}"
        );
    } else if mihomo_tproxy_port > 0 {
        let _ = writeln!(
            out,
            "    # Transparent proxy port configured for mihomo: {mihomo_tproxy_port}"
        );
    }
    let _ = writeln!(out, "  }}");

    let _ = writeln!(out, "  chain postrouting {{");
    let _ = writeln!(out, "    type nat hook postrouting priority 100; policy accept;");
    let _ = writeln!(
        out,
        "    iifname {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} oifname != {{ \"{ap_if}\", \"{HIDDEN_BSS_IFACE}\" }} masquerade"
    );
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
