//! The internet route's wire: the relay link its operator shares, the
//! registration, controls, QR and the records carried inside Noise. Pure
//! text and bytes; the app owns sockets, keys and the Noise state.

use std::time::Duration;

use super::pairing::encode;
use super::protocol::{MAX_FRAME, VERSION};

/// The largest binary message the relay forwards, and Noise's own limit.
pub const MAX_MESSAGE: usize = 65_535;
/// ChaChaPoly's tag on every Noise transport message.
const TAG: usize = 16;
/// The largest decrypted record: a kind byte and its body.
pub const MAX_RECORD: usize = MAX_MESSAGE - TAG;
/// The Noise pattern both endpoints speak.
pub const NOISE: &str = "Noise_IK_25519_ChaChaPoly_SHA256";

const TEXT_END: u8 = 0x00;
const TEXT_MORE: u8 = 0x01;
const PING: u8 = 0x02;
const PONG: u8 = 0x03;
const CLOSE: u8 = 0x04;

/// An Ed25519 or X25519 public key as the relay names it: 64 lowercase hex.
pub fn is_key_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the relay's operator shares, `https://<host[:port]>/#<relay key>`:
/// where the relay is and the key that lets a computer use it. No `Debug`:
/// the key must not reach a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Access {
    secure: bool,
    /// `<host[:port]>`, lowercase.
    host: String,
    key: String,
}

impl Access {
    pub fn parse(link: &str) -> Option<Self> {
        let link = link.trim();
        let (secure, rest) = match link.strip_prefix("https://") {
            Some(rest) => (true, rest),
            None => (false, link.strip_prefix("http://")?),
        };
        let (host, key) = rest.split_once("/#")?;
        let key_valid = key.len() == 43
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        let host = host.to_ascii_lowercase();
        let (name, port) = match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host.as_str(), None),
        };
        let port_valid = port.is_none_or(|port| {
            port.parse::<u16>()
                .is_ok_and(|number| number != 0 && number.to_string() == port)
        });
        // Plain text only for a relay on this computer, in local tests.
        let name_valid = if secure {
            is_dns_name(name)
        } else {
            matches!(name, "127.0.0.1" | "localhost")
        };
        (key_valid && port_valid && name_valid).then(|| Self {
            secure,
            key: key.to_owned(),
            host,
        })
    }

    /// The relay's `<host[:port]>`: what the QR and the screen may show.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The host and port to connect to.
    pub fn address(&self) -> (&str, u16) {
        let default = if self.secure { 443 } else { 80 };
        match self.host.split_once(':') {
            Some((name, port)) => (name, port.parse().unwrap_or(default)),
            None => (&self.host, default),
        }
    }

    /// Where the computer of `route` registers.
    pub fn url(&self, route: &str) -> String {
        let scheme = if self.secure { "wss" } else { "ws" };
        format!("{scheme}://{}/v1/desktop/{route}", self.host)
    }

    /// The `Authorization` header that lets this computer in.
    pub fn authorization(&self) -> String {
        format!("Bearer {}", self.key)
    }
}

/// A DNS name in lowercase ASCII, not an IP address.
fn is_dns_name(name: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    name.len() <= 253
        && name.split('.').all(label)
        && !name
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().all(|b| b.is_ascii_digit()))
}

/// `register <route> <phone>`: the phone admission key the relay may admit,
/// or `-` while no phone may connect. `None` for a malformed key.
pub fn register_request(route: &str, phone: Option<&str>) -> Option<String> {
    if !is_key_hex(route) || phone.is_some_and(|phone| !is_key_hex(phone) || phone == route) {
        return None;
    }
    Some(format!("register {route} {}", phone.unwrap_or("-")))
}

/// What the admission key signs: `osdy-relay-v1:<request>:` and the challenge.
pub fn proof(request: &str, challenge: &[u8]) -> Vec<u8> {
    let mut proof = format!("osdy-relay-v1:{request}:").into_bytes();
    proof.extend_from_slice(challenge);
    proof
}

/// The relay's text controls a Desktop expects before a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    Registered,
    Incoming,
    /// `ready <nonce>`: the circuit's 128-bit ID, 32 lowercase hex.
    Ready(String),
}

