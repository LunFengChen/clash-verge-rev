use crate::model::WirelessNicInfo;
use std::fs;
use std::path::Path;

pub const SUPPORTED_USB_AP_DRIVERS: &[&str] = &["mt76x2u", "mt76x0u", "mt7921u", "ath9k_htc", "rt2800usb"];

pub const NM_UNMANAGED_CONF_PATH: &str = "/etc/NetworkManager/conf.d/99-clash-verge-ap-unmanaged.conf";

pub fn is_supported_ap_driver(driver: &str) -> bool {
    SUPPORTED_USB_AP_DRIVERS.contains(&driver)
}

/// Ask cfg80211 whether the phy advertises AP mode and its max concurrent AP BSS count.
pub fn phy_ap_capabilities(phy: &str) -> (bool, u8) {
    if phy.is_empty() {
        return (false, 0);
    }
    let Ok(output) = std::process::Command::new("iw").args(["phy", phy, "info"]).output() else {
        return (false, 0);
    };
    if !output.status.success() {
        return (false, 0);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut in_modes = false;
    let mut supports_ap = false;
    let mut max_bss: u8 = 0;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Supported interface modes") {
            in_modes = true;
            continue;
        }
        if in_modes {
            if let Some(mode) = trimmed.strip_prefix('*') {
                if mode.trim() == "AP" {
                    supports_ap = true;
                }
            } else if !trimmed.is_empty() {
                in_modes = false;
            }
        }
        // Parse e.g. "#{ AP } <= 8" or "#{ managed, AP } <= 2"
        if trimmed.contains("AP")
            && let Some((_, rhs)) = trimmed.split_once("<=")
            && let Some(num_str) = rhs.split(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty())
            && let Ok(n) = num_str.parse::<u8>()
        {
            max_bss = max_bss.max(n);
        }
    }
    if supports_ap && max_bss == 0 {
        max_bss = 1;
    }
    (supports_ap, max_bss)
}

pub fn phy_supports_ap_mode(phy: &str) -> bool {
    phy_ap_capabilities(phy).0
}

pub fn detect_wireless_nics() -> Vec<WirelessNicInfo> {
    let mut result = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return result;
    };

    let uplink = detect_default_route_interface();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let net_dir = entry.path();
        if !net_dir.join("wireless").exists() && !net_dir.join("phy80211").exists() {
            continue;
        }
        // Skip secondary virtual BSS interfaces we create.
        if name.starts_with("cvap") || name.starts_with("shunt") || name.starts_with("mon") {
            continue;
        }

        let driver = read_driver_name(&net_dir).unwrap_or_default();
        let phy = read_phy_name(&net_dir).unwrap_or_default();
        let current_mac = read_trimmed(&net_dir.join("address")).unwrap_or_default();
        let factory_mac = if phy.is_empty() {
            current_mac.clone()
        } else {
            read_trimmed(&Path::new("/sys/class/ieee80211").join(&phy).join("macaddress"))
                .unwrap_or_else(|| current_mac.clone())
        };
        let oper_state = read_trimmed(&net_dir.join("operstate")).unwrap_or_else(|| "unknown".into());
        let is_usb = is_usb_device(&net_dir);
        let bus_type = read_bus_type(&net_dir, is_usb);
        let is_builtin = !is_usb;
        let device_key = read_device_key(&net_dir);
        let (phy_ap, phy_max_bss) = phy_ap_capabilities(&phy);
        let is_supported_ap = is_supported_ap_driver(&driver) || phy_ap;
        let max_ap_bss = if phy_max_bss > 0 {
            phy_max_bss
        } else if is_supported_ap {
            2
        } else {
            0
        };
        let is_uplink = uplink.as_deref() == Some(name.as_str());
        let nm_managed = is_nm_managed_interface(&name);
        let ipv4 = read_ipv4_addr(&name).unwrap_or_default();
        let connected_ssid = read_connected_ssid(&name).unwrap_or_default();

        result.push(WirelessNicInfo {
            name,
            driver,
            phy,
            device_key,
            factory_mac,
            current_mac,
            is_usb,
            is_builtin,
            bus_type,
            is_supported_ap,
            max_ap_bss,
            is_uplink,
            nm_managed,
            oper_state,
            ipv4,
            connected_ssid,
        });
    }

    // Sort: supported USB AP adapters first, then uplink, then alphabetically.
    result.sort_by(|a, b| {
        b.is_supported_ap
            .cmp(&a.is_supported_ap)
            .then_with(|| b.is_usb.cmp(&a.is_usb))
            .then_with(|| a.name.cmp(&b.name))
    });

    result
}

