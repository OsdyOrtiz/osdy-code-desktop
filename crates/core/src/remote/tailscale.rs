//! This computer as Tailscale sees it, from `tailscale status --json`: the
//! address the remote bridge listens on and the name phones show for it.

use std::net::Ipv4Addr;

use serde_json::Value;

/// This computer in its tailnet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub address: Ipv4Addr,
    /// Its Tailscale host name; empty when Tailscale reports none.
    pub name: String,
}

/// Why there's no Tailscale address to listen on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// Tailscale isn't connected: its `BackendState` (`Stopped`,
    /// `NeedsLogin`, …).
    NotConnected(String),
    /// Connected, but without an IPv4 address in Tailscale's range.
    NoAddress,
    /// Not the JSON `tailscale status --json` prints.
    Unreadable,
}

/// This computer's node, from `tailscale status --json`'s output.
pub fn node(status_json: &str) -> Result<Node, Unavailable> {
    let status: Value = serde_json::from_str(status_json).map_err(|_| Unavailable::Unreadable)?;
    let state = status["BackendState"]
        .as_str()
        .ok_or(Unavailable::Unreadable)?;
    if state != "Running" {
        return Err(Unavailable::NotConnected(state.to_owned()));
    }
    let this = &status["Self"];
    let address = this["TailscaleIPs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|ip| ip.parse::<Ipv4Addr>().ok())
        .find(|ip| is_tailscale(*ip))
        .ok_or(Unavailable::NoAddress)?;
    Ok(Node {
        address,
        name: this["HostName"].as_str().unwrap_or_default().to_owned(),
    })
}

/// Whether `ip` is in Tailscale's IPv4 range, `100.64.0.0/10`.
pub fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    first == 100 && (64..128).contains(&second)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn status(state: &str, ips: &[&str]) -> String {
        json!({
            "BackendState": state,
            "Self": {"HostName": "osdy-mac", "DNSName": "osdy-mac.tail1234.ts.net.", "TailscaleIPs": ips},
            "Peer": {"nodekey:1": {"HostName": "pixel", "TailscaleIPs": ["100.100.1.1"]}}
        })
        .to_string()
    }

    #[test]
    fn a_connected_computer_listens_on_its_tailscale_ipv4() {
        assert_eq!(
            node(&status("Running", &["fd7a:115c:a1e0::1", "100.123.4.5"])),
            Ok(Node {
                address: Ipv4Addr::new(100, 123, 4, 5),
                name: "osdy-mac".into(),
            })
        );
    }

    #[test]
    fn a_disconnected_tailscale_says_its_state() {
        assert_eq!(
            node(&status("Stopped", &["100.123.4.5"])),
            Err(Unavailable::NotConnected("Stopped".into()))
        );
        assert_eq!(
            node(&status("NeedsLogin", &[])),
            Err(Unavailable::NotConnected("NeedsLogin".into()))
        );
    }

    #[test]
    fn only_an_address_in_tailscales_range_is_used() {
        assert_eq!(
            node(&status("Running", &["fd7a:115c:a1e0::1"])),
            Err(Unavailable::NoAddress)
        );
        assert_eq!(
            node(&status("Running", &["192.168.1.20"])),
            Err(Unavailable::NoAddress)
        );
        assert_eq!(node(&status("Running", &[])), Err(Unavailable::NoAddress));
    }

    #[test]
    fn output_that_isnt_tailscales_status_is_unreadable() {
        assert_eq!(node("not json"), Err(Unavailable::Unreadable));
        assert_eq!(node("{}"), Err(Unavailable::Unreadable));
    }

    #[test]
    fn a_missing_host_name_leaves_the_name_empty() {
        let status = json!({"BackendState": "Running", "Self": {"TailscaleIPs": ["100.64.0.1"]}});
        assert_eq!(
            node(&status.to_string()),
            Ok(Node {
                address: Ipv4Addr::new(100, 64, 0, 1),
                name: String::new(),
            })
        );
    }

    #[test]
    fn tailscales_range_is_100_64_0_0_slash_10() {
        assert!(is_tailscale(Ipv4Addr::new(100, 64, 0, 0)));
        assert!(is_tailscale(Ipv4Addr::new(100, 127, 255, 255)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 63, 255, 255)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 0)));
        assert!(!is_tailscale(Ipv4Addr::new(10, 64, 0, 1)));
    }
}
