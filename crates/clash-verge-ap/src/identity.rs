use crate::model::{RouterBrandTemplate, SimulatedWifiEntry};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Simple deterministic-free PRNG seeded from system clock + counter.
struct Rng(u64);

impl Rng {
    fn new(salt: u64) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x9e37_79b9_7f4a_7c15, |d| d.as_nanos() as u64);
        Self(nanos ^ salt.wrapping_mul(0x517c_c1b7_2722_0a95) ^ 0x9e37_79b9_7f4a_7c15)
    }

    const fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    const fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }

    const fn next_byte(&mut self) -> u8 {
        (self.next_u64() & 0xff) as u8
    }
}

pub fn builtin_router_brands() -> Vec<RouterBrandTemplate> {
    vec![
        RouterBrandTemplate {
            id: "tplink".into(),
            name: "TP-Link".into(),
            vendor: "TP-Link Technologies".into(),
            oui_prefixes: vec![
                "c0:25:e9".into(),
                "50:c7:bf".into(),
                "b0:95:75".into(),
                "d8:0d:17".into(),
            ],
            ssid_patterns: vec![
                "TP-LINK_{HEX4}".into(),
                "TP-LINK_5G_{HEX4}".into(),
                "TP-Link_{HEX4}_5G".into(),
            ],
            default_subnet_prefix: "192.168.1".into(),
            default_country: "CN".into(),
            wps_manufacturer: "TP-Link".into(),
            wps_model: "TL-WDR7660".into(),
            vendor_ie_hex: "dd07000c4300000000".into(),
            regions: vec!["CN".into(), "US".into(), "SG".into(), "HK".into()],
        },
        RouterBrandTemplate {
            id: "xiaomi".into(),
            name: "Xiaomi / Redmi".into(),
            vendor: "Xiaomi Communications".into(),
            oui_prefixes: vec![
                "8c:53:c3".into(),
                "28:6c:07".into(),
                "50:ec:50".into(),
                "64:09:80".into(),
            ],
            ssid_patterns: vec![
                "Xiaomi_{HEX4}".into(),
                "Xiaomi_{HEX4}_5G".into(),
                "Redmi_AX6000_{HEX4}".into(),
            ],
            default_subnet_prefix: "192.168.31".into(),
            default_country: "CN".into(),
            wps_manufacturer: "Xiaomi".into(),
            wps_model: "MiWiFi-RA70".into(),
            vendor_ie_hex: "dd090010180200001c0000".into(),
            regions: vec!["CN".into(), "HK".into(), "SG".into()],
        },
        RouterBrandTemplate {
            id: "huawei".into(),
            name: "Huawei".into(),
            vendor: "Huawei Technologies".into(),
            oui_prefixes: vec![
                "48:46:fb".into(),
                "70:8c:b6".into(),
                "c8:d1:5e".into(),
                "e4:68:a3".into(),
            ],
            ssid_patterns: vec!["HUAWEI-{HEX6}".into(), "HUAWEI-{HEX4}_5G".into()],
            default_subnet_prefix: "192.168.3".into(),
            default_country: "CN".into(),
            wps_manufacturer: "Huawei".into(),
            wps_model: "WS7200".into(),
            vendor_ie_hex: "dd0800e0fc0100000101".into(),
            regions: vec!["CN".into(), "HK".into(), "SG".into()],
        },
        RouterBrandTemplate {
            id: "asus".into(),
            name: "ASUS".into(),
            vendor: "ASUSTek Computer".into(),
            oui_prefixes: vec![
                "04:92:26".into(),
                "2c:fd:a1".into(),
                "38:d5:47".into(),
                "f0:2f:74".into(),
            ],
            ssid_patterns: vec!["ASUS_{HEX2}_5G".into(), "ASUS_RT_{HEX4}".into()],
            default_subnet_prefix: "192.168.50".into(),
            default_country: "US".into(),
            wps_manufacturer: "ASUSTeK Computer Inc.".into(),
            wps_model: "RT-AX86U".into(),
            vendor_ie_hex: "dd090010180204001c0000".into(),
            regions: vec!["US".into(), "JP".into(), "CN".into(), "SG".into()],
        },
        RouterBrandTemplate {
            id: "netgear".into(),
            name: "Netgear".into(),
            vendor: "Netgear Inc.".into(),
            oui_prefixes: vec!["a0:40:a0".into(), "c4:04:15".into(), "e0:46:9a".into()],
            ssid_patterns: vec!["NETGEAR{DEC2}-5G".into(), "ORBI{DEC2}".into()],
            default_subnet_prefix: "192.168.1".into(),
            default_country: "US".into(),
            wps_manufacturer: "NETGEAR, Inc.".into(),
            wps_model: "R7000P".into(),
            vendor_ie_hex: "dd090010180202001c0000".into(),
            regions: vec!["US".into(), "GB".into(), "SG".into()],
        },
        RouterBrandTemplate {
            id: "buffalo".into(),
            name: "Buffalo".into(),
            vendor: "Buffalo Inc.".into(),
            oui_prefixes: vec!["dc:fb:02".into(), "10:6f:3f".into(), "b0:c7:45".into()],
            ssid_patterns: vec!["Buffalo-A-{HEX4}".into(), "Buffalo-G-{HEX4}".into()],
            default_subnet_prefix: "192.168.11".into(),
            default_country: "JP".into(),
            wps_manufacturer: "BUFFALO INC.".into(),
            wps_model: "WSR-3200AX4S".into(),
            vendor_ie_hex: "dd07000c4304000000".into(),
            regions: vec!["JP".into()],
        },
        RouterBrandTemplate {
            id: "mercury".into(),
            name: "Mercury".into(),
            vendor: "Shenzhen Mercury Comm.".into(),
            oui_prefixes: vec!["8c:ab:8e".into(), "c8:3a:35".into(), "ec:17:2f".into()],
            ssid_patterns: vec!["MERCURY_{HEX4}".into(), "MERCURY_5G_{HEX4}".into()],
            default_subnet_prefix: "192.168.1".into(),
            default_country: "CN".into(),
            wps_manufacturer: "MERCURY".into(),
            wps_model: "D191G".into(),
            vendor_ie_hex: "dd07000c4300000000".into(),
            regions: vec!["CN".into()],
        },
        RouterBrandTemplate {
            id: "chinanet".into(),
            name: "ChinaNet / ISP ONT".into(),
            vendor: "ZTE / FiberHome ONT".into(),
            oui_prefixes: vec!["00:1e:10".into(), "34:4b:50".into(), "78:d3:8d".into()],
            ssid_patterns: vec![
                "ChinaNet-{HEX4}".into(),
                "ChinaNet-{HEX4}-5G".into(),
                "CMCC-{HEX4}".into(),
            ],
            default_subnet_prefix: "192.168.1".into(),
            default_country: "CN".into(),
            wps_manufacturer: "ZTE".into(),
            wps_model: "ZXHN-F650".into(),
            vendor_ie_hex: "dd07000c4300000000".into(),
            regions: vec!["CN".into()],
        },
    ]
}