/// Read a stable hardware identity for the interface: `usb:vid:pid` for USB
/// adapters or `pci:vid:pid` for built-in PCI cards. Cheap USB dongles usually
/// lack a serial number, so vid:pid is the best stable key we have.
pub fn read_device_key(net_dir: &Path) -> String {
    if let Some(vendor) = read_trimmed(&net_dir.join("device/../idVendor"))
        && let Some(product) = read_trimmed(&net_dir.join("device/../idProduct"))
    {
        return format!("usb:{vendor}:{product}");
    }
    if let Ok(uevent) = fs::read_to_string(net_dir.join("device/uevent")) {
        for line in uevent.lines() {
            if let Some(id) = line.strip_prefix("PCI_ID=") {
                return format!("pci:{}", id.to_ascii_lowercase());
            }
        }
    }
    String::new()
}

pub fn iface_exists(name: &str) -> bool {
    !name.is_empty() && Path::new("/sys/class/net").join(name).exists()
}

/// Find the NIC carrying `device_key`, unless the match is ambiguous
/// (two identical dongles) or the key is empty.
pub fn find_nic_by_key<'a>(nics: &'a [WirelessNicInfo], device_key: &str) -> Option<&'a WirelessNicInfo> {
    if device_key.is_empty() {
        return None;
    }
    let mut matches = nics.iter().filter(|n| n.device_key.eq_ignore_ascii_case(device_key));
    match (matches.next(), matches.next()) {
        (Some(nic), None) => Some(nic),
        _ => None,
    }
}

/// Reconcile a configured interface name with the live NIC list:
/// - learn `device_key` when the name still exists
/// - recover the current name through `device_key` when it went stale
///   (`wlx*` names embed whatever MAC udev saw, so they drift)
/// - fall back to auto-picking a supported USB adapter for legacy configs
///   that carry no key yet
///
/// Returns true when `ifname` or `key` changed.
pub fn resolve_interface(
    nics: &[WirelessNicInfo],
    ifname: &mut String,
    key: &mut String,
    allow_legacy_autopick: bool,
) -> bool {
    let before = (ifname.clone(), key.clone());
    if let Some(nic) = find_nic_by_key(nics, key) {
        // A stored hardware key wins: the adapter may have come back under a
        // different `wlx*` name after a MAC change or replug.
        *ifname = nic.name.clone();
        *key = nic.device_key.clone();
    } else if let Some(nic) = nics.iter().find(|n| n.name == *ifname) {
        if !nic.device_key.is_empty() {
            *key = nic.device_key.clone();
        }
    } else if key.is_empty()
        && allow_legacy_autopick
        && let Some(ap) = pick_default_ap_nic(nics)
    {
        *ifname = ap.name.clone();
        *key = ap.device_key.clone();
    }
    before != (ifname.clone(), key.clone())
}

pub fn pick_default_ap_nic(nics: &[WirelessNicInfo]) -> Option<&WirelessNicInfo> {
    nics.iter()
        .find(|n| n.is_supported_ap && !n.is_uplink)
        .or_else(|| nics.iter().find(|n| n.is_usb && !n.is_uplink))
}

pub fn pick_default_uplink_nic(nics: &[WirelessNicInfo]) -> Option<&WirelessNicInfo> {
    nics.iter()
        .find(|n| n.is_uplink)
        .or_else(|| nics.iter().find(|n| n.is_builtin))
        .or_else(|| nics.iter().find(|n| !n.is_usb))
}

