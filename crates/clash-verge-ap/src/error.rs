#[derive(Debug, thiserror::Error)]
pub enum ApError {
    #[error("USB AP wireless adapter not detected")]
    NoAdapter,
    #[error("scanned Wi-Fi network {0} not found")]
    ScannedWifiNotFound(String),
    #[error("privileged AP action failed: {0}")]
    Privileged(String),
    #[error("hostapd exited during startup; inspect `journalctl -t hostapd` or /run/clash-verge-ap/hostapd.conf")]
    HostapdExited,
    #[error("failed to scan nearby Wi-Fi: {0}")]
    Scan(String),
    #[error("invalid AP configuration: {0}")]
    InvalidConfig(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type ApResult<T> = std::result::Result<T, ApError>;
