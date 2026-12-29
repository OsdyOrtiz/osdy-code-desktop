//! Pairing a phone: the QR the desktop shows and the one-time code in it
//! (docs/remote-protocol.md, "Pairing QR"). The code is valid for 2 minutes
//! and works once; closing the QR drops the [`Pairing`], which kills it.

use std::net::Ipv4Addr;

use super::protocol::VERSION;

/// How long a pairing code stays valid after the QR opens.
pub const CODE_LIFETIME_MS: u64 = 120_000;

/// The URL the QR holds: where the bridge listens, the computer's name and
/// the one-time code.
pub fn qr_url(host: Ipv4Addr, port: u16, name: &str, code: &str) -> String {
    format!(
        "osdy-remote://pair?v={VERSION}&host={host}&port={port}&name={}&code={}",
        encode(name),
        encode(code)
    )
}

/// Percent-encoding of everything but RFC 3986's unreserved characters.
pub(super) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Why a code doesn't pair: the phone hears `pairing_expired`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expired;

/// An open pairing QR's one-time code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    code: String,
    opened_at_ms: u64,
    used: bool,
}

impl Pairing {
    pub fn open(code: String, now_ms: u64) -> Self {
        Self {
            code,
            opened_at_ms: now_ms,
            used: false,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// Spend the code: `Ok` once, for this QR's code within its lifetime.
    /// A wrong code leaves it unspent.
    pub fn redeem(&mut self, code: &str, now_ms: u64) -> Result<(), Expired> {
        let live = !self.used && now_ms.saturating_sub(self.opened_at_ms) < CODE_LIFETIME_MS;
        if !live || code != self.code {
            return Err(Expired);
        }
        self.used = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_qr_url_matches_the_contract() {
        assert_eq!(
            qr_url(
                Ipv4Addr::new(100, 101, 102, 103),
                47615,
                "Osdy\u{2019}s MacBook",
                "c0De-_x"
            ),
            "osdy-remote://pair?v=1&host=100.101.102.103&port=47615&name=Osdy%E2%80%99s%20MacBook&code=c0De-_x"
        );
    }

    #[test]
    fn a_name_cannot_inject_query_fields() {
        let url = qr_url(Ipv4Addr::new(100, 64, 0, 1), 1, "a&code=evil=1#x+y", "real");
        assert_eq!(
            url,
            "osdy-remote://pair?v=1&host=100.64.0.1&port=1&name=a%26code%3Devil%3D1%23x%2By&code=real"
        );
    }

    #[test]
    fn a_code_works_once() {
        let mut pairing = Pairing::open("secret".into(), 1_000);
        assert_eq!(pairing.redeem("secret", 1_500), Ok(()));
        assert_eq!(pairing.redeem("secret", 1_600), Err(Expired));
    }

    #[test]
    fn a_code_lasts_two_minutes() {
        let mut fresh = Pairing::open("secret".into(), 1_000);
        assert_eq!(fresh.redeem("secret", 1_000 + CODE_LIFETIME_MS - 1), Ok(()));
        let mut stale = Pairing::open("secret".into(), 1_000);
        assert_eq!(
            stale.redeem("secret", 1_000 + CODE_LIFETIME_MS),
            Err(Expired)
        );
        // An expired code stays dead.
        assert_eq!(
            stale.redeem("secret", 1_000 + 2 * CODE_LIFETIME_MS),
            Err(Expired)
        );
    }

    #[test]
    fn a_wrong_code_is_refused_and_leaves_the_right_one_unspent() {
        let mut pairing = Pairing::open("secret".into(), 0);
        assert_eq!(pairing.redeem("guess", 10), Err(Expired));
        assert_eq!(pairing.redeem("", 10), Err(Expired));
        assert_eq!(pairing.redeem("secret", 20), Ok(()));
    }
}