fn parse_oui_text(text: &str, map: &mut HashMap<String, String>) {
    for line in text.lines() {
        let Some((left, right)) = line.split_once("(hex)") else {
            continue;
        };
        let key = left.trim().replace('-', ":").to_ascii_lowercase();
        let vendor = right.trim();
        if key.len() == 8 && !vendor.is_empty() {
            map.entry(key).or_insert_with(|| vendor.to_owned());
        }
    }
}

fn system_oui_table() -> &'static HashMap<String, String> {
    static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut map = HashMap::new();
        let candidates = [
            "/usr/share/ieee-data/oui.txt",
            "/usr/share/hwdata/oui.txt",
            "/usr/share/misc/oui.txt",
        ];
        for path in candidates {
            if let Ok(text) = fs::read_to_string(path) {
                parse_oui_text(&text, &mut map);
                if !map.is_empty() {
                    break;
                }
            }
        }
        map
    })
}

pub fn lookup_oui_vendor(bssid: &str) -> String {
    let prefix = bssid.trim().to_ascii_lowercase();
    let oui = if prefix.len() >= 8 { &prefix[..8] } else { &prefix };

    for brand in builtin_router_brands() {
        if brand.oui_prefixes.iter().any(|p| p == oui) {
            return brand.vendor;
        }
    }

    match oui {
        "00:1f:05" => "iTAS Technology (MT7612U Factory)".into(),
        "3c:28:6d" | "f4:f5:d8" | "54:60:09" | "a4:77:33" | "94:eb:2c" | "d8:6c:63" | "70:3a:cb" => {
            "Google, Inc.".into()
        }
        "14:b5:cd" | "d4:6d:6d" | "a4:34:d9" => "Intel Corporate".into(),
        "ac:bc:32" | "f0:18:98" | "3c:22:fb" => "Apple, Inc.".into(),
        "b8:27:eb" | "dc:a6:32" => "Raspberry Pi Foundation".into(),
        "fc:ec:da" | "78:8a:20" => "Ubiquiti Inc.".into(),
        "00:0c:43" | "00:e0:4c" => "Realtek / MediaTek".into(),
        "c8:3a:35" | "d8:32:14" => "Tenda Technology".into(),
        "00:1a:2b" | "20:4e:7f" => "Linksys / Cisco".into(),
        _ => {
            if let Some(vendor) = system_oui_table().get(oui) {
                return vendor.clone();
            }
            if is_laa_mac(bssid) {
                "Randomized MAC (LAA)".into()
            } else {
                "Unknown Vendor".into()
            }
        }
    }
}