/// Pick the best interface for scanning nearby Wi-Fi networks via NetworkManager.
/// Avoids the active AP adapter and unmanaged interfaces whenever a managed
/// built-in/uplink Wi-Fi adapter is available.
pub fn pick_scan_nic<'a>(
    nics: &'a [WirelessNicInfo],
    preferred_iface: &str,
    ap_iface: &str,
) -> Option<&'a WirelessNicInfo> {
    if let Some(nic) = nics.iter().find(|n| n.name == preferred_iface)
        && nic.nm_managed
        && nic.name != ap_iface
    {
        return Some(nic);
    }
    nics.iter()
        .find(|n| n.is_uplink && n.nm_managed && n.name != ap_iface)
        .or_else(|| nics.iter().find(|n| n.is_builtin && n.nm_managed && n.name != ap_iface))
        .or_else(|| nics.iter().find(|n| n.nm_managed && n.name != ap_iface))
        .or_else(|| nics.iter().find(|n| n.is_uplink))
        .or_else(|| nics.iter().find(|n| n.name == preferred_iface))
        .or_else(|| nics.first())
}

pub fn check_nm_unmanaged(ifname: &str) -> bool {
    if Path::new(NM_UNMANAGED_CONF_PATH).exists() {
        return true;
    }
    if ifname.is_empty() {
        return false;
    }
    let output = std::process::Command::new("nmcli")
        .args(["-g", "GENERAL.STATE", "dev", "show", ifname])
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            text.contains("unmanaged")
        }
        _ => false,
    }
}

pub fn check_ipv6_disabled(ifname: &str) -> bool {
    if ifname.is_empty() {
        return false;
    }
    let path = format!("/proc/sys/net/ipv6/conf/{ifname}/disable_ipv6");
    read_trimmed(Path::new(&path)).as_deref() == Some("1")
}

pub fn render_nm_unmanaged_conf() -> String {
    let entries = SUPPORTED_USB_AP_DRIVERS
        .iter()
        .map(|d| format!("driver:{d}"))
        .chain(["interface-name:cvap*".to_owned(), "interface-name:mon*".to_owned()])
        .collect::<Vec<_>>()
        .join(";");
    format!("[keyfile]\nunmanaged-devices={entries}\n")
}

fn read_driver_name(net_dir: &Path) -> Option<String> {
    let link = fs::read_link(net_dir.join("device/driver")).ok()?;
    Some(link.file_name()?.to_string_lossy().into_owned())
}

fn read_phy_name(net_dir: &Path) -> Option<String> {
    read_trimmed(&net_dir.join("phy80211/name")).or_else(|| {
        let link = fs::read_link(net_dir.join("phy80211")).ok()?;
        Some(link.file_name()?.to_string_lossy().into_owned())
    })
}

fn is_usb_device(net_dir: &Path) -> bool {
    if let Ok(uevent) = fs::read_to_string(net_dir.join("device/uevent"))
        && uevent.contains("DEVTYPE=usb_interface")
    {
        return true;
    }
    if let Ok(canonical) = fs::canonicalize(net_dir.join("device")) {
        return canonical.to_string_lossy().contains("/usb");
    }
    false
}

fn read_bus_type(net_dir: &Path, is_usb: bool) -> String {
    if is_usb {
        return "USB".to_owned();
    }
    if let Ok(link) = fs::read_link(net_dir.join("device/subsystem"))
        && let Some(bus) = link.file_name().and_then(|s| s.to_str())
    {
        return match bus {
            "pci" => "PCI".to_owned(),
            "sdio" => "SDIO".to_owned(),
            "usb" => "USB".to_owned(),
            other => other.to_ascii_uppercase(),
        };
    }
    "Built-in".to_owned()
}

fn is_nm_managed_interface(ifname: &str) -> bool {
    if ifname.is_empty() {
        return false;
    }
    let output = std::process::Command::new("nmcli")
        .args(["-g", "GENERAL.STATE", "dev", "show", ifname])
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            !text.trim().is_empty() && !text.contains("unmanaged")
        }
        _ => false,
    }
}

