# ADR-0005: Follow and drive agents from a phone over Tailscale

- Status: accepted
- Date: 2026-12-07
- Affects: new `features/remote` and `core::remote`, `features/session` (a second reader of the transcript, answering a dialog by id), `features/settings`, and Osdy Code Go, the mobile app, in its own repository (`OsdyCodeGo`)

## Context

Osdy Code Desktop is not sold: its owner and his team use it. They want to follow and continue their agents' work from an Android or iOS phone, away from the computer and outside its network, by scanning a QR. The computer stays on.

From the phone they need to:

- see the workspaces and their agent tabs, and resume past conversations
- follow a conversation live
- send prompts, including while the agent runs
- press Stop
- answer dialogs and approvals
- switch the permission mode, YOLO and Super Yolo included
- get a notification when an agent needs them

What exists today:

- Each tab drives Gentle Shell over JSONL (`pi-rpc`).
- `gentle_core::transcript` reduces those events into the conversation's items.
- Dialogs arrive as `extension_ui_request` and are answered with `extension_ui_response`.
- The four permission modes are typed in Desktop RPC (`PermissionMode`, `issue_set_permission_mode` in `pi-rpc/src/desktop_rpc.rs`).
- `gentle_core::background::Light` already ranks "needs you", working, subagents and jobs.
- The only listener is the single-instance IPC, which accepts connections from this computer only (loopback). Nothing accepts connections from other machines.

## Decision

### Network: Tailscale only, no relay

The desktop runs a WebSocket server, the **remote bridge**. It is off until turned on in Configuration and listens only on the computer's Tailscale address (IPv4 `100.64.0.0/10`), never on all interfaces or the local network.

The phone reaches it through the user's tailnet, the way an SSH or mosh client such as Moshi does. Tailscale's WireGuard already encrypts the traffic and only lets the user's own devices in, so the bridge speaks plain `ws://` and adds no encryption of its own.

The port is picked by the system the first time the bridge starts and saved, so the phone finds the same one after a restart. While the bridge is on but has no address (Tailscale not connected yet, for example right after a reboot), it looks for one again every 30 seconds.

### Pairing: one-time QR, one token per device

- **QR:** Configuration → Devices → *Pair a phone* shows a QR containing an `osdy-remote://pair` URL. The URL carries the protocol version, the Tailscale address and port, the computer's name, and a one-time code (32 random bytes, base64url). The code is valid for 2 minutes, works once, and dies when the QR closes.
- **Confirmation:** the phone connects and sends `pair` with the code and its name. The desktop asks *Pair "<device>"?* on screen.
- **Token:** on yes, the desktop returns a device token (32 random bytes).
  - The phone keeps it in its secure storage (`expo-secure-store`: Android Keystore, iOS Keychain).
  - The desktop keeps only the token's SHA-256, with the device's name, platform and dates, in `remote-devices.json` in the app's data folder.
- **Later connections** start with `hello` carrying the token. An unknown or revoked token closes the connection. Revoking a device in Configuration also closes its open connections at once.
- **Shared tailnets:** team members who share a tailnet can reach the port; the token is what keeps them out of each other's computers.

### What the phone can do

The bridge invents no behavior: each request runs the same code path as the desktop's own control, so the phone and the window can't disagree.

| Phone | Desktop path |
| --- | --- |
| `prompt` | The composer's send (`send_prompt_with`). While the agent runs, it adds `streamingBehavior: "steer"`, as the composer does. |
| `stop` | The Stop button: `abort_bash` for a running `!command`, otherwise `clear_queue` then `abort`. |
| `answer` | The dialog's response (`respond_ui`), **by request id**. The window answers the front of its queue; the phone must name the request it saw. A request already answered elsewhere, or timed out, returns `stale_request`. |
| `set_permission_mode` | The permission picker (`issue_set_permission_mode`), with any of `normal`, `auto`, `yolo`, `super-yolo`. The phone asks for Face ID or a fingerprint before `yolo` and `super-yolo`; the desktop trusts the paired device. |
| `list_sessions`, `resume_session` | The Sessions screen: the saved conversations of the workspace's folder (`sessions/discovery.rs`), resumed in a new agent tab, as picking one there does. A conversation already open in a tab returns that tab, never a second agent writing to the same file. |