/// Derive a distinct locally administered BSSID for secondary BSS `index` (1..=15)
/// from the primary BSSID. Keeps the last five bytes identical (required by mt7612u)
/// while varying the upper bits of the first octet with the LAA bit set.
pub fn derive_laa_bssid_for_index(primary_bssid: &str, index: usize) -> String {
    let mut parts: Vec<String> = primary_bssid
        .trim()
        .to_ascii_lowercase()
        .split(':')
        .map(str::to_owned)
        .collect();
    if parts.len() != 6 {
        return String::new();
    }
    let Ok(first) = u8::from_str_radix(&parts[0], 16) else {
        return String::new();
    };
    let step = ((index.max(1) as u8).wrapping_sub(1)) << 2;
    let mut derived = ((first ^ step) | 0x02) & 0xfe;
    if derived == first {
        derived = ((first ^ 0x04 ^ step) | 0x02) & 0xfe;
    }
    parts[0] = format!("{derived:02x}");
    parts.join(":")
}

pub fn is_laa_mac(mac: &str) -> bool {
    mac.split(':')
        .next()
        .and_then(|first| u8::from_str_radix(first, 16).ok())
        .is_some_and(|b| (b & 0x02) != 0)
}

/// Secondary BSSID for the mt7612u multi-BSS setup.
///
/// The adapter only accepts a second BSSID that keeps the primary address's
/// last five bytes and differs in the first octet's locally administered bit.
/// An unrelated address starts hostapd but is not used on air, so clients
/// cannot associate to it.
pub fn derive_secondary_laa_bssid(primary_bssid: &str) -> String {
    let mut parts: Vec<String> = primary_bssid
        .trim()
        .to_ascii_lowercase()
        .split(':')
        .map(str::to_owned)
        .collect();
    if parts.len() != 6 {
        return String::new();
    }
    let Ok(first) = u8::from_str_radix(&parts[0], 16) else {
        return String::new();
    };
    let mut secondary = (first | 0x02) & 0xfe;
    if secondary == first {
        secondary = (first ^ 0x04) & 0xfe;
    }
    parts[0] = format!("{secondary:02x}");
    parts.join(":")
}

pub fn generate_bssid_from_oui(oui: &str, salt: u64) -> String {
    let mut rng = Rng::new(salt);
    let b3 = rng.next_byte();
    let b4 = rng.next_byte();
    let b5 = rng.next_byte();
    format!("{}:{:02x}:{:02x}:{:02x}", oui.to_ascii_lowercase(), b3, b4, b5)
}

pub fn generate_ssid_from_pattern(pattern: &str, salt: u64) -> String {
    let mut rng = Rng::new(salt);
    let hex2 = format!("{:02X}", rng.next_byte());
    let hex4 = format!("{:02X}{:02X}", rng.next_byte(), rng.next_byte());
    let hex6 = format!("{:02X}{:02X}{:02X}", rng.next_byte(), rng.next_byte(), rng.next_byte());
    let dec2 = format!("{:02}", (rng.next_u64() % 90) + 10);
    pattern
        .replace("{HEX6}", &hex6)
        .replace("{HEX4}", &hex4)
        .replace("{HEX2}", &hex2)
        .replace("{DEC2}", &dec2)
}

