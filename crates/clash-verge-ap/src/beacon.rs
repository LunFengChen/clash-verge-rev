use crate::model::SimulatedWifiEntry;

/// Builds a Radiotap + IEEE 802.11 Beacon frame for a simulated neighbor AP.
/// Used by the monitor-mode injector to broadcast realistic neighbor beacons
/// on the active AP channel without disrupting connected stations.
///
/// The Radiotap header carries the channel and a per-frame TX power so the
/// receiver observes the varied RSSI levels the UI advertises (drivers may
/// clamp the requested power).
pub fn build_beacon_frame(
    entry: &SimulatedWifiEntry,
    channel: u16,
    interval_tu: u16,
    seq: u16,
    tsf_us: u64,
) -> Vec<u8> {
    let bssid = parse_mac(&entry.bssid);
    let freq = channel_frequency_mhz(channel);
    let is_5ghz = channel >= 36;
    let mut frame = Vec::with_capacity(256);

    // Radiotap header: Channel (bit 3) + dBm TX Power (bit 10). 8 + 4 + 1 bytes.
    frame.extend_from_slice(&[0x00, 0x00, 0x0d, 0x00]);
    frame.extend_from_slice(&0x0000_0408u32.to_le_bytes());
    frame.extend_from_slice(&freq.to_le_bytes());
    let channel_flags: u16 = if is_5ghz { 0x0100 } else { 0x0080 };
    frame.extend_from_slice(&channel_flags.to_le_bytes());
    let band_offset = if is_5ghz { 47 } else { 40 };
    let tx_power = (entry.rssi_dbm + band_offset).clamp(-20, 20) as i8;
    frame.push(tx_power as u8);

    // IEEE 802.11 Management Beacon Header (24 bytes)
    // Frame Control: Beacon (0x80, 0x00), Duration: 0x0000
    frame.extend_from_slice(&[0x80, 0x00, 0x00, 0x00]);
    // Destination: Broadcast ff:ff:ff:ff:ff:ff
    frame.extend_from_slice(&[0xff; 6]);
    // Source Address: BSSID
    frame.extend_from_slice(&bssid);
    // BSSID
    frame.extend_from_slice(&bssid);
    // Sequence Control: seq << 4
    let seq_ctrl = (seq & 0x0fff) << 4;
    frame.extend_from_slice(&seq_ctrl.to_le_bytes());

    // Fixed Parameters (12 bytes)
    // Timestamp (8 bytes)
    frame.extend_from_slice(&tsf_us.to_le_bytes());
    // Beacon Interval in TU
    frame.extend_from_slice(&interval_tu.to_le_bytes());
    // Capability Info: ESS (0x0001) + Privacy (0x0010 if secured) + Short Preamble (0x0020)
    let cap: u16 = if entry.security.eq_ignore_ascii_case("open") {
        0x0421
    } else {
        0x0431
    };
    frame.extend_from_slice(&cap.to_le_bytes());

    // Tagged Parameter 0: SSID
    let ssid_bytes = entry.ssid.as_bytes();
    let ssid_len = ssid_bytes.len().min(32);
    frame.push(0x00);
    frame.push(ssid_len as u8);
    frame.extend_from_slice(&ssid_bytes[..ssid_len]);

    // Tagged Parameter 1: Supported Rates (6, 9, 12, 18, 24, 36, 48, 54 Mbps)
    frame.extend_from_slice(&[0x01, 0x08, 0x8c, 0x12, 0x98, 0x24, 0xb0, 0x48, 0x60, 0x6c]);

    // Tagged Parameter 3: DS Parameter Set (Current Channel)
    frame.extend_from_slice(&[0x03, 0x01, (channel & 0xff) as u8]);

    // Tagged Parameter 7: 802.11d Country IE
    let cc = entry.country_code.as_bytes();
    let c0 = cc.first().copied().unwrap_or(b'C');
    let c1 = cc.get(1).copied().unwrap_or(b'N');
    frame.extend_from_slice(&[0x07, 0x06, c0, c1, b' ', 0x01, 0x0d, 0x14]);

    // Tagged Parameter 48: RSN IE (WPA2-PSK CCMP / WPA3-SAE / transition mode)
    if !entry.security.eq_ignore_ascii_case("open") {
        let mut akm_suites: Vec<[u8; 4]> = Vec::new();
        if entry.security.contains("WPA2") || !entry.security.contains("WPA3") {
            akm_suites.push([0x00, 0x0f, 0xac, 0x02]); // PSK
        }
        if entry.security.contains("WPA3") {
            akm_suites.push([0x00, 0x0f, 0xac, 0x08]); // SAE
        }
        let mut rsn = vec![
            0x01, 0x00, // Version 1
            0x00, 0x0f, 0xac, 0x04, // Group Cipher: CCMP
            0x01, 0x00, // Pairwise Cipher Count: 1
            0x00, 0x0f, 0xac, 0x04, // Pairwise Cipher: CCMP
        ];
        rsn.extend_from_slice(&(akm_suites.len() as u16).to_le_bytes());
        for suite in &akm_suites {
            rsn.extend_from_slice(suite);
        }
        rsn.extend_from_slice(&[0x00, 0x00]); // RSN Capabilities
        frame.push(0x30);
        frame.push(rsn.len() as u8);
        frame.extend_from_slice(&rsn);
    }

    // Optional Vendor Specific IE (already includes 0xdd + len + payload)
    if let Some(vendor_bytes) = decode_hex(&entry.vendor_ie_hex)
        && vendor_bytes.len() >= 5
        && vendor_bytes[0] == 0xdd
    {
        frame.extend_from_slice(&vendor_bytes);
    }

    frame
}

const fn channel_frequency_mhz(channel: u16) -> u16 {
    match channel {
        1..=13 => 2407 + channel * 5,
        14 => 2484,
        36..=177 => 5000 + channel * 5,
        _ => 2412,
    }
}

fn parse_mac(mac: &str) -> [u8; 6] {
    let mut out = [0u8; 6];
    for (slot, part) in out.iter_mut().zip(mac.split(':')) {
        *slot = u8::from_str_radix(part, 16).unwrap_or(0);
    }
    out
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    let clean = hex.trim();
    if clean.is_empty() || !clean.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    for pair in bytes.as_chunks::<2>().0 {
        let s = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    Some(out)
}
