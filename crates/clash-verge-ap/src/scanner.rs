use crate::error::{ApError, ApResult};
use crate::identity::lookup_oui_vendor;
use crate::model::ScannedWifiFingerprint;
use chrono::Utc;
use std::process::Command;

fn run_nmcli_scan(scan_iface: &str, rescan: &str) -> ApResult<String> {
    let mut cmd = Command::new("nmcli");
    cmd.args([
        "-t",
        "-e",
        "yes",
        "-f",
        "SSID,BSSID,MODE,CHAN,FREQ,SIGNAL,SECURITY,WPA-FLAGS,RSN-FLAGS",
        "dev",
        "wifi",
        "list",
        "--rescan",
        rescan,
    ]);
    if !scan_iface.is_empty() {
        cmd.args(["ifname", scan_iface]);
    }

    let output = cmd.output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(ApError::Scan(if stderr.is_empty() {
            format!("nmcli wifi scan failed on interface `{scan_iface}`")
        } else {
            stderr
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Scans real nearby Wi-Fi networks using the uplink/scan interface (e.g. wlp68s0)
/// so the USB AP interface is never interrupted.
pub fn scan_nearby_wifis(scan_iface: &str) -> ApResult<Vec<ScannedWifiFingerprint>> {
    let stdout = match run_nmcli_scan(scan_iface, "yes") {
        Ok(out) if !out.trim().is_empty() => out,
        Ok(_) => run_nmcli_scan(scan_iface, "auto").unwrap_or_default(),
        Err(first_err) => run_nmcli_scan(scan_iface, "auto").map_err(|_| first_err)?,
    };

    let now = Utc::now().to_rfc3339();
    let mut results = Vec::new();

    for line in stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let fields = split_nmcli_escaped(line);
        if fields.len() < 7 {
            continue;
        }
        let raw_ssid = fields[0].trim();
        let bssid = fields[1].trim().to_ascii_lowercase();
        if bssid.is_empty() {
            continue;
        }
        let mode = fields[2].trim().to_owned();
        let channel = fields[3].trim().parse::<u16>().unwrap_or(0);
        let frequency_mhz = fields[4]
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or_else(|| channel_to_freq_mhz(channel));
        let signal_percent = fields[5].trim().parse::<u8>().unwrap_or(0);
        let rssi_dbm = signal_percent_to_rssi(signal_percent);
        let security = if fields[6].trim().is_empty() {
            "Open".to_owned()
        } else {
            fields[6].trim().to_owned()
        };
        let wpa_flags = fields.get(7).map_or("", String::as_str);
        let rsn_flags = fields.get(8).map_or("", String::as_str);

        let hidden = raw_ssid.is_empty() || raw_ssid == "--";
        let ssid = if hidden {
            "<Hidden SSID>".to_owned()
        } else {
            raw_ssid.to_owned()
        };

        let band = if frequency_mhz >= 5900 {
            "6GHz".to_owned()
        } else if frequency_mhz >= 4900 {
            "5GHz".to_owned()
        } else {
            "2.4GHz".to_owned()
        };

        let vendor = lookup_oui_vendor(&bssid);
        let vendor_ie_summary = build_ie_summary(wpa_flags, rsn_flags, &band);

        results.push(ScannedWifiFingerprint {
            ssid,
            bssid,
            vendor,
            frequency_mhz,
            channel,
            band,
            channel_width: if frequency_mhz >= 4900 {
                "80 MHz (est.)".to_owned()
            } else {
                "20/40 MHz".to_owned()
            },
            rssi_dbm,
            signal_percent,
            security,
            country_code: "CN".to_owned(),
            hidden,
            wps_info: "Unknown (requires root iw scan)".to_owned(),
            vendor_ie_summary,
            mode,
            last_seen: now.clone(),
        });
    }

    // Deduplicate by BSSID keeping strongest signal, then sort strongest first.
    results.sort_by_key(|a| std::cmp::Reverse(a.signal_percent));
    let mut seen = std::collections::HashSet::new();
    results.retain(|item| seen.insert(item.bssid.clone()));

    Ok(results)
}

fn split_nmcli_escaped(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == ':' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

const fn signal_percent_to_rssi(percent: u8) -> i32 {
    // Standard nmcli/NetworkManager linear approximation: 100% -> -35 dBm, 0% -> -100 dBm.
    -100 + ((percent as i32) * 65) / 100
}

const fn channel_to_freq_mhz(ch: u16) -> u32 {
    if ch >= 1 && ch <= 13 {
        2407 + (ch as u32) * 5
    } else if ch == 14 {
        2484
    } else if ch >= 36 {
        5000 + (ch as u32) * 5
    } else {
        0
    }
}

fn build_ie_summary(wpa_flags: &str, rsn_flags: &str, band: &str) -> String {
    let mut parts = Vec::new();
    if !rsn_flags.is_empty() && rsn_flags != "(none)" {
        parts.push(format!("RSN[{rsn_flags}]"));
    }
    if !wpa_flags.is_empty() && wpa_flags != "(none)" {
        parts.push(format!("WPA[{wpa_flags}]"));
    }
    parts.push(format!("Band[{band}]"));
    parts.join(" · ")
}
