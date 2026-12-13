use crate::model::WirelessNicInfo;
use std::fs;
use std::path::Path;

pub const SUPPORTED_USB_AP_DRIVERS: &[&str] = &["mt76x2u", "mt76x0u", "mt7921u", "ath9k_htc", "rt2800usb"];

pub const NM_UNMANAGED_CONF_PATH: &str = "/etc/NetworkManager/conf.d/99-clash-verge-ap-unmanaged.conf";

pub fn is_supported_ap_driver(driver: &str) -> bool {
    SUPPORTED_USB_AP_DRIVERS.contains(&driver)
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
        let is_supported_ap = is_supported_ap_driver(&driver);
        let is_uplink = uplink.as_deref() == Some(name.as_str());

        result.push(WirelessNicInfo {
            name,
            driver,
            phy,
            factory_mac,
            current_mac,
            is_usb,
            is_supported_ap,
            is_uplink,
            oper_state,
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

pub fn pick_default_ap_nic(nics: &[WirelessNicInfo]) -> Option<&WirelessNicInfo> {
    nics.iter()
        .find(|n| n.is_supported_ap && !n.is_uplink)
        .or_else(|| nics.iter().find(|n| n.is_usb && !n.is_uplink))
}

pub fn pick_default_uplink_nic(nics: &[WirelessNicInfo]) -> Option<&WirelessNicInfo> {
    nics.iter()
        .find(|n| n.is_uplink)
        .or_else(|| nics.iter().find(|n| !n.is_usb))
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
