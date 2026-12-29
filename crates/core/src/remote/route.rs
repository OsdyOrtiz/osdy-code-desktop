//! How phones reach this computer (docs/adr/0008-local-network-access.md):
//! the saved choice and the addresses the local network route accepts.

use std::net::Ipv4Addr;

use serde_json::Value;

/// The one route the remote bridge listens on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Route {
    #[default]
    Tailscale,
    /// The local network, unencrypted.
    Lan,
}

impl Route {
    /// The route `remoteAccessRoute` names; anything but `"lan"` is Tailscale.
    pub fn from_setting(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str) {
            Some("lan") => Self::Lan,
            _ => Self::Tailscale,
        }
    }

    /// The value saved in `remoteAccessRoute`.
    pub fn setting(self) -> &'static str {
        match self {
            Self::Tailscale => "tailscale",
            Self::Lan => "lan",
        }
    }
}

/// Whether the local network route may listen on `ip`: only a private
/// address (RFC 1918), never a public, loopback or link-local one.
pub fn is_lan(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_lan_selects_the_local_network() {
        assert_eq!(Route::from_setting(None), Route::Tailscale);
        for other in [json!("LAN"), json!("wan"), json!(true), json!(null)] {
            assert_eq!(Route::from_setting(Some(&other)), Route::Tailscale);
        }
        for route in [Route::Tailscale, Route::Lan] {
            assert_eq!(Route::from_setting(Some(&json!(route.setting()))), route);
        }
        assert_eq!(Route::from_setting(Some(&json!("lan"))), Route::Lan);
    }

    #[test]
    fn the_local_network_takes_only_private_addresses() {
        for ip in [
            "10.0.0.1",
            "10.255.255.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.20",
        ] {
            assert!(is_lan(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "172.15.0.1",
            "172.32.0.1",
            "192.169.0.1",
            "8.8.8.8",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "0.0.0.0",
        ] {
            assert!(!is_lan(ip.parse().unwrap()), "{ip}");
        }
    }
}
