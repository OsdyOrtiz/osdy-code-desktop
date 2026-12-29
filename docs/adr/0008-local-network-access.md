# ADR-0008: Reach the bridge over the local network, unencrypted

- Status: accepted
- Date: 2026-12-29
- Affects: `features/remote` and `core::remote` (the route and its address), `features/settings` (Configuration → Devices). Osdy Code Go and the protocol don't change
- Revisits: [ADR-0005](0005-remote-access-over-tailscale.md), which made Tailscale the only route

## Context

ADR-0005 requires Tailscale signed in on the computer and on every phone. The owner wants something simpler first: with the phone and the computer on the same network, connect without Tailscale.

The published Osdy Code Go already accepts any IPv4 address in the pairing QR and always connects over `ws://`. The desktop alone decides where it can connect.

## Decision

### The user picks one route

Configuration → Devices offers **Tailscale**, still the default, and **Local network**. The choice is `remoteAccessRoute` in `settings.json`: `"lan"` is the local network, and anything else is Tailscale. The bridge listens on one route at a time and never falls back to the other. Remote access itself stays off by default. Changing the route while it is on closes every connection and any open QR, and starts the bridge again.

### Only a private address

On each 30-second look, the bridge asks the system which local address routes out, by connecting a UDP socket to a documentation address (`192.0.2.1`), which sends no packet. It listens on that address only if it is private (RFC 1918), and otherwise nowhere: never on `0.0.0.0`, loopback or a public address. This route never runs the `tailscale` CLI.

The port, QR, pairing, tokens, revocation and previews are the same as over Tailscale. Phones show the computer as "Osdy Code", because this route has no host name to send.

### No encryption, said plainly

WireGuard encrypts the Tailscale route. Nothing encrypts this one: it is plain `ws://`. The page replaces its reassuring note with a warning to use it only on a trusted network.

## Accepted risk

The device token travels in clear text in every `hello`, and the pairing code and new token in every `pair`. Someone who can capture traffic on that network can read the conversations and reuse the token until the device is revoked. A token also gives a shell with the user's privileges ([ADR-0006](0006-remote-terminals.md)). Previews and their cookies travel over plain `http://` too.

Any device on the network can also reach the port, though without a token or an open QR's code the bridge refuses it.

The owner accepts this for trusted networks because the route is opt-in and works with the app already published.

## Consequences

- **Good:** no Tailscale and no phone app update on a shared network.
- **Bad:** a phone knows one address. If DHCP gives the computer another one, the bridge moves to it, but the phone has to scan the QR again. Reserving the address in the router avoids that. Changing the route needs a new scan too.
- **Bad:** with a full-tunnel VPN, the address that routes out can be the VPN's. If it is private, the bridge listens there and not on the Wi-Fi network; if not, it listens nowhere.
- Guest networks that isolate their devices, and firewalls that block incoming connections, keep the phone from connecting.

## Not now

- **TLS or Noise:** encrypting this route needs changes in Osdy Code Go.
- **An own domain** to reach the computer from outside the network.
- Typing an address or choosing a network interface by hand.