impl Control {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "registered" => Self::Registered,
            "incoming" => Self::Incoming,
            _ => {
                let nonce = text.strip_prefix("ready ")?;
                let valid = nonce.len() == 32
                    && nonce
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
                if !valid {
                    return None;
                }
                Self::Ready(nonce.to_owned())
            }
        })
    }
}

/// The Noise prologue binding the handshake to this route and circuit.
pub fn prologue(route: &str, nonce: &str) -> String {
    format!("relay-v1/{route}/ready {nonce}")
}

/// The internet route's pairing QR. The phone always reaches `relay` (its
/// host and port) over TLS.
pub fn qr_url(relay: &str, route: &str, key: &str, invite: &str, code: &str) -> String {
    format!(
        "osdy-remote://relay?v={VERSION}&relay={}&route={}&key={}&invite={}&code={}",
        encode(relay),
        encode(route),
        encode(key),
        encode(invite),
        encode(code)
    )
}

/// The wait before registering again after `failures` failed attempts in a
/// row: 1, 2, 4, 8, 16, then 30 seconds.
pub fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs((1u64 << failures.min(5)).min(30))
}

/// A JSON frame cut into records that each fit one Noise message.
pub fn text_records(text: &str) -> Vec<Vec<u8>> {
    let bytes = text.as_bytes();
    let body = MAX_RECORD - 1;
    let mut records = Vec::with_capacity(bytes.len() / body + 1);
    let mut chunks = bytes.chunks(body).peekable();
    if chunks.peek().is_none() {
        return vec![vec![TEXT_END]];
    }
    while let Some(chunk) = chunks.next() {
        let kind = if chunks.peek().is_some() {
            TEXT_MORE
        } else {
            TEXT_END
        };
        let mut record = Vec::with_capacity(chunk.len() + 1);
        record.push(kind);
        record.extend_from_slice(chunk);
        records.push(record);
    }
    records
}

pub fn ping_record() -> Vec<u8> {
    vec![PING]
}

pub fn pong_record() -> Vec<u8> {
    vec![PONG]
}

pub fn close_record(code: u16, reason: &str) -> Vec<u8> {
    let mut record = vec![CLOSE];
    record.extend_from_slice(&code.to_be_bytes());
    // Close reasons are short; cut at a character boundary anyway.
    let mut end = reason.len().min(MAX_RECORD - 3);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    record.extend_from_slice(&reason.as_bytes()[..end]);
    record
}

/// A complete record, as the session reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Text(String),
    Ping,
    Pong,
    Close(u16, String),
}

/// Why a session ends on a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

/// Reassembles JSON frames from records, bounded to one v1 frame.
#[derive(Debug, Default)]
pub struct Reassembly {
    partial: Vec<u8>,
}