pub fn pick_non_conflicting_subnet(preferred_prefix: &str, salt: u64) -> String {
    let used = collect_host_subnet_prefixes();
    if !used.contains(preferred_prefix) {
        return format!("{preferred_prefix}.1/24");
    }
    let mut rng = Rng::new(salt);
    for _ in 0..40 {
        let third = 20 + (rng.next_usize(180) as u8);
        let candidate = format!("192.168.{third}");
        if !used.contains(&candidate) {
            return format!("{candidate}.1/24");
        }
    }
    "192.168.188.1/24".into()
}

pub fn pick_hidden_subnet(primary_subnet: &str) -> String {
    let primary_prefix = primary_subnet.rsplit_once('.').map_or("192.168.1", |(p, _)| p);
    let used = collect_host_subnet_prefixes();
    for third in [241u8, 242, 243, 244, 245, 246, 247, 248] {
        let candidate = format!("192.168.{third}");
        if candidate != primary_prefix && !used.contains(&candidate) {
            return format!("{candidate}.1/24");
        }
    }
    "192.168.249.1/24".into()
}

pub fn generate_simulated_wifis(
    count: usize,
    country_code: &str,
    base_channel: u16,
    band: &str,
    salt: u64,
) -> Vec<SimulatedWifiEntry> {
    let brands = builtin_router_brands();
    let securities = [
        "WPA2-PSK (CCMP)",
        "WPA2/WPA3-SAE",
        "WPA2-PSK (CCMP)",
        "WPA3-SAE",
        "WPA2-PSK (CCMP)",
    ];
    let rssi_profile = [-42, -48, -53, -58, -63, -67, -71, -75, -79, -84];

    let mut rng = Rng::new(salt ^ 0xface_b00c);
    let mut entries = Vec::with_capacity(count);

    for idx in 0..count {
        let brand = &brands[(idx + rng.next_usize(brands.len())) % brands.len()];
        let oui = &brand.oui_prefixes[rng.next_usize(brand.oui_prefixes.len())];
        let pattern = &brand.ssid_patterns[rng.next_usize(brand.ssid_patterns.len())];
        let salt = salt ^ (idx as u64).wrapping_add(1).wrapping_mul(0x9e37_79b9);

        let bssid = generate_bssid_from_oui(oui, salt);
        let ssid = generate_ssid_from_pattern(pattern, salt ^ 0x1337);
        let rssi = rssi_profile[idx % rssi_profile.len()] + (rng.next_usize(5) as i32) - 2;

        // A single monitor interface shares the AP's channel context, so every
        // injected neighbor Beacon must advertise the channel it is sent on.
        entries.push(SimulatedWifiEntry {
            id: format!("sim-{}", idx + 1),
            ssid,
            bssid,
            vendor: brand.vendor.clone(),
            channel: base_channel,
            band: band.to_owned(),
            rssi_dbm: rssi,
            security: securities[idx % securities.len()].to_owned(),
            country_code: country_code.to_owned(),
            wps_model: format!("{} {}", brand.wps_manufacturer, brand.wps_model),
            vendor_ie_hex: brand.vendor_ie_hex.clone(),
            enabled: true,
        });
    }

    entries
}

fn collect_host_subnet_prefixes() -> HashSet<String> {
    let mut prefixes = HashSet::new();
    let Ok(route) = fs::read_to_string("/proc/net/route") else {
        return prefixes;
    };
    for line in route.lines().skip(1) {
        let mut cols = line.split_whitespace();
        let _iface = cols.next();
        let Some(dest_hex) = cols.next() else {
            continue;
        };
        if let Ok(dest) = u32::from_str_radix(dest_hex, 16)
            && dest != 0
        {
            let b0 = dest & 0xff;
            let b1 = (dest >> 8) & 0xff;
            let b2 = (dest >> 16) & 0xff;
            prefixes.insert(format!("{b0}.{b1}.{b2}"));
        }
    }
    prefixes
}