Not in v1:

- files, Git and terminals (terminals: see [ADR-0006](0006-remote-terminals.md))
- images in either direction
- Gentle Tower, never: it will be replaced

### Live conversation: a snapshot, then suffix patches

Two facts shape this. Transcript items have no stable ids, and the window's view consumes the transcript's dirty marker. So for each agent the phone follows, the bridge keeps the list it last sent, converted to the wire form in `core::remote`, and sends only the part that changed:

- **`snapshot {epoch, items}`** when the phone subscribes, or when the conversation is replaced (`load_messages`, switching sessions). A replacement gets a new `epoch`.
- **`patch {epoch, from, items}`** otherwise: replace everything from index `from` onward with `items`.

Limits:

- At most 10 messages per second per agent.
- Long texts and tool outputs are cut at a fixed size and marked `truncated: true`.
- A snapshot holds the last 200 items.

### Notifications

A push goes out when an agent needs the user (a dialog or approval arrives) or finishes a turn, and that device has no open connection. The desktop sends it through Expo's push service (`https://exp.host/--/api/v2/push/send`), which delivers it via FCM or APNs.

The message names the workspace and what happened ("needs you", "finished"). It never carries conversation text, prompts, code or tool output. The phone registers its Expo push token after pairing. This is the only data that leaves the computer outside the tailnet.

### Keeping the computer reachable

While a phone is connected, the bridge holds the app's existing sleep inhibitor (`platform/keep_awake.rs`), so the computer doesn't sleep in the middle of a session. With no phone connected, the computer's own energy settings decide.

### Where the code goes

- **`crates/core/src/remote/`**, tested there:
  - the contract's types (serde) and the QR URL
  - the wire form of transcript items and the suffix diff
  - the device store's format
  - the Tailscale range check and when to send a push
- **`crates/app/src/features/remote/`**:
  - the server: blocking `tungstenite`, one thread per connection, since there are only a handful of devices
  - the pairing screen and its QR (`qrcode`) and the device list
  - routing requests to each `SessionView` and their events back
- **Osdy Code Go**, the mobile app (Expo, React Native, TypeScript; Android first), lives in its own repository, `OsdyCodeGo`, and follows [`../remote-protocol.md`](../remote-protocol.md), the contract's reference.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Own relay with end-to-end encryption | "Scan and go" without Tailscale, but a service to host and keep running. Left for last, only if Tailscale stops being enough. The contract doesn't depend on who opens the connection. |
| Tunnel (Cloudflare Tunnel, ngrok) | Puts an endpoint that can run shell commands on the public internet, and the provider sees the traffic unless we encrypt it again. |
| Gentle Tower's page over Tailscale | Not ours, planned to be replaced, and not verified to cover the desktop's own tabs. |
| Forward Pi's raw JSONL to the phone | The phone would reimplement the transcript reducer in TypeScript. One reducer in `core` keeps both views identical. |
| TLS with `tailscale cert` | Needs HTTPS turned on in each tailnet and certificate renewal, for traffic WireGuard already encrypts. |
| Encryption in the app protocol | Only needed with a relay; Tailscale already encrypts from device to device. |

## Consequences

- **Good:** no server to run, and nothing listens outside the tailnet.
- **Good:** each action has one implementation, shared by the window and the phone.
- **Good:** the phone draws what the desktop's reducer produced, so both show the same conversation.
- **Bad:** every phone and computer needs Tailscale signed in to the same (or a shared) tailnet.
- **Bad:** plain `ws://` requires the mobile app to allow unencrypted traffic (`usesCleartextTraffic` on Android, an ATS exception on iOS). That is acceptable only because the tailnet is the only route.
- **Bad:** a phone in YOLO or Super Yolo runs commands on the computer with no confirmation. The phone's lock, the biometric check and revocation are the guard.
- **Bad:** notifications depend on Expo and on Google's or Apple's delivery, which isn't guaranteed.
- Adds the crates `tungstenite` and `qrcode`, reviewed as [`../security.md`](../security.md) asks.
