//! Where this computer is in its local network.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use gentle_core::remote::route::is_lan;
use gentle_core::remote::tailscale::Node;

use super::Missing;

/// The address this computer sends from, as the system routes it. Connecting
/// a UDP socket sends no packet; 192.0.2.1 is a documentation address.
pub fn local_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(_) => None,
    }
}

/// This computer at `address`, when the bridge may listen there. Without a
/// name: phones show the app's.
pub fn node(address: Option<Ipv4Addr>) -> Result<Node, Missing> {
    let address = address
        .filter(|ip| is_lan(*ip))
        .ok_or(Missing::NoLocalAddress)?;
    Ok(Node {
        address,
        name: String::new(),
    })
}
