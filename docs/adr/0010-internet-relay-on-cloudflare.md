# ADR-0010: Reach the computer over the internet through a relay it doesn't trust

- Status: accepted
- Date: 2026-12-29
- Affects: `features/remote` and `core::remote` (the route, the relay link, admission, Noise, device records), `features/settings` (Configuration → Devices), Osdy Code Go and the relay, in its own repository (`osdy-relay`). Remote protocol v1's methods don't change
- Revisits: [ADR-0008](0008-local-network-access.md), which left reaching the computer from outside for later

## Context

Some users want to reach their computer from outside without Tailscale on the computer or on the phone. They are six to ten people. Nothing can be installed on the company's server, and home routers and mobile networks don't accept incoming connections.

## Decision

### A relay both sides connect out to

The computer and the phone each open an outgoing connection to a relay, which joins them. Neither needs an open port, a public address or a VPN. Each person reaches only their own computer.

### Cloudflare Workers

The relay is a Worker with one Durable Object per computer. An idle connection hibernates, so a computer that waits all day costs almost nothing, and the free plan is meant to be enough for this group. One person deploys it; the others paste a link. A server of our own would need maintenance and a place to run. Vercel's functions and GitHub don't keep a socket open for each waiting computer.

### End-to-end encryption, because the relay isn't ours to trust

TLS ends at Cloudflare, so on its own it would leave every conversation, token and terminal readable there. The phone and the computer therefore run Noise IK inside the relay's connection. The QR carries the computer's key, which the phone pins, and the computer accepts a token only together with the paired phone's key. A token is never enough on its own.

The computer's keys live in the system's credential store, without a file fallback: a key in a file would look protected and not be.

### A relay key that only opens the relay

The apps are public, and without a key anyone who learned the address could spend the operator's quota. The link the operator shares carries one. It gives no access to any computer: that takes the phone's keys, its token and, the first time, an approval on the computer. So the link is kept in `settings.json`, and the page never shows its key again.

### Takeover instead of relay pings

The relay can't ping without waking up and spending quota, so it may not notice a dead connection. Instead, a newer connection that proves the same identity replaces the older one. The computer sends the pings, which Cloudflare answers without waking the relay.

### One route and one phone

Internet is a third choice next to Tailscale and the local network, one at a time and never a fallback. The pilot linked two routes to one phone; that needed extra methods, extra state and joint revocation, and nobody asked for it. A computer keeps one phone on this route, because the relay admits one named phone per computer. Approving another revokes the previous one.

## Accepted risk

- **Metadata:** the operator and Cloudflare see IP addresses, public keys, times and message sizes.
- **Quota:** someone with the link can use it up. Someone who only knows the address can also spend part of it with refused attempts, although the relay limits them per IP address. When it runs out, this route stops for everyone until it resets.
- **One operator:** the route depends on one person's Cloudflare account. Tailscale and the local network don't.
- **Reach:** a paired phone gets a shell on the computer ([ADR-0006](0006-remote-terminals.md)) from anywhere, not only from a private network. A lost phone has to be revoked at once; the page says so.

## Consequences

- **Good:** it works behind any router and on mobile data, and the phone only scans a QR.
- **Good:** nothing listens on the computer on this route.
- **Bad:** more to maintain: a third repository, its deployment, and Noise on both sides.
- **Bad:** on Linux it needs a Secret Service.
- **Bad:** two TLS and encryption layers mean the relay can't help debug what travels.

## Not now

- Web previews through the relay.
- Several phones per computer, or the same phone on two routes.
- An own domain in front of the computer.