fn read_ipv4_addr(ifname: &str) -> Option<String> {
    let output = std::process::Command::new("ip")
        .args(["-4", "-o", "addr", "show", "dev", ifname])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        let mut parts = line.split_whitespace();
        while let Some(tok) = parts.next() {
            if tok == "inet" {
                return parts
                    .next()
                    .map(|cidr| cidr.split('/').next().unwrap_or(cidr).to_owned());
            }
        }
    }
    None
}

fn read_connected_ssid(ifname: &str) -> Option<String> {
    let output = std::process::Command::new("iw")
        .args(["dev", ifname, "link"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        if let Some(ssid) = line.trim().strip_prefix("SSID:") {
            let trimmed = ssid.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn detect_default_route_interface() -> Option<String> {
    let route = fs::read_to_string("/proc/net/route").ok()?;
    for line in route.lines().skip(1) {
        let mut cols = line.split_whitespace();
        let iface = cols.next()?;
        let dest = cols.next()?;
        if dest == "00000000" {
            return Some(iface.to_owned());
        }
    }
    None
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nic(name: &str, key: &str, supported: bool) -> WirelessNicInfo {
        WirelessNicInfo {
            name: name.into(),
            driver: "mt76x2u".into(),
            phy: "phy0".into(),
            device_key: key.into(),
            factory_mac: String::new(),
            current_mac: String::new(),
            is_usb: true,
            is_builtin: false,
            bus_type: "USB".into(),
            is_supported_ap: supported,
            max_ap_bss: if supported { 2 } else { 0 },
            is_uplink: false,
            nm_managed: false,
            oper_state: "up".into(),
            ipv4: String::new(),
            connected_ssid: String::new(),
        }
    }

    #[test]
    fn resolve_learns_key_from_existing_name() {
        let nics = vec![nic("wlxaaa", "usb:0e8d:7612", true)];
        let mut name = "wlxaaa".to_string();
        let mut key = String::new();
        assert!(resolve_interface(&nics, &mut name, &mut key, true));
        assert_eq!(name, "wlxaaa");
        assert_eq!(key, "usb:0e8d:7612");
    }

    #[test]
    fn resolve_follows_renamed_interface_by_key() {
        let nics = vec![nic("wlxbbb", "usb:0e8d:7612", true)];
        let mut name = "wlxaaa".to_string();
        let mut key = "usb:0e8d:7612".to_string();
        assert!(resolve_interface(&nics, &mut name, &mut key, true));
        assert_eq!(name, "wlxbbb");
        assert_eq!(key, "usb:0e8d:7612");
    }

    #[test]
    fn resolve_is_noop_when_key_matches_and_name_exists() {
        let nics = vec![nic("wlxaaa", "usb:0e8d:7612", true)];
        let mut name = "wlxaaa".to_string();
        let mut key = "usb:0e8d:7612".to_string();
        assert!(!resolve_interface(&nics, &mut name, &mut key, true));
    }

    #[test]
    fn resolve_keeps_stale_name_when_adapter_is_unplugged() {
        let nics = vec![nic("wlp68s0", "pci:10ec:b852", false)];
        let mut name = "wlxaaa".to_string();
        let mut key = "usb:0e8d:7612".to_string();
        assert!(!resolve_interface(&nics, &mut name, &mut key, true));
        assert_eq!(name, "wlxaaa");
        assert_eq!(key, "usb:0e8d:7612");
    }

    #[test]
    fn resolve_refuses_ambiguous_duplicate_dongles() {
        let nics = vec![
            nic("wlxaaa", "usb:0e8d:7612", true),
            nic("wlxbbb", "usb:0e8d:7612", true),
        ];
        let mut name = "wlxold".to_string();
        let mut key = "usb:0e8d:7612".to_string();
        assert!(!resolve_interface(&nics, &mut name, &mut key, true));
        assert_eq!(name, "wlxold");
    }
}
