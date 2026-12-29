# Internet route: reaching the computer through a relay

With the **Internet** route, a phone reaches its own computer from anywhere, without Tailscale or a shared network. Both connect out to a small relay on Cloudflare ([osdy-relay](https://github.com/OsdyOrtiz/osdy-relay)), which passes encrypted messages between them. Why it works this way: [ADR-0010](adr/0010-internet-relay-on-cloudflare.md). What travels inside: [`remote-protocol.md`](remote-protocol.md).

## Set it up

1. Get the relay link from whoever runs the relay. It looks like `https://<address>/#<key>`. To run your own, follow the osdy-relay README.
2. In Configuration → Devices, choose **Internet** and paste the link. The page then shows only its address, never the key.
3. Turn Osdy Code Go on and wait for "Ready: waiting for your phone."
4. Press **Pair a phone**, scan the code with a version of Osdy Code Go that supports this route, and allow it on the computer.

The phone needs no typing: the QR carries the relay's address. If the operator changes the relay's key, paste the new link; the phone keeps working. If the relay moves to another address, the phone also has to scan a new QR.

## Who can do what

| | Can | Can't |
| --- | --- | --- |
| Relay, Cloudflare and the operator | See IP addresses, both public keys, times and message sizes; cut the connection | Read or change what travels, or pair a phone |
| Someone with the relay link | Register their own computer and use up the operator's quota | Reach anyone else's computer |
| Someone with the phone's token only | Nothing: it works only with that phone's keys | |
| The paired phone | Everything the remote protocol allows, terminals included | |

The desktop treats the relay as untrusted. Anything unexpected from it ends the connection, and none of its text is shown or logged.

## What each side checks

1. **TLS.** The desktop connects to `wss://<address>/v1/desktop/<route>` and checks the certificate against Mozilla's roots. `http://` links work only for `127.0.0.1` and `localhost`, for local tests.
2. **Relay key.** It goes in the `Authorization` header. A wrong one gets HTTP 401 and its own message on the page.
3. **Admission.** Each side signs the relay's fresh 32-byte challenge with its Ed25519 key. The route is the desktop's public key, and the desktop names the one phone that may connect: the open QR's, the paired one, or none (`-`).
4. **Noise.** The phone already knows the desktop's key from the QR and checks it. The handshake is bound to that route and circuit, and carries no data.
5. **Remote protocol.** Only then can the phone send `pair` or `hello`. `pair` needs the code of the QR that circuit was admitted with, and an approval on the computer. `hello` needs a token whose device has exactly that phone's Noise key.

The relay's messages, close codes and quotas are in the osdy-relay README.

## Pairing QR

```text
osdy-remote://relay?v=1&relay=<host[:port]>&route=<hex>&key=<base64url>&invite=<base64url>&code=<base64url>
```

| Field | Meaning |
| --- | --- |
| `relay` | The relay's address, percent-encoded. The phone always uses `wss://`. |
| `route` | The desktop's Ed25519 public key, 64 lowercase hex characters. |
| `key` | The desktop's X25519 public key for Noise. |
| `invite` | A fresh 32-byte Ed25519 seed: the phone's admission key. The desktop keeps only its public half. |
| `code` | The one-time pairing code, with the same rules as [the direct one](remote-protocol.md#pairing-qr). |

Values are unpadded base64url. The relay key is not in the QR.

## Encrypted channel

`Noise_IK_25519_ChaChaPoly_SHA256`, started by the phone, with both handshake payloads empty and the prologue `relay-v1/<route>/ready <nonce>`, where the relay picks the nonce for each circuit. Every message after it is one encrypted record of at most 65,535 bytes:

| First byte | Body |
| --- | --- |
| `00` | The last (or only) part of a JSON frame |
| `01` | A part with more to come |
| `02`, `03` | Ping and pong, empty |
| `04` | Close: a big-endian `u16` code and a UTF-8 reason |

A text part holds up to 65,518 bytes, and a whole frame up to 1 MiB. The close codes are the [protocol's](remote-protocol.md#opening-a-connection). A record that doesn't decrypt, is replayed or is malformed ends the circuit.

## Identity and storage

The desktop creates two keys the first time it uses the route: an Ed25519 admission seed and an X25519 Noise key. They live in the system's credential store, as `osdy-code-desktop-relay://admission` and `osdy-code-desktop-relay://noise`:

- **macOS:** Keychain.
- **Windows:** Credential Manager, where GPUI adds the prefix `zed:url=`.
- **Linux:** the Secret Service (GNOME Keyring, KWallet and the like). Without one, this route doesn't work.

There is no file fallback. If the store fails, the page says so and nothing is replaced; turning Osdy Code Go off and on tries again. A copy running with `GENTLE_SHELL_GPUI_DATA_DIR` has its own entries, so to the relay it is another computer. Losing the keys means pairing the phone again.

The link is `remoteAccessRelay` in `settings.json`, key included: it lets a computer use the relay, but opens none. The paired phone's two public keys are saved with its record in `remote-devices.json`, and its token's SHA-256 carries the prefix `relay:`, so an app version without this route can't take that token over Tailscale or the local network.

## Lifecycle

- **One route at a time.** Changing it, changing the link or turning Osdy Code Go off closes the session and any open QR. On this route nothing listens on the computer.
- **One phone.** Approving another replaces and revokes the previous one in the same write; the confirmation says so. Revoking it closes its session and registers `-`.
- **Tokens stay on their route.** A phone paired here is refused by Tailscale and the local network, and the other way round.
- **Retries.** After a failure the desktop waits 1, 2, 4, 8, 16 and then 30 seconds. The count starts over after a session or when the phone to register changes.
- **Liveness.** While waiting, the desktop pings the relay every 20 seconds and leaves after 40 of silence. In a session the encrypted pings do that with the phone.
- **Takeover.** A newer connection from the same computer or phone replaces the older one, so a dead socket doesn't block the way.
- **Sleep.** Only a phone that has said `hello` or paired keeps the computer awake; waiting for one doesn't.

## Limits

- No web previews: `open_preview` answers `unsupported`.
- One phone per computer. To pair another, the connected one has to leave or be revoked first.
- A phone paired by Tailscale or the local network has to pair again to use this route.
- After repeated failures, coming back can take up to 30 seconds.
- If the relay is down or out of quota, this route stops until it returns. The other two don't depend on it.

## Test against a real relay

An ignored test pairs a synthetic phone through a running relay, for example `wrangler dev`. It uses temporary keys and folders, never the credential store:

```bash
OSDY_RELAY_LINK='http://127.0.0.1:8787/#<key>' cargo test -p gentle-shell-gpui real_relay -- --ignored
```