impl Reassembly {
    /// One decrypted record: `None` while a frame is incomplete.
    pub fn push(&mut self, record: &[u8]) -> Result<Option<Record>, Malformed> {
        let (&kind, body) = record.split_first().ok_or(Malformed)?;
        if record.len() > MAX_RECORD {
            return Err(Malformed);
        }
        match kind {
            TEXT_END | TEXT_MORE => {
                if self.partial.len() + body.len() > MAX_FRAME {
                    return Err(Malformed);
                }
                self.partial.extend_from_slice(body);
                if kind == TEXT_MORE {
                    return Ok(None);
                }
                let frame = std::mem::take(&mut self.partial);
                String::from_utf8(frame)
                    .map(|text| Some(Record::Text(text)))
                    .map_err(|_| Malformed)
            }
            PING if body.is_empty() => Ok(Some(Record::Ping)),
            PONG if body.is_empty() => Ok(Some(Record::Pong)),
            CLOSE if body.len() >= 2 => {
                let code = u16::from_be_bytes([body[0], body[1]]);
                let reason = std::str::from_utf8(&body[2..]).map_err(|_| Malformed)?;
                Ok(Some(Record::Close(code, reason.to_owned())))
            }
            _ => Err(Malformed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTE: &str = "3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29";
    const PHONE: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

    #[test]
    fn registration_names_the_route_and_the_admitted_phone_or_none() {
        assert_eq!(
            register_request(ROUTE, Some(PHONE)).unwrap(),
            format!("register {ROUTE} {PHONE}")
        );
        assert_eq!(
            register_request(ROUTE, None).unwrap(),
            format!("register {ROUTE} -")
        );
    }

    #[test]
    fn registration_rejects_malformed_or_reused_keys() {
        let upper = ROUTE.to_uppercase();
        let short = &ROUTE[..63];
        for (route, phone) in [
            (upper.as_str(), Some(PHONE)),
            (short, Some(PHONE)),
            (ROUTE, Some(short)),
            (ROUTE, Some("-")),
            (ROUTE, Some(ROUTE)),
            (ROUTE, Some(&upper[..])),
        ] {
            assert_eq!(register_request(route, phone), None, "{route} {phone:?}");
        }
    }

    #[test]
    fn the_proof_signs_the_exact_request_then_the_challenge() {
        let request = format!("register {ROUTE} -");
        let proof = proof(&request, &[0, 255]);
        let mut expected = format!("osdy-relay-v1:register {ROUTE} -:").into_bytes();
        expected.extend_from_slice(&[0, 255]);
        assert_eq!(proof, expected);
    }

    #[test]
    fn controls_are_exact_and_ready_carries_a_128_bit_nonce() {
        let nonce = "00112233445566778899aabbccddeeff";
        assert_eq!(Control::parse("registered"), Some(Control::Registered));
        assert_eq!(Control::parse("incoming"), Some(Control::Incoming));
        assert_eq!(
            Control::parse(&format!("ready {nonce}")),
            Some(Control::Ready(nonce.into()))
        );
        for bad in [
            "busy",
            "Registered",
            "incoming ",
            "ready",
            "ready 0011",
            "ready 00112233445566778899AABBCCDDEEFF",
            "ready  00112233445566778899aabbccddeeff",
            "",
        ] {
            assert_eq!(Control::parse(bad), None, "{bad:?}");
        }
        assert_eq!(
            prologue(ROUTE, nonce),
            format!("relay-v1/{ROUTE}/ready {nonce}")
        );
    }

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwd-_8";

    #[test]
    fn the_relay_qr_matches_the_contract() {
        assert_eq!(
            qr_url("relay.example.com", ROUTE, "a-_B", "c-_D", "e-_F"),
            format!(
                "osdy-remote://relay?v=1&relay=relay.example.com&route={ROUTE}&key=a-_B&invite=c-_D&code=e-_F"
            )
        );
        assert!(
            qr_url("relay.example.com:8443", ROUTE, "k", "i", "c")
                .contains("&relay=relay.example.com%3A8443&route=")
        );
    }

    #[test]
    fn a_relay_link_names_the_host_and_the_key() {
        for (link, host, address, url) in [
            (
                format!("https://osdy-relay.me.workers.dev/#{KEY}"),
                "osdy-relay.me.workers.dev",
                ("osdy-relay.me.workers.dev", 443),
                "wss://osdy-relay.me.workers.dev/v1/desktop/r",
            ),
            (
                format!("  https://Relay.Example.com:8443/#{KEY}\n"),
                "relay.example.com:8443",
                ("relay.example.com", 8443),
                "wss://relay.example.com:8443/v1/desktop/r",
            ),
            (
                format!("http://127.0.0.1:8787/#{KEY}"),
                "127.0.0.1:8787",
                ("127.0.0.1", 8787),
                "ws://127.0.0.1:8787/v1/desktop/r",
            ),
            (
                format!("http://localhost/#{KEY}"),
                "localhost",
                ("localhost", 80),
                "ws://localhost/v1/desktop/r",
            ),
        ] {
            let access = Access::parse(&link).unwrap_or_else(|| panic!("refused {link:?}"));
            assert_eq!(access.host(), host);
            assert_eq!(access.address(), address);
            assert_eq!(access.url("r"), url);
            assert_eq!(access.authorization(), format!("Bearer {KEY}"));
        }
    }

    #[test]
    fn anything_but_a_relay_link_is_refused() {
        let short = &KEY[..42];
        for bad in [
            String::new(),
            KEY.to_owned(),
            // Plain text only reaches this computer.
            format!("http://relay.example.com/#{KEY}"),
            format!("http://127.0.0.1.example.com/#{KEY}"),
            format!("http://127.0.0.2:8787/#{KEY}"),
            format!("wss://relay.example.com/#{KEY}"),
            format!("HTTPS//relay.example.com/#{KEY}"),
            // The host is a name, with at most a port.
            format!("https:///#{KEY}"),
            format!("https://1.2.3.4/#{KEY}"),
            format!("https://[::1]/#{KEY}"),
            format!("https://user@relay.example.com/#{KEY}"),
            format!("https://relay..example.com/#{KEY}"),
            format!("https://-relay.example.com/#{KEY}"),
            format!("https://relay example.com/#{KEY}"),
            format!("https://rel\u{e1}y.example.com/#{KEY}"),
            format!("https://relay.example.com:/#{KEY}"),
            format!("https://relay.example.com:0/#{KEY}"),
            format!("https://relay.example.com:65536/#{KEY}"),
            format!("https://relay.example.com:+80/#{KEY}"),
            format!("https://relay.example.com:80:80/#{KEY}"),
            // Nothing between the host and the key.
            format!("https://relay.example.com#{KEY}"),
            format!("https://relay.example.com/path/#{KEY}"),
            format!("https://relay.example.com/?a=b#{KEY}"),
            // The key is 32 bytes in unpadded base64url.
            "https://relay.example.com/".to_owned(),
            "https://relay.example.com/#".to_owned(),
            format!("https://relay.example.com/#{short}"),
            format!("https://relay.example.com/#{KEY}A"),
            format!("https://relay.example.com/#{short}="),
            format!("https://relay.example.com/#{short}+"),
            format!("https://relay.example.com/#{short}\r"),
        ] {
            assert!(Access::parse(&bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn retries_back_off_to_thirty_seconds() {
        let delays: Vec<u64> = (0..8).map(|n| retry_delay(n).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(retry_delay(u32::MAX).as_secs(), 30);
    }

    #[test]
    fn a_large_frame_is_fragmented_and_reassembled_in_order() {
        let text = "é".repeat(MAX_RECORD) + "end";
        let records = text_records(&text);
        assert_eq!(records.len(), 3);
        assert!(records.iter().all(|record| record.len() <= MAX_RECORD));
        assert_eq!(
            records.iter().map(|record| record[0]).collect::<Vec<_>>(),
            [1, 1, 0]
        );
        let mut reassembly = Reassembly::default();
        assert_eq!(reassembly.push(&records[0]), Ok(None));
        assert_eq!(reassembly.push(&ping_record()), Ok(Some(Record::Ping)));
        assert_eq!(reassembly.push(&records[1]), Ok(None));
        assert_eq!(reassembly.push(&records[2]), Ok(Some(Record::Text(text))));
        assert_eq!(text_records(""), [vec![0]]);
        assert_eq!(reassembly.push(&[0]), Ok(Some(Record::Text(String::new()))));
    }

    #[test]
    fn controls_round_trip_and_malformed_records_end_the_session() {
        let mut reassembly = Reassembly::default();
        assert_eq!(reassembly.push(&pong_record()), Ok(Some(Record::Pong)));
        assert_eq!(
            reassembly.push(&close_record(4001, "This device was revoked")),
            Ok(Some(Record::Close(4001, "This device was revoked".into())))
        );
        for bad in [
            &[][..],
            &[5],
            &[2, 0],
            &[3, 0],
            &[4, 1],
            &[4, 0x0f, 0xa1, 0xff],
            &[0, 0xff],
        ] {
            assert_eq!(Reassembly::default().push(bad), Err(Malformed), "{bad:?}");
        }
        let oversized = vec![0; MAX_RECORD + 1];
        assert_eq!(Reassembly::default().push(&oversized), Err(Malformed));
    }

    #[test]
    fn reassembly_is_bounded_to_one_v1_frame() {
        let mut reassembly = Reassembly::default();
        let mut more = vec![1];
        more.extend(std::iter::repeat_n(b'a', MAX_RECORD - 1));
        let mut sent = 0;
        while sent + MAX_RECORD - 1 <= MAX_FRAME {
            assert_eq!(reassembly.push(&more), Ok(None));
            sent += MAX_RECORD - 1;
        }
        assert_eq!(reassembly.push(&more), Err(Malformed));
    }
}
